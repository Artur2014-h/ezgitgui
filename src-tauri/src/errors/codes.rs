pub const INTERNAL_ERROR: &str = "INTERNAL_ERROR";
pub const VALIDATION_ERROR: &str = "VALIDATION_ERROR";

pub const DB_CLOSED: &str = "DB_CLOSED";
pub const DB_TIMEOUT: &str = "DB_TIMEOUT";
pub const DB_INIT_FAILED: &str = "DB_INIT_FAILED";
pub const DB_IO_ERROR: &str = "DB_IO_ERROR";
pub const DB_ERROR: &str = "DB_ERROR";
pub const DB_QUEUE_FULL: &str = "DB_QUEUE_FULL";
pub const DB_SHUTTING_DOWN: &str = "DB_SHUTTING_DOWN";
pub const DB_SHUTDOWN_FAILED: &str = "DB_SHUTDOWN_FAILED";
pub const DB_WORKER_UNAVAILABLE: &str = "DB_WORKER_UNAVAILABLE";
pub const DB_SCHEMA_TOO_NEW: &str = "DB_SCHEMA_TOO_NEW";
pub const DB_MIGRATION_STATE_CORRUPT: &str = "DB_MIGRATION_STATE_CORRUPT";
pub const DB_MIGRATION_FAILED: &str = "DB_MIGRATION_FAILED";
pub const DB_CORRUPT: &str = "DB_CORRUPT";
pub const DB_BACKUP_FAILED: &str = "DB_BACKUP_FAILED";
pub const DB_RECOVERY_REQUIRED: &str = "DB_RECOVERY_REQUIRED";
pub const DB_FIRST_RUN_BLOCKED: &str = "DB_FIRST_RUN_BLOCKED";
pub const DB_UNSUPPORTED_LAYOUT: &str = "DB_UNSUPPORTED_LAYOUT";
pub const DIAGNOSTIC_RATE_LIMITED: &str = "DIAGNOSTIC_RATE_LIMITED";
pub const FRONTEND_RENDER_ERROR: &str = "FRONTEND_RENDER_ERROR";
pub const FRONTEND_UNHANDLED_ERROR: &str = "FRONTEND_UNHANDLED_ERROR";
pub const FRONTEND_EVENT_ERROR: &str = "FRONTEND_EVENT_ERROR";
pub const FRONTEND_UNKNOWN: &str = "FRONTEND_UNKNOWN";

pub const GIT_REPOSITORY_NOT_FOUND: &str = "GIT_REPOSITORY_NOT_FOUND";
pub const GIT_REPOSITORY_INVALID: &str = "GIT_REPOSITORY_INVALID";
pub const GIT_EXECUTABLE_NOT_FOUND: &str = "GIT_EXECUTABLE_NOT_FOUND";
pub const GIT_EXECUTION_FAILED: &str = "GIT_EXECUTION_FAILED";
pub const GIT_TIMEOUT: &str = "GIT_TIMEOUT";
pub const GIT_CANCELLED: &str = "GIT_CANCELLED";
pub const GIT_OUTPUT_INVALID: &str = "GIT_OUTPUT_INVALID";
pub const GIT_UNSUPPORTED_ENCODING: &str = "GIT_UNSUPPORTED_ENCODING";
pub const GIT_PATH_INVALID: &str = "GIT_PATH_INVALID";
pub const GIT_DIFF_TOO_LARGE: &str = "GIT_DIFF_TOO_LARGE";
pub const GIT_FILE_TOO_LARGE: &str = "GIT_FILE_TOO_LARGE";
pub const OPERATION_NOT_FOUND: &str = "OPERATION_NOT_FOUND";
pub const OPERATION_ALREADY_FINISHED: &str = "OPERATION_ALREADY_FINISHED";
pub const TOO_MANY_OPERATIONS: &str = "TOO_MANY_OPERATIONS";

/// Expected cancellation-race outcomes that are handled by clients without
/// retries. They are logged below error/warn level so they do not create false
/// alarms; all other errors keep their normal severity.
pub fn is_benign_operation_outcome(code: &str) -> bool {
    matches!(code, OPERATION_ALREADY_FINISHED | OPERATION_NOT_FOUND)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_only_expected_cancellation_race_outcomes_as_benign() {
        assert!(is_benign_operation_outcome(OPERATION_ALREADY_FINISHED));
        assert!(is_benign_operation_outcome(OPERATION_NOT_FOUND));
        assert!(!is_benign_operation_outcome(INTERNAL_ERROR));
        assert!(!is_benign_operation_outcome(GIT_CANCELLED));
        assert!(!is_benign_operation_outcome(GIT_EXECUTION_FAILED));
    }
}
