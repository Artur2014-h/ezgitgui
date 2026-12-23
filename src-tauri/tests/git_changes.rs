#![cfg(feature = "test-support")]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use easygit_lib::application::cancellation::CancellationToken;
use easygit_lib::application::changes::ChangesService;
use easygit_lib::application::git_ports::{ChangesErrorKind, GitChangesPort};
use easygit_lib::domain::changes::{ChangeStatus, DiffLineKind, DiffScope, RepoPath};
use easygit_lib::infrastructure::git::{CliGitChangesAdapter, UntrackedDiffErrorKind};
use tempfile::tempdir;

fn run_git_setup(cwd: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .status()
        .expect("run git for temporary test repository setup");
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

fn path(value: &str) -> RepoPath {
    RepoPath::parse(value).expect("repo path")
}

fn service() -> ChangesService {
    ChangesService::new(Arc::new(CliGitChangesAdapter::new()))
}

#[tokio::test]
async fn empty_repository_and_repository_without_changes_have_no_status_entries() {
    let temp = tempdir().expect("tempdir");
    init_repository(temp.path());
    let service = service();

    let status = service
        .get_status(temp.path(), CancellationToken::new())
        .await
        .expect("empty repository status");
    assert!(status.is_empty());

    fs::write(temp.path().join("file.txt"), b"content\n").expect("write file");
    commit_all(temp.path(), "initial");

    let status = service
        .get_status(temp.path(), CancellationToken::new())
        .await
        .expect("clean repository status");
    assert!(status.is_empty());
}

#[tokio::test]
async fn status_reports_staged_unstaged_rename_and_untracked_independently() {
    let temp = tempdir().expect("tempdir");
    init_repository(temp.path());
    fs::write(temp.path().join("tracked.txt"), b"base\n").expect("write tracked");
    fs::write(temp.path().join("old name.txt"), b"rename me\n").expect("write rename source");
    commit_all(temp.path(), "initial");

    fs::write(temp.path().join("tracked.txt"), b"staged change\n").expect("write staged");
    run_git_setup(temp.path(), &["add", "--", "tracked.txt"]);
    fs::write(temp.path().join("tracked.txt"), b"unstaged change\n").expect("write unstaged");
    fs::write(temp.path().join("staged.txt"), b"staged\n").expect("write staged file");
    run_git_setup(temp.path(), &["add", "--", "staged.txt"]);
    run_git_setup(temp.path(), &["mv", "--", "old name.txt", "new name.txt"]);
    fs::write(temp.path().join("untracked.txt"), b"untracked\n").expect("write untracked");

    let service = service();
    let status = service
        .get_status(temp.path(), CancellationToken::new())
        .await
        .expect("status");

    let tracked = status
        .iter()
        .find(|file| file.path().as_str() == "tracked.txt")
        .expect("tracked entry");
    assert_eq!(tracked.index_status(), ChangeStatus::Modified);
    assert_eq!(tracked.worktree_status(), ChangeStatus::Modified);

    let staged = status
        .iter()
        .find(|file| file.path().as_str() == "staged.txt")
        .expect("staged entry");
    assert_eq!(staged.index_status(), ChangeStatus::Added);
    assert_eq!(staged.worktree_status(), ChangeStatus::None);

    let renamed = status
        .iter()
        .find(|file| file.path().as_str() == "new name.txt")
        .expect("renamed entry");
    assert_eq!(renamed.index_status(), ChangeStatus::Renamed);
    assert_eq!(
        renamed.original_path().expect("original path").as_str(),
        "old name.txt"
    );

    let untracked = status
        .iter()
        .find(|file| file.path().as_str() == "untracked.txt")
        .expect("untracked entry");
    assert_eq!(untracked.index_status(), ChangeStatus::None);
    assert_eq!(untracked.worktree_status(), ChangeStatus::Untracked);
}

#[tokio::test]
async fn staged_and_unstaged_diffs_remain_independent_for_same_file() {
    let temp = tempdir().expect("tempdir");
    init_repository(temp.path());
    fs::write(temp.path().join("tracked.txt"), b"base\n").expect("write base");
    commit_all(temp.path(), "initial");

    fs::write(temp.path().join("tracked.txt"), b"staged change\n").expect("write staged");
    run_git_setup(temp.path(), &["add", "--", "tracked.txt"]);
    fs::write(temp.path().join("tracked.txt"), b"unstaged change\n").expect("write unstaged");

    let service = service();
    let file_path = path("tracked.txt");
    let staged = service
        .get_file_diff(
            temp.path(),
            &file_path,
            None,
            DiffScope::Staged,
            CancellationToken::new(),
        )
        .await
        .expect("staged diff");
    assert_eq!(staged.scope(), DiffScope::Staged);
    assert_eq!(staged.path().as_str(), "tracked.txt");
    assert_eq!(staged.hunks().len(), 1);
    let staged_lines: Vec<_> = staged.hunks()[0].lines().iter().collect();
    assert!(staged_lines
        .iter()
        .any(|line| { line.kind() == DiffLineKind::Deletion && line.content() == "base" }));
    assert!(staged_lines.iter().any(|line| {
        line.kind() == DiffLineKind::Addition && line.content() == "staged change"
    }));

    let unstaged = service
        .get_file_diff(
            temp.path(),
            &file_path,
            None,
            DiffScope::Unstaged,
            CancellationToken::new(),
        )
        .await
        .expect("unstaged diff");
    assert_eq!(unstaged.scope(), DiffScope::Unstaged);
    let unstaged_lines: Vec<_> = unstaged.hunks()[0].lines().iter().collect();
    assert!(unstaged_lines.iter().any(|line| {
        line.kind() == DiffLineKind::Deletion && line.content() == "staged change"
    }));
    assert!(unstaged_lines.iter().any(|line| {
        line.kind() == DiffLineKind::Addition && line.content() == "unstaged change"
    }));
    assert_ne!(staged, unstaged);
}

#[tokio::test]
async fn rename_metadata_is_preserved_in_diff_result() {
    let temp = tempdir().expect("tempdir");
    init_repository(temp.path());
    fs::write(temp.path().join("old.txt"), b"rename content\n").expect("write file");
    commit_all(temp.path(), "initial");
    run_git_setup(temp.path(), &["mv", "--", "old.txt", "new.txt"]);

    let service = service();
    let diff = service
        .get_file_diff(
            temp.path(),
            &path("new.txt"),
            Some(&path("old.txt")),
            DiffScope::Staged,
            CancellationToken::new(),
        )
        .await
        .expect("rename diff");
    assert_eq!(diff.path().as_str(), "new.txt");
    assert_eq!(diff.old_path().expect("old path").as_str(), "old.txt");
    assert_eq!(diff.scope(), DiffScope::Staged);
}

#[tokio::test]
async fn untracked_diff_uses_synthetic_domain_model() {
    let temp = tempdir().expect("tempdir");
    init_repository(temp.path());
    fs::write(temp.path().join("notes.txt"), b"first\nsecond").expect("write text");
    fs::write(temp.path().join("image.bin"), [0, 1, 2, 0, 255]).expect("write binary");

    let service = service();
    let text = service
        .get_file_diff(
            temp.path(),
            &path("notes.txt"),
            None,
            DiffScope::Untracked,
            CancellationToken::new(),
        )
        .await
        .expect("synthetic text diff");
    assert_eq!(text.scope(), DiffScope::Untracked);
    assert!(!text.is_binary());
    assert_eq!(text.stats().additions, 2);
    assert_eq!(text.hunks()[0].old_start(), 0);
    assert!(text.hunks()[0].lines()[1].no_newline());

    let binary = service
        .get_file_diff(
            temp.path(),
            &path("image.bin"),
            None,
            DiffScope::Untracked,
            CancellationToken::new(),
        )
        .await
        .expect("synthetic binary diff");
    assert!(binary.is_binary());
    assert!(binary.hunks().is_empty());
    assert_eq!(binary.scope(), DiffScope::Untracked);
}

#[tokio::test]
async fn reports_typed_errors_without_returning_partial_results() {
    let temp = tempdir().expect("tempdir");
    let service = service();
    let missing_path = temp.path().join("missing");

    let error = service
        .get_status(&missing_path, CancellationToken::new())
        .await
        .expect_err("missing repository");
    assert_eq!(error.kind(), &ChangesErrorKind::RepositoryNotFound);

    let missing_file = temp.path().join("missing-file");
    fs::write(&missing_file, b"content").expect("write file");
    let error = service
        .get_file_diff(
            &missing_path,
            &path("missing-file"),
            None,
            DiffScope::Untracked,
            CancellationToken::new(),
        )
        .await
        .expect_err("missing repository for untracked");
    assert_eq!(error.kind(), &ChangesErrorKind::RepositoryNotFound);

    init_repository(temp.path());
    let error = service
        .get_file_diff(
            temp.path(),
            &path("idea.txt"),
            None,
            DiffScope::Staged,
            CancellationToken::new(),
        )
        .await
        .expect("empty diff for unchanged file");
    assert!(error.is_empty());

    let error = service
        .get_status(&missing_path, CancellationToken::new())
        .await
        .expect_err("still missing repository");
    assert_eq!(error.kind(), &ChangesErrorKind::RepositoryNotFound);
}

#[tokio::test]
async fn git_failure_maps_to_typed_error_and_cleanup_is_preserved_when_available() {
    let temp = tempdir().expect("tempdir");
    fs::create_dir(temp.path().join(".git")).expect("fake .git directory");
    let service = service();
    let error = service
        .get_status(temp.path(), CancellationToken::new())
        .await
        .expect_err("empty .git is not a valid repository");
    assert!(matches!(
        error.kind(),
        ChangesErrorKind::GitCommandFailed { .. } | ChangesErrorKind::InvalidRepository { .. }
    ));
    assert!(error.cleanup_failures().is_empty());
}

#[tokio::test]
async fn cancellation_returns_typed_error_and_late_result_is_discarded() {
    let temp = tempdir().expect("tempdir");
    init_repository(temp.path());
    fs::write(temp.path().join("untracked.txt"), b"content").expect("write file");
    let service = service();

    let token = CancellationToken::new();
    token.cancel();
    let error = service
        .get_status(temp.path(), token.clone())
        .await
        .expect_err("pre-cancelled status");
    assert!(error.is_cancelled());

    let error = service
        .get_file_diff(
            temp.path(),
            &path("untracked.txt"),
            None,
            DiffScope::Untracked,
            token,
        )
        .await
        .expect_err("pre-cancelled diff");
    assert!(error.is_cancelled());
}

#[tokio::test]
async fn git_worktree_with_dot_git_file_is_supported_by_status() {
    let container = tempdir().expect("tempdir");
    let main_repo = container.path().join("main");
    let worktree = container.path().join("worktree");
    fs::create_dir(&main_repo).expect("create main repo dir");
    init_repository(&main_repo);
    fs::write(main_repo.join("tracked.txt"), b"base\n").expect("write tracked file");
    commit_all(&main_repo, "initial");

    let output = Command::new("git")
        .current_dir(&main_repo)
        .args([
            "worktree",
            "add",
            "--quiet",
            "--detach",
            worktree.to_str().expect("utf-8 worktree path"),
        ])
        .output()
        .expect("run git worktree add");
    assert!(
        output.status.success(),
        "git worktree add failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        worktree.join(".git").is_file(),
        "worktree root must use a .git file marker"
    );
    fs::write(worktree.join("tracked.txt"), b"changed in worktree\n")
        .expect("modify worktree file");
    fs::write(worktree.join("untracked.txt"), b"untracked\n").expect("write untracked file");

    let service = service();
    let status = service
        .get_status(&worktree, CancellationToken::new())
        .await
        .expect("worktree status");
    let tracked = status
        .iter()
        .find(|file| file.path().as_str() == "tracked.txt")
        .expect("tracked entry in worktree");
    assert_eq!(tracked.index_status(), ChangeStatus::None);
    assert_eq!(tracked.worktree_status(), ChangeStatus::Modified);
    let untracked = status
        .iter()
        .find(|file| file.path().as_str() == "untracked.txt")
        .expect("untracked entry in worktree");
    assert_eq!(untracked.worktree_status(), ChangeStatus::Untracked);
}

#[tokio::test]
async fn untracked_over_limit_returns_typed_error_through_adapter() {
    let temp = tempdir().expect("tempdir");
    init_repository(temp.path());
    let large = vec![b'a'; easygit_lib::infrastructure::git::limits::UNTRACKED_FILE_LIMIT + 1];
    fs::write(temp.path().join("large.txt"), large).expect("write large file");
    let adapter = CliGitChangesAdapter::new();
    let error = adapter
        .get_file_diff(
            temp.path(),
            &path("large.txt"),
            None,
            DiffScope::Untracked,
            CancellationToken::new(),
        )
        .await
        .expect_err("large untracked file");
    assert_eq!(
        error.kind(),
        &ChangesErrorKind::UntrackedTooLarge {
            limit: easygit_lib::infrastructure::git::limits::UNTRACKED_FILE_LIMIT
        }
    );

    // Direct synthetic error mapping keeps infrastructure error category intact.
    let repo = easygit_lib::infrastructure::git::RepositoryRoot::new(temp.path())
        .expect("repository root");
    let untracked_error = easygit_lib::infrastructure::git::synthetic_untracked_diff(
        &repo,
        &path("large.txt"),
        &CancellationToken::new(),
    )
    .expect_err("large file");
    assert_eq!(
        untracked_error.kind(),
        &UntrackedDiffErrorKind::TooLarge {
            limit: easygit_lib::infrastructure::git::limits::UNTRACKED_FILE_LIMIT
        }
    );
}
