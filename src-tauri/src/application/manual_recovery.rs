use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::application::git_process::GitExecutionProfile;
use crate::application::local_write::{
    selected_worktree_fingerprint, snapshot_from_data, LocalWriteError, LocalWriteInspectionPort,
    ResolvedRepository, WorktreeDigest,
};
use crate::application::recovery::{
    AdmissionError, ManualRecoveryReservation, RecoveryJournalStore, RecoveryService,
    RecoveryStoreError, DEFAULT_PREPARE_TIMEOUT,
};
use crate::domain::changes::RepoPath;
use crate::domain::local_write::{MAX_LOCAL_WRITE_PATHS, MAX_LOCAL_WRITE_PATH_CHARS};
use crate::domain::manual_recovery::{
    is_manual_launch_failure_eligible, ManualLaunchFailureEvidence, ManualPathIndexEntry,
    ManualPathObservation, ManualProcessConfirmationRef, ManualRecoveryAction,
    ManualRecoveryBaselineEvidence, ManualRecoveryObservedEvidence, ManualResolutionConfirmation,
    MANUAL_LAUNCH_FAILURE_EVIDENCE_SCHEMA_VERSION,
};
use crate::domain::recovery::{
    ConfirmationMethod, ConfirmedProcessState, LocalRecoveryVerification, OperationOutcome,
    OperationRecoveryKind, ProcessState, RecoveryClassification, RecoveryJournalEntry,
    RecoveryPhase, RecoveryResolution, RecoveryState, LAUNCH_FAILURE_VERIFICATION_REQUIRED,
};
use crate::errors::codes;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualRecoveryStatus {
    Resolved,
    StillBlocked,
    Uncertain,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualRecoveryOutcome {
    pub status: ManualRecoveryStatus,
    pub reason_code: Option<&'static str>,
}

impl ManualRecoveryOutcome {
    fn resolved() -> Self {
        Self {
            status: ManualRecoveryStatus::Resolved,
            reason_code: None,
        }
    }

    fn still_blocked(reason_code: &'static str) -> Self {
        Self {
            status: ManualRecoveryStatus::StillBlocked,
            reason_code: Some(reason_code),
        }
    }

    fn uncertain() -> Self {
        Self {
            status: ManualRecoveryStatus::Uncertain,
            reason_code: Some(codes::RECOVERY_RESOLUTION_UNCERTAIN),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualRecoveryError {
    code: &'static str,
    message: &'static str,
    retryable: bool,
    diagnostic: Option<String>,
}

impl ManualRecoveryError {
    fn new(
        code: &'static str,
        message: &'static str,
        retryable: bool,
        diagnostic: impl Into<String>,
    ) -> Self {
        Self {
            code,
            message,
            retryable,
            diagnostic: Some(diagnostic.into()),
        }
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

    pub fn diagnostic(&self) -> Option<&str> {
        self.diagnostic.as_deref()
    }

    fn from_resolution_error(error: LocalWriteError) -> Self {
        match error.code() {
            codes::GIT_EXECUTABLE_NOT_FOUND => Self::new(
                codes::GIT_EXECUTABLE_NOT_FOUND,
                "Git is not installed or could not be found.",
                false,
                error
                    .reason()
                    .unwrap_or("repository resolution failed")
                    .to_owned(),
            ),
            _ => Self::new(
                codes::GIT_REPOSITORY_INVALID,
                "The Git repository could not be validated.",
                false,
                error
                    .reason()
                    .unwrap_or("repository resolution failed")
                    .to_owned(),
            ),
        }
    }

    fn internal(diagnostic: impl Into<String>) -> Self {
        Self::new(
            codes::INTERNAL_ERROR,
            "The manual recovery operation could not be completed.",
            false,
            diagnostic,
        )
    }
}

enum InspectionFailure {
    Blocked(&'static str),
    Error(ManualRecoveryError),
}

#[derive(Clone)]
pub struct ManualRecoveryService {
    recovery: Arc<RecoveryService>,
    journal: Arc<dyn RecoveryJournalStore>,
    inspection: Arc<dyn LocalWriteInspectionPort>,
    db_timeout: Duration,
}

impl ManualRecoveryService {
    pub(crate) fn new(
        recovery: Arc<RecoveryService>,
        journal: Arc<dyn RecoveryJournalStore>,
        inspection: Arc<dyn LocalWriteInspectionPort>,
    ) -> Self {
        Self::with_timeouts(recovery, journal, inspection, DEFAULT_PREPARE_TIMEOUT)
    }

    fn with_timeouts(
        recovery: Arc<RecoveryService>,
        journal: Arc<dyn RecoveryJournalStore>,
        inspection: Arc<dyn LocalWriteInspectionPort>,
        db_timeout: Duration,
    ) -> Self {
        Self {
            recovery,
            journal,
            inspection,
            db_timeout,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_db_timeout(
        recovery: Arc<RecoveryService>,
        journal: Arc<dyn RecoveryJournalStore>,
        inspection: Arc<dyn LocalWriteInspectionPort>,
        db_timeout: Duration,
    ) -> Self {
        Self::with_timeouts(recovery, journal, inspection, db_timeout)
    }

    pub async fn resolve_manual_launch_failure(
        &self,
        repository_path: &Path,
        recovery_id: &str,
    ) -> Result<ManualRecoveryOutcome, ManualRecoveryError> {
        if recovery_id.is_empty()
            || recovery_id.len() > 512
            || recovery_id
                .chars()
                .any(|character| character.is_control() || character == '\0')
        {
            return Ok(ManualRecoveryOutcome::still_blocked(
                codes::RECOVERY_ENTRY_NOT_FOUND,
            ));
        }
        let started_at = now_unix_ms();
        let initial = self
            .resolve_repository(repository_path)
            .await
            .map_err(ManualRecoveryError::from_resolution_error)?;
        if self.recovery.refresh_from_journal().await.is_err() {
            return Ok(ManualRecoveryOutcome::uncertain());
        }
        let entry = match self.load_entry(recovery_id).await {
            Ok(Some(entry)) => entry,
            Ok(None) => {
                return Ok(ManualRecoveryOutcome::still_blocked(
                    codes::RECOVERY_ENTRY_NOT_FOUND,
                ))
            }
            Err(_) => return Ok(ManualRecoveryOutcome::uncertain()),
        };
        if let Err(reason) = entry_eligibility_reason(&entry) {
            return Ok(ManualRecoveryOutcome::still_blocked(reason));
        }
        if initial.keys.repository_key != entry.repository_key {
            return Ok(ManualRecoveryOutcome::still_blocked(
                codes::RECOVERY_IDENTITY_MISMATCH,
            ));
        }
        let expected_worktree = entry.payload.worktree_key.as_deref().unwrap_or_default();
        if initial.keys.worktree_key != expected_worktree {
            return Ok(ManualRecoveryOutcome::still_blocked(
                codes::RECOVERY_WORKTREE_MISMATCH,
            ));
        }
        let reservation = match self
            .recovery
            .try_reserve_manual_recovery(&entry.repository_key, recovery_id)
        {
            Ok(reservation) => reservation,
            Err(AdmissionError::ManualRecoveryInProgress) => {
                return Ok(ManualRecoveryOutcome::still_blocked(
                    codes::RECOVERY_INSPECTION_IN_PROGRESS,
                ))
            }
            Err(AdmissionError::Closing) => {
                return Ok(ManualRecoveryOutcome::still_blocked(
                    codes::RECOVERY_INSPECTION_IN_PROGRESS,
                ))
            }
            Err(_) => {
                return Ok(ManualRecoveryOutcome::still_blocked(
                    codes::RECOVERY_ENTRY_INELIGIBLE,
                ))
            }
        };
        let inspection_timeout = GitExecutionProfile::LocalWrite.timeout();
        let inspected = match tokio::time::timeout(
            inspection_timeout,
            self.inspect_under_reservation(repository_path, recovery_id, &reservation, started_at),
        )
        .await
        {
            Ok(result) => result,
            Err(_) => Err(InspectionFailure::Blocked(
                codes::RECOVERY_EVIDENCE_INSUFFICIENT,
            )),
        };
        let (entry, resolution) = match inspected {
            Ok(value) => value,
            Err(InspectionFailure::Blocked(reason)) => {
                let _ = self.recovery.abort_manual_recovery_before_db(&reservation);
                return Ok(ManualRecoveryOutcome::still_blocked(reason));
            }
            Err(InspectionFailure::Error(error)) => {
                let _ = self.recovery.abort_manual_recovery_before_db(&reservation);
                return Err(error);
            }
        };
        if self
            .recovery
            .validate_manual_recovery_reservation(&reservation)
            .is_err()
            || self
                .recovery
                .mark_manual_recovery_db_started(&reservation)
                .is_err()
        {
            let _ = self.recovery.abort_manual_recovery_before_db(&reservation);
            return Ok(ManualRecoveryOutcome::still_blocked(
                codes::RECOVERY_INSPECTION_IN_PROGRESS,
            ));
        }
        let db_result = tokio::time::timeout(
            self.db_timeout,
            self.journal
                .verify_and_resolve_manual_launch_failure_recovery_entry(
                    entry.operation_id.clone(),
                    resolution,
                ),
        )
        .await;
        match db_result {
            Ok(Ok(())) => {
                if self.recovery.refresh_from_journal().await.is_err() {
                    self.recovery
                        .mark_manual_recovery_uncertain(&reservation, "journal refresh failed");
                    return Ok(ManualRecoveryOutcome::uncertain());
                }
                let still_unresolved = self
                    .recovery
                    .entries_for_repository(&entry.repository_key)
                    .iter()
                    .any(|current| current.operation_id == entry.operation_id);
                self.recovery
                    .release_manual_recovery_reservation(&reservation);
                if still_unresolved {
                    Ok(ManualRecoveryOutcome::uncertain())
                } else {
                    Ok(ManualRecoveryOutcome::resolved())
                }
            }
            Ok(Err(RecoveryStoreError::OperationFailed(diagnostic))) => {
                tracing::warn!(
                    component = "application",
                    operation = "manual_recovery.resolve",
                    "manual recovery resolution was rejected by the database actor"
                );
                let refreshed = self.recovery.refresh_from_journal().await;
                let still_unresolved = self
                    .recovery
                    .entries_for_repository(&entry.repository_key)
                    .iter()
                    .any(|current| current.operation_id == entry.operation_id);
                if refreshed.is_ok() && still_unresolved {
                    self.recovery
                        .release_manual_recovery_reservation(&reservation);
                    Ok(ManualRecoveryOutcome::still_blocked(
                        codes::RECOVERY_EVIDENCE_INSUFFICIENT,
                    ))
                } else if refreshed.is_ok() && !still_unresolved {
                    self.recovery
                        .release_manual_recovery_reservation(&reservation);
                    Ok(ManualRecoveryOutcome::uncertain())
                } else {
                    self.recovery
                        .mark_manual_recovery_uncertain(&reservation, &diagnostic);
                    let _ = self.recovery.refresh_from_journal().await;
                    Ok(ManualRecoveryOutcome::uncertain())
                }
            }
            Ok(Err(error)) => {
                self.recovery
                    .mark_manual_recovery_uncertain(&reservation, &error.to_string());
                let _ = self.recovery.refresh_from_journal().await;
                Ok(ManualRecoveryOutcome::uncertain())
            }
            Err(_) => {
                self.recovery.mark_manual_recovery_uncertain(
                    &reservation,
                    "manual recovery resolution acknowledgement timed out",
                );
                let _ = self.recovery.refresh_from_journal().await;
                Ok(ManualRecoveryOutcome::uncertain())
            }
        }
    }

    async fn inspect_under_reservation(
        &self,
        repository_path: &Path,
        recovery_id: &str,
        reservation: &ManualRecoveryReservation,
        started_at: i64,
    ) -> Result<(RecoveryJournalEntry, RecoveryResolution), InspectionFailure> {
        let entry = self
            .load_entry(recovery_id)
            .await
            .map_err(|_| InspectionFailure::Blocked(codes::RECOVERY_EVIDENCE_INSUFFICIENT))?
            .ok_or(InspectionFailure::Blocked(codes::RECOVERY_ENTRY_NOT_FOUND))?;
        entry_eligibility_reason(&entry).map_err(InspectionFailure::Blocked)?;
        if entry.repository_key != reservation.repository_key()
            || entry.operation_id != reservation.target_operation_id()
        {
            return Err(InspectionFailure::Blocked(codes::RECOVERY_ENTRY_INELIGIBLE));
        }
        let paths = entry.payload.paths.clone();
        let expected_worktree =
            entry
                .payload
                .worktree_key
                .clone()
                .ok_or(InspectionFailure::Blocked(
                    codes::RECOVERY_EVIDENCE_INSUFFICIENT,
                ))?;
        let first_repo = self
            .resolve_and_check_repository(
                repository_path,
                &entry.repository_key,
                &expected_worktree,
            )
            .await?;
        let first_data = self.capture_snapshot(first_repo, paths.clone()).await?;
        let second_repo = self
            .resolve_and_check_repository(
                repository_path,
                &entry.repository_key,
                &expected_worktree,
            )
            .await?;
        let second_data = self.capture_snapshot(second_repo, paths.clone()).await?;
        let _ = self
            .resolve_and_check_repository(
                repository_path,
                &entry.repository_key,
                &expected_worktree,
            )
            .await?;
        let first = snapshot_from_data(first_data);
        let second = snapshot_from_data(second_data);
        if first.locks_present() || second.locks_present() {
            return Err(InspectionFailure::Blocked(
                codes::RECOVERY_LOCK_ARTIFACTS_PRESENT,
            ));
        }
        if first.hash != second.hash {
            return Err(InspectionFailure::Blocked(
                codes::RECOVERY_BASELINE_MISMATCH,
            ));
        }
        let baseline = ManualRecoveryBaselineEvidence::from_recovery_baseline(&entry.baseline)
            .ok_or(InspectionFailure::Blocked(
                codes::RECOVERY_EVIDENCE_INSUFFICIENT,
            ))?;
        let first_index = first.hash_index_only();
        let first_worktree = selected_worktree_fingerprint(&first);
        let baseline_index =
            entry
                .baseline
                .index_fingerprint
                .as_deref()
                .ok_or(InspectionFailure::Blocked(
                    codes::RECOVERY_EVIDENCE_INSUFFICIENT,
                ))?;
        let baseline_worktree =
            entry
                .baseline
                .worktree_fingerprint
                .as_deref()
                .ok_or(InspectionFailure::Blocked(
                    codes::RECOVERY_EVIDENCE_INSUFFICIENT,
                ))?;
        if first.hash != entry.baseline.snapshot_hash
            || first.data.head_oid != entry.baseline.head_oid
            || first.data.head_ref != entry.baseline.head_ref
            || first_index != baseline_index
            || first_worktree != baseline_worktree
            || first.data.keys.repository_key != entry.repository_key
            || first.data.keys.worktree_key != expected_worktree
            || first
                .data
                .selected
                .iter()
                .map(|item| item.path.clone())
                .collect::<Vec<_>>()
                != paths
        {
            return Err(InspectionFailure::Blocked(
                codes::RECOVERY_BASELINE_MISMATCH,
            ));
        }
        let path_observations = first
            .data
            .selected
            .iter()
            .map(|item| ManualPathObservation {
                path: item.path.clone(),
                index_status: item.index_status.clone(),
                worktree_status: item.worktree_status.clone(),
                index_entries: item
                    .index_entries
                    .iter()
                    .map(|entry| ManualPathIndexEntry {
                        mode: entry.mode.clone(),
                        oid: entry.oid.clone(),
                        stage: entry.stage,
                    })
                    .collect(),
                worktree_digest: match &item.worktree {
                    WorktreeDigest::Missing => None,
                    WorktreeDigest::Regular(digest) => Some(digest.clone()),
                },
            })
            .collect::<Vec<_>>();
        let observed_at = now_unix_ms().max(started_at);
        let verified_at = now_unix_ms().max(observed_at);
        let confirmation =
            entry
                .process_confirmation
                .as_ref()
                .ok_or(InspectionFailure::Blocked(
                    codes::RECOVERY_EVIDENCE_INSUFFICIENT,
                ))?;
        let evidence = ManualLaunchFailureEvidence {
            schema_version: MANUAL_LAUNCH_FAILURE_EVIDENCE_SCHEMA_VERSION,
            recovery_operation_id: entry.operation_id.clone(),
            manual_request_id: reservation.request_id().to_owned(),
            repository_key: entry.repository_key.clone(),
            worktree_key: expected_worktree,
            kind: entry.kind,
            process_confirmation_ref: ManualProcessConfirmationRef::from_confirmation(confirmation),
            baseline: baseline.clone(),
            observed: ManualRecoveryObservedEvidence {
                snapshot_hash: first.hash.clone(),
                head_oid: first.data.head_oid.clone(),
                head_ref: first.data.head_ref.clone(),
                index_fingerprint: first_index.clone(),
                worktree_fingerprint: first_worktree.clone(),
                lock_artifacts_present: false,
                unexpected_mutation_detected: false,
                selected_paths: paths.clone(),
                path_observations,
            },
            stable_snapshot_hashes: [first.hash.clone(), second.hash.clone()],
            manual_confirmation: ManualResolutionConfirmation {
                explicit_user_action: true,
                action: ManualRecoveryAction::ResolveLaunchFailure,
                request_id: reservation.request_id().to_owned(),
                initiated_at: started_at,
            },
            observed_at,
            verified_at,
        };
        let evidence_json = evidence
            .to_json()
            .map_err(ManualRecoveryError::internal)
            .map_err(InspectionFailure::Error)?;
        let local = LocalRecoveryVerification {
            operation_id: entry.operation_id.clone(),
            repository_key: entry.repository_key.clone(),
            kind: entry.kind,
            baseline_snapshot_hash: entry.baseline.snapshot_hash.clone(),
            observed_snapshot_hash: first.hash.clone(),
            head_before: entry.baseline.head_oid.clone(),
            head_after: first.data.head_oid.clone(),
            index_before: baseline.index_fingerprint.clone(),
            index_after: first_index,
            worktree_before: baseline.worktree_fingerprint.clone(),
            worktree_after: first_worktree,
            selected_paths: paths,
            evidence_json,
            classification: RecoveryClassification::Failed,
            verified_at,
        };
        let resolution = RecoveryResolution {
            classification: RecoveryClassification::Failed,
            process_confirmation: confirmation.clone(),
            local: Some(local),
            remote: None,
            verified_at,
        };
        Ok((entry, resolution))
    }

    async fn resolve_repository(
        &self,
        repository_path: &Path,
    ) -> Result<ResolvedRepository, LocalWriteError> {
        let port = Arc::clone(&self.inspection);
        let path = repository_path.to_path_buf();
        tokio::task::spawn_blocking(move || port.resolve_repository(&path))
            .await
            .map_err(|_| LocalWriteError::internal("repository resolution task failed"))?
    }

    async fn resolve_and_check_repository(
        &self,
        repository_path: &Path,
        expected_repository_key: &str,
        expected_worktree_key: &str,
    ) -> Result<ResolvedRepository, InspectionFailure> {
        let resolved = self
            .resolve_repository(repository_path)
            .await
            .map_err(ManualRecoveryError::from_resolution_error)
            .map_err(InspectionFailure::Error)?;
        if resolved.keys.repository_key != expected_repository_key {
            return Err(InspectionFailure::Blocked(
                codes::RECOVERY_IDENTITY_MISMATCH,
            ));
        }
        if resolved.keys.worktree_key != expected_worktree_key {
            return Err(InspectionFailure::Blocked(
                codes::RECOVERY_WORKTREE_MISMATCH,
            ));
        }
        Ok(resolved)
    }

    async fn capture_snapshot(
        &self,
        repository: ResolvedRepository,
        paths: Vec<String>,
    ) -> Result<crate::application::local_write::SnapshotData, InspectionFailure> {
        let port = Arc::clone(&self.inspection);
        tokio::task::spawn_blocking(move || port.capture_snapshot(&repository, &paths))
            .await
            .map_err(|_| InspectionFailure::Blocked(codes::RECOVERY_EVIDENCE_INSUFFICIENT))?
            .map_err(|_| InspectionFailure::Blocked(codes::RECOVERY_EVIDENCE_INSUFFICIENT))
    }

    async fn load_entry(
        &self,
        recovery_id: &str,
    ) -> Result<Option<RecoveryJournalEntry>, RecoveryStoreError> {
        let future = self.journal.load_entry(recovery_id.to_owned());
        match tokio::time::timeout(self.db_timeout, future).await {
            Ok(result) => result,
            Err(_) => Err(RecoveryStoreError::Unavailable),
        }
    }
}

fn entry_eligibility_reason(entry: &RecoveryJournalEntry) -> Result<(), &'static str> {
    if entry.phase == RecoveryPhase::Resolved {
        return Err(codes::RECOVERY_ENTRY_NOT_FOUND);
    }
    if !entry
        .recovery_requirements
        .iter()
        .any(|requirement| requirement.code == LAUNCH_FAILURE_VERIFICATION_REQUIRED)
    {
        return Err(codes::RECOVERY_ENTRY_INELIGIBLE);
    }
    if entry.phase != RecoveryPhase::OutcomeRecorded
        || entry.recovery_state != RecoveryState::Blocked
        || entry.outcome != Some(OperationOutcome::Failed)
        || entry.process_state != ProcessState::NotCreated
        || entry.resolved_at.is_some()
        || entry.recovery_verified_at.is_some()
        || entry.recovery_classification.is_some()
        || entry.recovery_verification.is_some()
        || !matches!(
            entry.kind,
            OperationRecoveryKind::Stage
                | OperationRecoveryKind::Unstage
                | OperationRecoveryKind::Commit
        )
        || entry.recovery_requirements.is_empty()
        || entry
            .recovery_requirements
            .iter()
            .any(|requirement| requirement.code != LAUNCH_FAILURE_VERIFICATION_REQUIRED)
    {
        return Err(codes::RECOVERY_ENTRY_INELIGIBLE);
    }
    if entry.process_pid.is_some()
        || entry.process_created_at.is_some()
        || entry.session_id.is_some()
        || entry.process_confirmed_at.is_none()
    {
        return Err(codes::RECOVERY_EVIDENCE_INSUFFICIENT);
    }
    let confirmation = entry
        .process_confirmation
        .as_ref()
        .ok_or(codes::RECOVERY_EVIDENCE_INSUFFICIENT)?;
    if confirmation.validate().is_err()
        || confirmation.state() != ConfirmedProcessState::NotCreated
        || confirmation.method() != ConfirmationMethod::NoProcessCreated
        || !confirmation.is_confirmed_terminal_or_not_created()
        || confirmation.pid().is_some()
        || confirmation.created_at().is_some()
        || confirmation.session_id().is_some()
        || confirmation.active_processes().is_some()
        || confirmation
            .job_name()
            .is_some_and(|job_name| job_name != entry.job_name)
    {
        return Err(codes::RECOVERY_EVIDENCE_INSUFFICIENT);
    }
    if entry.baseline.snapshot_hash.is_empty()
        || entry.baseline.generation == 0
        || entry
            .baseline
            .index_fingerprint
            .as_deref()
            .is_none_or(str::is_empty)
        || entry
            .baseline
            .worktree_fingerprint
            .as_deref()
            .is_none_or(str::is_empty)
        || entry
            .payload
            .worktree_key
            .as_deref()
            .is_none_or(str::is_empty)
    {
        return Err(codes::RECOVERY_EVIDENCE_INSUFFICIENT);
    }
    validate_payload_paths(&entry.payload.paths)?;
    if !is_manual_launch_failure_eligible(entry) {
        return Err(codes::RECOVERY_EVIDENCE_INSUFFICIENT);
    }
    Ok(())
}

fn validate_payload_paths(paths: &[String]) -> Result<(), &'static str> {
    if paths.is_empty() || paths.len() > MAX_LOCAL_WRITE_PATHS {
        return Err(codes::RECOVERY_EVIDENCE_INSUFFICIENT);
    }
    let mut total_chars = 0_usize;
    let mut previous: Option<&str> = None;
    for path in paths {
        let parsed = RepoPath::parse(path).map_err(|_| codes::RECOVERY_EVIDENCE_INSUFFICIENT)?;
        total_chars = total_chars.saturating_add(parsed.as_str().len());
        if total_chars > MAX_LOCAL_WRITE_PATH_CHARS {
            return Err(codes::RECOVERY_EVIDENCE_INSUFFICIENT);
        }
        if let Some(last) = previous {
            if last >= path.as_str() {
                return Err(codes::RECOVERY_EVIDENCE_INSUFFICIENT);
            }
        }
        previous = Some(path);
    }
    Ok(())
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::local_write::{LocalWriteGitPort, RepositorySnapshot};
    use crate::application::ports::BoxFuture;
    use crate::application::recovery::{RecoveryJournalStore, RecoveryStoreError};
    use crate::domain::recovery::{
        ConfirmationMethod, ConfirmedProcessState, NewRecoveryEntry, OperationOutcome,
        OperationRecoveryKind, ProcessConfirmation, RecoveryBaseline, RecoveryPayload,
        RecoveryRequirement, RepositoryAdmissionState, LAUNCH_FAILURE_VERIFICATION_REQUIRED,
    };
    use crate::infrastructure::database::{Database, StartupMode, MIGRATIONS};
    use crate::infrastructure::git::CliLocalWriteAdapter;
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tempfile::{tempdir, TempDir};

    fn git(cwd: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .output()
            .expect("run git");
        assert!(
            output.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn init_repo() -> TempDir {
        let repo = tempdir().expect("repo tempdir");
        git(repo.path(), &["init", "-q"]);
        git(repo.path(), &["config", "user.email", "tests@example.com"]);
        git(repo.path(), &["config", "user.name", "Tests"]);
        fs::write(repo.path().join("tracked.txt"), b"baseline\n").expect("write baseline");
        git(repo.path(), &["add", "tracked.txt"]);
        git(repo.path(), &["commit", "-q", "-m", "initial"]);
        fs::write(repo.path().join("tracked.txt"), b"changed in worktree\n")
            .expect("modify tracked");
        repo
    }

    async fn open_db() -> (TempDir, Database) {
        let root = tempdir().expect("db tempdir");
        let db = Database::open(
            &root.path().join("data").join("easygit.db"),
            &root.path().join("backups"),
            MIGRATIONS,
            StartupMode::FirstLaunch,
        )
        .expect("open db");
        (root, db)
    }

    fn resolved_and_snapshot(
        adapter: &CliLocalWriteAdapter,
        repo: &Path,
    ) -> (ResolvedRepository, RepositorySnapshot) {
        let resolved = LocalWriteGitPort::resolve_repository(adapter, repo).expect("resolve");
        let data =
            LocalWriteGitPort::capture_snapshot(adapter, &resolved, &["tracked.txt".to_owned()])
                .expect("snapshot");
        let snapshot = snapshot_from_data(data);
        (resolved, snapshot)
    }

    fn manual_entry(
        operation_id: &str,
        kind: OperationRecoveryKind,
        job_name: &str,
        resolved: &ResolvedRepository,
        snapshot: &RepositorySnapshot,
    ) -> NewRecoveryEntry {
        NewRecoveryEntry {
            operation_id: operation_id.to_owned(),
            repository_key: resolved.keys.repository_key.clone(),
            kind,
            job_name: job_name.to_owned(),
            baseline: RecoveryBaseline {
                snapshot_hash: snapshot.hash.clone(),
                generation: 1,
                head_oid: snapshot.data.head_oid.clone(),
                head_ref: snapshot.data.head_ref.clone(),
                index_fingerprint: Some(snapshot.hash_index_only()),
                worktree_fingerprint: Some(selected_worktree_fingerprint(snapshot)),
            },
            payload: RecoveryPayload {
                worktree_key: Some(resolved.keys.worktree_key.clone()),
                paths: vec!["tracked.txt".to_owned()],
                ..RecoveryPayload::default()
            },
        }
    }

    async fn seed_failure(
        db: &Database,
        entry: NewRecoveryEntry,
        job_name_for_confirmation: Option<&str>,
    ) -> RecoveryJournalEntry {
        let operation_id = entry.operation_id.clone();
        db.prepare_recovery_entry(entry).await.expect("prepare");
        let confirmation = ProcessConfirmation::confirmed_for_tests(
            ConfirmedProcessState::NotCreated,
            job_name_for_confirmation.map(str::to_owned),
            None,
            None,
            None,
            None,
            ConfirmationMethod::NoProcessCreated,
            Vec::new(),
            1_000,
        )
        .expect("confirmation");
        db.confirm_process_state(&operation_id, confirmation)
            .await
            .expect("confirm");
        db.record_terminal_outcome(&operation_id, OperationOutcome::Failed)
            .await
            .expect("failed");
        db.block_recovery_entry(
            &operation_id,
            vec![RecoveryRequirement::new(
                LAUNCH_FAILURE_VERIFICATION_REQUIRED,
                "Launch failed; recovery verification is required before resolution",
            )],
        )
        .await
        .expect("block");
        db.load_recovery_entry(&operation_id)
            .await
            .expect("load")
            .expect("entry")
    }

    struct Case {
        _repo: TempDir,
        _db_root: TempDir,
        db: Database,
        resolved: ResolvedRepository,
        recovery: Arc<RecoveryService>,
        service: ManualRecoveryService,
        repo_path: PathBuf,
    }

    async fn setup_case_with_inspection(inspection: Arc<dyn LocalWriteInspectionPort>) -> Case {
        let repo = init_repo();
        let (db_root, db) = open_db().await;
        let adapter = CliLocalWriteAdapter::new();
        let (resolved, snapshot) = resolved_and_snapshot(&adapter, repo.path());
        seed_failure(
            &db,
            manual_entry(
                "1",
                OperationRecoveryKind::Stage,
                "EasyGitJob-1",
                &resolved,
                &snapshot,
            ),
            Some("EasyGitJob-1"),
        )
        .await;
        let entries = db
            .load_unresolved_recovery_entries()
            .await
            .expect("load entries");
        let journal: Arc<dyn RecoveryJournalStore> = Arc::new(db.clone());
        let recovery = Arc::new(RecoveryService::with_journal(Arc::clone(&journal), entries));
        let service =
            ManualRecoveryService::new(Arc::clone(&recovery), Arc::clone(&journal), inspection);
        Case {
            repo_path: repo.path().to_path_buf(),
            _repo: repo,
            _db_root: db_root,
            db,
            resolved,
            recovery,
            service,
        }
    }

    async fn setup_case() -> Case {
        setup_case_with_inspection(Arc::new(CliLocalWriteAdapter::new())).await
    }

    #[tokio::test]
    async fn exact_baseline_match_resolves_without_any_git_write() {
        let case = setup_case().await;
        let head_before = git(&case.repo_path, &["rev-parse", "HEAD"]);
        let outcome = case
            .service
            .resolve_manual_launch_failure(&case.repo_path, "1")
            .await
            .expect("manual resolve");
        assert_eq!(outcome.status, ManualRecoveryStatus::Resolved);
        assert_eq!(outcome.reason_code, None);
        let stored = case
            .db
            .load_recovery_entry("1")
            .await
            .expect("load")
            .expect("entry");
        assert_eq!(stored.phase, RecoveryPhase::Resolved);
        assert_eq!(stored.recovery_state, RecoveryState::Verified);
        assert_eq!(
            stored.recovery_classification,
            Some(RecoveryClassification::Failed)
        );
        assert!(stored.recovery_verification.is_some());
        assert!(case
            .recovery
            .admission_state(&case.resolved.keys.repository_key)
            .is_open());
        assert_eq!(git(&case.repo_path, &["rev-parse", "HEAD"]), head_before);
        assert!(git(&case.repo_path, &["diff", "--cached", "--name-only"])
            .trim()
            .is_empty());
        assert_eq!(
            fs::read_to_string(case.repo_path.join("tracked.txt")).expect("read"),
            "changed in worktree\n"
        );
    }

    #[tokio::test]
    async fn mismatched_head_index_or_worktree_keeps_entry_blocked() {
        for mutation in ["head", "index", "worktree"] {
            let case = setup_case().await;
            match mutation {
                "head" => {
                    git(
                        &case.repo_path,
                        &["commit", "--allow-empty", "-q", "-m", "new head"],
                    );
                }
                "index" => {
                    git(&case.repo_path, &["add", "tracked.txt"]);
                }
                "worktree" => {
                    fs::write(case.repo_path.join("tracked.txt"), b"external change\n")
                        .expect("mutate worktree");
                }
                _ => unreachable!(),
            }
            let outcome = case
                .service
                .resolve_manual_launch_failure(&case.repo_path, "1")
                .await
                .expect("manual resolve");
            assert_eq!(
                outcome.status,
                ManualRecoveryStatus::StillBlocked,
                "{mutation}"
            );
            assert_eq!(
                outcome.reason_code,
                Some(codes::RECOVERY_BASELINE_MISMATCH),
                "{mutation}"
            );
            let stored = case
                .db
                .load_recovery_entry("1")
                .await
                .expect("load")
                .expect("entry");
            assert_eq!(stored.phase, RecoveryPhase::OutcomeRecorded, "{mutation}");
            assert_eq!(stored.recovery_state, RecoveryState::Blocked, "{mutation}");
            assert!(matches!(
                case.recovery
                    .admission_state(&case.resolved.keys.repository_key),
                RepositoryAdmissionState::BlockedByUnconfirmed { .. }
            ));
        }
    }

    #[tokio::test]
    async fn lock_artifacts_block_manual_resolution() {
        let case = setup_case().await;
        fs::write(case.repo_path.join(".git").join("index.lock"), b"lock").expect("create lock");
        let outcome = case
            .service
            .resolve_manual_launch_failure(&case.repo_path, "1")
            .await
            .expect("manual resolve");
        assert_eq!(outcome.status, ManualRecoveryStatus::StillBlocked);
        assert_eq!(
            outcome.reason_code,
            Some(codes::RECOVERY_LOCK_ARTIFACTS_PRESENT)
        );
        let stored = case
            .db
            .load_recovery_entry("1")
            .await
            .expect("load")
            .expect("entry");
        assert_eq!(stored.phase, RecoveryPhase::OutcomeRecorded);
        assert!(case.repo_path.join(".git").join("index.lock").exists());
    }

    #[tokio::test]
    async fn wrong_repository_and_linked_worktree_are_rejected() {
        let case = setup_case().await;
        let other_repo = init_repo();
        let mismatch = case
            .service
            .resolve_manual_launch_failure(other_repo.path(), "1")
            .await
            .expect("identity mismatch");
        assert_eq!(mismatch.status, ManualRecoveryStatus::StillBlocked);
        assert_eq!(
            mismatch.reason_code,
            Some(codes::RECOVERY_IDENTITY_MISMATCH)
        );

        let linked = case._repo.path().join("linked-worktree");
        let linked_text = linked.to_string_lossy().into_owned();
        git(
            &case.repo_path,
            &["worktree", "add", "--detach", &linked_text, "HEAD"],
        );
        let worktree_mismatch = case
            .service
            .resolve_manual_launch_failure(&linked, "1")
            .await
            .expect("worktree mismatch");
        assert_eq!(worktree_mismatch.status, ManualRecoveryStatus::StillBlocked);
        assert_eq!(
            worktree_mismatch.reason_code,
            Some(codes::RECOVERY_WORKTREE_MISMATCH)
        );
        let stored = case
            .db
            .load_recovery_entry("1")
            .await
            .expect("load")
            .expect("entry");
        assert_eq!(stored.phase, RecoveryPhase::OutcomeRecorded);
        assert_eq!(stored.recovery_state, RecoveryState::Blocked);
    }

    #[tokio::test]
    async fn incomplete_baseline_and_unsupported_kind_stay_blocked() {
        let repo = init_repo();
        let adapter = CliLocalWriteAdapter::new();
        let (resolved, snapshot) = resolved_and_snapshot(&adapter, repo.path());

        let (_root_a, db_a) = open_db().await;
        let mut incomplete = manual_entry(
            "1",
            OperationRecoveryKind::Stage,
            "EasyGitJob-1",
            &resolved,
            &snapshot,
        );
        incomplete.baseline.index_fingerprint = None;
        seed_failure(&db_a, incomplete, Some("EasyGitJob-1")).await;
        let entries = db_a.load_unresolved_recovery_entries().await.expect("load");
        let journal: Arc<dyn RecoveryJournalStore> = Arc::new(db_a.clone());
        let recovery = Arc::new(RecoveryService::with_journal(Arc::clone(&journal), entries));
        let service = ManualRecoveryService::new(
            Arc::clone(&recovery),
            Arc::clone(&journal),
            Arc::new(CliLocalWriteAdapter::new()),
        );
        let outcome = service
            .resolve_manual_launch_failure(repo.path(), "1")
            .await
            .expect("manual");
        assert_eq!(outcome.status, ManualRecoveryStatus::StillBlocked);
        assert_eq!(
            outcome.reason_code,
            Some(codes::RECOVERY_EVIDENCE_INSUFFICIENT)
        );

        let (_root_b, db_b) = open_db().await;
        seed_failure(
            &db_b,
            manual_entry(
                "2",
                OperationRecoveryKind::Push,
                "EasyGitJob-2",
                &resolved,
                &snapshot,
            ),
            Some("EasyGitJob-2"),
        )
        .await;
        let entries = db_b.load_unresolved_recovery_entries().await.expect("load");
        let journal: Arc<dyn RecoveryJournalStore> = Arc::new(db_b.clone());
        let recovery = Arc::new(RecoveryService::with_journal(Arc::clone(&journal), entries));
        let service = ManualRecoveryService::new(
            Arc::clone(&recovery),
            Arc::clone(&journal),
            Arc::new(CliLocalWriteAdapter::new()),
        );
        let outcome = service
            .resolve_manual_launch_failure(repo.path(), "2")
            .await
            .expect("manual");
        assert_eq!(outcome.status, ManualRecoveryStatus::StillBlocked);
        assert_eq!(outcome.reason_code, Some(codes::RECOVERY_ENTRY_INELIGIBLE));
    }

    #[tokio::test]
    async fn multiple_unresolved_entries_require_resolving_each_entry_before_admission_opens() {
        let repo = init_repo();
        let (db_root, db) = open_db().await;
        let adapter = CliLocalWriteAdapter::new();
        let (resolved, snapshot) = resolved_and_snapshot(&adapter, repo.path());
        seed_failure(
            &db,
            manual_entry(
                "1",
                OperationRecoveryKind::Stage,
                "EasyGitJob-1",
                &resolved,
                &snapshot,
            ),
            Some("EasyGitJob-1"),
        )
        .await;
        seed_failure(
            &db,
            manual_entry(
                "2",
                OperationRecoveryKind::Unstage,
                "EasyGitJob-2",
                &resolved,
                &snapshot,
            ),
            Some("EasyGitJob-2"),
        )
        .await;
        let entries = db
            .load_unresolved_recovery_entries()
            .await
            .expect("load entries");
        assert_eq!(entries.len(), 2);
        let journal: Arc<dyn RecoveryJournalStore> = Arc::new(db.clone());
        let recovery = Arc::new(RecoveryService::with_journal(Arc::clone(&journal), entries));
        let service = ManualRecoveryService::new(
            Arc::clone(&recovery),
            Arc::clone(&journal),
            Arc::new(CliLocalWriteAdapter::new()),
        );
        let first = service
            .resolve_manual_launch_failure(repo.path(), "1")
            .await
            .expect("resolve first");
        assert_eq!(first.status, ManualRecoveryStatus::Resolved);
        assert!(matches!(
            recovery.admission_state(&resolved.keys.repository_key),
            RepositoryAdmissionState::BlockedByUnconfirmed { .. }
        ));
        let second = service
            .resolve_manual_launch_failure(repo.path(), "2")
            .await
            .expect("resolve second");
        assert_eq!(second.status, ManualRecoveryStatus::Resolved);
        assert!(recovery
            .admission_state(&resolved.keys.repository_key)
            .is_open());
        let stored = db
            .load_recovery_entry("1")
            .await
            .expect("load")
            .expect("entry");
        assert_eq!(stored.phase, RecoveryPhase::Resolved);
        let stored = db
            .load_recovery_entry("2")
            .await
            .expect("load")
            .expect("entry");
        assert_eq!(stored.phase, RecoveryPhase::Resolved);
        let _ = db_root;
    }

    struct PausedInspection {
        inner: CliLocalWriteAdapter,
        entered: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
        release: Arc<std::sync::Barrier>,
    }

    impl LocalWriteInspectionPort for PausedInspection {
        fn resolve_repository(&self, path: &Path) -> Result<ResolvedRepository, LocalWriteError> {
            LocalWriteInspectionPort::resolve_repository(&self.inner, path)
        }

        fn capture_snapshot(
            &self,
            repository: &ResolvedRepository,
            paths: &[String],
        ) -> Result<crate::application::local_write::SnapshotData, LocalWriteError> {
            if let Some(sender) = self.entered.lock().expect("lock").take() {
                let _ = sender.send(());
                self.release.wait();
            }
            LocalWriteInspectionPort::capture_snapshot(&self.inner, repository, paths)
        }
    }

    #[tokio::test]
    async fn concurrent_manual_resolution_is_rejected() {
        let repo = init_repo();
        let (db_root, db) = open_db().await;
        let adapter = CliLocalWriteAdapter::new();
        let (resolved, snapshot) = resolved_and_snapshot(&adapter, repo.path());
        seed_failure(
            &db,
            manual_entry(
                "1",
                OperationRecoveryKind::Stage,
                "EasyGitJob-1",
                &resolved,
                &snapshot,
            ),
            Some("EasyGitJob-1"),
        )
        .await;
        let entries = db
            .load_unresolved_recovery_entries()
            .await
            .expect("load entries");
        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
        let release = Arc::new(std::sync::Barrier::new(2));
        let inspection: Arc<dyn LocalWriteInspectionPort> = Arc::new(PausedInspection {
            inner: CliLocalWriteAdapter::new(),
            entered: std::sync::Mutex::new(Some(entered_tx)),
            release: Arc::clone(&release),
        });
        let journal: Arc<dyn RecoveryJournalStore> = Arc::new(db.clone());
        let recovery = Arc::new(RecoveryService::with_journal(Arc::clone(&journal), entries));
        let service =
            ManualRecoveryService::new(Arc::clone(&recovery), Arc::clone(&journal), inspection);
        let repo_path = repo.path().to_path_buf();
        let first_service = service.clone();
        let first_task = tokio::spawn(async move {
            first_service
                .resolve_manual_launch_failure(&repo_path, "1")
                .await
        });
        tokio::time::timeout(Duration::from_secs(5), entered_rx)
            .await
            .expect("inspection entered")
            .expect("signal");
        let second = service
            .resolve_manual_launch_failure(repo.path(), "1")
            .await
            .expect("second manual");
        assert_eq!(second.status, ManualRecoveryStatus::StillBlocked);
        assert_eq!(
            second.reason_code,
            Some(codes::RECOVERY_INSPECTION_IN_PROGRESS)
        );
        release.wait();
        let first = first_task.await.expect("join").expect("first manual");
        assert_eq!(first.status, ManualRecoveryStatus::Resolved);
        let _ = db_root;
    }

    struct MutatingInspection {
        inner: CliLocalWriteAdapter,
        calls: Arc<AtomicUsize>,
        mutate_path: PathBuf,
    }

    impl LocalWriteInspectionPort for MutatingInspection {
        fn resolve_repository(&self, path: &Path) -> Result<ResolvedRepository, LocalWriteError> {
            self.inner.resolve_repository_for_manual(path)
        }

        fn capture_snapshot(
            &self,
            repository: &ResolvedRepository,
            paths: &[String],
        ) -> Result<crate::application::local_write::SnapshotData, LocalWriteError> {
            let result = self.inner.capture_snapshot_for_manual(repository, paths);
            if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
                fs::write(&self.mutate_path, b"mutated between snapshots\n")
                    .expect("mutate between snapshots");
            }
            result
        }
    }

    trait AdapterManualPrelude {
        fn resolve_repository_for_manual(
            &self,
            path: &Path,
        ) -> Result<ResolvedRepository, LocalWriteError>;
        fn capture_snapshot_for_manual(
            &self,
            repository: &ResolvedRepository,
            paths: &[String],
        ) -> Result<crate::application::local_write::SnapshotData, LocalWriteError>;
    }

    impl AdapterManualPrelude for CliLocalWriteAdapter {
        fn resolve_repository_for_manual(
            &self,
            path: &Path,
        ) -> Result<ResolvedRepository, LocalWriteError> {
            LocalWriteGitPort::resolve_repository(self, path)
        }

        fn capture_snapshot_for_manual(
            &self,
            repository: &ResolvedRepository,
            paths: &[String],
        ) -> Result<crate::application::local_write::SnapshotData, LocalWriteError> {
            LocalWriteGitPort::capture_snapshot(self, repository, paths)
        }
    }

    #[tokio::test]
    async fn unstable_snapshots_are_rejected_without_resolution() {
        let repo = init_repo();
        let adapter = CliLocalWriteAdapter::new();
        let (resolved, snapshot) = resolved_and_snapshot(&adapter, repo.path());
        let (db_root, db) = open_db().await;
        seed_failure(
            &db,
            manual_entry(
                "1",
                OperationRecoveryKind::Stage,
                "EasyGitJob-1",
                &resolved,
                &snapshot,
            ),
            Some("EasyGitJob-1"),
        )
        .await;
        let entries = db
            .load_unresolved_recovery_entries()
            .await
            .expect("load entries");
        let journal: Arc<dyn RecoveryJournalStore> = Arc::new(db.clone());
        let recovery = Arc::new(RecoveryService::with_journal(Arc::clone(&journal), entries));
        let inspection: Arc<dyn LocalWriteInspectionPort> = Arc::new(MutatingInspection {
            inner: CliLocalWriteAdapter::new(),
            calls: Arc::new(AtomicUsize::new(0)),
            mutate_path: repo.path().join("tracked.txt"),
        });
        let service =
            ManualRecoveryService::new(Arc::clone(&recovery), Arc::clone(&journal), inspection);
        let outcome = service
            .resolve_manual_launch_failure(repo.path(), "1")
            .await
            .expect("manual");
        assert_eq!(outcome.status, ManualRecoveryStatus::StillBlocked);
        assert_eq!(outcome.reason_code, Some(codes::RECOVERY_BASELINE_MISMATCH));
        let stored = db
            .load_recovery_entry("1")
            .await
            .expect("load")
            .expect("entry");
        assert_eq!(stored.phase, RecoveryPhase::OutcomeRecorded);
        assert_eq!(stored.recovery_state, RecoveryState::Blocked);
        let _ = db_root;
    }

    struct DelayedManualJournal {
        inner: Arc<dyn RecoveryJournalStore>,
        delay: Duration,
        after_commit: bool,
        manual_calls: Arc<AtomicUsize>,
    }

    impl RecoveryJournalStore for DelayedManualJournal {
        fn prepare_entry<'a>(
            &'a self,
            entry: NewRecoveryEntry,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            self.inner.prepare_entry(entry)
        }
        fn mark_process_assigned<'a>(
            &'a self,
            operation_id: String,
            pid: u32,
            created_at: Option<String>,
            session_id: Option<u32>,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            self.inner
                .mark_process_assigned(operation_id, pid, created_at, session_id)
        }
        fn mark_resume_authorized<'a>(
            &'a self,
            operation_id: String,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            self.inner.mark_resume_authorized(operation_id)
        }
        fn record_terminal_outcome<'a>(
            &'a self,
            operation_id: String,
            outcome: OperationOutcome,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            self.inner.record_terminal_outcome(operation_id, outcome)
        }
        fn confirm_process_state<'a>(
            &'a self,
            operation_id: String,
            confirmation: ProcessConfirmation,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            self.inner.confirm_process_state(operation_id, confirmation)
        }
        fn block_recovery_entry<'a>(
            &'a self,
            operation_id: String,
            requirements: Vec<RecoveryRequirement>,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            self.inner.block_recovery_entry(operation_id, requirements)
        }
        fn verify_and_resolve_recovery_entry<'a>(
            &'a self,
            operation_id: String,
            resolution: RecoveryResolution,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            self.inner
                .verify_and_resolve_recovery_entry(operation_id, resolution)
        }
        fn verify_and_resolve_manual_launch_failure_recovery_entry<'a>(
            &'a self,
            operation_id: String,
            resolution: RecoveryResolution,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            let inner = Arc::clone(&self.inner);
            let delay = self.delay;
            let after_commit = self.after_commit;
            let calls = Arc::clone(&self.manual_calls);
            Box::pin(async move {
                calls.fetch_add(1, Ordering::SeqCst);
                if after_commit {
                    inner
                        .verify_and_resolve_manual_launch_failure_recovery_entry(
                            operation_id,
                            resolution,
                        )
                        .await?;
                    tokio::time::sleep(delay).await;
                    Ok(())
                } else {
                    tokio::time::sleep(delay).await;
                    inner
                        .verify_and_resolve_manual_launch_failure_recovery_entry(
                            operation_id,
                            resolution,
                        )
                        .await
                }
            })
        }
        fn acknowledge_entry<'a>(
            &'a self,
            operation_id: String,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            self.inner.acknowledge_entry(operation_id)
        }
        fn load_unresolved<'a>(
            &'a self,
        ) -> BoxFuture<'a, Result<Vec<RecoveryJournalEntry>, RecoveryStoreError>> {
            self.inner.load_unresolved()
        }
        fn load_entry<'a>(
            &'a self,
            operation_id: String,
        ) -> BoxFuture<'a, Result<Option<RecoveryJournalEntry>, RecoveryStoreError>> {
            self.inner.load_entry(operation_id)
        }
    }

    #[tokio::test]
    async fn lost_ack_timeout_is_uncertain_and_never_auto_retries() {
        for after_commit in [true, false] {
            let repo = init_repo();
            let (db_root, db) = open_db().await;
            let adapter = CliLocalWriteAdapter::new();
            let (resolved, snapshot) = resolved_and_snapshot(&adapter, repo.path());
            seed_failure(
                &db,
                manual_entry(
                    "1",
                    OperationRecoveryKind::Stage,
                    "EasyGitJob-1",
                    &resolved,
                    &snapshot,
                ),
                Some("EasyGitJob-1"),
            )
            .await;
            let entries = db
                .load_unresolved_recovery_entries()
                .await
                .expect("load entries");
            let real: Arc<dyn RecoveryJournalStore> = Arc::new(db.clone());
            let calls = Arc::new(AtomicUsize::new(0));
            let delayed: Arc<dyn RecoveryJournalStore> = Arc::new(DelayedManualJournal {
                inner: Arc::clone(&real),
                delay: Duration::from_millis(120),
                after_commit,
                manual_calls: Arc::clone(&calls),
            });
            let recovery = Arc::new(RecoveryService::with_journal(Arc::clone(&delayed), entries));
            let service = ManualRecoveryService::with_db_timeout(
                Arc::clone(&recovery),
                delayed,
                Arc::new(CliLocalWriteAdapter::new()),
                Duration::from_millis(20),
            );
            let outcome = service
                .resolve_manual_launch_failure(repo.path(), "1")
                .await
                .expect("manual");
            assert_eq!(outcome.status, ManualRecoveryStatus::Uncertain);
            assert_eq!(
                outcome.reason_code,
                Some(codes::RECOVERY_RESOLUTION_UNCERTAIN)
            );
            assert_eq!(calls.load(Ordering::SeqCst), 1, "no automatic retry");
            let stored = db
                .load_recovery_entry("1")
                .await
                .expect("load")
                .expect("entry");
            if after_commit {
                assert_eq!(stored.phase, RecoveryPhase::Resolved);
                assert!(recovery
                    .admission_state(&resolved.keys.repository_key)
                    .is_open());
            } else {
                assert_eq!(stored.phase, RecoveryPhase::OutcomeRecorded);
                assert_eq!(stored.recovery_state, RecoveryState::Blocked);
                assert!(matches!(
                    recovery.admission_state(&resolved.keys.repository_key),
                    RepositoryAdmissionState::BlockedByUnconfirmed { .. }
                ));
            }
            let _ = db_root;
        }
    }
}
