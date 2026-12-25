use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use tauri::State;
use ts_rs::TS;

use crate::app::state::AppState;
use crate::application::git_ports::{ChangesError, ChangesErrorKind};
use crate::application::operations::{
    CancelOperationResult, OperationId, OperationRegistry, OperationResult, OperationSnapshot,
    OperationState, StartedOperation,
};
use crate::commands::history::{CommitDiffDto, HistoryPageDto};
use crate::commands::local_write::WriteOperationResultDto;
use crate::commands::log_command_result;
use crate::domain::changes::{
    ChangeStatus, ChangedFile, DiffHunk, DiffLine, DiffLineKind, DiffScope, DiffStats, FileDiff,
    RepoPath, RepoPathError,
};
use crate::errors::AppError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct OperationIdDto(pub String);

impl From<OperationId> for OperationIdDto {
    fn from(value: OperationId) -> Self {
        Self(value.to_decimal_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "lowercase")]
pub enum OperationStatusDto {
    Running,
    Cancelling,
    Succeeded,
    Failed,
    Cancelled,
}

impl From<OperationState> for OperationStatusDto {
    fn from(value: OperationState) -> Self {
        match value {
            OperationState::Running => Self::Running,
            OperationState::Cancelling => Self::Cancelling,
            OperationState::Succeeded => Self::Succeeded,
            OperationState::Failed => Self::Failed,
            OperationState::Cancelled => Self::Cancelled,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "lowercase")]
pub enum DiffScopeDto {
    Staged,
    Unstaged,
    Untracked,
}

impl From<DiffScopeDto> for DiffScope {
    fn from(value: DiffScopeDto) -> Self {
        match value {
            DiffScopeDto::Staged => Self::Staged,
            DiffScopeDto::Unstaged => Self::Unstaged,
            DiffScopeDto::Untracked => Self::Untracked,
        }
    }
}

impl From<DiffScope> for DiffScopeDto {
    fn from(value: DiffScope) -> Self {
        match value {
            DiffScope::Staged => Self::Staged,
            DiffScope::Unstaged => Self::Unstaged,
            DiffScope::Untracked => Self::Untracked,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub enum ChangeStatusDto {
    None,
    Modified,
    Added,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Unmerged,
    Untracked,
}

impl From<ChangeStatus> for ChangeStatusDto {
    fn from(value: ChangeStatus) -> Self {
        match value {
            ChangeStatus::None => Self::None,
            ChangeStatus::Modified => Self::Modified,
            ChangeStatus::Added => Self::Added,
            ChangeStatus::Deleted => Self::Deleted,
            ChangeStatus::Renamed => Self::Renamed,
            ChangeStatus::Copied => Self::Copied,
            ChangeStatus::TypeChanged => Self::TypeChanged,
            ChangeStatus::Unmerged => Self::Unmerged,
            ChangeStatus::Untracked => Self::Untracked,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub enum DiffLineKindDto {
    Context,
    Addition,
    Deletion,
}

impl From<DiffLineKind> for DiffLineKindDto {
    fn from(value: DiffLineKind) -> Self {
        match value {
            DiffLineKind::Context => Self::Context,
            DiffLineKind::Addition => Self::Addition,
            DiffLineKind::Deletion => Self::Deletion,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct ChangedFileDto {
    pub path: String,
    pub original_path: Option<String>,
    pub index_status: ChangeStatusDto,
    pub worktree_status: ChangeStatusDto,
}

impl From<&ChangedFile> for ChangedFileDto {
    fn from(value: &ChangedFile) -> Self {
        Self {
            path: value.path().as_str().to_owned(),
            original_path: value.original_path().map(|path| path.as_str().to_owned()),
            index_status: value.index_status().into(),
            worktree_status: value.worktree_status().into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct GitStatusDto {
    pub files: Vec<ChangedFileDto>,
}

impl From<&[ChangedFile]> for GitStatusDto {
    fn from(files: &[ChangedFile]) -> Self {
        Self {
            files: files.iter().map(ChangedFileDto::from).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct DiffLineDto {
    pub kind: DiffLineKindDto,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub content: String,
    pub no_newline: bool,
}

impl From<&DiffLine> for DiffLineDto {
    fn from(value: &DiffLine) -> Self {
        Self {
            kind: value.kind().into(),
            old_line: value.old_line(),
            new_line: value.new_line(),
            content: value.content().to_owned(),
            no_newline: value.no_newline(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct DiffHunkDto {
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    pub header: String,
    pub lines: Vec<DiffLineDto>,
}

impl From<&DiffHunk> for DiffHunkDto {
    fn from(value: &DiffHunk) -> Self {
        Self {
            old_start: value.old_start(),
            old_lines: value.old_lines(),
            new_start: value.new_start(),
            new_lines: value.new_lines(),
            header: value.header().to_owned(),
            lines: value.lines().iter().map(DiffLineDto::from).collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct DiffStatsDto {
    pub additions: u32,
    pub deletions: u32,
}

impl From<DiffStats> for DiffStatsDto {
    fn from(value: DiffStats) -> Self {
        Self {
            additions: value.additions,
            deletions: value.deletions,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct GitFileDiffDto {
    pub path: String,
    pub old_path: Option<String>,
    pub scope: DiffScopeDto,
    pub is_binary: bool,
    pub mode_changed: bool,
    pub hunks: Vec<DiffHunkDto>,
    pub stats: DiffStatsDto,
}

impl From<&FileDiff> for GitFileDiffDto {
    fn from(value: &FileDiff) -> Self {
        Self {
            path: value.path().as_str().to_owned(),
            old_path: value.old_path().map(|path| path.as_str().to_owned()),
            scope: value.scope().into(),
            is_binary: value.is_binary(),
            mode_changed: value.mode_changed(),
            hunks: value.hunks().iter().map(DiffHunkDto::from).collect(),
            stats: value.stats().into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartGitStatusRequest {
    pub repository_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartGitFileDiffRequest {
    pub repository_path: String,
    pub path: String,
    #[serde(default)]
    pub old_path: Option<String>,
    pub scope: DiffScopeDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetOperationRequest {
    pub operation_id: OperationIdDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CancelOperationRequest {
    pub operation_id: OperationIdDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct StartGitOperationResponse {
    pub operation_id: OperationIdDto,
    pub state: OperationStatusDto,
}

impl From<StartedOperation> for StartGitOperationResponse {
    fn from(value: StartedOperation) -> Self {
        Self {
            operation_id: value.operation_id().into(),
            state: value.state().into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct GetOperationResponse {
    pub operation_id: OperationIdDto,
    pub state: OperationStatusDto,
    #[ts(type = "number")]
    pub sequence: u64,
    pub status: Option<GitStatusDto>,
    pub file_diff: Option<GitFileDiffDto>,
    pub write_result: Option<WriteOperationResultDto>,
    pub history_result: Option<HistoryPageDto>,
    pub commit_diff_result: Option<CommitDiffDto>,
    pub error: Option<AppError>,
}

impl From<OperationSnapshot> for GetOperationResponse {
    fn from(value: OperationSnapshot) -> Self {
        let (status, file_diff, write_result, history_result, commit_diff_result) =
            match value.result() {
                Some(OperationResult::Status(files)) => (
                    Some(GitStatusDto::from(files.as_slice())),
                    None,
                    None,
                    None,
                    None,
                ),
                Some(OperationResult::FileDiff(diff)) => {
                    (None, Some(GitFileDiffDto::from(diff)), None, None, None)
                }
                Some(OperationResult::Write(result)) => (
                    None,
                    None,
                    Some(WriteOperationResultDto::from(result.clone())),
                    None,
                    None,
                ),
                Some(OperationResult::History(page)) => {
                    (None, None, None, Some(HistoryPageDto::from(page)), None)
                }
                Some(OperationResult::CommitDiff(diff)) => {
                    (None, None, None, None, Some(CommitDiffDto::from(diff)))
                }
                None => (None, None, None, None, None),
            };
        Self {
            operation_id: value.id().into(),
            state: value.state().into(),
            sequence: value.sequence(),
            status,
            file_diff,
            write_result,
            history_result,
            commit_diff_result,
            error: value
                .error()
                .map(|error| error.to_app_error("git.get_operation")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct CancelOperationResponse {
    pub operation_id: OperationIdDto,
    pub state: OperationStatusDto,
    pub accepted: bool,
}

impl From<CancelOperationResult> for CancelOperationResponse {
    fn from(value: CancelOperationResult) -> Self {
        Self {
            operation_id: value.operation_id().into(),
            state: value.state().into(),
            accepted: value.accepted(),
        }
    }
}

pub fn parse_repository_path(value: String, operation: &'static str) -> Result<PathBuf, AppError> {
    if value.is_empty() || value.contains('\0') {
        return Err(ChangesError::invalid_repository_path().to_app_error(operation));
    }
    Ok(PathBuf::from(value))
}

pub fn parse_repo_path(value: String, operation: &'static str) -> Result<RepoPath, AppError> {
    RepoPath::parse(&value).map_err(|error| {
        let kind = match error {
            RepoPathError::InvalidUtf8 => ChangesErrorKind::UnsupportedPathEncoding,
            other => ChangesErrorKind::InvalidPath {
                reason: other.to_string(),
            },
        };
        ChangesError::new(kind).to_app_error(operation)
    })
}

pub fn parse_operation_id(
    value: &OperationIdDto,
    operation: &'static str,
) -> Result<OperationId, AppError> {
    OperationId::parse_decimal(&value.0).map_err(|error| error.to_app_error(operation))
}

pub fn execute_start_status(
    registry: &Arc<OperationRegistry>,
    request: StartGitStatusRequest,
) -> Result<StartGitOperationResponse, AppError> {
    let repository_path = parse_repository_path(request.repository_path, "git.start_status")?;
    registry
        .start_status(repository_path)
        .map(StartGitOperationResponse::from)
        .map_err(|error| error.to_app_error("git.start_status"))
}

pub fn execute_start_file_diff(
    registry: &Arc<OperationRegistry>,
    request: StartGitFileDiffRequest,
) -> Result<StartGitOperationResponse, AppError> {
    let repository_path = parse_repository_path(request.repository_path, "git.start_file_diff")?;
    let path = parse_repo_path(request.path, "git.start_file_diff")?;
    let old_path = match request.old_path {
        Some(value) => Some(parse_repo_path(value, "git.start_file_diff")?),
        None => None,
    };
    registry
        .start_file_diff(repository_path, path, old_path, request.scope.into())
        .map(StartGitOperationResponse::from)
        .map_err(|error| error.to_app_error("git.start_file_diff"))
}

pub fn execute_get_operation(
    registry: &Arc<OperationRegistry>,
    request: GetOperationRequest,
) -> Result<GetOperationResponse, AppError> {
    let operation_id = parse_operation_id(&request.operation_id, "git.get_operation")?;
    registry
        .get_operation(operation_id)
        .map(GetOperationResponse::from)
        .map_err(|error| error.to_app_error("git.get_operation"))
}

pub fn execute_cancel_operation(
    registry: &Arc<OperationRegistry>,
    request: CancelOperationRequest,
) -> Result<CancelOperationResponse, AppError> {
    let operation_id = parse_operation_id(&request.operation_id, "git.cancel_operation")?;
    registry
        .cancel_operation(operation_id)
        .map(CancelOperationResponse::from)
        .map_err(|error| error.to_app_error("git.cancel_operation"))
}

#[tauri::command]
pub async fn git_start_status(
    state: State<'_, AppState>,
    request: StartGitStatusRequest,
) -> Result<StartGitOperationResponse, AppError> {
    let request_id = crate::logging::new_request_id();
    let started = Instant::now();
    let result = execute_start_status(&state.operations, request);
    log_command_result("git_start_status", &request_id, started, &result);
    result
}

#[tauri::command]
pub async fn git_start_file_diff(
    state: State<'_, AppState>,
    request: StartGitFileDiffRequest,
) -> Result<StartGitOperationResponse, AppError> {
    let request_id = crate::logging::new_request_id();
    let started = Instant::now();
    let result = execute_start_file_diff(&state.operations, request);
    log_command_result("git_start_file_diff", &request_id, started, &result);
    result
}

#[tauri::command]
pub fn git_get_operation(
    state: State<'_, AppState>,
    request: GetOperationRequest,
) -> Result<GetOperationResponse, AppError> {
    let request_id = crate::logging::new_request_id();
    let started = Instant::now();
    let result = execute_get_operation(&state.operations, request);
    log_command_result("git_get_operation", &request_id, started, &result);
    result
}

#[tauri::command]
pub fn git_cancel_operation(
    state: State<'_, AppState>,
    request: CancelOperationRequest,
) -> Result<CancelOperationResponse, AppError> {
    let request_id = crate::logging::new_request_id();
    let started = Instant::now();
    let result = execute_cancel_operation(&state.operations, request);
    log_command_result("git_cancel_operation", &request_id, started, &result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::cancellation::CancellationToken;
    use crate::application::changes::ChangesService;
    use crate::application::git_ports::{ChangesError, ChangesErrorKind, GitChangesPort};
    use crate::application::operations::NoopOperationEventSink;
    use crate::application::ports::BoxFuture;
    use crate::domain::changes::{DiffHunk, DiffLine, DiffLineKind};
    use std::path::Path;
    use std::sync::Mutex;
    use std::time::Duration;

    struct CommandFakePort {
        status_kind: Mutex<Option<CommandPortBehavior>>,
        diff_result: Mutex<Option<Result<FileDiff, ChangesError>>>,
    }

    enum CommandPortBehavior {
        Status(Vec<ChangedFile>),
        Error(ChangesError),
        WaitCancellation,
    }

    impl CommandFakePort {
        fn status(behavior: CommandPortBehavior) -> Arc<dyn GitChangesPort> {
            Arc::new(Self {
                status_kind: Mutex::new(Some(behavior)),
                diff_result: Mutex::new(None),
            })
        }

        fn diff(result: Result<FileDiff, ChangesError>) -> Arc<dyn GitChangesPort> {
            Arc::new(Self {
                status_kind: Mutex::new(None),
                diff_result: Mutex::new(Some(result)),
            })
        }
    }

    impl GitChangesPort for CommandFakePort {
        fn get_status<'a>(
            &'a self,
            _repository_path: &'a Path,
            cancellation: CancellationToken,
        ) -> BoxFuture<'a, Result<Vec<ChangedFile>, ChangesError>> {
            let behavior = self.status_kind.lock().expect("lock").take();
            Box::pin(async move {
                match behavior {
                    Some(CommandPortBehavior::Status(files)) => Ok(files),
                    Some(CommandPortBehavior::Error(error)) => Err(error),
                    Some(CommandPortBehavior::WaitCancellation) => {
                        while !cancellation.is_cancelled() {
                            tokio::time::sleep(Duration::from_millis(1)).await;
                        }
                        Err(ChangesError::cancelled())
                    }
                    None => Ok(Vec::new()),
                }
            })
        }

        fn get_file_diff<'a>(
            &'a self,
            _repository_path: &'a Path,
            _path: &'a RepoPath,
            _old_path: Option<&'a RepoPath>,
            _scope: DiffScope,
            _cancellation: CancellationToken,
        ) -> BoxFuture<'a, Result<FileDiff, ChangesError>> {
            let result = self
                .diff_result
                .lock()
                .expect("lock")
                .take()
                .unwrap_or_else(|| Err(ChangesError::internal("fake diff result is missing")));
            Box::pin(async move { result })
        }
    }

    fn make_registry(port: Arc<dyn GitChangesPort>) -> Arc<OperationRegistry> {
        Arc::new(OperationRegistry::new(
            ChangesService::new(port),
            Arc::new(NoopOperationEventSink),
        ))
    }

    fn path(value: &str) -> RepoPath {
        RepoPath::parse(value).expect("path")
    }

    fn changed_file(index: ChangeStatus, worktree: ChangeStatus) -> ChangedFile {
        ChangedFile::new(path("src/lib.rs"), None, index, worktree).expect("changed file")
    }

    async fn wait_terminal(
        registry: &Arc<OperationRegistry>,
        id: OperationId,
    ) -> OperationSnapshot {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let snapshot = registry.get_operation(id).expect("operation");
                if snapshot.state().is_terminal() {
                    return snapshot;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("terminal state")
    }

    #[test]
    fn dto_serialization_and_unknown_field_rejection() {
        let request = StartGitStatusRequest {
            repository_path: "C:/repo".to_owned(),
        };
        let value = serde_json::to_value(&request).expect("serialize");
        assert_eq!(value["repositoryPath"], "C:/repo");
        let parsed: StartGitStatusRequest =
            serde_json::from_value(value.clone()).expect("deserialize");
        assert_eq!(parsed, request);
        let mut unknown = value;
        unknown["extra"] = serde_json::json!(true);
        assert!(serde_json::from_value::<StartGitStatusRequest>(unknown).is_err());

        let diff_request = serde_json::json!({
            "repositoryPath": "C:/repo",
            "path": "file.txt",
            "oldPath": null,
            "scope": "staged"
        });
        let parsed: StartGitFileDiffRequest =
            serde_json::from_value(diff_request.clone()).expect("diff request");
        assert_eq!(parsed.old_path, None);
        assert!(matches!(parsed.scope, DiffScopeDto::Staged));

        let missing_old = serde_json::json!({
            "repositoryPath": "C:/repo",
            "path": "file.txt",
            "scope": "unstaged"
        });
        assert!(serde_json::from_value::<StartGitFileDiffRequest>(missing_old).is_ok());

        let invalid_scope = serde_json::json!({
            "repositoryPath": "C:/repo",
            "path": "file.txt",
            "scope": "unknown"
        });
        assert!(serde_json::from_value::<StartGitFileDiffRequest>(invalid_scope).is_err());

        let unknown = serde_json::json!({
            "repositoryPath": "C:/repo",
            "path": "file.txt",
            "scope": "staged",
            "command": "rm -rf"
        });
        assert!(serde_json::from_value::<StartGitFileDiffRequest>(unknown).is_err());
    }

    #[test]
    fn dto_formats_operation_id_as_string_and_maps_domain_payloads() {
        let id = OperationIdDto::from(OperationId::parse_decimal("17").expect("id"));
        assert_eq!(serde_json::to_value(&id).expect("serialize"), "17");
        let request: GetOperationRequest =
            serde_json::from_value(serde_json::json!({"operationId": "17"})).expect("get request");
        assert_eq!(request.operation_id, id);

        let file = changed_file(ChangeStatus::Modified, ChangeStatus::Modified);
        let status = GitStatusDto::from(vec![file].as_slice());
        let json = serde_json::to_value(&status).expect("status json");
        assert_eq!(json["files"][0]["path"], "src/lib.rs");
        assert_eq!(json["files"][0]["indexStatus"], "modified");
        assert_eq!(json["files"][0]["worktreeStatus"], "modified");
        assert!(json["files"][0]["originalPath"].is_null());

        let hunk = DiffHunk::new(
            0,
            0,
            1,
            1,
            "",
            vec![DiffLine::new(DiffLineKind::Addition, None, Some(1), "line", true).expect("line")],
        )
        .expect("hunk");
        let diff = FileDiff::new(
            path("new name.txt"),
            Some(path("old name.txt")),
            DiffScope::Staged,
            false,
            false,
            vec![hunk],
        )
        .expect("diff");
        let dto = GitFileDiffDto::from(&diff);
        let json = serde_json::to_value(&dto).expect("diff json");
        assert_eq!(json["path"], "new name.txt");
        assert_eq!(json["oldPath"], "old name.txt");
        assert_eq!(json["scope"], "staged");
        assert_eq!(json["isBinary"], false);
        assert_eq!(json["modeChanged"], false);
        assert_eq!(json["stats"]["additions"], 1);
        assert_eq!(json["stats"]["deletions"], 0);
        assert_eq!(json["hunks"][0]["oldStart"], 0);
        assert_eq!(json["hunks"][0]["lines"][0]["kind"], "addition");
        assert_eq!(json["hunks"][0]["lines"][0]["noNewline"], true);

        let binary = FileDiff::binary(path("image.bin"), None, DiffScope::Staged).expect("binary");
        let json = serde_json::to_value(GitFileDiffDto::from(&binary)).expect("binary json");
        assert_eq!(json["isBinary"], true);
        assert_eq!(json["hunks"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn execute_start_status_returns_string_id_and_get_recovers_result() {
        let port = CommandFakePort::status(CommandPortBehavior::Status(vec![changed_file(
            ChangeStatus::Modified,
            ChangeStatus::None,
        )]));
        let registry = make_registry(port);
        let response = execute_start_status(
            &registry,
            StartGitStatusRequest {
                repository_path: "C:/repo".to_owned(),
            },
        )
        .expect("start");
        assert_eq!(response.state, OperationStatusDto::Running);
        assert!(response.operation_id.0.parse::<u64>().expect("numeric") >= 1);

        let id = OperationId::parse_decimal(&response.operation_id.0).expect("id");
        let snapshot = wait_terminal(&registry, id).await;
        let response = execute_get_operation(
            &registry,
            GetOperationRequest {
                operation_id: response.operation_id.clone(),
            },
        )
        .expect("get");
        assert_eq!(response.state, OperationStatusDto::Succeeded);
        assert!(response.error.is_none());
        assert_eq!(
            response.status.expect("status").files[0].worktree_status,
            ChangeStatusDto::None
        );
        assert!(response.file_diff.is_none());
        assert_eq!(snapshot.sequence(), response.sequence);
    }

    #[tokio::test]
    async fn execute_start_file_diff_maps_result_and_scope() {
        let file_diff = FileDiff::empty(path("file.txt"), None, DiffScope::Unstaged).expect("diff");
        let registry = make_registry(CommandFakePort::diff(Ok(file_diff)));
        let response = execute_start_file_diff(
            &registry,
            StartGitFileDiffRequest {
                repository_path: "C:/repo".to_owned(),
                path: "file.txt".to_owned(),
                old_path: None,
                scope: DiffScopeDto::Unstaged,
            },
        )
        .expect("start diff");
        let id = OperationId::parse_decimal(&response.operation_id.0).expect("id");
        wait_terminal(&registry, id).await;
        let response = execute_get_operation(
            &registry,
            GetOperationRequest {
                operation_id: response.operation_id,
            },
        )
        .expect("get diff");
        assert_eq!(response.state, OperationStatusDto::Succeeded);
        let file_diff = response.file_diff.expect("file diff");
        assert_eq!(file_diff.scope, DiffScopeDto::Unstaged);
        assert_eq!(file_diff.path, "file.txt");
        assert!(response.status.is_none());
    }

    #[tokio::test]
    async fn invalid_requests_map_to_safe_public_error_codes() {
        let registry = make_registry(CommandFakePort::status(CommandPortBehavior::Status(vec![])));

        let error = execute_start_status(
            &registry,
            StartGitStatusRequest {
                repository_path: String::new(),
            },
        )
        .expect_err("empty repository");
        assert_eq!(error.code, crate::errors::codes::GIT_REPOSITORY_INVALID);
        assert_eq!(error.category, crate::errors::ErrorCategory::Validation);

        let error = execute_start_file_diff(
            &registry,
            StartGitFileDiffRequest {
                repository_path: "C:/repo".to_owned(),
                path: "../escape.txt".to_owned(),
                old_path: None,
                scope: DiffScopeDto::Unstaged,
            },
        )
        .expect_err("invalid path");
        assert_eq!(error.code, crate::errors::codes::GIT_PATH_INVALID);

        let error = execute_get_operation(
            &registry,
            GetOperationRequest {
                operation_id: OperationIdDto("not-a-number".to_owned()),
            },
        )
        .expect_err("invalid operation id");
        assert_eq!(error.code, crate::errors::codes::VALIDATION_ERROR);

        let error = execute_get_operation(
            &registry,
            GetOperationRequest {
                operation_id: OperationIdDto("999".to_owned()),
            },
        )
        .expect_err("unknown operation");
        assert_eq!(error.code, crate::errors::codes::OPERATION_NOT_FOUND);
        assert_eq!(error.category, crate::errors::ErrorCategory::NotFound);
        assert!(!error.message.contains("999"));
    }

    #[tokio::test]
    async fn cancel_running_finished_and_unknown_operations() {
        let registry = make_registry(CommandFakePort::status(
            CommandPortBehavior::WaitCancellation,
        ));
        let started = execute_start_status(
            &registry,
            StartGitStatusRequest {
                repository_path: "C:/repo".to_owned(),
            },
        )
        .expect("start");
        let request = CancelOperationRequest {
            operation_id: started.operation_id.clone(),
        };
        let first = execute_cancel_operation(&registry, request.clone()).expect("cancel");
        assert!(first.accepted);
        assert_eq!(first.state, OperationStatusDto::Cancelling);
        let second = execute_cancel_operation(&registry, request).expect("repeat cancel");
        assert!(!second.accepted);
        assert_eq!(second.state, OperationStatusDto::Cancelling);

        let id = OperationId::parse_decimal(&started.operation_id.0).expect("id");
        let snapshot = wait_terminal(&registry, id).await;
        assert_eq!(snapshot.state(), OperationState::Cancelled);
        let error = execute_cancel_operation(
            &registry,
            CancelOperationRequest {
                operation_id: started.operation_id,
            },
        )
        .expect_err("terminal cancel");
        assert_eq!(error.code, crate::errors::codes::OPERATION_ALREADY_FINISHED);
        assert_eq!(error.category, crate::errors::ErrorCategory::Conflict);
    }

    #[tokio::test]
    async fn operation_errors_map_to_public_error_codes() {
        let port = CommandFakePort::status(CommandPortBehavior::Error(ChangesError::new(
            ChangesErrorKind::RepositoryNotFound,
        )));
        let registry = make_registry(port);
        let started = execute_start_status(
            &registry,
            StartGitStatusRequest {
                repository_path: "C:/missing".to_owned(),
            },
        )
        .expect("starts operation");
        let id = OperationId::parse_decimal(&started.operation_id.0).expect("id");
        wait_terminal(&registry, id).await;
        let response = execute_get_operation(
            &registry,
            GetOperationRequest {
                operation_id: started.operation_id,
            },
        )
        .expect("get");
        assert_eq!(response.state, OperationStatusDto::Failed);
        assert!(response.status.is_none());
        assert!(response.file_diff.is_none());
        let error = response.error.expect("safe error");
        assert_eq!(error.code, crate::errors::codes::GIT_REPOSITORY_NOT_FOUND);
        assert_eq!(error.category, crate::errors::ErrorCategory::NotFound);
        assert!(!error.message.contains("C:/missing"));

        let other_port = CommandFakePort::status(CommandPortBehavior::Error(ChangesError::new(
            ChangesErrorKind::TooManyOperations { limit: 4 },
        )));
        let other_registry = make_registry(other_port);
        let started = execute_start_status(
            &other_registry,
            StartGitStatusRequest {
                repository_path: "C:/repo".to_owned(),
            },
        )
        .expect("starts operation");
        let id = OperationId::parse_decimal(&started.operation_id.0).expect("id");
        wait_terminal(&other_registry, id).await;
        let response = execute_get_operation(
            &other_registry,
            GetOperationRequest {
                operation_id: started.operation_id,
            },
        )
        .expect("get");
        let error = response.error.expect("safe error");
        assert_eq!(error.code, crate::errors::codes::TOO_MANY_OPERATIONS);
        assert!(error.retryable);
    }
}
