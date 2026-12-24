use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::application::cancellation::CancellationToken;
use crate::application::durable_launch::{DurableLaunchRequest, DurableLauncher, ProcessWaitError};
use crate::application::git_process::{GitExecutionProfile, GitProcessSpec};
use crate::application::recovery::{AdmissionError, RecoveryService};
use crate::domain::changes::RepoPath;
use crate::domain::local_write::{
    CommitVerificationEvidence, LocalWriteConfirmationRef, LocalWriteEvidence, LocalWriteKind,
    LocalWriteOutcome, LocalWritePathState, PathVerificationEvidence,
    LOCAL_WRITE_EVIDENCE_SCHEMA_VERSION, MAX_COMMIT_MESSAGE_BYTES, MAX_LOCAL_WRITE_PATHS,
    MAX_LOCAL_WRITE_PATH_CHARS,
};
use crate::domain::recovery::{
    OperationOutcome, ProcessConfirmation, RecoveryBaseline, RecoveryClassification,
    RecoveryPayload, RecoveryResolution, RepositoryAdmissionState,
};
use crate::errors::codes;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalWriteError {
    code: &'static str,
    message: &'static str,
    retryable: bool,
    reason: Option<String>,
}

impl LocalWriteError {
    fn new(code: &'static str, message: &'static str, retryable: bool) -> Self {
        Self {
            code,
            message,
            retryable,
            reason: None,
        }
    }

    fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    pub fn code(&self) -> &'static str {
        self.code
    }

    pub fn message(&self) -> &'static str {
        self.message
    }

    pub fn retryable(&self) -> bool {
        self.retryable
    }

    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }

    pub fn invalid_request(reason: impl Into<String>) -> Self {
        Self::new(
            codes::WRITE_REQUEST_INVALID,
            "The Git write request is invalid.",
            false,
        )
        .with_reason(reason)
    }

    pub fn snapshot_stale() -> Self {
        Self::new(
            codes::WRITE_SNAPSHOT_STALE,
            "The repository state changed. Refresh changes and try again.",
            true,
        )
    }

    pub fn repository_busy() -> Self {
        Self::new(
            codes::REPOSITORY_WRITE_IN_PROGRESS,
            "Another write operation is already active for this repository.",
            true,
        )
    }

    pub fn recovery_blocked() -> Self {
        Self::new(
            codes::REPOSITORY_RECOVERY_BLOCKED,
            "This repository requires recovery verification before more writes are allowed.",
            false,
        )
    }

    pub fn recovery_inspection_in_progress() -> Self {
        Self::new(
            codes::RECOVERY_INSPECTION_IN_PROGRESS,
            "A manual recovery inspection is already running for this repository.",
            true,
        )
    }

    pub fn admission_uncertain() -> Self {
        Self::new(
            codes::REPOSITORY_ADMISSION_UNCERTAIN,
            "The previous write outcome could not be confirmed. Writes remain blocked.",
            false,
        )
    }

    pub fn unborn_unstage() -> Self {
        Self::new(
            codes::UNBORN_HEAD_UNSTAGE_UNSUPPORTED,
            "Unstaging is not supported before the first commit.",
            false,
        )
    }

    pub fn unmerged() -> Self {
        Self::new(
            codes::UNMERGED_PATH_UNSUPPORTED,
            "Unmerged paths are not supported by this operation.",
            false,
        )
    }

    pub fn unsupported_path() -> Self {
        Self::new(
            codes::UNSUPPORTED_PATH_KIND,
            "The selected path has an unsupported file type.",
            false,
        )
    }

    pub fn lock_artifacts() -> Self {
        Self::new(
            codes::REPOSITORY_LOCKED,
            "Repository lock artifacts are present. They are not removed automatically.",
            false,
        )
    }

    pub fn nothing_to_stage() -> Self {
        Self::new(
            codes::NOTHING_TO_STAGE,
            "The selected files have no unstaged changes to stage.",
            false,
        )
    }

    pub fn nothing_to_unstage() -> Self {
        Self::new(
            codes::NOTHING_TO_UNSTAGE,
            "The selected files have no staged changes to unstage.",
            false,
        )
    }

    pub fn nothing_to_commit() -> Self {
        Self::new(
            codes::NOTHING_TO_COMMIT,
            "There are no staged changes to commit.",
            false,
        )
    }

    pub fn invalid_message() -> Self {
        Self::new(
            codes::COMMIT_MESSAGE_INVALID,
            "The commit message is empty, too large, or contains a NUL character.",
            false,
        )
    }

    pub fn operation_failed() -> Self {
        Self::new(
            codes::WRITE_OPERATION_FAILED,
            "The Git write operation failed.",
            false,
        )
    }

    pub fn outcome_unconfirmed() -> Self {
        Self::new(
            codes::WRITE_OUTCOME_UNCONFIRMED,
            "The Git operation outcome could not be confirmed. Recovery verification is required.",
            false,
        )
    }

    pub fn internal(reason: impl Into<String>) -> Self {
        Self::new(
            codes::INTERNAL_ERROR,
            "The Git write operation failed.",
            false,
        )
        .with_reason(reason)
    }

    pub fn repository_invalid(reason: impl Into<String>) -> Self {
        Self::new(
            codes::GIT_REPOSITORY_INVALID,
            "The repository identity could not be validated.",
            false,
        )
        .with_reason(reason)
    }

    pub fn snapshot_unavailable(reason: impl Into<String>) -> Self {
        Self::new(
            codes::WRITE_SNAPSHOT_UNAVAILABLE,
            "The repository snapshot could not be read safely.",
            true,
        )
        .with_reason(reason)
    }

    pub fn git_unavailable(reason: impl Into<String>) -> Self {
        Self::new(
            codes::GIT_EXECUTABLE_NOT_FOUND,
            "Git could not be found or executed safely.",
            false,
        )
        .with_reason(reason)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryKeys {
    pub repository_key: String,
    pub worktree_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRepository {
    pub keys: RepositoryKeys,
    pub worktree_root: PathBuf,
    pub git_dir: PathBuf,
    pub common_dir: PathBuf,
}

impl ResolvedRepository {
    pub fn worktree_root(&self) -> &Path {
        &self.worktree_root
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexEntryRecord {
    pub mode: String,
    pub oid: String,
    pub stage: u8,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeDigest {
    Missing,
    Regular(String),
}

impl WorktreeDigest {
    pub fn as_option_string(&self) -> Option<String> {
        match self {
            Self::Missing => None,
            Self::Regular(value) => Some(value.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedPathSnapshot {
    pub path: String,
    pub index_entries: Vec<IndexEntryRecord>,
    pub index_status: String,
    pub worktree_status: String,
    pub worktree: WorktreeDigest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitMetadata {
    pub oid: String,
    pub parents: Vec<String>,
    pub tree_oid: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotData {
    pub keys: RepositoryKeys,
    pub head_oid: Option<String>,
    pub head_ref: Option<String>,
    pub index_entries: Vec<IndexEntryRecord>,
    pub head_tree_entries: Vec<IndexEntryRecord>,
    pub selected: Vec<SelectedPathSnapshot>,
    pub lock_artifacts_present: bool,
    pub head_commit: Option<CommitMetadata>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositorySnapshot {
    pub data: SnapshotData,
    pub hash: String,
}

impl RepositorySnapshot {
    pub fn head_oid(&self) -> Option<&str> {
        self.data.head_oid.as_deref()
    }

    pub fn head_ref(&self) -> Option<&str> {
        self.data.head_ref.as_deref()
    }

    pub fn index_entries(&self) -> &[IndexEntryRecord] {
        &self.data.index_entries
    }

    pub fn selected(&self) -> &[SelectedPathSnapshot] {
        &self.data.selected
    }

    pub fn locks_present(&self) -> bool {
        self.data.lock_artifacts_present
    }

    pub fn selected_path(&self, path: &str) -> Option<&SelectedPathSnapshot> {
        self.data.selected.iter().find(|entry| entry.path == path)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightResult {
    pub snapshot_hash: String,
    pub admission_state: RepositoryAdmissionState,
    pub paths: Vec<String>,
    pub commit_message_required: bool,
}

pub(crate) trait LocalWriteGitPort: Send + Sync {
    fn resolve_repository(&self, path: &Path) -> Result<ResolvedRepository, LocalWriteError>;
    fn capture_snapshot(
        &self,
        repository: &ResolvedRepository,
        paths: &[String],
    ) -> Result<SnapshotData, LocalWriteError>;
    fn build_process(
        &self,
        kind: LocalWriteKind,
        repository: &ResolvedRepository,
        paths: &[String],
        message: Option<&str>,
    ) -> Result<GitProcessSpec, LocalWriteError>;
}

/// Narrow read-only port used by manual recovery inspection. It deliberately
/// exposes no process-building or write capability.
pub(crate) trait LocalWriteInspectionPort: Send + Sync {
    fn resolve_repository(&self, path: &Path) -> Result<ResolvedRepository, LocalWriteError>;
    fn capture_snapshot(
        &self,
        repository: &ResolvedRepository,
        paths: &[String],
    ) -> Result<SnapshotData, LocalWriteError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteOperationResult {
    pub operation_id: String,
    pub kind: LocalWriteKind,
    pub outcome: LocalWriteOutcome,
    pub recovery_required: bool,
    pub changed_paths: Vec<String>,
    pub unchanged_paths: Vec<String>,
    pub commit_oid: Option<String>,
    pub error_code: Option<String>,
}

impl WriteOperationResult {
    pub fn estimated_size(&self) -> usize {
        self.operation_id.len()
            + self.changed_paths.iter().map(String::len).sum::<usize>()
            + self.unchanged_paths.iter().map(String::len).sum::<usize>()
            + self.commit_oid.as_ref().map_or(0, String::len)
            + self.error_code.as_ref().map_or(0, String::len)
            + 128
    }
}

#[derive(Clone)]
pub(crate) struct LocalWriteService {
    port: Arc<dyn LocalWriteGitPort>,
    recovery: Arc<RecoveryService>,
    launcher: DurableLauncher,
}

impl LocalWriteService {
    pub(crate) fn new(
        port: Arc<dyn LocalWriteGitPort>,
        recovery: Arc<RecoveryService>,
        launcher: DurableLauncher,
    ) -> Self {
        Self {
            port,
            recovery,
            launcher,
        }
    }

    pub fn resolve_repository(&self, path: &Path) -> Result<ResolvedRepository, LocalWriteError> {
        self.port.resolve_repository(path)
    }

    pub fn repository_admission_state(&self, repository_key: &str) -> RepositoryAdmissionState {
        self.recovery.admission_state(repository_key)
    }

    pub async fn preflight(
        &self,
        kind: LocalWriteKind,
        repository_path: &Path,
        paths: &[String],
        message: Option<&str>,
    ) -> Result<PreflightResult, LocalWriteError> {
        let normalized = normalize_request_paths(kind, paths)?;
        if kind == LocalWriteKind::Commit {
            validate_commit_message(message.unwrap_or(""))?;
        }
        let port = Arc::clone(&self.port);
        let repo_path = repository_path.to_path_buf();
        let repository = tokio::task::spawn_blocking(move || port.resolve_repository(&repo_path))
            .await
            .map_err(|_| LocalWriteError::internal("repository resolution task failed"))??;
        let snapshot = self
            .capture(kind, repository.clone(), normalized.clone())
            .await?;
        let selected_paths = effective_selected_paths(kind, &snapshot, &normalized)?;
        let snapshot = if selected_paths != normalized {
            self.capture(kind, repository.clone(), selected_paths.clone())
                .await?
        } else {
            snapshot
        };
        validate_preflight(kind, &snapshot, &selected_paths, message)?;
        Ok(PreflightResult {
            snapshot_hash: snapshot.hash,
            admission_state: self
                .recovery
                .admission_state(&repository.keys.repository_key),
            paths: selected_paths,
            commit_message_required: kind == LocalWriteKind::Commit,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn execute(
        &self,
        operation_id: &str,
        kind: LocalWriteKind,
        repository_path: &Path,
        paths: &[String],
        expected_snapshot_hash: &str,
        message: Option<&str>,
        cancellation: CancellationToken,
    ) -> Result<WriteOperationResult, LocalWriteError> {
        let normalized = normalize_request_paths(kind, paths)?;
        if kind == LocalWriteKind::Commit {
            validate_commit_message(message.unwrap_or(""))?;
        }
        let port = Arc::clone(&self.port);
        let repo_path = repository_path.to_path_buf();
        let repository = tokio::task::spawn_blocking(move || port.resolve_repository(&repo_path))
            .await
            .map_err(|_| LocalWriteError::internal("repository resolution task failed"))??;

        if let Err(error) = self
            .recovery
            .reconcile_before_new_operation(&repository.keys.repository_key)
            .await
        {
            return Err(map_admission_error(error));
        }

        let reservation = self
            .recovery
            .reserve_for_preflight(&repository.keys.repository_key, operation_id)
            .map_err(map_admission_reserve_error)?;

        if let Err(error) = self.recovery.verify_durable_open(&reservation).await {
            return Err(map_admission_error(error));
        }

        let snapshot = match self
            .capture(kind, repository.clone(), normalized.clone())
            .await
        {
            Ok(snapshot) => snapshot,
            Err(error) => {
                let _ = self.recovery.abort_pre_journal(&reservation);
                return Err(error);
            }
        };
        let selected_paths = match effective_selected_paths(kind, &snapshot, &normalized) {
            Ok(paths) => paths,
            Err(error) => {
                let _ = self.recovery.abort_pre_journal(&reservation);
                return Err(error);
            }
        };
        let snapshot = if selected_paths != normalized {
            match self
                .capture(kind, repository.clone(), selected_paths.clone())
                .await
            {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    let _ = self.recovery.abort_pre_journal(&reservation);
                    return Err(error);
                }
            }
        } else {
            snapshot
        };
        if let Err(error) = validate_preflight(kind, &snapshot, &selected_paths, message) {
            let _ = self.recovery.abort_pre_journal(&reservation);
            return Err(error);
        }
        if snapshot.hash != expected_snapshot_hash {
            let _ = self.recovery.abort_pre_journal(&reservation);
            return Err(LocalWriteError::snapshot_stale());
        }
        if cancellation.is_cancelled() {
            let _ = self.recovery.abort_pre_journal(&reservation);
            return Ok(cancelled_result(operation_id, kind, &selected_paths));
        }

        let process = match self
            .port
            .build_process(kind, &repository, &selected_paths, message)
        {
            Ok(process) => process,
            Err(error) => {
                let _ = self.recovery.abort_pre_journal(&reservation);
                return Err(error);
            }
        };
        if let Err(error) = self.recovery.mark_prepare_started(&reservation) {
            return Err(map_admission_error(error));
        }

        let baseline = HealthBaseline::from_snapshot(&snapshot);
        let payload = RecoveryPayload {
            worktree_key: Some(repository.keys.worktree_key.clone()),
            paths: selected_paths.clone(),
            ..RecoveryPayload::default()
        };
        let request = DurableLaunchRequest {
            operation_id: operation_id.to_owned(),
            repository_key: repository.keys.repository_key.clone(),
            kind: kind.recovery_kind(),
            baseline: baseline.clone().into_recovery_baseline(),
            payload,
            process,
        };
        let mut job = match self
            .recovery
            .launch_reserved(&reservation, &self.launcher, request)
            .await
        {
            Ok(job) => job,
            Err(error) => return Err(map_admission_launch_error(error)),
        };

        let timeout = GitExecutionProfile::LocalWrite.timeout();
        let wait_result = job.wait_for_completion(timeout, Some(&cancellation));
        let confirmation = match job.confirm_and_terminate_process() {
            Ok(confirmation) => confirmation,
            Err(error) => {
                let requirements = vec![recovery_requirement(
                    "process_termination_unconfirmed",
                    "Process termination could not be confirmed; recovery verification is required",
                )];
                let _ = job
                    .block_without_confirmation(OperationOutcome::Unconfirmed, requirements)
                    .await;
                let _ = self.recovery.refresh_from_journal().await;
                return Err(LocalWriteError::outcome_unconfirmed().with_reason(error.message));
            }
        };

        let post_snapshot = match self
            .capture(kind, repository.clone(), selected_paths.clone())
            .await
        {
            Ok(snapshot) => snapshot,
            Err(error) => {
                let resolution = unconfirmed_resolution(&confirmation);
                let _ = self
                    .recovery
                    .complete_admitted_job(
                        &repository.keys.repository_key,
                        operation_id,
                        job,
                        OperationOutcome::Unconfirmed,
                        resolution,
                    )
                    .await;
                return Err(LocalWriteError::outcome_unconfirmed()
                    .with_reason(error.reason().unwrap_or("post-operation snapshot failed")));
            }
        };

        let verification = verify_operation(
            kind,
            &snapshot,
            &post_snapshot,
            &selected_paths,
            &baseline,
            &wait_result,
            message,
        );
        if verification.outcome == LocalWriteOutcome::Unconfirmed {
            let resolution = unconfirmed_resolution(&confirmation);
            let _ = self
                .recovery
                .complete_admitted_job(
                    &repository.keys.repository_key,
                    operation_id,
                    job,
                    OperationOutcome::Unconfirmed,
                    resolution,
                )
                .await;
            return Ok(WriteOperationResult {
                operation_id: operation_id.to_owned(),
                kind,
                outcome: LocalWriteOutcome::Unconfirmed,
                recovery_required: true,
                changed_paths: verification.changed_paths,
                unchanged_paths: verification.unchanged_paths,
                commit_oid: None,
                error_code: Some("WRITE_OUTCOME_UNCONFIRMED".to_owned()),
            });
        }

        let outcome = verification.outcome;
        let classification = outcome
            .classification()
            .ok_or_else(|| LocalWriteError::internal("terminal outcome lacks classification"))?;
        let verified_at = now_unix_ms();
        let observed_worktree_fingerprint = selected_worktree_fingerprint(&post_snapshot);
        let evidence = LocalWriteEvidence {
            schema_version: LOCAL_WRITE_EVIDENCE_SCHEMA_VERSION,
            operation_id: operation_id.to_owned(),
            repository_key: repository.keys.repository_key.clone(),
            worktree_key: repository.keys.worktree_key.clone(),
            kind: kind.recovery_kind(),
            selected_paths: selected_paths.clone(),
            baseline_snapshot_hash: snapshot.hash.clone(),
            observed_snapshot_hash: post_snapshot.hash.clone(),
            head_before: snapshot.data.head_oid.clone(),
            head_after: post_snapshot.data.head_oid.clone(),
            head_ref_before: snapshot.data.head_ref.clone(),
            head_ref_after: post_snapshot.data.head_ref.clone(),
            index_before: snapshot.hash_index_only(),
            index_after: post_snapshot.hash_index_only(),
            worktree_before: selected_worktree_fingerprint(&snapshot),
            worktree_after: observed_worktree_fingerprint,
            expected_postconditions: verification.expected_postconditions.clone(),
            confirmation_ref: LocalWriteConfirmationRef::from_confirmation(&confirmation),
            terminal_outcome: outcome.to_operation_outcome(),
            classification,
            lock_artifacts_present: post_snapshot.locks_present(),
            unexpected_mutation_detected: verification.unexpected_mutation,
            path_results: verification.path_results.clone(),
            commit_verification: verification.commit_verification.clone(),
            verified_at,
        };
        let evidence_json = evidence.to_json().map_err(LocalWriteError::internal)?;
        let local = crate::domain::recovery::LocalRecoveryVerification {
            operation_id: operation_id.to_owned(),
            repository_key: repository.keys.repository_key.clone(),
            kind: kind.recovery_kind(),
            baseline_snapshot_hash: snapshot.hash.clone(),
            observed_snapshot_hash: post_snapshot.hash.clone(),
            head_before: snapshot.data.head_oid.clone(),
            head_after: post_snapshot.data.head_oid.clone(),
            index_before: evidence.index_before.clone(),
            index_after: evidence.index_after.clone(),
            worktree_before: evidence.worktree_before.clone(),
            worktree_after: evidence.worktree_after.clone(),
            selected_paths: selected_paths.clone(),
            evidence_json,
            classification,
            verified_at,
        };
        let resolution = RecoveryResolution {
            classification,
            process_confirmation: confirmation,
            local: Some(local),
            remote: None,
            verified_at,
        };
        match self
            .recovery
            .complete_admitted_job(
                &repository.keys.repository_key,
                operation_id,
                job,
                outcome.to_operation_outcome(),
                resolution,
            )
            .await
        {
            Ok(()) => Ok(WriteOperationResult {
                operation_id: operation_id.to_owned(),
                kind,
                outcome,
                recovery_required: false,
                changed_paths: verification.changed_paths,
                unchanged_paths: verification.unchanged_paths,
                commit_oid: verification.commit_oid,
                error_code: None,
            }),
            Err(_) => Err(match outcome {
                LocalWriteOutcome::Unconfirmed => LocalWriteError::outcome_unconfirmed(),
                _ => LocalWriteError::admission_uncertain(),
            }),
        }
    }

    async fn capture(
        &self,
        _kind: LocalWriteKind,
        repository: ResolvedRepository,
        paths: Vec<String>,
    ) -> Result<RepositorySnapshot, LocalWriteError> {
        let port = Arc::clone(&self.port);
        let data = tokio::task::spawn_blocking(move || port.capture_snapshot(&repository, &paths))
            .await
            .map_err(|_| LocalWriteError::internal("snapshot task failed"))??;
        Ok(snapshot_from_data(data))
    }
}

#[derive(Debug, Clone)]
struct HealthBaseline {
    snapshot_hash: String,
    head_oid: Option<String>,
    head_ref: Option<String>,
    index_fingerprint: String,
    worktree_fingerprint: String,
}

impl HealthBaseline {
    fn from_snapshot(snapshot: &RepositorySnapshot) -> Self {
        Self {
            snapshot_hash: snapshot.hash.clone(),
            head_oid: snapshot.data.head_oid.clone(),
            head_ref: snapshot.data.head_ref.clone(),
            index_fingerprint: snapshot.hash_index_only(),
            worktree_fingerprint: selected_worktree_fingerprint(snapshot),
        }
    }

    fn into_recovery_baseline(self) -> RecoveryBaseline {
        RecoveryBaseline {
            snapshot_hash: self.snapshot_hash,
            generation: 1,
            head_oid: self.head_oid,
            head_ref: self.head_ref,
            index_fingerprint: Some(self.index_fingerprint),
            worktree_fingerprint: Some(self.worktree_fingerprint),
        }
    }
}

#[derive(Debug, Clone)]
struct VerificationResult {
    outcome: LocalWriteOutcome,
    path_results: Vec<PathVerificationEvidence>,
    expected_postconditions: Vec<String>,
    commit_verification: Option<CommitVerificationEvidence>,
    unexpected_mutation: bool,
    changed_paths: Vec<String>,
    unchanged_paths: Vec<String>,
    commit_oid: Option<String>,
}

fn normalize_request_paths(
    kind: LocalWriteKind,
    paths: &[String],
) -> Result<Vec<String>, LocalWriteError> {
    if kind == LocalWriteKind::Commit {
        if !paths.is_empty() {
            return Err(LocalWriteError::invalid_request(
                "commit does not accept path arguments",
            ));
        }
        return Ok(Vec::new());
    }
    if paths.is_empty() || paths.len() > MAX_LOCAL_WRITE_PATHS {
        return Err(LocalWriteError::invalid_request(
            "path count is outside supported bounds",
        ));
    }
    let mut total_chars = 0_usize;
    let mut seen = BTreeSet::new();
    for raw in paths {
        let parsed = RepoPath::parse(raw)
            .map_err(|_| LocalWriteError::invalid_request("invalid repository path"))?;
        total_chars = total_chars.saturating_add(parsed.as_str().len());
        if total_chars > MAX_LOCAL_WRITE_PATH_CHARS {
            return Err(LocalWriteError::invalid_request(
                "total selected path size exceeds supported bounds",
            ));
        }
        if !seen.insert(parsed.as_str().to_owned()) {
            return Err(LocalWriteError::invalid_request("duplicate path"));
        }
    }
    Ok(seen.into_iter().collect())
}

fn validate_commit_message(message: &str) -> Result<(), LocalWriteError> {
    if message.is_empty()
        || message.len() > MAX_COMMIT_MESSAGE_BYTES
        || message.contains('\0')
        || message.trim().is_empty()
    {
        return Err(LocalWriteError::invalid_message());
    }
    Ok(())
}

pub(crate) fn snapshot_from_data(data: SnapshotData) -> RepositorySnapshot {
    let hash = compute_snapshot_hash(&data);
    RepositorySnapshot { data, hash }
}

fn compute_snapshot_hash(data: &SnapshotData) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"ezgitgui-local-write-snapshot-v1\0");
    hasher.update(data.keys.repository_key.as_bytes());
    hasher.update([0]);
    hasher.update(data.keys.worktree_key.as_bytes());
    hasher.update([0]);
    hash_option(&mut hasher, data.head_oid.as_deref());
    hash_option(&mut hasher, data.head_ref.as_deref());
    hasher.update([data.lock_artifacts_present as u8]);
    hash_index_entries(&mut hasher, &data.index_entries);
    hash_index_entries(&mut hasher, &data.head_tree_entries);
    for path in &data.selected {
        hasher.update(b"P");
        hasher.update(path.path.as_bytes());
        hasher.update([0]);
        hasher.update(path.index_status.as_bytes());
        hasher.update([0]);
        hasher.update(path.worktree_status.as_bytes());
        hasher.update([0]);
        hash_index_entries(&mut hasher, &path.index_entries);
        match &path.worktree {
            WorktreeDigest::Missing => hasher.update(b"M"),
            WorktreeDigest::Regular(digest) => {
                hasher.update(b"R");
                hasher.update(digest.as_bytes());
            }
        }
    }
    hex_encode(&hasher.finalize())
}

fn hash_option(hasher: &mut Sha256, value: Option<&str>) {
    match value {
        Some(value) => {
            hasher.update([1]);
            hasher.update(value.as_bytes());
        }
        None => hasher.update([0]),
    }
    hasher.update([0]);
}

fn hash_index_entries(hasher: &mut Sha256, entries: &[IndexEntryRecord]) {
    hasher.update((entries.len() as u64).to_be_bytes());
    for entry in entries {
        hasher.update(entry.mode.as_bytes());
        hasher.update([0]);
        hasher.update(entry.oid.as_bytes());
        hasher.update([0]);
        hasher.update([entry.stage]);
        hasher.update(entry.path.as_bytes());
        hasher.update([0]);
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut output, "{byte:02x}");
    }
    output
}

impl RepositorySnapshot {
    pub(crate) fn hash_index_only(&self) -> String {
        let mut hasher = Sha256::new();
        hash_index_entries(&mut hasher, &self.data.index_entries);
        hex_encode(&hasher.finalize())
    }

    fn head_tree_fingerprint(&self) -> String {
        let mut hasher = Sha256::new();
        hash_index_entries(&mut hasher, &self.data.head_tree_entries);
        hex_encode(&hasher.finalize())
    }
}

pub(crate) fn selected_worktree_fingerprint(snapshot: &RepositorySnapshot) -> String {
    let mut hasher = Sha256::new();
    for entry in &snapshot.data.selected {
        hasher.update(entry.path.as_bytes());
        hasher.update([0]);
        match &entry.worktree {
            WorktreeDigest::Missing => hasher.update(b"M"),
            WorktreeDigest::Regular(digest) => {
                hasher.update(b"R");
                hasher.update(digest.as_bytes());
            }
        }
        hasher.update([0]);
    }
    hex_encode(&hasher.finalize())
}

fn effective_selected_paths(
    kind: LocalWriteKind,
    snapshot: &RepositorySnapshot,
    requested: &[String],
) -> Result<Vec<String>, LocalWriteError> {
    if kind != LocalWriteKind::Commit {
        return Ok(requested.to_vec());
    }
    let index: BTreeMap<&str, &IndexEntryRecord> = snapshot
        .data
        .index_entries
        .iter()
        .filter(|entry| entry.stage == 0)
        .map(|entry| (entry.path.as_str(), entry))
        .collect();
    let head: BTreeMap<&str, &IndexEntryRecord> = snapshot
        .data
        .head_tree_entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry))
        .collect();
    let mut paths = BTreeSet::new();
    for (path, entry) in &index {
        if head
            .get(path)
            .is_none_or(|old| old.mode != entry.mode || old.oid != entry.oid)
        {
            paths.insert((*path).to_owned());
        }
    }
    for path in head.keys() {
        if !index.contains_key(path) {
            paths.insert((*path).to_owned());
        }
    }
    let paths: Vec<String> = paths.into_iter().collect();
    if paths.is_empty() {
        return Err(LocalWriteError::nothing_to_commit());
    }
    if paths.len() > MAX_LOCAL_WRITE_PATHS {
        return Err(LocalWriteError::invalid_request(
            "staged change set exceeds supported bounds",
        ));
    }
    Ok(paths)
}

fn validate_preflight(
    kind: LocalWriteKind,
    snapshot: &RepositorySnapshot,
    paths: &[String],
    message: Option<&str>,
) -> Result<(), LocalWriteError> {
    if snapshot.locks_present() {
        return Err(LocalWriteError::lock_artifacts());
    }
    match kind {
        LocalWriteKind::Stage => validate_stage_preflight(snapshot, paths),
        LocalWriteKind::Unstage => validate_unstage_preflight(snapshot, paths),
        LocalWriteKind::Commit => validate_commit_preflight(snapshot, paths, message),
    }
}

fn validate_stage_preflight(
    snapshot: &RepositorySnapshot,
    paths: &[String],
) -> Result<(), LocalWriteError> {
    for path in paths {
        let state = snapshot
            .selected_path(path)
            .ok_or_else(|| LocalWriteError::invalid_request("path snapshot is missing"))?;
        if state.index_status == "unmerged" || state.worktree_status == "unmerged" {
            return Err(LocalWriteError::unmerged());
        }
        for entry in &state.index_entries {
            if entry.stage != 0 || !is_supported_regular_mode(&entry.mode) {
                return Err(LocalWriteError::unsupported_path());
            }
        }
        match state.worktree_status.as_str() {
            "untracked" => {
                if !state.index_entries.is_empty()
                    || state.worktree_status == "ignored"
                    || matches!(state.worktree, WorktreeDigest::Missing)
                    || !matches!(state.worktree, WorktreeDigest::Regular(_))
                {
                    return Err(LocalWriteError::unsupported_path());
                }
            }
            "modified" | "deleted" => {
                if state.index_entries.is_empty() {
                    return Err(LocalWriteError::unsupported_path());
                }
                if state.worktree_status == "deleted"
                    && !matches!(state.worktree, WorktreeDigest::Missing)
                {
                    return Err(LocalWriteError::snapshot_stale());
                }
            }
            "type_changed" => return Err(LocalWriteError::unsupported_path()),
            "unmerged" => return Err(LocalWriteError::unmerged()),
            _ => return Err(LocalWriteError::nothing_to_stage()),
        }
    }
    Ok(())
}

fn validate_unstage_preflight(
    snapshot: &RepositorySnapshot,
    paths: &[String],
) -> Result<(), LocalWriteError> {
    if snapshot.head_oid().is_none() {
        return Err(LocalWriteError::unborn_unstage());
    }
    for path in paths {
        let state = snapshot
            .selected_path(path)
            .ok_or_else(|| LocalWriteError::invalid_request("path snapshot is missing"))?;
        if state.index_status == "unmerged" || state.worktree_status == "unmerged" {
            return Err(LocalWriteError::unmerged());
        }
        let staged = matches!(
            state.index_status.as_str(),
            "modified" | "added" | "deleted" | "renamed"
        );
        if !staged {
            let rename_source = snapshot
                .data
                .head_tree_entries
                .iter()
                .any(|entry| entry.path == *path)
                && paths.iter().any(|other| {
                    snapshot
                        .selected_path(other)
                        .is_some_and(|state| state.index_status == "renamed")
                });
            if !rename_source {
                return Err(LocalWriteError::nothing_to_unstage());
            }
        }
        for entry in &state.index_entries {
            if entry.stage != 0 || !is_supported_regular_mode(&entry.mode) {
                return Err(LocalWriteError::unsupported_path());
            }
        }
        if state.index_status == "renamed"
            && !paths.iter().any(|other| {
                other != path
                    && snapshot
                        .data
                        .head_tree_entries
                        .iter()
                        .any(|entry| entry.path == *other)
            })
        {
            return Err(LocalWriteError::unsupported_path());
        }
    }
    Ok(())
}

fn validate_commit_preflight(
    snapshot: &RepositorySnapshot,
    paths: &[String],
    message: Option<&str>,
) -> Result<(), LocalWriteError> {
    validate_commit_message(message.unwrap_or(""))?;
    if paths.is_empty() {
        return Err(LocalWriteError::nothing_to_commit());
    }
    for entry in &snapshot.data.index_entries {
        if entry.stage != 0 {
            return Err(LocalWriteError::unmerged());
        }
        if !is_supported_regular_mode(&entry.mode) {
            return Err(LocalWriteError::unsupported_path());
        }
    }
    if snapshot.head_oid().is_some()
        && snapshot.hash_index_only() == snapshot.head_tree_fingerprint()
    {
        return Err(LocalWriteError::nothing_to_commit());
    }
    if snapshot.head_oid().is_none() && snapshot.data.index_entries.is_empty() {
        return Err(LocalWriteError::nothing_to_commit());
    }
    Ok(())
}

fn is_supported_regular_mode(mode: &str) -> bool {
    matches!(mode, "100644" | "100755")
}

fn path_state_for(status_index: &str, status_worktree: &str) -> LocalWritePathState {
    if status_index == "unmerged" || status_worktree == "unmerged" {
        LocalWritePathState::Unmerged
    } else if status_worktree == "untracked" {
        LocalWritePathState::Untracked
    } else if status_worktree == "type_changed" || status_index == "type_changed" {
        LocalWritePathState::TypeChanged
    } else if status_worktree == "deleted" {
        LocalWritePathState::Deleted
    } else if status_worktree == "modified" {
        LocalWritePathState::Modified
    } else if status_index == "added" {
        LocalWritePathState::Added
    } else if status_index == "deleted" {
        LocalWritePathState::Deleted
    } else if status_index == "renamed" {
        LocalWritePathState::Renamed
    } else if status_index == "copied" {
        LocalWritePathState::Copied
    } else {
        LocalWritePathState::Clean
    }
}

fn stage0_entry<'a>(snapshot: &'a RepositorySnapshot, path: &str) -> Option<&'a IndexEntryRecord> {
    snapshot
        .data
        .index_entries
        .iter()
        .find(|entry| entry.path == path && entry.stage == 0)
}

fn head_entry<'a>(snapshot: &'a RepositorySnapshot, path: &str) -> Option<&'a IndexEntryRecord> {
    snapshot
        .data
        .head_tree_entries
        .iter()
        .find(|entry| entry.path == path)
}

#[allow(clippy::too_many_arguments)]
fn verify_operation(
    kind: LocalWriteKind,
    before: &RepositorySnapshot,
    after: &RepositorySnapshot,
    selected_paths: &[String],
    baseline: &HealthBaseline,
    wait_result: &Result<crate::application::durable_launch::ProcessWaitOutcome, ProcessWaitError>,
    _message: Option<&str>,
) -> VerificationResult {
    let locks_present = after.locks_present();
    let (exit_code, wait_cancelled, wait_timed_out) = match wait_result {
        Ok(outcome) => (Some(outcome.exit_code), false, false),
        Err(error) => (None, error.cancelled, error.timed_out),
    };
    match kind {
        LocalWriteKind::Stage => verify_stage(
            before,
            after,
            selected_paths,
            locks_present,
            exit_code,
            wait_cancelled,
            wait_timed_out,
        ),
        LocalWriteKind::Unstage => verify_unstage(
            before,
            after,
            selected_paths,
            locks_present,
            exit_code,
            wait_cancelled,
            wait_timed_out,
        ),
        LocalWriteKind::Commit => verify_commit(
            before,
            after,
            selected_paths,
            baseline,
            locks_present,
            exit_code,
            wait_cancelled,
            wait_timed_out,
        ),
    }
}

fn verify_stage(
    before: &RepositorySnapshot,
    after: &RepositorySnapshot,
    paths: &[String],
    locks_present: bool,
    exit_code: Option<u32>,
    cancelled: bool,
    timed_out: bool,
) -> VerificationResult {
    let mut results = Vec::with_capacity(paths.len());
    let mut expected = Vec::with_capacity(paths.len());
    let mut unexpected = false;
    let head_unchanged =
        before.head_oid() == after.head_oid() && before.head_ref() == after.head_ref();
    let other_index_unchanged =
        index_entries_excluding(before, paths) == index_entries_excluding(after, paths);
    if !head_unchanged || !other_index_unchanged {
        unexpected = true;
    }
    for path in paths {
        let b = before.selected_path(path);
        let a = after.selected_path(path);
        let (Some(b), Some(a)) = (b, a) else {
            unexpected = true;
            continue;
        };
        let before_state = path_state_for(&b.index_status, &b.worktree_status);
        let after_state = path_state_for(&a.index_status, &a.worktree_status);
        let worktree_unchanged = b.worktree == a.worktree;
        if !worktree_unchanged {
            unexpected = true;
        }
        let baseline_entry = b.index_entries.iter().find(|entry| entry.stage == 0);
        let after_entry = a.index_entries.iter().find(|entry| entry.stage == 0);
        let after_has_conflict = a.index_entries.iter().any(|entry| entry.stage != 0);
        let processed = if !worktree_unchanged || after_has_conflict {
            false
        } else if b.worktree_status == "untracked" {
            let _ = baseline_entry;
            after_entry.is_some() && a.worktree_status == "none"
        } else if b.worktree_status == "deleted" {
            after_entry.is_none()
        } else {
            after_entry.is_some()
                && (baseline_entry.is_none()
                    || baseline_entry.is_some_and(|old| {
                        after_entry.is_some_and(|new| old.mode != new.mode || old.oid != new.oid)
                    }))
                && a.worktree_status == "none"
        };
        let expected_condition = match b.worktree_status.as_str() {
            "untracked" => "selected untracked file staged as regular entry",
            "deleted" => "selected tracked deletion staged",
            _ => "selected tracked worktree change staged",
        };
        expected.push(expected_condition.to_owned());
        results.push(PathVerificationEvidence {
            path: path.clone(),
            processed,
            before_state,
            after_state,
            before_index_oid: b.index_entries.first().map(|entry| entry.oid.clone()),
            after_index_oid: a.index_entries.first().map(|entry| entry.oid.clone()),
            before_worktree_digest: b.worktree.as_option_string(),
            after_worktree_digest: a.worktree.as_option_string(),
            expected_postcondition: expected_condition.to_owned(),
        });
    }
    let processed_count = results.iter().filter(|item| item.processed).count();
    let outcome = if locks_present || unexpected {
        LocalWriteOutcome::Unconfirmed
    } else if processed_count == results.len() && !results.is_empty() {
        LocalWriteOutcome::Succeeded
    } else if processed_count > 0 {
        LocalWriteOutcome::PartiallySucceeded
    } else if cancelled {
        LocalWriteOutcome::Cancelled
    } else if timed_out || exit_code.is_some_and(|code| code != 0) {
        LocalWriteOutcome::Failed
    } else {
        LocalWriteOutcome::Unconfirmed
    };
    if outcome == LocalWriteOutcome::Unconfirmed {
        return unconfirmed_result(results, expected, unexpected || locks_present);
    }
    build_verification_result(outcome, results, expected, None, unexpected, None)
}

fn verify_unstage(
    before: &RepositorySnapshot,
    after: &RepositorySnapshot,
    paths: &[String],
    locks_present: bool,
    exit_code: Option<u32>,
    cancelled: bool,
    timed_out: bool,
) -> VerificationResult {
    let mut results = Vec::with_capacity(paths.len());
    let mut expected = Vec::with_capacity(paths.len());
    let mut unexpected = false;
    let head_unchanged =
        before.head_oid() == after.head_oid() && before.head_ref() == after.head_ref();
    let other_index_unchanged =
        index_entries_excluding(before, paths) == index_entries_excluding(after, paths);
    if !head_unchanged || !other_index_unchanged {
        unexpected = true;
    }
    for path in paths {
        let (Some(b), Some(a)) = (before.selected_path(path), after.selected_path(path)) else {
            unexpected = true;
            continue;
        };
        let before_state = path_state_for(&b.index_status, &b.worktree_status);
        let after_state = path_state_for(&a.index_status, &a.worktree_status);
        let worktree_unchanged = b.worktree == a.worktree;
        if !worktree_unchanged {
            unexpected = true;
        }
        let after_index = stage0_entry(after, path);
        let head_index = head_entry(before, path);
        let index_restored = match (after_index, head_index) {
            (Some(current), Some(expected)) => {
                current.mode == expected.mode && current.oid == expected.oid
            }
            (None, None) => true,
            _ => false,
        };
        let processed = worktree_unchanged
            && index_restored
            && {
                let before_index = stage0_entry(before, path);
                before_index != after_index || b.index_status != "none"
            }
            && a.index_status == "none";
        let expected_condition = if head_index.is_some() {
            "selected path index restored to HEAD without worktree mutation"
        } else {
            "selected staged new path removed from index without worktree mutation"
        };
        expected.push(expected_condition.to_owned());
        results.push(PathVerificationEvidence {
            path: path.clone(),
            processed,
            before_state,
            after_state,
            before_index_oid: b.index_entries.first().map(|entry| entry.oid.clone()),
            after_index_oid: a.index_entries.first().map(|entry| entry.oid.clone()),
            before_worktree_digest: b.worktree.as_option_string(),
            after_worktree_digest: a.worktree.as_option_string(),
            expected_postcondition: expected_condition.to_owned(),
        });
    }
    let processed_count = results.iter().filter(|item| item.processed).count();
    let outcome = if locks_present || unexpected {
        LocalWriteOutcome::Unconfirmed
    } else if processed_count == results.len() && !results.is_empty() {
        LocalWriteOutcome::Succeeded
    } else if processed_count > 0 {
        LocalWriteOutcome::PartiallySucceeded
    } else if cancelled {
        LocalWriteOutcome::Cancelled
    } else if timed_out || exit_code.is_some_and(|code| code != 0) {
        LocalWriteOutcome::Failed
    } else {
        LocalWriteOutcome::Unconfirmed
    };
    if outcome == LocalWriteOutcome::Unconfirmed {
        return unconfirmed_result(results, expected, unexpected || locks_present);
    }
    build_verification_result(outcome, results, expected, None, unexpected, None)
}

#[allow(clippy::too_many_arguments)]
fn verify_commit(
    before: &RepositorySnapshot,
    after: &RepositorySnapshot,
    paths: &[String],
    _baseline: &HealthBaseline,
    locks_present: bool,
    exit_code: Option<u32>,
    cancelled: bool,
    timed_out: bool,
) -> VerificationResult {
    let mut results = Vec::with_capacity(paths.len());
    let mut expected = Vec::with_capacity(paths.len());
    for path in paths {
        let Some(b) = before.selected_path(path) else {
            continue;
        };
        let Some(a) = after.selected_path(path) else {
            continue;
        };
        let before_state = path_state_for(&b.index_status, &b.worktree_status);
        let after_state = path_state_for(&a.index_status, &a.worktree_status);
        expected.push("staged tree entry included in exact commit tree".to_owned());
        results.push(PathVerificationEvidence {
            path: path.clone(),
            processed: true,
            before_state,
            after_state,
            before_index_oid: b.index_entries.first().map(|entry| entry.oid.clone()),
            after_index_oid: a.index_entries.first().map(|entry| entry.oid.clone()),
            before_worktree_digest: b.worktree.as_option_string(),
            after_worktree_digest: a.worktree.as_option_string(),
            expected_postcondition: "staged tree entry included in exact commit tree".to_owned(),
        });
    }
    let head_before = before.head_oid();
    let head_after = after.head_oid();
    let commit_created = match (head_before, head_after) {
        (Some(old), Some(new)) => old != new,
        (None, Some(_)) => true,
        _ => false,
    };
    let index_unchanged = before.hash_index_only() == after.hash_index_only();
    let expected_tree_fingerprint = before.hash_index_only();
    let commit_tree_fingerprint = after.head_tree_fingerprint();
    let tree_matches = commit_created
        && expected_tree_fingerprint == commit_tree_fingerprint
        && !before.data.index_entries.is_empty();
    let parent_matches = if commit_created {
        match after.data.head_commit.as_ref() {
            Some(meta) => match head_before {
                Some(old) => meta.parents == [old.to_owned()],
                None => meta.parents.is_empty(),
            },
            None => false,
        }
    } else {
        false
    };
    let head_ref_unchanged = before.head_ref() == after.head_ref();
    let commit_oid = if commit_created {
        head_after.map(ToOwned::to_owned)
    } else {
        None
    };
    let commit_verification = if commit_created {
        Some(CommitVerificationEvidence {
            commit_oid: commit_oid.clone().unwrap_or_default(),
            parent_oids: after
                .data
                .head_commit
                .as_ref()
                .map(|meta| meta.parents.clone())
                .unwrap_or_default(),
            expected_tree_fingerprint,
            commit_tree_fingerprint,
            parent_matches_expected: parent_matches,
            tree_matches_expected: tree_matches,
            head_ref_unchanged,
            index_unchanged,
            hook_exit_warning: exit_code.is_some_and(|code| code != 0),
        })
    } else {
        None
    };
    let exact_commit = commit_created
        && parent_matches
        && tree_matches
        && head_ref_unchanged
        && index_unchanged
        && !locks_present;
    let unexpected = locks_present
        || (commit_created && !exact_commit)
        || (!commit_created && !index_unchanged)
        || (!commit_created && !head_ref_unchanged);
    let outcome = if exact_commit {
        LocalWriteOutcome::Succeeded
    } else if commit_created || unexpected {
        LocalWriteOutcome::Unconfirmed
    } else if cancelled {
        LocalWriteOutcome::Cancelled
    } else if timed_out || exit_code.is_some_and(|code| code != 0) {
        LocalWriteOutcome::Failed
    } else {
        LocalWriteOutcome::Unconfirmed
    };
    if outcome == LocalWriteOutcome::Unconfirmed {
        let mut result = unconfirmed_result(results, expected, true);
        result.commit_verification = commit_verification;
        return result;
    }
    let results = if outcome == LocalWriteOutcome::Succeeded {
        results
    } else {
        results
            .into_iter()
            .map(|mut item| {
                item.processed = false;
                item
            })
            .collect()
    };
    build_verification_result(
        outcome,
        results,
        expected,
        commit_verification,
        unexpected,
        commit_oid,
    )
}

fn build_verification_result(
    outcome: LocalWriteOutcome,
    path_results: Vec<PathVerificationEvidence>,
    expected_postconditions: Vec<String>,
    commit_verification: Option<CommitVerificationEvidence>,
    unexpected_mutation: bool,
    commit_oid: Option<String>,
) -> VerificationResult {
    let changed_paths = path_results
        .iter()
        .filter(|item| item.processed)
        .map(|item| item.path.clone())
        .collect();
    let unchanged_paths = path_results
        .iter()
        .filter(|item| !item.processed)
        .map(|item| item.path.clone())
        .collect();
    VerificationResult {
        outcome,
        path_results,
        expected_postconditions,
        commit_verification,
        unexpected_mutation,
        changed_paths,
        unchanged_paths,
        commit_oid,
    }
}

fn unconfirmed_result(
    path_results: Vec<PathVerificationEvidence>,
    expected_postconditions: Vec<String>,
    unexpected_mutation: bool,
) -> VerificationResult {
    let unchanged_paths = path_results.iter().map(|item| item.path.clone()).collect();
    VerificationResult {
        outcome: LocalWriteOutcome::Unconfirmed,
        path_results,
        expected_postconditions,
        commit_verification: None,
        unexpected_mutation,
        changed_paths: Vec::new(),
        unchanged_paths,
        commit_oid: None,
    }
}

fn index_entries_excluding(
    snapshot: &RepositorySnapshot,
    paths: &[String],
) -> Vec<IndexEntryRecord> {
    let excluded: BTreeSet<&str> = paths.iter().map(String::as_str).collect();
    snapshot
        .data
        .index_entries
        .iter()
        .filter(|entry| !excluded.contains(entry.path.as_str()))
        .cloned()
        .collect()
}

fn cancelled_result(
    operation_id: &str,
    kind: LocalWriteKind,
    paths: &[String],
) -> WriteOperationResult {
    WriteOperationResult {
        operation_id: operation_id.to_owned(),
        kind,
        outcome: LocalWriteOutcome::Cancelled,
        recovery_required: false,
        changed_paths: Vec::new(),
        unchanged_paths: paths.to_vec(),
        commit_oid: None,
        error_code: Some("GIT_CANCELLED".to_owned()),
    }
}

fn unconfirmed_resolution(confirmation: &ProcessConfirmation) -> RecoveryResolution {
    RecoveryResolution {
        classification: RecoveryClassification::Failed,
        process_confirmation: confirmation.clone(),
        local: None,
        remote: None,
        verified_at: now_unix_ms(),
    }
}

fn recovery_requirement(code: &str, message: &str) -> crate::domain::recovery::RecoveryRequirement {
    crate::domain::recovery::RecoveryRequirement::new(code, message)
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn map_admission_reserve_error(error: AdmissionError) -> LocalWriteError {
    match error {
        AdmissionError::Blocked(
            RepositoryAdmissionState::Starting { .. } | RepositoryAdmissionState::Recovering { .. },
        ) => LocalWriteError::repository_busy(),
        AdmissionError::Blocked(RepositoryAdmissionState::UncertainAdmission { .. }) => {
            LocalWriteError::admission_uncertain()
        }
        AdmissionError::Blocked(_) => LocalWriteError::recovery_blocked(),
        AdmissionError::Closing => LocalWriteError::invalid_request("application is closing"),
        AdmissionError::JournalUnavailable => LocalWriteError::recovery_blocked(),
        AdmissionError::ManualRecoveryInProgress | AdmissionError::ManualRecoveryStale => {
            LocalWriteError::recovery_inspection_in_progress()
        }
        _ => LocalWriteError::repository_busy(),
    }
}

fn map_admission_error(error: AdmissionError) -> LocalWriteError {
    match error {
        AdmissionError::JournalTimeout | AdmissionError::JournalFailed(_) => {
            LocalWriteError::admission_uncertain()
        }
        AdmissionError::Blocked(
            RepositoryAdmissionState::Starting { .. } | RepositoryAdmissionState::Recovering { .. },
        ) => LocalWriteError::repository_busy(),
        AdmissionError::Blocked(RepositoryAdmissionState::UncertainAdmission { .. }) => {
            LocalWriteError::admission_uncertain()
        }
        AdmissionError::Blocked(_) => LocalWriteError::recovery_blocked(),
        other => map_admission_reserve_error(other),
    }
}

fn map_admission_launch_error(error: AdmissionError) -> LocalWriteError {
    match error {
        AdmissionError::JournalTimeout | AdmissionError::JournalFailed(_) => {
            LocalWriteError::admission_uncertain()
        }
        AdmissionError::LaunchFailed(reason) => {
            LocalWriteError::outcome_unconfirmed().with_reason(reason)
        }
        other => map_admission_error(other),
    }
}

#[cfg(test)]
mod tests;
