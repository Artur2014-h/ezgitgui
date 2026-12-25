use std::fmt;
use std::io;
use std::path::Path;
use std::time::Duration;

use crate::application::cancellation::CancellationToken;
use crate::application::local_write::LocalWriteError;
use crate::application::ports::BoxFuture;
use crate::domain::changes::{ChangedFile, DiffScope, FileDiff, RepoPath};
use crate::domain::history::{CommitOid, HistoryCommit, LocalRefsSnapshot};

/// Application-level error for Git changes/diff operations. It is independent
/// of Tauri/IPC and the concrete Git CLI implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangesError {
    kind: ChangesErrorKind,
    cleanup_failures: Vec<CleanupFailure>,
}

impl ChangesError {
    pub fn new(kind: ChangesErrorKind) -> Self {
        Self {
            kind,
            cleanup_failures: Vec::new(),
        }
    }

    pub fn with_cleanup(mut self, cleanup_failures: Vec<CleanupFailure>) -> Self {
        self.cleanup_failures = cleanup_failures;
        self
    }

    pub fn kind(&self) -> &ChangesErrorKind {
        &self.kind
    }

    pub fn cleanup_failures(&self) -> &[CleanupFailure] {
        &self.cleanup_failures
    }

    pub fn is_cancelled(&self) -> bool {
        matches!(self.kind, ChangesErrorKind::Cancelled)
    }

    pub fn cancelled() -> Self {
        Self::new(ChangesErrorKind::Cancelled)
    }

    pub fn write(error: LocalWriteError) -> Self {
        Self::new(ChangesErrorKind::Write { error })
    }

    pub fn invalid_request(reason: impl Into<String>) -> Self {
        Self::new(ChangesErrorKind::InvalidRequest {
            reason: reason.into(),
        })
    }

    pub fn invalid_repository_path() -> Self {
        Self::new(ChangesErrorKind::InvalidRepositoryPath)
    }

    pub fn internal(reason: impl Into<String>) -> Self {
        Self::new(ChangesErrorKind::Internal {
            reason: reason.into(),
        })
    }

    pub fn operation_not_found() -> Self {
        Self::new(ChangesErrorKind::OperationNotFound)
    }

    pub fn operation_already_finished() -> Self {
        Self::new(ChangesErrorKind::OperationAlreadyFinished)
    }

    pub fn shutting_down() -> Self {
        Self::new(ChangesErrorKind::ShuttingDown)
    }

    pub fn result_too_large(limit: usize) -> Self {
        Self::new(ChangesErrorKind::ResultTooLarge { limit })
    }

    pub fn history_request_invalid(reason: impl Into<String>) -> Self {
        Self::new(ChangesErrorKind::HistoryRequestInvalid {
            reason: reason.into(),
        })
    }

    pub fn estimated_size(&self) -> usize {
        let kind_size = match &self.kind {
            ChangesErrorKind::InvalidRepository { reason }
            | ChangesErrorKind::InvalidPath { reason }
            | ChangesErrorKind::InvalidRequest { reason }
            | ChangesErrorKind::GitExecutionFailed { reason }
            | ChangesErrorKind::InvalidStatusData { reason }
            | ChangesErrorKind::InvalidDiffResult { reason }
            | ChangesErrorKind::HistoryRequestInvalid { reason }
            | ChangesErrorKind::HistoryParse { reason, .. }
            | ChangesErrorKind::Internal { reason } => reason.len(),
            ChangesErrorKind::GitExecutableNotFound => 0,
            ChangesErrorKind::GitCommandFailed { .. }
            | ChangesErrorKind::GitOutputLimitExceeded { .. }
            | ChangesErrorKind::GitTimeout { .. }
            | ChangesErrorKind::Cancelled
            | ChangesErrorKind::StatusParse { .. }
            | ChangesErrorKind::DiffParse { .. }
            | ChangesErrorKind::UntrackedTooLarge { .. }
            | ChangesErrorKind::DiffTooLarge { .. }
            | ChangesErrorKind::BinaryFile
            | ChangesErrorKind::FileChanged
            | ChangesErrorKind::NotRegularFile
            | ChangesErrorKind::ReparsePoint
            | ChangesErrorKind::TooManyOperations { .. }
            | ChangesErrorKind::OperationNotFound
            | ChangesErrorKind::OperationAlreadyFinished
            | ChangesErrorKind::ShuttingDown
            | ChangesErrorKind::ResultTooLarge { .. }
            | ChangesErrorKind::InvalidRepositoryPath
            | ChangesErrorKind::RepositoryNotFound
            | ChangesErrorKind::UnsupportedPathEncoding
            | ChangesErrorKind::HistoryOutputTooLarge { .. }
            | ChangesErrorKind::HistorySnapshotNotFound
            | ChangesErrorKind::HistorySnapshotExpired
            | ChangesErrorKind::HistoryCursorInvalid
            | ChangesErrorKind::HistorySnapshotStale
            | ChangesErrorKind::HistoryRefNotFound
            | ChangesErrorKind::HistoryTooManyRefs { .. }
            | ChangesErrorKind::FileRead { .. }
            | ChangesErrorKind::Write { .. } => 0,
        };
        let cleanup_size = self
            .cleanup_failures
            .iter()
            .map(|failure| failure.reason.len().saturating_add(32))
            .fold(0_usize, usize::saturating_add);
        std::mem::size_of::<Self>()
            .saturating_add(kind_size)
            .saturating_add(cleanup_size)
    }

    /// Converts an internal application error into the safe public IPC error.
    /// Technical details stay in Rust diagnostics and are never placed into the
    /// public message/details.
    pub fn to_app_error(&self, operation: &'static str) -> crate::errors::AppError {
        use crate::errors::{codes, AppError, DiagnosticContext, ErrorCategory};

        let (category, code, message, retryable) = match &self.kind {
            ChangesErrorKind::InvalidRepositoryPath => (
                ErrorCategory::Validation,
                codes::GIT_REPOSITORY_INVALID,
                "The repository path is invalid.",
                false,
            ),
            ChangesErrorKind::RepositoryNotFound => (
                ErrorCategory::NotFound,
                codes::GIT_REPOSITORY_NOT_FOUND,
                "The Git repository was not found.",
                false,
            ),
            ChangesErrorKind::InvalidRepository { .. } => (
                ErrorCategory::Validation,
                codes::GIT_REPOSITORY_INVALID,
                "The path is not a valid Git repository.",
                false,
            ),
            ChangesErrorKind::InvalidPath { .. } => (
                ErrorCategory::Validation,
                codes::GIT_PATH_INVALID,
                "The repository path is invalid.",
                false,
            ),
            ChangesErrorKind::UnsupportedPathEncoding => (
                ErrorCategory::Validation,
                codes::GIT_UNSUPPORTED_ENCODING,
                "A file name is not valid UTF-8.",
                false,
            ),
            ChangesErrorKind::InvalidRequest { .. } => (
                ErrorCategory::Validation,
                codes::VALIDATION_ERROR,
                "The request is invalid.",
                false,
            ),
            ChangesErrorKind::GitExecutableNotFound => (
                ErrorCategory::Unavailable,
                codes::GIT_EXECUTABLE_NOT_FOUND,
                "Git is not installed or could not be found.",
                false,
            ),
            ChangesErrorKind::GitCommandFailed { .. }
            | ChangesErrorKind::GitExecutionFailed { .. } => (
                ErrorCategory::Internal,
                codes::GIT_EXECUTION_FAILED,
                "The Git command failed.",
                false,
            ),
            ChangesErrorKind::GitOutputLimitExceeded { .. } => (
                ErrorCategory::Validation,
                codes::GIT_DIFF_TOO_LARGE,
                "The Git output exceeded the allowed size.",
                false,
            ),
            ChangesErrorKind::GitTimeout { .. } => (
                ErrorCategory::Unavailable,
                codes::GIT_TIMEOUT,
                "The Git operation timed out.",
                true,
            ),
            ChangesErrorKind::Cancelled => (
                ErrorCategory::Unavailable,
                codes::GIT_CANCELLED,
                "The Git operation was cancelled.",
                false,
            ),
            ChangesErrorKind::StatusParse { .. }
            | ChangesErrorKind::DiffParse { .. }
            | ChangesErrorKind::InvalidStatusData { .. }
            | ChangesErrorKind::InvalidDiffResult { .. } => (
                ErrorCategory::Internal,
                codes::GIT_OUTPUT_INVALID,
                "The Git output could not be read.",
                false,
            ),
            ChangesErrorKind::UntrackedTooLarge { .. } => (
                ErrorCategory::Validation,
                codes::GIT_FILE_TOO_LARGE,
                "The file is too large to display.",
                false,
            ),
            ChangesErrorKind::DiffTooLarge { .. } => (
                ErrorCategory::Validation,
                codes::GIT_DIFF_TOO_LARGE,
                "The diff is too large to display.",
                false,
            ),
            ChangesErrorKind::BinaryFile => (
                ErrorCategory::Validation,
                codes::VALIDATION_ERROR,
                "The file is binary.",
                false,
            ),
            ChangesErrorKind::FileRead { .. } => (
                ErrorCategory::Io,
                codes::GIT_EXECUTION_FAILED,
                "The file could not be read.",
                true,
            ),
            ChangesErrorKind::FileChanged => (
                ErrorCategory::Conflict,
                codes::GIT_EXECUTION_FAILED,
                "The file changed during the operation.",
                true,
            ),
            ChangesErrorKind::NotRegularFile => (
                ErrorCategory::Validation,
                codes::GIT_PATH_INVALID,
                "The path is not a regular file.",
                false,
            ),
            ChangesErrorKind::ReparsePoint => (
                ErrorCategory::Validation,
                codes::GIT_PATH_INVALID,
                "The path cannot be a symlink or reparse point.",
                false,
            ),
            ChangesErrorKind::TooManyOperations { .. } => (
                ErrorCategory::Unavailable,
                codes::TOO_MANY_OPERATIONS,
                "Too many Git operations are running. Try again.",
                true,
            ),
            ChangesErrorKind::OperationNotFound => (
                ErrorCategory::NotFound,
                codes::OPERATION_NOT_FOUND,
                "The Git operation was not found.",
                false,
            ),
            ChangesErrorKind::OperationAlreadyFinished => (
                ErrorCategory::Conflict,
                codes::OPERATION_ALREADY_FINISHED,
                "The Git operation has already finished.",
                false,
            ),
            ChangesErrorKind::ShuttingDown => (
                ErrorCategory::Unavailable,
                codes::GIT_EXECUTION_FAILED,
                "Git operations are unavailable while shutting down.",
                false,
            ),
            ChangesErrorKind::ResultTooLarge { .. } => (
                ErrorCategory::Internal,
                codes::INTERNAL_ERROR,
                "The Git operation result is too large.",
                false,
            ),
            ChangesErrorKind::HistoryRequestInvalid { .. } => (
                ErrorCategory::Validation,
                codes::HISTORY_REQUEST_INVALID,
                "The history request is invalid.",
                false,
            ),
            ChangesErrorKind::HistoryOutputTooLarge { .. } => (
                ErrorCategory::Validation,
                codes::GIT_OUTPUT_TOO_LARGE,
                "The Git output exceeded the allowed size.",
                false,
            ),
            ChangesErrorKind::HistoryParse { .. } => (
                ErrorCategory::Internal,
                codes::GIT_OUTPUT_INVALID,
                "The Git history output could not be read.",
                false,
            ),
            ChangesErrorKind::HistorySnapshotNotFound => (
                ErrorCategory::NotFound,
                codes::HISTORY_SNAPSHOT_NOT_FOUND,
                "The history snapshot is no longer available.",
                false,
            ),
            ChangesErrorKind::HistorySnapshotExpired => (
                ErrorCategory::Unavailable,
                codes::HISTORY_SNAPSHOT_EXPIRED,
                "The history snapshot expired. Reload history to continue.",
                true,
            ),
            ChangesErrorKind::HistoryCursorInvalid => (
                ErrorCategory::Validation,
                codes::HISTORY_CURSOR_INVALID,
                "The history page cursor is invalid.",
                false,
            ),
            ChangesErrorKind::HistorySnapshotStale => (
                ErrorCategory::Conflict,
                codes::HISTORY_SNAPSHOT_STALE,
                "Repository history changed while it was being loaded. Reload history.",
                true,
            ),
            ChangesErrorKind::HistoryRefNotFound => (
                ErrorCategory::NotFound,
                codes::HISTORY_REF_NOT_FOUND,
                "The selected local branch or tag was not found.",
                false,
            ),
            ChangesErrorKind::HistoryTooManyRefs { .. } => (
                ErrorCategory::Validation,
                codes::HISTORY_TOO_MANY_REFS,
                "The repository has too many local refs to display history.",
                false,
            ),
            ChangesErrorKind::Write { error } => {
                let (category, message) = match error.code() {
                    codes::REPOSITORY_WRITE_IN_PROGRESS
                    | codes::REPOSITORY_RECOVERY_BLOCKED
                    | codes::REPOSITORY_ADMISSION_UNCERTAIN
                    | codes::REPOSITORY_LOCKED
                    | codes::WRITE_SNAPSHOT_STALE
                    | codes::WRITE_OUTCOME_UNCONFIRMED => {
                        (ErrorCategory::Conflict, error.message())
                    }
                    codes::WRITE_SNAPSHOT_UNAVAILABLE => {
                        (ErrorCategory::Unavailable, error.message())
                    }
                    codes::INTERNAL_ERROR | codes::GIT_EXECUTION_FAILED => {
                        (ErrorCategory::Internal, error.message())
                    }
                    _ => (ErrorCategory::Validation, error.message()),
                };
                (category, error.code(), message, error.retryable())
            }
            ChangesErrorKind::Internal { .. } => (
                ErrorCategory::Internal,
                codes::INTERNAL_ERROR,
                "An internal Git operation error occurred.",
                false,
            ),
        };

        let diagnostic = DiagnosticContext::new("application", operation, self.to_string());
        if is_expected_cancellation_outcome(&self.kind) {
            diagnostic.log_benign(code);
        } else {
            diagnostic.log_error(code);
        }
        AppError::new(category, code, message, retryable)
    }
}

fn is_expected_cancellation_outcome(kind: &ChangesErrorKind) -> bool {
    matches!(
        kind,
        ChangesErrorKind::OperationNotFound
            | ChangesErrorKind::OperationAlreadyFinished
            | ChangesErrorKind::Cancelled
    )
}

impl fmt::Display for ChangesError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.kind)?;
        if !self.cleanup_failures.is_empty() {
            write!(
                formatter,
                " ({} cleanup failure(s))",
                self.cleanup_failures.len()
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for ChangesError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangesErrorKind {
    InvalidRepositoryPath,
    RepositoryNotFound,
    InvalidRepository {
        reason: String,
    },
    InvalidPath {
        reason: String,
    },
    UnsupportedPathEncoding,
    InvalidRequest {
        reason: String,
    },
    GitExecutableNotFound,
    GitCommandFailed {
        code: Option<i32>,
    },
    GitExecutionFailed {
        reason: String,
    },
    GitOutputLimitExceeded {
        limit: usize,
    },
    GitTimeout {
        timeout: Duration,
    },
    Cancelled,
    StatusParse {
        record_index: usize,
        offset: usize,
        reason: String,
    },
    DiffParse {
        line: usize,
        file_index: usize,
        reason: String,
    },
    InvalidStatusData {
        reason: String,
    },
    InvalidDiffResult {
        reason: String,
    },
    UntrackedTooLarge {
        limit: usize,
    },
    DiffTooLarge {
        limit: usize,
    },
    /// Binary content is normally represented as `FileDiff { is_binary: true }`
    /// rather than an error; this variant keeps the binary category explicit
    /// in the typed error taxonomy for callers that require textual content.
    BinaryFile,
    FileRead {
        kind: io::ErrorKind,
        reason: String,
    },
    FileChanged,
    NotRegularFile,
    ReparsePoint,
    TooManyOperations {
        limit: usize,
    },
    OperationNotFound,
    OperationAlreadyFinished,
    ShuttingDown,
    ResultTooLarge {
        limit: usize,
    },
    HistoryRequestInvalid {
        reason: String,
    },
    HistoryOutputTooLarge {
        limit: usize,
    },
    HistoryParse {
        record_index: usize,
        reason: String,
    },
    HistorySnapshotNotFound,
    HistorySnapshotExpired,
    HistoryCursorInvalid,
    HistorySnapshotStale,
    HistoryRefNotFound,
    HistoryTooManyRefs {
        limit: usize,
    },
    Internal {
        reason: String,
    },
    Write {
        error: LocalWriteError,
    },
}

impl fmt::Display for ChangesErrorKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRepositoryPath => formatter.write_str("repository path is invalid"),
            Self::RepositoryNotFound => formatter.write_str("repository path was not found"),
            Self::InvalidRepository { reason } => {
                write!(formatter, "repository is invalid: {reason}")
            }
            Self::InvalidPath { reason } => write!(formatter, "path is invalid: {reason}"),
            Self::UnsupportedPathEncoding => formatter.write_str("path is not valid UTF-8"),
            Self::InvalidRequest { reason } => {
                write!(formatter, "invalid changes request: {reason}")
            }
            Self::GitExecutableNotFound => formatter.write_str("git executable was not found"),
            Self::GitCommandFailed { code } => match code {
                Some(code) => write!(formatter, "git command failed with status {code}"),
                None => formatter.write_str("git command failed without an exit code"),
            },
            Self::GitExecutionFailed { reason } => {
                write!(formatter, "git execution failed: {reason}")
            }
            Self::GitOutputLimitExceeded { limit } => {
                write!(formatter, "git output exceeded limit of {limit} bytes")
            }
            Self::GitTimeout { timeout } => {
                write!(formatter, "git operation timed out after {timeout:?}")
            }
            Self::Cancelled => formatter.write_str("git operation was cancelled"),
            Self::StatusParse {
                record_index,
                offset,
                reason,
            } => write!(
                formatter,
                "git status parsing failed at record {record_index} (byte {offset}): {reason}"
            ),
            Self::DiffParse {
                line,
                file_index,
                reason,
            } => write!(
                formatter,
                "git diff parsing failed at file {file_index} line {line}: {reason}"
            ),
            Self::InvalidStatusData { reason } => {
                write!(formatter, "invalid status data: {reason}")
            }
            Self::InvalidDiffResult { reason } => {
                write!(formatter, "invalid diff result: {reason}")
            }
            Self::UntrackedTooLarge { limit } => {
                write!(formatter, "untracked file exceeds limit of {limit} bytes")
            }
            Self::DiffTooLarge { limit } => {
                write!(formatter, "diff exceeds limit of {limit} lines")
            }
            Self::BinaryFile => formatter.write_str("file is binary"),
            Self::FileRead { kind, reason } => {
                write!(formatter, "file read failed ({kind:?}): {reason}")
            }
            Self::FileChanged => formatter.write_str("file changed during operation"),
            Self::NotRegularFile => formatter.write_str("file is not a regular file"),
            Self::ReparsePoint => formatter.write_str("symlink or reparse point is not allowed"),
            Self::TooManyOperations { limit } => {
                write!(
                    formatter,
                    "too many parallel git operations (limit {limit})"
                )
            }
            Self::OperationNotFound => formatter.write_str("git operation was not found"),
            Self::OperationAlreadyFinished => {
                formatter.write_str("git operation has already finished")
            }
            Self::ShuttingDown => formatter.write_str("git operations are shutting down"),
            Self::ResultTooLarge { limit } => {
                write!(
                    formatter,
                    "git operation result exceeds storage limit of {limit} bytes"
                )
            }
            Self::HistoryRequestInvalid { reason } => {
                write!(formatter, "invalid history request: {reason}")
            }
            Self::HistoryOutputTooLarge { limit } => {
                write!(
                    formatter,
                    "git history output exceeded limit of {limit} bytes"
                )
            }
            Self::HistoryParse {
                record_index,
                reason,
            } => write!(
                formatter,
                "git history parsing failed at record {record_index}: {reason}"
            ),
            Self::HistorySnapshotNotFound => formatter.write_str("history snapshot was not found"),
            Self::HistorySnapshotExpired => formatter.write_str("history snapshot expired"),
            Self::HistoryCursorInvalid => formatter.write_str("history cursor is invalid"),
            Self::HistorySnapshotStale => {
                formatter.write_str("repository refs changed while capturing history")
            }
            Self::HistoryRefNotFound => formatter.write_str("selected local ref was not found"),
            Self::HistoryTooManyRefs { limit } => {
                write!(formatter, "repository has more than {limit} local refs")
            }
            Self::Internal { reason } => write!(formatter, "internal changes error: {reason}"),
            Self::Write { error } => write!(formatter, "write operation error: {}", error.code()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupFailure {
    kind: CleanupFailureKind,
    reason: String,
}

impl CleanupFailure {
    pub fn new(kind: CleanupFailureKind, reason: impl Into<String>) -> Self {
        Self {
            kind,
            reason: reason.into(),
        }
    }

    pub fn kind(&self) -> CleanupFailureKind {
        self.kind
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl fmt::Display for CleanupFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?}: {}", self.kind, self.reason)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanupFailureKind {
    KillFailed,
    WaitFailed,
    WaitTimedOut,
    ReaderJoinFailed,
    ReaderJoinTimedOut,
    ReaderFailed,
    OperationTaskFailed,
    OperationShutdownTimedOut,
}

/// Read-only changes/diff operations. Application services depend on this
/// port, never on `std::process::Command` or a concrete Git adapter.
pub trait GitChangesPort: Send + Sync {
    fn get_status<'a>(
        &'a self,
        repository_path: &'a Path,
        cancellation: CancellationToken,
    ) -> BoxFuture<'a, Result<Vec<ChangedFile>, ChangesError>>;

    fn get_file_diff<'a>(
        &'a self,
        repository_path: &'a Path,
        path: &'a RepoPath,
        old_path: Option<&'a RepoPath>,
        scope: DiffScope,
        cancellation: CancellationToken,
    ) -> BoxFuture<'a, Result<FileDiff, ChangesError>>;
}

/// Read-only local history operations. The port accepts only a validated
/// repository root, typed local refs snapshot reads, and caller-supplied
/// validated OID tips for `git log` (never ref names or arbitrary revisions).
pub trait GitHistoryPort: Send + Sync {
    fn read_refs<'a>(
        &'a self,
        repository_path: &'a Path,
        cancellation: CancellationToken,
    ) -> BoxFuture<'a, Result<LocalRefsSnapshot, ChangesError>>;

    fn read_commits<'a>(
        &'a self,
        repository_path: &'a Path,
        tips: &'a [CommitOid],
        max_count: usize,
        path: Option<&'a RepoPath>,
        cancellation: CancellationToken,
    ) -> BoxFuture<'a, Result<Vec<HistoryCommit>, ChangesError>>;

    fn read_commit_diff<'a>(
        &'a self,
        repository_path: &'a Path,
        parent: Option<&'a CommitOid>,
        commit: &'a CommitOid,
        cancellation: CancellationToken,
    ) -> BoxFuture<'a, Result<Vec<FileDiff>, ChangesError>>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errors::{codes, ErrorCategory};
    use std::io;

    fn assert_mapping(
        error: ChangesError,
        expected_category: ErrorCategory,
        expected_code: &str,
        expected_retryable: bool,
    ) {
        let app_error = error.to_app_error("test.operation");
        assert_eq!(app_error.category, expected_category);
        assert_eq!(app_error.code, expected_code);
        assert_eq!(app_error.retryable, expected_retryable);
        assert!(app_error.details.is_none());
        assert!(!app_error.message.contains("secret"));
        assert!(!app_error.message.contains("C:\\Users"));
        assert!(!app_error.message.contains("stderr"));
    }

    fn assert_history_mapping(
        error: ChangesError,
        expected_category: ErrorCategory,
        expected_code: &str,
        expected_message: &str,
        expected_retryable: bool,
    ) {
        assert_ne!(
            expected_code,
            codes::INTERNAL_ERROR,
            "history errors must not collapse into INTERNAL_ERROR"
        );
        assert_mapping(
            error.clone(),
            expected_category,
            expected_code,
            expected_retryable,
        );
        let app_error = error.to_app_error("test.history");
        assert_eq!(app_error.message, expected_message);
        assert_eq!(app_error.code, expected_code);
        assert_eq!(app_error.category, expected_category);
        assert_eq!(app_error.retryable, expected_retryable);
        assert!(app_error.details.is_none());
        assert!(!app_error.message.contains("secret"));
        assert!(!app_error.message.contains("C:\\Users"));
        assert!(!app_error.message.contains("stderr"));
    }

    #[test]
    fn maps_all_public_git_and_operation_error_codes() {
        let secret_reason = "secret C:\\Users\\Alice\\repo stderr output".to_owned();
        let cleanup = vec![CleanupFailure::new(
            CleanupFailureKind::ReaderFailed,
            "cleanup secret C:\\Users\\Alice\\repo",
        )];

        assert_mapping(
            ChangesError::new(ChangesErrorKind::RepositoryNotFound).with_cleanup(cleanup.clone()),
            ErrorCategory::NotFound,
            codes::GIT_REPOSITORY_NOT_FOUND,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::InvalidRepository {
                reason: secret_reason.clone(),
            }),
            ErrorCategory::Validation,
            codes::GIT_REPOSITORY_INVALID,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::InvalidRepositoryPath),
            ErrorCategory::Validation,
            codes::GIT_REPOSITORY_INVALID,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::InvalidPath {
                reason: secret_reason.clone(),
            }),
            ErrorCategory::Validation,
            codes::GIT_PATH_INVALID,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::UnsupportedPathEncoding),
            ErrorCategory::Validation,
            codes::GIT_UNSUPPORTED_ENCODING,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::InvalidRequest {
                reason: secret_reason.clone(),
            }),
            ErrorCategory::Validation,
            codes::VALIDATION_ERROR,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::GitExecutableNotFound)
                .with_cleanup(cleanup.clone()),
            ErrorCategory::Unavailable,
            codes::GIT_EXECUTABLE_NOT_FOUND,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::GitCommandFailed { code: Some(9) })
                .with_cleanup(cleanup.clone()),
            ErrorCategory::Internal,
            codes::GIT_EXECUTION_FAILED,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::GitExecutionFailed {
                reason: secret_reason.clone(),
            }),
            ErrorCategory::Internal,
            codes::GIT_EXECUTION_FAILED,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::GitOutputLimitExceeded { limit: 10 }),
            ErrorCategory::Validation,
            codes::GIT_DIFF_TOO_LARGE,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::GitTimeout {
                timeout: Duration::from_secs(10),
            }),
            ErrorCategory::Unavailable,
            codes::GIT_TIMEOUT,
            true,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::Cancelled).with_cleanup(cleanup.clone()),
            ErrorCategory::Unavailable,
            codes::GIT_CANCELLED,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::StatusParse {
                record_index: 1,
                offset: 2,
                reason: secret_reason.clone(),
            }),
            ErrorCategory::Internal,
            codes::GIT_OUTPUT_INVALID,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::DiffParse {
                line: 3,
                file_index: 0,
                reason: secret_reason.clone(),
            }),
            ErrorCategory::Internal,
            codes::GIT_OUTPUT_INVALID,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::InvalidStatusData {
                reason: secret_reason.clone(),
            }),
            ErrorCategory::Internal,
            codes::GIT_OUTPUT_INVALID,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::InvalidDiffResult {
                reason: secret_reason.clone(),
            }),
            ErrorCategory::Internal,
            codes::GIT_OUTPUT_INVALID,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::UntrackedTooLarge { limit: 1024 }),
            ErrorCategory::Validation,
            codes::GIT_FILE_TOO_LARGE,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::DiffTooLarge { limit: 100_000 }),
            ErrorCategory::Validation,
            codes::GIT_DIFF_TOO_LARGE,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::BinaryFile),
            ErrorCategory::Validation,
            codes::VALIDATION_ERROR,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::FileRead {
                kind: io::ErrorKind::PermissionDenied,
                reason: secret_reason.clone(),
            }),
            ErrorCategory::Io,
            codes::GIT_EXECUTION_FAILED,
            true,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::FileChanged),
            ErrorCategory::Conflict,
            codes::GIT_EXECUTION_FAILED,
            true,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::NotRegularFile),
            ErrorCategory::Validation,
            codes::GIT_PATH_INVALID,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::ReparsePoint),
            ErrorCategory::Validation,
            codes::GIT_PATH_INVALID,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::TooManyOperations { limit: 4 }),
            ErrorCategory::Unavailable,
            codes::TOO_MANY_OPERATIONS,
            true,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::OperationNotFound),
            ErrorCategory::NotFound,
            codes::OPERATION_NOT_FOUND,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::OperationAlreadyFinished),
            ErrorCategory::Conflict,
            codes::OPERATION_ALREADY_FINISHED,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::ShuttingDown),
            ErrorCategory::Unavailable,
            codes::GIT_EXECUTION_FAILED,
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::ResultTooLarge { limit: 16 }),
            ErrorCategory::Internal,
            codes::INTERNAL_ERROR,
            false,
        );
        assert_history_mapping(
            ChangesError::new(ChangesErrorKind::HistoryRequestInvalid {
                reason: secret_reason.clone(),
            }),
            ErrorCategory::Validation,
            codes::HISTORY_REQUEST_INVALID,
            "The history request is invalid.",
            false,
        );
        assert_history_mapping(
            ChangesError::new(ChangesErrorKind::HistoryOutputTooLarge { limit: 1024 }),
            ErrorCategory::Validation,
            codes::GIT_OUTPUT_TOO_LARGE,
            "The Git output exceeded the allowed size.",
            false,
        );
        assert_history_mapping(
            ChangesError::new(ChangesErrorKind::HistoryParse {
                record_index: 7,
                reason: secret_reason.clone(),
            }),
            ErrorCategory::Internal,
            codes::GIT_OUTPUT_INVALID,
            "The Git history output could not be read.",
            false,
        );
        assert_history_mapping(
            ChangesError::new(ChangesErrorKind::HistorySnapshotNotFound),
            ErrorCategory::NotFound,
            codes::HISTORY_SNAPSHOT_NOT_FOUND,
            "The history snapshot is no longer available.",
            false,
        );
        assert_history_mapping(
            ChangesError::new(ChangesErrorKind::HistorySnapshotExpired),
            ErrorCategory::Unavailable,
            codes::HISTORY_SNAPSHOT_EXPIRED,
            "The history snapshot expired. Reload history to continue.",
            true,
        );
        assert_history_mapping(
            ChangesError::new(ChangesErrorKind::HistoryCursorInvalid),
            ErrorCategory::Validation,
            codes::HISTORY_CURSOR_INVALID,
            "The history page cursor is invalid.",
            false,
        );
        assert_history_mapping(
            ChangesError::new(ChangesErrorKind::HistorySnapshotStale),
            ErrorCategory::Conflict,
            codes::HISTORY_SNAPSHOT_STALE,
            "Repository history changed while it was being loaded. Reload history.",
            true,
        );
        assert_history_mapping(
            ChangesError::new(ChangesErrorKind::HistoryRefNotFound),
            ErrorCategory::NotFound,
            codes::HISTORY_REF_NOT_FOUND,
            "The selected local branch or tag was not found.",
            false,
        );
        assert_history_mapping(
            ChangesError::new(ChangesErrorKind::HistoryTooManyRefs { limit: 512 }),
            ErrorCategory::Validation,
            codes::HISTORY_TOO_MANY_REFS,
            "The repository has too many local refs to display history.",
            false,
        );
        assert_mapping(
            ChangesError::new(ChangesErrorKind::Internal {
                reason: secret_reason,
            }),
            ErrorCategory::Internal,
            codes::INTERNAL_ERROR,
            false,
        );
    }

    #[test]
    fn cleanup_failures_are_diagnostics_only_and_not_in_public_error() {
        let cleanup = vec![CleanupFailure::new(
            CleanupFailureKind::WaitTimedOut,
            "raw cleanup system detail C:\\Users\\Alice",
        )];
        let error = ChangesError::new(ChangesErrorKind::GitCommandFailed { code: Some(1) })
            .with_cleanup(cleanup.clone());
        let app_error = error.to_app_error("test.cleanup");
        assert_eq!(app_error.code, codes::GIT_EXECUTION_FAILED);
        assert!(app_error.details.is_none());
        assert!(!app_error.message.contains("cleanup"));
        assert!(!app_error.message.contains("C:\\Users"));
        assert_eq!(error.cleanup_failures(), cleanup.as_slice());
    }

    #[test]
    fn estimated_size_is_saturating_and_counts_reason_and_cleanup() {
        let small = ChangesError::new(ChangesErrorKind::OperationNotFound);
        let large = ChangesError::new(ChangesErrorKind::Internal {
            reason: "x".repeat(1000),
        })
        .with_cleanup(vec![CleanupFailure::new(
            CleanupFailureKind::ReaderFailed,
            "y".repeat(1000),
        )]);
        assert!(large.estimated_size() > small.estimated_size() + 1500);
    }
}
