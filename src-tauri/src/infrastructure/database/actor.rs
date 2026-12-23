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

fn drain_queue(rx: &mut mpsc::Receiver<DbCommand>) {
    while let Ok(command) = rx.try_recv() {
        match command {
            DbCommand::LoadSettings { reply } => {
                let _ = reply.send(Err(DbError::Closed));
            }
            DbCommand::UpsertSettings { reply, .. } => {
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
        assert_eq!(version, 1);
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
        assert_eq!(db.schema_version(), MIGRATIONS[0].version);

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
