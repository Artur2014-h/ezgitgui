#![cfg(feature = "test-support")]

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use easygit_lib::application::cancellation::CancellationToken;
use easygit_lib::application::git_ports::ChangesErrorKind;
use easygit_lib::application::history::{HistoryRequest, HistoryService};
use easygit_lib::domain::history::HistoryFilter;
use easygit_lib::infrastructure::git::CliGitHistoryAdapter;
use tempfile::tempdir;

fn run_git_setup(cwd: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .status()
        .expect("run git for temporary test repository setup");
    assert!(status.success(), "git setup failed: {args:?}");
}

fn git_capture(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run git for temporary test repository inspection");
    assert!(
        output.status.success(),
        "git inspection failed: {args:?}, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("git output is UTF-8")
}

fn init_repository(root: &Path) {
    run_git_setup(root, &["init", "--quiet"]);
    run_git_setup(root, &["checkout", "--quiet", "-b", "main"]);
    run_git_setup(root, &["config", "core.autocrlf", "false"]);
    run_git_setup(root, &["config", "core.safecrlf", "false"]);
}

fn commit_file(root: &Path, name: &str, content: &str, message: &str) {
    fs::write(root.join(name), content.as_bytes()).expect("write test file");
    run_git_setup(root, &["add", "--", name]);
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

fn service() -> HistoryService {
    HistoryService::new(Arc::new(CliGitHistoryAdapter::new()))
}

fn initial_request(root: &Path, filter: HistoryFilter, page_size: usize) -> HistoryRequest {
    HistoryRequest::Initial {
        repository_path: root.to_path_buf(),
        filter,
        page_size,
    }
}

#[test]
fn history_service_reads_local_refs_commits_and_paginates_without_mutating_repository() {
    let temp = tempdir().expect("tempdir");
    let root = temp.path();
    init_repository(root);
    commit_file(root, "a.txt", "a\n", "first commit");
    let first_oid = git_capture(root, &["rev-parse", "HEAD"]);
    let first_oid = first_oid.trim();
    run_git_setup(root, &["tag", "v1", first_oid]);

    run_git_setup(root, &["checkout", "--quiet", "-b", "feature"]);
    commit_file(root, "b.txt", "b\n", "feature work");
    let feature_oid = git_capture(root, &["rev-parse", "HEAD"]);
    let feature_oid = feature_oid.trim();
    run_git_setup(
        root,
        &[
            "-c",
            "user.name=ezgitgui test",
            "-c",
            "user.email=test@example.invalid",
            "tag",
            "-a",
            "v2",
            "-m",
            "release v2",
            feature_oid,
        ],
    );

    run_git_setup(root, &["checkout", "--quiet", "main"]);
    commit_file(root, "c.txt", "c\n", "main work");
    let main_oid = git_capture(root, &["rev-parse", "HEAD"]);
    let main_oid = main_oid.trim();

    let refs_before = git_capture(root, &["for-each-ref"]);
    let head_before = git_capture(root, &["rev-parse", "HEAD"]);
    let status_before = git_capture(root, &["status", "--porcelain"]);

    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    runtime.block_on(async {
        let service = service();

        let head_page = service
            .request_page(
                initial_request(root, HistoryFilter::Head, 10),
                CancellationToken::new(),
            )
            .await
            .expect("HEAD history");
        assert_eq!(head_page.commits().len(), 2);
        assert_eq!(head_page.commits()[0].oid().as_str(), main_oid);
        assert_eq!(head_page.commits()[0].subject(), "main work");
        assert_eq!(head_page.commits()[0].author_name(), "ezgitgui test");
        assert_eq!(
            head_page.commits()[0].author_email(),
            "test@example.invalid"
        );
        assert_eq!(head_page.commits()[0].parents()[0].as_str(), first_oid);
        assert_eq!(head_page.commits()[1].oid().as_str(), first_oid);
        assert!(!head_page.has_more());
        assert!(!head_page.reached_limit());
        assert_eq!(head_page.snapshot_id().as_str().len(), 64);
        assert!(head_page
            .snapshot_id()
            .as_str()
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)));
        assert_eq!(
            head_page.refs().head_oid().expect("head oid").as_str(),
            main_oid
        );
        assert_eq!(
            head_page
                .refs()
                .head_branch()
                .expect("head branch")
                .as_str(),
            "main"
        );
        let refs = head_page.refs().refs();
        let feature_ref = refs
            .iter()
            .find(|entry| entry.full_name() == "refs/heads/feature")
            .expect("local feature branch ref");
        assert_eq!(feature_ref.target_oid().as_str(), feature_oid);
        let tag_v1 = refs
            .iter()
            .find(|entry| entry.full_name() == "refs/tags/v1")
            .expect("lightweight tag ref");
        assert_eq!(tag_v1.target_oid().as_str(), first_oid);
        let tag_v2 = refs
            .iter()
            .find(|entry| entry.full_name() == "refs/tags/v2")
            .expect("annotated tag ref");
        assert_eq!(tag_v2.target_oid().as_str(), feature_oid);

        // All local refs include the feature tip that HEAD history does not.
        let first_page = service
            .request_page(
                initial_request(root, HistoryFilter::AllLocalRefs, 2),
                CancellationToken::new(),
            )
            .await
            .expect("all local refs first page");
        assert_eq!(first_page.commits().len(), 2);
        assert!(first_page.has_more());
        let cursor = first_page.next_cursor().expect("next cursor").clone();
        let snapshot_id = first_page.snapshot_id().clone();
        let second_page = service
            .request_page(
                HistoryRequest::Page {
                    repository_path: root.to_path_buf(),
                    filter: Some(HistoryFilter::AllLocalRefs),
                    page_size: 2,
                    snapshot_id: snapshot_id.clone(),
                    cursor: cursor.clone(),
                },
                CancellationToken::new(),
            )
            .await
            .expect("all local refs second page");
        assert_eq!(second_page.commits().len(), 1);
        assert!(!second_page.has_more());
        assert!(second_page.next_cursor().is_none());
        assert_eq!(second_page.snapshot_id(), &snapshot_id);
        let mut seen = BTreeSet::new();
        for commit in first_page.commits().iter().chain(second_page.commits()) {
            assert!(seen.insert(commit.oid().as_str().to_owned()));
        }
        assert_eq!(
            seen,
            BTreeSet::from([
                first_oid.to_owned(),
                feature_oid.to_owned(),
                main_oid.to_owned(),
            ])
        );

        // A cursor is single-use.
        let reused = service
            .request_page(
                HistoryRequest::Page {
                    repository_path: root.to_path_buf(),
                    filter: Some(HistoryFilter::AllLocalRefs),
                    page_size: 2,
                    snapshot_id: snapshot_id.clone(),
                    cursor,
                },
                CancellationToken::new(),
            )
            .await
            .expect_err("cursor reuse is rejected");
        assert_eq!(reused.kind(), &ChangesErrorKind::HistoryCursorInvalid);

        let feature_page = service
            .request_page(
                initial_request(
                    root,
                    HistoryFilter::parse_branch("feature").expect("branch filter"),
                    10,
                ),
                CancellationToken::new(),
            )
            .await
            .expect("feature branch history");
        assert_eq!(feature_page.commits().len(), 2);
        assert_eq!(feature_page.commits()[0].oid().as_str(), feature_oid);
        assert_eq!(feature_page.commits()[1].oid().as_str(), first_oid);

        let tag_page = service
            .request_page(
                initial_request(
                    root,
                    HistoryFilter::parse_tag("v1").expect("tag filter"),
                    10,
                ),
                CancellationToken::new(),
            )
            .await
            .expect("lightweight tag history");
        assert_eq!(tag_page.commits().len(), 1);
        assert_eq!(tag_page.commits()[0].oid().as_str(), first_oid);

        let annotated_tag_page = service
            .request_page(
                initial_request(
                    root,
                    HistoryFilter::parse_tag("v2").expect("tag filter"),
                    10,
                ),
                CancellationToken::new(),
            )
            .await
            .expect("annotated tag history");
        assert_eq!(annotated_tag_page.commits().len(), 2);
        assert_eq!(annotated_tag_page.commits()[0].oid().as_str(), feature_oid);

        let missing = service
            .request_page(
                initial_request(
                    root,
                    HistoryFilter::parse_branch("missing").expect("branch filter"),
                    10,
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("missing local branch");
        assert_eq!(missing.kind(), &ChangesErrorKind::HistoryRefNotFound);
    });

    assert_eq!(git_capture(root, &["for-each-ref"]), refs_before);
    assert_eq!(git_capture(root, &["rev-parse", "HEAD"]), head_before);
    assert_eq!(git_capture(root, &["status", "--porcelain"]), status_before);
}

#[test]
fn unborn_repository_history_is_empty_for_head_and_local_refs() {
    let temp = tempdir().expect("tempdir");
    let root = temp.path();
    init_repository(root);

    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    runtime.block_on(async {
        let service = service();
        for filter in [HistoryFilter::Head, HistoryFilter::AllLocalRefs] {
            let page = service
                .request_page(initial_request(root, filter, 100), CancellationToken::new())
                .await
                .expect("unborn history");
            assert!(page.commits().is_empty());
            assert!(!page.has_more());
            assert!(page.next_cursor().is_none());
            assert!(!page.reached_limit());
            assert!(page.refs().head_oid().is_none());
            // Unborn repositories still have a symbolic HEAD branch name while no
            // commit or local ref exists yet.
            assert_eq!(
                page.refs()
                    .head_branch()
                    .expect("unborn head branch")
                    .as_str(),
                "main"
            );
            assert!(page.refs().refs().is_empty());
        }
    });
}
