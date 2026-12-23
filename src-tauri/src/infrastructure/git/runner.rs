use std::io::{self, Read};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::cancellation::CancellationToken;
use super::error::{CleanupError, GitError, GitErrorKind, OutputStream};
use super::git_command::GitCommand;
use super::limits::{DIFF_STDOUT_LIMIT, GIT_STDERR_LIMIT, GIT_TIMEOUT, PROCESS_CLEANUP_TIMEOUT};

const READ_CHUNK_SIZE: usize = 8 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(5);

/// Runtime limits for one Git process. Defaults are the approved Stage 4
/// limits; callers can override per operation without duplicating constants.
#[derive(Debug, Clone)]
pub struct RunOptions {
    timeout: Duration,
    stdout_limit: usize,
    stderr_limit: usize,
    cancellation: Option<CancellationToken>,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            timeout: GIT_TIMEOUT,
            stdout_limit: DIFF_STDOUT_LIMIT,
            stderr_limit: GIT_STDERR_LIMIT,
            cancellation: None,
        }
    }
}

impl RunOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_stdout_limit(mut self, stdout_limit: usize) -> Self {
        self.stdout_limit = stdout_limit;
        self
    }

    pub fn with_stderr_limit(mut self, stderr_limit: usize) -> Self {
        self.stderr_limit = stderr_limit;
        self
    }

    pub fn with_cancellation(mut self, cancellation: CancellationToken) -> Self {
        self.cancellation = Some(cancellation);
        self
    }
}

/// Successful Git process output. Non-zero exits are returned as errors, so
/// this type only represents a confirmed successful exit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Bounded Git process runner. Production callers can only execute a
/// `GitCommand`; the process command builder is private to Infrastructure.
#[derive(Debug, Clone, Copy, Default)]
pub struct GitRunner;

impl GitRunner {
    pub fn run(command: &GitCommand, options: &RunOptions) -> Result<GitOutput, GitError> {
        let started = Instant::now();
        let resolved = super::git_executable::GitExecutable::resolve()
            .map_err(|_| GitError::simple(GitErrorKind::ExecutableNotFound))?;
        let result = run_process(command.prepare(&resolved), options);
        match &result {
            Ok(output) => tracing::debug!(
                operation = command.operation_name(),
                elapsed = ?started.elapsed(),
                stdout_bytes = output.stdout.len(),
                stderr_bytes = output.stderr.len(),
                "git process completed"
            ),
            Err(error) => {
                if matches!(error.kind(), GitErrorKind::Cancelled) {
                    tracing::debug!(
                        operation = command.operation_name(),
                        elapsed = ?started.elapsed(),
                        error_code = "GIT_CANCELLED",
                        "git process cancelled"
                    );
                } else {
                    tracing::warn!(
                        operation = command.operation_name(),
                        elapsed = ?started.elapsed(),
                        error = %error,
                        cleanup_error_count = error.cleanup_errors().len(),
                        "git process failed"
                    );
                }
                for cleanup in error.cleanup_errors() {
                    tracing::warn!(
                        operation = command.operation_name(),
                        cleanup = %cleanup,
                        "git process cleanup error"
                    );
                }
            }
        }
        result
    }
}

#[derive(Debug)]
enum ReaderFailure {
    LimitExceeded { limit: usize },
    ReadFailed { message: String },
}

type ReaderResult = Result<Vec<u8>, ReaderFailure>;

struct ReaderHandle {
    stream: OutputStream,
    receiver: Receiver<ReaderResult>,
    join: Option<JoinHandle<()>>,
    result: Option<ReaderResult>,
    disconnected: bool,
}

impl ReaderHandle {
    fn spawn(
        reader: impl Read + Send + 'static,
        stream: OutputStream,
        limit: usize,
    ) -> io::Result<Self> {
        let (sender, receiver) = mpsc::channel();
        let thread_name = match stream {
            OutputStream::Stdout => "git-stdout-reader",
            OutputStream::Stderr => "git-stderr-reader",
        };
        let join = thread::Builder::new()
            .name(thread_name.to_owned())
            .spawn(move || {
                let result = read_stream(reader, limit);
                // Receiver may be gone during exceptional cleanup; dropping
                // the send error is safe because the thread is ending.
                let _ = sender.send(result);
            })?;
        Ok(Self {
            stream,
            receiver,
            join: Some(join),
            result: None,
            disconnected: false,
        })
    }

    fn poll(&mut self) {
        if self.result.is_some() {
            return;
        }
        match self.receiver.try_recv() {
            Ok(result) => {
                self.result = Some(result);
                self.disconnected = false;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.disconnected = true;
            }
        }
    }

    fn has_result(&self) -> bool {
        self.result.is_some()
    }

    fn error_kind(&self) -> Option<GitErrorKind> {
        match self.result.as_ref()? {
            Ok(_) => None,
            Err(ReaderFailure::LimitExceeded { limit }) => Some(match self.stream {
                OutputStream::Stdout => GitErrorKind::StdoutLimitExceeded { limit: *limit },
                OutputStream::Stderr => GitErrorKind::StderrLimitExceeded { limit: *limit },
            }),
            Err(ReaderFailure::ReadFailed { message }) => Some(GitErrorKind::StreamReadFailed {
                stream: self.stream,
                message: message.clone(),
            }),
        }
    }

    fn unexpected_termination(&self) -> bool {
        self.result.is_none()
            && self.disconnected
            && self.join.as_ref().is_some_and(JoinHandle::is_finished)
    }

    fn take_success_output(&mut self) -> Result<Vec<u8>, GitErrorKind> {
        match self.result.take() {
            Some(Ok(bytes)) => Ok(bytes),
            Some(Err(ReaderFailure::LimitExceeded { limit })) => Err(match self.stream {
                OutputStream::Stdout => GitErrorKind::StdoutLimitExceeded { limit },
                OutputStream::Stderr => GitErrorKind::StderrLimitExceeded { limit },
            }),
            Some(Err(ReaderFailure::ReadFailed { message })) => {
                Err(GitErrorKind::StreamReadFailed {
                    stream: self.stream,
                    message,
                })
            }
            None => Err(GitErrorKind::StreamReadFailed {
                stream: self.stream,
                message: "reader result was not available".to_owned(),
            }),
        }
    }
}

fn read_stream(mut reader: impl Read, limit: usize) -> ReaderResult {
    let mut output = Vec::new();
    let mut chunk = [0_u8; READ_CHUNK_SIZE];
    loop {
        let read = match reader.read(&mut chunk) {
            Ok(0) => return Ok(output),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                return Err(ReaderFailure::ReadFailed {
                    message: error.to_string(),
                });
            }
        };
        if read > limit.saturating_sub(output.len()) {
            return Err(ReaderFailure::LimitExceeded { limit });
        }
        output.extend_from_slice(&chunk[..read]);
    }
}

fn run_process(mut command: Command, options: &RunOptions) -> Result<GitOutput, GitError> {
    if options
        .cancellation
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
    {
        return Err(GitError::simple(GitErrorKind::Cancelled));
    }

    // The timeout budget starts before spawn and reader setup so a slow setup
    // cannot extend the configured limit on top of the process wait. OS spawn
    // itself is a blocking call and cannot be forcibly interrupted; the
    // deadline is enforced on the first loop iteration once the child exists.
    let started = Instant::now();

    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let kind = if error.kind() == io::ErrorKind::NotFound {
                GitErrorKind::ExecutableNotFound
            } else {
                GitErrorKind::SpawnFailed(error.to_string())
            };
            return Err(GitError::simple(kind));
        }
    };

    let Some(stdout_pipe) = child.stdout.take() else {
        let mut cleanup_errors = Vec::new();
        terminate_and_wait(&mut child, &mut cleanup_errors);
        return Err(GitError::with_cleanup(
            GitErrorKind::StreamReadFailed {
                stream: OutputStream::Stdout,
                message: "child stdout pipe was not created".to_owned(),
            },
            cleanup_errors,
        ));
    };
    let Some(stderr_pipe) = child.stderr.take() else {
        drop(stdout_pipe);
        let mut cleanup_errors = Vec::new();
        terminate_and_wait(&mut child, &mut cleanup_errors);
        return Err(GitError::with_cleanup(
            GitErrorKind::StreamReadFailed {
                stream: OutputStream::Stderr,
                message: "child stderr pipe was not created".to_owned(),
            },
            cleanup_errors,
        ));
    };

    let mut stdout_reader =
        match ReaderHandle::spawn(stdout_pipe, OutputStream::Stdout, options.stdout_limit) {
            Ok(reader) => reader,
            Err(error) => {
                drop(stderr_pipe);
                let mut cleanup_errors = Vec::new();
                terminate_and_wait(&mut child, &mut cleanup_errors);
                return Err(GitError::with_cleanup(
                    GitErrorKind::StreamReadFailed {
                        stream: OutputStream::Stdout,
                        message: format!("cannot start stdout reader thread: {error}"),
                    },
                    cleanup_errors,
                ));
            }
        };
    let mut stderr_reader =
        match ReaderHandle::spawn(stderr_pipe, OutputStream::Stderr, options.stderr_limit) {
            Ok(reader) => reader,
            Err(error) => {
                let mut cleanup_errors = Vec::new();
                terminate_and_wait(&mut child, &mut cleanup_errors);
                finish_reader(&mut stdout_reader, &mut cleanup_errors);
                return Err(GitError::with_cleanup(
                    GitErrorKind::StreamReadFailed {
                        stream: OutputStream::Stderr,
                        message: format!("cannot start stderr reader thread: {error}"),
                    },
                    cleanup_errors,
                ));
            }
        };

    let mut status: Option<ExitStatus> = None;
    let mut primary_error: Option<GitErrorKind> = None;
    let mut after_exit_deadline: Option<Instant> = None;

    loop {
        stdout_reader.poll();
        stderr_reader.poll();

        if primary_error.is_none() {
            primary_error = stdout_reader
                .error_kind()
                .or_else(|| stderr_reader.error_kind());
        }
        if primary_error.is_none() {
            if stdout_reader.unexpected_termination() {
                primary_error = Some(GitErrorKind::StreamReadFailed {
                    stream: OutputStream::Stdout,
                    message: "stdout reader ended without a result".to_owned(),
                });
            } else if stderr_reader.unexpected_termination() {
                primary_error = Some(GitErrorKind::StreamReadFailed {
                    stream: OutputStream::Stderr,
                    message: "stderr reader ended without a result".to_owned(),
                });
            }
        }
        if primary_error.is_none()
            && options
                .cancellation
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
        {
            primary_error = Some(GitErrorKind::Cancelled);
        }
        if primary_error.is_none() && started.elapsed() >= options.timeout {
            primary_error = Some(GitErrorKind::Timeout {
                timeout: options.timeout,
            });
        }

        if status.is_none() {
            match child.try_wait() {
                Ok(Some(exit_status)) => {
                    status = Some(exit_status);
                    after_exit_deadline = Instant::now().checked_add(PROCESS_CLEANUP_TIMEOUT);
                }
                Ok(None) => {}
                Err(error) => {
                    if primary_error.is_none() {
                        primary_error = Some(GitErrorKind::ProcessWaitFailed(error.to_string()));
                    }
                }
            }
        }

        if primary_error.is_some() {
            break;
        }

        let stdout_done = stdout_reader.has_result();
        let stderr_done = stderr_reader.has_result();
        if status.is_some() && stdout_done && stderr_done {
            if options
                .cancellation
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
            {
                primary_error = Some(GitErrorKind::Cancelled);
            }
            break;
        }
        if status.is_some()
            && (!stdout_done || !stderr_done)
            && after_exit_deadline.is_some_and(|deadline| Instant::now() >= deadline)
        {
            let stream = if !stdout_done {
                OutputStream::Stdout
            } else {
                OutputStream::Stderr
            };
            primary_error = Some(GitErrorKind::StreamReadFailed {
                stream,
                message: "reader did not finish after process exit".to_owned(),
            });
            break;
        }

        thread::sleep(POLL_INTERVAL);
    }

    let mut cleanup_errors = Vec::new();
    if primary_error.is_some() && status.is_none() {
        terminate_and_wait(&mut child, &mut cleanup_errors);
    }
    finish_reader(&mut stdout_reader, &mut cleanup_errors);
    finish_reader(&mut stderr_reader, &mut cleanup_errors);

    if let Some(primary_error) = primary_error {
        return Err(GitError::with_cleanup(primary_error, cleanup_errors));
    }

    if !cleanup_errors.is_empty() {
        let stream = cleanup_errors
            .iter()
            .find_map(|error| match error {
                CleanupError::ReaderJoinFailed { stream, .. }
                | CleanupError::ReaderJoinTimedOut { stream, .. }
                | CleanupError::ReaderFailed { stream, .. } => Some(*stream),
                CleanupError::KillFailed(_)
                | CleanupError::WaitFailed(_)
                | CleanupError::WaitTimedOut(_) => None,
            })
            .unwrap_or(OutputStream::Stdout);
        return Err(GitError::with_cleanup(
            GitErrorKind::StreamReadFailed {
                stream,
                message: "reader cleanup failed".to_owned(),
            },
            cleanup_errors,
        ));
    }

    let stdout = match stdout_reader.take_success_output() {
        Ok(bytes) => bytes,
        Err(kind) => return Err(GitError::with_cleanup(kind, cleanup_errors)),
    };
    let stderr = match stderr_reader.take_success_output() {
        Ok(bytes) => bytes,
        Err(kind) => return Err(GitError::with_cleanup(kind, cleanup_errors)),
    };

    let exit_status = status.expect("loop only completes success after process exit");
    if !exit_status.success() {
        return Err(GitError::with_cleanup(
            GitErrorKind::NonZeroExit {
                code: exit_status.code(),
                stderr,
            },
            cleanup_errors,
        ));
    }

    Ok(GitOutput { stdout, stderr })
}

fn terminate_and_wait(child: &mut Child, cleanup_errors: &mut Vec<CleanupError>) {
    match child.try_wait() {
        Ok(Some(_)) => return,
        Ok(None) => {}
        Err(error) => {
            cleanup_errors.push(CleanupError::WaitFailed(error.to_string()));
        }
    }

    if let Err(error) = child.kill() {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) => {
                cleanup_errors.push(CleanupError::KillFailed(error.to_string()));
            }
            Err(wait_error) => {
                cleanup_errors.push(CleanupError::KillFailed(error.to_string()));
                cleanup_errors.push(CleanupError::WaitFailed(wait_error.to_string()));
                return;
            }
        }
    }
    wait_for_exit(child, cleanup_errors);
}

fn wait_for_exit(child: &mut Child, cleanup_errors: &mut Vec<CleanupError>) {
    let deadline = Instant::now() + PROCESS_CLEANUP_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) => {
                if Instant::now() >= deadline {
                    cleanup_errors.push(CleanupError::WaitTimedOut(PROCESS_CLEANUP_TIMEOUT));
                    return;
                }
                thread::sleep(POLL_INTERVAL);
            }
            Err(error) => {
                cleanup_errors.push(CleanupError::WaitFailed(error.to_string()));
                return;
            }
        }
    }
}

fn finish_reader(handle: &mut ReaderHandle, cleanup_errors: &mut Vec<CleanupError>) {
    let deadline = Instant::now() + PROCESS_CLEANUP_TIMEOUT;
    loop {
        handle.poll();
        let finished = handle.join.as_ref().is_none_or(JoinHandle::is_finished);
        if finished {
            break;
        }
        if Instant::now() >= deadline {
            cleanup_errors.push(CleanupError::ReaderJoinTimedOut {
                stream: handle.stream,
                timeout: PROCESS_CLEANUP_TIMEOUT,
            });
            // Detach rather than block forever. The process has already been
            // reaped; this can only persist if an external process inherited
            // the pipe handle (GitCommand disables helper programs).
            handle.join = None;
            handle.poll();
            return;
        }
        thread::sleep(POLL_INTERVAL);
    }

    let panicked = match handle.join.take() {
        Some(join) => join.join().is_err(),
        None => false,
    };
    if panicked {
        cleanup_errors.push(CleanupError::ReaderJoinFailed {
            stream: handle.stream,
            message: "reader thread panicked".to_owned(),
        });
    }
    handle.poll();
    if handle.result.is_none() && !panicked {
        cleanup_errors.push(CleanupError::ReaderFailed {
            stream: handle.stream,
            message: "reader thread ended without a result".to_owned(),
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;

    fn helper_command(args: &[&str]) -> Command {
        let helper_name = if cfg!(windows) {
            "git_runner_test_helper.exe"
        } else {
            "git_runner_test_helper"
        };
        let current = std::env::current_exe().expect("current test executable");
        let helper = current
            .ancestors()
            .skip(1)
            .map(|directory| directory.join(helper_name))
            .find(|candidate| candidate.is_file())
            .unwrap_or_else(|| {
                panic!(
                    "test helper binary {helper_name} was not found near {}",
                    current.display()
                )
            });
        let mut command = Command::new(helper);
        command.args(args);
        command
    }

    fn marker_path(temp: &tempfile::TempDir, name: &str) -> String {
        temp.path().join(name).to_string_lossy().into_owned()
    }

    fn wait_for_file(path: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if std::path::Path::new(path).exists() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn success_returns_stdout_and_stderr() {
        let output = run_process(helper_command(&["hello"]), &RunOptions::new())
            .expect("helper should succeed");
        assert_eq!(output.stdout, b"hello stdout\n");
        assert_eq!(output.stderr, b"hello stderr\n");
    }

    #[test]
    fn nonzero_exit_reports_code_and_preserves_stderr_internally() {
        let error = run_process(helper_command(&["fail"]), &RunOptions::new())
            .expect_err("helper must fail");
        assert!(matches!(
            error.kind(),
            GitErrorKind::NonZeroExit {
                code: Some(7),
                stderr
            } if stderr == b"failure detail\n"
        ));
        assert!(!error.to_string().contains("failure detail"));
        assert!(error.cleanup_errors().is_empty());
    }

    #[test]
    fn missing_executable_maps_to_executable_not_found() {
        let command = Command::new("ezgitgui_missing_git_executable_for_test");
        let error =
            run_process(command, &RunOptions::new()).expect_err("missing executable must fail");
        assert!(matches!(error.kind(), GitErrorKind::ExecutableNotFound));
    }

    #[test]
    fn stdout_and_stderr_are_read_in_parallel_and_bounded() {
        let options = RunOptions::new()
            .with_timeout(Duration::from_secs(5))
            .with_stdout_limit(300_000)
            .with_stderr_limit(300_000);
        let output = run_process(helper_command(&["both", "200000"]), &options)
            .expect("parallel readers must drain both pipes");
        assert_eq!(output.stdout.len(), 200_000);
        assert_eq!(output.stderr.len(), 200_000);
        assert!(output.stdout.iter().all(|byte| *byte == b'o'));
        assert!(output.stderr.iter().all(|byte| *byte == b'e'));
    }

    #[test]
    fn stdout_limit_returns_error_without_partial_success() {
        let error = run_process(
            helper_command(&["stdout", "10000"]),
            &RunOptions::new().with_stdout_limit(1024),
        )
        .expect_err("stdout exceeds limit");
        assert!(matches!(
            error.kind(),
            GitErrorKind::StdoutLimitExceeded { limit: 1024 }
        ));
        assert!(error.cleanup_errors().is_empty(), "{error:?}");
    }

    #[test]
    fn stderr_limit_returns_error() {
        let error = run_process(
            helper_command(&["stderr", "10000"]),
            &RunOptions::new().with_stderr_limit(1024),
        )
        .expect_err("stderr exceeds limit");
        assert!(matches!(
            error.kind(),
            GitErrorKind::StderrLimitExceeded { limit: 1024 }
        ));
        assert!(error.cleanup_errors().is_empty(), "{error:?}");
    }

    #[test]
    fn timeout_kills_process_waits_and_leaves_no_late_marker() {
        let temp = tempfile::tempdir().expect("tempdir");
        let started = marker_path(&temp, "started");
        let completed = marker_path(&temp, "completed");
        let started_at = Instant::now();
        let error = run_process(
            helper_command(&["signal-sleep", &started, "900", &completed]),
            &RunOptions::new().with_timeout(Duration::from_millis(250)),
        )
        .expect_err("helper must time out");
        assert!(matches!(
            error.kind(),
            GitErrorKind::Timeout { timeout } if *timeout == Duration::from_millis(250)
        ));
        assert!(error.cleanup_errors().is_empty(), "{error:?}");
        assert!(
            started_at.elapsed() < Duration::from_secs(3),
            "cleanup must be bounded"
        );
        assert!(
            wait_for_file(&started),
            "helper should have started before timeout"
        );
        assert!(!std::path::Path::new(&completed).exists());
        thread::sleep(Duration::from_millis(800));
        assert!(
            !std::path::Path::new(&completed).exists(),
            "killed process must not complete later"
        );
    }

    #[test]
    fn cancellation_kills_process_is_idempotent_and_leaves_no_late_marker() {
        let temp = tempfile::tempdir().expect("tempdir");
        let started = marker_path(&temp, "started");
        let completed = marker_path(&temp, "completed");
        let token = CancellationToken::new();
        let run_token = token.clone();
        let command = helper_command(&["signal-sleep", &started, "900", &completed]);
        let started_at = Instant::now();
        let handle = thread::spawn(move || {
            run_process(
                command,
                &RunOptions::new()
                    .with_timeout(Duration::from_secs(5))
                    .with_cancellation(run_token),
            )
        });
        assert!(wait_for_file(&started), "helper should have started");
        token.cancel();
        token.cancel();
        let error = handle
            .join()
            .expect("runner thread must not panic")
            .expect_err("cancelled process must fail");
        assert!(matches!(error.kind(), GitErrorKind::Cancelled));
        assert!(error.cleanup_errors().is_empty(), "{error:?}");
        assert!(
            started_at.elapsed() < Duration::from_secs(3),
            "cancellation cleanup must be bounded"
        );
        assert!(!std::path::Path::new(&completed).exists());
        thread::sleep(Duration::from_millis(800));
        assert!(
            !std::path::Path::new(&completed).exists(),
            "cancelled process must not complete later"
        );
    }

    #[test]
    fn cancellation_before_spawn_does_not_start_process() {
        let temp = tempfile::tempdir().expect("tempdir");
        let started = marker_path(&temp, "started");
        let completed = marker_path(&temp, "completed");
        let token = CancellationToken::new();
        token.cancel();
        token.cancel();
        let started_at = Instant::now();
        let error = run_process(
            helper_command(&["signal-sleep", &started, "100", &completed]),
            &RunOptions::new().with_cancellation(token),
        )
        .expect_err("already cancelled operation must fail");
        assert!(matches!(error.kind(), GitErrorKind::Cancelled));
        assert!(error.cleanup_errors().is_empty());
        assert!(started_at.elapsed() < Duration::from_millis(500));
        assert!(!std::path::Path::new(&started).exists());
    }

    #[test]
    fn cancellation_and_normal_exit_race_stays_consistent() {
        for _ in 0..25 {
            let token = CancellationToken::new();
            let run_token = token.clone();
            let command = helper_command(&["noop"]);
            let handle = thread::spawn(move || {
                run_process(command, &RunOptions::new().with_cancellation(run_token))
            });
            token.cancel();
            token.cancel();
            let result = handle.join().expect("runner thread must not panic");
            match result {
                Ok(output) => {
                    assert!(output.stdout.is_empty());
                    assert!(output.stderr.is_empty());
                }
                Err(error) => {
                    assert!(matches!(error.kind(), GitErrorKind::Cancelled));
                    assert!(error.cleanup_errors().is_empty(), "{error:?}");
                }
            }
        }
    }

    #[test]
    fn read_stream_retries_interrupted_and_reports_read_errors() {
        struct FailingReader {
            calls: usize,
        }
        impl Read for FailingReader {
            fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
                self.calls += 1;
                if self.calls == 1 {
                    Err(io::Error::new(io::ErrorKind::Interrupted, "retry"))
                } else {
                    Err(io::Error::other("simulated read failure"))
                }
            }
        }

        let mut reader = FailingReader { calls: 0 };
        let result = read_stream(&mut reader, 1024).expect_err("read must fail");
        assert_eq!(reader.calls, 2);
        assert!(matches!(
            result,
            ReaderFailure::ReadFailed { message } if message.contains("simulated read failure")
        ));
    }

    #[test]
    fn read_stream_enforces_limit_while_reading_not_after_accumulation() {
        struct CountingReader {
            chunks_read: usize,
        }
        impl Read for CountingReader {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                self.chunks_read += 1;
                buffer[..4].copy_from_slice(b"abcd");
                Ok(4)
            }
        }

        let mut reader = CountingReader { chunks_read: 0 };
        let result = read_stream(&mut reader, 10).expect_err("limit must be enforced");
        assert_eq!(reader.chunks_read, 3);
        assert!(matches!(result, ReaderFailure::LimitExceeded { limit: 10 }));
    }

    #[test]
    fn panicked_reader_is_reported_as_cleanup_error() {
        let (sender, receiver) = mpsc::channel();
        let join = thread::spawn(move || {
            drop(sender);
            panic!("simulated reader panic");
        });
        let mut handle = ReaderHandle {
            stream: OutputStream::Stdout,
            receiver,
            join: Some(join),
            result: None,
            disconnected: false,
        };
        let mut cleanup_errors = Vec::new();
        finish_reader(&mut handle, &mut cleanup_errors);
        assert!(matches!(
            cleanup_errors.as_slice(),
            [CleanupError::ReaderJoinFailed {
                stream: OutputStream::Stdout,
                ..
            }]
        ));
    }
}
