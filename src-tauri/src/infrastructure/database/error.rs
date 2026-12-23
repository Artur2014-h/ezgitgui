use serde_json::Value;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("database is closed")]
    Closed,
    #[error("database is shutting down")]
    ShuttingDown,
    #[error("database command queue is full")]
    QueueFull,
    #[error("database shutdown failed")]
    ShutdownFailed,
    #[error("database worker is unavailable")]
    WorkerUnavailable,
    #[error("database worker terminated unexpectedly")]
    WorkerGone,
    #[error("database request timed out")]
    Timeout,
    #[error("database operation failed: {0}")]
    DatabaseOperationFailed(String),
    #[error("database initialization failed: {0}")]
    Init(String),
    #[error("database I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("database schema v{found} is newer than supported v{supported}")]
    SchemaTooNew { found: u32, supported: u32 },
    #[error("database migration state is corrupt: {0}")]
    MigrationStateCorrupt(String),
    #[error("database migration v{version} failed: {source}")]
    MigrationFailed {
        version: u32,
        #[source]
        source: rusqlite::Error,
    },
    #[error("database integrity check failed: {0}")]
    Corrupt(String),
    #[error("database backup failed: {message}")]
    BackupFailed {
        message: String,
        cleanup_failures: Vec<String>,
    },
    #[error("{message}")]
    StartupBlocked {
        code: &'static str,
        message: String,
        details: Option<Value>,
    },
}
