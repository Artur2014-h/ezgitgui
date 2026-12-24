use std::path::Path;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use tauri::State;
use ts_rs::TS;

use crate::app::state::AppState;
use crate::application::git_ports::ChangesError;
use crate::application::local_write::{LocalWriteError, WriteOperationResult};
use crate::application::manual_recovery::{ManualRecoveryError, ManualRecoveryStatus};
use crate::application::recovery::RecoveryService;
use crate::commands::changes::{parse_repository_path, OperationIdDto, StartGitOperationResponse};
use crate::commands::log_command_result;
use crate::domain::local_write::{LocalWriteKind, LocalWriteOutcome};
use crate::domain::manual_recovery::is_manual_launch_failure_eligible;
use crate::domain::recovery::{
    OperationRecoveryKind, RepositoryAdmissionState, LAUNCH_FAILURE_VERIFICATION_REQUIRED,
};
use crate::errors::{codes, AppError, ErrorCategory};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub enum WriteOperationKindDto {
    Stage,
    Unstage,
    Commit,
}

impl From<WriteOperationKindDto> for LocalWriteKind {
    fn from(value: WriteOperationKindDto) -> Self {
        match value {
            WriteOperationKindDto::Stage => Self::Stage,
            WriteOperationKindDto::Unstage => Self::Unstage,
            WriteOperationKindDto::Commit => Self::Commit,
        }
    }
}

impl From<LocalWriteKind> for WriteOperationKindDto {
    fn from(value: LocalWriteKind) -> Self {
        match value {
            LocalWriteKind::Stage => Self::Stage,
            LocalWriteKind::Unstage => Self::Unstage,
            LocalWriteKind::Commit => Self::Commit,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub enum WriteOutcomeDto {
    Succeeded,
    PartiallySucceeded,
    Failed,
    Cancelled,
    Unconfirmed,
}

impl From<LocalWriteOutcome> for WriteOutcomeDto {
    fn from(value: LocalWriteOutcome) -> Self {
        match value {
            LocalWriteOutcome::Succeeded => Self::Succeeded,
            LocalWriteOutcome::PartiallySucceeded => Self::PartiallySucceeded,
            LocalWriteOutcome::Failed => Self::Failed,
            LocalWriteOutcome::Cancelled => Self::Cancelled,
            LocalWriteOutcome::Unconfirmed => Self::Unconfirmed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub enum AdmissionStateDto {
    Open,
    BlockedByUnconfirmed,
    Recovering,
    Starting,
    UncertainAdmission,
    Closing,
}

impl From<RepositoryAdmissionState> for AdmissionStateDto {
    fn from(value: RepositoryAdmissionState) -> Self {
        match value {
            RepositoryAdmissionState::Open => Self::Open,
            RepositoryAdmissionState::BlockedByUnconfirmed { .. } => Self::BlockedByUnconfirmed,
            RepositoryAdmissionState::Recovering { .. } => Self::Recovering,
            RepositoryAdmissionState::Starting { .. } => Self::Starting,
            RepositoryAdmissionState::UncertainAdmission { .. } => Self::UncertainAdmission,
            RepositoryAdmissionState::Closing => Self::Closing,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreflightWriteRequest {
    pub repository_path: String,
    pub operation: WriteOperationKindDto,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct PreflightWriteResponse {
    pub snapshot_hash: String,
    pub paths: Vec<String>,
    pub admission_state: AdmissionStateDto,
    pub commit_message_required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetRepositoryStateRequest {
    pub repository_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct RepositoryStateResponse {
    pub admission_state: AdmissionStateDto,
    pub recovery_required: bool,
    pub write_allowed: bool,
    pub recovery_issues: Vec<RecoveryIssueDto>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "snake_case")]
pub enum RecoveryIssueKindDto {
    Stage,
    Unstage,
    Discard,
    Commit,
    Fetch,
    Push,
    Pull,
}

impl From<OperationRecoveryKind> for RecoveryIssueKindDto {
    fn from(value: OperationRecoveryKind) -> Self {
        match value {
            OperationRecoveryKind::Stage => Self::Stage,
            OperationRecoveryKind::Unstage => Self::Unstage,
            OperationRecoveryKind::Discard => Self::Discard,
            OperationRecoveryKind::Commit => Self::Commit,
            OperationRecoveryKind::Fetch => Self::Fetch,
            OperationRecoveryKind::Push => Self::Push,
            OperationRecoveryKind::Pull => Self::Pull,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub enum RecoveryReasonCodeDto {
    #[serde(rename = "RECOVERY_ENTRY_NOT_FOUND")]
    EntryNotFound,
    #[serde(rename = "RECOVERY_ENTRY_INELIGIBLE")]
    EntryIneligible,
    #[serde(rename = "RECOVERY_IDENTITY_MISMATCH")]
    IdentityMismatch,
    #[serde(rename = "RECOVERY_WORKTREE_MISMATCH")]
    WorktreeMismatch,
    #[serde(rename = "RECOVERY_BASELINE_MISMATCH")]
    BaselineMismatch,
    #[serde(rename = "RECOVERY_EVIDENCE_INSUFFICIENT")]
    EvidenceInsufficient,
    #[serde(rename = "RECOVERY_LOCK_ARTIFACTS_PRESENT")]
    LockArtifactsPresent,
    #[serde(rename = "RECOVERY_INSPECTION_IN_PROGRESS")]
    InspectionInProgress,
    #[serde(rename = "RECOVERY_RESOLUTION_UNCERTAIN")]
    ResolutionUncertain,
}

impl RecoveryReasonCodeDto {
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            codes::RECOVERY_ENTRY_NOT_FOUND => Some(Self::EntryNotFound),
            codes::RECOVERY_ENTRY_INELIGIBLE => Some(Self::EntryIneligible),
            codes::RECOVERY_IDENTITY_MISMATCH => Some(Self::IdentityMismatch),
            codes::RECOVERY_WORKTREE_MISMATCH => Some(Self::WorktreeMismatch),
            codes::RECOVERY_BASELINE_MISMATCH => Some(Self::BaselineMismatch),
            codes::RECOVERY_EVIDENCE_INSUFFICIENT => Some(Self::EvidenceInsufficient),
            codes::RECOVERY_LOCK_ARTIFACTS_PRESENT => Some(Self::LockArtifactsPresent),
            codes::RECOVERY_INSPECTION_IN_PROGRESS => Some(Self::InspectionInProgress),
            codes::RECOVERY_RESOLUTION_UNCERTAIN => Some(Self::ResolutionUncertain),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct RecoveryIssueDto {
    pub recovery_id: String,
    pub kind: RecoveryIssueKindDto,
    pub reason_code: RecoveryReasonCodeDto,
    pub eligible_for_manual_resolution: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResolveManualRecoveryRequest {
    pub repository_path: String,
    pub recovery_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub enum ManualRecoveryStatusDto {
    Resolved,
    StillBlocked,
    Uncertain,
}

impl From<ManualRecoveryStatus> for ManualRecoveryStatusDto {
    fn from(value: ManualRecoveryStatus) -> Self {
        match value {
            ManualRecoveryStatus::Resolved => Self::Resolved,
            ManualRecoveryStatus::StillBlocked => Self::StillBlocked,
            ManualRecoveryStatus::Uncertain => Self::Uncertain,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct ResolveManualRecoveryResponse {
    pub recovery_id: String,
    pub status: ManualRecoveryStatusDto,
    pub reason_code: Option<RecoveryReasonCodeDto>,
    pub admission_state: AdmissionStateDto,
    pub recovery_required: bool,
    pub write_allowed: bool,
    pub remaining_issues: Vec<RecoveryIssueDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartStageRequest {
    pub repository_path: String,
    pub snapshot_hash: String,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartUnstageRequest {
    pub repository_path: String,
    pub snapshot_hash: String,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartCommitRequest {
    pub repository_path: String,
    pub snapshot_hash: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct WriteOperationResultDto {
    pub operation_id: OperationIdDto,
    pub kind: WriteOperationKindDto,
    pub outcome: WriteOutcomeDto,
    pub recovery_required: bool,
    pub changed_paths: Vec<String>,
    pub unchanged_paths: Vec<String>,
    pub commit_oid: Option<String>,
    pub error_code: Option<String>,
}

impl From<WriteOperationResult> for WriteOperationResultDto {
    fn from(value: WriteOperationResult) -> Self {
        Self {
            operation_id: OperationIdDto(value.operation_id),
            kind: value.kind.into(),
            outcome: value.outcome.into(),
            recovery_required: value.recovery_required,
            changed_paths: value.changed_paths,
            unchanged_paths: value.unchanged_paths,
            commit_oid: value.commit_oid,
            error_code: value.error_code,
        }
    }
}

pub fn validate_write_paths(paths: &[String]) -> Result<Vec<String>, ChangesError> {
    let mut output = Vec::with_capacity(paths.len());
    for value in paths {
        let parsed = crate::domain::changes::RepoPath::parse(value)
            .map_err(|_| ChangesError::write(LocalWriteError::invalid_request("invalid path")))?;
        output.push(parsed.into_string());
    }
    Ok(output)
}

pub async fn execute_preflight_write(
    state: &AppState,
    request: PreflightWriteRequest,
) -> Result<PreflightWriteResponse, ChangesError> {
    let repository_path = parse_repository_path(request.repository_path, "git_preflight_write")
        .map_err(|error| ChangesError::write(LocalWriteError::invalid_request(error.code)))?;
    let paths = validate_write_paths(&request.paths)?;
    let kind: LocalWriteKind = request.operation.into();
    let result = state
        .operations
        .preflight_write(kind, &repository_path, &paths, request.message.as_deref())
        .await?;
    Ok(PreflightWriteResponse {
        snapshot_hash: result.snapshot_hash,
        paths: result.paths,
        admission_state: result.admission_state.into(),
        commit_message_required: result.commit_message_required,
    })
}

fn recovery_issues(recovery: &RecoveryService, repository_key: &str) -> Vec<RecoveryIssueDto> {
    recovery
        .entries_for_repository(repository_key)
        .into_iter()
        .map(|entry| {
            let launch_failure = entry
                .recovery_requirements
                .iter()
                .any(|requirement| requirement.code == LAUNCH_FAILURE_VERIFICATION_REQUIRED);
            let eligible = is_manual_launch_failure_eligible(&entry);
            RecoveryIssueDto {
                recovery_id: entry.operation_id.clone(),
                kind: entry.kind.into(),
                reason_code: if eligible || launch_failure {
                    RecoveryReasonCodeDto::EvidenceInsufficient
                } else {
                    RecoveryReasonCodeDto::EntryIneligible
                },
                eligible_for_manual_resolution: eligible,
            }
        })
        .collect()
}

fn build_repository_state(
    state: &AppState,
    repository_path: &Path,
) -> Result<RepositoryStateResponse, ChangesError> {
    let (keys, admission) = state.operations.write_admission_state(repository_path)?;
    let dto = AdmissionStateDto::from(admission);
    let issues = recovery_issues(&state.recovery, &keys.repository_key);
    Ok(RepositoryStateResponse {
        admission_state: dto,
        recovery_required: !matches!(dto, AdmissionStateDto::Open),
        write_allowed: matches!(dto, AdmissionStateDto::Open),
        recovery_issues: issues,
    })
}

pub async fn execute_repository_state(
    state: &AppState,
    request: GetRepositoryStateRequest,
) -> Result<RepositoryStateResponse, ChangesError> {
    let repository_path =
        parse_repository_path(request.repository_path, "git_get_repository_state")
            .map_err(|error| ChangesError::write(LocalWriteError::invalid_request(error.code)))?;
    build_repository_state(state, &repository_path)
}

fn map_manual_recovery_error(error: ManualRecoveryError) -> AppError {
    let category = match error.code() {
        codes::VALIDATION_ERROR
        | codes::GIT_REPOSITORY_INVALID
        | codes::GIT_REPOSITORY_NOT_FOUND => ErrorCategory::Validation,
        codes::GIT_EXECUTABLE_NOT_FOUND | codes::RECOVERY_RESOLUTION_UNCERTAIN => {
            ErrorCategory::Unavailable
        }
        codes::RECOVERY_INSPECTION_IN_PROGRESS => ErrorCategory::Conflict,
        _ => ErrorCategory::Internal,
    };
    if let Some(diagnostic) = error.diagnostic() {
        tracing::warn!(
            component = "application",
            operation = "manual_recovery.resolve",
            error_code = error.code(),
            "manual recovery resolution failed"
        );
        let _ = diagnostic;
    }
    AppError::new(category, error.code(), error.message(), error.retryable())
}

pub async fn execute_resolve_manual_recovery(
    state: &AppState,
    request: ResolveManualRecoveryRequest,
) -> Result<ResolveManualRecoveryResponse, AppError> {
    let repository_path =
        parse_repository_path(request.repository_path, "git_resolve_manual_recovery")?;
    if request.recovery_id.is_empty()
        || request.recovery_id.len() > 512
        || request
            .recovery_id
            .chars()
            .any(|character| character.is_control() || character == '\0')
    {
        return Err(AppError::validation("The recovery identifier is invalid."));
    }
    let outcome = state
        .manual_recovery
        .resolve_manual_launch_failure(&repository_path, &request.recovery_id)
        .await
        .map_err(map_manual_recovery_error)?;
    let repository_state = build_repository_state(state, &repository_path)
        .map_err(|error| error.to_app_error("git_resolve_manual_recovery"))?;
    Ok(ResolveManualRecoveryResponse {
        recovery_id: request.recovery_id,
        status: outcome.status.into(),
        reason_code: outcome
            .reason_code
            .and_then(RecoveryReasonCodeDto::from_code),
        admission_state: repository_state.admission_state,
        recovery_required: repository_state.recovery_required,
        write_allowed: repository_state.write_allowed,
        remaining_issues: repository_state.recovery_issues,
    })
}

fn map_start_error(error: ChangesError) -> AppError {
    error.to_app_error("git_start_write")
}

#[tauri::command]
pub async fn git_preflight_write(
    state: State<'_, AppState>,
    request: PreflightWriteRequest,
) -> Result<PreflightWriteResponse, AppError> {
    let request_id = crate::logging::new_request_id();
    let started = Instant::now();
    let result = execute_preflight_write(&state, request)
        .await
        .map_err(|error| error.to_app_error("git_preflight_write"));
    log_command_result("git_preflight_write", &request_id, started, &result);
    result
}

#[tauri::command]
pub async fn git_get_repository_state(
    state: State<'_, AppState>,
    request: GetRepositoryStateRequest,
) -> Result<RepositoryStateResponse, AppError> {
    let request_id = crate::logging::new_request_id();
    let started = Instant::now();
    let result = execute_repository_state(&state, request)
        .await
        .map_err(|error| error.to_app_error("git_get_repository_state"));
    log_command_result("git_get_repository_state", &request_id, started, &result);
    result
}

#[tauri::command]
pub async fn git_resolve_manual_recovery(
    state: State<'_, AppState>,
    request: ResolveManualRecoveryRequest,
) -> Result<ResolveManualRecoveryResponse, AppError> {
    let request_id = crate::logging::new_request_id();
    let started = Instant::now();
    let result = execute_resolve_manual_recovery(&state, request).await;
    log_command_result("git_resolve_manual_recovery", &request_id, started, &result);
    result
}

#[tauri::command]
pub async fn git_start_stage(
    state: State<'_, AppState>,
    request: StartStageRequest,
) -> Result<StartGitOperationResponse, AppError> {
    let request_id = crate::logging::new_request_id();
    let started = Instant::now();
    let result = (|| {
        let repository_path = parse_repository_path(request.repository_path, "git_start_stage")?;
        let paths = validate_write_paths(&request.paths).map_err(map_start_error)?;
        state
            .operations
            .start_stage(repository_path, paths, request.snapshot_hash)
            .map(StartGitOperationResponse::from)
            .map_err(|error| error.to_app_error("git_start_stage"))
    })();
    log_command_result("git_start_stage", &request_id, started, &result);
    result
}

#[tauri::command]
pub async fn git_start_unstage(
    state: State<'_, AppState>,
    request: StartUnstageRequest,
) -> Result<StartGitOperationResponse, AppError> {
    let request_id = crate::logging::new_request_id();
    let started = Instant::now();
    let result = (|| {
        let repository_path = parse_repository_path(request.repository_path, "git_start_unstage")?;
        let paths = validate_write_paths(&request.paths).map_err(map_start_error)?;
        state
            .operations
            .start_unstage(repository_path, paths, request.snapshot_hash)
            .map(StartGitOperationResponse::from)
            .map_err(|error| error.to_app_error("git_start_unstage"))
    })();
    log_command_result("git_start_unstage", &request_id, started, &result);
    result
}

#[tauri::command]
pub async fn git_start_commit(
    state: State<'_, AppState>,
    request: StartCommitRequest,
) -> Result<StartGitOperationResponse, AppError> {
    let request_id = crate::logging::new_request_id();
    let started = Instant::now();
    let result = (|| {
        let repository_path = parse_repository_path(request.repository_path, "git_start_commit")?;
        state
            .operations
            .start_commit(repository_path, request.snapshot_hash, request.message)
            .map(StartGitOperationResponse::from)
            .map_err(|error| error.to_app_error("git_start_commit"))
    })();
    log_command_result("git_start_commit", &request_id, started, &result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_recovery_request_accepts_only_repository_path_and_recovery_id() {
        let valid: ResolveManualRecoveryRequest = serde_json::from_value(serde_json::json!({
            "repositoryPath": "C:/repo",
            "recoveryId": "old-1"
        }))
        .expect("valid request");
        assert_eq!(valid.repository_path, "C:/repo");
        assert_eq!(valid.recovery_id, "old-1");
        assert!(
            serde_json::from_value::<ResolveManualRecoveryRequest>(serde_json::json!({
                "repositoryPath": "C:/repo",
                "recoveryId": "old-1",
                "evidence": {"classification": "failed"}
            }))
            .is_err()
        );
        assert!(
            serde_json::from_value::<ResolveManualRecoveryRequest>(serde_json::json!({
                "repositoryPath": "C:/repo",
                "recoveryId": "old-1",
                "classification": "failed"
            }))
            .is_err()
        );
    }

    #[test]
    fn manual_recovery_reason_codes_are_stable() {
        for (code, dto) in [
            (
                codes::RECOVERY_ENTRY_NOT_FOUND,
                RecoveryReasonCodeDto::EntryNotFound,
            ),
            (
                codes::RECOVERY_ENTRY_INELIGIBLE,
                RecoveryReasonCodeDto::EntryIneligible,
            ),
            (
                codes::RECOVERY_IDENTITY_MISMATCH,
                RecoveryReasonCodeDto::IdentityMismatch,
            ),
            (
                codes::RECOVERY_WORKTREE_MISMATCH,
                RecoveryReasonCodeDto::WorktreeMismatch,
            ),
            (
                codes::RECOVERY_BASELINE_MISMATCH,
                RecoveryReasonCodeDto::BaselineMismatch,
            ),
            (
                codes::RECOVERY_EVIDENCE_INSUFFICIENT,
                RecoveryReasonCodeDto::EvidenceInsufficient,
            ),
            (
                codes::RECOVERY_LOCK_ARTIFACTS_PRESENT,
                RecoveryReasonCodeDto::LockArtifactsPresent,
            ),
            (
                codes::RECOVERY_INSPECTION_IN_PROGRESS,
                RecoveryReasonCodeDto::InspectionInProgress,
            ),
            (
                codes::RECOVERY_RESOLUTION_UNCERTAIN,
                RecoveryReasonCodeDto::ResolutionUncertain,
            ),
        ] {
            assert_eq!(RecoveryReasonCodeDto::from_code(code), Some(dto));
            assert_eq!(
                serde_json::to_string(&dto).expect("serialize"),
                format!("\"{code}\"")
            );
        }
    }
}
