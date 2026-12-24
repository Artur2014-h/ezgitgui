use crate::application::ports::BoxFuture;
use crate::application::recovery::{RecoveryJournalStore, RecoveryStoreError};
use crate::domain::recovery::{
    NewRecoveryEntry, OperationOutcome, ProcessConfirmation, RecoveryJournalEntry,
    RecoveryRequirement, RecoveryResolution,
};
use crate::infrastructure::database::{Database, DbError};

impl RecoveryJournalStore for Database {
    fn prepare_entry<'a>(
        &'a self,
        entry: NewRecoveryEntry,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let database = self.clone();
        Box::pin(async move {
            database
                .prepare_recovery_entry(entry)
                .await
                .map_err(map_store_error)
        })
    }

    fn mark_process_assigned<'a>(
        &'a self,
        operation_id: String,
        pid: u32,
        created_at: Option<String>,
        session_id: Option<u32>,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let database = self.clone();
        Box::pin(async move {
            database
                .mark_process_assigned(&operation_id, pid, created_at, session_id)
                .await
                .map_err(map_store_error)
        })
    }

    fn mark_resume_authorized<'a>(
        &'a self,
        operation_id: String,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let database = self.clone();
        Box::pin(async move {
            database
                .mark_resume_authorized(&operation_id)
                .await
                .map_err(map_store_error)
        })
    }

    fn record_terminal_outcome<'a>(
        &'a self,
        operation_id: String,
        outcome: OperationOutcome,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let database = self.clone();
        Box::pin(async move {
            database
                .record_terminal_outcome(&operation_id, outcome)
                .await
                .map_err(map_store_error)
        })
    }

    fn confirm_process_state<'a>(
        &'a self,
        operation_id: String,
        confirmation: ProcessConfirmation,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let database = self.clone();
        Box::pin(async move {
            database
                .confirm_process_state(&operation_id, confirmation)
                .await
                .map_err(map_store_error)
        })
    }

    fn block_recovery_entry<'a>(
        &'a self,
        operation_id: String,
        requirements: Vec<RecoveryRequirement>,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let database = self.clone();
        Box::pin(async move {
            database
                .block_recovery_entry(&operation_id, requirements)
                .await
                .map_err(map_store_error)
        })
    }

    fn verify_and_resolve_recovery_entry<'a>(
        &'a self,
        operation_id: String,
        resolution: RecoveryResolution,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let database = self.clone();
        Box::pin(async move {
            database
                .verify_and_resolve_recovery_entry(&operation_id, resolution)
                .await
                .map_err(map_store_error)
        })
    }

    fn verify_and_resolve_manual_launch_failure_recovery_entry<'a>(
        &'a self,
        operation_id: String,
        resolution: RecoveryResolution,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let database = self.clone();
        Box::pin(async move {
            database
                .verify_and_resolve_manual_launch_failure_recovery_entry(&operation_id, resolution)
                .await
                .map_err(map_store_error)
        })
    }

    fn acknowledge_entry<'a>(
        &'a self,
        operation_id: String,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
        let database = self.clone();
        Box::pin(async move {
            database
                .acknowledge_recovery_entry(&operation_id)
                .await
                .map_err(map_store_error)
        })
    }

    fn load_unresolved<'a>(
        &'a self,
    ) -> BoxFuture<'a, Result<Vec<RecoveryJournalEntry>, RecoveryStoreError>> {
        let database = self.clone();
        Box::pin(async move {
            database
                .load_unresolved_recovery_entries()
                .await
                .map_err(map_store_error)
        })
    }

    fn load_entry<'a>(
        &'a self,
        operation_id: String,
    ) -> BoxFuture<'a, Result<Option<RecoveryJournalEntry>, RecoveryStoreError>> {
        let database = self.clone();
        Box::pin(async move {
            database
                .load_recovery_entry(&operation_id)
                .await
                .map_err(map_store_error)
        })
    }
}

fn map_store_error(error: DbError) -> RecoveryStoreError {
    match error {
        DbError::Closed | DbError::WorkerUnavailable | DbError::WorkerGone => {
            RecoveryStoreError::Unavailable
        }
        DbError::ShuttingDown | DbError::ShutdownFailed => RecoveryStoreError::ShuttingDown,
        DbError::QueueFull => RecoveryStoreError::QueueFull,
        other => RecoveryStoreError::OperationFailed(other.to_string()),
    }
}
