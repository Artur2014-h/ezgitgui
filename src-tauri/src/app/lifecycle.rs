use std::path::Path;
use std::sync::Arc;

use tauri::RunEvent;

use crate::app::operation_events::TauriOperationEventSink;
use crate::app::state::AppState;
use crate::application::app_info::AppInfo;
use crate::application::changes::ChangesService;
use crate::application::diagnostics::sanitize_message;
use crate::application::durable_launch::DurableLauncher;
use crate::application::git_ports::GitChangesPort;
use crate::application::history::HistoryService;
use crate::application::local_write::LocalWriteService;
use crate::application::manual_recovery::ManualRecoveryService;
use crate::application::operations::{OperationRegistry, OperationShutdownReport};
use crate::application::recovery::{
    run_startup_local_inspection, LocalJobInspector, RecoveryJournalStore, RecoveryService,
    RecoveryStartupError, StartupInspectionLimits, StartupInspectionReport,
};
use crate::application::settings::SettingsService;
use crate::infrastructure::database::SqliteSettingsRepository;
use crate::infrastructure::database::{self, Database, ShutdownReport, StartupError};
use crate::infrastructure::database::{CleanupErrors, DbError};
use crate::infrastructure::filesystem::paths::AppPaths;
use crate::infrastructure::git::{
    new_windows_job_launcher, CliGitChangesAdapter, CliGitHistoryAdapter, CliLocalWriteAdapter,
    WindowsLocalJobInspector,
};

fn report_early_failure(
    logs_dir: Option<&Path>,
    code: &'static str,
    message: &str,
    cleanup: &[String],
) {
    let safe_message = sanitize_message(message);
    let safe_cleanup: Vec<String> = cleanup.iter().map(|item| sanitize_message(item)).collect();
    let _ =
        crate::logging::early::report_startup_failure(logs_dir, code, &safe_message, &safe_cleanup);
}

pub fn run_inner() -> u8 {
    let paths = match AppPaths::resolve() {
        Ok(paths) => paths,
        Err(error) => {
            report_early_failure(None, "STARTUP_PATHS_FAILED", &error.to_string(), &[]);
            return 1;
        }
    };
    if let Err(error) = paths.ensure_runtime_dirs() {
        report_early_failure(
            Some(paths.logs_dir()),
            "STARTUP_RUNTIME_DIRS_FAILED",
            &error.to_string(),
            &[],
        );
        return 1;
    }

    let logging = crate::logging::init(paths.logs_dir());
    if let Some(error) = logging.file_sink_error.as_deref() {
        report_early_failure(Some(paths.logs_dir()), "STARTUP_LOGGING_FAILED", error, &[]);
    }
    let _logging_guard = logging.guard;
    tracing::info!(
        component = "app",
        operation = "startup",
        version = env!("CARGO_PKG_VERSION"),
        root = %paths.root().display(),
        "EasyGit starting"
    );

    // S1: SQLite startup happens before Tauri Builder/App creation.
    let database = match database::open(&paths) {
        Ok(database) => database,
        Err(error) => {
            log_startup_failure(&error, paths.logs_dir());
            return 1;
        }
    };
    let recovery = Arc::new(match initialize_recovery(&database, paths.logs_dir()) {
        Ok(recovery) => recovery,
        Err(()) => return 1,
    });
    let lifecycle_recovery = Arc::clone(&recovery);
    let lifecycle_db = database.clone();
    let repository = Arc::new(SqliteSettingsRepository::new(database.clone()));
    let settings = SettingsService::new(repository);
    let changes_port: Arc<dyn GitChangesPort> = Arc::new(CliGitChangesAdapter::new());
    let changes = ChangesService::new(changes_port);
    let history = HistoryService::new(Arc::new(CliGitHistoryAdapter::new()));
    let journal: Arc<dyn RecoveryJournalStore> = Arc::new(database);
    let write_launcher = DurableLauncher::new(Arc::clone(&journal), new_windows_job_launcher());
    let writes = Arc::new(LocalWriteService::new(
        Arc::new(CliLocalWriteAdapter::new()),
        Arc::clone(&recovery),
        write_launcher,
    ));
    let manual_recovery = Arc::new(ManualRecoveryService::new(
        Arc::clone(&recovery),
        Arc::clone(&journal),
        Arc::new(CliLocalWriteAdapter::new()),
    ));
    let operation_events = Arc::new(TauriOperationEventSink::new());
    let operations = Arc::new(OperationRegistry::new_with_writes(
        changes,
        writes,
        history,
        operation_events.clone(),
    ));
    let lifecycle_operations = Arc::clone(&operations);
    let app_state = AppState::new(
        AppInfo::current(
            paths.data_dir().display().to_string(),
            lifecycle_db.schema_version(),
        ),
        settings,
        crate::application::diagnostics::DiagnosticService::new(),
        operations,
        Arc::clone(&recovery),
        manual_recovery,
    );

    let setup_events = Arc::clone(&operation_events);
    tracing::debug!(
        component = "app",
        operation = "startup.recovery",
        unresolved_entries = app_state.recovery.unresolved_count(),
        "recovery admission state initialized"
    );
    let builder = tauri::Builder::default()
        .setup(move |app| {
            setup_events.attach(app.handle().clone());
            Ok(())
        })
        .manage(app_state)
        .invoke_handler(tauri::generate_handler![
            crate::commands::app_info::app_get_info,
            crate::commands::settings::settings_get,
            crate::commands::settings::settings_update,
            crate::commands::diagnostics::report_frontend_diagnostic,
            crate::commands::changes::git_start_status,
            crate::commands::changes::git_start_file_diff,
            crate::commands::changes::git_get_operation,
            crate::commands::changes::git_cancel_operation,
            crate::commands::history::git_start_history,
            crate::commands::history::git_start_commit_diff,
            crate::commands::local_write::git_preflight_write,
            crate::commands::local_write::git_get_repository_state,
            crate::commands::local_write::git_resolve_manual_recovery,
            crate::commands::local_write::git_start_stage,
            crate::commands::local_write::git_start_unstage,
            crate::commands::local_write::git_start_commit
        ]);

    let app = match builder.build(tauri::generate_context!()) {
        Ok(app) => app,
        Err(error) => {
            tracing::error!(
                component = "app",
                operation = "startup",
                error = %error,
                "failed to build Tauri application"
            );
            lifecycle_recovery.begin_closing();
            let operations_report = shutdown_operations(&lifecycle_operations);
            let operations_complete = log_operation_shutdown(&operations_report);
            report_early_failure(
                Some(paths.logs_dir()),
                "TAURI_BUILD_FAILED",
                &error.to_string(),
                &[],
            );
            if !operations_complete {
                let message = "EasyGit: database shutdown skipped because Git operations are still unconfirmed";
                tracing::error!(component = "app", operation = "shutdown", "{message}");
                crate::logging::diagnostics::critical(message);
            } else if let Err(shutdown_error) = shutdown_database(&lifecycle_db) {
                tracing::error!(
                    component = "app",
                    operation = "shutdown",
                    error = %shutdown_error,
                    "database shutdown failed after Tauri build failure"
                );
            }
            return 1;
        }
    };

    app.run(move |_app_handle, event| {
        if let RunEvent::Exit = event {
            tracing::info!(
                component = "app",
                operation = "exit",
                "application event loop exiting"
            );
        }
    });

    lifecycle_recovery.begin_closing();
    let operations_report = shutdown_operations(&lifecycle_operations);
    let operations_complete = log_operation_shutdown(&operations_report);
    if !operations_complete {
        let message =
            "EasyGit: database shutdown skipped because Git operations are still unconfirmed";
        tracing::error!(component = "app", operation = "shutdown", "{message}");
        crate::logging::diagnostics::critical(message);
        return 1;
    }

    match shutdown_database(&lifecycle_db) {
        Ok(report) => {
            log_shutdown_report(&report);
            if operations_complete {
                0
            } else {
                1
            }
        }
        Err(error) => {
            log_shutdown_error(&error);
            1
        }
    }
}

enum RecoveryInitializationError {
    JournalRead,
    InspectionPersistence,
}

impl RecoveryInitializationError {
    fn code(&self) -> &'static str {
        match self {
            Self::JournalRead => "STARTUP_RECOVERY_JOURNAL_FAILED",
            Self::InspectionPersistence => "STARTUP_RECOVERY_INSPECTION_FAILED",
        }
    }

    fn message(&self) -> &'static str {
        match self {
            Self::JournalRead => "The recovery journal could not be read safely.",
            Self::InspectionPersistence => {
                "Trusted startup process confirmation could not be persisted safely."
            }
        }
    }
}

fn initialize_recovery(database: &Database, logs_dir: &Path) -> Result<RecoveryService, ()> {
    let outcome = tauri::async_runtime::block_on(async {
        let entries = database
            .load_unresolved_recovery_entries()
            .await
            .map_err(|_| RecoveryInitializationError::JournalRead)?;
        let journal: Arc<dyn RecoveryJournalStore> = Arc::new(database.clone());
        let service = RecoveryService::with_journal(Arc::clone(&journal), entries.clone());
        let inspector = WindowsLocalJobInspector;
        let report = run_startup_local_inspection(
            journal,
            &entries,
            &inspector as &dyn LocalJobInspector,
            StartupInspectionLimits::default(),
        )
        .await
        .map_err(|error: RecoveryStartupError| {
            tracing::error!(
                component = "app",
                operation = "startup.recovery",
                error = %error,
                "startup local job inspection could not persist trusted confirmation"
            );
            RecoveryInitializationError::InspectionPersistence
        })?;
        let refreshed = database
            .load_unresolved_recovery_entries()
            .await
            .map_err(|_| RecoveryInitializationError::JournalRead)?;
        service.refresh_entries(refreshed);
        Ok::<(RecoveryService, StartupInspectionReport), RecoveryInitializationError>((
            service, report,
        ))
    });

    match outcome {
        Ok((service, report)) => {
            if service.unresolved_count() > 0 {
                tracing::warn!(
                    component = "app",
                    operation = "startup.recovery",
                    unresolved_entries = service.unresolved_count(),
                    inspected = report.considered,
                    confirmed = report.confirmed,
                    skipped = report.skipped,
                    inspection_errors = report.failed,
                    launch_failures_blocked = report.launch_failures_blocked,
                    "unresolved recovery journal entries restored; affected repositories remain blocked for write/remote operations"
                );
            }
            Ok(service)
        }
        Err(error) => {
            tracing::error!(
                component = "app",
                operation = "startup.recovery",
                error = error.message(),
                "failed to initialize recovery journal projection"
            );
            report_early_failure(Some(logs_dir), error.code(), error.message(), &[]);
            if let Err(shutdown_error) = shutdown_database(database) {
                tracing::error!(
                    component = "app",
                    operation = "shutdown",
                    error = %shutdown_error,
                    "database shutdown failed after recovery initialization failure"
                );
            }
            Err(())
        }
    }
}

fn shutdown_operations(registry: &Arc<OperationRegistry>) -> OperationShutdownReport {
    tauri::async_runtime::block_on(registry.shutdown())
}

fn log_operation_shutdown(report: &OperationShutdownReport) -> bool {
    tracing::info!(
        component = "app",
        operation = "shutdown.git",
        state = ?report.state(),
        active_at_start = report.active_at_start(),
        pending_operations = report.pending_operations(),
        cleanup_failures = report.cleanup_failures().len(),
        "git operation shutdown completed"
    );
    for failure in report.cleanup_failures() {
        tracing::warn!(
            component = "app",
            operation = "shutdown.git",
            cleanup_kind = ?failure.kind(),
            cleanup = %failure.reason(),
            "git operation shutdown cleanup diagnostic"
        );
    }
    if !report.is_complete() {
        tracing::error!(
            component = "app",
            operation = "shutdown.git",
            pending_operations = report.pending_operations(),
            "git operation shutdown is unconfirmed"
        );
        crate::logging::diagnostics::critical(&format!(
            "EasyGit: git operation shutdown unconfirmed ({} pending)",
            report.pending_operations()
        ));
    }
    report.is_complete()
}

fn shutdown_database(
    database: &Database,
) -> Result<ShutdownReport, crate::infrastructure::database::ShutdownError> {
    tauri::async_runtime::block_on(database.shutdown())
}

fn log_shutdown_report(report: &ShutdownReport) {
    tracing::info!(
        component = "app",
        operation = "shutdown",
        state = ?report.state,
        checkpoint = ?report.checkpoint,
        connection_close = ?report.connection_close,
        worker_join = ?report.worker_join,
        "database shutdown completed"
    );
}

fn log_shutdown_error(error: &crate::infrastructure::database::ShutdownError) {
    tracing::error!(
        component = "app",
        operation = "shutdown",
        kind = ?error.kind,
        state = ?error.report.state,
        error = %error,
        "database shutdown did not complete successfully"
    );
    crate::logging::diagnostics::critical(&format!("EasyGit: database shutdown failed: {error}"));
}

fn log_startup_failure(error: &StartupError, logs_dir: &Path) {
    let cleanup = startup_cleanup_entries(error);
    tracing::error!(
        component = "app",
        operation = "startup",
        error = %error.primary,
        "database startup failed"
    );
    for item in &cleanup {
        tracing::error!(
            component = "app",
            operation = "startup",
            cleanup = %item,
            "database startup cleanup diagnostic"
        );
    }
    report_early_failure(
        Some(logs_dir),
        "DB_STARTUP_FAILED",
        &error.primary.to_string(),
        &cleanup,
    );
}

fn startup_cleanup_entries(error: &StartupError) -> Vec<String> {
    let mut entries = Vec::new();
    append_cleanup_entries(&mut entries, &error.cleanup);
    if let DbError::BackupFailed {
        cleanup_failures, ..
    } = error.primary.as_ref()
    {
        for failure in cleanup_failures {
            entries.push(format!("backup cleanup: {failure}"));
        }
    }
    entries
}

fn append_cleanup_entries(entries: &mut Vec<String>, cleanup: &CleanupErrors) {
    if let Some(value) = cleanup.connection_close.as_deref() {
        entries.push(format!("connection_close: {value}"));
    }
    if let Some(value) = cleanup.worker_join.as_deref() {
        entries.push(format!("worker_join: {value}"));
    }
    if let Some(value) = cleanup.worker_panic.as_deref() {
        entries.push(format!("worker_panic: {value}"));
    }
    for value in &cleanup.other {
        entries.push(format!("other: {value}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::database::CleanupErrors;

    #[test]
    fn startup_cleanup_entries_include_other_and_backup_cleanup() {
        let error = StartupError {
            primary: Box::new(DbError::BackupFailed {
                message: "primary backup failure".to_owned(),
                cleanup_failures: vec!["temp remove failed".to_owned()],
            }),
            cleanup: CleanupErrors {
                connection_close: Some("close failed".to_owned()),
                worker_join: Some("join failed".to_owned()),
                worker_panic: Some("panic failure".to_owned()),
                other: vec!["other failure".to_owned()],
            },
        };
        let entries = startup_cleanup_entries(&error);
        assert!(entries.iter().any(|item| item.contains("close failed")));
        assert!(entries.iter().any(|item| item.contains("join failed")));
        assert!(entries.iter().any(|item| item.contains("panic failure")));
        assert!(entries.iter().any(|item| item.contains("other failure")));
        assert!(entries
            .iter()
            .any(|item| item.contains("temp remove failed")));
    }

    #[test]
    fn initialize_recovery_restores_repository_block_from_unresolved_entry() {
        use crate::domain::recovery::{
            NewRecoveryEntry, OperationRecoveryKind, RecoveryBaseline, RecoveryPayload,
        };
        let root = tempfile::tempdir().expect("tempdir");
        let db_path = root.path().join("data").join("easygit.db");
        let backups = root.path().join("backups");
        let logs = root.path().join("logs");
        std::fs::create_dir_all(&logs).expect("logs dir");
        let db = Database::open(
            &db_path,
            &backups,
            crate::infrastructure::database::MIGRATIONS,
            crate::infrastructure::database::StartupMode::FirstLaunch,
        )
        .expect("open");
        let entry = NewRecoveryEntry {
            operation_id: "1".to_owned(),
            repository_key: "repo".to_owned(),
            kind: OperationRecoveryKind::Commit,
            job_name: "EasyGitJob-test".to_owned(),
            baseline: RecoveryBaseline::default(),
            payload: RecoveryPayload::default(),
        };
        tauri::async_runtime::block_on(db.prepare_recovery_entry(entry)).expect("prepare");
        let coordinator = initialize_recovery(&db, &logs).expect("initialize recovery");
        assert!(coordinator.blocks_write_or_remote("repo"));
        assert_eq!(coordinator.unresolved_count(), 1);
        tauri::async_runtime::block_on(db.shutdown()).expect("shutdown");
    }

    #[test]
    fn initialize_recovery_preserves_trusted_launch_failure_block_without_auto_resolving() {
        use crate::domain::recovery::{
            ConfirmationMethod, ConfirmedProcessState, NewRecoveryEntry, OperationOutcome,
            OperationRecoveryKind, ProcessConfirmation, ProcessState, RecoveryBaseline,
            RecoveryJournalEntry, RecoveryPayload, RecoveryPhase, RecoveryRequirement,
            RecoveryState, LAUNCH_FAILURE_VERIFICATION_REQUIRED,
        };
        let root = tempfile::tempdir().expect("tempdir");
        let db_path = root.path().join("data").join("easygit.db");
        let backups = root.path().join("backups");
        let logs = root.path().join("logs");
        std::fs::create_dir_all(&logs).expect("logs dir");
        let db = Database::open(
            &db_path,
            &backups,
            crate::infrastructure::database::MIGRATIONS,
            crate::infrastructure::database::StartupMode::FirstLaunch,
        )
        .expect("open");
        let job_name = "EasyGitJob-launch-failure".to_owned();
        let entry = NewRecoveryEntry {
            operation_id: "1".to_owned(),
            repository_key: "repo".to_owned(),
            kind: OperationRecoveryKind::Stage,
            job_name: job_name.clone(),
            baseline: RecoveryBaseline::default(),
            payload: RecoveryPayload::default(),
        };
        tauri::async_runtime::block_on(db.prepare_recovery_entry(entry)).expect("prepare");
        let confirmation = ProcessConfirmation::confirmed_for_tests(
            ConfirmedProcessState::NotCreated,
            Some(job_name),
            None,
            None,
            None,
            None,
            ConfirmationMethod::NoProcessCreated,
            Vec::new(),
            100,
        )
        .expect("not-created confirmation");
        tauri::async_runtime::block_on(db.confirm_process_state("1", confirmation))
            .expect("confirm not created");
        tauri::async_runtime::block_on(db.record_terminal_outcome("1", OperationOutcome::Failed))
            .expect("record failed");
        tauri::async_runtime::block_on(db.block_recovery_entry(
            "1",
            vec![RecoveryRequirement::new(
                LAUNCH_FAILURE_VERIFICATION_REQUIRED,
                "Launch failed; recovery verification is required before resolution",
            )],
        ))
        .expect("block");
        let coordinator = initialize_recovery(&db, &logs).expect("initialize recovery");
        assert!(coordinator.blocks_write_or_remote("repo"));
        assert_eq!(coordinator.unresolved_count(), 1);
        let stored: Vec<RecoveryJournalEntry> =
            tauri::async_runtime::block_on(db.load_unresolved_recovery_entries()).expect("load");
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].phase, RecoveryPhase::OutcomeRecorded);
        assert_eq!(stored[0].process_state, ProcessState::NotCreated);
        assert_eq!(stored[0].outcome, Some(OperationOutcome::Failed));
        assert_eq!(stored[0].recovery_state, RecoveryState::Blocked);
        assert!(stored[0].process_confirmation.is_some());
        assert!(stored[0].recovery_verification.is_none());
        assert!(stored[0].resolved_at.is_none());
        tauri::async_runtime::block_on(db.shutdown()).expect("shutdown");
    }

    #[test]
    fn initialize_recovery_fails_closed_when_journal_is_unreadable() {
        let root = tempfile::tempdir().expect("tempdir");
        let db_path = root.path().join("data").join("easygit.db");
        let backups = root.path().join("backups");
        let logs = root.path().join("logs");
        std::fs::create_dir_all(&logs).expect("logs dir");
        let db = Database::open(
            &db_path,
            &backups,
            crate::infrastructure::database::MIGRATIONS,
            crate::infrastructure::database::StartupMode::FirstLaunch,
        )
        .expect("open");
        tauri::async_runtime::block_on(db.shutdown()).expect("shutdown");
        assert!(initialize_recovery(&db, &logs).is_err());
    }

    #[test]
    fn early_failure_messages_are_sanitized() {
        let safe = sanitize_message(
            "failed token: secret-token C:\\Users\\Alice\\private\\db.sqlite Authorization: Bearer abc123",
        );
        assert!(!safe.contains("secret-token"));
        assert!(!safe.contains("abc123"));
        assert!(!safe.contains("Alice"));
        let line = crate::logging::early::format_early_entry(
            "TEST",
            &safe,
            &[sanitize_message("cleanup Bearer xyz123")],
        );
        assert!(!line.contains("xyz123"));
        assert!(line.contains("[REDACTED]"));
        assert!(line.contains("[path]"));
    }
}
