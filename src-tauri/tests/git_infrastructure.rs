#![cfg(feature = "test-support")]

use std::fs;
use std::path::Path;
use std::process::Command;

use easygit_lib::domain::changes::{ChangeStatus, DiffScope, RepoPath};
use easygit_lib::infrastructure::git::limits::STATUS_STDOUT_LIMIT;
use easygit_lib::infrastructure::git::{
    parse_diff, parse_status, GitCommand, GitRunner, RepositoryRoot, RunOptions, StatusKind,
};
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

#[test]
fn status_command_runs_in_temporary_repository_and_parses_output() {
    let temp = tempdir().expect("tempdir");
    init_repository(temp.path());
    fs::write(temp.path().join("tracked.txt"), b"old line\n").expect("write tracked file");
    fs::write(temp.path().join("old name.txt"), b"rename me\n").expect("write rename source");
    commit_all(temp.path(), "initial");

    fs::write(temp.path().join("tracked.txt"), b"new line\n").expect("modify tracked file");
    fs::write(temp.path().join("staged.txt"), b"staged\n").expect("write staged file");
    run_git_setup(temp.path(), &["add", "--", "staged.txt"]);
    run_git_setup(temp.path(), &["mv", "--", "old name.txt", "new name.txt"]);
    fs::write(temp.path().join("untracked file.txt"), b"content").expect("write untracked file");

    let repository = RepositoryRoot::new(temp.path()).expect("repository root");
    let command = GitCommand::status(&repository);
    let output = GitRunner::run(
        &command,
        &RunOptions::new().with_stdout_limit(STATUS_STDOUT_LIMIT),
    )
    .expect("git status command succeeds");

    assert!(output.stderr.is_empty());
    let parsed = parse_status(&output.stdout).expect("real git status output parses");
    let entries = parsed.entries();

    let tracked = entries
        .iter()
        .find(|entry| entry.path_bytes() == b"tracked.txt")
        .expect("modified file entry");
    assert_eq!(tracked.kind(), StatusKind::Ordinary);
    assert_eq!(tracked.index_status(), ChangeStatus::None);
    assert_eq!(tracked.worktree_status(), ChangeStatus::Modified);

    let staged = entries
        .iter()
        .find(|entry| entry.path_bytes() == b"staged.txt")
        .expect("staged file entry");
    assert_eq!(staged.index_status(), ChangeStatus::Added);
    assert_eq!(staged.worktree_status(), ChangeStatus::None);

    let renamed = entries
        .iter()
        .find(|entry| entry.path_bytes() == b"new name.txt")
        .expect("renamed file entry");
    assert_eq!(renamed.kind(), StatusKind::Renamed);
    assert_eq!(renamed.index_status(), ChangeStatus::Renamed);
    assert_eq!(
        renamed.original_path_bytes(),
        Some(b"old name.txt".as_slice())
    );
    assert_eq!(renamed.similarity_score(), Some(100));

    let untracked = entries
        .iter()
        .find(|entry| entry.path_bytes() == b"untracked file.txt")
        .expect("untracked file entry");
    assert_eq!(untracked.kind(), StatusKind::Untracked);
    assert_eq!(untracked.worktree_status(), ChangeStatus::Untracked);
}

#[test]
fn diff_command_keeps_option_like_paths_after_separator() {
    let temp = tempdir().expect("tempdir");
    init_repository(temp.path());
    let dir = temp.path().join("dir");
    fs::create_dir(&dir).expect("create directory");
    let relative = "dir/-leading name.txt";
    let file = temp.path().join("dir").join("-leading name.txt");
    fs::write(&file, b"old line\n").expect("write initial file");
    commit_all(temp.path(), "initial");

    fs::write(&file, b"new line\n").expect("modify file");
    let repository = RepositoryRoot::new(temp.path()).expect("repository root");
    let path = RepoPath::parse(relative).expect("repo path");
    let command = GitCommand::diff(&repository, DiffScope::Unstaged, &path, None)
        .expect("diff command configuration");
    let output = GitRunner::run(&command, &RunOptions::new()).expect("git diff command succeeds");

    assert!(
        output.stderr.is_empty(),
        "unexpected stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let parsed = parse_diff(&output.stdout, DiffScope::Unstaged).expect("real git diff parses");
    assert_eq!(parsed.len(), 1);
    let file = &parsed.files()[0];
    assert_eq!(file.path().as_str(), relative);
    assert_eq!(file.scope(), DiffScope::Unstaged);
    assert_eq!(file.stats().additions, 1);
    assert_eq!(file.stats().deletions, 1);
    let stdout = String::from_utf8(output.stdout).expect("diff output is UTF-8");
    assert!(stdout.contains("-old line"), "stdout: {stdout}");
    assert!(stdout.contains("+new line"), "stdout: {stdout}");
}
