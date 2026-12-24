pub mod app_info;
pub mod changes;
pub mod diagnostics;
pub mod events;
pub mod history;
pub mod local_write;
pub mod settings;

use std::time::Instant;

use crate::errors::AppError;

pub(crate) fn log_command_result<T>(
    operation: &'static str,
    request_id: &str,
    started: Instant,
    result: &Result<T, AppError>,
) {
    let duration_ms = started.elapsed().as_millis() as u64;
    match result {
        Ok(_) => tracing::info!(
            component = "ipc",
            operation,
            request_id,
            duration_ms,
            "request completed"
        ),
        Err(error) if crate::errors::codes::is_benign_operation_outcome(&error.code) => {
            tracing::debug!(
                component = "ipc",
                operation,
                request_id,
                error_code = %error.code,
                duration_ms,
                "request finished with benign cancellation outcome"
            );
        }
        Err(error) => tracing::warn!(
            component = "ipc",
            operation,
            request_id,
            error_code = %error.code,
            duration_ms,
            "request failed"
        ),
    }
}
