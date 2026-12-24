#![allow(dead_code)]

use std::sync::Arc;
use std::time::Duration;

use crate::application::csp_rng::{generate_job_name, CspRngError};
use crate::application::git_process::GitProcessSpec;
use crate::application::recovery::RecoveryJournalStore;
use crate::domain::recovery::{
    CleanupDiagnostic, ConfirmedProcessState, NewRecoveryEntry, OperationOutcome,
    OperationRecoveryKind, ProcessConfirmation, ProcessState, RecoveryBaseline,
    RecoveryClassification, RecoveryPayload, RecoveryRequirement, RecoveryResolution,
    LAUNCH_FAILURE_VERIFICATION_REQUIRED,
};

pub(crate) const DURABLE_LAUNCH_CLEANUP_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProcessCleanupReport {
    pub process_state: ProcessState,
    pub active_processes: Option<u32>,
    pub cleanup_errors: Vec<CleanupDiagnostic>,
}

impl ProcessCleanupReport {
    pub(crate) fn confirmed_terminated(&self) -> bool {
        self.process_state == ProcessState::TerminatedConfirmed
            && self.active_processes == Some(0)
            && !self.cleanup_errors.iter().any(|item| item.blocking)
    }

    pub(crate) fn blocking_diagnostics(&self) -> Vec<CleanupDiagnostic> {
        self.cleanup_errors
            .iter()
            .filter(|item| item.blocking)
            .cloned()
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProcessControlError {
    pub message: String,
    pub cleanup: ProcessCleanupReport,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProcessWaitError {
    pub message: String,
    pub cancelled: bool,
    pub timed_out: bool,
    pub cleanup: ProcessCleanupReport,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProcessWaitOutcome {
    pub exit_code: u32,
    pub cleanup: ProcessCleanupReport,
}

pub(crate) trait SuspendedProcessControl: Send {
    fn job_name(&self) -> &str;
    fn pid(&self) -> u32;
    fn created_at(&self) -> Option<String>;
    fn session_id(&self) -> Option<u32>;
    fn process_state(&self) -> ProcessState;
    fn resume(&mut self) -> Result<(), ProcessControlError>;
    fn terminate_and_confirm(&mut self, timeout: Duration) -> ProcessCleanupReport;
    fn confirm_and_terminate(
        &mut self,
        timeout: Duration,
    ) -> Result<ProcessConfirmation, ProcessControlError>;

    fn wait_for_completion(
        &mut self,
        timeout: Duration,
        cancellation: Option<&crate::application::cancellation::CancellationToken>,
    ) -> Result<ProcessWaitOutcome, ProcessWaitError> {
        let _ = (timeout, cancellation);
        Err(ProcessWaitError {
            message: "process wait is not implemented by this control".to_owned(),
            cancelled: false,
            timed_out: false,
            cleanup: self.terminate_and_confirm(DURABLE_LAUNCH_CLEANUP_TIMEOUT),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProcessLaunchFailure {
    pub message: String,
    pub process_state: ProcessState,
    pub cleanup_errors: Vec<CleanupDiagnostic>,
    pub confirmation: Option<Box<ProcessConfirmation>>,
}

pub(crate) trait JobProcessLauncher: Send + Sync {
    fn launch_suspended(
        &self,
        job_name: String,
        spec: GitProcessSpec,
    ) -> Result<Box<dyn SuspendedProcessControl>, ProcessLaunchFailure>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DurableLaunchStage {
    Csprng,
    ValidateRequest,
    PrepareJournal,
    LaunchProcess,
    MarkProcessAssigned,
    MarkResumeAuthorized,
    ResumeProcess,
    ConfirmProcess,
    RecordOutcome,
    BlockRecovery,
    VerifyResolve,
    ResolveEntry,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DurableLaunchError {
    pub stage: DurableLaunchStage,
    pub primary: String,
    pub cleanup_errors: Vec<String>,
}

impl std::fmt::Display for DurableLaunchError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "durable launch failed at {:?}: {}",
            self.stage, self.primary
        )
    }
}

impl std::error::Error for DurableLaunchError {}

#[derive(Clone)]
pub(crate) struct DurableLaunchRequest {
    pub operation_id: String,
    pub repository_key: String,
    pub kind: OperationRecoveryKind,
    pub baseline: RecoveryBaseline,
    pub payload: RecoveryPayload,
    pub process: GitProcessSpec,
}

#[derive(Clone)]
pub(crate) struct PreparedLaunch {
    pub(crate) entry: NewRecoveryEntry,
    pub(crate) process: GitProcessSpec,
}

type JobNameGenerator = Arc<dyn Fn() -> Result<String, CspRngError> + Send + Sync>;

#[derive(Clone)]
pub(crate) struct DurableLauncher {
    journal: Arc<dyn RecoveryJournalStore>,
    launcher: Arc<dyn JobProcessLauncher>,
    job_name_generator: JobNameGenerator,
}

impl DurableLauncher {
    pub(crate) fn new(
        journal: Arc<dyn RecoveryJournalStore>,
        launcher: Arc<dyn JobProcessLauncher>,
    ) -> Self {
        Self::with_job_name_generator(journal, launcher, Arc::new(generate_job_name))
    }

    pub(crate) fn with_job_name_generator(
        journal: Arc<dyn RecoveryJournalStore>,
        launcher: Arc<dyn JobProcessLauncher>,
        generator: JobNameGenerator,
    ) -> Self {
        Self {
            journal,
            launcher,
            job_name_generator: generator,
        }
    }

    pub(crate) fn prepare_request(
        &self,
        request: DurableLaunchRequest,
    ) -> Result<PreparedLaunch, DurableLaunchError> {
        let job_name = (self.job_name_generator)().map_err(|error| DurableLaunchError {
            stage: DurableLaunchStage::Csprng,
            primary: error.to_string(),
            cleanup_errors: Vec::new(),
        })?;
        let entry = NewRecoveryEntry {
            operation_id: request.operation_id,
            repository_key: request.repository_key,
            kind: request.kind,
            job_name,
            baseline: request.baseline,
            payload: request.payload,
        };
        entry.validate().map_err(|error| DurableLaunchError {
            stage: DurableLaunchStage::ValidateRequest,
            primary: error.to_string(),
            cleanup_errors: Vec::new(),
        })?;
        Ok(PreparedLaunch {
            entry,
            process: request.process,
        })
    }

    #[cfg(test)]
    pub(crate) async fn launch(
        &self,
        request: DurableLaunchRequest,
    ) -> Result<DurableJob, DurableLaunchError> {
        let prepared = self.prepare_request(request)?;
        self.journal
            .prepare_entry(prepared.entry.clone())
            .await
            .map_err(|error| DurableLaunchError {
                stage: DurableLaunchStage::PrepareJournal,
                primary: error.to_string(),
                cleanup_errors: Vec::new(),
            })?;
        self.launch_prepared(prepared).await
    }

    pub(crate) async fn launch_prepared(
        &self,
        prepared: PreparedLaunch,
    ) -> Result<DurableJob, DurableLaunchError> {
        let operation_id = prepared.entry.operation_id.clone();
        let job_name = prepared.entry.job_name.clone();
        let mut process = match self
            .launcher
            .launch_suspended(job_name.clone(), prepared.process)
        {
            Ok(process) => process,
            Err(failure) => {
                let mut cleanup_errors: Vec<String> = failure
                    .cleanup_errors
                    .iter()
                    .map(|item| format!("{}: {}", item.kind.as_str(), item.message))
                    .collect();
                self.record_launch_failure_unresolved(
                    &operation_id,
                    failure.confirmation.map(|confirmation| *confirmation),
                    &mut cleanup_errors,
                )
                .await;
                return Err(DurableLaunchError {
                    stage: DurableLaunchStage::LaunchProcess,
                    primary: format!(
                        "{} (process state: {})",
                        failure.message,
                        failure.process_state.as_str()
                    ),
                    cleanup_errors,
                });
            }
        };

        let pid = process.pid();
        let created_at = process.created_at();
        let session_id = process.session_id();
        if let Err(error) = self
            .journal
            .mark_process_assigned(operation_id.clone(), pid, created_at, session_id)
            .await
        {
            let (confirmation, mut cleanup_errors) = cleanup_process(process.as_mut());
            self.record_unconfirmed_unresolved(
                &operation_id,
                confirmation,
                ProcessState::SuspendedInJob,
                &mut cleanup_errors,
            )
            .await;
            return Err(DurableLaunchError {
                stage: DurableLaunchStage::MarkProcessAssigned,
                primary: error.to_string(),
                cleanup_errors,
            });
        }

        if let Err(error) = self
            .journal
            .mark_resume_authorized(operation_id.clone())
            .await
        {
            let (confirmation, mut cleanup_errors) = cleanup_process(process.as_mut());
            self.record_unconfirmed_unresolved(
                &operation_id,
                confirmation,
                ProcessState::SuspendedInJob,
                &mut cleanup_errors,
            )
            .await;
            return Err(DurableLaunchError {
                stage: DurableLaunchStage::MarkResumeAuthorized,
                primary: error.to_string(),
                cleanup_errors,
            });
        }

        if let Err(error) = process.resume() {
            let mut cleanup_errors = diagnostic_strings(&error.cleanup);
            let (confirmation, further_errors) = cleanup_process(process.as_mut());
            cleanup_errors.extend(further_errors);
            self.record_unconfirmed_unresolved(
                &operation_id,
                confirmation,
                error.cleanup.process_state,
                &mut cleanup_errors,
            )
            .await;
            return Err(DurableLaunchError {
                stage: DurableLaunchStage::ResumeProcess,
                primary: error.message,
                cleanup_errors,
            });
        }

        Ok(DurableJob {
            journal: Arc::clone(&self.journal),
            operation_id,
            job_name,
            process,
        })
    }

    async fn record_launch_failure_unresolved(
        &self,
        operation_id: &str,
        confirmation: Option<ProcessConfirmation>,
        cleanup_errors: &mut Vec<String>,
    ) {
        let (outcome, requirement) = if confirmation.is_some() {
            (
                OperationOutcome::Failed,
                RecoveryRequirement::new(
                    LAUNCH_FAILURE_VERIFICATION_REQUIRED,
                    "Launch failed; recovery verification is required before resolution",
                ),
            )
        } else {
            (
                OperationOutcome::Unconfirmed,
                RecoveryRequirement::new(
                    "launch_process_state_unconfirmed",
                    "Launch failed without trusted process state; recovery verification is required",
                ),
            )
        };
        if let Some(confirmation) = confirmation {
            if let Err(error) = self
                .journal
                .confirm_process_state(operation_id.to_owned(), confirmation)
                .await
            {
                cleanup_errors.push(format!("journal process confirmation failed: {}", error));
            }
        }
        if let Err(error) = self
            .journal
            .record_terminal_outcome(operation_id.to_owned(), outcome)
            .await
        {
            cleanup_errors.push(format!("journal terminal outcome not recorded: {}", error));
            return;
        }
        if let Err(error) = self
            .journal
            .block_recovery_entry(operation_id.to_owned(), vec![requirement])
            .await
        {
            cleanup_errors.push(format!("journal recovery block not recorded: {}", error));
        }
    }

    async fn record_unconfirmed_unresolved(
        &self,
        operation_id: &str,
        confirmation: Option<ProcessConfirmation>,
        process_state: ProcessState,
        cleanup_errors: &mut Vec<String>,
    ) {
        if let Some(confirmation) = confirmation {
            if let Err(error) = self
                .journal
                .confirm_process_state(operation_id.to_owned(), confirmation)
                .await
            {
                cleanup_errors.push(format!("journal process confirmation failed: {}", error));
            }
        }
        if let Err(error) = self
            .journal
            .record_terminal_outcome(operation_id.to_owned(), OperationOutcome::Unconfirmed)
            .await
        {
            cleanup_errors.push(format!(
                "journal unconfirmed outcome not recorded: {} (process state: {})",
                error,
                process_state.as_str()
            ));
        }
        if let Err(error) = self
            .journal
            .block_recovery_entry(
                operation_id.to_owned(),
                vec![RecoveryRequirement::new(
                    "process_or_recovery_verification_required",
                    "Process or operation outcome requires recovery verification",
                )],
            )
            .await
        {
            cleanup_errors.push(format!("journal recovery block not recorded: {}", error));
        }
    }
}

pub(crate) struct DurableJob {
    journal: Arc<dyn RecoveryJournalStore>,
    operation_id: String,
    job_name: String,
    process: Box<dyn SuspendedProcessControl>,
}

impl std::fmt::Debug for DurableJob {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DurableJob")
            .field("operation_id", &self.operation_id)
            .field("job_name", &self.job_name)
            .field("process_state", &self.process.process_state())
            .finish()
    }
}

impl DurableJob {
    pub(crate) fn operation_id(&self) -> &str {
        &self.operation_id
    }

    pub(crate) fn job_name(&self) -> &str {
        &self.job_name
    }

    pub(crate) fn process_state(&self) -> ProcessState {
        self.process.process_state()
    }

    pub(crate) fn terminate_and_confirm_process(&mut self) -> ProcessCleanupReport {
        self.process
            .terminate_and_confirm(DURABLE_LAUNCH_CLEANUP_TIMEOUT)
    }

    pub(crate) fn confirm_and_terminate_process(
        &mut self,
    ) -> Result<ProcessConfirmation, ProcessControlError> {
        self.process
            .confirm_and_terminate(DURABLE_LAUNCH_CLEANUP_TIMEOUT)
    }

    pub(crate) fn wait_for_completion(
        &mut self,
        timeout: Duration,
        cancellation: Option<&crate::application::cancellation::CancellationToken>,
    ) -> Result<ProcessWaitOutcome, ProcessWaitError> {
        self.process.wait_for_completion(timeout, cancellation)
    }

    /// Records a fail-closed unresolved state when no trusted process
    /// confirmation is available. Never resolves the recovery entry.
    pub(crate) async fn block_without_confirmation(
        self,
        outcome: OperationOutcome,
        requirements: Vec<RecoveryRequirement>,
    ) -> Result<(), DurableLaunchError> {
        if !outcome.is_terminal() || outcome == OperationOutcome::Succeeded {
            return Err(DurableLaunchError {
                stage: DurableLaunchStage::RecordOutcome,
                primary: "blocked completion requires a non-success terminal outcome".to_owned(),
                cleanup_errors: Vec::new(),
            });
        }
        self.journal
            .record_terminal_outcome(self.operation_id.clone(), outcome)
            .await
            .map_err(|error| DurableLaunchError {
                stage: DurableLaunchStage::RecordOutcome,
                primary: error.to_string(),
                cleanup_errors: Vec::new(),
            })?;
        self.journal
            .block_recovery_entry(self.operation_id.clone(), requirements)
            .await
            .map_err(|error| DurableLaunchError {
                stage: DurableLaunchStage::BlockRecovery,
                primary: error.to_string(),
                cleanup_errors: Vec::new(),
            })?;
        Ok(())
    }

    pub(crate) async fn complete(
        self,
        outcome: OperationOutcome,
        resolution: RecoveryResolution,
    ) -> Result<(), DurableLaunchError> {
        if !outcome.is_terminal() {
            return Err(DurableLaunchError {
                stage: DurableLaunchStage::RecordOutcome,
                primary: "operation outcome must be terminal".to_owned(),
                cleanup_errors: Vec::new(),
            });
        }
        let process_state = self.process.process_state();
        let confirmation = &resolution.process_confirmation;
        let matches_process = confirmation.job_name() == Some(self.process.job_name())
            && confirmation.pid() == Some(self.process.pid())
            && confirmation.created_at() == self.process.created_at().as_deref()
            && confirmation.session_id() == self.process.session_id();
        if process_state != ProcessState::TerminatedConfirmed
            || confirmation.state() != ConfirmedProcessState::TerminatedConfirmed
            || !matches_process
            || !confirmation.is_confirmed_terminal_or_not_created()
        {
            return Err(DurableLaunchError {
                stage: DurableLaunchStage::ConfirmProcess,
                primary: "terminal completion requires matching trusted process confirmation"
                    .to_owned(),
                cleanup_errors: Vec::new(),
            });
        }
        if outcome == OperationOutcome::Unconfirmed {
            self.journal
                .confirm_process_state(
                    self.operation_id.clone(),
                    resolution.process_confirmation.clone(),
                )
                .await
                .map_err(|error| DurableLaunchError {
                    stage: DurableLaunchStage::ConfirmProcess,
                    primary: error.to_string(),
                    cleanup_errors: Vec::new(),
                })?;
            self.journal
                .record_terminal_outcome(self.operation_id.clone(), outcome)
                .await
                .map_err(|error| DurableLaunchError {
                    stage: DurableLaunchStage::RecordOutcome,
                    primary: error.to_string(),
                    cleanup_errors: Vec::new(),
                })?;
            self.journal
                .block_recovery_entry(
                    self.operation_id.clone(),
                    vec![RecoveryRequirement::new(
                        "unconfirmed_outcome_requires_verification",
                        "Unconfirmed operation requires recovery verification",
                    )],
                )
                .await
                .map_err(|error| DurableLaunchError {
                    stage: DurableLaunchStage::BlockRecovery,
                    primary: error.to_string(),
                    cleanup_errors: Vec::new(),
                })?;
            return Ok(());
        }
        if RecoveryClassification::from_outcome(outcome) != Some(resolution.classification) {
            return Err(DurableLaunchError {
                stage: DurableLaunchStage::VerifyResolve,
                primary: "recovery classification does not match terminal outcome".to_owned(),
                cleanup_errors: Vec::new(),
            });
        }
        self.journal
            .confirm_process_state(
                self.operation_id.clone(),
                resolution.process_confirmation.clone(),
            )
            .await
            .map_err(|error| DurableLaunchError {
                stage: DurableLaunchStage::ConfirmProcess,
                primary: error.to_string(),
                cleanup_errors: Vec::new(),
            })?;
        self.journal
            .record_terminal_outcome(self.operation_id.clone(), outcome)
            .await
            .map_err(|error| DurableLaunchError {
                stage: DurableLaunchStage::RecordOutcome,
                primary: error.to_string(),
                cleanup_errors: Vec::new(),
            })?;
        self.journal
            .verify_and_resolve_recovery_entry(self.operation_id.clone(), resolution)
            .await
            .map_err(|error| DurableLaunchError {
                stage: DurableLaunchStage::ResolveEntry,
                primary: error.to_string(),
                cleanup_errors: Vec::new(),
            })?;
        Ok(())
    }
}

fn diagnostic_strings(report: &ProcessCleanupReport) -> Vec<String> {
    report
        .cleanup_errors
        .iter()
        .map(|item| format!("{}: {}", item.kind.as_str(), item.message))
        .collect()
}

fn cleanup_process(
    process: &mut dyn SuspendedProcessControl,
) -> (Option<ProcessConfirmation>, Vec<String>) {
    match process.confirm_and_terminate(DURABLE_LAUNCH_CLEANUP_TIMEOUT) {
        Ok(confirmation) => (Some(confirmation), Vec::new()),
        Err(error) => (None, diagnostic_strings(&error.cleanup)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::ports::BoxFuture;
    use crate::application::recovery::RecoveryStoreError;
    use crate::domain::recovery::{
        CleanupDiagnostic, CleanupDiagnosticKind, ConfirmationMethod, ConfirmedProcessState,
        LocalRecoveryVerification, OperationOutcome, OperationRecoveryKind, ProcessConfirmation,
        ProcessState, RecoveryBaseline, RecoveryClassification, RecoveryJournalEntry,
        RecoveryPayload, RecoveryResolution,
    };
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeJournalState {
        calls: Vec<String>,
        resolved: Vec<String>,
        fail_prepare: bool,
        fail_assigned: bool,
        fail_resume_authorized: bool,
        fail_confirm: bool,
        fail_record: bool,
        fail_block: bool,
        fail_resolve: bool,
    }

    #[derive(Clone)]
    struct FakeJournal {
        state: Arc<Mutex<FakeJournalState>>,
    }

    impl FakeJournal {
        fn new() -> Self {
            Self {
                state: Arc::new(Mutex::new(FakeJournalState::default())),
            }
        }
        fn snapshot(&self) -> FakeJournalState {
            let state = self.state.lock().expect("lock");
            FakeJournalState {
                calls: state.calls.clone(),
                resolved: state.resolved.clone(),
                fail_prepare: state.fail_prepare,
                fail_assigned: state.fail_assigned,
                fail_resume_authorized: state.fail_resume_authorized,
                fail_confirm: state.fail_confirm,
                fail_record: state.fail_record,
                fail_block: state.fail_block,
                fail_resolve: state.fail_resolve,
            }
        }
    }

    impl RecoveryJournalStore for FakeJournal {
        fn prepare_entry<'a>(
            &'a self,
            _entry: NewRecoveryEntry,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            let state = Arc::clone(&self.state);
            Box::pin(async move {
                let mut state = state.lock().expect("lock");
                state.calls.push("prepare".to_owned());
                if state.fail_prepare {
                    return Err(RecoveryStoreError::OperationFailed(
                        "prepare failed".to_owned(),
                    ));
                }
                Ok(())
            })
        }
        fn mark_process_assigned<'a>(
            &'a self,
            _operation_id: String,
            _pid: u32,
            _created_at: Option<String>,
            _session_id: Option<u32>,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            let state = Arc::clone(&self.state);
            Box::pin(async move {
                let mut state = state.lock().expect("lock");
                state.calls.push("assigned".to_owned());
                if state.fail_assigned {
                    return Err(RecoveryStoreError::OperationFailed(
                        "assigned failed".to_owned(),
                    ));
                }
                Ok(())
            })
        }
        fn mark_resume_authorized<'a>(
            &'a self,
            _operation_id: String,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            let state = Arc::clone(&self.state);
            Box::pin(async move {
                let mut state = state.lock().expect("lock");
                state.calls.push("resume_authorized".to_owned());
                if state.fail_resume_authorized {
                    return Err(RecoveryStoreError::OperationFailed(
                        "resume authorized failed".to_owned(),
                    ));
                }
                Ok(())
            })
        }
        fn record_terminal_outcome<'a>(
            &'a self,
            _operation_id: String,
            outcome: OperationOutcome,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            let state = Arc::clone(&self.state);
            Box::pin(async move {
                let mut state = state.lock().expect("lock");
                state.calls.push(format!("record:{}", outcome.as_str()));
                if state.fail_record {
                    return Err(RecoveryStoreError::OperationFailed(
                        "record failed".to_owned(),
                    ));
                }
                Ok(())
            })
        }
        fn confirm_process_state<'a>(
            &'a self,
            _operation_id: String,
            _confirmation: ProcessConfirmation,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            let state = Arc::clone(&self.state);
            Box::pin(async move {
                let mut state = state.lock().expect("lock");
                state.calls.push("confirm".to_owned());
                if state.fail_confirm {
                    return Err(RecoveryStoreError::OperationFailed(
                        "confirm failed".to_owned(),
                    ));
                }
                Ok(())
            })
        }
        fn block_recovery_entry<'a>(
            &'a self,
            _operation_id: String,
            _requirements: Vec<RecoveryRequirement>,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            let state = Arc::clone(&self.state);
            Box::pin(async move {
                let mut state = state.lock().expect("lock");
                state.calls.push("block".to_owned());
                if state.fail_block {
                    return Err(RecoveryStoreError::OperationFailed(
                        "block failed".to_owned(),
                    ));
                }
                Ok(())
            })
        }
        fn verify_and_resolve_recovery_entry<'a>(
            &'a self,
            operation_id: String,
            _resolution: RecoveryResolution,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            let state = Arc::clone(&self.state);
            Box::pin(async move {
                let mut state = state.lock().expect("lock");
                state.calls.push("verify_resolve".to_owned());
                if state.fail_resolve {
                    return Err(RecoveryStoreError::OperationFailed(
                        "resolve failed".to_owned(),
                    ));
                }
                state.resolved.push(operation_id);
                Ok(())
            })
        }
        fn verify_and_resolve_manual_launch_failure_recovery_entry<'a>(
            &'a self,
            operation_id: String,
            _resolution: RecoveryResolution,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            let state = Arc::clone(&self.state);
            Box::pin(async move {
                let mut state = state.lock().expect("lock");
                state.calls.push("verify_resolve_manual".to_owned());
                state.resolved.push(operation_id);
                Ok(())
            })
        }
        fn acknowledge_entry<'a>(
            &'a self,
            _operation_id: String,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            Box::pin(async { Ok(()) })
        }
        fn load_unresolved<'a>(
            &'a self,
        ) -> BoxFuture<'a, Result<Vec<RecoveryJournalEntry>, RecoveryStoreError>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn load_entry<'a>(
            &'a self,
            _operation_id: String,
        ) -> BoxFuture<'a, Result<Option<RecoveryJournalEntry>, RecoveryStoreError>> {
            Box::pin(async { Ok(None) })
        }
    }

    #[derive(Clone)]
    struct FakeProcess {
        state: Arc<Mutex<FakeProcessState>>,
    }
    #[derive(Default)]
    struct FakeProcessState {
        resumed: bool,
        terminated: bool,
        resume_calls: usize,
        terminate_calls: usize,
        fail_resume: bool,
        cleanup_blocking: bool,
    }
    impl FakeProcess {
        fn new(fail_resume: bool, cleanup_blocking: bool) -> Self {
            Self {
                state: Arc::new(Mutex::new(FakeProcessState {
                    fail_resume,
                    cleanup_blocking,
                    ..FakeProcessState::default()
                })),
            }
        }
        fn snapshot(&self) -> FakeProcessState {
            let state = self.state.lock().expect("lock");
            FakeProcessState {
                resumed: state.resumed,
                terminated: state.terminated,
                resume_calls: state.resume_calls,
                terminate_calls: state.terminate_calls,
                fail_resume: state.fail_resume,
                cleanup_blocking: state.cleanup_blocking,
            }
        }
    }
    impl SuspendedProcessControl for FakeProcess {
        fn job_name(&self) -> &str {
            "EasyGitJob-fake"
        }
        fn pid(&self) -> u32 {
            42
        }
        fn created_at(&self) -> Option<String> {
            Some("100".to_owned())
        }
        fn session_id(&self) -> Option<u32> {
            Some(1)
        }
        fn process_state(&self) -> ProcessState {
            let state = self.state.lock().expect("lock");
            if state.terminated {
                ProcessState::TerminatedConfirmed
            } else if state.resumed {
                ProcessState::Running
            } else {
                ProcessState::SuspendedInJob
            }
        }
        fn resume(&mut self) -> Result<(), ProcessControlError> {
            let mut state = self.state.lock().expect("lock");
            state.resume_calls += 1;
            if state.fail_resume {
                return Err(ProcessControlError {
                    message: "resume failed".to_owned(),
                    cleanup: ProcessCleanupReport {
                        process_state: ProcessState::SuspendedInJob,
                        active_processes: Some(1),
                        cleanup_errors: vec![CleanupDiagnostic::new(
                            CleanupDiagnosticKind::ProcessWaitFailed,
                            "resume failed cleanup",
                            true,
                        )],
                    },
                });
            }
            state.resumed = true;
            Ok(())
        }
        fn terminate_and_confirm(&mut self, _timeout: Duration) -> ProcessCleanupReport {
            let mut state = self.state.lock().expect("lock");
            state.terminate_calls += 1;
            state.terminated = true;
            if state.cleanup_blocking {
                return ProcessCleanupReport {
                    process_state: ProcessState::Unknown,
                    active_processes: None,
                    cleanup_errors: vec![CleanupDiagnostic::new(
                        CleanupDiagnosticKind::JobQueryFailed,
                        "job query failed",
                        true,
                    )],
                };
            }
            ProcessCleanupReport {
                process_state: ProcessState::TerminatedConfirmed,
                active_processes: Some(0),
                cleanup_errors: Vec::new(),
            }
        }
        fn confirm_and_terminate(
            &mut self,
            timeout: Duration,
        ) -> Result<ProcessConfirmation, ProcessControlError> {
            let report = self.terminate_and_confirm(timeout);
            if !report.confirmed_terminated() {
                return Err(ProcessControlError {
                    message: "termination unconfirmed".to_owned(),
                    cleanup: report,
                });
            }
            let state = self.state.lock().expect("lock");
            if state.cleanup_blocking {
                return Err(ProcessControlError {
                    message: "termination unconfirmed".to_owned(),
                    cleanup: report,
                });
            }
            ProcessConfirmation::confirmed_for_tests(
                ConfirmedProcessState::TerminatedConfirmed,
                Some(self.job_name().to_owned()),
                Some(self.pid()),
                self.created_at(),
                self.session_id(),
                Some(0),
                ConfirmationMethod::JobActiveProcessesZero,
                Vec::new(),
                100,
            )
            .map_err(|error| ProcessControlError {
                message: error.to_string(),
                cleanup: report,
            })
        }
    }

    struct FakeLauncher {
        process: Arc<Mutex<Option<FakeProcess>>>,
        fail: bool,
        fail_confirmation: Option<ProcessConfirmation>,
        fail_cleanup_blocking: bool,
    }
    impl FakeLauncher {
        fn new(
            fail_resume: bool,
            cleanup_blocking: bool,
        ) -> (Self, Arc<Mutex<Option<FakeProcess>>>) {
            let process = Arc::new(Mutex::new(Some(FakeProcess::new(
                fail_resume,
                cleanup_blocking,
            ))));
            (
                Self {
                    process: Arc::clone(&process),
                    fail: false,
                    fail_confirmation: None,
                    fail_cleanup_blocking: false,
                },
                process,
            )
        }
        fn failing_with_not_created() -> Self {
            let confirmation = ProcessConfirmation::confirmed_for_tests(
                ConfirmedProcessState::NotCreated,
                Some("EasyGitJob-fake".to_owned()),
                None,
                None,
                None,
                None,
                ConfirmationMethod::NoProcessCreated,
                Vec::new(),
                100,
            )
            .expect("not created confirmation");
            Self {
                process: Arc::new(Mutex::new(None)),
                fail: true,
                fail_confirmation: Some(confirmation),
                fail_cleanup_blocking: false,
            }
        }
        fn failing_unknown() -> Self {
            Self {
                process: Arc::new(Mutex::new(None)),
                fail: true,
                fail_confirmation: None,
                fail_cleanup_blocking: true,
            }
        }
    }
    impl JobProcessLauncher for FakeLauncher {
        fn launch_suspended(
            &self,
            _job_name: String,
            _spec: GitProcessSpec,
        ) -> Result<Box<dyn SuspendedProcessControl>, ProcessLaunchFailure> {
            if self.fail {
                return Err(ProcessLaunchFailure {
                    message: "launch failed".to_owned(),
                    process_state: if self.fail_confirmation.is_some() {
                        ProcessState::NotCreated
                    } else {
                        ProcessState::Unknown
                    },
                    cleanup_errors: if self.fail_cleanup_blocking {
                        vec![CleanupDiagnostic::new(
                            CleanupDiagnosticKind::JobQueryFailed,
                            "unknown cleanup",
                            true,
                        )]
                    } else {
                        Vec::new()
                    },
                    confirmation: self.fail_confirmation.clone().map(Box::new),
                });
            }
            let process = self
                .process
                .lock()
                .expect("lock")
                .as_ref()
                .expect("fake process")
                .clone();
            Ok(Box::new(process))
        }
    }

    fn test_spec() -> GitProcessSpec {
        let path = std::env::current_exe().expect("current exe");
        GitProcessSpec::new(
            crate::application::git_process::GitExecutable::new(path).expect("executable"),
            Vec::new(),
            std::env::temp_dir(),
            crate::application::git_process::GitExecutionProfile::LocalWrite,
            None,
        )
        .expect("spec")
    }

    fn request() -> DurableLaunchRequest {
        DurableLaunchRequest {
            operation_id: "1".to_owned(),
            repository_key: "repo".to_owned(),
            kind: OperationRecoveryKind::Commit,
            baseline: RecoveryBaseline::default(),
            payload: RecoveryPayload::default(),
            process: test_spec(),
        }
    }

    fn confirmation() -> ProcessConfirmation {
        ProcessConfirmation::confirmed_for_tests(
            ConfirmedProcessState::TerminatedConfirmed,
            Some("EasyGitJob-fake".to_owned()),
            Some(42),
            Some("100".to_owned()),
            Some(1),
            Some(0),
            ConfirmationMethod::JobActiveProcessesZero,
            Vec::new(),
            100,
        )
        .expect("confirmation")
    }

    fn local_verification(outcome: OperationOutcome) -> LocalRecoveryVerification {
        LocalRecoveryVerification {
            operation_id: "1".to_owned(),
            repository_key: "repo".to_owned(),
            kind: OperationRecoveryKind::Commit,
            baseline_snapshot_hash: "baseline".to_owned(),
            observed_snapshot_hash: "observed".to_owned(),
            head_before: Some("a".to_owned()),
            head_after: Some("b".to_owned()),
            index_before: "idx-before".to_owned(),
            index_after: "idx-after".to_owned(),
            worktree_before: "wt-before".to_owned(),
            worktree_after: "wt-after".to_owned(),
            selected_paths: vec!["src/lib.rs".to_owned()],
            evidence_json: "{}".to_owned(),
            classification: RecoveryClassification::from_outcome(outcome).expect("classification"),
            verified_at: 100,
        }
    }

    fn resolution(outcome: OperationOutcome) -> RecoveryResolution {
        RecoveryResolution {
            classification: RecoveryClassification::from_outcome(outcome).expect("classification"),
            process_confirmation: confirmation(),
            local: Some(local_verification(outcome)),
            remote: None,
            verified_at: 100,
        }
    }

    #[tokio::test]
    async fn durable_protocol_orders_writes_before_resume_and_requires_verification() {
        let journal = FakeJournal::new();
        let (launcher, process_slot) = FakeLauncher::new(false, false);
        let durable = DurableLauncher::new(Arc::new(journal.clone()), Arc::new(launcher));
        let mut job = durable.launch(request()).await.expect("launch");
        assert_eq!(
            journal.snapshot().calls,
            vec!["prepare", "assigned", "resume_authorized"]
        );
        let process = process_slot
            .lock()
            .expect("lock")
            .as_ref()
            .expect("process")
            .clone();
        assert!(process.snapshot().resumed);
        let _ = job.confirm_and_terminate_process().expect("confirmation");
        job.complete(
            OperationOutcome::Succeeded,
            resolution(OperationOutcome::Succeeded),
        )
        .await
        .expect("complete");
        assert_eq!(
            journal.snapshot().calls,
            vec![
                "prepare",
                "assigned",
                "resume_authorized",
                "confirm",
                "record:succeeded",
                "verify_resolve"
            ]
        );
    }

    #[tokio::test]
    async fn prepare_failure_never_spawns() {
        let journal = FakeJournal::new();
        journal.state.lock().expect("lock").fail_prepare = true;
        let (launcher, process_slot) = FakeLauncher::new(false, false);
        let durable = DurableLauncher::new(Arc::new(journal), Arc::new(launcher));
        let error = durable
            .launch(request())
            .await
            .expect_err("prepare failure");
        assert_eq!(error.stage, DurableLaunchStage::PrepareJournal);
        assert!(process_slot.lock().expect("lock").is_some());
    }

    #[tokio::test]
    async fn launch_failure_never_resolves_and_records_unresolved_block() {
        let journal = FakeJournal::new();
        let durable = DurableLauncher::new(
            Arc::new(journal.clone()),
            Arc::new(FakeLauncher::failing_with_not_created()),
        );
        let error = durable.launch(request()).await.expect_err("launch failure");
        assert_eq!(error.stage, DurableLaunchStage::LaunchProcess);
        let state = journal.snapshot();
        assert_eq!(
            state.calls,
            vec!["prepare", "confirm", "record:failed", "block"]
        );
        assert!(state.resolved.is_empty());
    }

    #[tokio::test]
    async fn unknown_launch_failure_keeps_unresolved_block() {
        let journal = FakeJournal::new();
        let durable = DurableLauncher::new(
            Arc::new(journal.clone()),
            Arc::new(FakeLauncher::failing_unknown()),
        );
        let error = durable
            .launch(request())
            .await
            .expect_err("unknown launch failure");
        assert!(error
            .cleanup_errors
            .iter()
            .any(|item| item.contains("unknown cleanup")));
        let state = journal.snapshot();
        assert!(state.calls.contains(&"record:unconfirmed".to_owned()));
        assert!(state.calls.contains(&"block".to_owned()));
        assert!(state.resolved.is_empty());
    }

    #[tokio::test]
    async fn assigned_journal_failure_cleans_up_and_never_resumes() {
        let journal = FakeJournal::new();
        journal.state.lock().expect("lock").fail_assigned = true;
        let (launcher, process_slot) = FakeLauncher::new(false, false);
        let durable = DurableLauncher::new(Arc::new(journal.clone()), Arc::new(launcher));
        let error = durable
            .launch(request())
            .await
            .expect_err("assigned failure");
        assert_eq!(error.stage, DurableLaunchStage::MarkProcessAssigned);
        let process = process_slot
            .lock()
            .expect("lock")
            .as_ref()
            .expect("process")
            .clone();
        assert_eq!(process.snapshot().resume_calls, 0);
        assert!(process.snapshot().terminate_calls >= 1);
        assert!(journal.snapshot().resolved.is_empty());
    }

    #[tokio::test]
    async fn resume_authorized_journal_failure_cleans_up_and_never_resumes() {
        let journal = FakeJournal::new();
        journal.state.lock().expect("lock").fail_resume_authorized = true;
        let (launcher, process_slot) = FakeLauncher::new(false, false);
        let durable = DurableLauncher::new(Arc::new(journal.clone()), Arc::new(launcher));
        let error = durable
            .launch(request())
            .await
            .expect_err("resume authorized failure");
        assert_eq!(error.stage, DurableLaunchStage::MarkResumeAuthorized);
        let process = process_slot
            .lock()
            .expect("lock")
            .as_ref()
            .expect("process")
            .clone();
        assert_eq!(process.snapshot().resume_calls, 0);
        assert!(journal.snapshot().resolved.is_empty());
    }

    #[tokio::test]
    async fn resume_failure_cleans_up_and_records_unconfirmed_without_resolve() {
        let journal = FakeJournal::new();
        let (launcher, _) = FakeLauncher::new(true, false);
        let durable = DurableLauncher::new(Arc::new(journal.clone()), Arc::new(launcher));
        let error = durable.launch(request()).await.expect_err("resume failure");
        assert_eq!(error.stage, DurableLaunchStage::ResumeProcess);
        let state = journal.snapshot();
        assert!(state.calls.contains(&"record:unconfirmed".to_owned()));
        assert!(state.calls.contains(&"block".to_owned()));
        assert!(state.resolved.is_empty());
    }

    #[tokio::test]
    async fn journal_failure_after_resume_prevents_resolution() {
        let journal = FakeJournal::new();
        let (launcher, _) = FakeLauncher::new(false, false);
        let durable = DurableLauncher::new(Arc::new(journal.clone()), Arc::new(launcher));
        let mut job = durable.launch(request()).await.expect("launch");
        let _ = job.confirm_and_terminate_process().expect("terminate");
        journal.state.lock().expect("lock").fail_record = true;
        let error = job
            .complete(
                OperationOutcome::Succeeded,
                resolution(OperationOutcome::Succeeded),
            )
            .await
            .expect_err("record failure");
        assert_eq!(error.stage, DurableLaunchStage::RecordOutcome);
        let state = journal.snapshot();
        assert!(!state.calls.contains(&"verify_resolve".to_owned()));
        assert!(state.resolved.is_empty());
    }

    #[tokio::test]
    async fn unconfirmed_completion_records_block_and_never_resolves() {
        let journal = FakeJournal::new();
        let (launcher, _) = FakeLauncher::new(false, false);
        let durable = DurableLauncher::new(Arc::new(journal.clone()), Arc::new(launcher));
        let mut job = durable.launch(request()).await.expect("launch");
        let _ = job.confirm_and_terminate_process().expect("terminate");
        let mut unconfirmed_resolution = resolution(OperationOutcome::Failed);
        unconfirmed_resolution.classification = RecoveryClassification::Failed;
        job.complete(OperationOutcome::Unconfirmed, unconfirmed_resolution)
            .await
            .expect("complete unconfirmed");
        let state = journal.snapshot();
        assert!(state.calls.contains(&"record:unconfirmed".to_owned()));
        assert!(state.calls.contains(&"block".to_owned()));
        assert!(state.resolved.is_empty());
    }

    #[tokio::test]
    async fn csprng_failure_fails_before_journal_or_spawn() {
        let journal = FakeJournal::new();
        let (launcher, process_slot) = FakeLauncher::new(false, false);
        let durable = DurableLauncher::with_job_name_generator(
            Arc::new(journal.clone()),
            Arc::new(launcher),
            Arc::new(|| Err(CspRngError::Unavailable)),
        );
        let error = durable.launch(request()).await.expect_err("csprng failure");
        assert_eq!(error.stage, DurableLaunchStage::Csprng);
        assert!(journal.snapshot().calls.is_empty());
        assert!(process_slot.lock().expect("lock").is_some());
    }

    #[tokio::test]
    async fn complete_without_confirmed_process_termination_fails_closed() {
        let journal = FakeJournal::new();
        let (launcher, process_slot) = FakeLauncher::new(false, false);
        let durable = DurableLauncher::new(Arc::new(journal.clone()), Arc::new(launcher));
        let job = durable.launch(request()).await.expect("launch");
        let error = job
            .complete(
                OperationOutcome::Succeeded,
                resolution(OperationOutcome::Succeeded),
            )
            .await
            .expect_err("unterminated process must fail closed");
        assert_eq!(error.stage, DurableLaunchStage::ConfirmProcess);
        assert_eq!(
            journal.snapshot().calls,
            vec!["prepare", "assigned", "resume_authorized"]
        );
        let process = process_slot
            .lock()
            .expect("lock")
            .as_ref()
            .expect("process")
            .clone();
        assert_eq!(process.snapshot().resume_calls, 1);
        assert_eq!(process.snapshot().terminate_calls, 0);
        assert!(journal.snapshot().resolved.is_empty());
    }

    #[tokio::test]
    async fn complete_with_mismatched_process_confirmation_fails_closed() {
        let journal = FakeJournal::new();
        let (launcher, _) = FakeLauncher::new(false, false);
        let durable = DurableLauncher::new(Arc::new(journal.clone()), Arc::new(launcher));
        let mut job = durable.launch(request()).await.expect("launch");
        let _ = job.confirm_and_terminate_process().expect("terminate");
        let mut mismatched = resolution(OperationOutcome::Succeeded);
        mismatched.process_confirmation = ProcessConfirmation::confirmed_for_tests(
            ConfirmedProcessState::TerminatedConfirmed,
            Some("EasyGitJob-other".to_owned()),
            Some(42),
            Some("100".to_owned()),
            Some(1),
            Some(0),
            ConfirmationMethod::JobActiveProcessesZero,
            Vec::new(),
            100,
        )
        .expect("confirmation");
        let error = job
            .complete(OperationOutcome::Succeeded, mismatched)
            .await
            .expect_err("mismatched confirmation must fail closed");
        assert_eq!(error.stage, DurableLaunchStage::ConfirmProcess);
        assert_eq!(
            journal.snapshot().calls,
            vec!["prepare", "assigned", "resume_authorized"]
        );
        assert!(journal.snapshot().resolved.is_empty());
    }

    #[tokio::test]
    async fn classification_mismatch_never_records_or_resolves() {
        let journal = FakeJournal::new();
        let (launcher, _) = FakeLauncher::new(false, false);
        let durable = DurableLauncher::new(Arc::new(journal.clone()), Arc::new(launcher));
        let mut job = durable.launch(request()).await.expect("launch");
        let _ = job.confirm_and_terminate_process().expect("terminate");
        let mut mismatched = resolution(OperationOutcome::Failed);
        mismatched.classification = RecoveryClassification::Failed;
        let error = job
            .complete(OperationOutcome::Succeeded, mismatched)
            .await
            .expect_err("classification mismatch must fail");
        assert_eq!(error.stage, DurableLaunchStage::VerifyResolve);
        assert_eq!(
            journal.snapshot().calls,
            vec!["prepare", "assigned", "resume_authorized"]
        );
        assert!(journal.snapshot().resolved.is_empty());
    }
}
