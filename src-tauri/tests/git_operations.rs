#![cfg(feature = "test-support")]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use easygit_lib::application::changes::ChangesService;
use easygit_lib::application::git_ports::ChangesErrorKind;
use easygit_lib::application::operations::{
    NoopOperationEventSink, OperationRegistry, OperationResult, OperationState,
};
use easygit_lib::domain::changes::{ChangeStatus, DiffScope, RepoPath};
use easygit_lib::infrastructure::git::CliGitChangesAdapter;
use tempfile::tempdir;

fn run_git_setup(cwd: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .status()
        .expect("run git setup");
    assert!(status.success(), "git setup failed: {args:?}");
}

fn init_repository(root: &Path) {
    run_git_setup(root, &["init", "--quiet"]);
    run_git_setup(root, &["config", "core.autocrlf", "false"]);
    run_git_setup(root, &["config", "core.safecrlf", "false"]);
}

fn commit_all(root: &Path, message: &str) {
    run_git_setup(root, &["add", "--all"]);
    run_git_setup(
        root,
        &[
            "-c",
            "user.name=ezgitgui test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--quiet",
            "-m",
            message,
        ],
    );
}

fn registry() -> Arc<OperationRegistry> {
    let service = ChangesService::new(Arc::new(CliGitChangesAdapter::new()));
    Arc::new(OperationRegistry::new(
        service,
        Arc::new(NoopOperationEventSink),
    ))
}

async fn wait_terminal(
    registry: &Arc<OperationRegistry>,
    id: easygit_lib::application::operations::OperationId,
) -> easygit_lib::application::operations::OperationSnapshot {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let snapshot = registry.get_operation(id).expect("operation");
            if snapshot.state().is_terminal() {
                return snapshot;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("operation terminal")
}

#[tokio::test]
async fn registry_runs_real_git_status_and_diff_operations() {
    let temp = tempdir().expect("tempdir");
    init_repository(temp.path());
    fs::write(temp.path().join("tracked.txt"), b"base\n").expect("write tracked");
    commit_all(temp.path(), "initial");
    fs::write(temp.path().join("tracked.txt"), b"changed\n").expect("change tracked");
    fs::write(temp.path().join("untracked.txt"), b"hello\n").expect("write untracked");

    let registry = registry();
    let started = registry
        .start_status(temp.path().to_path_buf())
        .expect("start status");
    assert_eq!(started.state(), OperationState::Running);
    let snapshot = wait_terminal(&registry, started.operation_id()).await;
    assert_eq!(snapshot.state(), OperationState::Succeeded);
    let OperationResult::Status(files) = snapshot.result().expect("status result") else {
        panic!("expected status result");
    };
    let tracked = files
        .iter()
        .find(|file| file.path().as_str() == "tracked.txt")
        .expect("tracked entry");
    assert_eq!(tracked.worktree_status(), ChangeStatus::Modified);
    assert!(files
        .iter()
        .any(|file| file.path().as_str() == "untracked.txt"));

    let started = registry
        .start_file_diff(
            temp.path().to_path_buf(),
            RepoPath::parse("untracked.txt").expect("path"),
            None,
            DiffScope::Untracked,
        )
        .expect("start untracked diff");
    let snapshot = wait_terminal(&registry, started.operation_id()).await;
    assert_eq!(snapshot.state(), OperationState::Succeeded);
    let OperationResult::FileDiff(diff) = snapshot.result().expect("diff result") else {
        panic!("expected file diff result");
    };
    assert_eq!(diff.scope(), DiffScope::Untracked);
    assert_eq!(diff.stats().additions, 1);

    let report = registry.shutdown().await;
    assert!(report.is_complete());
    let error = registry
        .start_status(temp.path().to_path_buf())
        .expect_err("shutdown rejects new operation");
    assert_eq!(error.kind(), &ChangesErrorKind::ShuttingDown);
}

#[tokio::test]
async fn registry_shutdown_with_real_repository_is_bounded_and_rejects_new_work() {
    let temp = tempdir().expect("tempdir");
    init_repository(temp.path());
    fs::write(temp.path().join("file.txt"), b"content\n").expect("write file");

    let registry = registry();
    let _started = registry
        .start_status(temp.path().to_path_buf())
        .expect("start status");
    let report = tokio::time::timeout(Duration::from_secs(5), registry.shutdown())
        .await
        .expect("shutdown bounded");
    assert!(
        report.is_complete(),
        "real Git shutdown should complete within policy"
    );
    let error = registry
        .start_file_diff(
            temp.path().to_path_buf(),
            RepoPath::parse("file.txt").expect("path"),
            None,
            DiffScope::Untracked,
        )
        .expect_err("new operation rejected during/after shutdown");
    assert_eq!(error.kind(), &ChangesErrorKind::ShuttingDown);
}
