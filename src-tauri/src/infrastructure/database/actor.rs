use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rusqlite::Connection;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant as TokioInstant;

use super::error::DbError;
use super::migrations::{self, Migration};
use super::startup::StartupMode;
use super::verify::{foreign_key_check, integrity_check, map_sqlite, quick_check};
use crate::domain::manual_recovery::validate_manual_launch_failure_resolution_for_entry;
use crate::domain::recovery::{
    ConfirmationMethod, ConfirmedProcessState, LocalRecoveryVerification, NewRecoveryEntry,
    OperationOutcome, OperationRecoveryKind, ProcessConfirmation, ProcessState, RecoveryBaseline,
    RecoveryClassification, RecoveryJournalEntry, RecoveryPayload, RecoveryPhase,
    RecoveryRequirement, RecoveryResolution, RecoveryState, LAUNCH_FAILURE_VERIFICATION_REQUIRED,
};
use crate::errors::codes;

const COMMAND_QUEUE_CAPACITY: usize = 256;
const CHANNEL_CAPACITY: usize = COMMAND_QUEUE_CAPACITY + 1;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const SHUTDOWN_ACK_TIMEOUT: Duration = Duration::from_secs(5);
const SHUTDOWN_OVERALL_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActorState {
    Open,
    Closing,
    Closed,
    Unconfirmed,
    ShutdownFailed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckpointOutcome {
    Completed,
    Incomplete {
        busy: i64,
        log: i64,
        checkpointed: i64,
    },
    Failed {
        message: String,
    },
    Pending,
    Unknown,
    NotAttempted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionCloseOutcome {
    Succeeded,
    Failed { message: String },
    Pending,
    Unknown,
    NotAttempted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerJoinOutcome {
    JoinedOk,
    Panicked { message: String },
    ObserverFailed { message: String },
    Pending,
    Unknown,
    NotAttempted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObserverStatus {
    Running,
    Completed,
    Panicked { message: String },
    Failed { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AckOutcome {
    Received,
    TimedOut,
    NotReceived,
    NotApplicable,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerShutdownData {
    pub checkpoint: CheckpointOutcome,
    pub connection_close: ConnectionCloseOutcome,
}

impl Default for WorkerShutdownData {
    fn default() -> Self {
        Self {
            checkpoint: CheckpointOutcome::NotAttempted,
            connection_close: ConnectionCloseOutcome::NotAttempted,
        }
    }
}

#[derive(Debug, Clone)]
pub struct WorkerExit {
    pub shutdown: Option<WorkerShutdownData>,
    pub worker_join: WorkerJoinOutcome,
    pub worker_panic: Option<String>,
    pub observer: ObserverStatus,
}

#[derive(Debug, Clone)]
pub struct ShutdownReport {
    pub state: ActorState,
    pub checkpoint: CheckpointOutcome,
    pub connection_close: ConnectionCloseOutcome,
    pub worker_join: WorkerJoinOutcome,
    pub worker_panic: Option<String>,
    pub observer: ObserverStatus,
    pub ack: AckOutcome,
    pub timed_out: bool,
    pub error: Option<String>,
    pub cleanup_errors: Vec<String>,
}

impl ShutdownReport {
    fn new_closing() -> Self {
        Self {
            state: ActorState::Closing,
            checkpoint: CheckpointOutcome::Pending,
            connection_close: ConnectionCloseOutcome::Pending,
            worker_join: WorkerJoinOutcome::Pending,
            worker_panic: None,
            observer: ObserverStatus::Running,
            ack: AckOutcome::Unknown,
            timed_out: false,
            error: None,
            cleanup_errors: Vec::new(),
        }
    }

    fn failed_terminal(state: ActorState, message: impl Into<String>) -> Self {
        let message = message.into();
        Self {
            state,
            checkpoint: CheckpointOutcome::Unknown,
            connection_close: ConnectionCloseOutcome::Unknown,
            worker_join: WorkerJoinOutcome::Unknown,
            worker_panic: None,
            observer: ObserverStatus::Failed {
                message: message.clone(),
            },
            ack: AckOutcome::Unknown,
            timed_out: false,
            error: Some(message),
            cleanup_errors: Vec::new(),
        }
    }

    pub fn is_success(&self) -> bool {
        self.state == ActorState::Closed
            && self.connection_close == ConnectionCloseOutcome::Succeeded
            && self.worker_join == WorkerJoinOutcome::JoinedOk
            && !matches!(
                self.observer,
                ObserverStatus::Panicked { .. } | ObserverStatus::Failed { .. }
            )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownErrorKind {
    Timeout,
    ConnectionCloseFailed,
    WorkerPanicked,
    ObserverFailed,
    WorkerUnavailable,
    ShutdownFailed,
}

#[derive(Debug, Clone)]
pub struct ShutdownError {
    pub kind: ShutdownErrorKind,
    pub report: Box<ShutdownReport>,
    pub message: String,
}

impl std::fmt::Display for ShutdownError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ShutdownError {}

#[derive(Debug, Clone, Default)]
pub struct CleanupErrors {
    pub connection_close: Option<String>,
    pub worker_join: Option<String>,
    pub worker_panic: Option<String>,
    pub other: Vec<String>,
}

#[derive(Debug)]
pub struct StartupError {
    pub primary: Box<DbError>,
    pub cleanup: CleanupErrors,
}

impl std::fmt::Display for StartupError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.primary)
    }
}

impl std::error::Error for StartupError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.primary.as_ref())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingRow {
    pub key: String,
    pub value_json: String,
    pub updated_at: i64,
}

enum DbCommand {
    LoadSettings {
        reply: oneshot::Sender<Result<Vec<SettingRow>, DbError>>,
    },
    UpsertSettings {
        entries: Vec<(String, String)>,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    LoadUnresolvedRecoveryEntries {
        reply: oneshot::Sender<Result<Vec<RecoveryJournalEntry>, DbError>>,
    },
    LoadRecoveryEntry {
        operation_id: String,
        reply: oneshot::Sender<Result<Option<RecoveryJournalEntry>, DbError>>,
    },
    PrepareRecoveryEntry {
        entry: Box<NewRecoveryEntry>,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    MarkProcessAssigned {
        operation_id: String,
        pid: u32,
        created_at: Option<String>,
        session_id: Option<u32>,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    MarkResumeAuthorized {
        operation_id: String,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    RecordTerminalOutcome {
        operation_id: String,
        outcome: OperationOutcome,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    ConfirmProcessState {
        operation_id: String,
        confirmation: Box<ProcessConfirmation>,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    BlockRecoveryEntry {
        operation_id: String,
        requirements: Vec<RecoveryRequirement>,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    VerifyAndResolveRecoveryEntry {
        operation_id: String,
        resolution: Box<RecoveryResolution>,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    VerifyAndResolveManualLaunchFailureRecoveryEntry {
        operation_id: String,
        resolution: Box<RecoveryResolution>,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    AcknowledgeRecoveryEntry {
        operation_id: String,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    Shutdown {
        ack: oneshot::Sender<WorkerShutdownData>,
    },
}

struct GateState {
    state: ActorState,
    ordinary_outstanding: usize,
    attempt: Option<Arc<ShutdownAttempt>>,
}

struct DbShared {
    gate: Mutex<GateState>,
    tx: mpsc::Sender<DbCommand>,
    schema_version: AtomicU32,
}

struct ShutdownAttempt {
    ack_deadline: Instant,
    join_deadline: Instant,
    report: Mutex<ShutdownReport>,
    changed: watch::Sender<ShutdownReport>,
}

impl ShutdownAttempt {
    fn new(started_at: Instant, ack_timeout: Duration, overall_timeout: Duration) -> Self {
        let report = ShutdownReport::new_closing();
        let (changed, _) = watch::channel(report.clone());
        Self {
            ack_deadline: started_at + ack_timeout,
            join_deadline: started_at + overall_timeout,
            report: Mutex::new(report),
            changed,
        }
    }

    fn current(&self) -> ShutdownReport {
        lock_unpoisoned(&self.report).clone()
    }

    fn subscribe(&self) -> watch::Receiver<ShutdownReport> {
        self.changed.subscribe()
    }

    fn update(&self, mutate: impl FnOnce(&mut ShutdownReport)) {
        let snapshot = {
            let mut report = lock_unpoisoned(&self.report);
            mutate(&mut report);
            report.clone()
        };
        let _ = self.changed.send_replace(snapshot);
    }

    fn update_ack(&self, ack: AckOutcome) {
        self.update(|report| {
            report.ack = ack;
        });
    }
}

#[derive(Debug)]
struct ConnectionSetupFailure {
    primary: DbError,
    connection_close: Option<String>,
}

struct WorkerThreadExit {
    shutdown: Option<WorkerShutdownData>,
}

/// Cloneable handle to the dedicated SQLite worker thread.
#[derive(Clone)]
pub struct Database {
    shared: Arc<DbShared>,
}

impl Database {
    pub fn open(
        db_path: &Path,
        backups_dir: &Path,
        migrations: &[Migration],
        mode: StartupMode,
    ) -> Result<Self, StartupError> {
        let (tx, rx) = mpsc::channel::<DbCommand>(CHANNEL_CAPACITY);
        let (startup_tx, startup_rx) =
            std::sync::mpsc::sync_channel::<Result<u32, ConnectionSetupFailure>>(1);
        let shared = Arc::new(DbShared {
            gate: Mutex::new(GateState {
                state: ActorState::Open,
                ordinary_outstanding: 0,
                attempt: None,
            }),
            tx,
            schema_version: AtomicU32::new(0),
        });

        let db_path_owned = db_path.to_path_buf();
        let backups_dir_owned = backups_dir.to_path_buf();
        let migrations_owned = migrations.to_vec();
        let worker_shared = Arc::clone(&shared);

        let handle = thread::Builder::new()
            .name("easygit-db".to_owned())
            .spawn(move || {
                actor_main(
                    &db_path_owned,
                    &backups_dir_owned,
                    &migrations_owned,
                    mode,
                    startup_tx,
                    rx,
                    worker_shared,
                )
            })
            .map_err(|error| StartupError {
                primary: Box::new(DbError::Init(format!(
                    "cannot spawn database worker: {error}"
                ))),
                cleanup: CleanupErrors::default(),
            })?;

        let schema_version = match startup_rx.recv() {
            Ok(Ok(version)) => version,
            Ok(Err(failure)) => {
                let join = join_startup_worker(handle);
                return Err(StartupError {
                    primary: Box::new(failure.primary),
                    cleanup: CleanupErrors {
                        connection_close: failure.connection_close,
                        worker_join: join.join_error,
                        worker_panic: join.worker_panic,
                        other: Vec::new(),
                    },
                });
            }
            Err(_) => {
                let join = join_startup_worker(handle);
                return Err(StartupError {
                    primary: Box::new(DbError::Init(
                        "database worker stopped before reporting readiness".to_owned(),
                    )),
                    cleanup: CleanupErrors {
                        connection_close: None,
                        worker_join: join.join_error,
                        worker_panic: join.worker_panic,
                        other: Vec::new(),
                    },
                });
            }
        };

        shared
            .schema_version
            .store(schema_version, Ordering::Release);

        let handle_slot = Arc::new(Mutex::new(Some(handle)));
        let observer_slot = Arc::clone(&handle_slot);
        let observer_shared = Arc::clone(&shared);
        let observer = thread::Builder::new()
            .name("easygit-db-observer".to_owned())
            .spawn(move || {
                let handle = lock_unpoisoned(&observer_slot).take();
                if let Some(handle) = handle {
                    observe_worker(observer_shared, handle);
                }
            });

        if let Err(error) = observer {
            let handle = lock_unpoisoned(&handle_slot).take();
            let (ack_tx, _ack_rx) = oneshot::channel();
            let _ = shared.tx.try_send(DbCommand::Shutdown { ack: ack_tx });
            let cleanup = match handle {
                Some(handle) => {
                    let join = join_startup_worker(handle);
                    CleanupErrors {
                        connection_close: join.shutdown.and_then(|data| {
                            match data.connection_close {
                                ConnectionCloseOutcome::Failed { message } => Some(message),
                                _ => None,
                            }
                        }),
                        worker_join: join.join_error,
                        worker_panic: join.worker_panic,
                        other: vec![format!("cannot spawn database worker observer: {error}")],
                    }
                }
                None => CleanupErrors {
                    other: vec![format!("cannot spawn database worker observer: {error}")],
                    ..CleanupErrors::default()
                },
            };
            return Err(StartupError {
                primary: Box::new(DbError::Init(
                    "cannot spawn database worker observer".to_owned(),
                )),
                cleanup,
            });
        }

        Ok(Self { shared })
    }

    pub fn schema_version(&self) -> u32 {
        self.shared.schema_version.load(Ordering::Acquire)
    }

    pub async fn load_settings(&self) -> Result<Vec<SettingRow>, DbError> {
        self.request(|reply| DbCommand::LoadSettings { reply })
            .await
    }

    pub async fn upsert_settings(&self, entries: Vec<(String, String)>) -> Result<(), DbError> {
        self.request(|reply| DbCommand::UpsertSettings { entries, reply })
            .await
    }

    pub async fn load_unresolved_recovery_entries(
        &self,
    ) -> Result<Vec<RecoveryJournalEntry>, DbError> {
        self.request(|reply| DbCommand::LoadUnresolvedRecoveryEntries { reply })
            .await
    }

    pub async fn load_recovery_entry(
        &self,
        operation_id: &str,
    ) -> Result<Option<RecoveryJournalEntry>, DbError> {
        self.request(|reply| DbCommand::LoadRecoveryEntry {
            operation_id: operation_id.to_owned(),
            reply,
        })
        .await
    }

    pub async fn prepare_recovery_entry(&self, entry: NewRecoveryEntry) -> Result<(), DbError> {
        self.request(|reply| DbCommand::PrepareRecoveryEntry {
            entry: Box::new(entry),
            reply,
        })
        .await
    }

    pub async fn mark_process_assigned(
        &self,
        operation_id: &str,
        pid: u32,
        created_at: Option<String>,
        session_id: Option<u32>,
    ) -> Result<(), DbError> {
        self.request(|reply| DbCommand::MarkProcessAssigned {
            operation_id: operation_id.to_owned(),
            pid,
            created_at,
            session_id,
            reply,
        })
        .await
    }

    pub async fn mark_resume_authorized(&self, operation_id: &str) -> Result<(), DbError> {
        self.request(|reply| DbCommand::MarkResumeAuthorized {
            operation_id: operation_id.to_owned(),
            reply,
        })
        .await
    }

    pub async fn record_terminal_outcome(
        &self,
        operation_id: &str,
        outcome: OperationOutcome,
    ) -> Result<(), DbError> {
        self.request(|reply| DbCommand::RecordTerminalOutcome {
            operation_id: operation_id.to_owned(),
            outcome,
            reply,
        })
        .await
    }

    pub async fn confirm_process_state(
        &self,
        operation_id: &str,
        confirmation: ProcessConfirmation,
    ) -> Result<(), DbError> {
        self.request(|reply| DbCommand::ConfirmProcessState {
            operation_id: operation_id.to_owned(),
            confirmation: Box::new(confirmation),
            reply,
        })
        .await
    }

    pub async fn block_recovery_entry(
        &self,
        operation_id: &str,
        requirements: Vec<RecoveryRequirement>,
    ) -> Result<(), DbError> {
        self.request(|reply| DbCommand::BlockRecoveryEntry {
            operation_id: operation_id.to_owned(),
            requirements,
            reply,
        })
        .await
    }

    pub async fn verify_and_resolve_recovery_entry(
        &self,
        operation_id: &str,
        resolution: RecoveryResolution,
    ) -> Result<(), DbError> {
        self.request(|reply| DbCommand::VerifyAndResolveRecoveryEntry {
            operation_id: operation_id.to_owned(),
            resolution: Box::new(resolution),
            reply,
        })
        .await
    }

    pub async fn verify_and_resolve_manual_launch_failure_recovery_entry(
        &self,
        operation_id: &str,
        resolution: RecoveryResolution,
    ) -> Result<(), DbError> {
        self.request(
            |reply| DbCommand::VerifyAndResolveManualLaunchFailureRecoveryEntry {
                operation_id: operation_id.to_owned(),
                resolution: Box::new(resolution),
                reply,
            },
        )
        .await
    }

    pub async fn acknowledge_recovery_entry(&self, operation_id: &str) -> Result<(), DbError> {
        self.request(|reply| DbCommand::AcknowledgeRecoveryEntry {
            operation_id: operation_id.to_owned(),
            reply,
        })
        .await
    }

    async fn request<T>(
        &self,
        make_command: impl FnOnce(oneshot::Sender<Result<T, DbError>>) -> DbCommand,
    ) -> Result<T, DbError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        let command = make_command(reply_tx);
        {
            let mut gate = lock_unpoisoned(&self.shared.gate);
            match gate.state {
                ActorState::Open => {}
                ActorState::Closing | ActorState::Unconfirmed => return Err(DbError::ShuttingDown),
                ActorState::Closed => return Err(DbError::Closed),
                ActorState::ShutdownFailed => return Err(DbError::ShutdownFailed),
            }
            if gate.ordinary_outstanding >= COMMAND_QUEUE_CAPACITY {
                return Err(DbError::QueueFull);
            }
            match self.shared.tx.try_send(command) {
                Ok(()) => {
                    gate.ordinary_outstanding += 1;
                }
                Err(mpsc::error::TrySendError::Full(_)) => return Err(DbError::QueueFull),
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    return Err(DbError::WorkerUnavailable)
                }
            }
        }

        match tokio::time::timeout(REQUEST_TIMEOUT, reply_rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(DbError::WorkerGone),
            Err(_) => Err(DbError::Timeout),
        }
    }

    /// Graceful shutdown with a single shared attempt per Actor.
    pub async fn shutdown(&self) -> Result<ShutdownReport, ShutdownError> {
        let attempt;
        let mut ack_rx = None;

        {
            let mut gate = lock_unpoisoned(&self.shared.gate);
            match gate.state {
                ActorState::Closed | ActorState::ShutdownFailed => {
                    if let Some(existing) = gate.attempt.clone() {
                        return result_from_report(existing.current());
                    }
                    let report = ShutdownReport::failed_terminal(
                        gate.state,
                        "database stopped without a shutdown report",
                    );
                    return result_from_report(report);
                }
                ActorState::Closing | ActorState::Unconfirmed => {
                    let Some(existing) = gate.attempt.clone() else {
                        let report = ShutdownReport::failed_terminal(
                            ActorState::ShutdownFailed,
                            "shutdown attempt is unavailable",
                        );
                        return result_from_report(report);
                    };
                    attempt = existing;
                }
                ActorState::Open => {
                    gate.state = ActorState::Closing;
                    let new_attempt = Arc::new(ShutdownAttempt::new(
                        Instant::now(),
                        SHUTDOWN_ACK_TIMEOUT,
                        SHUTDOWN_OVERALL_TIMEOUT,
                    ));
                    gate.attempt = Some(Arc::clone(&new_attempt));
                    let (ack_tx, rx) = oneshot::channel();
                    match self.shared.tx.try_send(DbCommand::Shutdown { ack: ack_tx }) {
                        Ok(()) => {
                            ack_rx = Some(rx);
                        }
                        Err(mpsc::error::TrySendError::Full(_)) => {
                            gate.state = ActorState::ShutdownFailed;
                            new_attempt.update(|report| {
                                report.state = ActorState::ShutdownFailed;
                                report.observer = ObserverStatus::Failed {
                                    message: "shutdown reservation unavailable".to_owned(),
                                };
                                report.error = Some("shutdown reservation unavailable".to_owned());
                            });
                        }
                        Err(mpsc::error::TrySendError::Closed(_)) => {
                            gate.state = ActorState::ShutdownFailed;
                            new_attempt.update(|report| {
                                report.state = ActorState::ShutdownFailed;
                                report.worker_join = WorkerJoinOutcome::Unknown;
                                report.error = Some("database worker is unavailable".to_owned());
                            });
                        }
                    }
                    attempt = new_attempt;
                }
            }
        }

        if let Some(rx) = ack_rx {
            let ack_attempt = Arc::clone(&attempt);
            tokio::spawn(async move {
                let deadline = TokioInstant::from_std(ack_attempt.ack_deadline);
                let outcome = match tokio::time::timeout_at(deadline, rx).await {
                    Ok(Ok(_)) => AckOutcome::Received,
                    Ok(Err(_)) => AckOutcome::NotReceived,
                    Err(_) => AckOutcome::TimedOut,
                };
                ack_attempt.update_ack(outcome);
            });
        }

        let current = attempt.current();
        if matches!(
            current.state,
            ActorState::Closed | ActorState::ShutdownFailed
        ) {
            return result_from_report(current);
        }

        let deadline = TokioInstant::from_std(attempt.join_deadline);
        let mut receiver = attempt.subscribe();
        let wait_result = tokio::time::timeout_at(deadline, async {
            loop {
                if matches!(
                    receiver.borrow().state,
                    ActorState::Closed | ActorState::ShutdownFailed
                ) {
                    break;
                }
                if receiver.changed().await.is_err() {
                    break;
                }
            }
        })
        .await;

        if wait_result.is_err() {
            mark_unconfirmed(&self.shared, &attempt);
        }

        result_from_report(attempt.current())
    }
}

fn result_from_report(report: ShutdownReport) -> Result<ShutdownReport, ShutdownError> {
    if report.is_success() {
        return Ok(report);
    }
    let kind = if report.timed_out {
        ShutdownErrorKind::Timeout
    } else if matches!(report.worker_join, WorkerJoinOutcome::Panicked { .. }) {
        ShutdownErrorKind::WorkerPanicked
    } else if matches!(
        report.observer,
        ObserverStatus::Panicked { .. } | ObserverStatus::Failed { .. }
    ) {
        ShutdownErrorKind::ObserverFailed
    } else if matches!(
        report.connection_close,
        ConnectionCloseOutcome::Failed { .. }
    ) {
        ShutdownErrorKind::ConnectionCloseFailed
    } else {
        ShutdownErrorKind::ShutdownFailed
    };
    let message = report
        .error
        .clone()
        .unwrap_or_else(|| "database shutdown did not complete successfully".to_owned());
    Err(ShutdownError {
        kind,
        report: Box::new(report),
        message,
    })
}

fn mark_unconfirmed(shared: &Arc<DbShared>, attempt: &Arc<ShutdownAttempt>) {
    let mut gate = lock_unpoisoned(&shared.gate);
    let is_current = gate
        .attempt
        .as_ref()
        .map(|current| Arc::ptr_eq(current, attempt))
        .unwrap_or(false);
    if !is_current || gate.state != ActorState::Closing {
        return;
    }
    gate.state = ActorState::Unconfirmed;
    attempt.update(|report| {
        if report.state == ActorState::Closing {
            report.state = ActorState::Unconfirmed;
            report.timed_out = true;
            report.error = Some("database shutdown deadline exceeded".to_owned());
        }
    });
}

fn observe_worker(shared: Arc<DbShared>, handle: JoinHandle<WorkerThreadExit>) {
    let result = catch_unwind(AssertUnwindSafe(|| handle.join()));
    let (exit, observer_failed) = match result {
        Ok(Ok(thread_exit)) => (
            WorkerExit {
                shutdown: thread_exit.shutdown,
                worker_join: WorkerJoinOutcome::JoinedOk,
                worker_panic: None,
                observer: ObserverStatus::Completed,
            },
            None,
        ),
        Ok(Err(payload)) => (
            WorkerExit {
                shutdown: None,
                worker_join: WorkerJoinOutcome::Panicked {
                    message: panic_message(payload.as_ref()),
                },
                worker_panic: Some(panic_message(payload.as_ref())),
                observer: ObserverStatus::Completed,
            },
            None,
        ),
        Err(_) => (
            WorkerExit {
                shutdown: None,
                worker_join: WorkerJoinOutcome::ObserverFailed {
                    message: "worker observer panicked".to_owned(),
                },
                worker_panic: None,
                observer: ObserverStatus::Panicked {
                    message: "worker observer panicked".to_owned(),
                },
            },
            Some("worker observer panicked"),
        ),
    };

    let record_result = catch_unwind(AssertUnwindSafe(|| {
        record_worker_exit(&shared, exit);
    }));
    if record_result.is_err() || observer_failed.is_some() {
        let fallback_exit = WorkerExit {
            shutdown: None,
            worker_join: WorkerJoinOutcome::ObserverFailed {
                message: "worker observer failed".to_owned(),
            },
            worker_panic: None,
            observer: ObserverStatus::Failed {
                message: "worker observer failed".to_owned(),
            },
        };
        let _ = catch_unwind(AssertUnwindSafe(|| {
            record_worker_exit(&shared, fallback_exit);
        }));
    }
}

fn record_worker_exit(shared: &Arc<DbShared>, exit: WorkerExit) {
    let mut gate = lock_unpoisoned(&shared.gate);
    let attempt = match gate.attempt.clone() {
        Some(attempt) => attempt,
        None => {
            let attempt = Arc::new(ShutdownAttempt::new(
                Instant::now(),
                SHUTDOWN_ACK_TIMEOUT,
                SHUTDOWN_OVERALL_TIMEOUT,
            ));
            gate.attempt = Some(Arc::clone(&attempt));
            attempt
        }
    };

    let worker_success = exit.worker_join == WorkerJoinOutcome::JoinedOk
        && exit
            .shutdown
            .as_ref()
            .map(|data| data.connection_close == ConnectionCloseOutcome::Succeeded)
            .unwrap_or(false);
    let next_state = match gate.state {
        ActorState::Closed => ActorState::Closed,
        ActorState::ShutdownFailed => ActorState::ShutdownFailed,
        ActorState::Open => ActorState::ShutdownFailed,
        ActorState::Closing | ActorState::Unconfirmed => {
            if worker_success {
                ActorState::Closed
            } else {
                ActorState::ShutdownFailed
            }
        }
    };
    gate.state = next_state;

    attempt.update(|report| {
        report.state = next_state;
        report.worker_join = exit.worker_join.clone();
        report.worker_panic = exit.worker_panic.clone();
        report.observer = exit.observer.clone();
        if matches!(report.ack, AckOutcome::Unknown) {
            report.ack = AckOutcome::NotReceived;
        }
        match &exit.shutdown {
            Some(data) => {
                report.checkpoint = data.checkpoint.clone();
                report.connection_close = data.connection_close.clone();
            }
            None => {
                if matches!(report.checkpoint, CheckpointOutcome::Pending) {
                    report.checkpoint = CheckpointOutcome::Unknown;
                }
                if matches!(report.connection_close, ConnectionCloseOutcome::Pending) {
                    report.connection_close = ConnectionCloseOutcome::Unknown;
                }
            }
        }
        if !worker_success || next_state != ActorState::Closed {
            report.error =
                Some("database worker did not complete shutdown successfully".to_owned());
        } else {
            report.error = None;
        }
    });
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "worker panicked".to_owned()
    }
}

struct StartupJoinResult {
    shutdown: Option<WorkerShutdownData>,
    join_error: Option<String>,
    worker_panic: Option<String>,
}

fn join_startup_worker(handle: JoinHandle<WorkerThreadExit>) -> StartupJoinResult {
    match handle.join() {
        Ok(exit) => StartupJoinResult {
            shutdown: exit.shutdown,
            join_error: None,
            worker_panic: None,
        },
        Err(payload) => {
            let message = panic_message(payload.as_ref());
            StartupJoinResult {
                shutdown: None,
                join_error: Some("database worker panicked".to_owned()),
                worker_panic: Some(message),
            }
        }
    }
}

fn actor_main(
    db_path: &Path,
    backups_dir: &Path,
    migrations: &[Migration],
    mode: StartupMode,
    startup_tx: std::sync::mpsc::SyncSender<Result<u32, ConnectionSetupFailure>>,
    mut rx: mpsc::Receiver<DbCommand>,
    shared: Arc<DbShared>,
) -> WorkerThreadExit {
    let mut conn = match prepare_connection(db_path, backups_dir, migrations, mode) {
        Ok((conn, schema_version)) => {
            if startup_tx.send(Ok(schema_version)).is_err() {
                let data = close_connection(conn);
                return WorkerThreadExit {
                    shutdown: Some(data),
                };
            }
            conn
        }
        Err(failure) => {
            let _ = startup_tx.send(Err(failure));
            return WorkerThreadExit { shutdown: None };
        }
    };

    loop {
        match rx.blocking_recv() {
            Some(DbCommand::LoadSettings { reply }) => {
                release_ordinary(&shared);
                let result = load_settings(&conn).map_err(map_sqlite);
                let _ = reply.send(result);
            }
            Some(DbCommand::UpsertSettings { entries, reply }) => {
                release_ordinary(&shared);
                let result = upsert_settings(&mut conn, &entries);
                let _ = reply.send(result);
            }
            Some(DbCommand::LoadUnresolvedRecoveryEntries { reply }) => {
                release_ordinary(&shared);
                let result = load_unresolved_recovery_entries(&conn);
                let _ = reply.send(result);
            }
            Some(DbCommand::LoadRecoveryEntry {
                operation_id,
                reply,
            }) => {
                release_ordinary(&shared);
                let result = load_recovery_entry_by_id(&conn, &operation_id);
                let _ = reply.send(result);
            }
            Some(DbCommand::PrepareRecoveryEntry { entry, reply }) => {
                release_ordinary(&shared);
                let result = prepare_recovery_entry(&mut conn, &entry);
                let _ = reply.send(result);
            }
            Some(DbCommand::MarkProcessAssigned {
                operation_id,
                pid,
                created_at,
                session_id,
                reply,
            }) => {
                release_ordinary(&shared);
                let result = mark_process_assigned(
                    &mut conn,
                    &operation_id,
                    pid,
                    created_at.as_deref(),
                    session_id,
                );
                let _ = reply.send(result);
            }
            Some(DbCommand::MarkResumeAuthorized {
                operation_id,
                reply,
            }) => {
                release_ordinary(&shared);
                let result = mark_resume_authorized(&mut conn, &operation_id);
                let _ = reply.send(result);
            }
            Some(DbCommand::RecordTerminalOutcome {
                operation_id,
                outcome,
                reply,
            }) => {
                release_ordinary(&shared);
                let result = record_terminal_outcome(&mut conn, &operation_id, outcome);
                let _ = reply.send(result);
            }
            Some(DbCommand::ConfirmProcessState {
                operation_id,
                confirmation,
                reply,
            }) => {
                release_ordinary(&shared);
                let result = confirm_process_state(&mut conn, &operation_id, &confirmation);
                let _ = reply.send(result);
            }
            Some(DbCommand::BlockRecoveryEntry {
                operation_id,
                requirements,
                reply,
            }) => {
                release_ordinary(&shared);
                let result = block_recovery_entry(&mut conn, &operation_id, &requirements);
                let _ = reply.send(result);
            }
            Some(DbCommand::VerifyAndResolveRecoveryEntry {
                operation_id,
                resolution,
                reply,
            }) => {
                release_ordinary(&shared);
                let result =
                    verify_and_resolve_recovery_entry(&mut conn, &operation_id, &resolution);
                let _ = reply.send(result);
            }
            Some(DbCommand::VerifyAndResolveManualLaunchFailureRecoveryEntry {
                operation_id,
                resolution,
                reply,
            }) => {
                release_ordinary(&shared);
                let result = verify_and_resolve_manual_launch_failure_recovery_entry(
                    &mut conn,
                    &operation_id,
                    &resolution,
                );
                let _ = reply.send(result);
            }
            Some(DbCommand::AcknowledgeRecoveryEntry {
                operation_id,
                reply,
            }) => {
                release_ordinary(&shared);
                let result = acknowledge_recovery_entry(&mut conn, &operation_id);
                let _ = reply.send(result);
            }
            Some(DbCommand::Shutdown { ack }) => {
                let data = close_connection(conn);
                let _ = ack.send(data.clone());
                drain_queue(&mut rx);
                return WorkerThreadExit {
                    shutdown: Some(data),
                };
            }
            None => {
                let data = close_connection(conn);
                return WorkerThreadExit {
                    shutdown: Some(data),
                };
            }
        }
    }
}

fn release_ordinary(shared: &Arc<DbShared>) {
    let mut gate = lock_unpoisoned(&shared.gate);
    gate.ordinary_outstanding = gate.ordinary_outstanding.saturating_sub(1);
}

fn blocked_startup(code: &'static str, message: &'static str) -> DbError {
    DbError::StartupBlocked {
        code,
        message: message.to_owned(),
        details: None,
    }
}

fn validate_database_file_for_mode(db_path: &Path, mode: StartupMode) -> Result<(), DbError> {
    match mode {
        StartupMode::FirstLaunch => match std::fs::symlink_metadata(db_path) {
            Ok(_) => Err(DbError::Init(
                "first-launch database file already exists; refusing to adopt it".to_owned(),
            )),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(DbError::Io(error)),
        },
        StartupMode::Existing => {
            let metadata = match std::fs::symlink_metadata(db_path) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return Err(blocked_startup(
                        codes::DB_FIRST_RUN_BLOCKED,
                        "Existing database file is missing; no database was created.",
                    ));
                }
                Err(error) => return Err(DbError::Io(error)),
            };
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                return Err(blocked_startup(
                    codes::DB_UNSUPPORTED_LAYOUT,
                    "Existing database path is not a regular file. No files were changed.",
                ));
            }
            if metadata.len() == 0 {
                return Err(blocked_startup(
                    codes::DB_UNSUPPORTED_LAYOUT,
                    "Existing database file is empty (0 bytes). The file was preserved for diagnostics.",
                ));
            }
            Ok(())
        }
    }
}

fn prepare_connection(
    db_path: &Path,
    backups_dir: &Path,
    migrations: &[Migration],
    mode: StartupMode,
) -> Result<(Connection, u32), ConnectionSetupFailure> {
    if mode == StartupMode::FirstLaunch {
        if let Some(parent) = db_path.parent() {
            if let Err(error) = std::fs::create_dir_all(parent) {
                return Err(ConnectionSetupFailure {
                    primary: DbError::Io(error),
                    connection_close: None,
                });
            }
        }
    }

    if let Err(primary) = validate_database_file_for_mode(db_path, mode) {
        return Err(ConnectionSetupFailure {
            primary,
            connection_close: None,
        });
    }

    let mut conn = match Connection::open(db_path) {
        Ok(conn) => conn,
        Err(error) => {
            return Err(ConnectionSetupFailure {
                primary: DbError::Init(format!("cannot open database: {error}")),
                connection_close: None,
            });
        }
    };

    let result = (|| -> Result<u32, DbError> {
        match mode {
            StartupMode::FirstLaunch => {
                if !migrations::is_fresh_database(&conn)? {
                    return Err(DbError::MigrationStateCorrupt(
                        "first-launch database is not in a fresh state".to_owned(),
                    ));
                }
                configure_connection(&conn)?;
                migrations::run_migrations(&mut conn, migrations, backups_dir, true)
            }
            StartupMode::Existing => {
                migrations::validate_existing_database(&conn, migrations)?;
                integrity_check(&conn)?;
                configure_connection(&conn)?;
                migrations::run_migrations(&mut conn, migrations, backups_dir, false)
            }
        }
    })();

    match result {
        Ok(schema_version) => {
            let post_check = (|| -> Result<(), DbError> {
                quick_check(&conn)?;
                integrity_check(&conn)?;
                foreign_key_check(&conn)?;
                Ok(())
            })();
            match post_check {
                Ok(()) => Ok((conn, schema_version)),
                Err(primary) => {
                    let close_error = match conn.close() {
                        Ok(()) => None,
                        Err((_returned, error)) => Some(error.to_string()),
                    };
                    Err(ConnectionSetupFailure {
                        primary,
                        connection_close: close_error,
                    })
                }
            }
        }
        Err(primary) => {
            let close_error = match conn.close() {
                Ok(()) => None,
                Err((_returned, error)) => Some(error.to_string()),
            };
            Err(ConnectionSetupFailure {
                primary,
                connection_close: close_error,
            })
        }
    }
}

fn configure_connection(conn: &Connection) -> Result<(), DbError> {
    let journal_mode: String = conn
        .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
        .map_err(map_sqlite)?;
    if !journal_mode.eq_ignore_ascii_case("wal") {
        return Err(DbError::Init(format!(
            "WAL journal mode is unavailable (got {journal_mode})"
        )));
    }
    conn.execute_batch(
        "PRAGMA synchronous = FULL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;
         PRAGMA wal_autocheckpoint = 1000;",
    )
    .map_err(map_sqlite)?;
    Ok(())
}

fn close_connection(conn: Connection) -> WorkerShutdownData {
    let checkpoint = match conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
        ))
    }) {
        Ok((busy, log, checkpointed)) => {
            if busy != 0 || log != checkpointed {
                tracing::warn!(
                    component = "database",
                    operation = "shutdown",
                    busy,
                    log,
                    checkpointed,
                    "WAL checkpoint was not fully completed during shutdown"
                );
                CheckpointOutcome::Incomplete {
                    busy,
                    log,
                    checkpointed,
                }
            } else {
                CheckpointOutcome::Completed
            }
        }
        Err(error) => {
            tracing::warn!(
                component = "database",
                operation = "shutdown",
                error = %error,
                "WAL checkpoint failed during shutdown"
            );
            CheckpointOutcome::Failed {
                message: error.to_string(),
            }
        }
    };

    let connection_close = match conn.close() {
        Ok(()) => ConnectionCloseOutcome::Succeeded,
        Err((_returned_connection, error)) => {
            tracing::error!(
                component = "database",
                operation = "shutdown",
                error = %error,
                "database close failed"
            );
            ConnectionCloseOutcome::Failed {
                message: error.to_string(),
            }
        }
    };

    WorkerShutdownData {
        checkpoint,
        connection_close,
    }
}

fn load_settings(conn: &Connection) -> Result<Vec<SettingRow>, rusqlite::Error> {
    let mut statement =
        conn.prepare("SELECT key, value_json, updated_at FROM app_settings ORDER BY key")?;
    let rows = statement.query_map([], |row| {
        Ok(SettingRow {
            key: row.get(0)?,
            value_json: row.get(1)?,
            updated_at: row.get(2)?,
        })
    })?;
    rows.collect()
}

fn upsert_settings(conn: &mut Connection, entries: &[(String, String)]) -> Result<(), DbError> {
    let now = crate::util::now_unix_ms();
    let transaction = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_sqlite)?;
    {
        let mut statement = transaction
            .prepare(
                "INSERT INTO app_settings (key, value_json, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET
                     value_json = excluded.value_json,
                     updated_at = excluded.updated_at",
            )
            .map_err(map_sqlite)?;
        for (key, value_json) in entries {
            statement
                .execute(rusqlite::params![key, value_json, now])
                .map_err(map_sqlite)?;
        }
    }
    transaction.commit().map_err(map_sqlite)?;
    Ok(())
}

const RECOVERY_SELECT_COLUMNS: &str = "operation_id, repository_key, kind, phase, job_name,
     process_pid, process_created_at, process_state, process_confirmed_at,
     process_confirmation_json, session_id, resume_authorized_at,
     recovery_state, recovery_verified_at, recovery_classification,
     recovery_requirements_json, recovery_verification_json,
     baseline_json, payload_json, outcome, acknowledged_at,
     created_at, updated_at, resolved_at";

fn parse_recovery_requirements(value: &str) -> Result<Vec<RecoveryRequirement>, DbError> {
    let parsed: serde_json::Value = serde_json::from_str(value).map_err(|_| {
        DbError::DatabaseOperationFailed(
            "recovery journal contains invalid recovery requirements".to_owned(),
        )
    })?;
    let array = if let Some(array) = parsed.get("requirements") {
        array.clone()
    } else if parsed.is_array() {
        parsed
    } else {
        return Err(DbError::DatabaseOperationFailed(
            "recovery journal contains invalid recovery requirements".to_owned(),
        ));
    };
    serde_json::from_value::<Vec<RecoveryRequirement>>(array).map_err(|_| {
        DbError::DatabaseOperationFailed(
            "recovery journal contains invalid recovery requirements".to_owned(),
        )
    })
}

fn parse_recovery_row(row: &rusqlite::Row<'_>) -> Result<RecoveryJournalEntry, DbError> {
    let operation_id: String = row.get(0).map_err(map_sqlite)?;
    let repository_key: String = row.get(1).map_err(map_sqlite)?;
    let kind_text: String = row.get(2).map_err(map_sqlite)?;
    let phase_text: String = row.get(3).map_err(map_sqlite)?;
    let job_name: String = row.get(4).map_err(map_sqlite)?;
    let process_pid_raw: Option<i64> = row.get(5).map_err(map_sqlite)?;
    let process_pid = match process_pid_raw {
        Some(value) => Some(u32::try_from(value).map_err(|_| {
            DbError::DatabaseOperationFailed(
                "recovery journal contains an invalid process id".to_owned(),
            )
        })?),
        None => None,
    };
    let process_created_at: Option<String> = row.get(6).map_err(map_sqlite)?;
    let process_state_text: String = row.get(7).map_err(map_sqlite)?;
    let process_confirmed_at: Option<i64> = row.get(8).map_err(map_sqlite)?;
    let process_confirmation_json: Option<String> = row.get(9).map_err(map_sqlite)?;
    let session_id_raw: Option<i64> = row.get(10).map_err(map_sqlite)?;
    let session_id = match session_id_raw {
        Some(value) => Some(u32::try_from(value).map_err(|_| {
            DbError::DatabaseOperationFailed(
                "recovery journal contains an invalid session id".to_owned(),
            )
        })?),
        None => None,
    };
    let resume_authorized_at: Option<i64> = row.get(11).map_err(map_sqlite)?;
    let recovery_state_text: String = row.get(12).map_err(map_sqlite)?;
    let recovery_verified_at: Option<i64> = row.get(13).map_err(map_sqlite)?;
    let recovery_classification_text: Option<String> = row.get(14).map_err(map_sqlite)?;
    let requirements_json: Option<String> = row.get(15).map_err(map_sqlite)?;
    let verification_json: Option<String> = row.get(16).map_err(map_sqlite)?;
    let baseline_json: String = row.get(17).map_err(map_sqlite)?;
    let payload_json: String = row.get(18).map_err(map_sqlite)?;
    let outcome_text: Option<String> = row.get(19).map_err(map_sqlite)?;
    let acknowledged_at: Option<i64> = row.get(20).map_err(map_sqlite)?;
    let created_at: i64 = row.get(21).map_err(map_sqlite)?;
    let updated_at: i64 = row.get(22).map_err(map_sqlite)?;
    let resolved_at: Option<i64> = row.get(23).map_err(map_sqlite)?;

    let kind = OperationRecoveryKind::parse(&kind_text).ok_or_else(|| {
        DbError::DatabaseOperationFailed("recovery journal contains an invalid kind".to_owned())
    })?;
    let phase = RecoveryPhase::parse(&phase_text).ok_or_else(|| {
        DbError::DatabaseOperationFailed("recovery journal contains an invalid phase".to_owned())
    })?;
    let process_state = ProcessState::parse(&process_state_text).ok_or_else(|| {
        DbError::DatabaseOperationFailed(
            "recovery journal contains an invalid process state".to_owned(),
        )
    })?;
    let recovery_state = RecoveryState::parse(&recovery_state_text).ok_or_else(|| {
        DbError::DatabaseOperationFailed(
            "recovery journal contains an invalid recovery state".to_owned(),
        )
    })?;
    let process_confirmation = match process_confirmation_json {
        Some(value) => {
            let confirmation =
                serde_json::from_str::<ProcessConfirmation>(&value).map_err(|_| {
                    DbError::DatabaseOperationFailed(
                        "recovery journal contains invalid process confirmation".to_owned(),
                    )
                })?;
            confirmation.validate().map_err(|_| {
                DbError::DatabaseOperationFailed(
                    "recovery journal contains untrusted process confirmation".to_owned(),
                )
            })?;
            Some(confirmation)
        }
        None => None,
    };
    let baseline = serde_json::from_str::<RecoveryBaseline>(&baseline_json).map_err(|_| {
        DbError::DatabaseOperationFailed(
            "recovery journal contains invalid baseline metadata".to_owned(),
        )
    })?;
    let payload = serde_json::from_str::<RecoveryPayload>(&payload_json).map_err(|_| {
        DbError::DatabaseOperationFailed(
            "recovery journal contains invalid payload metadata".to_owned(),
        )
    })?;
    let outcome = match outcome_text {
        Some(value) => Some(OperationOutcome::parse(&value).ok_or_else(|| {
            DbError::DatabaseOperationFailed(
                "recovery journal contains an invalid outcome".to_owned(),
            )
        })?),
        None => None,
    };
    let recovery_classification = match recovery_classification_text {
        Some(value) => Some(RecoveryClassification::parse(&value).ok_or_else(|| {
            DbError::DatabaseOperationFailed(
                "recovery journal contains an invalid recovery classification".to_owned(),
            )
        })?),
        None => None,
    };
    let recovery_requirements = match requirements_json {
        Some(value) => parse_recovery_requirements(&value)?,
        None => Vec::new(),
    };
    let recovery_verification = match verification_json {
        Some(value) => {
            let resolution = serde_json::from_str::<RecoveryResolution>(&value).map_err(|_| {
                DbError::DatabaseOperationFailed(
                    "recovery journal contains invalid recovery verification".to_owned(),
                )
            })?;
            resolution.process_confirmation.validate().map_err(|_| {
                DbError::DatabaseOperationFailed(
                    "recovery journal contains untrusted recovery verification".to_owned(),
                )
            })?;
            Some(resolution)
        }
        None => None,
    };

    Ok(RecoveryJournalEntry {
        operation_id,
        repository_key,
        kind,
        phase,
        job_name,
        process_pid,
        process_created_at,
        process_state,
        process_confirmed_at,
        process_confirmation,
        session_id,
        resume_authorized_at,
        recovery_state,
        recovery_verified_at,
        recovery_classification,
        recovery_requirements,
        recovery_verification,
        baseline,
        payload,
        outcome,
        acknowledged_at,
        created_at,
        updated_at,
        resolved_at,
    })
}

fn load_recovery_entry_by_id(
    conn: &Connection,
    operation_id: &str,
) -> Result<Option<RecoveryJournalEntry>, DbError> {
    let sql = format!(
        "SELECT {RECOVERY_SELECT_COLUMNS} FROM operation_recovery_journal WHERE operation_id = ?1"
    );
    let mut statement = conn.prepare(&sql).map_err(map_sqlite)?;
    let mut rows = statement.query([operation_id]).map_err(map_sqlite)?;
    match rows.next().map_err(map_sqlite)? {
        Some(row) => parse_recovery_row(row).map(Some),
        None => Ok(None),
    }
}

fn load_unresolved_recovery_entries(
    conn: &Connection,
) -> Result<Vec<RecoveryJournalEntry>, DbError> {
    let sql = format!(
        "SELECT {RECOVERY_SELECT_COLUMNS} FROM operation_recovery_journal
         WHERE phase != 'resolved'
         ORDER BY created_at, operation_id"
    );
    let mut statement = conn.prepare(&sql).map_err(map_sqlite)?;
    let mut rows = statement.query([]).map_err(map_sqlite)?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next().map_err(map_sqlite)? {
        entries.push(parse_recovery_row(row)?);
    }
    Ok(entries)
}

fn prepare_recovery_entry(conn: &mut Connection, entry: &NewRecoveryEntry) -> Result<(), DbError> {
    entry
        .validate()
        .map_err(|error| DbError::DatabaseOperationFailed(error.to_string()))?;
    let baseline_json = serde_json::to_string(&entry.baseline).map_err(|error| {
        DbError::DatabaseOperationFailed(format!(
            "cannot serialize recovery baseline metadata: {error}"
        ))
    })?;
    let payload_json = serde_json::to_string(&entry.payload).map_err(|error| {
        DbError::DatabaseOperationFailed(format!(
            "cannot serialize recovery payload metadata: {error}"
        ))
    })?;
    let now = crate::util::now_unix_ms();
    let transaction = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_sqlite)?;
    transaction
        .execute(
            "INSERT INTO operation_recovery_journal (
                 operation_id, repository_key, kind, phase, job_name,
                 process_state, recovery_state, baseline_json, payload_json,
                 created_at, updated_at
             ) VALUES (?1, ?2, ?3, 'prepared', ?4, 'not_created', 'required',
                       ?5, ?6, ?7, ?7)",
            rusqlite::params![
                entry.operation_id,
                entry.repository_key,
                entry.kind.as_str(),
                entry.job_name,
                baseline_json,
                payload_json,
                now,
            ],
        )
        .map_err(map_sqlite)?;
    transaction.commit().map_err(map_sqlite)?;
    Ok(())
}

fn mark_process_assigned(
    conn: &mut Connection,
    operation_id: &str,
    pid: u32,
    created_at: Option<&str>,
    session_id: Option<u32>,
) -> Result<(), DbError> {
    if pid == 0 {
        return Err(DbError::DatabaseOperationFailed(
            "process id must be positive".to_owned(),
        ));
    }
    let created_at = created_at
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            DbError::DatabaseOperationFailed(
                "process creation time is required for durable assignment".to_owned(),
            )
        })?;
    let session_id = session_id.ok_or_else(|| {
        DbError::DatabaseOperationFailed(
            "process session id is required for durable assignment".to_owned(),
        )
    })?;
    let now = crate::util::now_unix_ms();
    let transaction = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_sqlite)?;
    let updated = transaction
        .execute(
            "UPDATE operation_recovery_journal
             SET phase = 'process_assigned', process_state = 'suspended',
                 process_pid = ?2, process_created_at = ?3,
                 session_id = ?4, updated_at = ?5
             WHERE operation_id = ?1 AND phase = 'prepared'
               AND process_confirmed_at IS NULL
               AND outcome IS NULL",
            rusqlite::params![
                operation_id,
                i64::from(pid),
                created_at,
                i64::from(session_id),
                now
            ],
        )
        .map_err(map_sqlite)?;
    if updated != 1 {
        return Err(DbError::DatabaseOperationFailed(
            "recovery entry is not in prepared phase".to_owned(),
        ));
    }
    transaction.commit().map_err(map_sqlite)?;
    Ok(())
}

fn mark_resume_authorized(conn: &mut Connection, operation_id: &str) -> Result<(), DbError> {
    let now = crate::util::now_unix_ms();
    let transaction = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_sqlite)?;
    let updated = transaction
        .execute(
            "UPDATE operation_recovery_journal
             SET phase = 'resume_authorized', process_state = 'running',
                 resume_authorized_at = ?2, updated_at = ?2
             WHERE operation_id = ?1 AND phase = 'process_assigned'
               AND process_pid IS NOT NULL
               AND process_created_at IS NOT NULL
               AND session_id IS NOT NULL
               AND process_confirmed_at IS NULL
               AND outcome IS NULL",
            rusqlite::params![operation_id, now],
        )
        .map_err(map_sqlite)?;
    if updated != 1 {
        return Err(DbError::DatabaseOperationFailed(
            "recovery entry is not in process_assigned phase".to_owned(),
        ));
    }
    transaction.commit().map_err(map_sqlite)?;
    Ok(())
}

fn record_terminal_outcome(
    conn: &mut Connection,
    operation_id: &str,
    outcome: OperationOutcome,
) -> Result<(), DbError> {
    if !outcome.is_terminal() {
        return Err(DbError::DatabaseOperationFailed(
            "recovery outcome must be terminal".to_owned(),
        ));
    }
    let now = crate::util::now_unix_ms();
    let transaction = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_sqlite)?;
    let updated = transaction
        .execute(
            "UPDATE operation_recovery_journal
             SET outcome = ?2, phase = 'outcome_recorded',
                 process_state = CASE
                     WHEN process_confirmed_at IS NULL AND process_state = 'not_created'
                     THEN 'unknown'
                     ELSE process_state
                 END,
                 updated_at = ?3
             WHERE operation_id = ?1
               AND phase IN ('prepared', 'process_assigned', 'resume_authorized')
               AND outcome IS NULL",
            rusqlite::params![operation_id, outcome.as_str(), now],
        )
        .map_err(map_sqlite)?;
    if updated != 1 {
        return Err(DbError::DatabaseOperationFailed(
            "recovery entry cannot record a terminal outcome in its current phase".to_owned(),
        ));
    }
    transaction.commit().map_err(map_sqlite)?;
    Ok(())
}

fn confirm_process_state(
    conn: &mut Connection,
    operation_id: &str,
    confirmation: &ProcessConfirmation,
) -> Result<(), DbError> {
    confirmation.validate().map_err(|error| {
        DbError::DatabaseOperationFailed(format!("process confirmation failed validation: {error}"))
    })?;
    let now = crate::util::now_unix_ms();
    let transaction = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_sqlite)?;
    let entry = load_recovery_entry_by_id(&transaction, operation_id)?.ok_or_else(|| {
        DbError::DatabaseOperationFailed("recovery entry was not found".to_owned())
    })?;
    if entry.phase == RecoveryPhase::Resolved
        || entry.process_confirmed_at.is_some()
        || entry.process_confirmation.is_some()
    {
        return Err(DbError::DatabaseOperationFailed(
            "process confirmation already exists or entry is resolved".to_owned(),
        ));
    }
    match confirmation.state() {
        ConfirmedProcessState::NotCreated => {
            if let Some(job_name) = confirmation.job_name() {
                if job_name != entry.job_name {
                    return Err(DbError::DatabaseOperationFailed(
                        "not-created confirmation job name does not match journal entry".to_owned(),
                    ));
                }
            }
            if !matches!(
                entry.phase,
                RecoveryPhase::Prepared | RecoveryPhase::OutcomeRecorded
            ) || entry.process_pid.is_some()
                || entry.process_created_at.is_some()
                || entry.session_id.is_some()
                || entry.process_state != ProcessState::NotCreated
            {
                return Err(DbError::DatabaseOperationFailed(
                    "not-created confirmation does not match journal state".to_owned(),
                ));
            }
            if let Some(outcome) = entry.outcome {
                if !matches!(
                    outcome,
                    OperationOutcome::Failed | OperationOutcome::Unconfirmed
                ) {
                    return Err(DbError::DatabaseOperationFailed(
                        "not-created confirmation conflicts with recorded outcome".to_owned(),
                    ));
                }
            }
        }
        ConfirmedProcessState::TerminatedConfirmed => {
            if !matches!(
                entry.phase,
                RecoveryPhase::ProcessAssigned
                    | RecoveryPhase::ResumeAuthorized
                    | RecoveryPhase::OutcomeRecorded
            ) {
                return Err(DbError::DatabaseOperationFailed(
                    "terminated confirmation is not valid in the current phase".to_owned(),
                ));
            }
            if confirmation.job_name() != Some(entry.job_name.as_str()) {
                return Err(DbError::DatabaseOperationFailed(
                    "process confirmation job name does not match journal entry".to_owned(),
                ));
            }
            if matches!(
                entry.process_state,
                ProcessState::NotCreated | ProcessState::TerminatedConfirmed
            ) {
                return Err(DbError::DatabaseOperationFailed(
                    "journal process state cannot accept terminated confirmation".to_owned(),
                ));
            }
            let confirmation_pid = confirmation.pid().ok_or_else(|| {
                DbError::DatabaseOperationFailed(
                    "terminated process confirmation requires a PID".to_owned(),
                )
            })?;
            if let Some(existing_pid) = entry.process_pid {
                if existing_pid != confirmation_pid {
                    return Err(DbError::DatabaseOperationFailed(
                        "process confirmation PID does not match journal PID".to_owned(),
                    ));
                }
            }
            if let Some(existing_created) = entry.process_created_at.as_deref() {
                if confirmation.created_at() != Some(existing_created) {
                    return Err(DbError::DatabaseOperationFailed(
                        "process confirmation creation time does not match journal".to_owned(),
                    ));
                }
            }
            if let Some(existing_session) = entry.session_id {
                if confirmation.session_id() != Some(existing_session) {
                    return Err(DbError::DatabaseOperationFailed(
                        "process confirmation session does not match journal".to_owned(),
                    ));
                }
            }
            match confirmation.method() {
                ConfirmationMethod::JobActiveProcessesZero => {
                    if confirmation.active_processes() != Some(0) {
                        return Err(DbError::DatabaseOperationFailed(
                            "process confirmation requires zero active processes".to_owned(),
                        ));
                    }
                }
                ConfirmationMethod::JobAbsentPidAbsent | ConfirmationMethod::JobAbsentPidReused => {
                    if confirmation.active_processes().is_some() {
                        return Err(DbError::DatabaseOperationFailed(
                            "absent-job confirmation must not claim active process count"
                                .to_owned(),
                        ));
                    }
                }
                ConfirmationMethod::NoProcessCreated => {
                    return Err(DbError::DatabaseOperationFailed(
                        "terminated confirmation method is invalid".to_owned(),
                    ));
                }
            }
        }
    }
    let confirmation_json = serde_json::to_string(confirmation).map_err(|error| {
        DbError::DatabaseOperationFailed(format!("cannot serialize process confirmation: {error}"))
    })?;
    let new_process_state = match confirmation.state() {
        ConfirmedProcessState::NotCreated => "not_created",
        ConfirmedProcessState::TerminatedConfirmed => "terminated_confirmed",
    };
    let updated = transaction
        .execute(
            "UPDATE operation_recovery_journal
             SET process_state = ?2, process_confirmed_at = ?3,
                 process_confirmation_json = ?4,
                 process_pid = COALESCE(process_pid, ?5),
                 process_created_at = COALESCE(process_created_at, ?6),
                 session_id = COALESCE(session_id, ?7),
                 updated_at = ?3
             WHERE operation_id = ?1 AND phase != 'resolved'
               AND process_confirmed_at IS NULL
               AND process_confirmation_json IS NULL",
            rusqlite::params![
                operation_id,
                new_process_state,
                now,
                confirmation_json,
                confirmation.pid().map(i64::from),
                confirmation.created_at(),
                confirmation.session_id().map(i64::from),
            ],
        )
        .map_err(map_sqlite)?;
    if updated != 1 {
        return Err(DbError::DatabaseOperationFailed(
            "process confirmation could not be recorded".to_owned(),
        ));
    }
    transaction.commit().map_err(map_sqlite)?;
    Ok(())
}

fn block_recovery_entry(
    conn: &mut Connection,
    operation_id: &str,
    requirements: &[RecoveryRequirement],
) -> Result<(), DbError> {
    if requirements.is_empty()
        || requirements.iter().any(|requirement| {
            requirement.code.trim().is_empty() || requirement.message.trim().is_empty()
        })
    {
        return Err(DbError::DatabaseOperationFailed(
            "blocked recovery entry requires non-empty requirements".to_owned(),
        ));
    }
    let requirements_json = serde_json::to_string(&serde_json::json!({
        "requirements": requirements,
    }))
    .map_err(|error| {
        DbError::DatabaseOperationFailed(format!("cannot serialize recovery requirements: {error}"))
    })?;
    let now = crate::util::now_unix_ms();
    let transaction = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_sqlite)?;
    let updated = transaction
        .execute(
            "UPDATE operation_recovery_journal
             SET recovery_state = 'blocked',
                 recovery_requirements_json = ?2,
                 updated_at = ?3
             WHERE operation_id = ?1 AND phase != 'resolved'
               AND recovery_state != 'verified'",
            rusqlite::params![operation_id, requirements_json, now],
        )
        .map_err(map_sqlite)?;
    if updated != 1 {
        return Err(DbError::DatabaseOperationFailed(
            "recovery entry cannot be blocked in its current state".to_owned(),
        ));
    }
    transaction.commit().map_err(map_sqlite)?;
    Ok(())
}

fn validate_json_object_evidence(evidence: &str, label: &str) -> Result<(), DbError> {
    let value: serde_json::Value = serde_json::from_str(evidence).map_err(|_| {
        DbError::DatabaseOperationFailed(format!("{label} evidence_json is not valid JSON"))
    })?;
    if !value.is_object() {
        return Err(DbError::DatabaseOperationFailed(format!(
            "{label} evidence_json must be a JSON object"
        )));
    }
    Ok(())
}

fn validate_resolution_for_entry(
    entry: &RecoveryJournalEntry,
    resolution: &RecoveryResolution,
) -> Result<(), DbError> {
    if entry
        .recovery_requirements
        .iter()
        .any(|requirement| requirement.code == LAUNCH_FAILURE_VERIFICATION_REQUIRED)
    {
        return Err(DbError::DatabaseOperationFailed(
            "launch-failure recovery entry requires dedicated manual resolution".to_owned(),
        ));
    }
    if entry.phase != RecoveryPhase::OutcomeRecorded {
        return Err(DbError::DatabaseOperationFailed(
            "recovery entry is not in outcome_recorded phase".to_owned(),
        ));
    }
    let outcome = entry.outcome.ok_or_else(|| {
        DbError::DatabaseOperationFailed(
            "recovery entry has no recorded terminal outcome".to_owned(),
        )
    })?;
    if !outcome.is_terminal() {
        return Err(DbError::DatabaseOperationFailed(
            "recovery entry outcome is not terminal".to_owned(),
        ));
    }
    if entry.process_confirmed_at.is_none() || entry.process_confirmation.is_none() {
        return Err(DbError::DatabaseOperationFailed(
            "recovery entry has no trusted process confirmation".to_owned(),
        ));
    }
    let stored_confirmation = entry.process_confirmation.as_ref().ok_or_else(|| {
        DbError::DatabaseOperationFailed("stored process confirmation is missing".to_owned())
    })?;
    stored_confirmation.validate().map_err(|error| {
        DbError::DatabaseOperationFailed(format!("stored process confirmation is invalid: {error}"))
    })?;
    if stored_confirmation != &resolution.process_confirmation {
        return Err(DbError::DatabaseOperationFailed(
            "resolution process confirmation does not match stored confirmation".to_owned(),
        ));
    }
    if !stored_confirmation.is_confirmed_terminal_or_not_created() {
        return Err(DbError::DatabaseOperationFailed(
            "process confirmation is not trusted terminal evidence".to_owned(),
        ));
    }
    match stored_confirmation.state() {
        ConfirmedProcessState::NotCreated => {
            if !matches!(
                outcome,
                OperationOutcome::Failed | OperationOutcome::Unconfirmed
            ) {
                return Err(DbError::DatabaseOperationFailed(
                    "not-created process confirmation cannot resolve a successful outcome"
                        .to_owned(),
                ));
            }
            if entry.process_state != ProcessState::NotCreated
                || stored_confirmation.method() != ConfirmationMethod::NoProcessCreated
                || entry.process_pid.is_some()
                || entry.process_created_at.is_some()
                || entry.session_id.is_some()
            {
                return Err(DbError::DatabaseOperationFailed(
                    "not-created confirmation conflicts with journal process state".to_owned(),
                ));
            }
        }
        ConfirmedProcessState::TerminatedConfirmed => {
            if entry.process_state != ProcessState::TerminatedConfirmed
                || entry.process_pid != stored_confirmation.pid()
                || entry.process_pid.is_none()
                || entry.process_created_at.as_deref() != stored_confirmation.created_at()
                || entry.process_created_at.is_none()
                || entry.session_id != stored_confirmation.session_id()
                || entry.session_id.is_none()
                || stored_confirmation.job_name() != Some(entry.job_name.as_str())
            {
                return Err(DbError::DatabaseOperationFailed(
                    "terminated confirmation does not match journal process identity".to_owned(),
                ));
            }
        }
    }
    if let Some(expected_classification) = RecoveryClassification::from_outcome(outcome) {
        if expected_classification != resolution.classification {
            return Err(DbError::DatabaseOperationFailed(
                "recovery classification conflicts with recorded outcome".to_owned(),
            ));
        }
    } else if outcome != OperationOutcome::Unconfirmed {
        return Err(DbError::DatabaseOperationFailed(
            "recovery outcome must be terminal".to_owned(),
        ));
    }
    if resolution.verified_at <= 0 {
        return Err(DbError::DatabaseOperationFailed(
            "recovery verification timestamp is required".to_owned(),
        ));
    }

    let local = resolution.local.as_ref();
    let remote = resolution.remote.as_ref();
    let validate_local = |label: &str| -> Result<&LocalRecoveryVerification, DbError> {
        let local = local.ok_or_else(|| {
            DbError::DatabaseOperationFailed(format!(
                "{label} recovery requires local recovery verification"
            ))
        })?;
        if !local.validate_identity(&entry.operation_id, &entry.repository_key, entry.kind) {
            return Err(DbError::DatabaseOperationFailed(
                "local recovery verification does not match journal entry".to_owned(),
            ));
        }
        if local.classification != resolution.classification {
            return Err(DbError::DatabaseOperationFailed(
                "local recovery classification conflicts with resolution".to_owned(),
            ));
        }
        if local.verified_at <= 0 {
            return Err(DbError::DatabaseOperationFailed(
                "local recovery verification timestamp is required".to_owned(),
            ));
        }
        if !entry.baseline.snapshot_hash.is_empty()
            && local.baseline_snapshot_hash != entry.baseline.snapshot_hash
        {
            return Err(DbError::DatabaseOperationFailed(
                "local recovery baseline snapshot does not match journal baseline".to_owned(),
            ));
        }
        validate_json_object_evidence(&local.evidence_json, "local recovery")?;
        Ok(local)
    };

    match entry.kind {
        OperationRecoveryKind::Stage
        | OperationRecoveryKind::Unstage
        | OperationRecoveryKind::Discard
        | OperationRecoveryKind::Commit => {
            validate_local("local operation")?;
            if matches!(
                entry.kind,
                OperationRecoveryKind::Stage
                    | OperationRecoveryKind::Unstage
                    | OperationRecoveryKind::Commit
            ) {
                crate::domain::local_write::validate_local_write_resolution(entry, resolution)
                    .map_err(DbError::DatabaseOperationFailed)?;
            }
        }
        OperationRecoveryKind::Fetch => {
            validate_local("fetch")?;
        }
        OperationRecoveryKind::Push => {
            validate_local("push")?;
            if entry.resume_authorized_at.is_some() {
                let remote = remote.ok_or_else(|| {
                    DbError::DatabaseOperationFailed(
                        "push after resume authorization requires remote ref verification"
                            .to_owned(),
                    )
                })?;
                if !remote.validate_identity(&entry.operation_id, &entry.repository_key, entry.kind)
                    || remote.result != crate::domain::recovery::RemoteVerificationResult::Verified
                    || !remote.requirements.is_empty()
                    || remote.observed_oid != remote.expected_after_oid
                    || remote.observed_oid.is_none()
                    || !matches!(
                        resolution.classification,
                        RecoveryClassification::Succeeded
                            | RecoveryClassification::PartiallySucceeded
                    )
                {
                    return Err(DbError::DatabaseOperationFailed(
                        "push remote verification is insufficient or ambiguous".to_owned(),
                    ));
                }
                if let Some(expected_after) = entry.payload.expected_after_oid.as_deref() {
                    if remote.expected_after_oid.as_deref() != Some(expected_after) {
                        return Err(DbError::DatabaseOperationFailed(
                            "push verification expected_after_oid does not match journal"
                                .to_owned(),
                        ));
                    }
                }
                if let Some(expected_before) = entry.payload.expected_before_oid.as_deref() {
                    if remote.expected_before_oid.as_deref() != Some(expected_before) {
                        return Err(DbError::DatabaseOperationFailed(
                            "push verification expected_before_oid does not match journal"
                                .to_owned(),
                        ));
                    }
                }
                if let Some(remote_name) = entry.payload.remote.as_deref() {
                    if remote.remote_name != remote_name {
                        return Err(DbError::DatabaseOperationFailed(
                            "push verification remote does not match journal".to_owned(),
                        ));
                    }
                }
                if let Some(remote_ref) = entry.payload.remote_ref.as_deref() {
                    if remote.remote_ref != remote_ref {
                        return Err(DbError::DatabaseOperationFailed(
                            "push verification ref does not match journal".to_owned(),
                        ));
                    }
                }
                validate_json_object_evidence(&remote.evidence_json, "push remote")?;
            }
        }
        OperationRecoveryKind::Pull => {
            let local = validate_local("pull")?;
            let evidence: serde_json::Value =
                serde_json::from_str(&local.evidence_json).map_err(|_| {
                    DbError::DatabaseOperationFailed(
                        "pull verification evidence_json is not valid JSON".to_owned(),
                    )
                })?;
            if evidence.get("fetch").is_none() || evidence.get("integration").is_none() {
                return Err(DbError::DatabaseOperationFailed(
                    "pull verification requires separate fetch and integration evidence".to_owned(),
                ));
            }
        }
    }

    if let Some(remote) = remote {
        if !remote.validate_identity(&entry.operation_id, &entry.repository_key, entry.kind)
            || remote.result != crate::domain::recovery::RemoteVerificationResult::Verified
            || !remote.requirements.is_empty()
        {
            return Err(DbError::DatabaseOperationFailed(
                "remote recovery verification is not verified".to_owned(),
            ));
        }
        if remote.verified_at <= 0 {
            return Err(DbError::DatabaseOperationFailed(
                "remote recovery verification timestamp is required".to_owned(),
            ));
        }
        validate_json_object_evidence(&remote.evidence_json, "remote recovery")?;
    }
    Ok(())
}

fn verify_and_resolve_recovery_entry(
    conn: &mut Connection,
    operation_id: &str,
    resolution: &RecoveryResolution,
) -> Result<(), DbError> {
    let now = crate::util::now_unix_ms();
    let transaction = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_sqlite)?;
    let entry = load_recovery_entry_by_id(&transaction, operation_id)?.ok_or_else(|| {
        DbError::DatabaseOperationFailed("recovery entry was not found".to_owned())
    })?;
    validate_resolution_for_entry(&entry, resolution)?;
    let verification_json = serde_json::to_string(resolution).map_err(|error| {
        DbError::DatabaseOperationFailed(format!("cannot serialize recovery verification: {error}"))
    })?;
    let updated = transaction
        .execute(
            "UPDATE operation_recovery_journal
             SET phase = 'resolved', recovery_state = 'verified',
                 recovery_verified_at = ?2, recovery_classification = ?3,
                 recovery_verification_json = ?4,
                 recovery_requirements_json = NULL,
                 resolved_at = ?5, updated_at = ?5
             WHERE operation_id = ?1 AND phase = 'outcome_recorded'
               AND process_confirmed_at IS NOT NULL
               AND outcome IS NOT NULL
               AND recovery_state != 'verified'",
            rusqlite::params![
                operation_id,
                now,
                resolution.classification.as_str(),
                verification_json,
                now
            ],
        )
        .map_err(map_sqlite)?;
    if updated != 1 {
        return Err(DbError::DatabaseOperationFailed(
            "recovery entry could not be resolved".to_owned(),
        ));
    }
    transaction.commit().map_err(map_sqlite)?;
    Ok(())
}

fn verify_and_resolve_manual_launch_failure_recovery_entry(
    conn: &mut Connection,
    operation_id: &str,
    resolution: &RecoveryResolution,
) -> Result<(), DbError> {
    let now = crate::util::now_unix_ms();
    let transaction = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_sqlite)?;
    let entry = load_recovery_entry_by_id(&transaction, operation_id)?.ok_or_else(|| {
        DbError::DatabaseOperationFailed("recovery entry was not found".to_owned())
    })?;
    validate_manual_launch_failure_resolution_for_entry(&entry, resolution)
        .map_err(DbError::DatabaseOperationFailed)?;
    let verification_json = serde_json::to_string(resolution).map_err(|error| {
        DbError::DatabaseOperationFailed(format!(
            "cannot serialize manual recovery verification: {error}"
        ))
    })?;
    let updated = transaction
        .execute(
            "UPDATE operation_recovery_journal
             SET phase = 'resolved', recovery_state = 'verified',
                 recovery_verified_at = ?2, recovery_classification = ?3,
                 recovery_verification_json = ?4,
                 recovery_requirements_json = NULL,
                 resolved_at = ?5, updated_at = ?5
             WHERE operation_id = ?1
               AND phase = 'outcome_recorded'
               AND recovery_state = 'blocked'
               AND outcome = 'failed'
               AND resolved_at IS NULL
               AND recovery_verification_json IS NULL",
            rusqlite::params![
                operation_id,
                now,
                resolution.classification.as_str(),
                verification_json,
                now
            ],
        )
        .map_err(map_sqlite)?;
    if updated != 1 {
        return Err(DbError::DatabaseOperationFailed(
            "manual recovery entry could not be resolved".to_owned(),
        ));
    }
    transaction.commit().map_err(map_sqlite)?;
    Ok(())
}

fn acknowledge_recovery_entry(conn: &mut Connection, operation_id: &str) -> Result<(), DbError> {
    let now = crate::util::now_unix_ms();
    let transaction = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_sqlite)?;
    let updated = transaction
        .execute(
            "UPDATE operation_recovery_journal
             SET acknowledged_at = COALESCE(acknowledged_at, ?2), updated_at = ?2
             WHERE operation_id = ?1 AND phase != 'resolved'",
            rusqlite::params![operation_id, now],
        )
        .map_err(map_sqlite)?;
    if updated != 1 {
        return Err(DbError::DatabaseOperationFailed(
            "recovery entry is not an unresolved recovery entry".to_owned(),
        ));
    }
    transaction.commit().map_err(map_sqlite)?;
    Ok(())
}

fn drain_queue(rx: &mut mpsc::Receiver<DbCommand>) {
    while let Ok(command) = rx.try_recv() {
        match command {
            DbCommand::LoadSettings { reply } => {
                let _ = reply.send(Err(DbError::Closed));
            }
            DbCommand::UpsertSettings { reply, .. } => {
                let _ = reply.send(Err(DbError::Closed));
            }
            DbCommand::LoadUnresolvedRecoveryEntries { reply } => {
                let _ = reply.send(Err(DbError::Closed));
            }
            DbCommand::LoadRecoveryEntry { reply, .. } => {
                let _ = reply.send(Err(DbError::Closed));
            }
            DbCommand::PrepareRecoveryEntry { reply, .. }
            | DbCommand::MarkProcessAssigned { reply, .. }
            | DbCommand::MarkResumeAuthorized { reply, .. }
            | DbCommand::RecordTerminalOutcome { reply, .. }
            | DbCommand::ConfirmProcessState { reply, .. }
            | DbCommand::BlockRecoveryEntry { reply, .. }
            | DbCommand::VerifyAndResolveRecoveryEntry { reply, .. }
            | DbCommand::VerifyAndResolveManualLaunchFailureRecoveryEntry { reply, .. }
            | DbCommand::AcknowledgeRecoveryEntry { reply, .. } => {
                let _ = reply.send(Err(DbError::Closed));
            }
            DbCommand::Shutdown { ack } => {
                let _ = ack.send(WorkerShutdownData::default());
            }
        }
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use rusqlite::Connection;
    use tempfile::tempdir;

    use super::{integrity_check, prepare_connection, DbError, StartupMode};
    use crate::infrastructure::database::migrations::{self, Migration};

    const FAILING_MIGRATIONS: &[Migration] = &[Migration {
        version: 1,
        name: "failing",
        sql: "CREATE TABLE broken (",
    }];

    const V1_SQL: &str = "CREATE TABLE test_v1 (id INTEGER PRIMARY KEY, value TEXT NOT NULL);";
    const FAILING_V2_SQL: &str = "CREATE TABLE broken (";
    const MIGRATIONS_V1_THEN_FAILING_V2: &[Migration] = &[
        Migration {
            version: 1,
            name: "v1",
            sql: V1_SQL,
        },
        Migration {
            version: 2,
            name: "v2-failing",
            sql: FAILING_V2_SQL,
        },
    ];

    fn write_file(path: &Path, contents: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent directory");
        }
        fs::write(path, contents).expect("write test file");
    }

    fn create_version_one_database(db_path: &Path) {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent).expect("create data directory");
        }

        let conn = Connection::open(db_path).expect("open test database");
        conn.execute_batch(
            "CREATE TABLE schema_migrations (
                 version    INTEGER PRIMARY KEY,
                 applied_at INTEGER NOT NULL,
                 checksum   TEXT NOT NULL
             );",
        )
        .expect("create schema_migrations table");
        conn.execute_batch(V1_SQL).expect("create test_v1 table");
        conn.execute(
            "INSERT INTO schema_migrations (version, applied_at, checksum) VALUES (1, 0, ?1)",
            rusqlite::params![migrations::checksum(V1_SQL)],
        )
        .expect("record migration v1");
        conn.execute(
            "INSERT INTO test_v1 (id, value) VALUES (1, ?1)",
            rusqlite::params!["backup-sentinel"],
        )
        .expect("insert test_v1 control row");
        conn.pragma_update(None, "user_version", 1_i64)
            .expect("set user_version");
        assert!(conn.close().is_ok());
    }

    #[test]
    fn t01_initialization_error_preserves_canonical_database() {
        let root = tempdir().expect("create temp root");
        let data_dir = root.path().join("data");
        let db_path = data_dir.join("easygit.db");
        let backups_dir = root.path().join("backups");

        let result = prepare_connection(
            &db_path,
            &backups_dir,
            FAILING_MIGRATIONS,
            StartupMode::FirstLaunch,
        );

        assert!(result.is_err());
        assert!(db_path.is_file());
        assert!(data_dir.is_dir());
    }

    #[test]
    fn t02_wal_and_shm_are_preserved_on_open_error() {
        let root = tempdir().expect("create temp root");
        let data_dir = root.path().join("data");
        let db_path = data_dir.join("easygit.db");
        let backups_dir = root.path().join("backups");
        fs::create_dir_all(&db_path).expect("create a directory at the database path");

        let wal_path = data_dir.join("easygit.db-wal");
        let shm_path = data_dir.join("easygit.db-shm");
        write_file(&wal_path, b"wal-sentinel");
        write_file(&shm_path, b"shm-sentinel");

        let result = prepare_connection(&db_path, &backups_dir, &[], StartupMode::FirstLaunch);

        match result {
            Err(failure) => match failure.primary {
                DbError::Init(message) => {
                    assert!(message.contains("first-launch database file already exists"));
                }
                other => panic!("expected DbError::Init, got {other:?}"),
            },
            Ok(_) => panic!("expected database open error"),
        }
        assert_eq!(
            fs::read(&wal_path).expect("read WAL"),
            b"wal-sentinel".to_vec()
        );
        assert_eq!(
            fs::read(&shm_path).expect("read SHM"),
            b"shm-sentinel".to_vec()
        );
        assert!(data_dir.is_dir());
    }

    #[test]
    fn t03_unknown_temp_and_staging_files_are_preserved() {
        let root = tempdir().expect("create temp root");
        let data_dir = root.path().join("data");
        let backups_dir = root.path().join("backups");
        let data_temp = data_dir.join("unknown-staging.tmp");
        let root_temp = root.path().join("unknown-root.tmp");
        write_file(&data_temp, b"data-staging");
        write_file(&root_temp, b"root-staging");

        let result = prepare_connection(
            &data_dir.join("easygit.db"),
            &backups_dir,
            FAILING_MIGRATIONS,
            StartupMode::FirstLaunch,
        );

        assert!(result.is_err());
        assert_eq!(
            fs::read(&data_temp).expect("read data staging file"),
            b"data-staging".to_vec()
        );
        assert_eq!(
            fs::read(&root_temp).expect("read root staging file"),
            b"root-staging".to_vec()
        );
    }

    #[test]
    fn t04a_backup_temp_and_recovery_artifacts_are_preserved() {
        let root = tempdir().expect("create temp root");
        let data_dir = root.path().join("data");
        let backups_dir = root.path().join("backups");
        let backup_temp = backups_dir.join("easygit.db.bak-v1-123.tmp");
        let recovery = root.path().join("recovery.json");
        let recovery_tmp = root.path().join("recovery.json.tmp");
        let failed_dir = root.path().join("data.failed-1");
        let failed_file = failed_dir.join("marker");
        let restore_dir = root.path().join("data.restore-1");
        let restore_file = restore_dir.join("marker");
        let corrupt_dir = root.path().join("data.corrupt-1");
        let corrupt_file = corrupt_dir.join("marker");
        write_file(&backup_temp, b"backup-temp");
        write_file(&recovery, b"recovery");
        write_file(&recovery_tmp, b"recovery-tmp");
        write_file(&failed_file, b"failed");
        write_file(&restore_file, b"restore");
        write_file(&corrupt_file, b"corrupt");

        let result = prepare_connection(
            &data_dir.join("easygit.db"),
            &backups_dir,
            FAILING_MIGRATIONS,
            StartupMode::FirstLaunch,
        );

        assert!(result.is_err());
        assert_eq!(
            fs::read(&backup_temp).expect("read backup temp"),
            b"backup-temp".to_vec()
        );
        assert_eq!(
            fs::read(&recovery).expect("read recovery marker"),
            b"recovery".to_vec()
        );
        assert_eq!(
            fs::read(&recovery_tmp).expect("read recovery temp marker"),
            b"recovery-tmp".to_vec()
        );
        assert_eq!(
            fs::read(&failed_file).expect("read failed recovery artifact"),
            b"failed".to_vec()
        );
        assert_eq!(
            fs::read(&restore_file).expect("read restore recovery artifact"),
            b"restore".to_vec()
        );
        assert_eq!(
            fs::read(&corrupt_file).expect("read corrupt recovery artifact"),
            b"corrupt".to_vec()
        );
    }

    #[test]
    fn t05_verified_published_backup_survives_migration_failure() {
        let root = tempdir().expect("create temp root");
        let data_dir = root.path().join("data");
        let backups_dir = root.path().join("backups");
        let db_path = data_dir.join("easygit.db");
        create_version_one_database(&db_path);

        let result = prepare_connection(
            &db_path,
            &backups_dir,
            MIGRATIONS_V1_THEN_FAILING_V2,
            StartupMode::Existing,
        );

        assert!(result.is_err());
        assert!(db_path.is_file());
        assert!(data_dir.is_dir());

        let backup_files: Vec<PathBuf> = fs::read_dir(&backups_dir)
            .expect("read backups directory")
            .map(|entry| entry.expect("read backup entry").path())
            .collect();
        assert_eq!(backup_files.len(), 1);
        let backup_path = &backup_files[0];
        let name = backup_path
            .file_name()
            .and_then(|value| value.to_str())
            .expect("backup file name");
        assert!(name.starts_with("easygit.db.bak-"));
        assert!(!name.ends_with(".tmp"));

        let backup_conn = Connection::open(backup_path).expect("open published backup");
        assert!(integrity_check(&backup_conn).is_ok());

        let has_test_v1: i64 = backup_conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'test_v1')",
                [],
                |row| row.get(0),
            )
            .expect("check test_v1 table in backup");
        assert_eq!(has_test_v1, 1);

        let value: String = backup_conn
            .query_row("SELECT value FROM test_v1 WHERE id = 1", [], |row| {
                row.get(0)
            })
            .expect("read test_v1 control row from backup");
        assert_eq!(value, "backup-sentinel");

        let (migration_version, checksum): (i64, String) = backup_conn
            .query_row(
                "SELECT version, checksum FROM schema_migrations WHERE version = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("read schema_migrations control row from backup");
        assert_eq!(migration_version, 1);
        assert_eq!(checksum, migrations::checksum(V1_SQL));

        let version: i64 = backup_conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("read backup user_version");
        assert_eq!(version, 1);
        assert!(backup_conn.close().is_ok());
    }

    // Verifies two calls to prepare_connection(), not a full
    // database::open()/startup::inspect() startup.
    #[test]
    fn t06_repeated_prepare_connection_preserves_previous_attempt_artifacts() {
        let root = tempdir().expect("create temp root");
        let data_dir = root.path().join("data");
        let backups_dir = root.path().join("backups");
        let db_path = data_dir.join("easygit.db");

        let first = prepare_connection(
            &db_path,
            &backups_dir,
            FAILING_MIGRATIONS,
            StartupMode::FirstLaunch,
        );
        assert!(first.is_err());

        let previous_staging = data_dir.join("previous-attempt.staging");
        let previous_backup_temp = backups_dir.join("easygit.db.bak-v1-previous.tmp");
        let previous_recovery = root.path().join("recovery.json.tmp");
        write_file(&previous_staging, b"previous-staging");
        write_file(&previous_backup_temp, b"previous-backup");
        write_file(&previous_recovery, b"previous-recovery");

        let second = prepare_connection(
            &db_path,
            &backups_dir,
            FAILING_MIGRATIONS,
            StartupMode::Existing,
        );

        assert!(second.is_err());
        assert!(db_path.is_file());
        assert!(data_dir.is_dir());
        assert_eq!(
            fs::read(&previous_staging).expect("read previous staging file"),
            b"previous-staging".to_vec()
        );
        assert_eq!(
            fs::read(&previous_backup_temp).expect("read previous backup temp"),
            b"previous-backup".to_vec()
        );
        assert_eq!(
            fs::read(&previous_recovery).expect("read previous recovery marker"),
            b"previous-recovery".to_vec()
        );
    }

    #[test]
    fn t07_indeterminate_state_preserves_files_and_returns_error() {
        let root = tempdir().expect("create temp root");
        let data_dir = root.path().join("data");
        let backups_dir = root.path().join("backups");
        let db_path = data_dir.join("easygit.db");
        let unknown_temp = data_dir.join("unknown.tmp");
        let recovery = root.path().join("recovery.json");
        write_file(&db_path, b"not a sqlite database");
        write_file(&unknown_temp, b"unknown-temp");
        write_file(&recovery, b"recovery");

        let db_before = fs::read(&db_path).expect("read database before startup");
        let result = prepare_connection(
            &db_path,
            &backups_dir,
            FAILING_MIGRATIONS,
            StartupMode::Existing,
        );

        assert!(result.is_err());
        assert_eq!(
            fs::read(&db_path).expect("read database after startup"),
            db_before
        );
        assert_eq!(
            fs::read(&unknown_temp).expect("read unknown temp"),
            b"unknown-temp".to_vec()
        );
        assert_eq!(
            fs::read(&recovery).expect("read recovery marker"),
            b"recovery".to_vec()
        );
        assert!(data_dir.is_dir());
    }

    #[test]
    fn first_launch_creates_and_migrates_new_database() {
        let root = tempdir().expect("temp root");
        let db_path = root.path().join("data").join("easygit.db");
        let backups_dir = root.path().join("backups");

        let (conn, version) = prepare_connection(
            &db_path,
            &backups_dir,
            migrations::MIGRATIONS,
            StartupMode::FirstLaunch,
        )
        .expect("first launch");
        assert_eq!(version, 3);
        let recovery_table: i64 = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'operation_recovery_journal')",
                [],
                |row| row.get(0),
            )
            .expect("recovery table");
        assert_eq!(recovery_table, 1);
        assert!(db_path.is_file());
        assert!(conn.close().is_ok());
        assert!(
            !backups_dir.exists()
                || fs::read_dir(&backups_dir)
                    .expect("backups dir")
                    .next()
                    .is_none(),
            "fresh launch must not create a backup"
        );
    }

    #[test]
    fn existing_real_v1_database_migrates_to_recovery_journal_v3_with_backup() {
        let root = tempdir().expect("temp root");
        let db_path = root.path().join("data").join("easygit.db");
        let backups_dir = root.path().join("backups");

        let v1_only = &migrations::MIGRATIONS[..1];
        let (conn, version) =
            prepare_connection(&db_path, &backups_dir, v1_only, StartupMode::FirstLaunch)
                .expect("v1 database");
        assert_eq!(version, 1);
        assert!(conn.close().is_ok());

        let (conn, version) = prepare_connection(
            &db_path,
            &backups_dir,
            migrations::MIGRATIONS,
            StartupMode::Existing,
        )
        .expect("v1 to v3 migration");
        assert_eq!(version, 3);
        let recovery_table: i64 = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'operation_recovery_journal')",
                [],
                |row| row.get(0),
            )
            .expect("recovery table");
        assert_eq!(recovery_table, 1);
        assert!(conn.close().is_ok());

        let backup_files: Vec<PathBuf> = fs::read_dir(&backups_dir)
            .expect("backups")
            .map(|entry| entry.expect("entry").path())
            .collect();
        assert_eq!(backup_files.len(), 1);
        assert!(backup_files[0].is_file());
    }

    #[test]
    fn existing_v1_database_migrates_to_v2_with_backup() {
        let root = tempdir().expect("temp root");
        let data_dir = root.path().join("data");
        let backups_dir = root.path().join("backups");
        let db_path = data_dir.join("easygit.db");
        create_version_one_database(&db_path);
        const V2_SQL: &str = "CREATE TABLE test_v2 (id INTEGER PRIMARY KEY, value TEXT NOT NULL);";
        let migrations_v1_v2 = [
            Migration {
                version: 1,
                name: "v1",
                sql: V1_SQL,
            },
            Migration {
                version: 2,
                name: "v2",
                sql: V2_SQL,
            },
        ];

        let (conn, version) = prepare_connection(
            &db_path,
            &backups_dir,
            &migrations_v1_v2,
            StartupMode::Existing,
        )
        .expect("existing migration");
        assert_eq!(version, 2);
        let has_v2: i64 = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'test_v2')",
                [],
                |row| row.get(0),
            )
            .expect("check v2");
        assert_eq!(has_v2, 1);
        assert!(conn.close().is_ok());

        let backup_files: Vec<PathBuf> = fs::read_dir(&backups_dir)
            .expect("backups dir")
            .map(|entry| entry.expect("entry").path())
            .collect();
        assert_eq!(backup_files.len(), 1);
        assert!(backup_files[0].is_file());
        assert!(!backup_files[0]
            .file_name()
            .expect("name")
            .to_string_lossy()
            .ends_with(".tmp"));
    }

    #[test]
    fn existing_zero_byte_database_blocks_before_open_and_preserves_files() {
        let root = tempdir().expect("temp root");
        let data_dir = root.path().join("data");
        let backups_dir = root.path().join("backups");
        let db_path = data_dir.join("easygit.db");
        fs::create_dir_all(&data_dir).expect("data dir");
        write_file(&db_path, b"");
        let wal = data_dir.join("easygit.db-wal");
        let shm = data_dir.join("easygit.db-shm");
        write_file(&wal, b"wal-sentinel");
        write_file(&shm, b"shm-sentinel");

        let result = prepare_connection(
            &db_path,
            &backups_dir,
            migrations::MIGRATIONS,
            StartupMode::Existing,
        );
        match result {
            Err(failure) => match failure.primary {
                DbError::StartupBlocked { code, .. } => {
                    assert_eq!(code, crate::errors::codes::DB_UNSUPPORTED_LAYOUT);
                }
                other => panic!("unexpected error: {other:?}"),
            },
            Ok(_) => panic!("zero-byte DB must block"),
        }
        assert_eq!(fs::read(&db_path).expect("db preserved").len(), 0);
        assert_eq!(fs::read(&wal).expect("wal preserved"), b"wal-sentinel");
        assert_eq!(fs::read(&shm).expect("shm preserved"), b"shm-sentinel");
    }

    #[test]
    fn existing_nonzero_empty_database_blocks_and_is_not_modified() {
        let root = tempdir().expect("temp root");
        let data_dir = root.path().join("data");
        let backups_dir = root.path().join("backups");
        let db_path = data_dir.join("easygit.db");
        fs::create_dir_all(&data_dir).expect("data dir");
        {
            let conn = Connection::open(&db_path).expect("open test db");
            conn.execute_batch("CREATE TABLE transient (x INTEGER); DROP TABLE transient; VACUUM;")
                .expect("make nonzero empty database");
            assert!(conn.close().is_ok());
        }
        let before = fs::read(&db_path).expect("read before");
        assert!(!before.is_empty(), "test fixture must be nonzero");
        let wal = data_dir.join("easygit.db-wal");
        let shm = data_dir.join("easygit.db-shm");
        let wal_before = wal.exists();
        let shm_before = shm.exists();

        let result = prepare_connection(
            &db_path,
            &backups_dir,
            migrations::MIGRATIONS,
            StartupMode::Existing,
        );
        match result {
            Err(failure) => match failure.primary {
                DbError::MigrationStateCorrupt(_) => {}
                other => panic!("unexpected error: {other:?}"),
            },
            Ok(_) => panic!("nonzero empty existing DB must block"),
        }
        assert_eq!(fs::read(&db_path).expect("read after"), before);
        assert_eq!(wal.exists(), wal_before);
        assert_eq!(shm.exists(), shm_before);
    }

    #[test]
    fn existing_corrupt_database_blocks_and_preserves_bytes() {
        let root = tempdir().expect("temp root");
        let data_dir = root.path().join("data");
        let backups_dir = root.path().join("backups");
        let db_path = data_dir.join("easygit.db");
        fs::create_dir_all(&data_dir).expect("data dir");
        write_file(&db_path, b"not a sqlite database");

        let before = fs::read(&db_path).expect("read before");
        let result = prepare_connection(
            &db_path,
            &backups_dir,
            migrations::MIGRATIONS,
            StartupMode::Existing,
        );
        let Err(failure) = result else {
            panic!("corrupt DB must block");
        };
        assert!(matches!(
            failure.primary,
            DbError::Corrupt(_) | DbError::Sqlite(_) | DbError::MigrationStateCorrupt(_)
        ));
        assert_eq!(fs::read(&db_path).expect("read after"), before);
        assert!(!data_dir.join("easygit.db-wal").exists());
        assert!(!data_dir.join("easygit.db-shm").exists());
    }

    #[test]
    fn existing_too_new_schema_blocks_safely() {
        let root = tempdir().expect("temp root");
        let data_dir = root.path().join("data");
        let backups_dir = root.path().join("backups");
        let db_path = data_dir.join("easygit.db");
        create_version_one_database(&db_path);
        {
            let conn = Connection::open(&db_path).expect("open test db");
            conn.pragma_update(None, "user_version", 99_i64)
                .expect("set too-new version");
            assert!(conn.close().is_ok());
        }
        let result = prepare_connection(
            &db_path,
            &backups_dir,
            migrations::MIGRATIONS,
            StartupMode::Existing,
        );
        let Err(failure) = result else {
            panic!("too-new schema must block");
        };
        assert!(matches!(
            failure.primary,
            DbError::SchemaTooNew { found: 99, .. }
        ));
        assert!(
            !backups_dir.exists()
                || fs::read_dir(&backups_dir)
                    .expect("backups")
                    .next()
                    .is_none()
        );
    }
}

#[cfg(test)]
mod recovery_journal_tests {
    use super::*;
    use crate::domain::manual_recovery::{
        ManualLaunchFailureEvidence, ManualPathIndexEntry, ManualPathObservation,
        ManualProcessConfirmationRef, ManualRecoveryAction, ManualRecoveryBaselineEvidence,
        ManualRecoveryObservedEvidence, ManualResolutionConfirmation,
        MANUAL_LAUNCH_FAILURE_EVIDENCE_SCHEMA_VERSION,
    };
    use crate::domain::recovery::{
        CleanupDiagnostic, CleanupDiagnosticKind, ConfirmationMethod, ConfirmedProcessState,
        LocalRecoveryVerification, NewRecoveryEntry, OperationOutcome, OperationRecoveryKind,
        ProcessConfirmation, RecoveryBaseline, RecoveryClassification, RecoveryJournalEntry,
        RecoveryPayload, RecoveryPhase, RecoveryRequirement, RecoveryResolution,
        RemoteRecoveryVerification, RemoteVerificationResult, LAUNCH_FAILURE_VERIFICATION_REQUIRED,
    };
    use crate::infrastructure::database::MIGRATIONS;
    use tempfile::tempdir;

    fn new_entry(operation_id: &str, job_name: &str) -> NewRecoveryEntry {
        NewRecoveryEntry {
            operation_id: operation_id.to_owned(),
            repository_key: "repo-key".to_owned(),
            kind: OperationRecoveryKind::Push,
            job_name: job_name.to_owned(),
            baseline: RecoveryBaseline {
                snapshot_hash: "snapshot".to_owned(),
                generation: 1,
                head_oid: Some("abc".to_owned()),
                head_ref: Some("refs/heads/main".to_owned()),
                index_fingerprint: Some("idx".to_owned()),
                worktree_fingerprint: Some("wt".to_owned()),
            },
            payload: RecoveryPayload {
                worktree_key: Some("worktree-1".to_owned()),
                paths: vec!["src/lib.rs".to_owned()],
                expected_before_oid: Some("before".to_owned()),
                expected_after_oid: Some("after".to_owned()),
                remote: Some("origin".to_owned()),
                remote_ref: Some("refs/heads/main".to_owned()),
                local_branch: Some("main".to_owned()),
                destination_branch: Some("main".to_owned()),
            },
        }
    }

    fn confirmation() -> ProcessConfirmation {
        ProcessConfirmation::confirmed_for_tests(
            ConfirmedProcessState::TerminatedConfirmed,
            Some("EasyGitJob-1".to_owned()),
            Some(4242),
            Some("12345".to_owned()),
            Some(1),
            Some(0),
            ConfirmationMethod::JobActiveProcessesZero,
            Vec::new(),
            100,
        )
        .expect("confirmation")
    }

    fn resolution(confirmation: ProcessConfirmation) -> RecoveryResolution {
        RecoveryResolution {
            classification: RecoveryClassification::Succeeded,
            process_confirmation: confirmation,
            local: Some(LocalRecoveryVerification {
                operation_id: "1".to_owned(),
                repository_key: "repo-key".to_owned(),
                kind: OperationRecoveryKind::Push,
                baseline_snapshot_hash: "snapshot".to_owned(),
                observed_snapshot_hash: "observed".to_owned(),
                head_before: Some("abc".to_owned()),
                head_after: Some("def".to_owned()),
                index_before: "idx-before".to_owned(),
                index_after: "idx-after".to_owned(),
                worktree_before: "wt-before".to_owned(),
                worktree_after: "wt-after".to_owned(),
                selected_paths: vec!["src/lib.rs".to_owned()],
                evidence_json: "{}".to_owned(),
                classification: RecoveryClassification::Succeeded,
                verified_at: 100,
            }),
            remote: Some(RemoteRecoveryVerification {
                operation_id: "1".to_owned(),
                repository_key: "repo-key".to_owned(),
                kind: OperationRecoveryKind::Push,
                remote_name: "origin".to_owned(),
                remote_ref: "refs/heads/main".to_owned(),
                expected_before_oid: Some("before".to_owned()),
                expected_after_oid: Some("after".to_owned()),
                observed_oid: Some("after".to_owned()),
                result: RemoteVerificationResult::Verified,
                evidence_json: "{}".to_owned(),
                requirements: Vec::new(),
                verified_at: 100,
            }),
            verified_at: 100,
        }
    }

    async fn open_db(root: &Path) -> Database {
        let db_path = root.join("data").join("easygit.db");
        let backups = root.join("backups");
        Database::open(&db_path, &backups, MIGRATIONS, StartupMode::FirstLaunch)
            .expect("database open")
    }

    #[tokio::test]
    async fn recovery_journal_phase_transitions_and_resolution() {
        let root = tempdir().expect("tempdir");
        let db = open_db(root.path()).await;
        let entry = new_entry("1", "EasyGitJob-1");
        db.prepare_recovery_entry(entry).await.expect("prepare");
        let loaded = db.load_unresolved_recovery_entries().await.expect("load");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].phase, RecoveryPhase::Prepared);
        assert_eq!(loaded[0].process_pid, None);

        db.mark_process_assigned("1", 4242, Some("12345".to_owned()), Some(1))
            .await
            .expect("assign");
        db.mark_resume_authorized("1")
            .await
            .expect("resume authorized");
        db.record_terminal_outcome("1", OperationOutcome::Succeeded)
            .await
            .expect("outcome");
        let loaded = db.load_unresolved_recovery_entries().await.expect("load");
        assert_eq!(loaded[0].phase, RecoveryPhase::OutcomeRecorded);
        assert_eq!(loaded[0].outcome, Some(OperationOutcome::Succeeded));
        assert_eq!(loaded[0].process_pid, Some(4242));

        let stored_confirmation = confirmation();
        db.confirm_process_state("1", stored_confirmation.clone())
            .await
            .expect("confirm");
        let loaded = db.load_unresolved_recovery_entries().await.expect("load");
        assert_eq!(loaded[0].process_state, ProcessState::TerminatedConfirmed);
        assert_eq!(
            loaded[0].process_confirmation,
            Some(stored_confirmation.clone())
        );
        assert_eq!(loaded[0].recovery_state, RecoveryState::Required);

        db.verify_and_resolve_recovery_entry("1", resolution(stored_confirmation))
            .await
            .expect("resolve");
        assert!(db
            .load_unresolved_recovery_entries()
            .await
            .expect("load")
            .is_empty());
        db.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn invalid_phase_transitions_are_rejected() {
        let root = tempdir().expect("tempdir");
        let db = open_db(root.path()).await;
        db.prepare_recovery_entry(new_entry("1", "EasyGitJob-1"))
            .await
            .expect("prepare");
        assert!(db.mark_resume_authorized("1").await.is_err());
        assert!(db
            .record_terminal_outcome("1", OperationOutcome::Running)
            .await
            .is_err());
        assert!(db
            .verify_and_resolve_recovery_entry("1", resolution(confirmation()))
            .await
            .is_err());
        db.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn duplicate_job_name_rolls_back_without_partial_row() {
        let root = tempdir().expect("tempdir");
        let db = open_db(root.path()).await;
        db.prepare_recovery_entry(new_entry("1", "EasyGitJob-same"))
            .await
            .expect("first");
        assert!(db
            .prepare_recovery_entry(new_entry("2", "EasyGitJob-same"))
            .await
            .is_err());
        let loaded = db.load_unresolved_recovery_entries().await.expect("load");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].operation_id, "1");
        db.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn unconfirmed_entry_persists_across_reopen_and_ack_does_not_unblock() {
        let root = tempdir().expect("tempdir");
        {
            let db = open_db(root.path()).await;
            db.prepare_recovery_entry(new_entry("1", "EasyGitJob-1"))
                .await
                .expect("prepare");
            db.mark_process_assigned("1", 7, Some("12345".to_owned()), Some(1))
                .await
                .expect("assigned");
            db.mark_resume_authorized("1")
                .await
                .expect("resume authorized");
            db.record_terminal_outcome("1", OperationOutcome::Unconfirmed)
                .await
                .expect("unconfirmed");
            assert!(db
                .verify_and_resolve_recovery_entry("1", resolution(confirmation()))
                .await
                .is_err());
            db.acknowledge_recovery_entry("1").await.expect("ack");
            let loaded = db.load_unresolved_recovery_entries().await.expect("load");
            assert_eq!(loaded.len(), 1);
            assert_eq!(loaded[0].phase, RecoveryPhase::OutcomeRecorded);
            assert!(loaded[0].acknowledged_at.is_some());
            assert_eq!(loaded[0].outcome, Some(OperationOutcome::Unconfirmed));
            db.shutdown().await.expect("shutdown");
        }

        let db_path = root.path().join("data").join("easygit.db");
        let backups = root.path().join("backups");
        let reopened =
            Database::open(&db_path, &backups, MIGRATIONS, StartupMode::Existing).expect("reopen");
        let loaded = reopened
            .load_unresolved_recovery_entries()
            .await
            .expect("load after restart");
        assert_eq!(loaded.len(), 1);
        let entry: &RecoveryJournalEntry = &loaded[0];
        assert_eq!(entry.operation_id, "1");
        assert_eq!(entry.outcome, Some(OperationOutcome::Unconfirmed));
        assert!(entry.acknowledged_at.is_some());
        assert!(reopened
            .verify_and_resolve_recovery_entry("1", resolution(confirmation()))
            .await
            .is_err());
        reopened.shutdown().await.expect("shutdown reopened");
    }

    #[tokio::test]
    async fn journal_metadata_does_not_contain_secret_fields() {
        let root = tempdir().expect("tempdir");
        let db = open_db(root.path()).await;
        let mut entry = new_entry("1", "EasyGitJob-1");
        entry.payload.remote = Some("origin".to_owned());
        db.prepare_recovery_entry(entry).await.expect("prepare");
        let loaded = db.load_unresolved_recovery_entries().await.expect("load");
        let serialized = serde_json::to_string(&loaded[0]).expect("serialize");
        assert!(!serialized.contains("token"));
        assert!(!serialized.contains("password"));
        assert!(!serialized.contains("Authorization"));
        assert!(!serialized.contains("secret"));
        db.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn journal_load_fails_closed_after_database_shutdown() {
        let root = tempdir().expect("tempdir");
        let db = open_db(root.path()).await;
        db.shutdown().await.expect("shutdown");
        assert!(matches!(
            db.load_unresolved_recovery_entries().await,
            Err(DbError::Closed)
        ));
    }

    #[tokio::test]
    async fn forged_process_confirmation_is_rejected_by_database() {
        let root = tempdir().expect("tempdir");
        let db = open_db(root.path()).await;
        db.prepare_recovery_entry(new_entry("1", "EasyGitJob-1"))
            .await
            .expect("prepare");
        db.mark_process_assigned("1", 4242, Some("12345".to_owned()), Some(1))
            .await
            .expect("assign");
        let wrong_job = ProcessConfirmation::confirmed_for_tests(
            ConfirmedProcessState::TerminatedConfirmed,
            Some("EasyGitJob-other".to_owned()),
            Some(4242),
            Some("12345".to_owned()),
            Some(1),
            Some(0),
            ConfirmationMethod::JobActiveProcessesZero,
            Vec::new(),
            100,
        )
        .expect("confirmation");
        assert!(db.confirm_process_state("1", wrong_job).await.is_err());

        let blocking = vec![CleanupDiagnostic::new(
            CleanupDiagnosticKind::JobQueryFailed,
            "query failed",
            true,
        )];
        assert!(ProcessConfirmation::confirmed_for_tests(
            ConfirmedProcessState::TerminatedConfirmed,
            Some("EasyGitJob-1".to_owned()),
            Some(4242),
            Some("12345".to_owned()),
            Some(1),
            Some(0),
            ConfirmationMethod::JobActiveProcessesZero,
            blocking,
            100,
        )
        .is_err());

        db.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn legacy_v2_resolved_rows_migrate_to_blocked_unknown_preserving_history() {
        let root = tempdir().expect("tempdir");
        let db_path = root.path().join("data").join("easygit.db");
        let backups = root.path().join("backups");
        let v2_only = &MIGRATIONS[..2];
        let (conn, version) =
            prepare_connection(&db_path, &backups, v2_only, StartupMode::FirstLaunch)
                .expect("v2 database");
        assert_eq!(version, 2);
        conn.execute(
            "INSERT INTO operation_recovery_journal (
                 operation_id, repository_key, kind, phase, job_name,
                 process_pid, process_created_at, baseline_json, payload_json,
                 outcome, created_at, updated_at, resolved_at
             ) VALUES (?1, ?2, ?3, 'resolved', ?4, 4242, '12345',
                       '{\"snapshot_hash\":\"snapshot\",\"generation\":1}', '{}',
                       'succeeded', 1, 2, 999)",
            rusqlite::params!["legacy", "repo-key", "push", "EasyGitJob-1",],
        )
        .expect("insert legacy resolved row");
        assert!(conn.close().is_ok());

        let db = Database::open(&db_path, &backups, MIGRATIONS, StartupMode::Existing)
            .expect("migrate v2 to v3");
        let loaded = db.load_unresolved_recovery_entries().await.expect("load");
        assert_eq!(loaded.len(), 1);
        let entry = &loaded[0];
        assert_eq!(entry.operation_id, "legacy");
        assert_eq!(entry.phase, RecoveryPhase::OutcomeRecorded);
        assert_eq!(entry.process_state, ProcessState::Unknown);
        assert_eq!(entry.recovery_state, RecoveryState::Blocked);
        assert_eq!(entry.outcome, Some(OperationOutcome::Succeeded));
        assert_eq!(entry.process_pid, Some(4242));
        assert_eq!(entry.process_created_at.as_deref(), Some("12345"));
        assert!(entry.resolved_at.is_none());
        assert!(entry
            .recovery_requirements
            .iter()
            .any(|requirement| { requirement.code == "legacy_v2_resolution_without_v3_evidence" }));

        let legacy_entry = loaded[0].clone();
        let resolution_for_legacy = recovery_resolution_with(
            ProcessConfirmation::confirmed_for_tests(
                ConfirmedProcessState::TerminatedConfirmed,
                Some("EasyGitJob-1".to_owned()),
                Some(4242),
                Some("12345".to_owned()),
                Some(1),
                Some(0),
                ConfirmationMethod::JobActiveProcessesZero,
                Vec::new(),
                100,
            )
            .expect("confirmation"),
            OperationRecoveryKind::Push,
        );
        assert!(db
            .verify_and_resolve_recovery_entry("legacy", resolution_for_legacy)
            .await
            .is_err());
        let _ = legacy_entry;
        db.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn unresolved_delete_is_forbidden_and_resolved_rows_are_immutable() {
        let root = tempdir().expect("tempdir");
        let db_path = root.path().join("data").join("easygit.db");
        let backups = root.path().join("backups");
        {
            let db = open_db(root.path()).await;
            db.prepare_recovery_entry(new_entry("1", "EasyGitJob-1"))
                .await
                .expect("prepare");
            db.shutdown().await.expect("shutdown");
        }
        {
            let conn = Connection::open(&db_path).expect("raw connection");
            let delete_unresolved = conn.execute(
                "DELETE FROM operation_recovery_journal WHERE operation_id = '1'",
                [],
            );
            assert!(delete_unresolved.is_err());
        }
        let db =
            Database::open(&db_path, &backups, MIGRATIONS, StartupMode::Existing).expect("reopen");
        db.mark_process_assigned("1", 4242, Some("12345".to_owned()), Some(1))
            .await
            .expect("assign");
        db.mark_resume_authorized("1").await.expect("resume");
        db.record_terminal_outcome("1", OperationOutcome::Succeeded)
            .await
            .expect("outcome");
        let stored = confirmation();
        db.confirm_process_state("1", stored.clone())
            .await
            .expect("confirm");
        assert!(db.confirm_process_state("1", stored.clone()).await.is_err());
        db.verify_and_resolve_recovery_entry("1", resolution(stored))
            .await
            .expect("resolve");
        db.shutdown().await.expect("shutdown");

        let conn = Connection::open(&db_path).expect("raw connection");
        assert!(conn
            .execute(
                "UPDATE operation_recovery_journal SET updated_at = updated_at + 1 WHERE operation_id = '1'",
                [],
            )
            .is_err());
        assert!(conn
            .execute(
                "DELETE FROM operation_recovery_journal WHERE operation_id = '1'",
                [],
            )
            .is_err());
    }

    #[tokio::test]
    async fn forged_builder_confirmation_is_rejected_before_sqlite_update() {
        let root = tempdir().expect("tempdir");
        let db = open_db(root.path()).await;
        db.prepare_recovery_entry(new_entry("1", "EasyGitJob-1"))
            .await
            .expect("prepare");
        db.mark_process_assigned("1", 4242, Some("12345".to_owned()), Some(1))
            .await
            .expect("assign");
        let non_zero_active = ProcessConfirmation::forged_for_tests(
            ConfirmedProcessState::TerminatedConfirmed,
            Some("EasyGitJob-1".to_owned()),
            Some(4242),
            Some("12345".to_owned()),
            Some(1),
            Some(2),
            ConfirmationMethod::JobActiveProcessesZero,
            Vec::new(),
        );
        assert!(db
            .confirm_process_state("1", non_zero_active)
            .await
            .is_err());
        let blocking = ProcessConfirmation::forged_for_tests(
            ConfirmedProcessState::TerminatedConfirmed,
            Some("EasyGitJob-1".to_owned()),
            Some(4242),
            Some("12345".to_owned()),
            Some(1),
            Some(0),
            ConfirmationMethod::JobActiveProcessesZero,
            vec![CleanupDiagnostic::new(
                CleanupDiagnosticKind::JobQueryFailed,
                "query failed",
                true,
            )],
        );
        assert!(db.confirm_process_state("1", blocking).await.is_err());
        db.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn not_created_confirmation_cannot_record_or_resolve_success() {
        let root = tempdir().expect("tempdir");
        let db = open_db(root.path()).await;
        db.prepare_recovery_entry(new_entry("1", "EasyGitJob-1"))
            .await
            .expect("prepare");
        let not_created = ProcessConfirmation::confirmed_for_tests(
            ConfirmedProcessState::NotCreated,
            None,
            None,
            None,
            None,
            None,
            ConfirmationMethod::NoProcessCreated,
            Vec::new(),
            100,
        )
        .expect("not-created confirmation");
        db.confirm_process_state("1", not_created)
            .await
            .expect("confirm not created");
        assert!(db
            .record_terminal_outcome("1", OperationOutcome::Succeeded)
            .await
            .is_err());
        db.record_terminal_outcome("1", OperationOutcome::Failed)
            .await
            .expect("failed outcome allowed");
        let loaded = db.load_unresolved_recovery_entries().await.expect("load");
        assert_eq!(loaded[0].outcome, Some(OperationOutcome::Failed));
        db.shutdown().await.expect("shutdown");
    }

    fn recovery_resolution_with(
        confirmation: ProcessConfirmation,
        kind: OperationRecoveryKind,
    ) -> RecoveryResolution {
        RecoveryResolution {
            classification: RecoveryClassification::Succeeded,
            process_confirmation: confirmation,
            local: Some(LocalRecoveryVerification {
                operation_id: "legacy".to_owned(),
                repository_key: "repo-key".to_owned(),
                kind,
                baseline_snapshot_hash: "snapshot".to_owned(),
                observed_snapshot_hash: "observed".to_owned(),
                head_before: Some("abc".to_owned()),
                head_after: Some("def".to_owned()),
                index_before: "idx-before".to_owned(),
                index_after: "idx-after".to_owned(),
                worktree_before: "wt-before".to_owned(),
                worktree_after: "wt-after".to_owned(),
                selected_paths: Vec::new(),
                evidence_json: "{}".to_owned(),
                classification: RecoveryClassification::Succeeded,
                verified_at: 100,
            }),
            remote: None,
            verified_at: 100,
        }
    }

    fn manual_entry(operation_id: &str, job_name: &str) -> NewRecoveryEntry {
        let hash = "a".repeat(64);
        NewRecoveryEntry {
            operation_id: operation_id.to_owned(),
            repository_key: "repo-key".to_owned(),
            kind: OperationRecoveryKind::Stage,
            job_name: job_name.to_owned(),
            baseline: RecoveryBaseline {
                snapshot_hash: hash.clone(),
                generation: 1,
                head_oid: Some("1".repeat(40)),
                head_ref: Some("refs/heads/main".to_owned()),
                index_fingerprint: Some(hash.clone()),
                worktree_fingerprint: Some(hash),
            },
            payload: RecoveryPayload {
                worktree_key: Some("worktree-1".to_owned()),
                paths: vec!["src/lib.rs".to_owned()],
                ..RecoveryPayload::default()
            },
        }
    }

    async fn seed_manual_launch_failure(
        db: &Database,
        operation_id: &str,
        job_name: &str,
    ) -> RecoveryJournalEntry {
        db.prepare_recovery_entry(manual_entry(operation_id, job_name))
            .await
            .expect("prepare");
        let confirmation = ProcessConfirmation::confirmed_for_tests(
            ConfirmedProcessState::NotCreated,
            None,
            None,
            None,
            None,
            None,
            ConfirmationMethod::NoProcessCreated,
            Vec::new(),
            1_000,
        )
        .expect("confirmation");
        db.confirm_process_state(operation_id, confirmation)
            .await
            .expect("confirm");
        db.record_terminal_outcome(operation_id, OperationOutcome::Failed)
            .await
            .expect("failed");
        db.block_recovery_entry(
            operation_id,
            vec![RecoveryRequirement::new(
                LAUNCH_FAILURE_VERIFICATION_REQUIRED,
                "Launch failed; recovery verification is required before resolution",
            )],
        )
        .await
        .expect("block");
        db.load_recovery_entry(operation_id)
            .await
            .expect("load")
            .expect("entry")
    }

    fn manual_resolution_for(entry: &RecoveryJournalEntry) -> RecoveryResolution {
        let hash = entry.baseline.snapshot_hash.clone();
        let confirmation = entry.process_confirmation.as_ref().expect("confirmation");
        let verified_at = 1_000_002;
        let evidence = ManualLaunchFailureEvidence {
            schema_version: MANUAL_LAUNCH_FAILURE_EVIDENCE_SCHEMA_VERSION,
            recovery_operation_id: entry.operation_id.clone(),
            manual_request_id: "manual-request-1".to_owned(),
            repository_key: entry.repository_key.clone(),
            worktree_key: entry.payload.worktree_key.clone().expect("worktree key"),
            kind: entry.kind,
            process_confirmation_ref: ManualProcessConfirmationRef::from_confirmation(confirmation),
            baseline: ManualRecoveryBaselineEvidence {
                snapshot_hash: hash.clone(),
                generation: 1,
                head_oid: entry.baseline.head_oid.clone(),
                head_ref: entry.baseline.head_ref.clone(),
                index_fingerprint: entry.baseline.index_fingerprint.clone().expect("index"),
                worktree_fingerprint: entry
                    .baseline
                    .worktree_fingerprint
                    .clone()
                    .expect("worktree"),
            },
            observed: ManualRecoveryObservedEvidence {
                snapshot_hash: hash.clone(),
                head_oid: entry.baseline.head_oid.clone(),
                head_ref: entry.baseline.head_ref.clone(),
                index_fingerprint: entry.baseline.index_fingerprint.clone().expect("index"),
                worktree_fingerprint: entry
                    .baseline
                    .worktree_fingerprint
                    .clone()
                    .expect("worktree"),
                lock_artifacts_present: false,
                unexpected_mutation_detected: false,
                selected_paths: entry.payload.paths.clone(),
                path_observations: vec![ManualPathObservation {
                    path: "src/lib.rs".to_owned(),
                    index_status: "modified".to_owned(),
                    worktree_status: "modified".to_owned(),
                    index_entries: vec![ManualPathIndexEntry {
                        mode: "100644".to_owned(),
                        oid: "2".repeat(40),
                        stage: 0,
                    }],
                    worktree_digest: Some(hash.clone()),
                }],
            },
            stable_snapshot_hashes: [hash.clone(), hash.clone()],
            manual_confirmation: ManualResolutionConfirmation {
                explicit_user_action: true,
                action: ManualRecoveryAction::ResolveLaunchFailure,
                request_id: "manual-request-1".to_owned(),
                initiated_at: 1_000_000,
            },
            observed_at: 1_000_001,
            verified_at,
        }
        .to_json()
        .expect("evidence json");
        RecoveryResolution {
            classification: RecoveryClassification::Failed,
            process_confirmation: confirmation.clone(),
            local: Some(LocalRecoveryVerification {
                operation_id: entry.operation_id.clone(),
                repository_key: entry.repository_key.clone(),
                kind: entry.kind,
                baseline_snapshot_hash: hash.clone(),
                observed_snapshot_hash: hash,
                head_before: entry.baseline.head_oid.clone(),
                head_after: entry.baseline.head_oid.clone(),
                index_before: entry.baseline.index_fingerprint.clone().expect("index"),
                index_after: entry.baseline.index_fingerprint.clone().expect("index"),
                worktree_before: entry
                    .baseline
                    .worktree_fingerprint
                    .clone()
                    .expect("worktree"),
                worktree_after: entry
                    .baseline
                    .worktree_fingerprint
                    .clone()
                    .expect("worktree"),
                selected_paths: entry.payload.paths.clone(),
                evidence_json: evidence,
                classification: RecoveryClassification::Failed,
                verified_at,
            }),
            remote: None,
            verified_at,
        }
    }

    #[tokio::test]
    async fn manual_launch_failure_resolution_is_atomic_and_restart_safe() {
        let root = tempdir().expect("tempdir");
        let db = open_db(root.path()).await;
        let entry = seed_manual_launch_failure(&db, "old", "EasyGitJob-old").await;
        let resolution = manual_resolution_for(&entry);
        db.verify_and_resolve_manual_launch_failure_recovery_entry("old", resolution.clone())
            .await
            .expect("manual resolve");
        assert!(db
            .load_unresolved_recovery_entries()
            .await
            .expect("load")
            .is_empty());
        let stored = db
            .load_recovery_entry("old")
            .await
            .expect("load entry")
            .expect("stored");
        assert_eq!(stored.phase, RecoveryPhase::Resolved);
        assert_eq!(stored.recovery_state, RecoveryState::Verified);
        assert_eq!(
            stored.recovery_classification,
            Some(RecoveryClassification::Failed)
        );
        assert!(stored.recovery_verification.is_some());
        assert!(stored.resolved_at.is_some());
        assert!(stored.recovery_requirements.is_empty());
        assert!(db
            .verify_and_resolve_manual_launch_failure_recovery_entry("old", resolution)
            .await
            .is_err());
        db.shutdown().await.expect("shutdown");

        let db_path = root.path().join("data").join("easygit.db");
        let backups = root.path().join("backups");
        let reopened =
            Database::open(&db_path, &backups, MIGRATIONS, StartupMode::Existing).expect("reopen");
        assert!(reopened
            .load_unresolved_recovery_entries()
            .await
            .expect("load after restart")
            .is_empty());
        assert_eq!(
            reopened
                .load_recovery_entry("old")
                .await
                .expect("load")
                .expect("entry")
                .phase,
            RecoveryPhase::Resolved
        );
        reopened.shutdown().await.expect("shutdown reopened");
    }

    #[tokio::test]
    async fn normal_resolution_api_cannot_bypass_manual_launch_failure_gate() {
        let root = tempdir().expect("tempdir");
        let db = open_db(root.path()).await;
        let entry = seed_manual_launch_failure(&db, "old", "EasyGitJob-old").await;
        let resolution = manual_resolution_for(&entry);
        assert!(db
            .verify_and_resolve_recovery_entry("old", resolution)
            .await
            .is_err());
        let stored = db
            .load_recovery_entry("old")
            .await
            .expect("load")
            .expect("entry");
        assert_eq!(stored.phase, RecoveryPhase::OutcomeRecorded);
        assert_eq!(stored.recovery_state, RecoveryState::Blocked);
        db.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn manual_resolution_rejects_wrong_entry_and_invalid_evidence_without_mutation() {
        let root = tempdir().expect("tempdir");
        let db = open_db(root.path()).await;
        let old_entry = seed_manual_launch_failure(&db, "old", "EasyGitJob-old").await;
        let _other_entry = seed_manual_launch_failure(&db, "other", "EasyGitJob-other").await;
        let old_resolution = manual_resolution_for(&old_entry);
        assert!(db
            .verify_and_resolve_manual_launch_failure_recovery_entry(
                "other",
                old_resolution.clone()
            )
            .await
            .is_err());
        assert!(db
            .verify_and_resolve_manual_launch_failure_recovery_entry(
                "missing",
                old_resolution.clone()
            )
            .await
            .is_err());
        let mut wrong_classification = old_resolution;
        wrong_classification.classification = RecoveryClassification::Succeeded;
        assert!(db
            .verify_and_resolve_manual_launch_failure_recovery_entry("old", wrong_classification)
            .await
            .is_err());
        let unresolved = db.load_unresolved_recovery_entries().await.expect("load");
        assert_eq!(unresolved.len(), 2);
        for entry in unresolved {
            assert_eq!(entry.phase, RecoveryPhase::OutcomeRecorded);
            assert_eq!(entry.recovery_state, RecoveryState::Blocked);
            assert!(entry.resolved_at.is_none());
        }
        db.shutdown().await.expect("shutdown");
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use crate::infrastructure::database::MIGRATIONS;
    use tempfile::tempdir;

    #[tokio::test]
    async fn shutdown_is_confirmed_idempotent_and_rejects_requests() {
        let root = tempdir().expect("tempdir");
        let db_path = root.path().join("data").join("easygit.db");
        let backups = root.path().join("backups");
        let db = Database::open(&db_path, &backups, MIGRATIONS, StartupMode::FirstLaunch)
            .expect("database open");
        assert_eq!(db.schema_version(), migrations::latest_version(MIGRATIONS));

        let report = db.shutdown().await.expect("shutdown");
        assert_eq!(report.state, ActorState::Closed);
        assert_eq!(report.connection_close, ConnectionCloseOutcome::Succeeded);
        assert_eq!(report.worker_join, WorkerJoinOutcome::JoinedOk);
        assert!(report.is_success());

        let second = db.shutdown().await.expect("repeat shutdown");
        assert_eq!(second.state, ActorState::Closed);
        assert!(second.is_success());
        assert!(matches!(db.load_settings().await, Err(DbError::Closed)));
    }

    #[tokio::test]
    async fn startup_failure_keeps_primary_and_cleanup_separate() {
        let root = tempdir().expect("tempdir");
        let db_path = root.path().join("data").join("easygit.db");
        std::fs::create_dir_all(&db_path).expect("directory at db path");
        let backups = root.path().join("backups");
        let error = match Database::open(&db_path, &backups, MIGRATIONS, StartupMode::FirstLaunch) {
            Ok(_) => panic!("opening a directory as database must fail"),
            Err(error) => error,
        };
        assert!(matches!(*error.primary, DbError::Init(_)));
        assert!(error.cleanup.connection_close.is_none());
        assert!(error.cleanup.worker_panic.is_none());
    }

    #[test]
    fn configure_connection_uses_required_pragmas() {
        let root = tempdir().expect("tempdir");
        let conn = Connection::open(root.path().join("pragmas.db")).expect("open");
        configure_connection(&conn).expect("configure");
        let journal: String = conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .expect("journal mode");
        let synchronous: i64 = conn
            .query_row("PRAGMA synchronous", [], |row| row.get(0))
            .expect("synchronous");
        let foreign_keys: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .expect("foreign keys");
        assert_eq!(journal.to_ascii_lowercase(), "wal");
        assert_eq!(synchronous, 2, "synchronous=FULL");
        assert_eq!(foreign_keys, 1);
    }
}

#[cfg(test)]
mod shutdown_tests {
    use super::*;
    use crate::infrastructure::database::MIGRATIONS;
    use tempfile::tempdir;

    #[tokio::test]
    async fn concurrent_shutdown_waiters_share_one_successful_attempt() {
        let root = tempdir().expect("tempdir");
        let db_path = root.path().join("data").join("easygit.db");
        let backups = root.path().join("backups");
        let db = Database::open(&db_path, &backups, MIGRATIONS, StartupMode::FirstLaunch)
            .expect("database open");
        let first = db.clone();
        let second = db.clone();
        let (a, b) = tokio::join!(first.shutdown(), second.shutdown());
        assert_eq!(a.expect("shutdown a").state, ActorState::Closed);
        assert_eq!(b.expect("shutdown b").state, ActorState::Closed);
        assert_eq!(
            db.shutdown().await.expect("shutdown after closed").state,
            ActorState::Closed
        );
    }
}
