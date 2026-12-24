use std::fmt;

use serde::{Deserialize, Serialize};

pub const LAUNCH_FAILURE_VERIFICATION_REQUIRED: &str = "launch_failure_verification_required";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationOutcome {
    Queued,
    Running,
    Cancelling,
    Succeeded,
    PartiallySucceeded,
    Failed,
    Cancelled,
    Unconfirmed,
}

impl OperationOutcome {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Succeeded
                | Self::PartiallySucceeded
                | Self::Failed
                | Self::Cancelled
                | Self::Unconfirmed
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Cancelling => "cancelling",
            Self::Succeeded => "succeeded",
            Self::PartiallySucceeded => "partially_succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Unconfirmed => "unconfirmed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "queued" => Some(Self::Queued),
            "running" => Some(Self::Running),
            "cancelling" => Some(Self::Cancelling),
            "succeeded" => Some(Self::Succeeded),
            "partially_succeeded" => Some(Self::PartiallySucceeded),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            "unconfirmed" => Some(Self::Unconfirmed),
            _ => None,
        }
    }
}

impl fmt::Display for OperationOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessState {
    NotCreated,
    SuspendedInJob,
    Running,
    TerminateRequested,
    TerminatedConfirmed,
    Unknown,
}

impl ProcessState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotCreated => "not_created",
            Self::SuspendedInJob => "suspended",
            Self::Running => "running",
            Self::TerminateRequested => "terminate_requested",
            Self::TerminatedConfirmed => "terminated_confirmed",
            Self::Unknown => "unknown",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "not_created" => Some(Self::NotCreated),
            "suspended" => Some(Self::SuspendedInJob),
            "running" => Some(Self::Running),
            "terminate_requested" => Some(Self::TerminateRequested),
            "terminated_confirmed" => Some(Self::TerminatedConfirmed),
            "unknown" => Some(Self::Unknown),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryState {
    Required,
    Blocked,
    Verified,
}

impl RecoveryState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Required => "required",
            Self::Blocked => "blocked",
            Self::Verified => "verified",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "required" => Some(Self::Required),
            "blocked" => Some(Self::Blocked),
            "verified" => Some(Self::Verified),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcknowledgementState {
    Unacknowledged,
    Acknowledged,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RepositoryAdmissionState {
    Open,
    BlockedByUnconfirmed {
        pending_operation_ids: Vec<String>,
    },
    Recovering {
        operation_ids: Vec<String>,
    },
    Starting {
        operation_id: String,
        reservation_id: String,
    },
    UncertainAdmission {
        operation_id: String,
        reason: String,
    },
    Closing,
}

impl RepositoryAdmissionState {
    pub fn is_open(&self) -> bool {
        matches!(self, Self::Open)
    }

    pub fn allows_write_or_remote(&self) -> bool {
        self.is_open()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationRecoveryKind {
    Stage,
    Unstage,
    Discard,
    Commit,
    Fetch,
    Push,
    Pull,
}

impl OperationRecoveryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stage => "stage",
            Self::Unstage => "unstage",
            Self::Discard => "discard",
            Self::Commit => "commit",
            Self::Fetch => "fetch",
            Self::Push => "push",
            Self::Pull => "pull",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "stage" => Some(Self::Stage),
            "unstage" => Some(Self::Unstage),
            "discard" => Some(Self::Discard),
            "commit" => Some(Self::Commit),
            "fetch" => Some(Self::Fetch),
            "push" => Some(Self::Push),
            "pull" => Some(Self::Pull),
            _ => None,
        }
    }

    pub fn is_local(self) -> bool {
        matches!(
            self,
            Self::Stage | Self::Unstage | Self::Discard | Self::Commit
        )
    }

    pub fn is_remote(self) -> bool {
        matches!(self, Self::Fetch | Self::Push | Self::Pull)
    }
}

impl fmt::Display for OperationRecoveryKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryPhase {
    Prepared,
    ProcessAssigned,
    ResumeAuthorized,
    OutcomeRecorded,
    Resolved,
}

impl RecoveryPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Prepared => "prepared",
            Self::ProcessAssigned => "process_assigned",
            Self::ResumeAuthorized => "resume_authorized",
            Self::OutcomeRecorded => "outcome_recorded",
            Self::Resolved => "resolved",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "prepared" => Some(Self::Prepared),
            "process_assigned" => Some(Self::ProcessAssigned),
            "resume_authorized" => Some(Self::ResumeAuthorized),
            "outcome_recorded" => Some(Self::OutcomeRecorded),
            "resolved" => Some(Self::Resolved),
            _ => None,
        }
    }
}

impl fmt::Display for RecoveryPhase {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfirmedProcessState {
    NotCreated,
    TerminatedConfirmed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfirmationMethod {
    NoProcessCreated,
    JobActiveProcessesZero,
    JobAbsentPidAbsent,
    JobAbsentPidReused,
}

impl ConfirmationMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoProcessCreated => "no_process_created",
            Self::JobActiveProcessesZero => "job_active_processes_zero",
            Self::JobAbsentPidAbsent => "job_absent_pid_absent",
            Self::JobAbsentPidReused => "job_absent_pid_reused",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupDiagnosticKind {
    TerminateJobFailed,
    ProcessWaitFailed,
    ProcessWaitTimedOut,
    JobQueryFailed,
    ActiveProcessesNonZero,
    AccessDenied,
    ProcessStillAlive,
    SessionMismatch,
    JobHandleCloseFailed,
    ProcessHandleCloseFailed,
    ThreadHandleCloseFailed,
    ReaderJoinFailed,
    ReaderJoinTimedOut,
    ReaderFailed,
    EarlyPipeCleanupFailed,
    Other,
}

impl CleanupDiagnosticKind {
    /// Centralized classification: any uncertainty about process/job state or
    /// reader/pipe cleanup blocks durable resolution. Handle-close failures
    /// after confirmed termination are reported but do not re-open the process
    /// state question.
    pub fn is_blocking(self) -> bool {
        !matches!(
            self,
            Self::JobHandleCloseFailed
                | Self::ProcessHandleCloseFailed
                | Self::ThreadHandleCloseFailed
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::TerminateJobFailed => "terminate_job_failed",
            Self::ProcessWaitFailed => "process_wait_failed",
            Self::ProcessWaitTimedOut => "process_wait_timed_out",
            Self::JobQueryFailed => "job_query_failed",
            Self::ActiveProcessesNonZero => "active_processes_nonzero",
            Self::AccessDenied => "access_denied",
            Self::ProcessStillAlive => "process_still_alive",
            Self::SessionMismatch => "session_mismatch",
            Self::JobHandleCloseFailed => "job_handle_close_failed",
            Self::ProcessHandleCloseFailed => "process_handle_close_failed",
            Self::ThreadHandleCloseFailed => "thread_handle_close_failed",
            Self::ReaderJoinFailed => "reader_join_failed",
            Self::ReaderJoinTimedOut => "reader_join_timed_out",
            Self::ReaderFailed => "reader_failed",
            Self::EarlyPipeCleanupFailed => "early_pipe_cleanup_failed",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanupDiagnostic {
    pub kind: CleanupDiagnosticKind,
    pub message: String,
    pub blocking: bool,
}

impl CleanupDiagnostic {
    pub fn new(kind: CleanupDiagnosticKind, message: impl Into<String>, blocking: bool) -> Self {
        Self {
            kind,
            message: message.into(),
            blocking,
        }
    }

    pub fn from_kind(kind: CleanupDiagnosticKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            blocking: kind.is_blocking(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessConfirmationError {
    InvalidState,
    InvalidJobBinding,
    InvalidPidBinding,
    ActiveProcessesNotZero,
    BlockingCleanupDiagnostics,
}

impl fmt::Display for ProcessConfirmationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidState => "invalid confirmed process state",
            Self::InvalidJobBinding => "process confirmation job binding is invalid",
            Self::InvalidPidBinding => "process confirmation PID binding is invalid",
            Self::ActiveProcessesNotZero => {
                "terminated confirmation requires zero active processes"
            }
            Self::BlockingCleanupDiagnostics => {
                "process confirmation contains blocking cleanup diagnostics"
            }
        })
    }
}

impl std::error::Error for ProcessConfirmationError {}

/// Opaque trusted confirmation of process state. Fields and constructor are
/// private so external code cannot fabricate `TerminatedConfirmed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessConfirmation {
    state: ConfirmedProcessState,
    job_name: Option<String>,
    pid: Option<u32>,
    created_at: Option<String>,
    session_id: Option<u32>,
    active_processes: Option<u32>,
    method: ConfirmationMethod,
    cleanup_diagnostics: Vec<CleanupDiagnostic>,
    observed_at: i64,
}

impl ProcessConfirmation {
    #[allow(clippy::too_many_arguments)]
    fn build_validated(
        state: ConfirmedProcessState,
        job_name: Option<String>,
        pid: Option<u32>,
        created_at: Option<String>,
        session_id: Option<u32>,
        active_processes: Option<u32>,
        method: ConfirmationMethod,
        cleanup_diagnostics: Vec<CleanupDiagnostic>,
        observed_at: i64,
    ) -> Result<Self, ProcessConfirmationError> {
        let confirmation = Self {
            state,
            job_name,
            pid,
            created_at,
            session_id,
            active_processes,
            method,
            cleanup_diagnostics,
            observed_at,
        };
        confirmation.validate()?;
        Ok(confirmation)
    }

    /// Trusted producer constructor used by the Windows Job process module and
    /// recovery inspector. Fields remain private; all inputs are validated.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_trusted_observation(
        state: ConfirmedProcessState,
        job_name: Option<String>,
        pid: Option<u32>,
        created_at: Option<String>,
        session_id: Option<u32>,
        active_processes: Option<u32>,
        method: ConfirmationMethod,
        cleanup_diagnostics: Vec<CleanupDiagnostic>,
        observed_at: i64,
    ) -> Result<Self, ProcessConfirmationError> {
        Self::build_validated(
            state,
            job_name,
            pid,
            created_at,
            session_id,
            active_processes,
            method,
            cleanup_diagnostics,
            observed_at,
        )
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn confirmed_for_tests(
        state: ConfirmedProcessState,
        job_name: Option<String>,
        pid: Option<u32>,
        created_at: Option<String>,
        session_id: Option<u32>,
        active_processes: Option<u32>,
        method: ConfirmationMethod,
        cleanup_diagnostics: Vec<CleanupDiagnostic>,
        observed_at: i64,
    ) -> Result<Self, ProcessConfirmationError> {
        Self::build_validated(
            state,
            job_name,
            pid,
            created_at,
            session_id,
            active_processes,
            method,
            cleanup_diagnostics,
            observed_at,
        )
    }

    /// Validates both freshly produced and deserialized confirmation evidence.
    pub(crate) fn validate(&self) -> Result<(), ProcessConfirmationError> {
        if self
            .cleanup_diagnostics
            .iter()
            .any(|diagnostic| diagnostic.blocking)
        {
            return Err(ProcessConfirmationError::BlockingCleanupDiagnostics);
        }
        if self.observed_at <= 0 {
            return Err(ProcessConfirmationError::InvalidState);
        }
        match self.state {
            ConfirmedProcessState::NotCreated => {
                if self.method != ConfirmationMethod::NoProcessCreated
                    || self.pid.is_some()
                    || self.created_at.is_some()
                    || self.session_id.is_some()
                    || self.active_processes.is_some()
                    || self.job_name.as_deref().is_some_and(str::is_empty)
                {
                    return Err(ProcessConfirmationError::InvalidState);
                }
            }
            ConfirmedProcessState::TerminatedConfirmed => {
                if self.method == ConfirmationMethod::NoProcessCreated {
                    return Err(ProcessConfirmationError::InvalidState);
                }
                let has_pid = self.pid.is_some_and(|pid| pid > 0);
                let has_created = self
                    .created_at
                    .as_deref()
                    .is_some_and(|created| !created.is_empty());
                if !has_pid || !has_created || self.session_id.is_none() {
                    return Err(ProcessConfirmationError::InvalidPidBinding);
                }
                match self.method {
                    ConfirmationMethod::JobActiveProcessesZero => {
                        if self.active_processes != Some(0)
                            || self.job_name.as_deref().is_none_or(str::is_empty)
                        {
                            return Err(ProcessConfirmationError::ActiveProcessesNotZero);
                        }
                    }
                    ConfirmationMethod::JobAbsentPidAbsent => {
                        if self.active_processes.is_some() || self.job_name.is_none() {
                            return Err(ProcessConfirmationError::InvalidJobBinding);
                        }
                    }
                    ConfirmationMethod::JobAbsentPidReused => {
                        if self.active_processes.is_some()
                            || self.job_name.as_deref().is_none_or(str::is_empty)
                        {
                            return Err(ProcessConfirmationError::InvalidJobBinding);
                        }
                    }
                    ConfirmationMethod::NoProcessCreated => unreachable!(),
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn forged_for_tests(
        state: ConfirmedProcessState,
        job_name: Option<String>,
        pid: Option<u32>,
        created_at: Option<String>,
        session_id: Option<u32>,
        active_processes: Option<u32>,
        method: ConfirmationMethod,
        cleanup_diagnostics: Vec<CleanupDiagnostic>,
    ) -> Self {
        Self {
            state,
            job_name,
            pid,
            created_at,
            session_id,
            active_processes,
            method,
            cleanup_diagnostics,
            observed_at: 0,
        }
    }

    pub fn state(&self) -> ConfirmedProcessState {
        self.state
    }

    pub fn job_name(&self) -> Option<&str> {
        self.job_name.as_deref()
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub fn created_at(&self) -> Option<&str> {
        self.created_at.as_deref()
    }

    pub fn session_id(&self) -> Option<u32> {
        self.session_id
    }

    pub fn active_processes(&self) -> Option<u32> {
        self.active_processes
    }

    pub fn method(&self) -> ConfirmationMethod {
        self.method
    }

    pub fn cleanup_diagnostics(&self) -> &[CleanupDiagnostic] {
        &self.cleanup_diagnostics
    }

    pub fn observed_at(&self) -> i64 {
        self.observed_at
    }

    pub fn has_blocking_diagnostics(&self) -> bool {
        self.cleanup_diagnostics.iter().any(|item| item.blocking)
    }

    pub fn is_confirmed_terminal_or_not_created(&self) -> bool {
        matches!(
            self.state,
            ConfirmedProcessState::NotCreated | ConfirmedProcessState::TerminatedConfirmed
        ) && !self.has_blocking_diagnostics()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryClassification {
    Succeeded,
    PartiallySucceeded,
    Failed,
    Cancelled,
}

impl RecoveryClassification {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::PartiallySucceeded => "partially_succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "succeeded" => Some(Self::Succeeded),
            "partially_succeeded" => Some(Self::PartiallySucceeded),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }

    pub fn from_outcome(outcome: OperationOutcome) -> Option<Self> {
        match outcome {
            OperationOutcome::Succeeded => Some(Self::Succeeded),
            OperationOutcome::PartiallySucceeded => Some(Self::PartiallySucceeded),
            OperationOutcome::Failed => Some(Self::Failed),
            OperationOutcome::Cancelled => Some(Self::Cancelled),
            _ => None,
        }
    }
}

impl fmt::Display for RecoveryClassification {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryRequirement {
    pub code: String,
    pub message: String,
}

impl RecoveryRequirement {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalRecoveryVerification {
    pub operation_id: String,
    pub repository_key: String,
    pub kind: OperationRecoveryKind,
    pub baseline_snapshot_hash: String,
    pub observed_snapshot_hash: String,
    pub head_before: Option<String>,
    pub head_after: Option<String>,
    pub index_before: String,
    pub index_after: String,
    pub worktree_before: String,
    pub worktree_after: String,
    pub selected_paths: Vec<String>,
    pub evidence_json: String,
    pub classification: RecoveryClassification,
    pub verified_at: i64,
}

impl LocalRecoveryVerification {
    pub fn validate_identity(
        &self,
        operation_id: &str,
        repository_key: &str,
        kind: OperationRecoveryKind,
    ) -> bool {
        self.operation_id == operation_id
            && self.repository_key == repository_key
            && self.kind == kind
            && !self.baseline_snapshot_hash.is_empty()
            && !self.observed_snapshot_hash.is_empty()
            && !self.index_before.is_empty()
            && !self.index_after.is_empty()
            && !self.worktree_before.is_empty()
            && !self.worktree_after.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteVerificationResult {
    Verified,
    Mismatch,
    Ambiguous,
    AuthUnavailable,
    NetworkUnavailable,
    Timeout,
}

impl RemoteVerificationResult {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Mismatch => "mismatch",
            Self::Ambiguous => "ambiguous",
            Self::AuthUnavailable => "auth_unavailable",
            Self::NetworkUnavailable => "network_unavailable",
            Self::Timeout => "timeout",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "verified" => Some(Self::Verified),
            "mismatch" => Some(Self::Mismatch),
            "ambiguous" => Some(Self::Ambiguous),
            "auth_unavailable" => Some(Self::AuthUnavailable),
            "network_unavailable" => Some(Self::NetworkUnavailable),
            "timeout" => Some(Self::Timeout),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteRecoveryVerification {
    pub operation_id: String,
    pub repository_key: String,
    pub kind: OperationRecoveryKind,
    pub remote_name: String,
    pub remote_ref: String,
    pub expected_before_oid: Option<String>,
    pub expected_after_oid: Option<String>,
    pub observed_oid: Option<String>,
    pub result: RemoteVerificationResult,
    pub evidence_json: String,
    pub requirements: Vec<RecoveryRequirement>,
    pub verified_at: i64,
}

impl RemoteRecoveryVerification {
    pub fn validate_identity(
        &self,
        operation_id: &str,
        repository_key: &str,
        kind: OperationRecoveryKind,
    ) -> bool {
        self.operation_id == operation_id
            && self.repository_key == repository_key
            && self.kind == kind
            && !self.remote_name.is_empty()
            && !self.remote_ref.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryResolution {
    pub classification: RecoveryClassification,
    pub process_confirmation: ProcessConfirmation,
    pub local: Option<LocalRecoveryVerification>,
    pub remote: Option<RemoteRecoveryVerification>,
    pub verified_at: i64,
}

/// Safe snapshot metadata stored as JSON. No file contents or secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RecoveryBaseline {
    pub snapshot_hash: String,
    pub generation: u64,
    #[serde(default)]
    pub head_oid: Option<String>,
    #[serde(default)]
    pub head_ref: Option<String>,
    #[serde(default)]
    pub index_fingerprint: Option<String>,
    #[serde(default)]
    pub worktree_fingerprint: Option<String>,
}

/// Kind-specific recovery metadata. Deliberately limited to identifiers,
/// repository-relative paths and OIDs; never credentials or content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RecoveryPayload {
    #[serde(default)]
    pub worktree_key: Option<String>,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub expected_before_oid: Option<String>,
    #[serde(default)]
    pub expected_after_oid: Option<String>,
    #[serde(default)]
    pub remote: Option<String>,
    #[serde(default)]
    pub remote_ref: Option<String>,
    #[serde(default)]
    pub local_branch: Option<String>,
    #[serde(default)]
    pub destination_branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRecoveryEntry {
    pub operation_id: String,
    pub repository_key: String,
    pub kind: OperationRecoveryKind,
    pub job_name: String,
    pub baseline: RecoveryBaseline,
    pub payload: RecoveryPayload,
}

impl NewRecoveryEntry {
    pub fn validate(&self) -> Result<(), RecoveryEntryError> {
        validate_identifier("operation_id", &self.operation_id)?;
        validate_identifier("repository_key", &self.repository_key)?;
        validate_identifier("job_name", &self.job_name)?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecoveryJournalEntry {
    pub operation_id: String,
    pub repository_key: String,
    pub kind: OperationRecoveryKind,
    pub phase: RecoveryPhase,
    pub job_name: String,
    pub process_pid: Option<u32>,
    pub process_created_at: Option<String>,
    pub process_state: ProcessState,
    pub process_confirmed_at: Option<i64>,
    pub process_confirmation: Option<ProcessConfirmation>,
    pub session_id: Option<u32>,
    pub resume_authorized_at: Option<i64>,
    pub recovery_state: RecoveryState,
    pub recovery_verified_at: Option<i64>,
    pub recovery_classification: Option<RecoveryClassification>,
    pub recovery_requirements: Vec<RecoveryRequirement>,
    pub recovery_verification: Option<RecoveryResolution>,
    pub baseline: RecoveryBaseline,
    pub payload: RecoveryPayload,
    pub outcome: Option<OperationOutcome>,
    pub acknowledged_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub resolved_at: Option<i64>,
}

impl RecoveryJournalEntry {
    pub fn acknowledgement_state(&self) -> AcknowledgementState {
        if self.acknowledged_at.is_some() {
            AcknowledgementState::Acknowledged
        } else {
            AcknowledgementState::Unacknowledged
        }
    }

    pub fn process_can_be_resolved(&self) -> bool {
        matches!(
            self.process_state,
            ProcessState::NotCreated | ProcessState::TerminatedConfirmed
        ) && self.process_confirmed_at.is_some()
            && self.process_confirmation.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryEntryError {
    InvalidIdentifier,
}

impl fmt::Display for RecoveryEntryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("recovery identifier is empty or contains forbidden characters")
    }
}

impl std::error::Error for RecoveryEntryError {}

fn validate_identifier(name: &'static str, value: &str) -> Result<(), RecoveryEntryError> {
    let _ = name;
    if value.is_empty()
        || value.len() > 512
        || value
            .chars()
            .any(|character| character.is_control() || character == '\0')
    {
        return Err(RecoveryEntryError::InvalidIdentifier);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcome_terminal_and_round_trip_semantics() {
        for outcome in [
            OperationOutcome::Queued,
            OperationOutcome::Running,
            OperationOutcome::Cancelling,
            OperationOutcome::Succeeded,
            OperationOutcome::PartiallySucceeded,
            OperationOutcome::Failed,
            OperationOutcome::Cancelled,
            OperationOutcome::Unconfirmed,
        ] {
            assert_eq!(
                OperationOutcome::parse(outcome.as_str()),
                Some(outcome),
                "{outcome}"
            );
        }
        assert!(!OperationOutcome::Queued.is_terminal());
        assert!(!OperationOutcome::Running.is_terminal());
        assert!(!OperationOutcome::Cancelling.is_terminal());
        for terminal in [
            OperationOutcome::Succeeded,
            OperationOutcome::PartiallySucceeded,
            OperationOutcome::Failed,
            OperationOutcome::Cancelled,
            OperationOutcome::Unconfirmed,
        ] {
            assert!(terminal.is_terminal());
        }
        assert!(RecoveryClassification::from_outcome(OperationOutcome::Unconfirmed).is_none());
    }

    #[test]
    fn recovery_entry_rejects_control_characters() {
        let valid = NewRecoveryEntry {
            operation_id: "1".to_owned(),
            repository_key: "C:/repo".to_owned(),
            kind: OperationRecoveryKind::Commit,
            job_name: "EasyGitJob-test".to_owned(),
            baseline: RecoveryBaseline::default(),
            payload: RecoveryPayload::default(),
        };
        assert!(valid.validate().is_ok());
        let mut invalid = valid;
        invalid.job_name = "bad\0name".to_owned();
        assert_eq!(
            invalid.validate(),
            Err(RecoveryEntryError::InvalidIdentifier)
        );
    }

    #[test]
    fn cleanup_diagnostic_classification_is_centralized() {
        for kind in [
            CleanupDiagnosticKind::TerminateJobFailed,
            CleanupDiagnosticKind::ProcessWaitFailed,
            CleanupDiagnosticKind::ProcessWaitTimedOut,
            CleanupDiagnosticKind::JobQueryFailed,
            CleanupDiagnosticKind::ActiveProcessesNonZero,
            CleanupDiagnosticKind::AccessDenied,
            CleanupDiagnosticKind::ProcessStillAlive,
            CleanupDiagnosticKind::SessionMismatch,
            CleanupDiagnosticKind::ReaderJoinFailed,
            CleanupDiagnosticKind::ReaderJoinTimedOut,
            CleanupDiagnosticKind::ReaderFailed,
            CleanupDiagnosticKind::EarlyPipeCleanupFailed,
        ] {
            assert!(kind.is_blocking(), "{kind:?} must block resolution");
        }
        for kind in [
            CleanupDiagnosticKind::JobHandleCloseFailed,
            CleanupDiagnosticKind::ProcessHandleCloseFailed,
            CleanupDiagnosticKind::ThreadHandleCloseFailed,
        ] {
            assert!(!kind.is_blocking(), "{kind:?} is non-blocking diagnostic");
        }
    }

    #[test]
    fn process_confirmation_rejects_blocking_diagnostics_and_invalid_active_processes() {
        let blocking = vec![CleanupDiagnostic::new(
            CleanupDiagnosticKind::JobQueryFailed,
            "query failed",
            true,
        )];
        assert!(ProcessConfirmation::confirmed_for_tests(
            ConfirmedProcessState::TerminatedConfirmed,
            Some("EasyGitJob-1".to_owned()),
            Some(1),
            Some("created".to_owned()),
            Some(1),
            Some(0),
            ConfirmationMethod::JobActiveProcessesZero,
            blocking,
            1,
        )
        .is_err());

        let valid = ProcessConfirmation::confirmed_for_tests(
            ConfirmedProcessState::TerminatedConfirmed,
            Some("EasyGitJob-1".to_owned()),
            Some(1),
            Some("created".to_owned()),
            Some(1),
            Some(0),
            ConfirmationMethod::JobActiveProcessesZero,
            Vec::new(),
            1,
        )
        .expect("valid confirmation");
        assert_eq!(valid.active_processes(), Some(0));
        assert!(valid.is_confirmed_terminal_or_not_created());

        let not_created = ProcessConfirmation::confirmed_for_tests(
            ConfirmedProcessState::NotCreated,
            Some("EasyGitJob-1".to_owned()),
            None,
            None,
            None,
            None,
            ConfirmationMethod::NoProcessCreated,
            Vec::new(),
            1,
        )
        .expect("not created");
        assert_eq!(not_created.pid(), None);
    }
}
