use crate::application::ports::{BoxFuture, RepositoryError, SettingRow, SettingsRepository};
use crate::infrastructure::database::{Database, DbError};

/// SQLite-backed implementation of the application settings port.
pub struct SqliteSettingsRepository {
    database: Database,
}

impl SqliteSettingsRepository {
    pub fn new(database: Database) -> Self {
        Self { database }
    }
}

fn map_error(error: DbError) -> RepositoryError {
    match error {
        DbError::Closed => RepositoryError::Unavailable,
        DbError::ShuttingDown => RepositoryError::ShuttingDown,
        DbError::QueueFull => RepositoryError::QueueFull,
        DbError::WorkerUnavailable | DbError::WorkerGone => RepositoryError::Unavailable,
        other => RepositoryError::OperationFailed(other.to_string()),
    }
}

impl SettingsRepository for SqliteSettingsRepository {
    fn load_settings<'a>(&'a self) -> BoxFuture<'a, Result<Vec<SettingRow>, RepositoryError>> {
        Box::pin(async move {
            let rows = self.database.load_settings().await.map_err(map_error)?;
            Ok(rows
                .into_iter()
                .map(|row| SettingRow {
                    key: row.key,
                    value_json: row.value_json,
                    updated_at: row.updated_at,
                })
                .collect())
        })
    }

    fn upsert_settings<'a>(
        &'a self,
        entries: Vec<(String, String)>,
    ) -> BoxFuture<'a, Result<(), RepositoryError>> {
        Box::pin(async move {
            self.database
                .upsert_settings(entries)
                .await
                .map_err(map_error)
        })
    }
}
