use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const BOOTSTRAP_LOG_FILE: &str = "startup-error.log";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarlyDiagnosticReport {
    pub file_path: Option<PathBuf>,
    pub file_error: Option<String>,
}

fn format_cleanup(cleanup: &[String]) -> String {
    cleanup
        .iter()
        .filter(|item| !item.trim().is_empty())
        .map(|item| format!("cleanup[{item}]"))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn format_early_entry(code: &str, primary: &str, cleanup: &[String]) -> String {
    let mut line = format!("error_code={code} primary={primary}");
    let cleanup_text = format_cleanup(cleanup);
    if !cleanup_text.is_empty() {
        line.push(' ');
        line.push_str(&cleanup_text);
    }
    line.replace(['\r', '\n'], " ")
}

fn append_bootstrap_line(path: &Path, line: &str) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "bootstrap log path has no parent directory".to_owned())?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("cannot create bootstrap log directory: {error}"))?;

    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err("bootstrap log path is not a regular file".to_owned());
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("cannot inspect bootstrap log: {error}")),
    }

    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| format!("cannot open bootstrap log: {error}"))?;
    writeln!(file, "{line}").map_err(|error| format!("cannot write bootstrap log: {error}"))?;
    file.flush()
        .map_err(|error| format!("cannot flush bootstrap log: {error}"))
}

/// Writes a startup failure to the Windows debugger and a persistent bootstrap
/// log. The caller must pass already-sanitized primary/cleanup text. A broken
/// primary log directory falls back to the process temp directory.
pub fn report_startup_failure(
    logs_dir: Option<&Path>,
    code: &'static str,
    primary: &str,
    cleanup: &[String],
) -> EarlyDiagnosticReport {
    let line = format_early_entry(code, primary, cleanup);
    super::diagnostics::critical(&line);

    let mut errors = Vec::new();
    if let Some(dir) = logs_dir {
        let candidate = dir.join(BOOTSTRAP_LOG_FILE);
        match append_bootstrap_line(&candidate, &line) {
            Ok(()) => {
                return EarlyDiagnosticReport {
                    file_path: Some(candidate),
                    file_error: None,
                };
            }
            Err(error) => errors.push(error),
        }
    }

    let fallback_dir = std::env::temp_dir().join("EasyGit");
    let fallback = fallback_dir.join(BOOTSTRAP_LOG_FILE);
    match append_bootstrap_line(&fallback, &line) {
        Ok(()) => EarlyDiagnosticReport {
            file_path: Some(fallback),
            file_error: if errors.is_empty() {
                None
            } else {
                Some(errors.join("; "))
            },
        },
        Err(error) => {
            errors.push(error);
            EarlyDiagnosticReport {
                file_path: None,
                file_error: Some(errors.join("; ")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_primary_and_cleanup_separately() {
        let cleanup = vec![
            "connection close failed".to_owned(),
            "worker panic".to_owned(),
        ];
        let line = format_early_entry("DB_STARTUP_FAILED", "primary failure", &cleanup);
        assert!(line.contains("error_code=DB_STARTUP_FAILED"));
        assert!(line.contains("primary=primary failure"));
        assert!(line.contains("cleanup[connection close failed]"));
        assert!(line.contains("cleanup[worker panic]"));
        assert!(!line.contains('\n'));
    }

    #[test]
    fn report_writes_persistent_file_and_falls_back_to_temp() {
        let root = tempfile::tempdir().expect("tempdir");
        let logs = root.path().join("logs");
        let report = report_startup_failure(
            Some(&logs),
            "STARTUP_TEST",
            "safe primary message",
            &["cleanup detail".to_owned()],
        );
        let path = report.file_path.expect("bootstrap file path");
        let text = fs::read_to_string(&path).expect("read bootstrap log");
        assert!(text.contains("STARTUP_TEST"));
        assert!(text.contains("primary=safe primary message"));
        assert!(text.contains("cleanup[cleanup detail]"));
    }

    #[test]
    fn report_falls_back_when_primary_log_dir_is_a_file() {
        let root = tempfile::tempdir().expect("tempdir");
        let bad_logs = root.path().join("logs");
        fs::write(&bad_logs, b"not a directory").expect("file");
        let report = report_startup_failure(
            Some(&bad_logs),
            "STARTUP_FALLBACK",
            "safe primary message",
            &[],
        );
        assert!(report.file_path.is_some());
        assert!(report.file_error.is_some());
    }

    #[test]
    fn rejects_symlink_bootstrap_file() {
        let root = tempfile::tempdir().expect("tempdir");
        let target = root.path().join("target.log");
        fs::write(&target, b"target").expect("target");
        let link = root.path().join("link.log");
        #[cfg(windows)]
        let result = std::os::windows::fs::symlink_file(&target, &link);
        #[cfg(not(windows))]
        let result = std::os::unix::fs::symlink(&target, &link);
        if result.is_err() {
            return;
        }
        assert!(append_bootstrap_line(&link, "test").is_err());
        assert_eq!(fs::read(&target).expect("target preserved"), b"target");
    }
}
