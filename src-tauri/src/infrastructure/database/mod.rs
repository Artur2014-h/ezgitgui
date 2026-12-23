mod actor;
mod error;
pub mod migrations;
mod recovery;
pub mod repository;
mod startup;
mod verify;

pub use actor::{
    AckOutcome, ActorState, CheckpointOutcome, CleanupErrors, ConnectionCloseOutcome, Database,
    ObserverStatus, SettingRow, ShutdownError, ShutdownErrorKind, ShutdownReport, StartupError,
    WorkerExit, WorkerJoinOutcome,
};
pub use error::DbError;
pub use migrations::MIGRATIONS;
pub use repository::SqliteSettingsRepository;
pub use startup::StartupMode;

use crate::infrastructure::filesystem::paths::AppPaths;

/// Runs startup detection and opens the SQLite worker thread.
pub fn open(paths: &AppPaths) -> Result<Database, StartupError> {
    let mode = startup::inspect(paths).map_err(|primary| StartupError {
        primary: Box::new(primary),
        cleanup: CleanupErrors::default(),
    })?;
    if mode == StartupMode::FirstLaunch {
        tracing::info!("first launch: creating a new local database");
    } else {
        tracing::info!("opening existing local database");
    }

    let database = Database::open(paths.db_path(), paths.backups_dir(), MIGRATIONS, mode)?;
    tracing::info!(schema_version = database.schema_version(), "database ready");
    Ok(database)
}
