use std::path::Path;

use crate::application::cancellation::CancellationToken;
use crate::application::git_ports::{
    ChangesError, ChangesErrorKind, CleanupFailure, CleanupFailureKind, GitChangesPort,
};
use crate::application::ports::BoxFuture;
use crate::domain::changes::{ChangedFile, DiffScope, FileDiff, RepoPath, RepoPathError};

use super::diff::parse_diff;
use super::error::{CleanupError, GitError, GitErrorKind};
use super::git_command::GitCommand;
use super::limits::{DIFF_STDOUT_LIMIT, STATUS_STDOUT_LIMIT};
use super::path::RepositoryRoot;
use super::runner::{GitRunner, RunOptions};
use super::status::{parse_status, StatusKind};
use super::untracked::{synthetic_untracked_diff, UntrackedDiffError, UntrackedDiffErrorKind};

/// Infrastructure adapter implementing `GitChangesPort` through the typed
/// `GitCommand`/`GitRunner`/parser pipeline and synthetic untracked diffs.
/// Global operation admission/cancellation is owned by Application's
/// `OperationRegistry`; the adapter intentionally has no second limiter.
#[derive(Debug, Default, Clone)]
pub struct CliGitChangesAdapter;

impl CliGitChangesAdapter {
    pub fn new() -> Self {
        Self
    }
}

impl GitChangesPort for CliGitChangesAdapter {
    fn get_status<'a>(
        &'a self,
        repository_path: &'a Path,
        cancellation: CancellationToken,
    ) -> BoxFuture<'a, Result<Vec<ChangedFile>, ChangesError>> {
        let repository_path = repository_path.to_path_buf();
        Box::pin(async move {
            if cancellation.is_cancelled() {
                return Err(ChangesError::cancelled());
            }
            let run_token = cancellation.clone();
            let result = tokio::task::spawn_blocking(move || {
                get_status_blocking(&repository_path, &run_token)
            })
            .await;
            finish_async_result(result, &cancellation)
        })
    }

    fn get_file_diff<'a>(
        &'a self,
        repository_path: &'a Path,
        path: &'a RepoPath,
        old_path: Option<&'a RepoPath>,
        scope: DiffScope,
        cancellation: CancellationToken,
    ) -> BoxFuture<'a, Result<FileDiff, ChangesError>> {
        let repository_path = repository_path.to_path_buf();
        let path = path.clone();
        let old_path = old_path.cloned();
        Box::pin(async move {
            if cancellation.is_cancelled() {
                return Err(ChangesError::cancelled());
            }
            let run_token = cancellation.clone();
            let result = tokio::task::spawn_blocking(move || {
                get_diff_blocking(
                    &repository_path,
                    &path,
                    old_path.as_ref(),
                    scope,
                    &run_token,
                )
            })
            .await;
            finish_async_result(result, &cancellation)
        })
    }
}
fn finish_async_result<T>(
    result: Result<Result<T, ChangesError>, tokio::task::JoinError>,
    cancellation: &CancellationToken,
) -> Result<T, ChangesError> {
    match map_join_result(result) {
        Ok(_) if cancellation.is_cancelled() => Err(ChangesError::cancelled()),
        Ok(value) => Ok(value),
        Err(error) => Err(error),
    }
}

fn map_join_result<T>(
    result: Result<Result<T, ChangesError>, tokio::task::JoinError>,
) -> Result<T, ChangesError> {
    match result {
        Ok(inner) => inner,
        Err(error) => {
            let reason = if error.is_panic() {
                "git operation task panicked"
            } else {
                "git operation task was cancelled by runtime"
            };
            Err(ChangesError::new(ChangesErrorKind::Internal {
                reason: reason.to_owned(),
            }))
        }
    }
}

fn get_status_blocking(
    repository_path: &Path,
    cancellation: &CancellationToken,
) -> Result<Vec<ChangedFile>, ChangesError> {
    if cancellation.is_cancelled() {
        return Err(ChangesError::cancelled());
    }
    let repository = RepositoryRoot::new(repository_path).map_err(map_git_error)?;
    let command = GitCommand::status(&repository);
    let options = RunOptions::new()
        .with_stdout_limit(STATUS_STDOUT_LIMIT)
        .with_cancellation(cancellation.clone());
    let output = GitRunner::run(&command, &options).map_err(map_git_error)?;
    let parsed = parse_status(&output.stdout).map_err(map_status_error)?;

    let mut files = Vec::with_capacity(parsed.len());
    for entry in parsed.entries() {
        if entry.kind() == StatusKind::Ignored {
            // Ignored entries are not part of the Domain changed-files list;
            // the approved status command does not request `--ignored`.
            continue;
        }
        let path = entry.try_path().map_err(map_repo_path_error)?;
        let old_path = entry.try_original_path().map_err(map_repo_path_error)?;
        let file = ChangedFile::new(
            path,
            old_path,
            entry.index_status(),
            entry.worktree_status(),
        )
        .map_err(|error| {
            ChangesError::new(ChangesErrorKind::InvalidStatusData {
                reason: error.to_string(),
            })
        })?;
        files.push(file);
    }

    if cancellation.is_cancelled() {
        return Err(ChangesError::cancelled());
    }
    Ok(files)
}

fn get_diff_blocking(
    repository_path: &Path,
    path: &RepoPath,
    old_path: Option<&RepoPath>,
    scope: DiffScope,
    cancellation: &CancellationToken,
) -> Result<FileDiff, ChangesError> {
    if cancellation.is_cancelled() {
        return Err(ChangesError::cancelled());
    }

    let repository = RepositoryRoot::new(repository_path).map_err(map_git_error)?;
    if scope == DiffScope::Untracked {
        if old_path.is_some() {
            return Err(ChangesError::invalid_request(
                "untracked diff cannot have an original path",
            ));
        }
        let diff = synthetic_untracked_diff(&repository, path, cancellation)
            .map_err(map_untracked_error)?;
        if cancellation.is_cancelled() {
            return Err(ChangesError::cancelled());
        }
        return Ok(diff);
    }

    let command = GitCommand::diff(&repository, scope, path, old_path).map_err(map_git_error)?;
    let options = RunOptions::new()
        .with_stdout_limit(DIFF_STDOUT_LIMIT)
        .with_cancellation(cancellation.clone());
    let output = GitRunner::run(&command, &options).map_err(map_git_error)?;
    let parsed = parse_diff(&output.stdout, scope).map_err(map_diff_error)?;
    if cancellation.is_cancelled() {
        return Err(ChangesError::cancelled());
    }

    let mut files = parsed.into_files();
    match files.len() {
        0 => FileDiff::empty(path.clone(), old_path.cloned(), scope).map_err(|error| {
            ChangesError::new(ChangesErrorKind::InvalidDiffResult {
                reason: error.to_string(),
            })
        }),
        1 => Ok(files.remove(0)),
        _ => Err(ChangesError::new(ChangesErrorKind::InvalidDiffResult {
            reason: "git returned multiple files for a single-file diff request".to_owned(),
        })),
    }
}

fn map_git_error(error: GitError) -> ChangesError {
    let cleanup_failures = error
        .cleanup_errors()
        .iter()
        .map(map_cleanup_failure)
        .collect();
    let kind = match error.kind() {
        GitErrorKind::CommandConfiguration(message) => ChangesErrorKind::InvalidRequest {
            reason: message.clone(),
        },
        GitErrorKind::RepositoryNotFound => ChangesErrorKind::RepositoryNotFound,
        GitErrorKind::InvalidRepository(message) => ChangesErrorKind::InvalidRepository {
            reason: message.clone(),
        },
        GitErrorKind::PathInvalid(message) => ChangesErrorKind::InvalidPath {
            reason: message.clone(),
        },
        GitErrorKind::ExecutableNotFound => ChangesErrorKind::GitExecutableNotFound,
        GitErrorKind::SpawnFailed(message) => ChangesErrorKind::GitExecutionFailed {
            reason: message.clone(),
        },
        GitErrorKind::NonZeroExit { code, .. } => {
            ChangesErrorKind::GitCommandFailed { code: *code }
        }
        GitErrorKind::Timeout { timeout } => ChangesErrorKind::GitTimeout { timeout: *timeout },
        GitErrorKind::Cancelled => ChangesErrorKind::Cancelled,
        GitErrorKind::StdoutLimitExceeded { limit }
        | GitErrorKind::StderrLimitExceeded { limit } => {
            ChangesErrorKind::GitOutputLimitExceeded { limit: *limit }
        }
        GitErrorKind::StreamReadFailed { stream, message } => {
            ChangesErrorKind::GitExecutionFailed {
                reason: format!("{stream} read failed: {message}"),
            }
        }
        GitErrorKind::ProcessKillFailed(message) => ChangesErrorKind::GitExecutionFailed {
            reason: format!("process kill failed: {message}"),
        },
        GitErrorKind::ProcessWaitFailed(message) => ChangesErrorKind::GitExecutionFailed {
            reason: format!("process wait failed: {message}"),
        },
    };
    ChangesError::new(kind).with_cleanup(cleanup_failures)
}

fn map_cleanup_failure(error: &CleanupError) -> CleanupFailure {
    let kind = match error {
        CleanupError::KillFailed(_) => CleanupFailureKind::KillFailed,
        CleanupError::WaitFailed(_) => CleanupFailureKind::WaitFailed,
        CleanupError::WaitTimedOut(_) => CleanupFailureKind::WaitTimedOut,
        CleanupError::ReaderJoinFailed { .. } => CleanupFailureKind::ReaderJoinFailed,
        CleanupError::ReaderJoinTimedOut { .. } => CleanupFailureKind::ReaderJoinTimedOut,
        CleanupError::ReaderFailed { .. } => CleanupFailureKind::ReaderFailed,
    };
    CleanupFailure::new(kind, error.to_string())
}

fn map_status_error(error: super::status::StatusParseError) -> ChangesError {
    ChangesError::new(ChangesErrorKind::StatusParse {
        record_index: error.record_index(),
        offset: error.offset(),
        reason: error.kind().to_string(),
    })
}

fn map_diff_error(error: super::diff::DiffParseError) -> ChangesError {
    ChangesError::new(ChangesErrorKind::DiffParse {
        line: error.line(),
        file_index: error.file_index(),
        reason: error.kind().to_string(),
    })
}

fn map_repo_path_error(error: RepoPathError) -> ChangesError {
    match error {
        RepoPathError::InvalidUtf8 => ChangesError::new(ChangesErrorKind::UnsupportedPathEncoding),
        other => ChangesError::new(ChangesErrorKind::InvalidPath {
            reason: other.to_string(),
        }),
    }
}

fn map_untracked_error(error: UntrackedDiffError) -> ChangesError {
    let kind = match error.kind() {
        UntrackedDiffErrorKind::Cancelled => ChangesErrorKind::Cancelled,
        UntrackedDiffErrorKind::TooLarge { limit } => {
            ChangesErrorKind::UntrackedTooLarge { limit: *limit }
        }
        UntrackedDiffErrorKind::TooManyLines { limit } => {
            ChangesErrorKind::DiffTooLarge { limit: *limit }
        }
        UntrackedDiffErrorKind::FileRead { kind, reason } => ChangesErrorKind::FileRead {
            kind: *kind,
            reason: reason.clone(),
        },
        UntrackedDiffErrorKind::FileChanged => ChangesErrorKind::FileChanged,
        UntrackedDiffErrorKind::InvalidPath { reason } => ChangesErrorKind::InvalidPath {
            reason: reason.clone(),
        },
        UntrackedDiffErrorKind::NotRegularFile => ChangesErrorKind::NotRegularFile,
        UntrackedDiffErrorKind::ReparsePoint => ChangesErrorKind::ReparsePoint,
    };
    ChangesError::new(kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::changes::ChangeStatus;
    use std::time::Duration;

    #[test]
    fn maps_git_error_and_preserves_primary_error_and_cleanup_failures() {
        let error = GitError::with_cleanup(
            GitErrorKind::NonZeroExit {
                code: Some(9),
                stderr: b"secret stderr".to_vec(),
            },
            vec![CleanupError::WaitTimedOut(Duration::from_secs(1))],
        );
        let mapped = map_git_error(error);
        assert_eq!(
            mapped.kind(),
            &ChangesErrorKind::GitCommandFailed { code: Some(9) }
        );
        assert_eq!(mapped.cleanup_failures().len(), 1);
        assert_eq!(
            mapped.cleanup_failures()[0].kind(),
            CleanupFailureKind::WaitTimedOut
        );
        assert!(!mapped.to_string().contains("secret stderr"));
    }

    #[test]
    fn maps_all_required_error_categories_to_typed_variants() {
        assert_eq!(
            map_git_error(GitError::simple(GitErrorKind::RepositoryNotFound)).kind(),
            &ChangesErrorKind::RepositoryNotFound
        );
        assert_eq!(
            map_git_error(GitError::simple(GitErrorKind::ExecutableNotFound)).kind(),
            &ChangesErrorKind::GitExecutableNotFound
        );
        assert_eq!(
            map_git_error(GitError::simple(GitErrorKind::Timeout {
                timeout: Duration::from_secs(10)
            }))
            .kind(),
            &ChangesErrorKind::GitTimeout {
                timeout: Duration::from_secs(10)
            }
        );
        assert_eq!(
            map_git_error(GitError::simple(GitErrorKind::Cancelled)).kind(),
            &ChangesErrorKind::Cancelled
        );
        assert_eq!(
            map_git_error(GitError::simple(GitErrorKind::StdoutLimitExceeded {
                limit: 7
            }))
            .kind(),
            &ChangesErrorKind::GitOutputLimitExceeded { limit: 7 }
        );
        assert_eq!(
            map_repo_path_error(RepoPathError::InvalidUtf8).kind(),
            &ChangesErrorKind::UnsupportedPathEncoding
        );
        assert!(matches!(
            map_repo_path_error(RepoPathError::ParentTraversal).kind(),
            ChangesErrorKind::InvalidPath { .. }
        ));

        let status = parse_status(b"1 zz\0").expect_err("invalid status");
        assert!(matches!(
            map_status_error(status).kind(),
            ChangesErrorKind::StatusParse {
                record_index: 0,
                offset: 0,
                ..
            }
        ));
        let diff = parse_diff(b"not a diff\n", DiffScope::Unstaged).expect_err("invalid diff");
        assert!(matches!(
            map_diff_error(diff).kind(),
            ChangesErrorKind::DiffParse {
                line: 1,
                file_index: 0,
                ..
            }
        ));

        assert!(matches!(
            map_untracked_error(UntrackedDiffError::new(UntrackedDiffErrorKind::TooLarge {
                limit: 3
            }))
            .kind(),
            ChangesErrorKind::UntrackedTooLarge { limit: 3 }
        ));
        assert_eq!(
            map_untracked_error(UntrackedDiffError::new(UntrackedDiffErrorKind::FileChanged))
                .kind(),
            &ChangesErrorKind::FileChanged
        );
    }

    #[test]
    fn pre_cancelled_adapter_request_returns_cancelled_without_git() {
        let token = CancellationToken::new();
        token.cancel();
        let error = get_status_blocking(Path::new("missing"), &token).expect_err("cancelled");
        assert!(error.is_cancelled());
    }

    #[test]
    fn untracked_diff_rejects_old_path() {
        let token = CancellationToken::new();
        let repo = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(repo.path().join(".git")).expect("create .git marker");
        let path = RepoPath::parse("file.txt").expect("path");
        let old = RepoPath::parse("old.txt").expect("old path");
        let error = get_diff_blocking(repo.path(), &path, Some(&old), DiffScope::Untracked, &token)
            .expect_err("old path rejected");
        assert!(matches!(
            error.kind(),
            ChangesErrorKind::InvalidRequest { .. }
        ));
    }

    #[test]
    fn status_change_status_mapping_uses_independent_sides() {
        let file = ChangedFile::new(
            RepoPath::parse("a.txt").expect("path"),
            None,
            ChangeStatus::Modified,
            ChangeStatus::Modified,
        )
        .expect("changed file");
        assert!(file.has_staged_changes());
        assert!(file.has_unstaged_changes());
    }
}
