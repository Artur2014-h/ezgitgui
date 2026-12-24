#![cfg(windows)]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use tempfile::tempdir;

use super::*;
use crate::application::durable_launch::DurableLauncher;
use crate::application::ports::BoxFuture;
use crate::application::recovery::{RecoveryJournalStore, RecoveryService, RecoveryStoreError};
use crate::domain::recovery::{
    NewRecoveryEntry, ProcessConfirmation, ProcessState, RecoveryJournalEntry, RecoveryPhase,
    RecoveryRequirement, RepositoryAdmissionState,
};
use crate::infrastructure::database::{Database, StartupMode, MIGRATIONS};
use crate::infrastructure::git::{new_windows_job_launcher, CliLocalWriteAdapter};

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("spawn git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn init_repo() -> tempfile::TempDir {
    let temp = tempdir().expect("tempdir");
    init_repo_at(temp.path());
    temp
}

fn init_repo_at(path: &Path) {
    git(path, &["init", "--quiet"]);
    git(path, &["config", "core.autocrlf", "false"]);
    git(path, &["config", "core.safecrlf", "false"]);
    git(path, &["config", "user.name", "ezgitgui test"]);
    git(path, &["config", "user.email", "test@example.invalid"]);
    fs::write(path.join("tracked.txt"), b"old line\n").expect("write");
    git(path, &["add", "--", "tracked.txt"]);
    git(path, &["commit", "--quiet", "-m", "initial"]);
}

async fn service() -> (tempfile::TempDir, LocalWriteService, Database) {
    let db_root = tempdir().expect("db tempdir");
    let data = db_root.path().join("data");
    let backups = db_root.path().join("backups");
    fs::create_dir_all(&data).expect("data dir");
    fs::create_dir_all(&backups).expect("backups dir");
    let db = Database::open(
        &data.join("easygit.db"),
        &backups,
        MIGRATIONS,
        StartupMode::FirstLaunch,
    )
    .expect("database open");
    let entries = db
        .load_unresolved_recovery_entries()
        .await
        .expect("load entries");
    let journal: Arc<dyn RecoveryJournalStore> = Arc::new(db.clone());
    let recovery = Arc::new(RecoveryService::with_journal(Arc::clone(&journal), entries));
    let launcher = DurableLauncher::new(journal, new_windows_job_launcher());
    let service = LocalWriteService::new(Arc::new(CliLocalWriteAdapter::new()), recovery, launcher);
    // Keep db_root alive by leaking it for the test process; the database
    // handle is closed explicitly at test end.
    let leaked = Box::leak(Box::new(db_root));
    (leaked_tempdir(leaked), service, db)
}

fn leaked_tempdir(_: &'static tempfile::TempDir) -> tempfile::TempDir {
    // The caller keeps the leaked directory alive for the process lifetime.
    tempdir().expect("placeholder tempdir")
}

async fn open_test_database() -> (tempfile::TempDir, Database) {
    let root = tempdir().expect("db tempdir");
    let data = root.path().join("data");
    let backups = root.path().join("backups");
    fs::create_dir_all(&data).expect("data dir");
    fs::create_dir_all(&backups).expect("backups dir");
    let db = Database::open(
        &data.join("easygit.db"),
        &backups,
        MIGRATIONS,
        StartupMode::FirstLaunch,
    )
    .expect("database open");
    (root, db)
}

struct FaultyJournal {
    inner: Arc<dyn RecoveryJournalStore>,
    prepare_delay_for: Option<String>,
    resolve_delay_for: Option<String>,
    delay: Duration,
}

impl FaultyJournal {
    fn new(
        inner: Arc<dyn RecoveryJournalStore>,
        prepare_delay_for: Option<&str>,
        resolve_delay_for: Option<&str>,
        delay: Duration,
    ) -> Self {
        Self {
            inner,
            prepare_delay_for: prepare_delay_for.map(str::to_owned),
            resolve_delay_for: resolve_delay_for.map(str::to_owned),
            delay,
        }
    }
}

impl RecoveryJournalStore for FaultyJournal {
    fn prepare_entry<'a>(
        &'a self,
        entry: NewRecoveryEntry,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let inner = Arc::clone(&self.inner);
        let delay = (self.prepare_delay_for.as_deref() == Some(entry.operation_id.as_str()))
            .then_some(self.delay);
        Box::pin(async move {
            inner.prepare_entry(entry).await?;
            if let Some(delay) = delay {
                tokio::time::sleep(delay).await;
            }
            Ok(())
        })
    }

    fn mark_process_assigned<'a>(
        &'a self,
        operation_id: String,
        pid: u32,
        created_at: Option<String>,
        session_id: Option<u32>,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            inner
                .mark_process_assigned(operation_id, pid, created_at, session_id)
                .await
        })
    }

    fn mark_resume_authorized<'a>(
        &'a self,
        operation_id: String,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move { inner.mark_resume_authorized(operation_id).await })
    }

    fn record_terminal_outcome<'a>(
        &'a self,
        operation_id: String,
        outcome: OperationOutcome,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move { inner.record_terminal_outcome(operation_id, outcome).await })
    }

    fn confirm_process_state<'a>(
        &'a self,
        operation_id: String,
        confirmation: ProcessConfirmation,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            inner
                .confirm_process_state(operation_id, confirmation)
                .await
        })
    }

    fn block_recovery_entry<'a>(
        &'a self,
        operation_id: String,
        requirements: Vec<RecoveryRequirement>,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move { inner.block_recovery_entry(operation_id, requirements).await })
    }

    fn verify_and_resolve_recovery_entry<'a>(
        &'a self,
        operation_id: String,
        resolution: RecoveryResolution,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let inner = Arc::clone(&self.inner);
        let delay = (self.resolve_delay_for.as_deref() == Some(operation_id.as_str()))
            .then_some(self.delay);
        Box::pin(async move {
            inner
                .verify_and_resolve_recovery_entry(operation_id, resolution)
                .await?;
            if let Some(delay) = delay {
                tokio::time::sleep(delay).await;
            }
            Ok(())
        })
    }

    fn verify_and_resolve_manual_launch_failure_recovery_entry<'a>(
        &'a self,
        operation_id: String,
        resolution: RecoveryResolution,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            inner
                .verify_and_resolve_manual_launch_failure_recovery_entry(operation_id, resolution)
                .await
        })
    }

    fn acknowledge_entry<'a>(
        &'a self,
        operation_id: String,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move { inner.acknowledge_entry(operation_id).await })
    }

    fn load_unresolved<'a>(
        &'a self,
    ) -> BoxFuture<'a, Result<Vec<RecoveryJournalEntry>, RecoveryStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move { inner.load_unresolved().await })
    }

    fn load_entry<'a>(
        &'a self,
        operation_id: String,
    ) -> BoxFuture<'a, Result<Option<RecoveryJournalEntry>, RecoveryStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move { inner.load_entry(operation_id).await })
    }
}

fn custom_service(
    journal: Arc<dyn RecoveryJournalStore>,
    entries: Vec<RecoveryJournalEntry>,
    timeout: Duration,
) -> LocalWriteService {
    let recovery = Arc::new(RecoveryService::with_prepare_timeout(
        Some(Arc::clone(&journal)),
        entries,
        timeout,
    ));
    let launcher = DurableLauncher::new(journal, new_windows_job_launcher());
    LocalWriteService::new(Arc::new(CliLocalWriteAdapter::new()), recovery, launcher)
}

#[tokio::test]
async fn stage_unstage_commit_real_git_round_trip_and_journal_resolution() {
    let repo = init_repo();
    let (_placeholder, service, db) = service().await;
    fs::write(repo.path().join("tracked.txt"), b"new line\n").expect("modify");

    let stage_preflight = service
        .preflight(
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect("stage preflight");
    assert_eq!(
        stage_preflight.admission_state,
        RepositoryAdmissionState::Open
    );
    let stage = service
        .execute(
            "op-stage-1",
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            &stage_preflight.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect("stage execute");
    assert_eq!(stage.outcome, LocalWriteOutcome::Succeeded);
    assert!(git(repo.path(), &["diff", "--cached", "--name-only"]).contains("tracked.txt"));
    assert!(db
        .load_unresolved_recovery_entries()
        .await
        .expect("load")
        .is_empty());

    let unstage_preflight = service
        .preflight(
            LocalWriteKind::Unstage,
            repo.path(),
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect("unstage preflight");
    let unstage = service
        .execute(
            "op-unstage-1",
            LocalWriteKind::Unstage,
            repo.path(),
            &["tracked.txt".to_owned()],
            &unstage_preflight.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect("unstage execute");
    assert_eq!(unstage.outcome, LocalWriteOutcome::Succeeded);
    assert_eq!(
        fs::read_to_string(repo.path().join("tracked.txt")).expect("read"),
        "new line\n"
    );
    assert!(git(repo.path(), &["diff", "--cached", "--name-only"])
        .trim()
        .is_empty());

    let stage_preflight2 = service
        .preflight(
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect("stage preflight 2");
    service
        .execute(
            "op-stage-2",
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            &stage_preflight2.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect("stage 2");

    let commit_preflight = service
        .preflight(
            LocalWriteKind::Commit,
            repo.path(),
            &[],
            Some("test commit"),
        )
        .await
        .expect("commit preflight");
    let commit = service
        .execute(
            "op-commit-1",
            LocalWriteKind::Commit,
            repo.path(),
            &[],
            &commit_preflight.snapshot_hash,
            Some("test commit"),
            CancellationToken::new(),
        )
        .await
        .expect("commit execute");
    assert_eq!(commit.outcome, LocalWriteOutcome::Succeeded);
    assert!(commit.commit_oid.is_some());
    assert!(git(repo.path(), &["log", "-1", "--pretty=%s"]).trim() == "test commit");
    assert!(git(repo.path(), &["status", "--porcelain"])
        .trim()
        .is_empty());
    assert!(db
        .load_unresolved_recovery_entries()
        .await
        .expect("load")
        .is_empty());
    db.shutdown().await.expect("db shutdown");
}

#[tokio::test]
async fn stale_snapshot_and_unborn_unstage_fail_closed_without_journal_entry() {
    let repo = init_repo();
    let (_placeholder, service, db) = service().await;
    fs::write(repo.path().join("tracked.txt"), b"one\n").expect("modify");
    let preflight = service
        .preflight(
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect("preflight");
    fs::write(repo.path().join("tracked.txt"), b"two\n").expect("modify again");
    let error = service
        .execute(
            "op-stale",
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            &preflight.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect_err("stale snapshot rejected");
    assert_eq!(error.code(), "WRITE_SNAPSHOT_STALE");
    assert!(db
        .load_unresolved_recovery_entries()
        .await
        .expect("load")
        .is_empty());

    let unborn = tempdir().expect("unborn");
    git(unborn.path(), &["init", "--quiet"]);
    fs::write(unborn.path().join("new.txt"), b"data\n").expect("write");
    git(unborn.path(), &["add", "--", "new.txt"]);
    let error = service
        .preflight(
            LocalWriteKind::Unstage,
            unborn.path(),
            &["new.txt".to_owned()],
            None,
        )
        .await
        .expect_err("unborn unstage rejected");
    assert_eq!(error.code(), "UNBORN_HEAD_UNSTAGE_UNSUPPORTED");
    db.shutdown().await.expect("db shutdown");
}

#[tokio::test]
async fn explicit_untracked_stage_is_allowed_and_worktree_is_preserved() {
    let repo = init_repo();
    let (_placeholder, service, db) = service().await;
    fs::write(repo.path().join("new file.txt"), b"content\n").expect("write");
    let preflight = service
        .preflight(
            LocalWriteKind::Stage,
            repo.path(),
            &["new file.txt".to_owned()],
            None,
        )
        .await
        .expect("preflight");
    let result = service
        .execute(
            "op-untracked",
            LocalWriteKind::Stage,
            repo.path(),
            &["new file.txt".to_owned()],
            &preflight.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect("execute");
    assert_eq!(result.outcome, LocalWriteOutcome::Succeeded);
    assert_eq!(
        fs::read_to_string(repo.path().join("new file.txt")).expect("read"),
        "content\n"
    );
    assert!(git(repo.path(), &["ls-files", "--", "new file.txt"]).contains("new file.txt"));
    db.shutdown().await.expect("db shutdown");
}

#[tokio::test]
async fn lock_artifact_blocks_preflight_and_is_not_removed() {
    let repo = init_repo();
    let (_placeholder, service, db) = service().await;
    fs::write(repo.path().join("tracked.txt"), b"changed\n").expect("modify");
    let lock = repo.path().join(".git").join("index.lock");
    fs::write(&lock, b"lock").expect("write lock");
    let error = service
        .preflight(
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect_err("lock blocks preflight");
    assert_eq!(error.code(), "REPOSITORY_LOCKED");
    assert!(lock.exists());
    db.shutdown().await.expect("db shutdown");
}

#[tokio::test]
async fn cancelled_before_launch_releases_reservation_without_journal_or_git_mutation() {
    let repo = init_repo();
    let (_placeholder, service, db) = service().await;
    fs::write(repo.path().join("tracked.txt"), b"changed\n").expect("modify");
    let preflight = service
        .preflight(
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect("preflight");
    let token = CancellationToken::new();
    token.cancel();
    let result = service
        .execute(
            "op-cancelled",
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            &preflight.snapshot_hash,
            None,
            token,
        )
        .await
        .expect("cancelled pre-launch");
    assert_eq!(result.outcome, LocalWriteOutcome::Cancelled);
    assert!(git(repo.path(), &["diff", "--cached", "--name-only"])
        .trim()
        .is_empty());
    assert!(db
        .load_unresolved_recovery_entries()
        .await
        .expect("load")
        .is_empty());
    let resolved = service.resolve_repository(repo.path()).expect("resolve");
    assert_eq!(
        service.repository_admission_state(&resolved.keys.repository_key),
        RepositoryAdmissionState::Open
    );
    db.shutdown().await.expect("db shutdown");
}

#[tokio::test]
async fn root_commit_verifies_empty_parent_set() {
    let repo = tempdir().expect("tempdir");
    git(repo.path(), &["init", "--quiet"]);
    git(repo.path(), &["config", "core.autocrlf", "false"]);
    git(repo.path(), &["config", "user.name", "ezgitgui test"]);
    git(
        repo.path(),
        &["config", "user.email", "test@example.invalid"],
    );
    fs::write(repo.path().join("root.txt"), b"root\n").expect("write");
    git(repo.path(), &["add", "--", "root.txt"]);
    let (_placeholder, service, db) = service().await;
    let preflight = service
        .preflight(
            LocalWriteKind::Commit,
            repo.path(),
            &[],
            Some("root commit"),
        )
        .await
        .expect("root preflight");
    let result = service
        .execute(
            "op-root",
            LocalWriteKind::Commit,
            repo.path(),
            &[],
            &preflight.snapshot_hash,
            Some("root commit"),
            CancellationToken::new(),
        )
        .await
        .expect("root execute");
    assert_eq!(result.outcome, LocalWriteOutcome::Succeeded);
    assert!(result.commit_oid.is_some());
    assert_eq!(
        git(repo.path(), &["rev-list", "--count", "HEAD"]).trim(),
        "1"
    );
    assert!(db
        .load_unresolved_recovery_entries()
        .await
        .expect("load")
        .is_empty());
    db.shutdown().await.expect("db shutdown");
}

#[tokio::test]
async fn post_commit_nonzero_exit_still_succeeds_when_commit_facts_match() {
    let repo = init_repo();
    let (_placeholder, service, db) = service().await;
    let hook = repo.path().join(".git").join("hooks").join("post-commit");
    fs::write(&hook, b"#!/bin/sh\nexit 1\n").expect("write hook");
    fs::write(repo.path().join("tracked.txt"), b"changed\n").expect("modify");
    let preflight = service
        .preflight(
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect("stage preflight");
    service
        .execute(
            "op-stage-hook",
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            &preflight.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect("stage");
    let commit_preflight = service
        .preflight(
            LocalWriteKind::Commit,
            repo.path(),
            &[],
            Some("post hook failure"),
        )
        .await
        .expect("commit preflight");
    let result = service
        .execute(
            "op-commit-hook",
            LocalWriteKind::Commit,
            repo.path(),
            &[],
            &commit_preflight.snapshot_hash,
            Some("post hook failure"),
            CancellationToken::new(),
        )
        .await
        .expect("commit execute");
    assert_eq!(result.outcome, LocalWriteOutcome::Succeeded);
    assert!(result.commit_oid.is_some());
    assert!(db
        .load_unresolved_recovery_entries()
        .await
        .expect("load")
        .is_empty());
    db.shutdown().await.expect("db shutdown");
}

#[tokio::test]
async fn failing_pre_commit_hook_without_mutation_is_failed_and_resolved() {
    let repo = init_repo();
    let (_placeholder, service, db) = service().await;
    let hook = repo.path().join(".git").join("hooks").join("pre-commit");
    fs::write(&hook, b"#!/bin/sh\nexit 1\n").expect("write hook");
    fs::write(repo.path().join("tracked.txt"), b"changed\n").expect("modify");
    let stage_preflight = service
        .preflight(
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect("stage preflight");
    service
        .execute(
            "op-stage-fail-hook",
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            &stage_preflight.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect("stage");
    let head_before = git(repo.path(), &["rev-parse", "HEAD"]);
    let commit_preflight = service
        .preflight(
            LocalWriteKind::Commit,
            repo.path(),
            &[],
            Some("should abort"),
        )
        .await
        .expect("commit preflight");
    let result = service
        .execute(
            "op-commit-fail-hook",
            LocalWriteKind::Commit,
            repo.path(),
            &[],
            &commit_preflight.snapshot_hash,
            Some("should abort"),
            CancellationToken::new(),
        )
        .await
        .expect("commit execute");
    assert_eq!(result.outcome, LocalWriteOutcome::Failed);
    assert_eq!(git(repo.path(), &["rev-parse", "HEAD"]), head_before);
    assert!(git(repo.path(), &["diff", "--cached", "--name-only"]).contains("tracked.txt"));
    assert!(db
        .load_unresolved_recovery_entries()
        .await
        .expect("load")
        .is_empty());
    let resolved = service.resolve_repository(repo.path()).expect("resolve");
    assert_eq!(
        service.repository_admission_state(&resolved.keys.repository_key),
        RepositoryAdmissionState::Open
    );
    fs::write(
        repo.path().join("tracked.txt"),
        b"next after failed commit\n",
    )
    .expect("modify again");
    let next_preflight = service
        .preflight(
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect("next preflight");
    let next = service
        .execute(
            "op-stage-after-failed-commit",
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            &next_preflight.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect("confirmed failed operation releases admission");
    assert_eq!(next.outcome, LocalWriteOutcome::Succeeded);
    db.shutdown().await.expect("db shutdown");
}

#[tokio::test]
async fn pre_commit_hook_changing_index_blocks_as_unconfirmed() {
    let repo = init_repo();
    let (_placeholder, service, db) = service().await;
    let hook = repo.path().join(".git").join("hooks").join("pre-commit");
    fs::write(
        &hook,
        b"#!/bin/sh\necho injected > hook.txt\ngit add hook.txt\nexit 0\n",
    )
    .expect("write hook");
    fs::write(repo.path().join("tracked.txt"), b"changed\n").expect("modify");
    let preflight = service
        .preflight(
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect("stage preflight");
    service
        .execute(
            "op-stage-precommit",
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            &preflight.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect("stage");
    let commit_preflight = service
        .preflight(
            LocalWriteKind::Commit,
            repo.path(),
            &[],
            Some("hook mutates index"),
        )
        .await
        .expect("commit preflight");
    let result = service
        .execute(
            "op-commit-precommit",
            LocalWriteKind::Commit,
            repo.path(),
            &[],
            &commit_preflight.snapshot_hash,
            Some("hook mutates index"),
            CancellationToken::new(),
        )
        .await
        .expect("commit execute");
    assert_eq!(result.outcome, LocalWriteOutcome::Unconfirmed);
    assert!(result.recovery_required);
    let unresolved = db.load_unresolved_recovery_entries().await.expect("load");
    assert_eq!(unresolved.len(), 1);
    assert_eq!(
        unresolved[0].recovery_state,
        crate::domain::recovery::RecoveryState::Blocked
    );
    let state = service.repository_admission_state(
        &service
            .resolve_repository(repo.path())
            .expect("resolve")
            .keys
            .repository_key,
    );
    assert!(!matches!(state, RepositoryAdmissionState::Open));
    db.shutdown().await.expect("db shutdown");
}

#[tokio::test]
async fn lost_resolution_ack_reconciles_and_allows_next_write_without_replay() {
    let repo = init_repo();
    let (_db_root, db) = open_test_database().await;
    let real_journal: Arc<dyn RecoveryJournalStore> = Arc::new(db.clone());
    let faulty_journal: Arc<dyn RecoveryJournalStore> = Arc::new(FaultyJournal::new(
        Arc::clone(&real_journal),
        None,
        Some("op-commit-lost"),
        Duration::from_secs(2),
    ));
    let entries = db
        .load_unresolved_recovery_entries()
        .await
        .expect("load entries");
    let service = custom_service(faulty_journal, entries, Duration::from_millis(700));

    fs::write(repo.path().join("tracked.txt"), b"commit via lost ack\n").expect("modify");
    let stage_preflight = service
        .preflight(
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect("stage preflight");
    let staged = service
        .execute(
            "op-stage-before-lost-ack",
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            &stage_preflight.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect("stage execute");
    assert_eq!(staged.outcome, LocalWriteOutcome::Succeeded);

    let commit_preflight = service
        .preflight(
            LocalWriteKind::Commit,
            repo.path(),
            &[],
            Some("lost resolution ack"),
        )
        .await
        .expect("commit preflight");
    let error = service
        .execute(
            "op-commit-lost",
            LocalWriteKind::Commit,
            repo.path(),
            &[],
            &commit_preflight.snapshot_hash,
            Some("lost resolution ack"),
            CancellationToken::new(),
        )
        .await
        .expect_err("lost resolution ACK is not reported as success");
    assert_eq!(error.code(), "REPOSITORY_ADMISSION_UNCERTAIN");
    assert!(db
        .load_unresolved_recovery_entries()
        .await
        .expect("load")
        .is_empty());
    assert_eq!(
        git(repo.path(), &["rev-list", "--count", "HEAD"]).trim(),
        "2",
        "lost ACK must not replay commit"
    );
    let resolved = service.resolve_repository(repo.path()).expect("resolve");
    assert_eq!(
        service.repository_admission_state(&resolved.keys.repository_key),
        RepositoryAdmissionState::Open,
        "authoritative resolved journal must clear uncertain admission"
    );

    fs::write(
        repo.path().join("tracked.txt"),
        b"next write after lost ack\n",
    )
    .expect("modify again");
    let next_preflight = service
        .preflight(
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect("next preflight");
    let next = service
        .execute(
            "op-stage-after-lost-ack",
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            &next_preflight.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect("next write after reconciliation");
    assert_eq!(next.outcome, LocalWriteOutcome::Succeeded);
    assert_eq!(
        git(repo.path(), &["rev-list", "--count", "HEAD"]).trim(),
        "2",
        "next operation must not duplicate the prior commit"
    );
    db.shutdown().await.expect("db shutdown");
}

#[tokio::test]
async fn lost_prepare_ack_blocks_next_write_and_restart_but_not_independent_repository() {
    let repo_a = init_repo();
    let repo_b = init_repo();
    let (_db_root, db) = open_test_database().await;
    let real_journal: Arc<dyn RecoveryJournalStore> = Arc::new(db.clone());
    let faulty_journal: Arc<dyn RecoveryJournalStore> = Arc::new(FaultyJournal::new(
        Arc::clone(&real_journal),
        Some("op-stage-lost-prepare"),
        None,
        Duration::from_secs(2),
    ));
    let service = custom_service(faulty_journal, Vec::new(), Duration::from_millis(700));

    fs::write(repo_a.path().join("tracked.txt"), b"lost prepare\n").expect("modify");
    let preflight_a = service
        .preflight(
            LocalWriteKind::Stage,
            repo_a.path(),
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect("preflight");
    let error = service
        .execute(
            "op-stage-lost-prepare",
            LocalWriteKind::Stage,
            repo_a.path(),
            &["tracked.txt".to_owned()],
            &preflight_a.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect_err("lost prepare ACK must fail closed");
    assert_eq!(error.code(), "REPOSITORY_ADMISSION_UNCERTAIN");
    let unresolved = db.load_unresolved_recovery_entries().await.expect("load");
    assert_eq!(unresolved.len(), 1);
    assert_eq!(unresolved[0].phase, RecoveryPhase::Prepared);
    assert_eq!(unresolved[0].process_state, ProcessState::NotCreated);
    assert!(unresolved[0].process_pid.is_none());
    assert!(git(repo_a.path(), &["diff", "--cached", "--name-only"])
        .trim()
        .is_empty());

    let blocked = service
        .execute(
            "op-stage-after-lost-prepare",
            LocalWriteKind::Stage,
            repo_a.path(),
            &["tracked.txt".to_owned()],
            &preflight_a.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect_err("unresolved durable entry blocks next write");
    assert_eq!(blocked.code(), "REPOSITORY_RECOVERY_BLOCKED");
    let resolved_a = service.resolve_repository(repo_a.path()).expect("resolve");
    assert!(matches!(
        service.repository_admission_state(&resolved_a.keys.repository_key),
        RepositoryAdmissionState::BlockedByUnconfirmed { .. }
    ));
    assert!(git(repo_a.path(), &["diff", "--cached", "--name-only"])
        .trim()
        .is_empty());

    fs::write(repo_b.path().join("tracked.txt"), b"independent\n").expect("modify b");
    let preflight_b = service
        .preflight(
            LocalWriteKind::Stage,
            repo_b.path(),
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect("preflight b");
    let result_b = service
        .execute(
            "op-stage-independent-repo",
            LocalWriteKind::Stage,
            repo_b.path(),
            &["tracked.txt".to_owned()],
            &preflight_b.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect("independent repository remains writable");
    assert_eq!(result_b.outcome, LocalWriteOutcome::Succeeded);
    assert!(git(repo_b.path(), &["diff", "--cached", "--name-only"]).contains("tracked.txt"));

    let entries = db
        .load_unresolved_recovery_entries()
        .await
        .expect("reload for restart");
    let restarted = custom_service(real_journal, entries, Duration::from_millis(700));
    let blocked_after_restart = restarted
        .execute(
            "op-stage-after-restart",
            LocalWriteKind::Stage,
            repo_a.path(),
            &["tracked.txt".to_owned()],
            &preflight_a.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect_err("restart must not clear unresolved block");
    assert_eq!(blocked_after_restart.code(), "REPOSITORY_RECOVERY_BLOCKED");
    db.shutdown().await.expect("db shutdown");
}

#[tokio::test]
async fn staged_rename_unstage_restores_index_without_touching_worktree() {
    let repo = init_repo();
    fs::write(repo.path().join("old name.txt"), b"rename content\n").expect("write");
    git(repo.path(), &["add", "--", "old name.txt"]);
    git(repo.path(), &["commit", "--quiet", "-m", "second"]);
    git(repo.path(), &["mv", "--", "old name.txt", "new name.txt"]);
    let (_placeholder, service, db) = service().await;
    let preflight = service
        .preflight(
            LocalWriteKind::Unstage,
            repo.path(),
            &["old name.txt".to_owned(), "new name.txt".to_owned()],
            None,
        )
        .await
        .expect("rename unstage preflight");
    let result = service
        .execute(
            "op-unstage-rename",
            LocalWriteKind::Unstage,
            repo.path(),
            &["old name.txt".to_owned(), "new name.txt".to_owned()],
            &preflight.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect("rename unstage execute");
    assert_eq!(result.outcome, LocalWriteOutcome::Succeeded);
    assert!(git(repo.path(), &["ls-files", "--", "old name.txt"]).contains("old name.txt"));
    assert!(!git(repo.path(), &["ls-files", "--", "new name.txt"]).contains("new name.txt"));
    assert!(!repo.path().join("old name.txt").exists());
    assert_eq!(
        fs::read_to_string(repo.path().join("new name.txt")).expect("read"),
        "rename content\n"
    );
    db.shutdown().await.expect("db shutdown");
}

#[tokio::test]
async fn common_git_directory_blocks_linked_worktree_but_independent_repo_proceeds() {
    let parent = tempdir().expect("parent");
    let main_path = parent.path().join("main");
    fs::create_dir_all(&main_path).expect("main dir");
    init_repo_at(&main_path);
    let linked_path = parent.path().join("linked");
    git(
        &main_path,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "linked-branch",
            linked_path.to_str().expect("path"),
        ],
    );
    let other_repo = init_repo();
    let (_placeholder, service, db) = service().await;
    let main = service
        .resolve_repository(&main_path)
        .expect("main resolve");
    let linked = service
        .resolve_repository(&linked_path)
        .expect("linked resolve");
    assert_eq!(main.keys.repository_key, linked.keys.repository_key);
    assert_ne!(main.keys.worktree_key, linked.keys.worktree_key);

    let held = service
        .recovery
        .reserve_for_preflight(&main.keys.repository_key, "held-main")
        .expect("hold main");
    fs::write(linked_path.join("tracked.txt"), b"linked change\n").expect("write linked");
    let linked_preflight = service
        .preflight(
            LocalWriteKind::Stage,
            &linked_path,
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect("linked preflight");
    let busy = service
        .execute(
            "op-linked",
            LocalWriteKind::Stage,
            &linked_path,
            &["tracked.txt".to_owned()],
            &linked_preflight.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect_err("linked worktree must share common-dir admission");
    assert_eq!(busy.code(), "REPOSITORY_WRITE_IN_PROGRESS");
    service
        .recovery
        .abort_pre_journal(&held)
        .expect("abort main reservation");

    fs::write(other_repo.path().join("tracked.txt"), b"other change\n").expect("write other");
    let other_preflight = service
        .preflight(
            LocalWriteKind::Stage,
            other_repo.path(),
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect("other preflight");
    let other = service
        .execute(
            "op-other-repo",
            LocalWriteKind::Stage,
            other_repo.path(),
            &["tracked.txt".to_owned()],
            &other_preflight.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect("independent repository write succeeds");
    assert_eq!(other.outcome, LocalWriteOutcome::Succeeded);
    db.shutdown().await.expect("db shutdown");
}

#[tokio::test]
async fn concurrent_write_is_rejected_and_durable_unresolved_state_blocks_new_reservation() {
    let repo = init_repo();
    let (_placeholder, service, db) = service().await;
    fs::write(repo.path().join("tracked.txt"), b"changed\n").expect("modify");
    let resolved = service.resolve_repository(repo.path()).expect("resolve");
    let held = service
        .recovery
        .reserve_for_preflight(&resolved.keys.repository_key, "held")
        .expect("hold reservation");
    let preflight = service
        .preflight(
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            None,
        )
        .await
        .expect("preflight");
    let busy = service
        .execute(
            "op-second",
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            &preflight.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect_err("concurrent write rejected");
    assert_eq!(busy.code(), "REPOSITORY_WRITE_IN_PROGRESS");
    service
        .recovery
        .abort_pre_journal(&held)
        .expect("abort pre-journal reservation");

    let entry = crate::domain::recovery::NewRecoveryEntry {
        operation_id: "unresolved-existing".to_owned(),
        repository_key: resolved.keys.repository_key.clone(),
        kind: crate::domain::recovery::OperationRecoveryKind::Stage,
        job_name: "EasyGitJob-existing".to_owned(),
        baseline: crate::domain::recovery::RecoveryBaseline {
            snapshot_hash: "snapshot".to_owned(),
            ..crate::domain::recovery::RecoveryBaseline::default()
        },
        payload: crate::domain::recovery::RecoveryPayload {
            worktree_key: Some(resolved.keys.worktree_key.clone()),
            paths: vec!["tracked.txt".to_owned()],
            ..crate::domain::recovery::RecoveryPayload::default()
        },
    };
    db.prepare_recovery_entry(entry)
        .await
        .expect("prepare unresolved");
    let blocked = service
        .execute(
            "op-after-unresolved",
            LocalWriteKind::Stage,
            repo.path(),
            &["tracked.txt".to_owned()],
            &preflight.snapshot_hash,
            None,
            CancellationToken::new(),
        )
        .await
        .expect_err("durable unresolved entry blocks write");
    assert_eq!(blocked.code(), "REPOSITORY_RECOVERY_BLOCKED");
    db.shutdown().await.expect("db shutdown");
}
