#![cfg(windows)]
#![allow(dead_code)]

use std::ffi::{c_void, OsStr, OsString};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, RawHandle};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_INVALID_PARAMETER,
    HANDLE, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
    JobObjectExtendedLimitInformation, OpenJobObjectW, QueryInformationJobObject,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess, GetProcessTimes,
    InitializeProcThreadAttributeList, OpenProcess, ResumeThread, UpdateProcThreadAttribute,
    WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
    EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, STARTUPINFOW,
};

use crate::application::cancellation::CancellationToken;
use crate::application::durable_launch::{
    JobProcessLauncher, ProcessCleanupReport, ProcessControlError, ProcessLaunchFailure,
    ProcessWaitError, ProcessWaitOutcome, SuspendedProcessControl,
};
use crate::application::git_process::GitProcessSpec;
use crate::domain::recovery::{
    CleanupDiagnostic, CleanupDiagnosticKind, ConfirmationMethod, ConfirmedProcessState,
    ProcessConfirmation, ProcessState,
};

const JOB_OBJECT_QUERY: u32 = 0x0004;
const JOB_OBJECT_TERMINATE: u32 = 0x0008;
const JOB_CREATE_FLAGS: u32 =
    CREATE_SUSPENDED | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT;
const POLL_INTERVAL: Duration = Duration::from_millis(5);
const JOB_CLEANUP_TIMEOUT: Duration = Duration::from_secs(1);
const STILL_ACTIVE_EXIT_CODE: u32 = 259;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobProcessErrorKind {
    JobCreationFailed(String),
    JobConfigurationFailed(String),
    PipeCreationFailed(String),
    ProcessCreationFailed(String),
    JobAssignmentFailed(String),
    ProcessMetadataFailed(String),
    ResumeFailed(String),
    WaitFailed(String),
    Timeout(Duration),
    Cancelled,
    OutputLimitExceeded { stream: &'static str, limit: usize },
    OutputReadFailed(String),
    ProcessTerminationUnconfirmed(String),
    CleanupFailed(String),
    InvalidState(String),
}

impl std::fmt::Display for JobProcessErrorKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::JobCreationFailed(message) => write!(formatter, "job creation failed: {message}"),
            Self::JobConfigurationFailed(message) => {
                write!(formatter, "job configuration failed: {message}")
            }
            Self::PipeCreationFailed(message) => {
                write!(formatter, "pipe creation failed: {message}")
            }
            Self::ProcessCreationFailed(message) => {
                write!(formatter, "process creation failed: {message}")
            }
            Self::JobAssignmentFailed(message) => {
                write!(formatter, "process job assignment failed: {message}")
            }
            Self::ProcessMetadataFailed(message) => {
                write!(formatter, "process metadata failed: {message}")
            }
            Self::ResumeFailed(message) => write!(formatter, "process resume failed: {message}"),
            Self::WaitFailed(message) => write!(formatter, "process wait failed: {message}"),
            Self::Timeout(timeout) => write!(formatter, "process timed out after {timeout:?}"),
            Self::Cancelled => formatter.write_str("process was cancelled"),
            Self::OutputLimitExceeded { stream, limit } => {
                write!(formatter, "{stream} exceeded limit of {limit} bytes")
            }
            Self::OutputReadFailed(message) => write!(formatter, "output read failed: {message}"),
            Self::ProcessTerminationUnconfirmed(message) => {
                write!(formatter, "process termination is unconfirmed: {message}")
            }
            Self::CleanupFailed(message) => write!(formatter, "process cleanup failed: {message}"),
            Self::InvalidState(message) => write!(formatter, "invalid process state: {message}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobProcessError {
    pub kind: JobProcessErrorKind,
    pub cleanup: ProcessCleanupReport,
}

impl JobProcessError {
    fn without_cleanup(kind: JobProcessErrorKind) -> Self {
        Self {
            kind,
            cleanup: ProcessCleanupReport {
                process_state: ProcessState::NotCreated,
                active_processes: None,
                cleanup_errors: Vec::new(),
            },
        }
    }

    fn launch_failure(&self, job_name: &str) -> ProcessLaunchFailure {
        ProcessLaunchFailure {
            message: self.kind.to_string(),
            process_state: self.cleanup.process_state,
            cleanup_errors: self.cleanup.cleanup_errors.clone(),
            confirmation: self.launch_failure_confirmation(job_name).map(Box::new),
        }
    }

    fn launch_failure_confirmation(&self, job_name: &str) -> Option<ProcessConfirmation> {
        if self.cleanup.process_state != ProcessState::NotCreated
            || self.cleanup.cleanup_errors.iter().any(|item| item.blocking)
        {
            return None;
        }
        ProcessConfirmation::from_trusted_observation(
            ConfirmedProcessState::NotCreated,
            (!job_name.is_empty()).then(|| job_name.to_owned()),
            None,
            None,
            None,
            None,
            ConfirmationMethod::NoProcessCreated,
            self.cleanup.cleanup_errors.clone(),
            crate::util::now_unix_ms(),
        )
        .ok()
    }
}

impl std::fmt::Display for JobProcessError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.kind.fmt(formatter)
    }
}

impl std::error::Error for JobProcessError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobCompleted {
    pub exit_code: u32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub cleanup: ProcessCleanupReport,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JobRecoveryReport {
    pub job_name: String,
    pub pid: u32,
    pub created_at: Option<String>,
    pub session_id: Option<u32>,
    pub cleanup: ProcessCleanupReport,
}

impl JobRecoveryReport {
    #[cfg(test)]
    pub(crate) fn cleanup_confirmed(&self) -> bool {
        self.cleanup.confirmed_terminated()
    }
}

pub struct JobProcess {
    job: Option<usize>,
    process: Option<usize>,
    thread: Option<usize>,
    stdin: Option<File>,
    stdout: Option<File>,
    stderr: Option<File>,
    stdin_payload: Option<Vec<u8>>,
    job_name: String,
    pid: u32,
    created_at: Option<String>,
    session_id: Option<u32>,
    atomically_assigned: bool,
    resumed: bool,
    process_state: ProcessState,
    last_active_processes: Option<u32>,
    pending_cleanup_errors: Vec<CleanupDiagnostic>,
}

impl std::fmt::Debug for JobProcess {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("JobProcess")
            .field("job_name", &self.job_name)
            .field("pid", &self.pid)
            .field("created_at", &self.created_at)
            .field("atomically_assigned", &self.atomically_assigned)
            .field("resumed", &self.resumed)
            .field("process_state", &self.process_state)
            .finish_non_exhaustive()
    }
}

impl JobProcess {
    fn spawn_suspended(
        job_name: String,
        mut spec: GitProcessSpec,
    ) -> Result<Self, JobProcessError> {
        let stdin_payload = spec.take_stdin();
        let job_name_wide = wide_null(&job_name);
        let existing = unsafe {
            OpenJobObjectW(
                JOB_OBJECT_QUERY | JOB_OBJECT_TERMINATE,
                0,
                job_name_wide.as_ptr(),
            )
        };
        if !existing.is_null() {
            let mut cleanup_errors = Vec::new();
            close_handle_raw(existing as usize, &mut cleanup_errors);
            return Err(JobProcessError {
                kind: JobProcessErrorKind::JobCreationFailed(
                    "job name already exists; refusing to reuse a foreign job".to_owned(),
                ),
                cleanup: ProcessCleanupReport {
                    process_state: ProcessState::NotCreated,
                    active_processes: None,
                    cleanup_errors,
                },
            });
        }

        let job = unsafe { CreateJobObjectW(std::ptr::null(), job_name_wide.as_ptr()) };
        if job.is_null() {
            return Err(JobProcessError::without_cleanup(
                JobProcessErrorKind::JobCreationFailed(last_error_message()),
            ));
        }

        if let Err(error) = configure_job(job) {
            let mut cleanup_errors = Vec::new();
            close_handle_raw(job as usize, &mut cleanup_errors);
            return Err(JobProcessError {
                kind: error,
                cleanup: ProcessCleanupReport {
                    process_state: ProcessState::NotCreated,
                    active_processes: None,
                    cleanup_errors,
                },
            });
        }

        let pipes = match create_pipes() {
            Ok(pipes) => pipes,
            Err(error) => {
                let mut cleanup_errors = Vec::new();
                close_handle_raw(job as usize, &mut cleanup_errors);
                return Err(JobProcessError {
                    kind: error,
                    cleanup: ProcessCleanupReport {
                        process_state: ProcessState::NotCreated,
                        active_processes: None,
                        cleanup_errors,
                    },
                });
            }
        };

        let executable_wide = wide_null_path(spec.executable());
        let mut command_line = build_command_line(spec.executable(), spec.args());
        let current_dir_wide = wide_null_path(spec.current_dir());
        let environment_block = build_environment_block(spec.env());

        let child_handles = [
            pipes.stdin_read as HANDLE,
            pipes.stdout_write as HANDLE,
            pipes.stderr_write as HANDLE,
        ];
        let mut cleanup_errors: Vec<CleanupDiagnostic> = Vec::new();

        let create_result = create_process_with_attributes(
            &executable_wide,
            &mut command_line,
            &current_dir_wide,
            &environment_block,
            child_handles,
            job,
        );

        let (process_information, mut atomically_assigned) = match create_result {
            Ok(result) => result,
            Err(error) => {
                drop(pipes.parent_stdin);
                drop(pipes.parent_stdout);
                drop(pipes.parent_stderr);
                close_handle_raw(pipes.stdin_read as usize, &mut cleanup_errors);
                close_handle_raw(pipes.stdout_write as usize, &mut cleanup_errors);
                close_handle_raw(pipes.stderr_write as usize, &mut cleanup_errors);
                close_handle_raw(job as usize, &mut cleanup_errors);
                return Err(JobProcessError {
                    kind: error,
                    cleanup: ProcessCleanupReport {
                        process_state: ProcessState::NotCreated,
                        active_processes: None,
                        cleanup_errors,
                    },
                });
            }
        };

        close_handle_raw(pipes.stdin_read as usize, &mut cleanup_errors);
        close_handle_raw(pipes.stdout_write as usize, &mut cleanup_errors);
        close_handle_raw(pipes.stderr_write as usize, &mut cleanup_errors);

        let process_state;
        if atomically_assigned {
            process_state = ProcessState::SuspendedInJob;
        } else {
            let assigned = unsafe { AssignProcessToJobObject(job, process_information.hProcess) };
            if assigned == 0 {
                let assignment_error = last_error_message();
                cleanup_errors.push(CleanupDiagnostic::from_kind(
                    CleanupDiagnosticKind::ProcessStillAlive,
                    "unassigned suspended process could not be terminated outside a Job Object",
                ));
                close_handle_raw(process_information.hThread as usize, &mut cleanup_errors);
                close_handle_raw(process_information.hProcess as usize, &mut cleanup_errors);
                close_handle_raw(job as usize, &mut cleanup_errors);
                return Err(JobProcessError {
                    kind: JobProcessErrorKind::JobAssignmentFailed(assignment_error),
                    cleanup: ProcessCleanupReport {
                        process_state: ProcessState::Unknown,
                        active_processes: None,
                        cleanup_errors,
                    },
                });
            }
            atomically_assigned = false;
            process_state = ProcessState::SuspendedInJob;
        }

        let pid = process_information.dwProcessId;
        let created_at = process_creation_time(process_information.hProcess);
        if created_at.is_none() {
            tracing::warn!(
                component = "git",
                operation = "job.spawn",
                pid,
                "GetProcessTimes failed; process creation time is unavailable"
            );
        }
        let session_id = process_session_id(pid);
        if session_id.is_none() {
            tracing::warn!(
                component = "git",
                operation = "job.spawn",
                pid,
                "ProcessIdToSessionId failed; process session is unavailable"
            );
        }

        Ok(Self {
            job: Some(job as usize),
            process: Some(process_information.hProcess as usize),
            thread: Some(process_information.hThread as usize),
            stdin: Some(pipes.parent_stdin),
            stdout: Some(pipes.parent_stdout),
            stderr: Some(pipes.parent_stderr),
            stdin_payload,
            job_name,
            pid,
            created_at,
            session_id,
            atomically_assigned,
            resumed: false,
            process_state,
            last_active_processes: Some(1),
            pending_cleanup_errors: cleanup_errors,
        })
    }

    fn job_name(&self) -> &str {
        &self.job_name
    }

    fn pid(&self) -> u32 {
        self.pid
    }

    fn created_at(&self) -> Option<String> {
        self.created_at.clone()
    }

    fn session_id(&self) -> Option<u32> {
        self.session_id
    }

    fn atomically_assigned(&self) -> bool {
        self.atomically_assigned
    }

    fn process_state(&self) -> ProcessState {
        self.process_state
    }

    fn resume(&mut self) -> Result<(), JobProcessError> {
        if self.resumed {
            return Err(JobProcessError {
                kind: JobProcessErrorKind::InvalidState("process was already resumed".to_owned()),
                cleanup: self.current_cleanup_report(),
            });
        }
        let Some(thread) = self.thread else {
            return Err(JobProcessError {
                kind: JobProcessErrorKind::InvalidState("thread handle is unavailable".to_owned()),
                cleanup: self.current_cleanup_report(),
            });
        };
        let result = unsafe { ResumeThread(thread as HANDLE) };
        if result == u32::MAX {
            return Err(JobProcessError {
                kind: JobProcessErrorKind::ResumeFailed(last_error_message()),
                cleanup: self.current_cleanup_report(),
            });
        }
        self.thread = None;
        let mut cleanup_errors = Vec::new();
        close_handle_raw(thread, &mut cleanup_errors);
        self.resumed = true;
        self.process_state = ProcessState::Running;
        if cleanup_errors.is_empty() {
            Ok(())
        } else {
            Err(JobProcessError {
                kind: JobProcessErrorKind::CleanupFailed(cleanup_summary(&cleanup_errors)),
                cleanup: ProcessCleanupReport {
                    process_state: self.process_state,
                    active_processes: self.query_active_processes().ok(),
                    cleanup_errors,
                },
            })
        }
    }

    fn query_active_processes(&self) -> Result<u32, String> {
        let Some(job) = self.job else {
            return Err("job handle is unavailable".to_owned());
        };
        query_active_processes_raw(job as HANDLE)
    }

    fn terminate_and_confirm(&mut self, timeout: Duration) -> ProcessCleanupReport {
        let mut cleanup_errors = std::mem::take(&mut self.pending_cleanup_errors);
        let mut active_processes = None;
        let mut state = ProcessState::Unknown;

        if let Some(job) = self.job.take() {
            let job_handle = job as HANDLE;
            if unsafe { TerminateJobObject(job_handle, 1) } == 0 {
                cleanup_errors.push(CleanupDiagnostic::from_kind(
                    CleanupDiagnosticKind::TerminateJobFailed,
                    format!("TerminateJobObject failed: {}", last_error_message()),
                ));
            }

            if let Some(process) = self.process {
                let wait = unsafe { WaitForSingleObject(process as HANDLE, duration_ms(timeout)) };
                match wait {
                    WAIT_OBJECT_0 => {}
                    WAIT_TIMEOUT => cleanup_errors.push(CleanupDiagnostic::from_kind(
                        CleanupDiagnosticKind::ProcessWaitTimedOut,
                        "process wait timed out",
                    )),
                    WAIT_FAILED => cleanup_errors.push(CleanupDiagnostic::from_kind(
                        CleanupDiagnosticKind::ProcessWaitFailed,
                        format!("WaitForSingleObject failed: {}", last_error_message()),
                    )),
                    _ => cleanup_errors.push(CleanupDiagnostic::from_kind(
                        CleanupDiagnosticKind::Other,
                        "unexpected wait result",
                    )),
                }
            }

            let deadline = Instant::now() + timeout;
            loop {
                match query_active_processes_raw(job_handle) {
                    Ok(0) => {
                        active_processes = Some(0);
                        state = ProcessState::TerminatedConfirmed;
                        break;
                    }
                    Ok(count) => {
                        active_processes = Some(count);
                        if Instant::now() >= deadline {
                            cleanup_errors.push(CleanupDiagnostic::from_kind(
                                CleanupDiagnosticKind::ActiveProcessesNonZero,
                                format!(
                                    "ActiveProcesses remained {count} after termination timeout"
                                ),
                            ));
                            state = ProcessState::Unknown;
                            break;
                        }
                        thread::sleep(POLL_INTERVAL);
                    }
                    Err(error) => {
                        cleanup_errors.push(CleanupDiagnostic::from_kind(
                            CleanupDiagnosticKind::JobQueryFailed,
                            error,
                        ));
                        state = ProcessState::Unknown;
                        break;
                    }
                }
            }

            if unsafe { CloseHandle(job_handle) } == 0 {
                cleanup_errors.push(CleanupDiagnostic::from_kind(
                    CleanupDiagnosticKind::JobHandleCloseFailed,
                    format!("CloseHandle(job) failed: {}", last_error_message()),
                ));
            }
        } else if self.process_state == ProcessState::TerminatedConfirmed {
            state = ProcessState::TerminatedConfirmed;
            active_processes = Some(0);
        } else {
            cleanup_errors.push(CleanupDiagnostic::from_kind(
                CleanupDiagnosticKind::JobQueryFailed,
                "job handle is unavailable",
            ));
        }

        if let Some(process) = self.process.take() {
            if unsafe { CloseHandle(process as HANDLE) } == 0 {
                cleanup_errors.push(CleanupDiagnostic::from_kind(
                    CleanupDiagnosticKind::ProcessHandleCloseFailed,
                    format!("CloseHandle(process) failed: {}", last_error_message()),
                ));
            }
        }
        if let Some(thread) = self.thread.take() {
            if unsafe { CloseHandle(thread as HANDLE) } == 0 {
                cleanup_errors.push(CleanupDiagnostic::from_kind(
                    CleanupDiagnosticKind::ThreadHandleCloseFailed,
                    format!("CloseHandle(thread) failed: {}", last_error_message()),
                ));
            }
        }
        self.process_state = state;
        self.last_active_processes = active_processes;
        self.resumed = false;
        ProcessCleanupReport {
            process_state: state,
            active_processes,
            cleanup_errors,
        }
    }

    fn confirm_and_terminate_internal(
        &mut self,
        timeout: Duration,
    ) -> Result<ProcessConfirmation, ProcessControlError> {
        let report = self.terminate_and_confirm(timeout);
        if report.process_state != ProcessState::TerminatedConfirmed
            || report.active_processes != Some(0)
            || report.cleanup_errors.iter().any(|item| item.blocking)
        {
            return Err(ProcessControlError {
                message: "process termination could not be confirmed".to_owned(),
                cleanup: report,
            });
        }
        let Some(created_at) = self.created_at.clone() else {
            return Err(ProcessControlError {
                message: "process creation time is unavailable".to_owned(),
                cleanup: report,
            });
        };
        let Some(session_id) = self.session_id else {
            return Err(ProcessControlError {
                message: "process session id is unavailable".to_owned(),
                cleanup: report,
            });
        };
        ProcessConfirmation::from_trusted_observation(
            ConfirmedProcessState::TerminatedConfirmed,
            Some(self.job_name.clone()),
            Some(self.pid),
            Some(created_at),
            Some(session_id),
            Some(0),
            ConfirmationMethod::JobActiveProcessesZero,
            report.cleanup_errors.clone(),
            crate::util::now_unix_ms(),
        )
        .map_err(|error| ProcessControlError {
            message: error.to_string(),
            cleanup: report,
        })
    }

    fn wait_for_completion(
        &mut self,
        timeout: Duration,
        cancellation: Option<&CancellationToken>,
        stdout_limit: usize,
        stderr_limit: usize,
    ) -> Result<JobCompleted, JobProcessError> {
        if !self.resumed {
            return Err(JobProcessError {
                kind: JobProcessErrorKind::InvalidState(
                    "process must be resumed before waiting".to_owned(),
                ),
                cleanup: self.current_cleanup_report(),
            });
        }

        let stdout_file = self.stdout.take().expect("stdout pipe missing");
        let stderr_file = self.stderr.take().expect("stderr pipe missing");
        let stdin_file = self.stdin.take();
        let stdin_payload = self.stdin_payload.take();
        let mut stdout_reader = match spawn_reader(stdout_file, stdout_limit, "job-stdout-reader") {
            Ok(reader) => Some(reader),
            Err(error) => {
                return Err(self.fail_with_primary(
                    JobProcessErrorKind::OutputReadFailed(error),
                    None,
                    None,
                ));
            }
        };
        let mut stderr_reader = match spawn_reader(stderr_file, stderr_limit, "job-stderr-reader") {
            Ok(reader) => Some(reader),
            Err(error) => {
                return Err(self.fail_with_primary(
                    JobProcessErrorKind::OutputReadFailed(error),
                    stdout_reader.take(),
                    None,
                ));
            }
        };
        let stdin_writer = match spawn_stdin_writer(stdin_file, stdin_payload) {
            Ok(writer) => writer,
            Err(error) => {
                return Err(self.fail_with_primary(
                    JobProcessErrorKind::CleanupFailed(error),
                    stdout_reader.take(),
                    stderr_reader.take(),
                ));
            }
        };

        let process_handle = self.process.expect("process handle missing") as HANDLE;
        let started = Instant::now();
        let mut exit_code = None;
        let mut primary_error = None;

        loop {
            if cancellation.is_some_and(CancellationToken::is_cancelled) {
                primary_error = Some(JobProcessErrorKind::Cancelled);
                break;
            }
            let wait = unsafe { WaitForSingleObject(process_handle, 0) };
            if wait == WAIT_OBJECT_0 {
                let mut code = 0_u32;
                if unsafe { GetExitCodeProcess(process_handle, &mut code) } == 0 {
                    primary_error = Some(JobProcessErrorKind::WaitFailed(last_error_message()));
                } else if code == STILL_ACTIVE_EXIT_CODE {
                    primary_error = Some(JobProcessErrorKind::WaitFailed(
                        "process still active despite wait completion".to_owned(),
                    ));
                } else {
                    exit_code = Some(code);
                }
                break;
            }
            if wait == WAIT_FAILED {
                primary_error = Some(JobProcessErrorKind::WaitFailed(last_error_message()));
                break;
            }
            if started.elapsed() >= timeout {
                primary_error = Some(JobProcessErrorKind::Timeout(timeout));
                break;
            }
            thread::sleep(POLL_INTERVAL);
        }

        let cleanup_timeout = JOB_CLEANUP_TIMEOUT;
        let cleanup = self.terminate_and_confirm(cleanup_timeout);
        let mut cleanup_errors = cleanup.cleanup_errors.clone();
        if cleanup.process_state != ProcessState::TerminatedConfirmed && primary_error.is_none() {
            primary_error = Some(JobProcessErrorKind::ProcessTerminationUnconfirmed(
                "ActiveProcesses was not confirmed zero".to_owned(),
            ));
        }

        let stdout_reader = stdout_reader.take().expect("stdout reader missing");
        let stderr_reader = stderr_reader.take().expect("stderr reader missing");
        let stdout_result = join_reader_bounded(
            stdout_reader,
            "stdout",
            cleanup_timeout,
            &mut cleanup_errors,
        );
        let stderr_result = join_reader_bounded(
            stderr_reader,
            "stderr",
            cleanup_timeout,
            &mut cleanup_errors,
        );
        if let Some(writer) = stdin_writer {
            if writer.join().is_err() {
                cleanup_errors.push(CleanupDiagnostic::from_kind(
                    CleanupDiagnosticKind::ReaderJoinFailed,
                    "stdin writer thread panicked",
                ));
            }
        }

        if let Some(primary_error) = primary_error {
            return Err(JobProcessError {
                kind: primary_error,
                cleanup: ProcessCleanupReport {
                    process_state: cleanup.process_state,
                    active_processes: cleanup.active_processes,
                    cleanup_errors,
                },
            });
        }

        let stdout = match stdout_result {
            Ok(bytes) => bytes,
            Err(error) => {
                return Err(JobProcessError {
                    kind: error,
                    cleanup: ProcessCleanupReport {
                        process_state: cleanup.process_state,
                        active_processes: cleanup.active_processes,
                        cleanup_errors,
                    },
                });
            }
        };
        let stderr = match stderr_result {
            Ok(bytes) => bytes,
            Err(error) => {
                return Err(JobProcessError {
                    kind: error,
                    cleanup: ProcessCleanupReport {
                        process_state: cleanup.process_state,
                        active_processes: cleanup.active_processes,
                        cleanup_errors,
                    },
                });
            }
        };

        if !cleanup_errors.is_empty() {
            return Err(JobProcessError {
                kind: JobProcessErrorKind::CleanupFailed(cleanup_summary(&cleanup_errors)),
                cleanup: ProcessCleanupReport {
                    process_state: cleanup.process_state,
                    active_processes: cleanup.active_processes,
                    cleanup_errors,
                },
            });
        }

        Ok(JobCompleted {
            exit_code: exit_code.expect("exit code exists on successful wait"),
            stdout,
            stderr,
            cleanup,
        })
    }

    fn fail_with_primary(
        &mut self,
        kind: JobProcessErrorKind,
        stdout_reader: Option<ReaderHandle>,
        stderr_reader: Option<ReaderHandle>,
    ) -> JobProcessError {
        let cleanup = self.terminate_and_confirm(JOB_CLEANUP_TIMEOUT);
        let mut cleanup_errors = cleanup.cleanup_errors.clone();
        if let Some(reader) = stdout_reader {
            let _ = join_reader_bounded(reader, "stdout", JOB_CLEANUP_TIMEOUT, &mut cleanup_errors);
        }
        if let Some(reader) = stderr_reader {
            let _ = join_reader_bounded(reader, "stderr", JOB_CLEANUP_TIMEOUT, &mut cleanup_errors);
        }
        JobProcessError {
            kind,
            cleanup: ProcessCleanupReport {
                process_state: cleanup.process_state,
                active_processes: cleanup.active_processes,
                cleanup_errors,
            },
        }
    }

    fn current_cleanup_report(&self) -> ProcessCleanupReport {
        ProcessCleanupReport {
            process_state: self.process_state,
            active_processes: self.query_active_processes().ok(),
            cleanup_errors: Vec::new(),
        }
    }
}

impl SuspendedProcessControl for JobProcess {
    fn job_name(&self) -> &str {
        JobProcess::job_name(self)
    }

    fn pid(&self) -> u32 {
        JobProcess::pid(self)
    }

    fn created_at(&self) -> Option<String> {
        JobProcess::created_at(self)
    }

    fn session_id(&self) -> Option<u32> {
        JobProcess::session_id(self)
    }

    fn process_state(&self) -> ProcessState {
        JobProcess::process_state(self)
    }

    fn resume(&mut self) -> Result<(), ProcessControlError> {
        JobProcess::resume(self).map_err(|error| ProcessControlError {
            message: error.kind.to_string(),
            cleanup: error.cleanup,
        })
    }

    fn terminate_and_confirm(&mut self, timeout: Duration) -> ProcessCleanupReport {
        JobProcess::terminate_and_confirm(self, timeout)
    }

    fn confirm_and_terminate(
        &mut self,
        timeout: Duration,
    ) -> Result<ProcessConfirmation, ProcessControlError> {
        self.confirm_and_terminate_internal(timeout)
    }

    fn wait_for_completion(
        &mut self,
        timeout: Duration,
        cancellation: Option<&crate::application::cancellation::CancellationToken>,
    ) -> Result<ProcessWaitOutcome, ProcessWaitError> {
        let stdout_limit =
            crate::application::git_process::GitExecutionProfile::LocalWrite.stdout_limit();
        let stderr_limit =
            crate::application::git_process::GitExecutionProfile::LocalWrite.stderr_limit();
        match JobProcess::wait_for_completion(
            self,
            timeout,
            cancellation,
            stdout_limit,
            stderr_limit,
        ) {
            Ok(completed) => Ok(ProcessWaitOutcome {
                exit_code: completed.exit_code,
                cleanup: completed.cleanup,
            }),
            Err(error) => Err(ProcessWaitError {
                cancelled: matches!(error.kind, JobProcessErrorKind::Cancelled),
                timed_out: matches!(error.kind, JobProcessErrorKind::Timeout(_)),
                message: error.kind.to_string(),
                cleanup: error.cleanup,
            }),
        }
    }
}

impl Drop for JobProcess {
    fn drop(&mut self) {
        for error in std::mem::take(&mut self.pending_cleanup_errors) {
            tracing::warn!(
                component = "git",
                operation = "job.drop",
                error = %error.message,
                "pending process cleanup error"
            );
        }
        if let Some(thread) = self.thread.take() {
            let mut errors = Vec::new();
            close_handle_raw(thread, &mut errors);
            for error in errors {
                tracing::warn!(component = "git", operation = "job.drop", error = %error.message, "job thread handle close failed");
            }
        }
        if let Some(job) = self.job.take() {
            let handle = job as HANDLE;
            let _ = unsafe { TerminateJobObject(handle, 1) };
            if unsafe { CloseHandle(handle) } == 0 {
                tracing::warn!(
                    component = "git",
                    operation = "job.drop",
                    error = %last_error_message(),
                    "job handle close failed"
                );
            }
        }
        if let Some(process) = self.process.take() {
            if unsafe { CloseHandle(process as HANDLE) } == 0 {
                tracing::warn!(
                    component = "git",
                    operation = "job.drop",
                    error = %last_error_message(),
                    "process handle close failed"
                );
            }
        }
        self.stdin.take();
        self.stdout.take();
        self.stderr.take();
    }
}

struct WindowsJobProcessLauncher;

impl JobProcessLauncher for WindowsJobProcessLauncher {
    fn launch_suspended(
        &self,
        job_name: String,
        spec: GitProcessSpec,
    ) -> Result<Box<dyn SuspendedProcessControl>, ProcessLaunchFailure> {
        let failure_job_name = job_name.clone();
        JobProcess::spawn_suspended(job_name, spec)
            .map(|process| Box::new(process) as Box<dyn SuspendedProcessControl>)
            .map_err(|error| error.launch_failure(&failure_job_name))
    }
}

pub(crate) fn new_windows_job_launcher() -> std::sync::Arc<dyn JobProcessLauncher> {
    std::sync::Arc::new(WindowsJobProcessLauncher)
}

/// Expected identity for a durable named Job owner. PID reuse and session
/// changes are detected before any terminal state is confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ExpectedJobIdentity<'a> {
    pub job_name: &'a str,
    pub pid: u32,
    pub created_at: &'a str,
    pub session_id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum JobRecoveryErrorKind {
    InvalidTarget,
    AccessDenied,
    JobQueryFailed(String),
    ProcessStillAlive,
    SessionMismatch,
    ProcessIdentityUnavailable,
    ActiveProcessesNonZero(u32),
    TerminationUnconfirmed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JobRecoveryError {
    pub kind: JobRecoveryErrorKind,
    pub cleanup: ProcessCleanupReport,
}

impl std::fmt::Display for JobRecoveryError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.kind {
            JobRecoveryErrorKind::InvalidTarget => {
                formatter.write_str("recovery job identity is invalid")
            }
            JobRecoveryErrorKind::AccessDenied => {
                formatter.write_str("access denied while inspecting durable job")
            }
            JobRecoveryErrorKind::JobQueryFailed(message) => {
                write!(formatter, "job query failed: {message}")
            }
            JobRecoveryErrorKind::ProcessStillAlive => {
                formatter.write_str("expected process is still alive outside a confirmed job state")
            }
            JobRecoveryErrorKind::SessionMismatch => {
                formatter.write_str("expected process session does not match journal evidence")
            }
            JobRecoveryErrorKind::ProcessIdentityUnavailable => {
                formatter.write_str("expected process identity could not be verified")
            }
            JobRecoveryErrorKind::ActiveProcessesNonZero(count) => {
                write!(formatter, "job still has {count} active processes")
            }
            JobRecoveryErrorKind::TerminationUnconfirmed(message) => {
                write!(
                    formatter,
                    "job termination could not be confirmed: {message}"
                )
            }
        }
    }
}

impl std::error::Error for JobRecoveryError {}

enum ProcessIdentityObservation {
    Absent,
    Reused,
    AliveSameSession,
    SessionMismatch,
    AccessDenied,
    Unavailable(String),
}

fn inspect_process_identity(
    pid: u32,
    expected_created_at: &str,
    expected_session_id: u32,
) -> ProcessIdentityObservation {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        let code = unsafe { GetLastError() };
        return match code {
            ERROR_INVALID_PARAMETER => ProcessIdentityObservation::Absent,
            ERROR_ACCESS_DENIED => ProcessIdentityObservation::AccessDenied,
            _ => ProcessIdentityObservation::Unavailable(format!(
                "OpenProcess failed with error {code}"
            )),
        };
    }
    let mut exit_code = 0_u32;
    if unsafe { GetExitCodeProcess(process, &mut exit_code) } == 0 {
        let _ = unsafe { CloseHandle(process) };
        return ProcessIdentityObservation::Unavailable("GetExitCodeProcess failed".to_owned());
    }
    if exit_code != STILL_ACTIVE_EXIT_CODE {
        let _ = unsafe { CloseHandle(process) };
        return ProcessIdentityObservation::Absent;
    }
    let creation = process_creation_time(process);
    let session = process_session_id(pid);
    let close_failed = unsafe { CloseHandle(process) } == 0;
    let close_message = close_failed.then(last_error_message);
    match creation {
        Some(created_at) if created_at != expected_created_at => ProcessIdentityObservation::Reused,
        Some(_) => match session {
            Some(actual_session) if actual_session == expected_session_id => {
                ProcessIdentityObservation::AliveSameSession
            }
            Some(_) => ProcessIdentityObservation::SessionMismatch,
            None => ProcessIdentityObservation::Unavailable(
                close_message
                    .map(|message| format!("session query failed; close failed: {message}"))
                    .unwrap_or_else(|| "session query failed".to_owned()),
            ),
        },
        None => ProcessIdentityObservation::Unavailable(
            close_message
                .map(|message| format!("creation time query failed; close failed: {message}"))
                .unwrap_or_else(|| "creation time query failed".to_owned()),
        ),
    }
}

fn recover_error_cleanup(cleanup_errors: Vec<CleanupDiagnostic>) -> ProcessCleanupReport {
    ProcessCleanupReport {
        process_state: ProcessState::Unknown,
        active_processes: None,
        cleanup_errors,
    }
}

/// Reopens a named Job Object after restart/recovery. When the job no longer
/// exists, PID/creation-time/session evidence is still checked: NotFound alone
/// is never accepted as proof of termination. This function never calls
/// TerminateProcess; only TerminateJobObject on an existing job is permitted.
pub(crate) fn recover_named_job(
    target: ExpectedJobIdentity<'_>,
    timeout: Duration,
    allow_job_termination: bool,
) -> Result<ProcessConfirmation, JobRecoveryError> {
    if target.job_name.is_empty() || target.pid == 0 || target.created_at.is_empty() {
        return Err(JobRecoveryError {
            kind: JobRecoveryErrorKind::InvalidTarget,
            cleanup: recover_error_cleanup(Vec::new()),
        });
    }

    let wide = wide_null(target.job_name);
    let job = unsafe { OpenJobObjectW(JOB_OBJECT_QUERY | JOB_OBJECT_TERMINATE, 0, wide.as_ptr()) };
    if job.is_null() {
        let code = unsafe { GetLastError() };
        if code == ERROR_ACCESS_DENIED {
            return Err(JobRecoveryError {
                kind: JobRecoveryErrorKind::AccessDenied,
                cleanup: recover_error_cleanup(Vec::new()),
            });
        }
        if code != ERROR_FILE_NOT_FOUND {
            return Err(JobRecoveryError {
                kind: JobRecoveryErrorKind::JobQueryFailed(format!(
                    "OpenJobObjectW failed with error {code}"
                )),
                cleanup: recover_error_cleanup(Vec::new()),
            });
        }
        let observation =
            inspect_process_identity(target.pid, target.created_at, target.session_id);
        let (method, active_processes) = match observation {
            ProcessIdentityObservation::Absent => (ConfirmationMethod::JobAbsentPidAbsent, None),
            ProcessIdentityObservation::Reused => (ConfirmationMethod::JobAbsentPidReused, None),
            ProcessIdentityObservation::AliveSameSession => {
                return Err(JobRecoveryError {
                    kind: JobRecoveryErrorKind::ProcessStillAlive,
                    cleanup: recover_error_cleanup(Vec::new()),
                });
            }
            ProcessIdentityObservation::SessionMismatch => {
                return Err(JobRecoveryError {
                    kind: JobRecoveryErrorKind::SessionMismatch,
                    cleanup: recover_error_cleanup(Vec::new()),
                });
            }
            ProcessIdentityObservation::AccessDenied => {
                return Err(JobRecoveryError {
                    kind: JobRecoveryErrorKind::AccessDenied,
                    cleanup: recover_error_cleanup(Vec::new()),
                });
            }
            ProcessIdentityObservation::Unavailable(message) => {
                return Err(JobRecoveryError {
                    kind: JobRecoveryErrorKind::ProcessIdentityUnavailable,
                    cleanup: recover_error_cleanup(vec![CleanupDiagnostic::from_kind(
                        CleanupDiagnosticKind::JobQueryFailed,
                        message,
                    )]),
                });
            }
        };
        return ProcessConfirmation::from_trusted_observation(
            ConfirmedProcessState::TerminatedConfirmed,
            Some(target.job_name.to_owned()),
            Some(target.pid),
            Some(target.created_at.to_owned()),
            Some(target.session_id),
            active_processes,
            method,
            Vec::new(),
            crate::util::now_unix_ms(),
        )
        .map_err(|error| JobRecoveryError {
            kind: JobRecoveryErrorKind::ProcessIdentityUnavailable,
            cleanup: recover_error_cleanup(vec![CleanupDiagnostic::from_kind(
                CleanupDiagnosticKind::Other,
                error.to_string(),
            )]),
        });
    }

    let mut cleanup_errors: Vec<CleanupDiagnostic> = Vec::new();
    let mut active_processes = None;
    let active_result = query_active_processes_raw(job);
    let mut confirmed_zero = false;
    match active_result {
        Ok(0) => {
            active_processes = Some(0);
            confirmed_zero = true;
        }
        Ok(count) => {
            active_processes = Some(count);
            if !allow_job_termination {
                close_handle_raw(job as usize, &mut cleanup_errors);
                return Err(JobRecoveryError {
                    kind: JobRecoveryErrorKind::ActiveProcessesNonZero(count),
                    cleanup: recover_error_cleanup(cleanup_errors),
                });
            }
            if unsafe { TerminateJobObject(job, 1) } == 0 {
                cleanup_errors.push(CleanupDiagnostic::from_kind(
                    CleanupDiagnosticKind::TerminateJobFailed,
                    format!("TerminateJobObject failed: {}", last_error_message()),
                ));
            }
            let deadline = Instant::now() + timeout;
            loop {
                match query_active_processes_raw(job) {
                    Ok(0) => {
                        active_processes = Some(0);
                        confirmed_zero = true;
                        break;
                    }
                    Ok(count) => {
                        active_processes = Some(count);
                        if Instant::now() >= deadline {
                            cleanup_errors.push(CleanupDiagnostic::from_kind(
                                CleanupDiagnosticKind::ActiveProcessesNonZero,
                                format!("ActiveProcesses remained {count} after recovery timeout"),
                            ));
                            break;
                        }
                        thread::sleep(POLL_INTERVAL);
                    }
                    Err(error) => {
                        cleanup_errors.push(CleanupDiagnostic::from_kind(
                            CleanupDiagnosticKind::JobQueryFailed,
                            error,
                        ));
                        break;
                    }
                }
            }
        }
        Err(error) => {
            cleanup_errors.push(CleanupDiagnostic::from_kind(
                CleanupDiagnosticKind::JobQueryFailed,
                error,
            ));
        }
    }

    close_handle_raw(job as usize, &mut cleanup_errors);

    if !confirmed_zero || cleanup_errors.iter().any(|item| item.blocking) {
        return Err(JobRecoveryError {
            kind: JobRecoveryErrorKind::TerminationUnconfirmed(cleanup_summary(&cleanup_errors)),
            cleanup: ProcessCleanupReport {
                process_state: ProcessState::Unknown,
                active_processes,
                cleanup_errors,
            },
        });
    }

    let observation_deadline = Instant::now() + timeout.max(Duration::from_millis(100));
    let mut observation =
        inspect_process_identity(target.pid, target.created_at, target.session_id);
    while matches!(
        observation,
        ProcessIdentityObservation::AliveSameSession | ProcessIdentityObservation::Unavailable(_)
    ) && Instant::now() < observation_deadline
    {
        thread::sleep(POLL_INTERVAL);
        observation = inspect_process_identity(target.pid, target.created_at, target.session_id);
    }
    match observation {
        ProcessIdentityObservation::Absent | ProcessIdentityObservation::Reused => {}
        ProcessIdentityObservation::AliveSameSession => {
            return Err(JobRecoveryError {
                kind: JobRecoveryErrorKind::ProcessStillAlive,
                cleanup: ProcessCleanupReport {
                    process_state: ProcessState::Unknown,
                    active_processes,
                    cleanup_errors,
                },
            });
        }
        ProcessIdentityObservation::SessionMismatch => {
            return Err(JobRecoveryError {
                kind: JobRecoveryErrorKind::SessionMismatch,
                cleanup: ProcessCleanupReport {
                    process_state: ProcessState::Unknown,
                    active_processes,
                    cleanup_errors,
                },
            });
        }
        ProcessIdentityObservation::AccessDenied => {
            return Err(JobRecoveryError {
                kind: JobRecoveryErrorKind::AccessDenied,
                cleanup: ProcessCleanupReport {
                    process_state: ProcessState::Unknown,
                    active_processes,
                    cleanup_errors,
                },
            });
        }
        ProcessIdentityObservation::Unavailable(message) => {
            cleanup_errors.push(CleanupDiagnostic::from_kind(
                CleanupDiagnosticKind::ProcessStillAlive,
                message,
            ));
            return Err(JobRecoveryError {
                kind: JobRecoveryErrorKind::ProcessIdentityUnavailable,
                cleanup: ProcessCleanupReport {
                    process_state: ProcessState::Unknown,
                    active_processes,
                    cleanup_errors,
                },
            });
        }
    }

    ProcessConfirmation::from_trusted_observation(
        ConfirmedProcessState::TerminatedConfirmed,
        Some(target.job_name.to_owned()),
        Some(target.pid),
        Some(target.created_at.to_owned()),
        Some(target.session_id),
        Some(0),
        ConfirmationMethod::JobActiveProcessesZero,
        cleanup_errors,
        crate::util::now_unix_ms(),
    )
    .map_err(|error| JobRecoveryError {
        kind: JobRecoveryErrorKind::TerminationUnconfirmed(error.to_string()),
        cleanup: ProcessCleanupReport {
            process_state: ProcessState::Unknown,
            active_processes,
            cleanup_errors: vec![CleanupDiagnostic::from_kind(
                CleanupDiagnosticKind::Other,
                error.to_string(),
            )],
        },
    })
}

struct Pipes {
    parent_stdin: File,
    parent_stdout: File,
    parent_stderr: File,
    stdin_read: usize,
    stdout_write: usize,
    stderr_write: usize,
}

fn create_pipes() -> Result<Pipes, JobProcessErrorKind> {
    let (stdin_read, stdin_write) = create_pipe_handles()?;
    let (stdout_read, stdout_write) = create_pipe_handles()?;
    let (stderr_read, stderr_write) = create_pipe_handles()?;

    if unsafe { set_non_inheritable(stdin_write) } == 0 {
        close_handle_raw(stdin_read, &mut Vec::new());
        close_handle_raw(stdin_write, &mut Vec::new());
        close_handle_raw(stdout_read, &mut Vec::new());
        close_handle_raw(stdout_write, &mut Vec::new());
        close_handle_raw(stderr_read, &mut Vec::new());
        close_handle_raw(stderr_write, &mut Vec::new());
        return Err(JobProcessErrorKind::PipeCreationFailed(
            "cannot clear inheritance on stdin parent handle".to_owned(),
        ));
    }
    if unsafe { set_non_inheritable(stdout_read) } == 0 {
        close_all_pipes(
            stdin_read,
            stdin_write,
            stdout_read,
            stdout_write,
            stderr_read,
            stderr_write,
        );
        return Err(JobProcessErrorKind::PipeCreationFailed(
            "cannot clear inheritance on stdout parent handle".to_owned(),
        ));
    }
    if unsafe { set_non_inheritable(stderr_read) } == 0 {
        close_all_pipes(
            stdin_read,
            stdin_write,
            stdout_read,
            stdout_write,
            stderr_read,
            stderr_write,
        );
        return Err(JobProcessErrorKind::PipeCreationFailed(
            "cannot clear inheritance on stderr parent handle".to_owned(),
        ));
    }

    let parent_stdin = unsafe { File::from_raw_handle(stdin_write as RawHandle) };
    let parent_stdout = unsafe { File::from_raw_handle(stdout_read as RawHandle) };
    let parent_stderr = unsafe { File::from_raw_handle(stderr_read as RawHandle) };

    Ok(Pipes {
        parent_stdin,
        parent_stdout,
        parent_stderr,
        stdin_read,
        stdout_write,
        stderr_write,
    })
}

unsafe fn set_non_inheritable(handle: usize) -> i32 {
    windows_sys::Win32::Foundation::SetHandleInformation(handle as HANDLE, 1, 0)
}

fn close_all_pipes(
    stdin_read: usize,
    stdin_write: usize,
    stdout_read: usize,
    stdout_write: usize,
    stderr_read: usize,
    stderr_write: usize,
) {
    let mut errors = Vec::new();
    for handle in [
        stdin_read,
        stdin_write,
        stdout_read,
        stdout_write,
        stderr_read,
        stderr_write,
    ] {
        close_handle_raw(handle, &mut errors);
    }
}

fn create_pipe_handles() -> Result<(usize, usize), JobProcessErrorKind> {
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: 1,
    };
    let mut read: HANDLE = std::ptr::null_mut();
    let mut write: HANDLE = std::ptr::null_mut();
    let created = unsafe { CreatePipe(&mut read, &mut write, &attributes, 0) };
    if created == 0 {
        return Err(JobProcessErrorKind::PipeCreationFailed(last_error_message()));
    }
    Ok((read as usize, write as usize))
}

fn configure_job(job: HANDLE) -> Result<(), JobProcessErrorKind> {
    let mut information = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    information.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let configured = unsafe {
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &information as *const _ as *const c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if configured == 0 {
        return Err(JobProcessErrorKind::JobConfigurationFailed(
            last_error_message(),
        ));
    }
    Ok(())
}

fn create_process_with_attributes(
    executable: &[u16],
    command_line: &mut [u16],
    current_dir: &[u16],
    environment: &[u16],
    child_handles: [HANDLE; 3],
    job: HANDLE,
) -> Result<(PROCESS_INFORMATION, bool), JobProcessErrorKind> {
    match create_process_once(
        executable,
        command_line,
        current_dir,
        environment,
        child_handles,
        Some(job),
    ) {
        Ok(info) => Ok((info, true)),
        Err(error) if error.0 == ERROR_INVALID_PARAMETER => {
            match create_process_once(
                executable,
                command_line,
                current_dir,
                environment,
                child_handles,
                None,
            ) {
                Ok(info) => Ok((info, false)),
                Err(error) => Err(JobProcessErrorKind::ProcessCreationFailed(format!(
                    "CreateProcessW failed with error {}",
                    error.0
                ))),
            }
        }
        Err(error) => Err(JobProcessErrorKind::ProcessCreationFailed(format!(
            "CreateProcessW failed with error {}",
            error.0
        ))),
    }
}

struct Win32ErrorCode(u32);

fn create_process_once(
    executable: &[u16],
    command_line: &mut [u16],
    current_dir: &[u16],
    environment: &[u16],
    child_handles: [HANDLE; 3],
    job: Option<HANDLE>,
) -> Result<PROCESS_INFORMATION, Win32ErrorCode> {
    const ATTRIBUTE_COUNT: u32 = 2;
    let mut size = 0_usize;
    unsafe {
        InitializeProcThreadAttributeList(std::ptr::null_mut(), ATTRIBUTE_COUNT, 0, &mut size);
    }
    if size == 0 {
        return Err(Win32ErrorCode(unsafe { GetLastError() }));
    }
    let words = size.div_ceil(std::mem::size_of::<usize>());
    let mut buffer = vec![0_usize; words];
    let attribute_list = buffer.as_mut_ptr() as *mut c_void;
    if unsafe { InitializeProcThreadAttributeList(attribute_list, ATTRIBUTE_COUNT, 0, &mut size) }
        == 0
    {
        return Err(Win32ErrorCode(unsafe { GetLastError() }));
    }

    let mut attribute_result = unsafe {
        UpdateProcThreadAttribute(
            attribute_list,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            child_handles.as_ptr() as *const c_void,
            std::mem::size_of::<HANDLE>() * child_handles.len(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    };
    if attribute_result == 0 {
        let error = Win32ErrorCode(unsafe { GetLastError() });
        unsafe { DeleteProcThreadAttributeList(attribute_list) };
        return Err(error);
    }

    if let Some(job_handle) = job {
        let jobs = [job_handle];
        attribute_result = unsafe {
            UpdateProcThreadAttribute(
                attribute_list,
                0,
                PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                jobs.as_ptr() as *const c_void,
                std::mem::size_of::<HANDLE>(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if attribute_result == 0 {
            let error = Win32ErrorCode(unsafe { GetLastError() });
            unsafe { DeleteProcThreadAttributeList(attribute_list) };
            return Err(error);
        }
    }

    let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = child_handles[0];
    startup.StartupInfo.hStdOutput = child_handles[1];
    startup.StartupInfo.hStdError = child_handles[2];
    startup.lpAttributeList = attribute_list;

    let mut process_information: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let created = unsafe {
        CreateProcessW(
            executable.as_ptr(),
            command_line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
            JOB_CREATE_FLAGS,
            environment.as_ptr() as *const c_void,
            current_dir.as_ptr(),
            &startup.StartupInfo as *const STARTUPINFOW,
            &mut process_information,
        )
    };
    let error = if created == 0 {
        Some(Win32ErrorCode(unsafe { GetLastError() }))
    } else {
        None
    };
    unsafe { DeleteProcThreadAttributeList(attribute_list) };
    match error {
        Some(error) => Err(error),
        None => Ok(process_information),
    }
}

fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_null_path(value: &Path) -> Vec<u16> {
    value
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn build_command_line(executable: &Path, args: &[OsString]) -> Vec<u16> {
    let mut line = Vec::new();
    append_quoted(&mut line, executable.as_os_str());
    for arg in args {
        line.push(b' ' as u16);
        append_quoted(&mut line, arg.as_os_str());
    }
    line.push(0);
    line
}

fn append_quoted(output: &mut Vec<u16>, value: &OsStr) {
    let units: Vec<u16> = value.encode_wide().collect();
    if units.is_empty() {
        output.push(b'"' as u16);
        return;
    }
    let needs_quotes = units
        .iter()
        .any(|&unit| unit == b' ' as u16 || unit == b'\t' as u16 || unit == b'"' as u16);
    if !needs_quotes {
        output.extend(units);
        return;
    }
    output.push(b'"' as u16);
    let mut backslashes = 0_usize;
    for unit in units {
        if unit == b'\\' as u16 {
            backslashes += 1;
        } else if unit == b'"' as u16 {
            for _ in 0..(backslashes * 2 + 1) {
                output.push(b'\\' as u16);
            }
            output.push(unit);
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                output.push(b'\\' as u16);
            }
            backslashes = 0;
            output.push(unit);
        }
    }
    for _ in 0..(backslashes * 2) {
        output.push(b'\\' as u16);
    }
    output.push(b'"' as u16);
}

fn build_environment_block(entries: &[(OsString, OsString)]) -> Vec<u16> {
    let mut output = Vec::new();
    for (key, value) in entries {
        output.extend(key.encode_wide());
        output.push(b'=' as u16);
        output.extend(value.encode_wide());
        output.push(0);
    }
    if output.is_empty() {
        output.push(0);
    }
    output.push(0);
    output
}

fn process_creation_time(process: HANDLE) -> Option<String> {
    let mut creation = windows_sys::Win32::Foundation::FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut exit = creation;
    let mut kernel = creation;
    let mut user = creation;
    let okay =
        unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) };
    if okay == 0 {
        return None;
    }
    let value = (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime);
    Some(value.to_string())
}

struct ReaderHandle {
    join: JoinHandle<Option<ReaderOutcome>>,
    receiver: Receiver<ReaderOutcome>,
}

fn cleanup_summary(cleanup_errors: &[CleanupDiagnostic]) -> String {
    cleanup_errors
        .iter()
        .map(|item| format!("{}: {}", item.kind.as_str(), item.message))
        .collect::<Vec<_>>()
        .join("; ")
}

fn process_session_id(pid: u32) -> Option<u32> {
    let mut session = 0_u32;
    let success = unsafe { ProcessIdToSessionId(pid, &mut session) };
    (success != 0).then_some(session)
}

fn query_active_processes_raw(job: HANDLE) -> Result<u32, String> {
    let mut information = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    let queried = unsafe {
        QueryInformationJobObject(
            job,
            JobObjectBasicAccountingInformation,
            &mut information as *mut _ as *mut c_void,
            std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
            std::ptr::null_mut(),
        )
    };
    if queried == 0 {
        return Err(format!(
            "QueryInformationJobObject failed: {}",
            last_error_message()
        ));
    }
    Ok(information.ActiveProcesses)
}

fn close_handle_raw(handle: usize, cleanup_errors: &mut Vec<CleanupDiagnostic>) {
    if handle == 0 {
        return;
    }
    if unsafe { CloseHandle(handle as HANDLE) } == 0 {
        cleanup_errors.push(CleanupDiagnostic::from_kind(
            CleanupDiagnosticKind::JobHandleCloseFailed,
            format!("CloseHandle failed: {}", last_error_message()),
        ));
    }
}

fn last_error_message() -> String {
    let code = unsafe { GetLastError() };
    io::Error::from_raw_os_error(code as i32).to_string()
}

fn duration_ms(duration: Duration) -> u32 {
    duration.as_millis().min(u128::from(u32::MAX - 1)) as u32
}

enum ReaderOutcome {
    Ok(Vec<u8>),
    LimitExceeded { stream: &'static str, limit: usize },
    ReadFailed(String),
}

fn spawn_reader(mut file: File, limit: usize, thread_name: &str) -> Result<ReaderHandle, String> {
    let (sender, receiver) = mpsc::channel();
    let stream_name = if thread_name.contains("stdout") {
        "stdout"
    } else {
        "stderr"
    };
    let join = thread::Builder::new()
        .name(thread_name.to_owned())
        .spawn(move || {
            let outcome = read_bounded(&mut file, limit, stream_name);
            let _ = sender.send(outcome);
            None
        })
        .map_err(|error| format!("cannot spawn {thread_name}: {error}"))?;
    Ok(ReaderHandle { join, receiver })
}

fn read_bounded(file: &mut File, limit: usize, stream: &'static str) -> ReaderOutcome {
    let mut output = Vec::new();
    let mut buffer = [0_u8; 8192];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return ReaderOutcome::Ok(output),
            Ok(read) => {
                if read > limit.saturating_sub(output.len()) {
                    return ReaderOutcome::LimitExceeded { stream, limit };
                }
                output.extend_from_slice(&buffer[..read]);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return ReaderOutcome::ReadFailed(error.to_string()),
        }
    }
}

fn join_reader_bounded(
    handle: ReaderHandle,
    stream: &'static str,
    timeout: Duration,
    cleanup_errors: &mut Vec<CleanupDiagnostic>,
) -> Result<Vec<u8>, JobProcessErrorKind> {
    let outcome = match handle.receiver.recv_timeout(timeout) {
        Ok(outcome) => outcome,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            cleanup_errors.push(CleanupDiagnostic::from_kind(
                CleanupDiagnosticKind::ReaderJoinTimedOut,
                format!("{stream} reader join timed out"),
            ));
            return Err(JobProcessErrorKind::OutputReadFailed(format!(
                "{stream} reader join timed out"
            )));
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            cleanup_errors.push(CleanupDiagnostic::from_kind(
                CleanupDiagnosticKind::ReaderJoinFailed,
                format!("{stream} reader result channel disconnected"),
            ));
            return Err(JobProcessErrorKind::OutputReadFailed(
                "reader result channel disconnected".to_owned(),
            ));
        }
    };
    if handle.join.join().is_err() {
        cleanup_errors.push(CleanupDiagnostic::from_kind(
            CleanupDiagnosticKind::ReaderJoinFailed,
            format!("{stream} reader thread panicked"),
        ));
        return Err(JobProcessErrorKind::OutputReadFailed(format!(
            "{stream} reader thread panicked"
        )));
    }
    match outcome {
        ReaderOutcome::Ok(bytes) => Ok(bytes),
        ReaderOutcome::LimitExceeded { stream, limit } => {
            Err(JobProcessErrorKind::OutputLimitExceeded { stream, limit })
        }
        ReaderOutcome::ReadFailed(message) => {
            cleanup_errors.push(CleanupDiagnostic::from_kind(
                CleanupDiagnosticKind::ReaderFailed,
                format!("{stream} reader failed: {message}"),
            ));
            Err(JobProcessErrorKind::OutputReadFailed(message))
        }
    }
}

fn spawn_stdin_writer(
    stdin: Option<File>,
    payload: Option<Vec<u8>>,
) -> Result<Option<JoinHandle<()>>, String> {
    let Some(mut stdin) = stdin else {
        return Ok(None);
    };
    let join = thread::Builder::new()
        .name("job-stdin-writer".to_owned())
        .spawn(move || {
            if let Some(payload) = payload {
                let _ = stdin.write_all(&payload);
                let _ = stdin.flush();
            }
            drop(stdin);
        })
        .map_err(|error| format!("cannot spawn stdin writer: {error}"))?;
    Ok(Some(join))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::csp_rng::generate_job_name;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    fn helper_path() -> PathBuf {
        let current = std::env::current_exe().expect("current test exe");
        current
            .ancestors()
            .skip(1)
            .map(|directory| directory.join("git_runner_test_helper.exe"))
            .find(|candidate| candidate.is_file())
            .unwrap_or_else(|| {
                panic!(
                    "git_runner_test_helper.exe not found near {}",
                    current.display()
                )
            })
    }

    fn helper_config(args: &[&str], stdin: Option<Vec<u8>>) -> GitProcessSpec {
        let mut args_vec = args.iter().map(OsString::from).collect::<Vec<_>>();
        if args_vec.is_empty() {
            args_vec.push(OsString::from("noop"));
        }
        GitProcessSpec::new(
            crate::application::git_process::GitExecutable::new(helper_path())
                .expect("helper executable"),
            args_vec,
            std::env::temp_dir(),
            crate::application::git_process::GitExecutionProfile::LocalWrite,
            stdin,
        )
        .expect("helper process spec")
    }

    fn marker_path(root: &std::path::Path, name: &str) -> String {
        root.join(name).to_string_lossy().into_owned()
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
    fn suspended_process_is_assigned_to_job_and_does_not_run_before_resume() {
        let temp = tempfile::tempdir().expect("tempdir");
        let started = marker_path(temp.path(), "started");
        let completed = marker_path(temp.path(), "completed");
        let job_name = generate_job_name().expect("job name");
        let mut process = JobProcess::spawn_suspended(
            job_name.clone(),
            helper_config(&["signal-sleep", &started, "20", &completed], None),
        )
        .expect("spawn suspended");
        assert_eq!(process.job_name(), job_name);
        assert!(process.pid() > 0);
        assert!(process.created_at().is_some());
        assert_eq!(process.process_state(), ProcessState::SuspendedInJob);
        assert_eq!(process.query_active_processes(), Ok(1));
        thread::sleep(Duration::from_millis(80));
        assert!(!std::path::Path::new(&started).exists());
        process.resume().expect("resume");
        assert_eq!(process.process_state(), ProcessState::Running);
        let completed_result = process
            .wait_for_completion(Duration::from_secs(5), None, 4096, 4096)
            .expect("wait completion");
        assert_eq!(completed_result.exit_code, 0);
        assert!(completed_result.cleanup.confirmed_terminated());
        assert_eq!(completed_result.cleanup.active_processes, Some(0));
        assert!(std::path::Path::new(&started).exists());
        assert!(std::path::Path::new(&completed).exists());
    }

    #[test]
    fn stdin_payload_is_delivered_and_output_captured() {
        let job_name = generate_job_name().expect("job name");
        let mut process = JobProcess::spawn_suspended(
            job_name,
            helper_config(&["stdin-echo"], Some(b"commit message\n".to_vec())),
        )
        .expect("spawn");
        process.resume().expect("resume");
        let result = process
            .wait_for_completion(Duration::from_secs(5), None, 4096, 4096)
            .expect("wait");
        assert_eq!(result.exit_code, 0);
        assert_eq!(result.stdout, b"commit message\n");
        assert!(result.stderr.is_empty());
        assert!(result.cleanup.cleanup_errors.is_empty());
    }

    #[test]
    fn timeout_terminates_job_tree_and_never_reports_success() {
        let temp = tempfile::tempdir().expect("tempdir");
        let started = marker_path(temp.path(), "started");
        let completed = marker_path(temp.path(), "completed");
        let job_name = generate_job_name().expect("job name");
        let mut process = JobProcess::spawn_suspended(
            job_name,
            helper_config(&["signal-sleep", &started, "5000", &completed], None),
        )
        .expect("spawn");
        process.resume().expect("resume");
        let error = match process.wait_for_completion(Duration::from_millis(150), None, 4096, 4096)
        {
            Ok(_) => panic!("timeout must fail"),
            Err(error) => error,
        };
        assert!(matches!(error.kind, JobProcessErrorKind::Timeout(_)));
        assert!(error.cleanup.confirmed_terminated(), "{:?}", error.cleanup);
        assert_eq!(error.cleanup.active_processes, Some(0));
        thread::sleep(Duration::from_millis(200));
        assert!(!std::path::Path::new(&completed).exists());
    }

    #[test]
    fn cancellation_terminates_job_tree() {
        let temp = tempfile::tempdir().expect("tempdir");
        let started = marker_path(temp.path(), "started");
        let completed = marker_path(temp.path(), "completed");
        let job_name = generate_job_name().expect("job name");
        let mut process = JobProcess::spawn_suspended(
            job_name,
            helper_config(&["signal-sleep", &started, "5000", &completed], None),
        )
        .expect("spawn");
        process.resume().expect("resume");
        let cancellation = CancellationToken::new();
        let canceller = cancellation.clone();
        let cancelling = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            canceller.cancel();
        });
        let error = match process.wait_for_completion(
            Duration::from_secs(5),
            Some(&cancellation),
            4096,
            4096,
        ) {
            Ok(_) => panic!("cancellation must fail"),
            Err(error) => error,
        };
        cancelling.join().expect("canceller join");
        assert!(matches!(error.kind, JobProcessErrorKind::Cancelled));
        assert!(error.cleanup.confirmed_terminated());
        assert_eq!(error.cleanup.active_processes, Some(0));
        thread::sleep(Duration::from_millis(200));
        assert!(!std::path::Path::new(&completed).exists());
    }

    #[test]
    fn root_exit_with_remaining_helper_terminates_job_tree() {
        let temp = tempfile::tempdir().expect("tempdir");
        let started = marker_path(temp.path(), "started");
        let completed = marker_path(temp.path(), "completed");
        let job_name = generate_job_name().expect("job name");
        let mut process = JobProcess::spawn_suspended(
            job_name,
            helper_config(&["spawn-child-sleep", &started, "400", &completed], None),
        )
        .expect("spawn");
        process.resume().expect("resume");
        let result = process
            .wait_for_completion(Duration::from_secs(5), None, 4096, 4096)
            .expect("root exits and helpers are terminated");
        assert_eq!(result.exit_code, 0);
        assert_eq!(result.cleanup.active_processes, Some(0));
        assert!(result.cleanup.confirmed_terminated());
        thread::sleep(Duration::from_millis(500));
        assert!(!std::path::Path::new(&completed).exists());
    }

    #[test]
    fn output_limit_is_reported_and_job_is_cleaned_up() {
        let job_name = generate_job_name().expect("job name");
        let mut process =
            JobProcess::spawn_suspended(job_name, helper_config(&["stdout", "10000"], None))
                .expect("spawn");
        process.resume().expect("resume");
        let error = match process.wait_for_completion(Duration::from_secs(5), None, 1024, 4096) {
            Ok(_) => panic!("limit must fail"),
            Err(error) => error,
        };
        assert!(matches!(
            error.kind,
            JobProcessErrorKind::OutputLimitExceeded {
                stream: "stdout",
                limit: 1024
            }
        ));
        assert_eq!(error.cleanup.active_processes, Some(0));
    }

    #[test]
    fn recover_named_job_terminates_existing_job_tree() {
        let temp = tempfile::tempdir().expect("tempdir");
        let started = marker_path(temp.path(), "started");
        let completed = marker_path(temp.path(), "completed");
        let job_name = generate_job_name().expect("job name");
        let mut process = JobProcess::spawn_suspended(
            job_name.clone(),
            helper_config(&["signal-sleep", &started, "5000", &completed], None),
        )
        .expect("spawn");
        process.resume().expect("resume");
        assert!(wait_for_file(&started));
        let created_at = process.created_at().expect("created");
        let target = ExpectedJobIdentity {
            job_name: &job_name,
            pid: process.pid(),
            created_at: &created_at,
            session_id: process.session_id().expect("session"),
        };
        let confirmation =
            recover_named_job(target, Duration::from_secs(2), true).expect("confirmed termination");
        assert_eq!(
            confirmation.state(),
            ConfirmedProcessState::TerminatedConfirmed
        );
        assert_eq!(
            confirmation.method(),
            ConfirmationMethod::JobActiveProcessesZero
        );
        assert_eq!(confirmation.active_processes(), Some(0));
        assert!(
            confirmation.cleanup_diagnostics().is_empty(),
            "{:?}",
            confirmation.cleanup_diagnostics()
        );
        let cleanup = process.terminate_and_confirm(Duration::from_secs(1));
        assert_eq!(cleanup.process_state, ProcessState::TerminatedConfirmed);
        assert!(!std::path::Path::new(&completed).exists());
    }

    #[test]
    fn missing_executable_and_existing_job_name_fail_without_running_process() {
        let temp = tempfile::tempdir().expect("tempdir");
        let invalid_executable = temp.path().join("ezgitgui-no-such-valid-pe.exe");
        std::fs::write(&invalid_executable, b"not a pe image").expect("fake exe");
        let missing_name = generate_job_name().expect("job name");
        let failed_launch_name = missing_name.clone();
        let missing = JobProcess::spawn_suspended(
            missing_name,
            GitProcessSpec::new(
                crate::application::git_process::GitExecutable::new(invalid_executable)
                    .expect("validated file"),
                Vec::new(),
                std::env::temp_dir(),
                crate::application::git_process::GitExecutionProfile::LocalWrite,
                None,
            )
            .expect("spec"),
        )
        .expect_err("invalid executable must fail");
        assert!(matches!(
            missing.kind,
            JobProcessErrorKind::ProcessCreationFailed(_)
        ));
        assert_eq!(missing.cleanup.process_state, ProcessState::NotCreated);
        let launch_failure = missing.launch_failure(&failed_launch_name);
        let confirmation = launch_failure
            .confirmation
            .expect("trusted not-created confirmation");
        assert_eq!(confirmation.job_name(), Some(failed_launch_name.as_str()));
        assert!(confirmation.is_confirmed_terminal_or_not_created());

        let job_name = generate_job_name().expect("job name");
        let _first = JobProcess::spawn_suspended(job_name.clone(), helper_config(&["noop"], None))
            .expect("first job");
        let duplicate = JobProcess::spawn_suspended(job_name, helper_config(&["noop"], None))
            .expect_err("duplicate job name must fail");
        assert!(matches!(
            duplicate.kind,
            JobProcessErrorKind::JobCreationFailed(_)
        ));
    }

    #[test]
    fn resume_twice_is_rejected_without_hiding_state() {
        let job_name = generate_job_name().expect("job name");
        let mut process =
            JobProcess::spawn_suspended(job_name, helper_config(&["noop"], None)).expect("spawn");
        process.resume().expect("first resume");
        let error = process.resume().expect_err("second resume");
        assert!(matches!(error.kind, JobProcessErrorKind::InvalidState(_)));
        let cleanup = process.terminate_and_confirm(Duration::from_secs(1));
        assert_eq!(cleanup.process_state, ProcessState::TerminatedConfirmed);
        assert_eq!(cleanup.active_processes, Some(0));
    }

    #[test]
    fn recover_named_job_absent_pid_is_confirmed_and_permission_error_is_rejected() {
        let missing_job = "EasyGitJob-definitely-missing";
        let absent_pid = 0xFFFF_FFF0_u32;
        let confirmation = recover_named_job(
            ExpectedJobIdentity {
                job_name: missing_job,
                pid: absent_pid,
                created_at: "12345",
                session_id: 1,
            },
            Duration::from_millis(50),
            false,
        )
        .expect("absent PID with missing job confirms");
        assert_eq!(
            confirmation.method(),
            ConfirmationMethod::JobAbsentPidAbsent
        );
        assert_eq!(
            confirmation.state(),
            ConfirmedProcessState::TerminatedConfirmed
        );

        let invalid = recover_named_job(
            ExpectedJobIdentity {
                job_name: "",
                pid: 1,
                created_at: "1",
                session_id: 1,
            },
            Duration::from_millis(50),
            false,
        )
        .expect_err("empty job name invalid");
        assert_eq!(invalid.kind, JobRecoveryErrorKind::InvalidTarget);

        let reused = recover_named_job(
            ExpectedJobIdentity {
                job_name: missing_job,
                pid: std::process::id(),
                created_at: "not-the-current-creation-time",
                session_id: process_session_id(std::process::id()).unwrap_or(1),
            },
            Duration::from_millis(50),
            false,
        )
        .expect("PID reuse proves old process absent");
        assert_eq!(reused.method(), ConfirmationMethod::JobAbsentPidReused);
    }

    #[test]
    fn recover_named_job_missing_job_is_not_proof_when_process_identity_still_alive() {
        let pid = std::process::id();
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        assert!(!process.is_null(), "current process handle");
        let created_at = process_creation_time(process).expect("current creation time");
        assert_ne!(unsafe { CloseHandle(process) }, 0);
        let session_id = process_session_id(pid).expect("current session");
        let error = recover_named_job(
            ExpectedJobIdentity {
                job_name: "EasyGitJob-definitely-missing",
                pid,
                created_at: &created_at,
                session_id,
            },
            Duration::from_millis(50),
            false,
        )
        .expect_err("absent job with live matching PID is not proof");
        assert_eq!(error.kind, JobRecoveryErrorKind::ProcessStillAlive);
    }

    #[test]
    fn startup_inspection_refuses_to_terminate_active_orphan_job() {
        let temp = tempfile::tempdir().expect("tempdir");
        let started = marker_path(temp.path(), "started");
        let completed = marker_path(temp.path(), "completed");
        let job_name = generate_job_name().expect("job name");
        let mut process = JobProcess::spawn_suspended(
            job_name.clone(),
            helper_config(&["signal-sleep", &started, "5000", &completed], None),
        )
        .expect("spawn");
        process.resume().expect("resume");
        assert!(wait_for_file(&started));
        let created_at = process.created_at().expect("created");
        let target = ExpectedJobIdentity {
            job_name: &job_name,
            pid: process.pid(),
            created_at: &created_at,
            session_id: process.session_id().expect("session"),
        };
        let error = recover_named_job(target, Duration::from_millis(100), false)
            .expect_err("startup inspection must not terminate active job");
        assert!(matches!(
            error.kind,
            JobRecoveryErrorKind::ActiveProcessesNonZero(count) if count >= 1
        ));
        let cleanup = process.terminate_and_confirm(Duration::from_secs(1));
        assert_eq!(cleanup.process_state, ProcessState::TerminatedConfirmed);
        assert!(!std::path::Path::new(&completed).exists());
    }

    #[test]
    fn job_launch_flags_keep_suspended_job_and_hidden_console() {
        use windows_sys::Win32::System::Threading::{CREATE_NEW_CONSOLE, CREATE_NO_WINDOW};
        assert_ne!(JOB_CREATE_FLAGS & CREATE_SUSPENDED, 0);
        assert_ne!(JOB_CREATE_FLAGS & CREATE_NO_WINDOW, 0);
        assert_eq!(JOB_CREATE_FLAGS & CREATE_NEW_CONSOLE, 0);
        assert_ne!(JOB_CREATE_FLAGS & EXTENDED_STARTUPINFO_PRESENT, 0);
        assert_ne!(JOB_CREATE_FLAGS & CREATE_UNICODE_ENVIRONMENT, 0);
    }

    #[test]
    fn command_line_quotes_spaces_quotes_and_backslashes() {
        let mut line = Vec::new();
        append_quoted(&mut line, OsStr::new("C:\\Program Files\\Git\\git.exe"));
        let rendered: Vec<u16> = line;
        let text = String::from_utf16(&rendered).expect("utf16");
        assert_eq!(text, "\"C:\\Program Files\\Git\\git.exe\"");

        let mut line = Vec::new();
        append_quoted(&mut line, OsStr::new("--arg=a b"));
        let text = String::from_utf16(&line).expect("utf16");
        assert_eq!(text, "\"--arg=a b\"");

        let mut line = Vec::new();
        append_quoted(&mut line, OsStr::new("plain"));
        let text = String::from_utf16(&line).expect("utf16");
        assert_eq!(text, "plain");
    }

    #[test]
    fn environment_block_is_double_nul_terminated() {
        let block =
            build_environment_block(&[(OsString::from("PATH"), OsString::from("C:\\Windows"))]);
        let expected: Vec<u16> = "PATH=C:\\Windows\0\0".encode_utf16().collect();
        assert_eq!(block, expected);
        let empty = build_environment_block(&[]);
        assert_eq!(empty, vec![0, 0]);
    }
}
