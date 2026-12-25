use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::application::cancellation::CancellationToken;
use crate::application::changes::{
    validate_diff_request, validate_repository_path, ChangesService,
};
use crate::application::git_ports::{
    ChangesError, ChangesErrorKind, CleanupFailure, CleanupFailureKind,
};
use crate::application::history::{
    CommitDiffRequest, HistoryCommitDiff, HistoryRequest, HistoryService,
};
use crate::application::local_write::{
    LocalWriteError, LocalWriteService, PreflightResult, WriteOperationResult,
};
use crate::domain::changes::{ChangedFile, DiffScope, FileDiff, RepoPath};
use crate::domain::history::HistoryPage;
use crate::errors::AppError;

pub const MAX_PARALLEL_OPERATIONS: usize = 4;
pub const COMPLETED_OPERATION_TTL: Duration = Duration::from_secs(5 * 60);
pub const MAX_COMPLETED_OPERATIONS: usize = 16;
pub const OPERATION_RESULT_MEMORY_BUDGET: usize = 16 * 1024 * 1024;
pub const OPERATION_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(15);

type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OperationId(u64);

impl OperationId {
    pub fn get(self) -> u64 {
        self.0
    }

    pub fn parse_decimal(value: &str) -> Result<Self, ChangesError> {
        if value.is_empty()
            || !value.bytes().all(|byte| byte.is_ascii_digit())
            || (value.len() > 1 && value.starts_with('0'))
        {
            return Err(ChangesError::invalid_request("operation id is invalid"));
        }
        let parsed = value
            .parse::<u64>()
            .map_err(|_| ChangesError::invalid_request("operation id is invalid"))?;
        Ok(Self(parsed))
    }

    pub fn to_decimal_string(self) -> String {
        self.0.to_string()
    }
}

impl fmt::Display for OperationId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationState {
    Running,
    Cancelling,
    Succeeded,
    Failed,
    Cancelled,
}

impl OperationState {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperationResult {
    Status(Vec<ChangedFile>),
    FileDiff(FileDiff),
    Write(WriteOperationResult),
    History(HistoryPage),
    CommitDiff(HistoryCommitDiff),
}

impl OperationResult {
    pub(crate) fn estimated_size(&self) -> usize {
        match self {
            Self::Status(files) => {
                files
                    .iter()
                    .fold(std::mem::size_of::<Self>(), |accumulator, file| {
                        let mut size = accumulator
                            .saturating_add(std::mem::size_of::<ChangedFile>())
                            .saturating_add(file.path().as_str().len());
                        if let Some(original_path) = file.original_path() {
                            size = size.saturating_add(original_path.as_str().len());
                        }
                        size
                    })
            }
            Self::FileDiff(diff) => {
                let mut size = std::mem::size_of::<Self>()
                    .saturating_add(std::mem::size_of::<FileDiff>())
                    .saturating_add(diff.path().as_str().len());
                if let Some(old_path) = diff.old_path() {
                    size = size.saturating_add(old_path.as_str().len());
                }
                for hunk in diff.hunks() {
                    size = size
                        .saturating_add(std::mem::size_of::<crate::domain::changes::DiffHunk>())
                        .saturating_add(hunk.header().len());
                    for line in hunk.lines() {
                        size = size
                            .saturating_add(std::mem::size_of::<crate::domain::changes::DiffLine>())
                            .saturating_add(line.content().len());
                    }
                }
                size
            }
            Self::Write(result) => {
                std::mem::size_of::<Self>().saturating_add(result.estimated_size())
            }
            Self::History(page) => {
                std::mem::size_of::<Self>().saturating_add(page.estimated_size())
            }
            Self::CommitDiff(diff) => {
                std::mem::size_of::<Self>().saturating_add(diff.estimated_size())
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationSnapshot {
    id: OperationId,
    state: OperationState,
    sequence: u64,
    result: Option<OperationResult>,
    error: Option<ChangesError>,
}

impl OperationSnapshot {
    pub fn id(&self) -> OperationId {
        self.id
    }

    pub fn state(&self) -> OperationState {
        self.state
    }

    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn result(&self) -> Option<&OperationResult> {
        self.result.as_ref()
    }

    pub fn error(&self) -> Option<&ChangesError> {
        self.error.as_ref()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartedOperation {
    operation_id: OperationId,
    state: OperationState,
}

impl StartedOperation {
    pub fn operation_id(&self) -> OperationId {
        self.operation_id
    }

    pub fn state(&self) -> OperationState {
        self.state
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CancelOperationResult {
    operation_id: OperationId,
    state: OperationState,
    accepted: bool,
}

impl CancelOperationResult {
    pub fn operation_id(&self) -> OperationId {
        self.operation_id
    }

    pub fn state(&self) -> OperationState {
        self.state
    }

    pub fn accepted(&self) -> bool {
        self.accepted
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OperationUpdate {
    operation_id: OperationId,
    state: OperationState,
    sequence: u64,
    error: Option<AppError>,
}

impl OperationUpdate {
    pub fn operation_id(&self) -> OperationId {
        self.operation_id
    }

    pub fn state(&self) -> OperationState {
        self.state
    }

    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn error(&self) -> Option<&AppError> {
        self.error.as_ref()
    }
}

pub trait OperationEventSink: Send + Sync {
    fn publish(&self, update: &OperationUpdate) -> Result<(), String>;
}

#[derive(Debug, Default)]
pub struct NoopOperationEventSink;

impl OperationEventSink for NoopOperationEventSink {
    fn publish(&self, _update: &OperationUpdate) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationShutdownState {
    Completed,
    Unconfirmed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationShutdownReport {
    state: OperationShutdownState,
    active_at_start: usize,
    pending_operations: usize,
    cleanup_failures: Vec<CleanupFailure>,
}

impl OperationShutdownReport {
    pub fn state(&self) -> OperationShutdownState {
        self.state
    }

    pub fn is_complete(&self) -> bool {
        self.state == OperationShutdownState::Completed
    }

    pub fn active_at_start(&self) -> usize {
        self.active_at_start
    }

    pub fn pending_operations(&self) -> usize {
        self.pending_operations
    }

    pub fn cleanup_failures(&self) -> &[CleanupFailure] {
        &self.cleanup_failures
    }
}

#[derive(Debug, Clone)]
struct RegistryConfig {
    max_parallel: usize,
    completed_ttl: Duration,
    max_completed: usize,
    memory_budget: usize,
    shutdown_timeout: Duration,
}

impl Default for RegistryConfig {
    fn default() -> Self {
        Self {
            max_parallel: MAX_PARALLEL_OPERATIONS,
            completed_ttl: COMPLETED_OPERATION_TTL,
            max_completed: MAX_COMPLETED_OPERATIONS,
            memory_budget: OPERATION_RESULT_MEMORY_BUDGET,
            shutdown_timeout: OPERATION_SHUTDOWN_TIMEOUT,
        }
    }
}

struct OperationEntry {
    state: OperationState,
    token: CancellationToken,
    result: Option<OperationResult>,
    error: Option<ChangesError>,
    stored_bytes: usize,
    completed_at: Option<Instant>,
    completion_order: Option<u64>,
    sequence: u64,
    join_handle: Option<tokio::task::JoinHandle<()>>,
}

struct RegistryState {
    entries: HashMap<OperationId, OperationEntry>,
    total_bytes: usize,
    shutdown: bool,
    next_sequence: u64,
    next_completion_order: u64,
    pending_shutdown_handles: Vec<(OperationId, tokio::task::JoinHandle<()>)>,
}

impl RegistryState {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            total_bytes: 0,
            shutdown: false,
            next_sequence: 1,
            next_completion_order: 1,
            pending_shutdown_handles: Vec::new(),
        }
    }

    fn next_sequence(&mut self) -> u64 {
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.saturating_add(1);
        sequence
    }

    fn next_completion_order(&mut self) -> u64 {
        let order = self.next_completion_order;
        self.next_completion_order = self.next_completion_order.saturating_add(1);
        order
    }
}

enum OperationRequest {
    Status {
        repository_path: PathBuf,
    },
    FileDiff {
        repository_path: PathBuf,
        path: RepoPath,
        old_path: Option<RepoPath>,
        scope: DiffScope,
    },
    Write {
        kind: crate::domain::local_write::LocalWriteKind,
        repository_path: PathBuf,
        paths: Vec<String>,
        expected_snapshot_hash: String,
        message: Option<String>,
    },
    History(HistoryRequest),
    CommitDiff(CommitDiffRequest),
}

/// Application-level single registry for asynchronous Git operations.
/// Admission control lives only here; the Infrastructure adapter has no second
/// limiter. The registry does not depend on Tauri or IPC DTOs.
pub struct OperationRegistry {
    config: RegistryConfig,
    changes: ChangesService,
    writes: Option<Arc<LocalWriteService>>,
    history: Option<HistoryService>,
    events: Arc<dyn OperationEventSink>,
    state: Mutex<RegistryState>,
    next_id: AtomicU64,
    clock: Clock,
}

impl OperationRegistry {
    pub fn new(changes: ChangesService, events: Arc<dyn OperationEventSink>) -> Self {
        Self::with_config(
            changes,
            None,
            None,
            events,
            RegistryConfig::default(),
            Arc::new(Instant::now),
        )
    }

    pub fn new_with_history(
        changes: ChangesService,
        history: HistoryService,
        events: Arc<dyn OperationEventSink>,
    ) -> Self {
        Self::with_config(
            changes,
            None,
            Some(history),
            events,
            RegistryConfig::default(),
            Arc::new(Instant::now),
        )
    }

    pub(crate) fn new_with_writes(
        changes: ChangesService,
        writes: Arc<LocalWriteService>,
        history: HistoryService,
        events: Arc<dyn OperationEventSink>,
    ) -> Self {
        Self::with_config(
            changes,
            Some(writes),
            Some(history),
            events,
            RegistryConfig::default(),
            Arc::new(Instant::now),
        )
    }

    fn with_config(
        changes: ChangesService,
        writes: Option<Arc<LocalWriteService>>,
        history: Option<HistoryService>,
        events: Arc<dyn OperationEventSink>,
        config: RegistryConfig,
        clock: Clock,
    ) -> Self {
        Self {
            config,
            changes,
            writes,
            history,
            events,
            state: Mutex::new(RegistryState::new()),
            next_id: AtomicU64::new(1),
            clock,
        }
    }

    pub fn start_status(
        self: &Arc<Self>,
        repository_path: PathBuf,
    ) -> Result<StartedOperation, ChangesError> {
        validate_repository_path(&repository_path)?;
        self.start_operation(OperationRequest::Status { repository_path })
    }

    pub fn start_file_diff(
        self: &Arc<Self>,
        repository_path: PathBuf,
        path: RepoPath,
        old_path: Option<RepoPath>,
        scope: DiffScope,
    ) -> Result<StartedOperation, ChangesError> {
        validate_repository_path(&repository_path)?;
        validate_diff_request(&path, old_path.as_ref(), scope)?;
        self.start_operation(OperationRequest::FileDiff {
            repository_path,
            path,
            old_path,
            scope,
        })
    }

    pub fn start_stage(
        self: &Arc<Self>,
        repository_path: PathBuf,
        paths: Vec<String>,
        expected_snapshot_hash: String,
    ) -> Result<StartedOperation, ChangesError> {
        validate_repository_path(&repository_path)?;
        self.start_write(
            crate::domain::local_write::LocalWriteKind::Stage,
            repository_path,
            paths,
            expected_snapshot_hash,
            None,
        )
    }

    pub fn start_unstage(
        self: &Arc<Self>,
        repository_path: PathBuf,
        paths: Vec<String>,
        expected_snapshot_hash: String,
    ) -> Result<StartedOperation, ChangesError> {
        validate_repository_path(&repository_path)?;
        self.start_write(
            crate::domain::local_write::LocalWriteKind::Unstage,
            repository_path,
            paths,
            expected_snapshot_hash,
            None,
        )
    }

    pub fn start_commit(
        self: &Arc<Self>,
        repository_path: PathBuf,
        expected_snapshot_hash: String,
        message: String,
    ) -> Result<StartedOperation, ChangesError> {
        validate_repository_path(&repository_path)?;
        self.start_write(
            crate::domain::local_write::LocalWriteKind::Commit,
            repository_path,
            Vec::new(),
            expected_snapshot_hash,
            Some(message),
        )
    }

    pub fn start_history(
        self: &Arc<Self>,
        request: HistoryRequest,
    ) -> Result<StartedOperation, ChangesError> {
        if self.history.is_none() {
            return Err(ChangesError::internal(
                "history operations are not configured",
            ));
        }
        match &request {
            HistoryRequest::Initial {
                repository_path, ..
            }
            | HistoryRequest::Page {
                repository_path, ..
            } => validate_repository_path(repository_path)?,
        }
        self.start_operation(OperationRequest::History(request))
    }

    pub fn start_commit_diff(
        self: &Arc<Self>,
        request: CommitDiffRequest,
    ) -> Result<StartedOperation, ChangesError> {
        if self.history.is_none() {
            return Err(ChangesError::internal(
                "history operations are not configured",
            ));
        }
        validate_repository_path(request.repository_path())?;
        self.start_operation(OperationRequest::CommitDiff(request))
    }

    fn start_write(
        self: &Arc<Self>,
        kind: crate::domain::local_write::LocalWriteKind,
        repository_path: PathBuf,
        paths: Vec<String>,
        expected_snapshot_hash: String,
        message: Option<String>,
    ) -> Result<StartedOperation, ChangesError> {
        if self.writes.is_none() {
            return Err(ChangesError::internal(
                "write operations are not configured",
            ));
        }
        self.start_operation(OperationRequest::Write {
            kind,
            repository_path,
            paths,
            expected_snapshot_hash,
            message,
        })
    }

    pub async fn preflight_write(
        &self,
        kind: crate::domain::local_write::LocalWriteKind,
        repository_path: &Path,
        paths: &[String],
        message: Option<&str>,
    ) -> Result<PreflightResult, ChangesError> {
        let writes = self
            .writes
            .as_ref()
            .ok_or_else(|| ChangesError::internal("write operations are not configured"))?;
        writes
            .preflight(kind, repository_path, paths, message)
            .await
            .map_err(ChangesError::write)
    }

    pub fn write_admission_state(
        &self,
        repository_path: &Path,
    ) -> Result<
        (
            crate::application::local_write::RepositoryKeys,
            crate::domain::recovery::RepositoryAdmissionState,
        ),
        ChangesError,
    > {
        let writes = self
            .writes
            .as_ref()
            .ok_or_else(|| ChangesError::internal("write operations are not configured"))?;
        let repository = writes
            .resolve_repository(repository_path)
            .map_err(ChangesError::write)?;
        let admission = writes.repository_admission_state(&repository.keys.repository_key);
        Ok((repository.keys, admission))
    }

    fn start_operation(
        self: &Arc<Self>,
        request: OperationRequest,
    ) -> Result<StartedOperation, ChangesError> {
        let runtime = tokio::runtime::Handle::try_current()
            .map_err(|_| ChangesError::internal("async runtime is unavailable"))?;

        let mut state = self.lock_state();
        cleanup_completed_locked(&mut state, &self.config, &self.clock);
        if state.shutdown {
            return Err(ChangesError::shutting_down());
        }
        let active = state
            .entries
            .values()
            .filter(|entry| !entry.state.is_terminal())
            .count();
        if active >= self.config.max_parallel {
            return Err(ChangesError::new(ChangesErrorKind::TooManyOperations {
                limit: self.config.max_parallel,
            }));
        }

        let id = self.next_operation_id()?;
        let token = CancellationToken::new();
        state.entries.insert(
            id,
            OperationEntry {
                state: OperationState::Running,
                token: token.clone(),
                result: None,
                error: None,
                stored_bytes: 0,
                completed_at: None,
                completion_order: None,
                sequence: 0,
                join_handle: None,
            },
        );
        self.publish_update_locked(&mut state, id, OperationState::Running, None);

        let registry = Arc::clone(self);
        let changes = self.changes.clone();
        let writes = self.writes.clone();
        let history = self.history.clone();
        let supervisor = runtime.spawn(async move {
            let inner_token = token;
            let inner = tokio::spawn(async move {
                match request {
                    OperationRequest::Status { repository_path } => changes
                        .get_status(&repository_path, inner_token)
                        .await
                        .map(OperationResult::Status),
                    OperationRequest::FileDiff {
                        repository_path,
                        path,
                        old_path,
                        scope,
                    } => changes
                        .get_file_diff(
                            &repository_path,
                            &path,
                            old_path.as_ref(),
                            scope,
                            inner_token,
                        )
                        .await
                        .map(OperationResult::FileDiff),
                    OperationRequest::Write {
                        kind,
                        repository_path,
                        paths,
                        expected_snapshot_hash,
                        message,
                    } => {
                        let writes = writes.ok_or_else(|| {
                            ChangesError::internal("write operations are not configured")
                        })?;
                        writes
                            .execute(
                                &id.to_decimal_string(),
                                kind,
                                &repository_path,
                                &paths,
                                &expected_snapshot_hash,
                                message.as_deref(),
                                inner_token,
                            )
                            .await
                            .map(OperationResult::Write)
                            .map_err(ChangesError::write)
                    }
                    OperationRequest::History(request) => {
                        let history = history.ok_or_else(|| {
                            ChangesError::internal("history operations are not configured")
                        })?;
                        history
                            .request_page(request, inner_token)
                            .await
                            .map(OperationResult::History)
                    }
                    OperationRequest::CommitDiff(request) => {
                        let history = history.ok_or_else(|| {
                            ChangesError::internal("history operations are not configured")
                        })?;
                        history
                            .request_commit_diff(request, inner_token)
                            .await
                            .map(OperationResult::CommitDiff)
                    }
                }
            });
            let outcome = match inner.await {
                Ok(result) => result,
                Err(_) => Err(ChangesError::internal("git operation task failed")),
            };
            registry.finish_operation(id, outcome);
        });

        if let Some(entry) = state.entries.get_mut(&id) {
            entry.join_handle = Some(supervisor);
        }

        Ok(StartedOperation {
            operation_id: id,
            state: OperationState::Running,
        })
    }

    fn next_operation_id(&self) -> Result<OperationId, ChangesError> {
        loop {
            let current = self.next_id.load(Ordering::Acquire);
            let next = current
                .checked_add(1)
                .ok_or_else(|| ChangesError::internal("operation id space exhausted"))?;
            if self
                .next_id
                .compare_exchange_weak(current, next, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return Ok(OperationId(current));
            }
        }
    }

    pub fn get_operation(&self, id: OperationId) -> Result<OperationSnapshot, ChangesError> {
        let mut state = self.lock_state();
        cleanup_completed_locked(&mut state, &self.config, &self.clock);
        let entry = state
            .entries
            .get(&id)
            .ok_or_else(ChangesError::operation_not_found)?;
        Ok(OperationSnapshot {
            id,
            state: entry.state,
            sequence: entry.sequence,
            result: entry.result.clone(),
            error: entry.error.clone(),
        })
    }

    pub fn cancel_operation(&self, id: OperationId) -> Result<CancelOperationResult, ChangesError> {
        let mut state = self.lock_state();
        cleanup_completed_locked(&mut state, &self.config, &self.clock);
        let (accepted, state_after) = {
            let entry = state
                .entries
                .get_mut(&id)
                .ok_or_else(ChangesError::operation_not_found)?;
            if entry.state.is_terminal() {
                return Err(ChangesError::operation_already_finished());
            }
            if entry.state == OperationState::Running {
                entry.state = OperationState::Cancelling;
                entry.token.cancel();
                (true, OperationState::Cancelling)
            } else {
                entry.token.cancel();
                (false, entry.state)
            }
        };
        if accepted {
            self.publish_update_locked(&mut state, id, OperationState::Cancelling, None);
        }
        Ok(CancelOperationResult {
            operation_id: id,
            state: state_after,
            accepted,
        })
    }

    fn finish_operation(&self, id: OperationId, outcome: Result<OperationResult, ChangesError>) {
        let now = (self.clock)();
        let mut state = self.lock_state();
        cleanup_completed_locked(&mut state, &self.config, &self.clock);

        let (mut new_state, mut result, mut error) =
            {
                let Some(entry) = state.entries.get_mut(&id) else {
                    tracing::warn!(
                        component = "application",
                        operation = "git.operation",
                        operation_id = %id,
                        "completed operation was missing from registry"
                    );
                    return;
                };
                if entry.state.is_terminal() {
                    tracing::warn!(
                        component = "application",
                        operation = "git.operation",
                        operation_id = %id,
                        state = ?entry.state,
                        "ignored duplicate terminal operation completion"
                    );
                    return;
                }
                match (entry.state, outcome) {
                    (_, Ok(OperationResult::Write(write))) => {
                        use crate::domain::local_write::LocalWriteOutcome;
                        let terminal_state = match write.outcome {
                            LocalWriteOutcome::Succeeded
                            | LocalWriteOutcome::PartiallySucceeded => OperationState::Succeeded,
                            LocalWriteOutcome::Failed | LocalWriteOutcome::Unconfirmed => {
                                OperationState::Failed
                            }
                            LocalWriteOutcome::Cancelled => OperationState::Cancelled,
                        };
                        let terminal_error = match write.outcome {
                            LocalWriteOutcome::Succeeded
                            | LocalWriteOutcome::PartiallySucceeded => None,
                            LocalWriteOutcome::Failed => {
                                Some(ChangesError::write(LocalWriteError::operation_failed()))
                            }
                            LocalWriteOutcome::Cancelled => Some(ChangesError::cancelled()),
                            LocalWriteOutcome::Unconfirmed => {
                                Some(ChangesError::write(LocalWriteError::outcome_unconfirmed()))
                            }
                        };
                        (
                            terminal_state,
                            Some(OperationResult::Write(write)),
                            terminal_error,
                        )
                    }
                    (OperationState::Cancelling, outcome) => {
                        let cleanup = match outcome {
                            Err(error) if !error.cleanup_failures().is_empty() => {
                                Some(error.cleanup_failures().to_vec())
                            }
                            _ => None,
                        };
                        let mut cancelled = ChangesError::cancelled();
                        if let Some(cleanup) = cleanup {
                            cancelled = cancelled.with_cleanup(cleanup);
                        }
                        (OperationState::Cancelled, None, Some(cancelled))
                    }
                    (OperationState::Running, Ok(result)) => {
                        (OperationState::Succeeded, Some(result), None)
                    }
                    (OperationState::Running, Err(error)) => {
                        if error.is_cancelled() {
                            (OperationState::Cancelled, None, Some(error))
                        } else {
                            (OperationState::Failed, None, Some(error))
                        }
                    }
                    _ => return,
                }
            };

        let mut payload_bytes = result
            .as_ref()
            .map(OperationResult::estimated_size)
            .or_else(|| error.as_ref().map(ChangesError::estimated_size))
            .unwrap_or(0);
        if payload_bytes > self.config.memory_budget {
            tracing::warn!(
                component = "application",
                operation = "git.operation",
                operation_id = %id,
                estimated_bytes = payload_bytes,
                memory_budget = self.config.memory_budget,
                "operation result exceeds memory budget"
            );
            result = None;
            error = Some(ChangesError::result_too_large(self.config.memory_budget));
            if new_state == OperationState::Succeeded {
                new_state = OperationState::Failed;
            }
            payload_bytes = error
                .as_ref()
                .map(ChangesError::estimated_size)
                .unwrap_or(0);
        }

        evict_completed_for_budget_locked(&mut state, self.config.memory_budget, payload_bytes, id);
        if state.total_bytes.saturating_add(payload_bytes) > self.config.memory_budget {
            tracing::warn!(
                component = "application",
                operation = "git.operation",
                operation_id = %id,
                memory_budget = self.config.memory_budget,
                "operation result cannot fit into memory budget after eviction"
            );
            result = None;
            error = Some(ChangesError::result_too_large(self.config.memory_budget));
            if new_state == OperationState::Succeeded {
                new_state = OperationState::Failed;
            }
            payload_bytes = error
                .as_ref()
                .map(ChangesError::estimated_size)
                .unwrap_or(0);
        }

        let completion_order = state.next_completion_order();
        let event_error = error.clone();
        if let Some(entry) = state.entries.get_mut(&id) {
            entry.state = new_state;
            entry.result = result;
            entry.error = error;
            entry.stored_bytes = payload_bytes;
            entry.completed_at = Some(now);
            entry.completion_order = Some(completion_order);
        }
        state.total_bytes = state.total_bytes.saturating_add(payload_bytes);
        evict_completed_for_count_locked(&mut state, self.config.max_completed, id);
        self.publish_update_locked(&mut state, id, new_state, event_error);
    }

    pub async fn shutdown(&self) -> OperationShutdownReport {
        let (mut handles, affected_ids, active_at_start) = {
            let mut state = self.lock_state();
            state.shutdown = true;
            let mut affected_ids = HashSet::new();
            let mut handles = std::mem::take(&mut state.pending_shutdown_handles);
            for (id, _) in &handles {
                affected_ids.insert(*id);
            }
            let mut active_at_start = 0_usize;
            let mut newly_cancelled = Vec::new();
            for (id, entry) in state.entries.iter_mut() {
                if entry.state.is_terminal() {
                    continue;
                }
                active_at_start += 1;
                affected_ids.insert(*id);
                entry.token.cancel();
                if entry.state == OperationState::Running {
                    entry.state = OperationState::Cancelling;
                    newly_cancelled.push(*id);
                }
                if let Some(handle) = entry.join_handle.take() {
                    handles.push((*id, handle));
                }
            }
            for id in newly_cancelled {
                self.publish_update_locked(&mut state, id, OperationState::Cancelling, None);
            }
            (handles, affected_ids, active_at_start)
        };

        let deadline = tokio::time::Instant::now() + self.config.shutdown_timeout;
        let mut timed_out = Vec::new();
        let mut cleanup_failures = Vec::new();
        for (id, mut handle) in handles.drain(..) {
            match tokio::time::timeout_at(deadline, &mut handle).await {
                Ok(Ok(())) => {}
                Ok(Err(join_error)) => {
                    let reason = if join_error.is_panic() {
                        "operation task panicked"
                    } else {
                        "operation task was cancelled"
                    };
                    cleanup_failures.push(CleanupFailure::new(
                        CleanupFailureKind::OperationTaskFailed,
                        reason,
                    ));
                }
                Err(_) => timed_out.push((id, handle)),
            }
        }

        let mut state = self.lock_state();
        state.pending_shutdown_handles.extend(timed_out);
        let active_remaining = state
            .entries
            .values()
            .filter(|entry| !entry.state.is_terminal())
            .count();
        let pending_operations = state.pending_shutdown_handles.len().max(active_remaining);
        let mut seen = HashSet::new();
        for id in affected_ids {
            if !seen.insert(id) {
                continue;
            }
            if let Some(entry) = state.entries.get(&id) {
                if let Some(error) = &entry.error {
                    cleanup_failures.extend(error.cleanup_failures().iter().cloned());
                }
            }
        }
        if pending_operations > 0 {
            cleanup_failures.push(CleanupFailure::new(
                CleanupFailureKind::OperationShutdownTimedOut,
                format!("{pending_operations} operation(s) still active after shutdown timeout"),
            ));
            tracing::warn!(
                component = "application",
                operation = "git.shutdown",
                pending_operations,
                "git operation shutdown timed out"
            );
        }

        OperationShutdownReport {
            state: if pending_operations == 0 {
                OperationShutdownState::Completed
            } else {
                OperationShutdownState::Unconfirmed
            },
            active_at_start,
            pending_operations,
            cleanup_failures,
        }
    }

    fn publish_update_locked(
        &self,
        state: &mut RegistryState,
        id: OperationId,
        new_state: OperationState,
        error: Option<ChangesError>,
    ) {
        let sequence = state.next_sequence();
        if let Some(entry) = state.entries.get_mut(&id) {
            entry.sequence = sequence;
        }
        let update = OperationUpdate {
            operation_id: id,
            state: new_state,
            sequence,
            error: error
                .as_ref()
                .map(|error| error.to_app_error("git-operation-updated")),
        };
        if let Err(message) = self.events.publish(&update) {
            tracing::warn!(
                component = "application",
                operation = "git-operation-updated",
                operation_id = %id,
                error_code = "EVENT_EMIT_FAILED",
                error = %message,
                "failed to publish git operation update"
            );
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, RegistryState> {
        match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

fn cleanup_completed_locked(state: &mut RegistryState, config: &RegistryConfig, clock: &Clock) {
    let now = clock();
    let expired: Vec<OperationId> = state
        .entries
        .iter()
        .filter(|(_, entry)| {
            entry.state.is_terminal()
                && entry.completed_at.is_some_and(|completed| {
                    now.saturating_duration_since(completed) >= config.completed_ttl
                })
        })
        .map(|(id, _)| *id)
        .collect();
    for id in expired {
        remove_entry_locked(state, id);
    }
    while completed_count_locked(state) > config.max_completed {
        let Some(oldest) = oldest_completed_locked(state, None) else {
            break;
        };
        remove_entry_locked(state, oldest);
    }
}

fn remove_entry_locked(state: &mut RegistryState, id: OperationId) {
    if let Some(entry) = state.entries.remove(&id) {
        state.total_bytes = state.total_bytes.saturating_sub(entry.stored_bytes);
    }
}

fn completed_count_locked(state: &RegistryState) -> usize {
    state
        .entries
        .values()
        .filter(|entry| entry.state.is_terminal())
        .count()
}

fn oldest_completed_locked(
    state: &RegistryState,
    excluding: Option<OperationId>,
) -> Option<OperationId> {
    state
        .entries
        .iter()
        .filter(|(id, entry)| entry.state.is_terminal() && Some(**id) != excluding)
        .min_by_key(|(_, entry)| entry.completion_order.unwrap_or(u64::MAX))
        .map(|(id, _)| *id)
}

fn evict_completed_for_budget_locked(
    state: &mut RegistryState,
    memory_budget: usize,
    incoming_bytes: usize,
    current_id: OperationId,
) {
    while state.total_bytes.saturating_add(incoming_bytes) > memory_budget {
        let Some(oldest) = oldest_completed_locked(state, Some(current_id)) else {
            break;
        };
        remove_entry_locked(state, oldest);
    }
}

fn evict_completed_for_count_locked(
    state: &mut RegistryState,
    max_completed: usize,
    current_id: OperationId,
) {
    while completed_count_locked(state) > max_completed {
        let Some(oldest) = oldest_completed_locked(state, Some(current_id)) else {
            break;
        };
        remove_entry_locked(state, oldest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::git_ports::{
        ChangesError, ChangesErrorKind, CleanupFailure, CleanupFailureKind, GitChangesPort,
    };
    use crate::application::ports::BoxFuture;
    use crate::domain::changes::{ChangeStatus, ChangedFile, DiffScope, FileDiff, RepoPath};
    use std::collections::VecDeque;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tokio::sync::Notify;

    #[derive(Clone)]
    enum Behavior {
        StatusOk(Vec<ChangedFile>),
        DiffOk(FileDiff),
        Error(ChangesError),
        Panic,
        WaitCancellation {
            cleanup: Vec<CleanupFailure>,
        },
        WaitRelease {
            release: Arc<Notify>,
            error: Option<ChangesError>,
        },
    }

    struct FakePort {
        status: Mutex<VecDeque<Behavior>>,
        diff: Mutex<VecDeque<Behavior>>,
        calls: AtomicU64,
    }

    impl FakePort {
        fn new(status: Vec<Behavior>, diff: Vec<Behavior>) -> Self {
            Self {
                status: Mutex::new(status.into()),
                diff: Mutex::new(diff.into()),
                calls: AtomicU64::new(0),
            }
        }

        fn next(queue: &Mutex<VecDeque<Behavior>>) -> Behavior {
            queue
                .lock()
                .expect("lock")
                .pop_front()
                .unwrap_or(Behavior::Panic)
        }

        fn calls(&self) -> u64 {
            self.calls.load(Ordering::Acquire)
        }
    }

    impl GitChangesPort for FakePort {
        fn get_status<'a>(
            &'a self,
            _repository_path: &'a Path,
            cancellation: CancellationToken,
        ) -> BoxFuture<'a, Result<Vec<ChangedFile>, ChangesError>> {
            self.calls.fetch_add(1, Ordering::AcqRel);
            let behavior = Self::next(&self.status);
            Box::pin(async move {
                match behavior {
                    Behavior::StatusOk(files) => Ok(files),
                    Behavior::DiffOk(_) => Ok(Vec::new()),
                    Behavior::Error(error) => Err(error),
                    Behavior::Panic => panic!("simulated operation panic"),
                    Behavior::WaitCancellation { cleanup } => {
                        while !cancellation.is_cancelled() {
                            tokio::time::sleep(Duration::from_millis(1)).await;
                        }
                        let error = ChangesError::cancelled().with_cleanup(cleanup);
                        Err(error)
                    }
                    Behavior::WaitRelease { release, error } => {
                        release.notified().await;
                        match error {
                            Some(error) => Err(error),
                            None => Ok(Vec::new()),
                        }
                    }
                }
            })
        }

        fn get_file_diff<'a>(
            &'a self,
            _repository_path: &'a Path,
            path: &'a RepoPath,
            _old_path: Option<&'a RepoPath>,
            scope: DiffScope,
            cancellation: CancellationToken,
        ) -> BoxFuture<'a, Result<FileDiff, ChangesError>> {
            self.calls.fetch_add(1, Ordering::AcqRel);
            let behavior = Self::next(&self.diff);
            let path = path.clone();
            Box::pin(async move {
                match behavior {
                    Behavior::DiffOk(diff) => Ok(diff),
                    Behavior::StatusOk(_) => FileDiff::empty(path, None, scope)
                        .map_err(|error| ChangesError::internal(error.to_string())),
                    Behavior::Error(error) => Err(error),
                    Behavior::Panic => panic!("simulated diff operation panic"),
                    Behavior::WaitCancellation { cleanup } => {
                        while !cancellation.is_cancelled() {
                            tokio::time::sleep(Duration::from_millis(1)).await;
                        }
                        let error = ChangesError::cancelled().with_cleanup(cleanup);
                        Err(error)
                    }
                    Behavior::WaitRelease { release, error } => {
                        release.notified().await;
                        match error {
                            Some(error) => Err(error),
                            None => FileDiff::empty(path, None, scope)
                                .map_err(|error| ChangesError::internal(error.to_string())),
                        }
                    }
                }
            })
        }
    }

    #[derive(Default)]
    struct RecordingSink {
        updates: Mutex<Vec<OperationUpdate>>,
        fail: bool,
    }

    impl RecordingSink {
        fn failing() -> Self {
            Self {
                updates: Mutex::new(Vec::new()),
                fail: true,
            }
        }

        fn updates(&self) -> Vec<OperationUpdate> {
            self.updates.lock().expect("lock").clone()
        }
    }

    impl OperationEventSink for RecordingSink {
        fn publish(&self, update: &OperationUpdate) -> Result<(), String> {
            self.updates.lock().expect("lock").push(update.clone());
            if self.fail {
                Err("simulated emit failure".to_owned())
            } else {
                Ok(())
            }
        }
    }

    struct ManualClock {
        base: Instant,
        millis: AtomicU64,
    }

    impl ManualClock {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                base: Instant::now(),
                millis: AtomicU64::new(0),
            })
        }

        fn advance(&self, millis: u64) {
            self.millis.fetch_add(millis, Ordering::AcqRel);
        }

        fn clock(self: &Arc<Self>) -> Clock {
            let inner = Arc::clone(self);
            Arc::new(move || {
                inner.base + Duration::from_millis(inner.millis.load(Ordering::Acquire))
            })
        }
    }

    fn config() -> RegistryConfig {
        RegistryConfig {
            max_parallel: MAX_PARALLEL_OPERATIONS,
            completed_ttl: COMPLETED_OPERATION_TTL,
            max_completed: MAX_COMPLETED_OPERATIONS,
            memory_budget: OPERATION_RESULT_MEMORY_BUDGET,
            shutdown_timeout: Duration::from_millis(500),
        }
    }

    fn build(
        status: Vec<Behavior>,
        diff: Vec<Behavior>,
        registry_config: RegistryConfig,
        clock: Clock,
    ) -> (Arc<OperationRegistry>, Arc<FakePort>, Arc<RecordingSink>) {
        let port = Arc::new(FakePort::new(status, diff));
        let service = ChangesService::new(port.clone());
        let sink = Arc::new(RecordingSink::default());
        let registry = Arc::new(OperationRegistry::with_config(
            service,
            None,
            None,
            sink.clone(),
            registry_config,
            clock,
        ));
        (registry, port, sink)
    }

    fn default_registry(
        status: Vec<Behavior>,
        diff: Vec<Behavior>,
    ) -> (Arc<OperationRegistry>, Arc<FakePort>, Arc<RecordingSink>) {
        let clock = ManualClock::new();
        build(status, diff, config(), clock.clock())
    }

    fn path(value: &str) -> RepoPath {
        RepoPath::parse(value).expect("path")
    }

    fn changed_file(name: &str) -> ChangedFile {
        ChangedFile::new(path(name), None, ChangeStatus::Modified, ChangeStatus::None)
            .expect("changed file")
    }

    async fn wait_terminal(
        registry: &Arc<OperationRegistry>,
        id: OperationId,
    ) -> OperationSnapshot {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let snapshot = registry.get_operation(id).expect("operation exists");
                if snapshot.state().is_terminal() {
                    return snapshot;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("operation reached terminal state")
    }

    async fn wait_for_port_calls(port: &FakePort, expected: u64) {
        tokio::time::timeout(Duration::from_secs(2), async {
            while port.calls() < expected {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("port call observed");
    }

    #[tokio::test]
    async fn starts_operation_returns_running_and_emits_ordered_events() {
        let (registry, port, sink) = default_registry(
            vec![Behavior::StatusOk(vec![changed_file("a.txt")])],
            vec![],
        );
        let started = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("operation starts");
        assert_eq!(started.state(), OperationState::Running);
        assert_eq!(started.operation_id().get(), 1);

        let snapshot = wait_terminal(&registry, started.operation_id()).await;
        assert_eq!(snapshot.state(), OperationState::Succeeded);
        assert_eq!(
            snapshot.result().expect("result").clone(),
            OperationResult::Status(vec![changed_file("a.txt")])
        );
        assert!(snapshot.error().is_none());
        assert_eq!(port.calls(), 1);
        let updates = sink.updates();
        assert_eq!(
            updates
                .iter()
                .map(OperationUpdate::state)
                .collect::<Vec<_>>(),
            vec![OperationState::Running, OperationState::Succeeded]
        );
        assert!(updates[1].error().is_none());
        assert!(updates[0].sequence() < updates[1].sequence());
    }

    #[tokio::test]
    async fn operation_ids_are_unique_and_overflow_is_rejected() {
        let (registry, _port, _sink) = default_registry(
            vec![
                Behavior::StatusOk(Vec::new()),
                Behavior::StatusOk(Vec::new()),
            ],
            vec![],
        );
        let first = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("first");
        let second = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("second");
        assert_ne!(first.operation_id(), second.operation_id());
        assert!(second.operation_id() > first.operation_id());
        wait_terminal(&registry, first.operation_id()).await;
        wait_terminal(&registry, second.operation_id()).await;

        registry.next_id.store(u64::MAX, Ordering::Release);
        let error = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect_err("overflow");
        assert!(matches!(error.kind(), ChangesErrorKind::Internal { .. }));
    }

    #[tokio::test]
    async fn empty_path_is_rejected_before_operation_registration() {
        let (registry, port, _sink) = default_registry(vec![], vec![]);
        let error = registry
            .start_status(PathBuf::new())
            .expect_err("empty path");
        assert_eq!(error.kind(), &ChangesErrorKind::InvalidRepositoryPath);
        assert_eq!(port.calls(), 0);
    }

    #[tokio::test]
    async fn unknown_operation_returns_not_found() {
        let (registry, _port, _sink) = default_registry(vec![], vec![]);
        let id = OperationId::parse_decimal("999").expect("id");
        assert_eq!(
            registry.get_operation(id).expect_err("missing").kind(),
            &ChangesErrorKind::OperationNotFound
        );
        assert_eq!(
            registry.cancel_operation(id).expect_err("missing").kind(),
            &ChangesErrorKind::OperationNotFound
        );
    }

    #[tokio::test]
    async fn cancel_is_idempotent_prevents_late_success_and_rejects_terminal_cancel() {
        let release = Arc::new(Notify::new());
        let (registry, _port, sink) = default_registry(
            vec![Behavior::WaitRelease {
                release: Arc::clone(&release),
                error: None,
            }],
            vec![],
        );
        let started = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("start");
        let id = started.operation_id();

        let first = registry.cancel_operation(id).expect("first cancel");
        assert!(first.accepted());
        assert_eq!(first.state(), OperationState::Cancelling);
        let second = registry.cancel_operation(id).expect("second cancel");
        assert!(!second.accepted());
        assert_eq!(second.state(), OperationState::Cancelling);

        release.notify_one();
        let snapshot = wait_terminal(&registry, id).await;
        assert_eq!(snapshot.state(), OperationState::Cancelled);
        assert!(snapshot.result().is_none());
        assert!(snapshot.error().expect("cancelled error").is_cancelled());

        let terminal = registry.cancel_operation(id).expect_err("terminal cancel");
        assert_eq!(terminal.kind(), &ChangesErrorKind::OperationAlreadyFinished);
        assert_eq!(
            sink.updates()
                .iter()
                .map(OperationUpdate::state)
                .collect::<Vec<_>>(),
            vec![
                OperationState::Running,
                OperationState::Cancelling,
                OperationState::Cancelled
            ]
        );
    }

    #[tokio::test]
    async fn double_completion_keeps_first_terminal_state() {
        let release = Arc::new(Notify::new());
        let (registry, _port, _sink) = default_registry(
            vec![Behavior::WaitRelease {
                release: Arc::clone(&release),
                error: None,
            }],
            vec![],
        );
        let started = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("start");
        let id = started.operation_id();
        registry.finish_operation(
            id,
            Err(ChangesError::new(ChangesErrorKind::GitCommandFailed {
                code: Some(2),
            })),
        );
        registry.finish_operation(id, Ok(OperationResult::Status(vec![])));
        let snapshot = registry.get_operation(id).expect("snapshot");
        assert_eq!(snapshot.state(), OperationState::Failed);
        assert!(snapshot.result().is_none());

        release.notify_one();
        tokio::time::sleep(Duration::from_millis(20)).await;
        let snapshot = registry.get_operation(id).expect("snapshot");
        assert_eq!(snapshot.state(), OperationState::Failed);
        assert!(snapshot.result().is_none());
    }

    #[tokio::test]
    async fn ttl_expires_only_completed_entries() {
        let clock = ManualClock::new();
        let release = Arc::new(Notify::new());
        let mut registry_config = config();
        registry_config.completed_ttl = Duration::from_millis(100);
        let (registry, _port, _sink) = build(
            vec![
                Behavior::StatusOk(Vec::new()),
                Behavior::WaitRelease {
                    release: Arc::clone(&release),
                    error: None,
                },
            ],
            vec![],
            registry_config,
            clock.clock(),
        );
        let completed = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("completed");
        wait_terminal(&registry, completed.operation_id()).await;
        let active = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("active");

        clock.advance(150);
        assert_eq!(
            registry
                .get_operation(completed.operation_id())
                .expect_err("expired")
                .kind(),
            &ChangesErrorKind::OperationNotFound
        );
        assert_eq!(
            registry
                .get_operation(active.operation_id())
                .expect("active remains")
                .state(),
            OperationState::Running
        );
        release.notify_one();
        wait_terminal(&registry, active.operation_id()).await;
    }

    #[tokio::test]
    async fn completed_entries_are_bounded_by_max_completed() {
        let mut registry_config = config();
        registry_config.max_completed = 2;
        let (registry, _port, _sink) = build(
            vec![
                Behavior::StatusOk(Vec::new()),
                Behavior::StatusOk(Vec::new()),
                Behavior::StatusOk(Vec::new()),
            ],
            vec![],
            registry_config,
            ManualClock::new().clock(),
        );
        let mut ids = Vec::new();
        for _ in 0..3 {
            let started = registry
                .start_status(PathBuf::from("C:/repo"))
                .expect("start");
            ids.push(started.operation_id());
            wait_terminal(&registry, started.operation_id()).await;
        }
        assert_eq!(
            registry
                .get_operation(ids[0])
                .expect_err("oldest evicted")
                .kind(),
            &ChangesErrorKind::OperationNotFound
        );
        assert!(registry.get_operation(ids[1]).is_ok());
        assert!(registry.get_operation(ids[2]).is_ok());
    }

    #[tokio::test]
    async fn memory_budget_evicts_old_results_and_rejects_oversized_results() {
        let mut registry_config = config();
        registry_config.memory_budget = 4096;
        let large_name = "a".repeat(3000);
        let oversized_name = "b".repeat(5000);
        let (registry, _port, _sink) = build(
            vec![
                Behavior::StatusOk(vec![changed_file(&large_name)]),
                Behavior::StatusOk(vec![changed_file(&large_name)]),
                Behavior::StatusOk(vec![changed_file(&oversized_name)]),
            ],
            vec![],
            registry_config,
            ManualClock::new().clock(),
        );

        let first = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("first");
        wait_terminal(&registry, first.operation_id()).await;
        let second = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("second");
        let second_snapshot = wait_terminal(&registry, second.operation_id()).await;
        assert_eq!(second_snapshot.state(), OperationState::Succeeded);
        assert_eq!(
            registry
                .get_operation(first.operation_id())
                .expect_err("evicted")
                .kind(),
            &ChangesErrorKind::OperationNotFound
        );

        let oversized = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("oversized");
        let oversized_snapshot = wait_terminal(&registry, oversized.operation_id()).await;
        assert_eq!(oversized_snapshot.state(), OperationState::Failed);
        assert!(oversized_snapshot.result().is_none());
        assert!(matches!(
            oversized_snapshot.error().expect("error").kind(),
            ChangesErrorKind::ResultTooLarge { limit: 4096 }
        ));
    }

    #[tokio::test]
    async fn four_parallel_operations_allowed_and_fifth_rejected_without_queue() {
        let mut releases = Vec::new();
        let mut status_behaviors = Vec::new();
        for _ in 0..4 {
            let release = Arc::new(Notify::new());
            releases.push(Arc::clone(&release));
            status_behaviors.push(Behavior::WaitRelease {
                release,
                error: None,
            });
        }
        status_behaviors.push(Behavior::StatusOk(Vec::new()));
        let (registry, _port, _sink) = default_registry(status_behaviors, vec![]);
        let mut ids = Vec::new();
        for _ in 0..4 {
            ids.push(
                registry
                    .start_status(PathBuf::from("C:/repo"))
                    .expect("admitted")
                    .operation_id(),
            );
        }
        let error = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect_err("fifth rejected");
        assert_eq!(
            error.kind(),
            &ChangesErrorKind::TooManyOperations { limit: 4 }
        );

        for release in releases {
            release.notify_one();
        }
        for id in ids {
            wait_terminal(&registry, id).await;
        }
        let fifth = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("slot released");
        wait_terminal(&registry, fifth.operation_id()).await;
    }

    #[tokio::test]
    async fn panic_becomes_failed_and_releases_admission_slot() {
        let (registry, _port, sink) = default_registry(
            vec![Behavior::Panic, Behavior::StatusOk(Vec::new())],
            vec![],
        );
        let first = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("first");
        let snapshot = wait_terminal(&registry, first.operation_id()).await;
        assert_eq!(snapshot.state(), OperationState::Failed);
        assert!(matches!(
            snapshot.error().expect("error").kind(),
            ChangesErrorKind::Internal { .. }
        ));
        assert_eq!(
            sink.updates().last().expect("update").state(),
            OperationState::Failed
        );

        let second = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("slot released");
        let snapshot = wait_terminal(&registry, second.operation_id()).await;
        assert_eq!(snapshot.state(), OperationState::Succeeded);
    }

    #[tokio::test]
    async fn shutdown_cancels_active_collects_cleanup_and_rejects_new_operations() {
        let cleanup = vec![CleanupFailure::new(
            CleanupFailureKind::ReaderFailed,
            "reader cleanup detail",
        )];
        let (registry, port, _sink) =
            default_registry(vec![Behavior::WaitCancellation { cleanup }], vec![]);
        let started = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("start");
        wait_for_port_calls(&port, 1).await;
        let report = registry.shutdown().await;
        assert_eq!(report.state(), OperationShutdownState::Completed);
        assert!(report.is_complete());
        assert_eq!(report.active_at_start(), 1);
        assert_eq!(report.pending_operations(), 0);
        assert_eq!(report.cleanup_failures().len(), 1);
        assert_eq!(
            report.cleanup_failures()[0].kind(),
            CleanupFailureKind::ReaderFailed
        );
        let snapshot = registry
            .get_operation(started.operation_id())
            .expect("cancelled op");
        assert_eq!(snapshot.state(), OperationState::Cancelled);

        let error = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect_err("shutdown rejects new operations");
        assert_eq!(error.kind(), &ChangesErrorKind::ShuttingDown);
    }

    #[tokio::test]
    async fn shutdown_wait_is_bounded_and_unconfirmed_when_task_ignores_cancel() {
        let release = Arc::new(Notify::new());
        let mut registry_config = config();
        registry_config.shutdown_timeout = Duration::from_millis(40);
        let (registry, port, _sink) = build(
            vec![Behavior::WaitRelease {
                release: Arc::clone(&release),
                error: None,
            }],
            vec![],
            registry_config,
            ManualClock::new().clock(),
        );
        let started = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("start");
        wait_for_port_calls(&port, 1).await;
        let begin = std::time::Instant::now();
        let report = registry.shutdown().await;
        let elapsed = begin.elapsed();
        assert_eq!(report.state(), OperationShutdownState::Unconfirmed);
        assert!(!report.is_complete());
        assert!(report.pending_operations() >= 1);
        assert!(report
            .cleanup_failures()
            .iter()
            .any(|failure| { failure.kind() == CleanupFailureKind::OperationShutdownTimedOut }));
        assert!(elapsed >= Duration::from_millis(30));
        assert!(elapsed < Duration::from_secs(2));
        assert_eq!(
            registry
                .get_operation(started.operation_id())
                .expect("op")
                .state(),
            OperationState::Cancelling
        );
        let error = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect_err("shutdown rejects new operations");
        assert_eq!(error.kind(), &ChangesErrorKind::ShuttingDown);

        release.notify_one();
        let snapshot = wait_terminal(&registry, started.operation_id()).await;
        assert_eq!(snapshot.state(), OperationState::Cancelled);
        let second_report = registry.shutdown().await;
        assert_eq!(second_report.state(), OperationShutdownState::Completed);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancel_and_complete_race_stays_consistent() {
        let mut behaviors = Vec::new();
        for _ in 0..40 {
            behaviors.push(Behavior::StatusOk(Vec::new()));
        }
        let (registry, _port, _sink) = default_registry(behaviors, vec![]);
        for index in 0..40 {
            let started = registry
                .start_status(PathBuf::from("C:/repo"))
                .expect("start");
            let id = started.operation_id();
            if index % 2 == 0 {
                tokio::task::yield_now().await;
            }
            match registry.cancel_operation(id) {
                Ok(result) if result.accepted() => {
                    let snapshot = wait_terminal(&registry, id).await;
                    assert_eq!(snapshot.state(), OperationState::Cancelled);
                }
                Ok(result) => {
                    panic!("unexpected accepted=false for running op: {result:?}");
                }
                Err(error) => {
                    assert_eq!(error.kind(), &ChangesErrorKind::OperationAlreadyFinished);
                    let snapshot = registry.get_operation(id).expect("terminal snapshot");
                    assert!(snapshot.state().is_terminal());
                    assert_ne!(snapshot.state(), OperationState::Cancelled);
                }
            }
        }
    }

    #[tokio::test]
    async fn failed_operation_stores_error_and_cleanup_failures() {
        let error = ChangesError::new(ChangesErrorKind::GitCommandFailed { code: Some(3) })
            .with_cleanup(vec![CleanupFailure::new(
                CleanupFailureKind::WaitTimedOut,
                "wait cleanup detail",
            )]);
        let (registry, _port, sink) = default_registry(vec![Behavior::Error(error)], vec![]);
        let started = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("start");
        let snapshot = wait_terminal(&registry, started.operation_id()).await;
        assert_eq!(snapshot.state(), OperationState::Failed);
        let stored = snapshot.error().expect("error");
        assert_eq!(
            stored.kind(),
            &ChangesErrorKind::GitCommandFailed { code: Some(3) }
        );
        assert_eq!(stored.cleanup_failures().len(), 1);
        assert_eq!(
            stored.cleanup_failures()[0].kind(),
            CleanupFailureKind::WaitTimedOut
        );
        let updates = sink.updates();
        assert_eq!(
            updates.last().expect("event").state(),
            OperationState::Failed
        );
        assert_eq!(
            updates
                .last()
                .expect("event")
                .error()
                .expect("public error")
                .code,
            crate::errors::codes::GIT_EXECUTION_FAILED
        );
        assert!(updates
            .last()
            .expect("event")
            .error()
            .expect("public error")
            .message
            .contains("Git command failed"));
    }

    #[tokio::test]
    async fn failed_event_emission_does_not_rollback_state_or_result() {
        let port = Arc::new(FakePort::new(
            vec![Behavior::StatusOk(vec![changed_file("a.txt")])],
            vec![],
        ));
        let service = ChangesService::new(port);
        let sink = Arc::new(RecordingSink::failing());
        let registry = Arc::new(OperationRegistry::with_config(
            service,
            None,
            None,
            sink.clone(),
            config(),
            ManualClock::new().clock(),
        ));
        let started = registry
            .start_status(PathBuf::from("C:/repo"))
            .expect("start");
        let snapshot = wait_terminal(&registry, started.operation_id()).await;
        assert_eq!(snapshot.state(), OperationState::Succeeded);
        assert_eq!(
            snapshot.result().expect("result"),
            &OperationResult::Status(vec![changed_file("a.txt")])
        );
        let updates = sink.updates();
        assert_eq!(
            updates
                .iter()
                .map(OperationUpdate::state)
                .collect::<Vec<_>>(),
            vec![OperationState::Running, OperationState::Succeeded]
        );
    }

    #[tokio::test]
    async fn diff_operation_events_do_not_contain_diff_payload() {
        let diff = FileDiff::new(
            path("a.txt"),
            None,
            DiffScope::Unstaged,
            false,
            false,
            vec![],
        )
        .expect("diff");
        let (registry, _port, sink) =
            default_registry(vec![], vec![Behavior::DiffOk(diff.clone())]);
        let started = registry
            .start_file_diff(
                PathBuf::from("C:/repo"),
                path("a.txt"),
                None,
                DiffScope::Unstaged,
            )
            .expect("start diff");
        let snapshot = wait_terminal(&registry, started.operation_id()).await;
        assert_eq!(snapshot.state(), OperationState::Succeeded);
        assert_eq!(
            snapshot.result().expect("result"),
            &OperationResult::FileDiff(diff)
        );
        let updates = sink.updates();
        assert_eq!(updates.len(), 2);
        assert!(updates.iter().all(|update| update.error().is_none()));
        assert!(updates[1].sequence() > updates[0].sequence());
    }

    #[test]
    fn operation_id_parsing_is_strict() {
        assert_eq!(OperationId::parse_decimal("42").expect("id").get(), 42);
        for invalid in ["", "abc", "-1", "+1", "01", "1 ", "18446744073709551616"] {
            let error = OperationId::parse_decimal(invalid).expect_err("invalid id");
            assert!(matches!(
                error.kind(),
                ChangesErrorKind::InvalidRequest { .. }
            ));
        }
        assert_eq!(OperationId(7).to_decimal_string(), "7");
        assert_eq!(OperationId(7).to_string(), "7");
    }

    #[tokio::test]
    async fn request_validation_happens_before_admission_and_spawning() {
        let (registry, port, _sink) = default_registry(vec![], vec![]);
        let error = registry
            .start_file_diff(
                PathBuf::from("C:/repo"),
                path("a.txt"),
                Some(path("a.txt")),
                DiffScope::Unstaged,
            )
            .expect_err("same old path");
        assert!(matches!(
            error.kind(),
            ChangesErrorKind::InvalidRequest { .. }
        ));
        let error = registry
            .start_file_diff(
                PathBuf::from("C:/repo"),
                path("a.txt"),
                Some(path("b.txt")),
                DiffScope::Untracked,
            )
            .expect_err("untracked old path");
        assert!(matches!(
            error.kind(),
            ChangesErrorKind::InvalidRequest { .. }
        ));
        assert_eq!(port.calls(), 0);
    }
}
