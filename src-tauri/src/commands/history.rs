use std::time::Instant;

use serde::{Deserialize, Serialize};
use tauri::State;
use ts_rs::TS;

use crate::app::state::AppState;
use crate::application::git_ports::ChangesError;
use crate::application::history::{CommitDiffRequest, HistoryCommitDiff, HistoryRequest};
use crate::application::operations::OperationRegistry;
use crate::commands::changes::{
    parse_repository_path, DiffHunkDto, DiffStatsDto, StartGitOperationResponse,
};
use crate::commands::log_command_result;
use crate::domain::changes::RepoPath;
use crate::domain::history::{
    validate_page_size, CommitOid, HistoryCommit, HistoryCursor, HistoryFilter, HistoryFilterKind,
    HistoryModelError, HistoryPage, HistorySearchQuery, HistorySnapshotId, LocalRefKind,
    LocalRefsSnapshot, DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE,
};
use crate::errors::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub enum HistoryFilterKindDto {
    Head,
    AllLocalRefs,
    Branch,
    Tag,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryFilterDto {
    pub kind: HistoryFilterKindDto,
    #[serde(default)]
    pub name: Option<String>,
}

impl From<&HistoryFilter> for HistoryFilterDto {
    fn from(value: &HistoryFilter) -> Self {
        let kind = match value.kind() {
            HistoryFilterKind::Head => HistoryFilterKindDto::Head,
            HistoryFilterKind::AllLocalRefs => HistoryFilterKindDto::AllLocalRefs,
            HistoryFilterKind::Branch => HistoryFilterKindDto::Branch,
            HistoryFilterKind::Tag => HistoryFilterKindDto::Tag,
        };
        Self {
            kind,
            name: value.ref_name().map(|name| name.as_str().to_owned()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub enum HistoryRefKindDto {
    Branch,
    Tag,
}

impl From<LocalRefKind> for HistoryRefKindDto {
    fn from(value: LocalRefKind) -> Self {
        match value {
            LocalRefKind::Branch => Self::Branch,
            LocalRefKind::Tag => Self::Tag,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct HistoryRefDto {
    pub full_name: String,
    pub short_name: String,
    pub kind: HistoryRefKindDto,
    pub target_oid: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct HistoryCommitDto {
    pub oid: String,
    pub parents: Vec<String>,
    pub author_name: String,
    pub author_email: String,
    #[ts(type = "number")]
    pub author_timestamp: i64,
    pub committer_name: String,
    pub committer_email: String,
    #[ts(type = "number")]
    pub committer_timestamp: i64,
    pub subject: String,
    pub body: String,
}

impl From<&HistoryCommit> for HistoryCommitDto {
    fn from(value: &HistoryCommit) -> Self {
        Self {
            oid: value.oid().as_str().to_owned(),
            parents: value
                .parents()
                .iter()
                .map(|parent| parent.as_str().to_owned())
                .collect(),
            author_name: value.author_name().to_owned(),
            author_email: value.author_email().to_owned(),
            author_timestamp: value.author_timestamp(),
            committer_name: value.committer_name().to_owned(),
            committer_email: value.committer_email().to_owned(),
            committer_timestamp: value.committer_timestamp(),
            subject: value.subject().to_owned(),
            body: value.body().to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct HistoryPageDto {
    pub snapshot_id: String,
    pub filter: HistoryFilterDto,
    pub head_oid: Option<String>,
    pub head_branch: Option<String>,
    pub refs: Vec<HistoryRefDto>,
    pub commits: Vec<HistoryCommitDto>,
    pub next_cursor: Option<String>,
    pub has_more: bool,
    pub reached_limit: bool,
}

/// Converts domain refs snapshot into DTO fields inside `HistoryPageDto`.
struct PageRefsSnapshot<'a>(&'a LocalRefsSnapshot);

impl From<PageRefsSnapshot<'_>> for Vec<HistoryRefDto> {
    fn from(value: PageRefsSnapshot<'_>) -> Self {
        value
            .0
            .refs()
            .iter()
            .map(|local_ref| HistoryRefDto {
                full_name: local_ref.full_name().to_owned(),
                short_name: local_ref.short_name().as_str().to_owned(),
                kind: local_ref.kind().into(),
                target_oid: local_ref.target_oid().as_str().to_owned(),
            })
            .collect()
    }
}

impl From<&HistoryPage> for HistoryPageDto {
    fn from(value: &HistoryPage) -> Self {
        let refs = value.refs();
        Self {
            snapshot_id: value.snapshot_id().as_str().to_owned(),
            filter: HistoryFilterDto::from(value.filter()),
            head_oid: refs.head_oid().map(|oid| oid.as_str().to_owned()),
            head_branch: refs.head_branch().map(|branch| branch.as_str().to_owned()),
            refs: Vec::<HistoryRefDto>::from(PageRefsSnapshot(refs)),
            commits: value.commits().iter().map(HistoryCommitDto::from).collect(),
            next_cursor: value.next_cursor().map(|cursor| cursor.as_str().to_owned()),
            has_more: value.has_more(),
            reached_limit: value.reached_limit(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct CommitDiffFileDto {
    pub path: String,
    pub old_path: Option<String>,
    pub is_binary: bool,
    pub mode_changed: bool,
    pub hunks: Vec<DiffHunkDto>,
    pub stats: DiffStatsDto,
}

impl From<&crate::domain::changes::FileDiff> for CommitDiffFileDto {
    fn from(value: &crate::domain::changes::FileDiff) -> Self {
        Self {
            path: value.path().as_str().to_owned(),
            old_path: value.old_path().map(|path| path.as_str().to_owned()),
            is_binary: value.is_binary(),
            mode_changed: value.mode_changed(),
            hunks: value.hunks().iter().map(DiffHunkDto::from).collect(),
            stats: value.stats().into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct CommitDiffDto {
    pub snapshot_id: String,
    pub commit_oid: String,
    pub parent_oid: Option<String>,
    pub files: Vec<CommitDiffFileDto>,
}

impl From<&HistoryCommitDiff> for CommitDiffDto {
    fn from(value: &HistoryCommitDiff) -> Self {
        Self {
            snapshot_id: value.snapshot_id().as_str().to_owned(),
            commit_oid: value.commit_oid().as_str().to_owned(),
            parent_oid: value.parent_oid().map(|oid| oid.as_str().to_owned()),
            files: value.files().iter().map(CommitDiffFileDto::from).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartGitHistoryRequest {
    pub repository_path: String,
    #[serde(default)]
    pub filter: Option<HistoryFilterDto>,
    #[serde(default)]
    pub page_size: Option<u32>,
    #[serde(default)]
    pub snapshot_id: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartGitCommitDiffRequest {
    pub repository_path: String,
    pub snapshot_id: String,
    pub commit_oid: String,
}

fn history_request_error(operation: &'static str, reason: impl Into<String>) -> AppError {
    ChangesError::history_request_invalid(reason).to_app_error(operation)
}

fn parse_filter(dto: HistoryFilterDto, operation: &'static str) -> Result<HistoryFilter, AppError> {
    match dto.kind {
        HistoryFilterKindDto::Head => {
            if dto.name.is_some() {
                return Err(history_request_error(
                    operation,
                    "head filter must not include a ref name",
                ));
            }
            Ok(HistoryFilter::Head)
        }
        HistoryFilterKindDto::AllLocalRefs => {
            if dto.name.is_some() {
                return Err(history_request_error(
                    operation,
                    "all-local-refs filter must not include a ref name",
                ));
            }
            Ok(HistoryFilter::AllLocalRefs)
        }
        HistoryFilterKindDto::Branch => {
            let name = dto
                .name
                .ok_or_else(|| history_request_error(operation, "branch filter requires a name"))?;
            HistoryFilter::parse_branch(&name)
                .map_err(|error| history_request_error(operation, error.to_string()))
        }
        HistoryFilterKindDto::Tag => {
            let name = dto
                .name
                .ok_or_else(|| history_request_error(operation, "tag filter requires a name"))?;
            HistoryFilter::parse_tag(&name)
                .map_err(|error| history_request_error(operation, error.to_string()))
        }
    }
}

fn parse_page_size(page_size: Option<u32>, operation: &'static str) -> Result<usize, AppError> {
    let raw = match page_size {
        None => DEFAULT_PAGE_SIZE,
        Some(value) => usize::try_from(value)
            .map_err(|_| history_request_error(operation, "page size is invalid"))?,
    };
    validate_page_size(Some(raw)).map_err(|error| match error {
        HistoryModelError::InvalidPageSize { .. } => history_request_error(
            operation,
            format!("page size must be between 1 and {MAX_PAGE_SIZE}"),
        ),
        other => history_request_error(operation, other.to_string()),
    })
}

fn parse_search(
    value: Option<String>,
    operation: &'static str,
) -> Result<Option<HistorySearchQuery>, AppError> {
    match value {
        None => Ok(None),
        Some(raw) if raw.trim().is_empty() => Ok(None),
        Some(raw) => HistorySearchQuery::parse(&raw)
            .map(Some)
            .map_err(|error| history_request_error(operation, error.to_string())),
    }
}

fn parse_history_path(
    value: Option<String>,
    operation: &'static str,
) -> Result<Option<RepoPath>, AppError> {
    match value {
        None => Ok(None),
        Some(raw) if raw.is_empty() => Err(history_request_error(
            operation,
            "history path must not be empty",
        )),
        Some(raw) => RepoPath::parse(&raw)
            .map(Some)
            .map_err(|_| history_request_error(operation, "history path is invalid")),
    }
}

pub fn parse_history_request(
    request: StartGitHistoryRequest,
    operation: &'static str,
) -> Result<HistoryRequest, AppError> {
    let repository_path = parse_repository_path(request.repository_path, operation)?;
    let page_size = parse_page_size(request.page_size, operation)?;
    let search = parse_search(request.search, operation)?;
    let path = parse_history_path(request.path, operation)?;
    match (request.snapshot_id, request.cursor) {
        (None, None) => {
            let filter = match request.filter {
                Some(dto) => parse_filter(dto, operation)?,
                None => HistoryFilter::Head,
            };
            Ok(HistoryRequest::Initial {
                repository_path,
                filter,
                page_size,
                search,
                path,
            })
        }
        (Some(snapshot_raw), Some(cursor_raw)) => {
            let snapshot_id = HistorySnapshotId::parse(&snapshot_raw)
                .map_err(|_| history_request_error(operation, "history snapshot id is invalid"))?;
            let cursor = HistoryCursor::parse(&cursor_raw).map_err(|_| {
                ChangesError::new(
                    crate::application::git_ports::ChangesErrorKind::HistoryCursorInvalid,
                )
                .to_app_error(operation)
            })?;
            let filter = match request.filter {
                Some(dto) => Some(parse_filter(dto, operation)?),
                None => None,
            };
            Ok(HistoryRequest::Page {
                repository_path,
                filter,
                page_size,
                snapshot_id,
                cursor,
                search,
                path,
            })
        }
        _ => Err(ChangesError::history_request_invalid(
            "history snapshot id and cursor must be provided together",
        )
        .to_app_error(operation)),
    }
}

pub fn parse_commit_diff_request(
    request: StartGitCommitDiffRequest,
    operation: &'static str,
) -> Result<CommitDiffRequest, AppError> {
    let repository_path = parse_repository_path(request.repository_path, operation)?;
    let snapshot_id = HistorySnapshotId::parse(&request.snapshot_id)
        .map_err(|_| history_request_error(operation, "history snapshot id is invalid"))?;
    let commit_oid = CommitOid::parse(&request.commit_oid)
        .map_err(|_| history_request_error(operation, "commit object id is invalid"))?;
    Ok(CommitDiffRequest::new(
        repository_path,
        snapshot_id,
        commit_oid,
    ))
}

pub fn execute_start_history(
    registry: &std::sync::Arc<OperationRegistry>,
    request: StartGitHistoryRequest,
) -> Result<StartGitOperationResponse, AppError> {
    let parsed = parse_history_request(request, "git.start_history")?;
    registry
        .start_history(parsed)
        .map(StartGitOperationResponse::from)
        .map_err(|error| error.to_app_error("git.start_history"))
}

pub fn execute_start_commit_diff(
    registry: &std::sync::Arc<OperationRegistry>,
    request: StartGitCommitDiffRequest,
) -> Result<StartGitOperationResponse, AppError> {
    let parsed = parse_commit_diff_request(request, "git.start_commit_diff")?;
    registry
        .start_commit_diff(parsed)
        .map(StartGitOperationResponse::from)
        .map_err(|error| error.to_app_error("git.start_commit_diff"))
}

#[tauri::command]
pub async fn git_start_history(
    state: State<'_, AppState>,
    request: StartGitHistoryRequest,
) -> Result<StartGitOperationResponse, AppError> {
    let request_id = crate::logging::new_request_id();
    let started = Instant::now();
    let result = execute_start_history(&state.operations, request);
    log_command_result("git_start_history", &request_id, started, &result);
    result
}

#[tauri::command]
pub async fn git_start_commit_diff(
    state: State<'_, AppState>,
    request: StartGitCommitDiffRequest,
) -> Result<StartGitOperationResponse, AppError> {
    let request_id = crate::logging::new_request_id();
    let started = Instant::now();
    let result = execute_start_commit_diff(&state.operations, request);
    log_command_result("git_start_commit_diff", &request_id, started, &result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::cancellation::CancellationToken;
    use crate::application::changes::ChangesService;
    use crate::application::git_ports::{GitChangesPort, GitHistoryPort};
    use crate::application::history::HistoryService;
    use crate::application::operations::{NoopOperationEventSink, OperationId};
    use crate::application::ports::BoxFuture;
    use crate::domain::changes::{ChangedFile, DiffScope, FileDiff, RepoPath};
    use crate::domain::history::{CommitOid, HistoryCommit, LocalRef, LocalRefKind, LocalRefName};
    use crate::errors::{codes, ErrorCategory};
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    struct EmptyChangesPort;
    impl GitChangesPort for EmptyChangesPort {
        fn get_status<'a>(
            &'a self,
            _repository_path: &'a Path,
            _cancellation: CancellationToken,
        ) -> BoxFuture<'a, Result<Vec<ChangedFile>, crate::application::git_ports::ChangesError>>
        {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn get_file_diff<'a>(
            &'a self,
            _repository_path: &'a Path,
            _path: &'a RepoPath,
            _old_path: Option<&'a RepoPath>,
            _scope: DiffScope,
            _cancellation: CancellationToken,
        ) -> BoxFuture<'a, Result<FileDiff, crate::application::git_ports::ChangesError>> {
            Box::pin(async { Err(ChangesError::internal("unused")) })
        }
    }

    struct StaticHistoryPort;
    impl GitHistoryPort for StaticHistoryPort {
        fn read_refs<'a>(
            &'a self,
            _repository_path: &'a Path,
            _cancellation: CancellationToken,
        ) -> BoxFuture<'a, Result<LocalRefsSnapshot, ChangesError>> {
            let target = CommitOid::parse(&"a".repeat(40)).expect("oid");
            let local_ref = LocalRef::new("refs/heads/main", LocalRefKind::Branch, target.clone())
                .expect("ref");
            let snapshot = LocalRefsSnapshot::new(
                Some(target),
                Some(LocalRefName::parse("main").expect("name")),
                vec![local_ref],
            )
            .expect("snapshot");
            Box::pin(async move { Ok(snapshot) })
        }

        fn read_commits<'a>(
            &'a self,
            _repository_path: &'a Path,
            _tips: &'a [CommitOid],
            _max_count: usize,
            _path: Option<&'a RepoPath>,
            _cancellation: CancellationToken,
        ) -> BoxFuture<'a, Result<Vec<HistoryCommit>, ChangesError>> {
            let commit = HistoryCommit::new(
                CommitOid::parse(&"a".repeat(40)).expect("oid"),
                Vec::new(),
                "Alice".to_owned(),
                "alice@example.com".to_owned(),
                1,
                "Alice".to_owned(),
                "alice@example.com".to_owned(),
                2,
                "subject".to_owned(),
            )
            .expect("commit");
            Box::pin(async move { Ok(vec![commit]) })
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

    fn make_registry() -> Arc<OperationRegistry> {
        Arc::new(OperationRegistry::new_with_history(
            ChangesService::new(Arc::new(EmptyChangesPort)),
            HistoryService::new(Arc::new(StaticHistoryPort)),
            Arc::new(NoopOperationEventSink),
        ))
    }

    async fn wait_terminal(
        registry: &Arc<OperationRegistry>,
        id: OperationId,
    ) -> crate::application::operations::OperationSnapshot {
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
        .expect("terminal")
    }

    fn base_request() -> StartGitHistoryRequest {
        StartGitHistoryRequest {
            repository_path: "C:/repo".to_owned(),
            filter: None,
            page_size: None,
            snapshot_id: None,
            cursor: None,
            search: None,
            path: None,
        }
    }

    #[test]
    fn request_validation_rejects_unknown_fields_and_invalid_inputs() {
        let value = serde_json::json!({
            "repositoryPath": "C:/repo",
            "filter": { "kind": "branch", "name": "main" },
            "pageSize": 50,
            "snapshotId": null,
            "cursor": null
        });
        let request: StartGitHistoryRequest = serde_json::from_value(value).expect("deserialize");
        assert_eq!(request.page_size, Some(50));

        let unknown = serde_json::json!({
            "repositoryPath": "C:/repo",
            "operation": "rm"
        });
        assert!(serde_json::from_value::<StartGitHistoryRequest>(unknown).is_err());

        for invalid in [
            StartGitHistoryRequest {
                filter: Some(HistoryFilterDto {
                    kind: HistoryFilterKindDto::Head,
                    name: Some("main".to_owned()),
                }),
                ..base_request()
            },
            StartGitHistoryRequest {
                filter: Some(HistoryFilterDto {
                    kind: HistoryFilterKindDto::Branch,
                    name: None,
                }),
                ..base_request()
            },
            StartGitHistoryRequest {
                filter: Some(HistoryFilterDto {
                    kind: HistoryFilterKindDto::Branch,
                    name: Some("--option".to_owned()),
                }),
                ..base_request()
            },
            StartGitHistoryRequest {
                page_size: Some(0),
                ..base_request()
            },
            StartGitHistoryRequest {
                page_size: Some(201),
                ..base_request()
            },
            StartGitHistoryRequest {
                snapshot_id: Some("a".repeat(64)),
                ..base_request()
            },
            StartGitHistoryRequest {
                snapshot_id: Some("short".to_owned()),
                cursor: Some("b".repeat(64)),
                ..base_request()
            },
            StartGitHistoryRequest {
                snapshot_id: Some("a".repeat(64)),
                cursor: Some("short".to_owned()),
                ..base_request()
            },
        ] {
            let error =
                parse_history_request(invalid, "git.start_history").expect_err("invalid request");
            assert!(
                matches!(
                    error.code.as_str(),
                    codes::HISTORY_REQUEST_INVALID | codes::HISTORY_CURSOR_INVALID
                ),
                "unexpected code {}",
                error.code
            );
        }
    }

    #[test]
    fn filter_mapping_is_strict_and_canonical() {
        let head = parse_filter(
            HistoryFilterDto {
                kind: HistoryFilterKindDto::Head,
                name: None,
            },
            "git.start_history",
        )
        .expect("head");
        assert_eq!(head, HistoryFilter::Head);
        let all = parse_filter(
            HistoryFilterDto {
                kind: HistoryFilterKindDto::AllLocalRefs,
                name: None,
            },
            "git.start_history",
        )
        .expect("all");
        assert_eq!(all, HistoryFilter::AllLocalRefs);
        let branch = parse_filter(
            HistoryFilterDto {
                kind: HistoryFilterKindDto::Branch,
                name: Some("feature/x".to_owned()),
            },
            "git.start_history",
        )
        .expect("branch");
        assert_eq!(branch.ref_name().expect("name").as_str(), "feature/x");
        let tag = parse_filter(
            HistoryFilterDto {
                kind: HistoryFilterKindDto::Tag,
                name: Some("v1.0".to_owned()),
            },
            "git.start_history",
        )
        .expect("tag");
        assert_eq!(tag.ref_name().expect("name").as_str(), "v1.0");
    }

    #[tokio::test]
    async fn execute_start_history_returns_typed_page_and_rejects_cursor_badness() {
        let registry = make_registry();
        let response = execute_start_history(&registry, base_request()).expect("start");
        let id = OperationId::parse_decimal(&response.operation_id.0).expect("id");
        wait_terminal(&registry, id).await;
        let got = crate::commands::changes::execute_get_operation(
            &registry,
            crate::commands::changes::GetOperationRequest {
                operation_id: response.operation_id.clone(),
            },
        )
        .expect("get");
        assert_eq!(
            got.state,
            crate::commands::changes::OperationStatusDto::Succeeded
        );
        let page = got.history_result.expect("history result");
        assert_eq!(page.commits.len(), 1);
        assert_eq!(page.commits[0].subject, "subject");
        assert_eq!(page.head_branch.as_deref(), Some("main"));
        assert_eq!(page.refs[0].short_name, "main");
        assert_eq!(page.refs[0].kind, HistoryRefKindDto::Branch);
        assert_eq!(page.filter.kind, HistoryFilterKindDto::Head);
        assert!(page.next_cursor.is_none());
        assert!(!page.has_more);
        assert!(!page.reached_limit);

        let bad_cursor = StartGitHistoryRequest {
            snapshot_id: Some("a".repeat(64)),
            cursor: Some("z".repeat(64)),
            ..base_request()
        };
        let error = execute_start_history(&registry, bad_cursor).expect_err("bad cursor");
        assert_eq!(error.code, codes::HISTORY_CURSOR_INVALID);
        assert_eq!(error.category, ErrorCategory::Validation);

        let unknown_cursor = StartGitHistoryRequest {
            snapshot_id: Some("a".repeat(64)),
            cursor: Some("b".repeat(64)),
            ..base_request()
        };
        let response = execute_start_history(&registry, unknown_cursor).expect("starts");
        let id = OperationId::parse_decimal(&response.operation_id.0).expect("id");
        let snapshot = wait_terminal(&registry, id).await;
        let error = snapshot
            .error()
            .expect("operation error")
            .to_app_error("test");
        assert_eq!(error.code, codes::HISTORY_SNAPSHOT_NOT_FOUND);

        let missing_code = execute_start_history(
            &registry,
            StartGitHistoryRequest {
                repository_path: String::new(),
                ..base_request()
            },
        )
        .expect_err("empty repo");
        assert_eq!(missing_code.code, codes::GIT_REPOSITORY_INVALID);
        assert_eq!(crate::application::app_info::IPC_PROTOCOL_VERSION, 4);
    }
}
