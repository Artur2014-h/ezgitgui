use std::fmt;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputStream {
    Stdout,
    Stderr,
}

impl fmt::Display for OutputStream {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Stdout => "stdout",
            Self::Stderr => "stderr",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CleanupError {
    KillFailed(String),
    WaitFailed(String),
    WaitTimedOut(Duration),
    ReaderJoinFailed {
        stream: OutputStream,
        message: String,
    },
    ReaderJoinTimedOut {
        stream: OutputStream,
        timeout: Duration,
    },
    ReaderFailed {
        stream: OutputStream,
        message: String,
    },
}

impl fmt::Display for CleanupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KillFailed(message) => {
                write!(formatter, "git process kill cleanup failed: {message}")
            }
            Self::WaitFailed(message) => {
                write!(formatter, "git process wait cleanup failed: {message}")
            }
            Self::WaitTimedOut(timeout) => {
                write!(
                    formatter,
                    "git process wait cleanup timed out after {timeout:?}"
                )
            }
            Self::ReaderJoinFailed { stream, message } => {
                write!(formatter, "{stream} reader join failed: {message}")
            }
            Self::ReaderJoinTimedOut { stream, timeout } => {
                write!(
                    formatter,
                    "{stream} reader join timed out after {timeout:?}"
                )
            }
            Self::ReaderFailed { stream, message } => {
                write!(formatter, "{stream} reader failed: {message}")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitErrorKind {
    CommandConfiguration(String),
    RepositoryNotFound,
    InvalidRepository(String),
    PathInvalid(String),
    ExecutableNotFound,
    SpawnFailed(String),
    NonZeroExit {
        code: Option<i32>,
        stderr: Vec<u8>,
    },
    Timeout {
        timeout: Duration,
    },
    Cancelled,
    StdoutLimitExceeded {
        limit: usize,
    },
    StderrLimitExceeded {
        limit: usize,
    },
    StreamReadFailed {
        stream: OutputStream,
        message: String,
    },
    ProcessKillFailed(String),
    ProcessWaitFailed(String),
}

impl fmt::Display for GitErrorKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CommandConfiguration(message) => {
                write!(formatter, "invalid git command configuration: {message}")
            }
            Self::RepositoryNotFound => formatter.write_str("repository path was not found"),
            Self::InvalidRepository(message) => {
                write!(formatter, "invalid repository root: {message}")
            }
            Self::PathInvalid(message) => write!(formatter, "invalid repository path: {message}"),
            Self::ExecutableNotFound => formatter.write_str("git executable was not found"),
            Self::SpawnFailed(message) => write!(formatter, "failed to start git: {message}"),
            Self::NonZeroExit { code, .. } => match code {
                Some(code) => write!(formatter, "git exited with status {code}"),
                None => formatter.write_str("git exited without a status code"),
            },
            Self::Timeout { timeout } => {
                write!(formatter, "git operation timed out after {timeout:?}")
            }
            Self::Cancelled => formatter.write_str("git operation was cancelled"),
            Self::StdoutLimitExceeded { limit } => {
                write!(formatter, "git stdout exceeded limit of {limit} bytes")
            }
            Self::StderrLimitExceeded { limit } => {
                write!(formatter, "git stderr exceeded limit of {limit} bytes")
            }
            Self::StreamReadFailed { stream, message } => {
                write!(formatter, "failed to read git {stream}: {message}")
            }
            Self::ProcessKillFailed(message) => {
                write!(formatter, "failed to kill git process: {message}")
            }
            Self::ProcessWaitFailed(message) => {
                write!(formatter, "failed to wait for git process: {message}")
            }
        }
    }
}

/// Internal Git infrastructure error. `Display` is safe for logs but raw
/// stderr/argv/paths must still be filtered at the Application/IPC boundary.
#[derive(Debug)]
pub struct GitError {
    kind: GitErrorKind,
    cleanup_errors: Vec<CleanupError>,
}

impl GitError {
    pub(crate) fn new(kind: GitErrorKind, cleanup_errors: Vec<CleanupError>) -> Self {
        Self {
            kind,
            cleanup_errors,
        }
    }

    pub(crate) fn simple(kind: GitErrorKind) -> Self {
        Self::new(kind, Vec::new())
    }

    pub(crate) fn with_cleanup(kind: GitErrorKind, cleanup_errors: Vec<CleanupError>) -> Self {
        Self::new(kind, cleanup_errors)
    }

    pub fn kind(&self) -> &GitErrorKind {
        &self.kind
    }

    pub fn cleanup_errors(&self) -> &[CleanupError] {
        &self.cleanup_errors
    }
}

impl fmt::Display for GitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.kind)?;
        if !self.cleanup_errors.is_empty() {
            write!(
                formatter,
                " ({} cleanup error(s))",
                self.cleanup_errors.len()
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for GitError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_keeps_stderr_out_of_primary_message_and_preserves_cleanup() {
        let error = GitError::with_cleanup(
            GitErrorKind::NonZeroExit {
                code: Some(7),
                stderr: b"secret stderr value".to_vec(),
            },
            vec![CleanupError::KillFailed("kill failed".to_owned())],
        );
        let display = error.to_string();
        assert!(display.contains("status 7"));
        assert!(!display.contains("secret stderr"));
        assert_eq!(error.cleanup_errors().len(), 1);
        match error.kind() {
            GitErrorKind::NonZeroExit { stderr, .. } => {
                assert_eq!(stderr, b"secret stderr value");
            }
            other => panic!("unexpected kind: {other:?}"),
        }
    }
}
