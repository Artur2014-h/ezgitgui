use std::path::Path;
use std::sync::Arc;

use crate::application::cancellation::CancellationToken;
use crate::application::git_ports::{ChangesError, GitChangesPort};
use crate::domain::changes::{ChangedFile, DiffScope, FileDiff, RepoPath};

/// Application service for read-only repository changes and diffs. It knows
/// only the `GitChangesPort` abstraction and Domain types.
#[derive(Clone)]
pub struct ChangesService {
    port: Arc<dyn GitChangesPort>,
}

impl ChangesService {
    pub fn new(port: Arc<dyn GitChangesPort>) -> Self {
        Self { port }
    }

    pub async fn get_status(
        &self,
        repository_path: &Path,
        cancellation: CancellationToken,
    ) -> Result<Vec<ChangedFile>, ChangesError> {
        validate_repository_path(repository_path)?;
        if cancellation.is_cancelled() {
            return Err(ChangesError::cancelled());
        }

        let result = self
            .port
            .get_status(repository_path, cancellation.clone())
            .await;
        match result {
            Ok(_) if cancellation.is_cancelled() => Err(ChangesError::cancelled()),
            other => other,
        }
    }

    pub async fn get_file_diff(
        &self,
        repository_path: &Path,
        path: &RepoPath,
        old_path: Option<&RepoPath>,
        scope: DiffScope,
        cancellation: CancellationToken,
    ) -> Result<FileDiff, ChangesError> {
        validate_repository_path(repository_path)?;
        validate_diff_request(path, old_path, scope)?;
        if cancellation.is_cancelled() {
            return Err(ChangesError::cancelled());
        }

        let result = self
            .port
            .get_file_diff(repository_path, path, old_path, scope, cancellation.clone())
            .await;
        match result {
            Ok(_) if cancellation.is_cancelled() => Err(ChangesError::cancelled()),
            other => other,
        }
    }
}

pub(crate) fn validate_repository_path(repository_path: &Path) -> Result<(), ChangesError> {
    if repository_path.as_os_str().is_empty() {
        return Err(ChangesError::invalid_repository_path());
    }
    Ok(())
}

pub(crate) fn validate_diff_request(
    path: &RepoPath,
    old_path: Option<&RepoPath>,
    scope: DiffScope,
) -> Result<(), ChangesError> {
    if scope == DiffScope::Untracked && old_path.is_some() {
        return Err(ChangesError::invalid_request(
            "untracked diff cannot have an original path",
        ));
    }
    if old_path == Some(path) {
        return Err(ChangesError::invalid_request(
            "original path must differ from current path",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::cancellation::CancellationToken;
    use crate::application::git_ports::{
        ChangesError, ChangesErrorKind, CleanupFailure, CleanupFailureKind, GitChangesPort,
    };
    use crate::application::ports::BoxFuture;
    use crate::domain::changes::{ChangeStatus, ChangedFile, DiffScope, FileDiff, RepoPath};
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RecordedStatus {
        repository_path: PathBuf,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RecordedDiff {
        repository_path: PathBuf,
        path: RepoPath,
        old_path: Option<RepoPath>,
        scope: DiffScope,
    }

    enum FakeOutcome<T> {
        Ok(T),
        Err(ChangesError),
        CancelTokenBeforeOk(CancellationToken, T),
    }

    struct FakePort {
        status_calls: Mutex<Vec<RecordedStatus>>,
        diff_calls: Mutex<Vec<RecordedDiff>>,
        status_result: Mutex<FakeOutcome<Vec<ChangedFile>>>,
        diff_result: Mutex<FakeOutcome<FileDiff>>,
    }

    impl FakePort {
        fn new(
            status_result: FakeOutcome<Vec<ChangedFile>>,
            diff_result: FakeOutcome<FileDiff>,
        ) -> Self {
            Self {
                status_calls: Mutex::new(Vec::new()),
                diff_calls: Mutex::new(Vec::new()),
                status_result: Mutex::new(status_result),
                diff_result: Mutex::new(diff_result),
            }
        }

        fn status_call_count(&self) -> usize {
            self.status_calls.lock().expect("lock").len()
        }

        fn take_status_calls(&self) -> Vec<RecordedStatus> {
            self.status_calls.lock().expect("lock").clone()
        }

        fn take_diff_calls(&self) -> Vec<RecordedDiff> {
            self.diff_calls.lock().expect("lock").clone()
        }
    }

    impl GitChangesPort for FakePort {
        fn get_status<'a>(
            &'a self,
            repository_path: &'a Path,
            _cancellation: CancellationToken,
        ) -> BoxFuture<'a, Result<Vec<ChangedFile>, ChangesError>> {
            self.status_calls
                .lock()
                .expect("lock")
                .push(RecordedStatus {
                    repository_path: repository_path.to_path_buf(),
                });
            let outcome = std::mem::replace(
                &mut *self.status_result.lock().expect("lock"),
                FakeOutcome::Ok(Vec::new()),
            );
            Box::pin(async move {
                match outcome {
                    FakeOutcome::Ok(value) => Ok(value),
                    FakeOutcome::Err(error) => Err(error),
                    FakeOutcome::CancelTokenBeforeOk(token, value) => {
                        token.cancel();
                        Ok(value)
                    }
                }
            })
        }

        fn get_file_diff<'a>(
            &'a self,
            repository_path: &'a Path,
            path: &'a RepoPath,
            old_path: Option<&'a RepoPath>,
            scope: DiffScope,
            _cancellation: CancellationToken,
        ) -> BoxFuture<'a, Result<FileDiff, ChangesError>> {
            self.diff_calls.lock().expect("lock").push(RecordedDiff {
                repository_path: repository_path.to_path_buf(),
                path: path.clone(),
                old_path: old_path.cloned(),
                scope,
            });
            let outcome = std::mem::replace(
                &mut *self.diff_result.lock().expect("lock"),
                FakeOutcome::Ok(
                    FileDiff::empty(path.clone(), None, DiffScope::Unstaged).expect("empty diff"),
                ),
            );
            Box::pin(async move {
                match outcome {
                    FakeOutcome::Ok(value) => Ok(value),
                    FakeOutcome::Err(error) => Err(error),
                    FakeOutcome::CancelTokenBeforeOk(token, value) => {
                        token.cancel();
                        Ok(value)
                    }
                }
            })
        }
    }

    fn path(value: &str) -> RepoPath {
        RepoPath::parse(value).expect("path")
    }

    fn changed_file() -> ChangedFile {
        ChangedFile::new(
            path("src/lib.rs"),
            None,
            ChangeStatus::Modified,
            ChangeStatus::None,
        )
        .expect("changed file")
    }

    #[tokio::test]
    async fn status_passes_request_and_returns_domain_result() {
        let port = Arc::new(FakePort::new(
            FakeOutcome::Ok(vec![changed_file()]),
            FakeOutcome::Ok(FileDiff::empty(path("a"), None, DiffScope::Unstaged).expect("diff")),
        ));
        let service = ChangesService::new(port.clone());
        let repository = PathBuf::from("C:/repo");
        let result = service
            .get_status(&repository, CancellationToken::new())
            .await
            .expect("status");
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].path().as_str(), "src/lib.rs");
        assert_eq!(
            port.take_status_calls(),
            vec![RecordedStatus {
                repository_path: repository
            }]
        );
    }

    #[tokio::test]
    async fn diff_passes_path_old_path_and_scope() {
        let expected =
            FileDiff::empty(path("new.rs"), Some(path("old.rs")), DiffScope::Staged).expect("diff");
        let port = Arc::new(FakePort::new(
            FakeOutcome::Ok(Vec::new()),
            FakeOutcome::Ok(expected.clone()),
        ));
        let service = ChangesService::new(port.clone());
        let repository = PathBuf::from("C:/repo");
        let result = service
            .get_file_diff(
                &repository,
                &path("new.rs"),
                Some(&path("old.rs")),
                DiffScope::Staged,
                CancellationToken::new(),
            )
            .await
            .expect("diff");
        assert_eq!(result, expected);
        assert_eq!(
            port.take_diff_calls(),
            vec![RecordedDiff {
                repository_path: repository,
                path: path("new.rs"),
                old_path: Some(path("old.rs")),
                scope: DiffScope::Staged,
            }]
        );
    }

    #[tokio::test]
    async fn validates_request_parameters_before_calling_port() {
        let port = Arc::new(FakePort::new(
            FakeOutcome::Err(ChangesError::new(ChangesErrorKind::RepositoryNotFound)),
            FakeOutcome::Err(ChangesError::new(ChangesErrorKind::RepositoryNotFound)),
        ));
        let service = ChangesService::new(port.clone());

        let empty_repository = PathBuf::new();
        let error = service
            .get_status(&empty_repository, CancellationToken::new())
            .await
            .expect_err("empty repository path");
        assert_eq!(error.kind(), &ChangesErrorKind::InvalidRepositoryPath);

        let repository = PathBuf::from("C:/repo");
        let error = service
            .get_file_diff(
                &repository,
                &path("a.txt"),
                Some(&path("a.txt")),
                DiffScope::Unstaged,
                CancellationToken::new(),
            )
            .await
            .expect_err("same old path");
        assert!(matches!(
            error.kind(),
            ChangesErrorKind::InvalidRequest { .. }
        ));

        let error = service
            .get_file_diff(
                &repository,
                &path("a.txt"),
                Some(&path("b.txt")),
                DiffScope::Untracked,
                CancellationToken::new(),
            )
            .await
            .expect_err("untracked old path");
        assert!(matches!(
            error.kind(),
            ChangesErrorKind::InvalidRequest { .. }
        ));
        assert_eq!(port.status_call_count(), 0);
    }

    #[tokio::test]
    async fn propagates_typed_port_errors_without_partial_success() {
        let error = ChangesError::new(ChangesErrorKind::GitCommandFailed { code: Some(42) })
            .with_cleanup(vec![CleanupFailure::new(
                CleanupFailureKind::WaitTimedOut,
                "cleanup wait timed out",
            )]);
        let port = Arc::new(FakePort::new(
            FakeOutcome::Err(error.clone()),
            FakeOutcome::Err(error.clone()),
        ));
        let service = ChangesService::new(port);
        let result = service
            .get_status(&PathBuf::from("C:/repo"), CancellationToken::new())
            .await;
        assert_eq!(result.expect_err("error propagated"), error);
    }

    #[tokio::test]
    async fn pre_cancelled_request_does_not_call_port() {
        let port = Arc::new(FakePort::new(
            FakeOutcome::Ok(vec![changed_file()]),
            FakeOutcome::Ok(FileDiff::empty(path("a"), None, DiffScope::Unstaged).expect("diff")),
        ));
        let service = ChangesService::new(port.clone());
        let token = CancellationToken::new();
        token.cancel();
        let error = service
            .get_status(&PathBuf::from("C:/repo"), token)
            .await
            .expect_err("pre-cancelled");
        assert!(error.is_cancelled());
        assert_eq!(port.status_call_count(), 0);
    }

    #[tokio::test]
    async fn late_success_after_cancellation_is_not_returned() {
        let token = CancellationToken::new();
        let port = Arc::new(FakePort::new(
            FakeOutcome::CancelTokenBeforeOk(token.clone(), vec![changed_file()]),
            FakeOutcome::Err(ChangesError::cancelled()),
        ));
        let service = ChangesService::new(port.clone());
        let error = service
            .get_status(&PathBuf::from("C:/repo"), token)
            .await
            .expect_err("late result is discarded");
        assert!(error.is_cancelled());
        assert_eq!(port.status_call_count(), 1);
    }
}
