use std::future::Future;
use std::pin::Pin;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingRow {
    pub key: String,
    pub value_json: String,
    pub updated_at: i64,
}

/// Repository port for persisted application settings. Application services
/// depend on this abstraction, never on the SQLite actor directly.
pub trait SettingsRepository: Send + Sync {
    fn load_settings<'a>(&'a self) -> BoxFuture<'a, Result<Vec<SettingRow>, RepositoryError>>;
    fn upsert_settings<'a>(
        &'a self,
        entries: Vec<(String, String)>,
    ) -> BoxFuture<'a, Result<(), RepositoryError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepositoryError {
    Unavailable,
    ShuttingDown,
    QueueFull,
    OperationFailed(String),
}

impl std::fmt::Display for RepositoryError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable => formatter.write_str("database worker is unavailable"),
            Self::ShuttingDown => formatter.write_str("database is shutting down"),
            Self::QueueFull => formatter.write_str("database command queue is full"),
            Self::OperationFailed(message) => {
                write!(formatter, "database operation failed: {message}")
            }
        }
    }
}

impl std::error::Error for RepositoryError {}
