use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::application::cancellation::CancellationToken;
use crate::application::csp_rng::{random_hex_32, CspRngError};
use crate::application::git_ports::{ChangesError, ChangesErrorKind, GitHistoryPort};
use crate::domain::changes::{FileDiff, RepoPath};
use crate::domain::history::{
    validate_page_size, CommitOid, HistoryCommit, HistoryCursor, HistoryFilter, HistoryModelError,
    HistoryPage, HistorySearchQuery, HistorySnapshotId, LocalRefsSnapshot, MAX_LOADED_COMMITS,
    OPAQUE_TOKEN_HEX_LEN,
};

/// Frozen Stage 5.3 snapshot lifetime, capacity and page limits.
pub const HISTORY_SNAPSHOT_TTL: Duration = Duration::from_secs(5 * 60);
pub const MAX_HISTORY_SNAPSHOTS: usize = 8;

pub(crate) type HistoryClock = Arc<dyn Fn() -> Instant + Send + Sync>;
pub(crate) type HistoryTokenGenerator = Arc<dyn Fn() -> Result<String, CspRngError> + Send + Sync>;

/// Typed history page request. Initial requests capture a new immutable
/// snapshot from Git; page requests only read an existing backend-owned
/// snapshot using an opaque cursor. No frontend OID, revision, ref name for Git
/// or numeric offset is accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryRequest {
    Initial {
        repository_path: PathBuf,
        filter: HistoryFilter,
        page_size: usize,
        search: Option<HistorySearchQuery>,
        path: Option<RepoPath>,
    },
    Page {
        repository_path: PathBuf,
        filter: Option<HistoryFilter>,
        page_size: usize,
        snapshot_id: HistorySnapshotId,
        cursor: HistoryCursor,
        search: Option<HistorySearchQuery>,
        path: Option<RepoPath>,
    },
}

/// Typed request for a read-only commit diff. The commit must belong to an
/// existing immutable backend history snapshot; frontend never supplies a
/// revision expression or raw Git argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitDiffRequest {
    repository_path: PathBuf,
    snapshot_id: HistorySnapshotId,
    commit_oid: CommitOid,
}

impl CommitDiffRequest {
    pub fn new(
        repository_path: PathBuf,
        snapshot_id: HistorySnapshotId,
        commit_oid: CommitOid,
    ) -> Self {
        Self {
            repository_path,
            snapshot_id,
            commit_oid,
        }
    }

    pub fn repository_path(&self) -> &Path {
        &self.repository_path
    }

    pub fn snapshot_id(&self) -> &HistorySnapshotId {
        &self.snapshot_id
    }

    pub fn commit_oid(&self) -> &CommitOid {
        &self.commit_oid
    }

    pub fn estimated_size(&self) -> usize {
        self.repository_path.as_os_str().len()
            + self.snapshot_id.as_str().len()
            + self.commit_oid.as_str().len()
    }
}

/// Bounded read-only commit diff result. Files are parsed from unified diff
/// output produced by the infrastructure adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryCommitDiff {
    snapshot_id: HistorySnapshotId,
    commit_oid: CommitOid,
    parent_oid: Option<CommitOid>,
    files: Vec<FileDiff>,
}

impl HistoryCommitDiff {
    pub fn new(
        snapshot_id: HistorySnapshotId,
        commit_oid: CommitOid,
        parent_oid: Option<CommitOid>,
        files: Vec<FileDiff>,
    ) -> Self {
        Self {
            snapshot_id,
            commit_oid,
            parent_oid,
            files,
        }
    }

    pub fn snapshot_id(&self) -> &HistorySnapshotId {
        &self.snapshot_id
    }

    pub fn commit_oid(&self) -> &CommitOid {
        &self.commit_oid
    }

    pub fn parent_oid(&self) -> Option<&CommitOid> {
        self.parent_oid.as_ref()
    }

    pub fn files(&self) -> &[FileDiff] {
        &self.files
    }

    pub fn estimated_size(&self) -> usize {
        let mut size = std::mem::size_of::<Self>()
            .saturating_add(self.snapshot_id.as_str().len())
            .saturating_add(self.commit_oid.as_str().len())
            .saturating_add(self.parent_oid.as_ref().map_or(0, |oid| oid.as_str().len()));
        for diff in &self.files {
            size = size.saturating_add(std::mem::size_of::<FileDiff>());
            size = size.saturating_add(diff.path().as_str().len());
            if let Some(old_path) = diff.old_path() {
                size = size.saturating_add(old_path.as_str().len());
            }
            for hunk in diff.hunks() {
                size = size.saturating_add(hunk.header().len());
                for line in hunk.lines() {
                    size = size.saturating_add(line.content().len());
                }
            }
        }
        size
    }
}

impl HistoryRequest {
    pub fn estimated_size(&self) -> usize {
        match self {
            Self::Initial {
                repository_path,
                filter,
                search,
                path,
                ..
            } => repository_path
                .as_os_str()
                .len()
                .saturating_add(filter.ref_name().map_or(0, |name| name.as_str().len()))
                .saturating_add(search.as_ref().map_or(0, |query| query.as_str().len()))
                .saturating_add(path.as_ref().map_or(0, |path| path.as_str().len())),
            Self::Page {
                repository_path,
                filter,
                snapshot_id,
                cursor,
                search,
                path,
                ..
            } => repository_path
                .as_os_str()
                .len()
                .saturating_add(
                    filter
                        .as_ref()
                        .and_then(HistoryFilter::ref_name)
                        .map_or(0, |name| name.as_str().len()),
                )
                .saturating_add(snapshot_id.as_str().len())
                .saturating_add(cursor.as_str().len())
                .saturating_add(search.as_ref().map_or(0, |query| query.as_str().len()))
                .saturating_add(path.as_ref().map_or(0, |path| path.as_str().len())),
        }
    }
}

struct SnapshotEntry {
    repository_path: PathBuf,
    filter: HistoryFilter,
    search: Option<HistorySearchQuery>,
    path: Option<RepoPath>,
    refs: LocalRefsSnapshot,
    commits: Vec<HistoryCommit>,
    cursors: HashMap<String, usize>,
    last_accessed: Instant,
    access_order: u64,
    reached_limit: bool,
}

struct SnapshotState {
    entries: HashMap<String, SnapshotEntry>,
    next_access_order: u64,
}

impl SnapshotState {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            next_access_order: 1,
        }
    }

    fn next_access_order(&mut self) -> u64 {
        let order = self.next_access_order;
        self.next_access_order = self.next_access_order.saturating_add(1);
        order
    }
}

/// Application service for read-only local history. It owns backend-side
/// immutable snapshots, opaque tokens, TTL/LRU retention and paging. It never
/// touches the database, recovery services, launchers or write ports.
#[derive(Clone)]
pub struct HistoryService {
    port: Arc<dyn GitHistoryPort>,
    state: Arc<Mutex<SnapshotState>>,
    clock: HistoryClock,
    token_generator: HistoryTokenGenerator,
}

impl HistoryService {
    pub fn new(port: Arc<dyn GitHistoryPort>) -> Self {
        Self::with_engine(port, Arc::new(Instant::now), Arc::new(random_hex_32))
    }

    pub(crate) fn with_engine(
        port: Arc<dyn GitHistoryPort>,
        clock: HistoryClock,
        token_generator: HistoryTokenGenerator,
    ) -> Self {
        Self {
            port,
            state: Arc::new(Mutex::new(SnapshotState::new())),
            clock,
            token_generator,
        }
    }

    pub async fn request_page(
        &self,
        request: HistoryRequest,
        cancellation: CancellationToken,
    ) -> Result<HistoryPage, ChangesError> {
        if cancellation.is_cancelled() {
            return Err(ChangesError::cancelled());
        }
        match request {
            HistoryRequest::Initial {
                repository_path,
                filter,
                page_size,
                search,
                path,
            } => {
                self.initial_page(
                    &repository_path,
                    filter,
                    page_size,
                    search,
                    path,
                    cancellation,
                )
                .await
            }
            HistoryRequest::Page {
                repository_path,
                filter,
                page_size,
                snapshot_id,
                cursor,
                search,
                path,
            } => self.page_from_snapshot(
                &repository_path,
                filter.as_ref(),
                page_size,
                &snapshot_id,
                &cursor,
                search.as_ref(),
                path.as_ref(),
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn initial_page(
        &self,
        repository_path: &Path,
        filter: HistoryFilter,
        page_size: usize,
        search: Option<HistorySearchQuery>,
        path: Option<RepoPath>,
        cancellation: CancellationToken,
    ) -> Result<HistoryPage, ChangesError> {
        let page_size = validate_page_size(Some(page_size)).map_err(map_model_error)?;
        if repository_path.as_os_str().is_empty() {
            return Err(ChangesError::history_request_invalid(
                "repository path is empty",
            ));
        }
        if cancellation.is_cancelled() {
            return Err(ChangesError::cancelled());
        }

        let refs_before = self
            .port
            .read_refs(repository_path, cancellation.clone())
            .await?;
        if cancellation.is_cancelled() {
            return Err(ChangesError::cancelled());
        }
        let tips = refs_before.resolve_tips(&filter).map_err(map_model_error)?;

        let (commits, reached_limit) = if tips.is_empty() {
            // Unborn HEAD or a local ref set that resolves to no commit tips:
            // still verify refs did not change during the snapshot capture.
            (Vec::new(), false)
        } else {
            let mut commits = self
                .port
                .read_commits(
                    repository_path,
                    &tips,
                    MAX_LOADED_COMMITS + 1,
                    path.as_ref(),
                    cancellation.clone(),
                )
                .await?;
            if cancellation.is_cancelled() {
                return Err(ChangesError::cancelled());
            }
            if commits.len() > MAX_LOADED_COMMITS + 1 {
                return Err(ChangesError::new(ChangesErrorKind::HistoryParse {
                    record_index: MAX_LOADED_COMMITS + 1,
                    reason: "history log returned more commits than requested".to_owned(),
                }));
            }
            let reached_limit = commits.len() > MAX_LOADED_COMMITS;
            if reached_limit {
                commits.truncate(MAX_LOADED_COMMITS);
            }
            let mut seen = std::collections::HashSet::with_capacity(commits.len());
            for (index, commit) in commits.iter().enumerate() {
                if !seen.insert(commit.oid().clone()) {
                    return Err(ChangesError::new(ChangesErrorKind::HistoryParse {
                        record_index: index,
                        reason: "history log returned a duplicate commit".to_owned(),
                    }));
                }
            }
            if let Some(query) = &search {
                commits.retain(|commit| query.matches(commit));
            }
            (commits, reached_limit)
        };

        let refs_after = self
            .port
            .read_refs(repository_path, cancellation.clone())
            .await?;
        if cancellation.is_cancelled() {
            return Err(ChangesError::cancelled());
        }
        if refs_before != refs_after {
            return Err(ChangesError::new(ChangesErrorKind::HistorySnapshotStale));
        }

        let now = (self.clock)();
        let snapshot_id = self.generate_snapshot_id()?;
        let page_end = page_size.min(commits.len());
        let has_more = page_end < commits.len();
        let next_cursor = if has_more {
            Some(self.generate_cursor(snapshot_id.as_str())?)
        } else {
            None
        };

        let mut cursors = HashMap::new();
        if let (Some(cursor), true) = (&next_cursor, has_more) {
            cursors.insert(cursor.as_str().to_owned(), page_end);
        }
        let page_commits = commits[..page_end].to_vec();

        let mut state = self.lock_state();
        cleanup_expired_locked(&mut state, now);
        while state.entries.len() >= MAX_HISTORY_SNAPSHOTS {
            let Some(oldest) = state
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.access_order)
                .map(|(id, _)| id.clone())
            else {
                break;
            };
            state.entries.remove(&oldest);
        }
        let access_order = state.next_access_order();
        let cursor_for_page = next_cursor.clone();
        state.entries.insert(
            snapshot_id.as_str().to_owned(),
            SnapshotEntry {
                repository_path: repository_path.to_path_buf(),
                filter: filter.clone(),
                search,
                path,
                refs: refs_before.clone(),
                commits,
                cursors,
                last_accessed: now,
                access_order,
                reached_limit,
            },
        );
        drop(state);

        Ok(HistoryPage::new(
            snapshot_id,
            filter,
            refs_before,
            page_commits,
            cursor_for_page,
            has_more,
            reached_limit,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn page_from_snapshot(
        &self,
        repository_path: &Path,
        filter: Option<&HistoryFilter>,
        page_size: usize,
        snapshot_id: &HistorySnapshotId,
        cursor: &HistoryCursor,
        search: Option<&HistorySearchQuery>,
        path: Option<&RepoPath>,
    ) -> Result<HistoryPage, ChangesError> {
        let page_size = validate_page_size(Some(page_size)).map_err(map_model_error)?;
        let now = (self.clock)();
        let mut state = self.lock_state();
        cleanup_other_expired_locked(&mut state, now, snapshot_id.as_str());

        let expired = match state.entries.get(snapshot_id.as_str()) {
            Some(entry) => {
                now.saturating_duration_since(entry.last_accessed) >= HISTORY_SNAPSHOT_TTL
            }
            None => return Err(ChangesError::new(ChangesErrorKind::HistorySnapshotNotFound)),
        };
        if expired {
            state.entries.remove(snapshot_id.as_str());
            return Err(ChangesError::new(ChangesErrorKind::HistorySnapshotExpired));
        }
        let access_order = state.next_access_order();
        let Some(entry) = state.entries.get_mut(snapshot_id.as_str()) else {
            return Err(ChangesError::new(ChangesErrorKind::HistorySnapshotNotFound));
        };
        if entry.repository_path != repository_path {
            return Err(ChangesError::history_request_invalid(
                "history snapshot does not belong to the requested repository",
            ));
        }
        if !snapshot_field_matches(Some(&entry.filter), filter) {
            return Err(ChangesError::history_request_invalid(
                "history snapshot filter does not match the request",
            ));
        }
        if !snapshot_field_matches(entry.search.as_ref(), search) {
            return Err(ChangesError::history_request_invalid(
                "history snapshot search does not match the request",
            ));
        }
        if !snapshot_field_matches(entry.path.as_ref(), path) {
            return Err(ChangesError::history_request_invalid(
                "history snapshot path does not match the request",
            ));
        }
        let Some(offset) = entry.cursors.remove(cursor.as_str()) else {
            return Err(ChangesError::new(ChangesErrorKind::HistoryCursorInvalid));
        };
        if offset == 0 || offset >= entry.commits.len() {
            return Err(ChangesError::new(ChangesErrorKind::HistoryCursorInvalid));
        }
        let end = offset.saturating_add(page_size).min(entry.commits.len());
        let has_more = end < entry.commits.len();
        let next_cursor = if has_more {
            let mut allocated = None;
            for _ in 0..8 {
                let raw = (self.token_generator)()
                    .map_err(|_| ChangesError::internal("CSPRNG unavailable for history cursor"))?;
                if raw.len() != OPAQUE_TOKEN_HEX_LEN {
                    return Err(ChangesError::internal(
                        "CSPRNG returned an invalid history cursor token",
                    ));
                }
                let candidate = HistoryCursor::parse(&raw).map_err(map_model_error)?;
                if !entry.cursors.contains_key(candidate.as_str()) {
                    entry.cursors.insert(candidate.as_str().to_owned(), end);
                    allocated = Some(candidate);
                    break;
                }
            }
            Some(allocated.ok_or_else(|| {
                ChangesError::internal("could not allocate a unique history cursor")
            })?)
        } else {
            None
        };
        entry.last_accessed = now;
        entry.access_order = access_order;
        let page = HistoryPage::new(
            snapshot_id.clone(),
            entry.filter.clone(),
            entry.refs.clone(),
            entry.commits[offset..end].to_vec(),
            next_cursor,
            has_more,
            entry.reached_limit,
        );
        Ok(page)
    }

    pub async fn request_commit_diff(
        &self,
        request: CommitDiffRequest,
        cancellation: CancellationToken,
    ) -> Result<HistoryCommitDiff, ChangesError> {
        if cancellation.is_cancelled() {
            return Err(ChangesError::cancelled());
        }
        let now = (self.clock)();
        let (repository_path, parent_oid) = {
            let mut state = self.lock_state();
            cleanup_other_expired_locked(&mut state, now, request.snapshot_id.as_str());
            let expired = match state.entries.get(request.snapshot_id.as_str()) {
                Some(entry) => {
                    now.saturating_duration_since(entry.last_accessed) >= HISTORY_SNAPSHOT_TTL
                }
                None => return Err(ChangesError::new(ChangesErrorKind::HistorySnapshotNotFound)),
            };
            if expired {
                state.entries.remove(request.snapshot_id.as_str());
                return Err(ChangesError::new(ChangesErrorKind::HistorySnapshotExpired));
            }
            let access_order = state.next_access_order();
            let Some(entry) = state.entries.get_mut(request.snapshot_id.as_str()) else {
                return Err(ChangesError::new(ChangesErrorKind::HistorySnapshotNotFound));
            };
            if entry.repository_path != request.repository_path {
                return Err(ChangesError::history_request_invalid(
                    "history snapshot does not belong to the requested repository",
                ));
            }
            let Some(commit) = entry
                .commits
                .iter()
                .find(|commit| commit.oid() == &request.commit_oid)
            else {
                return Err(ChangesError::history_request_invalid(
                    "commit does not belong to the history snapshot",
                ));
            };
            let parent_oid = commit.parents().first().cloned();
            entry.last_accessed = now;
            entry.access_order = access_order;
            (entry.repository_path.clone(), parent_oid)
        };

        let files = self
            .port
            .read_commit_diff(
                &repository_path,
                parent_oid.as_ref(),
                &request.commit_oid,
                cancellation,
            )
            .await?;
        Ok(HistoryCommitDiff::new(
            request.snapshot_id,
            request.commit_oid,
            parent_oid,
            files,
        ))
    }

    fn generate_snapshot_id(&self) -> Result<HistorySnapshotId, ChangesError> {
        for _ in 0..8 {
            let raw = (self.token_generator)()
                .map_err(|_| ChangesError::internal("CSPRNG unavailable for snapshot"))?;
            if raw.len() != OPAQUE_TOKEN_HEX_LEN {
                return Err(ChangesError::internal(
                    "CSPRNG returned an invalid snapshot token",
                ));
            }
            let id = HistorySnapshotId::parse(&raw).map_err(map_model_error)?;
            let state = self.lock_state();
            if !state.entries.contains_key(id.as_str()) {
                return Ok(id);
            }
        }
        Err(ChangesError::internal(
            "could not allocate a unique history snapshot id",
        ))
    }

    fn generate_cursor(&self, snapshot_id: &str) -> Result<HistoryCursor, ChangesError> {
        for _ in 0..8 {
            let raw = (self.token_generator)()
                .map_err(|_| ChangesError::internal("CSPRNG unavailable for history cursor"))?;
            if raw.len() != OPAQUE_TOKEN_HEX_LEN {
                return Err(ChangesError::internal(
                    "CSPRNG returned an invalid history cursor token",
                ));
            }
            let cursor = HistoryCursor::parse(&raw).map_err(map_model_error)?;
            let state = self.lock_state();
            let collision = state
                .entries
                .get(snapshot_id)
                .is_some_and(|entry| entry.cursors.contains_key(cursor.as_str()));
            if !collision {
                return Ok(cursor);
            }
        }
        Err(ChangesError::internal(
            "could not allocate a unique history cursor",
        ))
    }

    fn lock_state(&self) -> MutexGuard<'_, SnapshotState> {
        match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    #[cfg(test)]
    fn snapshot_count(&self) -> usize {
        self.lock_state().entries.len()
    }
}

fn cleanup_expired_locked(state: &mut SnapshotState, now: Instant) {
    state.entries.retain(|_, entry| {
        now.saturating_duration_since(entry.last_accessed) < HISTORY_SNAPSHOT_TTL
    });
}

fn cleanup_other_expired_locked(state: &mut SnapshotState, now: Instant, keep: &str) {
    state.entries.retain(|id, entry| {
        id == keep || now.saturating_duration_since(entry.last_accessed) < HISTORY_SNAPSHOT_TTL
    });
}

fn snapshot_field_matches<T: PartialEq>(stored: Option<&T>, requested: Option<&T>) -> bool {
    stored == requested
}

fn map_model_error(error: HistoryModelError) -> ChangesError {
    match error {
        HistoryModelError::RefNotFound => ChangesError::new(ChangesErrorKind::HistoryRefNotFound),
        HistoryModelError::TooManyRefs { limit } => {
            ChangesError::new(ChangesErrorKind::HistoryTooManyRefs { limit })
        }
        HistoryModelError::InvalidPageSize { .. }
        | HistoryModelError::InvalidFilterName
        | HistoryModelError::InvalidOpaqueToken
        | HistoryModelError::InvalidRepositoryKey => {
            ChangesError::history_request_invalid(error.to_string())
        }
        other => ChangesError::new(ChangesErrorKind::HistoryParse {
            record_index: 0,
            reason: other.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::ports::BoxFuture;
    use crate::domain::history::{
        CommitOid, HistoryModelError, LocalRef, LocalRefKind, LocalRefName, MAX_LOCAL_REFS,
    };
    use std::collections::VecDeque;

    fn oid(ch: char, len: usize) -> CommitOid {
        CommitOid::parse(&std::iter::repeat_n(ch, len).collect::<String>()).expect("oid")
    }

    fn oid_index(index: usize) -> CommitOid {
        CommitOid::parse(&format!("{index:040x}")).expect("oid")
    }

    fn ref_name(value: &str) -> LocalRefName {
        LocalRefName::parse(value).expect("name")
    }

    fn branch(name: &str, target: CommitOid) -> LocalRef {
        LocalRef::new(format!("refs/heads/{name}"), LocalRefKind::Branch, target).expect("ref")
    }

    fn tag(name: &str, target: CommitOid) -> LocalRef {
        LocalRef::new(format!("refs/tags/{name}"), LocalRefKind::Tag, target).expect("ref")
    }

    fn commit(oid: CommitOid, parents: Vec<CommitOid>, subject: &str) -> HistoryCommit {
        HistoryCommit::new(
            oid,
            parents,
            "Alice".to_owned(),
            "alice@example.com".to_owned(),
            1_700_000_000,
            "Alice".to_owned(),
            "alice@example.com".to_owned(),
            1_700_000_001,
            subject.to_owned(),
        )
        .expect("commit")
    }

    struct FakeHistoryPort {
        refs: Mutex<VecDeque<LocalRefsSnapshot>>,
        commits: Mutex<VecDeque<Vec<HistoryCommit>>>,
        ref_calls: Mutex<Vec<PathBuf>>,
        commit_calls: Mutex<Vec<(PathBuf, Vec<CommitOid>, usize)>>,
        cancel_during_commit: bool,
    }

    impl FakeHistoryPort {
        fn new(refs: Vec<LocalRefsSnapshot>, commits: Vec<Vec<HistoryCommit>>) -> Self {
            Self {
                refs: Mutex::new(refs.into()),
                commits: Mutex::new(commits.into()),
                ref_calls: Mutex::new(Vec::new()),
                commit_calls: Mutex::new(Vec::new()),
                cancel_during_commit: false,
            }
        }

        fn ref_calls(&self) -> Vec<PathBuf> {
            self.ref_calls.lock().expect("lock").clone()
        }

        fn commit_calls(&self) -> Vec<(PathBuf, Vec<CommitOid>, usize)> {
            self.commit_calls.lock().expect("lock").clone()
        }
    }

    impl GitHistoryPort for FakeHistoryPort {
        fn read_refs<'a>(
            &'a self,
            repository_path: &'a Path,
            _cancellation: CancellationToken,
        ) -> BoxFuture<'a, Result<LocalRefsSnapshot, ChangesError>> {
            self.ref_calls
                .lock()
                .expect("lock")
                .push(repository_path.to_path_buf());
            let next = self
                .refs
                .lock()
                .expect("lock")
                .pop_front()
                .unwrap_or_else(|| LocalRefsSnapshot::new(None, None, Vec::new()).expect("empty"));
            Box::pin(async move { Ok(next) })
        }

        fn read_commits<'a>(
            &'a self,
            repository_path: &'a Path,
            tips: &'a [CommitOid],
            max_count: usize,
            _path: Option<&'a RepoPath>,
            _cancellation: CancellationToken,
        ) -> BoxFuture<'a, Result<Vec<HistoryCommit>, ChangesError>> {
            self.commit_calls.lock().expect("lock").push((
                repository_path.to_path_buf(),
                tips.to_vec(),
                max_count,
            ));
            let next = self
                .commits
                .lock()
                .expect("lock")
                .pop_front()
                .unwrap_or_default();
            let _ = self.cancel_during_commit;
            Box::pin(async move { Ok(next) })
        }

        fn read_commit_diff<'a>(
            &'a self,
            _repository_path: &'a Path,
            _parent: Option<&'a CommitOid>,
            _commit: &'a CommitOid,
            _cancellation: CancellationToken,
        ) -> BoxFuture<'a, Result<Vec<FileDiff>, ChangesError>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    struct ManualClock {
        base: Instant,
        millis: Mutex<u64>,
    }

    impl ManualClock {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                base: Instant::now(),
                millis: Mutex::new(0),
            })
        }

        fn advance(&self, millis: u64) {
            let mut guard = self.millis.lock().expect("lock");
            *guard += millis;
        }

        fn clock(self: &Arc<Self>) -> HistoryClock {
            let inner = Arc::clone(self);
            Arc::new(move || {
                inner.base + Duration::from_millis(*inner.millis.lock().expect("lock"))
            })
        }
    }

    struct TokenSequence {
        next: Mutex<u64>,
    }

    impl TokenSequence {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                next: Mutex::new(1),
            })
        }

        fn generator(self: &Arc<Self>) -> HistoryTokenGenerator {
            let inner = Arc::clone(self);
            Arc::new(move || {
                let mut guard = inner.next.lock().expect("lock");
                let value = format!("{:064x}", *guard);
                *guard += 1;
                Ok(value)
            })
        }
    }

    fn snapshot(head: Option<CommitOid>, refs: Vec<LocalRef>) -> LocalRefsSnapshot {
        LocalRefsSnapshot::new(head, Some(ref_name("main")), refs).expect("snapshot")
    }

    fn service_with_snapshots(
        refs: Vec<LocalRefsSnapshot>,
        commits: Vec<Vec<HistoryCommit>>,
        clock: &Arc<ManualClock>,
        tokens: &Arc<TokenSequence>,
    ) -> (HistoryService, Arc<FakeHistoryPort>) {
        let port = Arc::new(FakeHistoryPort::new(refs, commits));
        let service = HistoryService::with_engine(port.clone(), clock.clock(), tokens.generator());
        (service, port)
    }

    fn initial_request(repo: &str, filter: HistoryFilter, page_size: usize) -> HistoryRequest {
        initial_request_with(repo, filter, page_size, None, None)
    }

    fn initial_request_with(
        repo: &str,
        filter: HistoryFilter,
        page_size: usize,
        search: Option<HistorySearchQuery>,
        path: Option<RepoPath>,
    ) -> HistoryRequest {
        HistoryRequest::Initial {
            repository_path: PathBuf::from(repo),
            filter,
            page_size,
            search,
            path,
        }
    }

    fn page_request(
        repo: &str,
        snapshot_id: &HistorySnapshotId,
        cursor: &HistoryCursor,
        filter: Option<HistoryFilter>,
        page_size: usize,
    ) -> HistoryRequest {
        page_request_with(repo, snapshot_id, cursor, filter, page_size, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn page_request_with(
        repo: &str,
        snapshot_id: &HistorySnapshotId,
        cursor: &HistoryCursor,
        filter: Option<HistoryFilter>,
        page_size: usize,
        search: Option<HistorySearchQuery>,
        path: Option<RepoPath>,
    ) -> HistoryRequest {
        HistoryRequest::Page {
            repository_path: PathBuf::from(repo),
            filter,
            page_size,
            snapshot_id: snapshot_id.clone(),
            cursor: cursor.clone(),
            search,
            path,
        }
    }

    fn search(value: &str) -> HistorySearchQuery {
        HistorySearchQuery::parse(value).expect("search query")
    }

    fn repo_path(value: &str) -> RepoPath {
        RepoPath::parse(value).expect("repo path")
    }

    async fn paginated_snapshot_with(
        filter: HistoryFilter,
        search_query: Option<HistorySearchQuery>,
        path: Option<RepoPath>,
    ) -> (HistoryService, HistorySnapshotId, HistoryCursor) {
        let clock = ManualClock::new();
        let tokens = TokenSequence::new();
        let head = oid_index(1);
        let refs = snapshot(Some(head.clone()), vec![branch("main", head.clone())]);
        let commits = vec![
            commit(oid_index(3), vec![oid_index(2)], "third"),
            commit(oid_index(2), vec![oid_index(1)], "second"),
            commit(oid_index(1), vec![], "first"),
        ];
        let (service, _port) =
            service_with_snapshots(vec![refs.clone(), refs], vec![commits], &clock, &tokens);
        let page = service
            .request_page(
                initial_request_with("C:/repo", filter, 2, search_query, path),
                CancellationToken::new(),
            )
            .await
            .expect("initial snapshot");
        assert_eq!(page.commits().len(), 2);
        let cursor = page.next_cursor().expect("cursor").clone();
        (service, page.snapshot_id().clone(), cursor)
    }

    fn assert_page_context_rejected(error: ChangesError) {
        assert!(
            matches!(error.kind(), ChangesErrorKind::HistoryRequestInvalid { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[tokio::test]
    async fn initial_page_uses_deduplicated_tip_oids_and_paginates_snapshot() {
        let clock = ManualClock::new();
        let tokens = TokenSequence::new();
        let head = oid_index(10);
        let other = oid_index(11);
        let tag_target = oid_index(12);
        let refs = snapshot(
            Some(head.clone()),
            vec![
                branch("main", head.clone()),
                branch("dup", head.clone()),
                tag("v1", tag_target.clone()),
            ],
        );
        let commits = vec![
            commit(oid_index(3), vec![oid_index(2)], "third"),
            commit(oid_index(2), vec![oid_index(1)], "second"),
            commit(oid_index(1), vec![], "first"),
        ];
        let (service, port) = service_with_snapshots(
            vec![refs.clone(), refs.clone()],
            vec![commits.clone()],
            &clock,
            &tokens,
        );

        let first = service
            .request_page(
                initial_request("C:/repo", HistoryFilter::AllLocalRefs, 2),
                CancellationToken::new(),
            )
            .await
            .expect("first page");
        assert_eq!(first.commits().len(), 2);
        assert!(first.has_more());
        assert!(!first.reached_limit());
        let cursor = first.next_cursor().expect("cursor").clone();
        assert_eq!(cursor.as_str(), format!("{:064x}", 2));
        assert_eq!(first.snapshot_id().as_str(), format!("{:064x}", 1));

        let commit_calls = port.commit_calls();
        assert_eq!(commit_calls.len(), 1);
        assert_eq!(
            commit_calls[0].1,
            vec![head, tag_target],
            "duplicate main/dup tips are deduplicated and unreferenced OIDs are not tips"
        );
        assert!(!commit_calls[0].1.contains(&other));
        assert_eq!(commit_calls[0].2, MAX_LOADED_COMMITS + 1);
        assert_eq!(port.ref_calls().len(), 2);

        let second = service
            .request_page(
                page_request(
                    "C:/repo",
                    first.snapshot_id(),
                    &cursor,
                    Some(HistoryFilter::AllLocalRefs),
                    2,
                ),
                CancellationToken::new(),
            )
            .await
            .expect("second page");
        assert_eq!(second.commits().len(), 1);
        assert_eq!(second.commits()[0].subject(), "first");
        assert!(!second.has_more());
        assert!(second.next_cursor().is_none());
        assert_eq!(port.commit_calls().len(), 1, "page reads never call Git");

        let consumed = service
            .request_page(
                page_request(
                    "C:/repo",
                    first.snapshot_id(),
                    &cursor,
                    Some(HistoryFilter::AllLocalRefs),
                    2,
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("cursor is single-use");
        assert_eq!(consumed.kind(), &ChangesErrorKind::HistoryCursorInvalid);
    }

    #[tokio::test]
    async fn initial_page_with_filter_head_and_missing_ref_behavior() {
        let clock = ManualClock::new();
        let tokens = TokenSequence::new();
        let head = oid_index(5);
        let refs = snapshot(Some(head.clone()), vec![branch("main", head.clone())]);
        let commits = vec![commit(head.clone(), vec![], "head commit")];
        let (service, port) = service_with_snapshots(
            vec![refs.clone(), refs.clone(), refs.clone(), refs.clone()],
            vec![commits],
            &clock,
            &tokens,
        );

        let page = service
            .request_page(
                initial_request("C:/repo", HistoryFilter::Head, 100),
                CancellationToken::new(),
            )
            .await
            .expect("head page");
        assert_eq!(page.commits().len(), 1);
        assert_eq!(port.commit_calls()[0].1, vec![head]);

        let missing = service
            .request_page(
                initial_request(
                    "C:/repo",
                    HistoryFilter::LocalBranch(ref_name("missing")),
                    100,
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("missing branch");
        assert_eq!(missing.kind(), &ChangesErrorKind::HistoryRefNotFound);
        assert_eq!(
            port.ref_calls().len(),
            3,
            "missing branch reads refs once and stops before log"
        );
        assert_eq!(
            port.commit_calls().len(),
            1,
            "missing ref does not call log"
        );

        // Unborn HEAD: no commit tips, no log call, still stale-checked with
        // two refs reads.
        let unborn_tokens = TokenSequence::new();
        let unborn_clock = ManualClock::new();
        let unborn = LocalRefsSnapshot::new(None, Some(ref_name("main")), Vec::new()).expect("s");
        let (unborn_service, unborn_port) = service_with_snapshots(
            vec![unborn.clone(), unborn],
            vec![],
            &unborn_clock,
            &unborn_tokens,
        );
        let page = unborn_service
            .request_page(
                initial_request("C:/repo", HistoryFilter::Head, 100),
                CancellationToken::new(),
            )
            .await
            .expect("unborn");
        assert!(page.commits().is_empty());
        assert!(!page.has_more());
        assert_eq!(unborn_port.ref_calls().len(), 2);
        assert!(unborn_port.commit_calls().is_empty());
    }

    #[tokio::test]
    async fn stale_refs_before_and_after_log_fail_closed_without_snapshot() {
        let clock = ManualClock::new();
        let tokens = TokenSequence::new();
        let head = oid_index(1);
        let refs_before = snapshot(Some(head.clone()), vec![branch("main", head.clone())]);
        let changed_head = oid_index(2);
        let refs_after = snapshot(
            Some(changed_head.clone()),
            vec![branch("main", changed_head)],
        );
        let (service, _port) = service_with_snapshots(
            vec![refs_before, refs_after],
            vec![vec![commit(head, vec![], "commit")]],
            &clock,
            &tokens,
        );
        let error = service
            .request_page(
                initial_request("C:/repo", HistoryFilter::Head, 100),
                CancellationToken::new(),
            )
            .await
            .expect_err("stale");
        assert_eq!(error.kind(), &ChangesErrorKind::HistorySnapshotStale);
        assert_eq!(service.snapshot_count(), 0);
    }

    #[tokio::test]
    async fn snapshot_is_bound_to_repository_and_filter_and_times_out() {
        let clock = ManualClock::new();
        let tokens = TokenSequence::new();
        let head = oid_index(1);
        let refs = snapshot(Some(head.clone()), vec![branch("main", head.clone())]);
        let commits = (1..=4)
            .rev()
            .map(|index| {
                let parents = if index > 1 {
                    vec![oid_index(index - 1)]
                } else {
                    Vec::new()
                };
                commit(oid_index(index), parents, "commit")
            })
            .collect::<Vec<_>>();
        let (service, _port) = service_with_snapshots(
            vec![refs.clone(), refs.clone(), refs.clone(), refs.clone()],
            vec![commits],
            &clock,
            &tokens,
        );
        let first = service
            .request_page(
                initial_request("C:/repo", HistoryFilter::Head, 2),
                CancellationToken::new(),
            )
            .await
            .expect("first");
        let snapshot_id = first.snapshot_id().clone();
        let cursor = first.next_cursor().expect("cursor").clone();

        let wrong_repo = service
            .request_page(
                page_request(
                    "C:/other",
                    &snapshot_id,
                    &cursor,
                    Some(HistoryFilter::Head),
                    2,
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("wrong repo");
        assert!(matches!(
            wrong_repo.kind(),
            ChangesErrorKind::HistoryRequestInvalid { .. }
        ));
        let wrong_filter = service
            .request_page(
                page_request(
                    "C:/repo",
                    &snapshot_id,
                    &cursor,
                    Some(HistoryFilter::AllLocalRefs),
                    2,
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("wrong filter");
        assert!(matches!(
            wrong_filter.kind(),
            ChangesErrorKind::HistoryRequestInvalid { .. }
        ));
        // Failed boundary checks must not consume the cursor.
        let ok = service
            .request_page(
                page_request(
                    "C:/repo",
                    &snapshot_id,
                    &cursor,
                    Some(HistoryFilter::Head),
                    2,
                ),
                CancellationToken::new(),
            )
            .await
            .expect("valid page");
        assert_eq!(ok.commits().len(), 2);

        clock.advance(1);
        let fresh = service
            .request_page(
                initial_request("C:/repo", HistoryFilter::Head, 2),
                CancellationToken::new(),
            )
            .await
            .expect("second snapshot");
        let _ = fresh;
        clock.advance(HISTORY_SNAPSHOT_TTL.as_millis() as u64);
        let wrong_expired_cursor = HistoryCursor::parse(&format!("{:064x}", 4)).expect("cursor");
        let expired = service
            .request_page(
                page_request(
                    "C:/repo",
                    &snapshot_id,
                    &wrong_expired_cursor,
                    Some(HistoryFilter::Head),
                    2,
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("expired");
        assert_eq!(expired.kind(), &ChangesErrorKind::HistorySnapshotExpired);
        assert_eq!(service.snapshot_count(), 0);
    }

    #[tokio::test]
    async fn snapshot_store_evicts_least_recently_used_above_eight() {
        let clock = ManualClock::new();
        let tokens = TokenSequence::new();
        let head = oid_index(1);
        let refs = snapshot(Some(head.clone()), vec![branch("main", head.clone())]);
        let (service, _port) = service_with_snapshots(
            vec![refs.clone(); 20],
            vec![vec![commit(head.clone(), vec![], "c")]; 20],
            &clock,
            &tokens,
        );
        let mut ids = Vec::new();
        for _ in 0..MAX_HISTORY_SNAPSHOTS {
            let page = service
                .request_page(
                    initial_request("C:/repo", HistoryFilter::Head, 10),
                    CancellationToken::new(),
                )
                .await
                .expect("snapshot");
            ids.push(page.snapshot_id().clone());
        }
        assert_eq!(service.snapshot_count(), MAX_HISTORY_SNAPSHOTS);
        // Touch the oldest snapshot so the second becomes oldest.
        let first_again = service
            .request_page(
                initial_request("C:/repo", HistoryFilter::Head, 10),
                CancellationToken::new(),
            )
            .await
            .expect("ninth snapshot");
        assert_eq!(service.snapshot_count(), MAX_HISTORY_SNAPSHOTS);
        let evicted_cursor = HistoryCursor::parse(&format!("{:064x}", 99)).expect("cursor");
        let missing = service
            .request_page(
                page_request(
                    "C:/repo",
                    &ids[0],
                    &evicted_cursor,
                    Some(HistoryFilter::Head),
                    10,
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("evicted oldest");
        assert_eq!(missing.kind(), &ChangesErrorKind::HistorySnapshotNotFound);
        assert_eq!(service.snapshot_count(), MAX_HISTORY_SNAPSHOTS);
        let _ = first_again;
    }

    #[tokio::test]
    async fn max_loaded_commits_marks_reached_limit_and_truncates() {
        let clock = ManualClock::new();
        let tokens = TokenSequence::new();
        let head = oid_index(1);
        let refs = snapshot(Some(head.clone()), vec![branch("main", head.clone())]);
        let mut commits = Vec::with_capacity(MAX_LOADED_COMMITS + 1);
        for index in 1..=MAX_LOADED_COMMITS + 1 {
            commits.push(commit(
                oid_index(index),
                Vec::new(),
                &format!("commit {index}"),
            ));
        }
        let (service, _port) = service_with_snapshots(
            vec![refs.clone(), refs.clone(), refs.clone(), refs],
            vec![commits],
            &clock,
            &tokens,
        );

        let page = service
            .request_page(
                initial_request("C:/repo", HistoryFilter::Head, 200),
                CancellationToken::new(),
            )
            .await
            .expect("limited page");
        assert_eq!(page.commits().len(), 200);
        assert!(page.has_more());
        assert!(page.reached_limit());
        // Page through to the end and verify only MAX_LOADED_COMMITS are kept.
        let mut loaded = page.commits().len();
        let mut cursor = page.next_cursor().cloned();
        while let Some(next) = cursor {
            let next_page = service
                .request_page(
                    page_request(
                        "C:/repo",
                        page.snapshot_id(),
                        &next,
                        Some(HistoryFilter::Head),
                        200,
                    ),
                    CancellationToken::new(),
                )
                .await
                .expect("next limited page");
            loaded += next_page.commits().len();
            assert!(next_page.reached_limit());
            cursor = next_page.next_cursor().cloned();
        }
        assert_eq!(loaded, MAX_LOADED_COMMITS);
    }

    #[tokio::test]
    async fn duplicate_oids_and_invalid_requests_fail_closed() {
        let clock = ManualClock::new();
        let tokens = TokenSequence::new();
        let head = oid_index(1);
        let refs = snapshot(Some(head.clone()), vec![branch("main", head.clone())]);
        let duplicate = vec![
            commit(head.clone(), vec![], "a"),
            commit(head.clone(), vec![], "b"),
        ];
        let (service, _port) = service_with_snapshots(
            vec![refs.clone(), refs.clone(), refs.clone()],
            vec![duplicate],
            &clock,
            &tokens,
        );
        let error = service
            .request_page(
                initial_request("C:/repo", HistoryFilter::Head, 10),
                CancellationToken::new(),
            )
            .await
            .expect_err("duplicate");
        assert!(matches!(
            error.kind(),
            ChangesErrorKind::HistoryParse { .. }
        ));
        assert_eq!(service.snapshot_count(), 0);

        let size_error = service
            .request_page(
                initial_request("C:/repo", HistoryFilter::Head, 201),
                CancellationToken::new(),
            )
            .await
            .expect_err("page size");
        assert!(matches!(
            size_error.kind(),
            ChangesErrorKind::HistoryRequestInvalid { .. }
        ));
        let zero = service
            .request_page(
                initial_request("C:/repo", HistoryFilter::Head, 0),
                CancellationToken::new(),
            )
            .await
            .expect_err("zero");
        assert!(matches!(
            zero.kind(),
            ChangesErrorKind::HistoryRequestInvalid { .. }
        ));

        let too_many_refs = (0..MAX_LOCAL_REFS + 1)
            .map(|index| branch(&format!("b{index}"), oid('a', 40)))
            .collect::<Vec<_>>();
        let snapshot_error = LocalRefsSnapshot::new(None, None, too_many_refs).unwrap_err();
        assert_eq!(
            snapshot_error,
            HistoryModelError::TooManyRefs {
                limit: MAX_LOCAL_REFS
            }
        );
        assert!(matches!(
            map_model_error(HistoryModelError::RefNotFound).kind(),
            ChangesErrorKind::HistoryRefNotFound
        ));
    }

    #[test]
    fn snapshot_option_field_matching_is_strict_for_filter_search_and_path() {
        let filter_a = HistoryFilter::Head;
        let filter_b = HistoryFilter::AllLocalRefs;
        assert!(snapshot_field_matches::<HistoryFilter>(None, None));
        assert!(snapshot_field_matches(Some(&filter_a), Some(&filter_a)));
        assert!(!snapshot_field_matches(Some(&filter_a), None));
        assert!(!snapshot_field_matches(None, Some(&filter_a)));
        assert!(!snapshot_field_matches(Some(&filter_a), Some(&filter_b)));

        let search_a = search("alice");
        let search_b = search("bob");
        assert!(snapshot_field_matches::<HistorySearchQuery>(None, None));
        assert!(snapshot_field_matches(Some(&search_a), Some(&search_a)));
        assert!(!snapshot_field_matches(Some(&search_a), None));
        assert!(!snapshot_field_matches(None, Some(&search_a)));
        assert!(!snapshot_field_matches(Some(&search_a), Some(&search_b)));

        let path_a = repo_path("a.txt");
        let path_b = repo_path("b.txt");
        assert!(snapshot_field_matches::<RepoPath>(None, None));
        assert!(snapshot_field_matches(Some(&path_a), Some(&path_a)));
        assert!(!snapshot_field_matches(Some(&path_a), None));
        assert!(!snapshot_field_matches(None, Some(&path_a)));
        assert!(!snapshot_field_matches(Some(&path_a), Some(&path_b)));
    }

    #[tokio::test]
    async fn page_request_strictly_matches_stored_filter() {
        let (service, snapshot_id, cursor) =
            paginated_snapshot_with(HistoryFilter::Head, None, None).await;

        let omitted = service
            .request_page(
                page_request("C:/repo", &snapshot_id, &cursor, None, 2),
                CancellationToken::new(),
            )
            .await
            .expect_err("omitted filter must not match stored Head");
        assert_page_context_rejected(omitted);

        let changed = service
            .request_page(
                page_request(
                    "C:/repo",
                    &snapshot_id,
                    &cursor,
                    Some(HistoryFilter::AllLocalRefs),
                    2,
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("different filter must be rejected");
        assert_page_context_rejected(changed);

        // Rejected context checks must not consume the cursor.
        let accepted = service
            .request_page(
                page_request(
                    "C:/repo",
                    &snapshot_id,
                    &cursor,
                    Some(HistoryFilter::Head),
                    2,
                ),
                CancellationToken::new(),
            )
            .await
            .expect("matching filter");
        assert_eq!(accepted.commits().len(), 1);
        assert!(!accepted.has_more());
        assert!(accepted.next_cursor().is_none());
    }

    #[tokio::test]
    async fn page_request_strictly_matches_stored_search_option() {
        let (service, snapshot_id, cursor) =
            paginated_snapshot_with(HistoryFilter::Head, Some(search("alice")), None).await;

        let omitted = service
            .request_page(
                page_request_with(
                    "C:/repo",
                    &snapshot_id,
                    &cursor,
                    Some(HistoryFilter::Head),
                    2,
                    None,
                    None,
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("omitted search must not match stored search");
        assert_page_context_rejected(omitted);

        let changed = service
            .request_page(
                page_request_with(
                    "C:/repo",
                    &snapshot_id,
                    &cursor,
                    Some(HistoryFilter::Head),
                    2,
                    Some(search("bob")),
                    None,
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("different search must be rejected");
        assert_page_context_rejected(changed);

        let accepted = service
            .request_page(
                page_request_with(
                    "C:/repo",
                    &snapshot_id,
                    &cursor,
                    Some(HistoryFilter::Head),
                    2,
                    Some(search("alice")),
                    None,
                ),
                CancellationToken::new(),
            )
            .await
            .expect("matching search");
        assert_eq!(accepted.commits().len(), 1);
        assert!(!accepted.has_more());

        let (unfiltered, unfiltered_id, unfiltered_cursor) =
            paginated_snapshot_with(HistoryFilter::Head, None, None).await;
        let unexpected = unfiltered
            .request_page(
                page_request_with(
                    "C:/repo",
                    &unfiltered_id,
                    &unfiltered_cursor,
                    Some(HistoryFilter::Head),
                    2,
                    Some(search("alice")),
                    None,
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("search must not match stored None");
        assert_page_context_rejected(unexpected);
        let accepted_unfiltered = unfiltered
            .request_page(
                page_request_with(
                    "C:/repo",
                    &unfiltered_id,
                    &unfiltered_cursor,
                    Some(HistoryFilter::Head),
                    2,
                    None,
                    None,
                ),
                CancellationToken::new(),
            )
            .await
            .expect("None matches stored None");
        assert_eq!(accepted_unfiltered.commits().len(), 1);
        assert!(!accepted_unfiltered.has_more());
    }

    #[tokio::test]
    async fn page_request_strictly_matches_stored_path_option() {
        let (service, snapshot_id, cursor) =
            paginated_snapshot_with(HistoryFilter::Head, None, Some(repo_path("a.txt"))).await;

        let omitted = service
            .request_page(
                page_request_with(
                    "C:/repo",
                    &snapshot_id,
                    &cursor,
                    Some(HistoryFilter::Head),
                    2,
                    None,
                    None,
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("omitted path must not match stored path");
        assert_page_context_rejected(omitted);

        let changed = service
            .request_page(
                page_request_with(
                    "C:/repo",
                    &snapshot_id,
                    &cursor,
                    Some(HistoryFilter::Head),
                    2,
                    None,
                    Some(repo_path("b.txt")),
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("different path must be rejected");
        assert_page_context_rejected(changed);

        let accepted = service
            .request_page(
                page_request_with(
                    "C:/repo",
                    &snapshot_id,
                    &cursor,
                    Some(HistoryFilter::Head),
                    2,
                    None,
                    Some(repo_path("a.txt")),
                ),
                CancellationToken::new(),
            )
            .await
            .expect("matching path");
        assert_eq!(accepted.commits().len(), 1);
        assert!(!accepted.has_more());

        let (unfiltered, unfiltered_id, unfiltered_cursor) =
            paginated_snapshot_with(HistoryFilter::Head, None, None).await;
        let unexpected = unfiltered
            .request_page(
                page_request_with(
                    "C:/repo",
                    &unfiltered_id,
                    &unfiltered_cursor,
                    Some(HistoryFilter::Head),
                    2,
                    None,
                    Some(repo_path("a.txt")),
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("path must not match stored None");
        assert_page_context_rejected(unexpected);
        let accepted_unfiltered = unfiltered
            .request_page(
                page_request_with(
                    "C:/repo",
                    &unfiltered_id,
                    &unfiltered_cursor,
                    Some(HistoryFilter::Head),
                    2,
                    None,
                    None,
                ),
                CancellationToken::new(),
            )
            .await
            .expect("None matches stored None");
        assert_eq!(accepted_unfiltered.commits().len(), 1);
        assert!(!accepted_unfiltered.has_more());
    }
}
