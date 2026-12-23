use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::application::ports::RepositoryError;
use crate::errors::codes;
use crate::errors::DiagnosticContext;
use crate::infrastructure::database::DbError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "PascalCase")]
pub enum ErrorCategory {
    Validation,
    NotFound,
    Conflict,
    Database,
    Permission,
    Io,
    Internal,
    Unavailable,
}

/// Error envelope returned to the frontend. Technical details stay in Rust
/// diagnostics and are never placed into this DTO automatically.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    pub category: ErrorCategory,
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    #[ts(type = "unknown")]
    pub details: Option<Value>,
    pub retryable: bool,
}

impl AppError {
    pub fn new(
        category: ErrorCategory,
        code: impl Into<String>,
        message: impl Into<String>,
        retryable: bool,
    ) -> Self {
        Self {
            category,
            code: code.into(),
            message: message.into(),
            details: None,
            retryable,
        }
    }

    pub fn validation(message: impl Into<String>) -> Self {
        Self::new(
            ErrorCategory::Validation,
            codes::VALIDATION_ERROR,
            message,
            false,
        )
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(
            ErrorCategory::Internal,
            codes::INTERNAL_ERROR,
            message,
            false,
        )
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn from_db_error(error: DbError, _operation: &'static str) -> Self {
        match &error {
            DbError::Closed => Self::new(
                ErrorCategory::Database,
                codes::DB_CLOSED,
                "The local database is closed.",
                false,
            ),
            DbError::ShuttingDown => Self::new(
                ErrorCategory::Unavailable,
                codes::DB_SHUTTING_DOWN,
                "The local database is shutting down.",
                true,
            ),
            DbError::QueueFull => Self::new(
                ErrorCategory::Unavailable,
                codes::DB_QUEUE_FULL,
                "The local database is busy. Try again.",
                true,
            ),
            DbError::ShutdownFailed => Self::new(
                ErrorCategory::Unavailable,
                codes::DB_SHUTDOWN_FAILED,
                "The local database could not be shut down safely.",
                false,
            ),
            DbError::WorkerUnavailable | DbError::WorkerGone => Self::new(
                ErrorCategory::Unavailable,
                codes::DB_WORKER_UNAVAILABLE,
                "The local database worker is unavailable.",
                false,
            ),
            DbError::Timeout => Self::new(
                ErrorCategory::Unavailable,
                codes::DB_TIMEOUT,
                "The local database did not respond in time.",
                true,
            ),
            DbError::Init(_) => Self::new(
                ErrorCategory::Database,
                codes::DB_INIT_FAILED,
                "The local database could not be initialized.",
                false,
            ),
            DbError::Io(_) => Self::new(
                ErrorCategory::Io,
                codes::DB_IO_ERROR,
                "A local storage error occurred.",
                true,
            ),
            DbError::Sqlite(_) | DbError::DatabaseOperationFailed(_) => Self::new(
                ErrorCategory::Database,
                codes::DB_ERROR,
                "A local database error occurred.",
                true,
            ),
            DbError::SchemaTooNew { .. } => Self::new(
                ErrorCategory::Database,
                codes::DB_SCHEMA_TOO_NEW,
                "The local database schema is newer than this application supports.",
                false,
            ),
            DbError::MigrationStateCorrupt(_) => Self::new(
                ErrorCategory::Database,
                codes::DB_MIGRATION_STATE_CORRUPT,
                "The local database migration state is invalid.",
                false,
            ),
            DbError::MigrationFailed { .. } => Self::new(
                ErrorCategory::Database,
                codes::DB_MIGRATION_FAILED,
                "A local database migration failed.",
                false,
            ),
            DbError::Corrupt(_) => Self::new(
                ErrorCategory::Database,
                codes::DB_CORRUPT,
                "The local database appears to be corrupted.",
                false,
            ),
            DbError::BackupFailed { .. } => Self::new(
                ErrorCategory::Database,
                codes::DB_BACKUP_FAILED,
                "A safety backup could not be created.",
                false,
            ),
            DbError::StartupBlocked { code, message, .. } => {
                Self::new(ErrorCategory::Database, *code, message.clone(), false)
            }
        }
    }

    pub fn from_repository_error(error: RepositoryError, operation: &'static str) -> Self {
        let source = error.to_string();
        let mapped = match error {
            RepositoryError::Unavailable => Self::new(
                ErrorCategory::Unavailable,
                codes::DB_WORKER_UNAVAILABLE,
                "The local database worker is unavailable.",
                false,
            ),
            RepositoryError::ShuttingDown => Self::new(
                ErrorCategory::Unavailable,
                codes::DB_SHUTTING_DOWN,
                "The local database is shutting down.",
                true,
            ),
            RepositoryError::QueueFull => Self::new(
                ErrorCategory::Unavailable,
                codes::DB_QUEUE_FULL,
                "The local database is busy. Try again.",
                true,
            ),
            RepositoryError::OperationFailed(_) => Self::new(
                ErrorCategory::Database,
                codes::DB_ERROR,
                "A local database error occurred.",
                true,
            ),
        };
        let diagnostic = DiagnosticContext::new("application", operation, source);
        diagnostic.log_error(&mapped.code);
        mapped
    }
}

impl From<DbError> for AppError {
    fn from(error: DbError) -> Self {
        Self::from_db_error(error, "database")
    }
}

impl From<RepositoryError> for AppError {
    fn from(error: RepositoryError) -> Self {
        Self::from_repository_error(error, "settings")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_error_mapping_never_leaks_technical_details() {
        let internal = DbError::Init("C:\\secret\\easygit.db: SQLite detail".to_owned());
        let error = AppError::from_db_error(internal, "test");
        assert_eq!(error.category, ErrorCategory::Database);
        assert_eq!(error.code, codes::DB_INIT_FAILED);
        assert!(!error.message.contains("secret"));
        assert!(!error.message.contains("SQLite"));
    }

    #[test]
    fn repository_unavailable_maps_to_unavailable_category() {
        let error = AppError::from_repository_error(RepositoryError::Unavailable, "settings.get");
        assert_eq!(error.category, ErrorCategory::Unavailable);
        assert_eq!(error.code, codes::DB_WORKER_UNAVAILABLE);
    }

    #[test]
    fn app_error_serializes_category_and_safe_message() {
        let error =
            AppError::from_db_error(DbError::Init("SQLite detail C:\\secret".to_owned()), "test");
        let json = serde_json::to_value(&error).expect("serialize");
        assert_eq!(json["category"], "Database");
        assert_eq!(json["code"], codes::DB_INIT_FAILED);
        assert!(!json.to_string().contains("secret"));
    }
}
