use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{fmt, EnvFilter};

pub mod diagnostics;
pub mod early;

static NEXT_REQUEST_ID: AtomicU64 = AtomicU64::new(1);

/// Generates a lightweight request id for structured command/application logs.
pub fn new_request_id() -> String {
    let sequence = NEXT_REQUEST_ID.fetch_add(1, Ordering::Relaxed);
    format!("req-{sequence}")
}

/// Keeps the non-blocking file writer alive for the lifetime of the process.
/// Dropping the guard flushes buffered log lines.
pub struct LoggingGuard {
    _file_guard: Option<WorkerGuard>,
}

pub struct LoggingInit {
    pub guard: LoggingGuard,
    pub file_sink_error: Option<String>,
}

pub fn init(logs_dir: &Path) -> LoggingInit {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,easygit_lib=debug"));

    let mut file_sink_error = None;
    let file_layer = match std::fs::create_dir_all(logs_dir) {
        Ok(()) => {
            let appender = tracing_appender::rolling::daily(logs_dir, "easygit.log");
            Some(tracing_appender::non_blocking(appender))
        }
        Err(error) => {
            let message = format!("cannot create log directory: {error}");
            file_sink_error = Some(message.clone());
            eprintln!("EasyGit: {message}; logging to stdout only");
            None
        }
    };

    let mut subscriber_error = None;
    let guard = match file_layer {
        Some((writer, guard)) => {
            let result = tracing_subscriber::registry()
                .with(filter)
                .with(fmt::layer().with_writer(std::io::stdout).with_ansi(false))
                .with(fmt::layer().with_writer(writer).with_ansi(false))
                .try_init();
            if let Err(error) = result {
                let message = format!("tracing subscriber was already initialized: {error}");
                eprintln!("EasyGit: {message}");
                subscriber_error = Some(message);
            }
            LoggingGuard {
                _file_guard: Some(guard),
            }
        }
        None => {
            let result = tracing_subscriber::registry()
                .with(filter)
                .with(fmt::layer().with_writer(std::io::stdout).with_ansi(false))
                .try_init();
            if let Err(error) = result {
                let message = format!("tracing subscriber was already initialized: {error}");
                eprintln!("EasyGit: {message}");
                subscriber_error = Some(message);
            }
            LoggingGuard { _file_guard: None }
        }
    };

    if file_sink_error.is_none() {
        file_sink_error = subscriber_error;
    }
    LoggingInit {
        guard,
        file_sink_error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logging_init_reports_file_sink_failure_instead_of_hiding_it() {
        let root = tempfile::tempdir().expect("tempdir");
        let bad_logs = root.path().join("logs");
        std::fs::write(&bad_logs, b"not a directory").expect("write file");
        let init_result = init(&bad_logs);
        assert!(
            init_result.file_sink_error.is_some(),
            "file sink failure must be reported"
        );
        drop(init_result.guard);
    }
}
