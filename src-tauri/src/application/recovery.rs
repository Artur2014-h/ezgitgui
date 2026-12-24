#![cfg_attr(not(test), allow(dead_code))]

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::application::csp_rng::ConfirmationToken;
use crate::application::durable_launch::{DurableJob, DurableLaunchRequest, DurableLauncher};
use crate::application::ports::BoxFuture;
use crate::domain::recovery::{
    AcknowledgementState, ConfirmationMethod, ConfirmedProcessState, NewRecoveryEntry,
    OperationOutcome, ProcessConfirmation, ProcessState, RecoveryJournalEntry, RecoveryPhase,
    RecoveryRequirement, RecoveryResolution, RecoveryState as JournalRecoveryState,
    RepositoryAdmissionState, LAUNCH_FAILURE_VERIFICATION_REQUIRED,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryStoreError {
    Unavailable,
    ShuttingDown,
    QueueFull,
    OperationFailed(String),
}

impl fmt::Display for RecoveryStoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => formatter.write_str("recovery journal store is unavailable"),
            Self::ShuttingDown => formatter.write_str("recovery journal store is shutting down"),
            Self::QueueFull => formatter.write_str("recovery journal store queue is full"),
            Self::OperationFailed(message) => {
                write!(formatter, "recovery journal error: {message}")
            }
        }
    }
}

impl std::error::Error for RecoveryStoreError {}

/// Application port for the durable recovery journal owned by the Database Actor.
pub trait RecoveryJournalStore: Send + Sync {
    fn prepare_entry<'a>(
        &'a self,
        entry: NewRecoveryEntry,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>>;

    fn mark_process_assigned<'a>(
        &'a self,
        operation_id: String,
        pid: u32,
        created_at: Option<String>,
        session_id: Option<u32>,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>>;

    fn mark_resume_authorized<'a>(
        &'a self,
        operation_id: String,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>>;

    fn record_terminal_outcome<'a>(
        &'a self,
        operation_id: String,
        outcome: OperationOutcome,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>>;

    fn confirm_process_state<'a>(
        &'a self,
        operation_id: String,
        confirmation: ProcessConfirmation,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>>;

    fn block_recovery_entry<'a>(
        &'a self,
        operation_id: String,
        requirements: Vec<RecoveryRequirement>,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>>;

    fn verify_and_resolve_recovery_entry<'a>(
        &'a self,
        operation_id: String,
        resolution: RecoveryResolution,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>>;

    fn verify_and_resolve_manual_launch_failure_recovery_entry<'a>(
        &'a self,
        operation_id: String,
        resolution: RecoveryResolution,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>>;

    fn acknowledge_entry<'a>(
        &'a self,
        operation_id: String,
    ) -> BoxFuture<'a, Result<(), RecoveryStoreError>>;

    fn load_unresolved<'a>(
        &'a self,
    ) -> BoxFuture<'a, Result<Vec<RecoveryJournalEntry>, RecoveryStoreError>>;

    fn load_entry<'a>(
        &'a self,
        operation_id: String,
    ) -> BoxFuture<'a, Result<Option<RecoveryJournalEntry>, RecoveryStoreError>>;
}

pub(crate) const DEFAULT_PREPARE_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const STARTUP_INSPECTION_MAX_ENTRIES: usize = 16;
pub(crate) const STARTUP_INSPECTION_PER_ENTRY_TIMEOUT: Duration = Duration::from_millis(500);
pub(crate) const STARTUP_INSPECTION_TOTAL_TIMEOUT: Duration = Duration::from_secs(2);
pub(crate) const STARTUP_PERSIST_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmissionError {
    JournalUnavailable,
    Closing,
    Blocked(RepositoryAdmissionState),
    RandomUnavailable,
    InvalidReservation,
    StaleReservation,
    JournalTimeout,
    JournalFailed(String),
    LaunchFailed(String),
    ManualRecoveryInProgress,
    ManualRecoveryStale,
}

impl fmt::Display for AdmissionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::JournalUnavailable => formatter.write_str("recovery journal is unavailable"),
            Self::Closing => formatter.write_str("operation admission is closing"),
            Self::Blocked(state) => write!(formatter, "operation admission is blocked: {state:?}"),
            Self::RandomUnavailable => {
                formatter.write_str("cannot generate admission reservation identifier")
            }
            Self::InvalidReservation => formatter.write_str("admission reservation is invalid"),
            Self::StaleReservation => {
                formatter.write_str("admission reservation is stale or no longer active")
            }
            Self::JournalTimeout => {
                formatter.write_str("recovery journal prepare acknowledgement timed out")
            }
            Self::JournalFailed(message) => {
                write!(formatter, "recovery journal prepare failed: {message}")
            }
            Self::LaunchFailed(message) => write!(formatter, "durable launch failed: {message}"),
            Self::ManualRecoveryInProgress => {
                formatter.write_str("manual recovery inspection is already active")
            }
            Self::ManualRecoveryStale => {
                formatter.write_str("manual recovery reservation is stale or no longer active")
            }
        }
    }
}

impl std::error::Error for AdmissionError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AdmissionReservation {
    repository_key: String,
    operation_id: String,
    reservation_id: String,
}

impl AdmissionReservation {
    pub(crate) fn repository_key(&self) -> &str {
        &self.repository_key
    }

    pub(crate) fn operation_id(&self) -> &str {
        &self.operation_id
    }

    pub(crate) fn reservation_id(&self) -> &str {
        &self.reservation_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ManualRecoveryReservation {
    repository_key: String,
    target_operation_id: String,
    request_id: String,
}

impl ManualRecoveryReservation {
    pub(crate) fn repository_key(&self) -> &str {
        &self.repository_key
    }

    pub(crate) fn target_operation_id(&self) -> &str {
        &self.target_operation_id
    }

    pub(crate) fn request_id(&self) -> &str {
        &self.request_id
    }
}

#[derive(Debug, Default)]
struct RecoveryState {
    unresolved: HashMap<String, Vec<RecoveryJournalEntry>>,
    admissions: HashMap<String, RepositoryAdmissionState>,
    prepare_started: HashSet<String>,
    manual_recovery: HashMap<String, ManualRecoveryReservation>,
    manual_db_started: HashSet<String>,
    closing: bool,
}

impl RecoveryState {
    fn rebuild_unresolved(&mut self, entries: Vec<RecoveryJournalEntry>) {
        let mut unresolved: HashMap<String, Vec<RecoveryJournalEntry>> = HashMap::new();
        for entry in entries {
            if entry.phase == RecoveryPhase::Resolved {
                continue;
            }
            unresolved
                .entry(entry.repository_key.clone())
                .or_default()
                .push(entry);
        }
        for entries in unresolved.values_mut() {
            entries.sort_by(|left, right| {
                left.created_at
                    .cmp(&right.created_at)
                    .then_with(|| left.operation_id.cmp(&right.operation_id))
            });
        }
        self.unresolved = unresolved;
    }

    fn pending_ids(&self, repository_key: &str) -> Vec<String> {
        self.unresolved
            .get(repository_key)
            .map(|entries| {
                entries
                    .iter()
                    .map(|entry| entry.operation_id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn admission_for(&self, repository_key: &str) -> RepositoryAdmissionState {
        if self.closing {
            return RepositoryAdmissionState::Closing;
        }
        if let Some(state) = self.admissions.get(repository_key) {
            if !matches!(state, RepositoryAdmissionState::Open) {
                return state.clone();
            }
        }
        let pending = self.pending_ids(repository_key);
        if pending.is_empty() {
            RepositoryAdmissionState::Open
        } else {
            RepositoryAdmissionState::BlockedByUnconfirmed {
                pending_operation_ids: pending,
            }
        }
    }

    fn refresh_projection(&mut self, entries: Vec<RecoveryJournalEntry>) {
        self.rebuild_unresolved(entries);
        if self.closing {
            for state in self.admissions.values_mut() {
                *state = RepositoryAdmissionState::Closing;
            }
            return;
        }
        let mut repositories: Vec<String> = self.admissions.keys().cloned().collect();
        repositories.extend(self.unresolved.keys().cloned());
        repositories.sort();
        repositories.dedup();
        for repository in repositories {
            let pending = self.pending_ids(&repository);
            let next = match self.admissions.get(&repository).cloned() {
                // A live pre-journal reservation remains active only while the
                // authoritative journal has no unresolved entry for it.
                Some(RepositoryAdmissionState::Starting { .. }) if pending.is_empty() => {
                    self.admissions.get(&repository).cloned()
                }
                Some(RepositoryAdmissionState::Closing) => Some(RepositoryAdmissionState::Closing),
                _ if pending.is_empty() => None,
                _ => Some(RepositoryAdmissionState::BlockedByUnconfirmed {
                    pending_operation_ids: pending,
                }),
            };
            match next {
                Some(state) => {
                    self.admissions.insert(repository, state);
                }
                None => {
                    self.admissions.remove(&repository);
                }
            }
        }
    }

    fn mark_active_uncertain(&mut self, reason: &str) {
        if self.closing {
            return;
        }
        let repositories: Vec<String> = self.admissions.keys().cloned().collect();
        for repository in repositories {
            let operation_id = match self.admissions.get(&repository) {
                Some(RepositoryAdmissionState::Starting { operation_id, .. }) => {
                    Some(operation_id.clone())
                }
                Some(RepositoryAdmissionState::Recovering { operation_ids }) => {
                    operation_ids.first().cloned()
                }
                _ => None,
            };
            if let Some(operation_id) = operation_id {
                self.admissions.insert(
                    repository,
                    RepositoryAdmissionState::UncertainAdmission {
                        operation_id,
                        reason: reason.to_owned(),
                    },
                );
            }
        }
    }
}

/// Admission/recovery projection synchronized with the durable journal. All
/// state transitions happen under a short synchronous mutex; no database await
/// is ever performed while that mutex is held.
#[derive(Clone)]
pub struct RecoveryService {
    inner: Arc<Mutex<RecoveryState>>,
    journal: Option<Arc<dyn RecoveryJournalStore>>,
    prepare_timeout: Duration,
}

impl fmt::Debug for RecoveryService {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RecoveryService")
            .field("journal_attached", &self.journal.is_some())
            .field("prepare_timeout", &self.prepare_timeout)
            .finish_non_exhaustive()
    }
}

impl RecoveryService {
    pub fn from_entries(entries: Vec<RecoveryJournalEntry>) -> Self {
        Self::build(None, entries, DEFAULT_PREPARE_TIMEOUT)
    }

    pub(crate) fn with_journal(
        journal: Arc<dyn RecoveryJournalStore>,
        entries: Vec<RecoveryJournalEntry>,
    ) -> Self {
        Self::build(Some(journal), entries, DEFAULT_PREPARE_TIMEOUT)
    }

    #[cfg(test)]
    pub(crate) fn with_prepare_timeout(
        journal: Option<Arc<dyn RecoveryJournalStore>>,
        entries: Vec<RecoveryJournalEntry>,
        prepare_timeout: Duration,
    ) -> Self {
        Self::build(journal, entries, prepare_timeout)
    }

    fn build(
        journal: Option<Arc<dyn RecoveryJournalStore>>,
        entries: Vec<RecoveryJournalEntry>,
        prepare_timeout: Duration,
    ) -> Self {
        let mut state = RecoveryState::default();
        state.rebuild_unresolved(entries);
        Self {
            inner: Arc::new(Mutex::new(state)),
            journal,
            prepare_timeout,
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, RecoveryState> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn unresolved_count(&self) -> usize {
        self.lock_state().unresolved.values().map(Vec::len).sum()
    }

    pub fn entries_for_repository(&self, repository_key: &str) -> Vec<RecoveryJournalEntry> {
        self.lock_state()
            .unresolved
            .get(repository_key)
            .cloned()
            .unwrap_or_default()
    }

    pub fn admission_state(&self, repository_key: &str) -> RepositoryAdmissionState {
        self.lock_state().admission_for(repository_key)
    }

    pub fn blocks_write_or_remote(&self, repository_key: &str) -> bool {
        !self
            .admission_state(repository_key)
            .allows_write_or_remote()
    }

    pub fn acknowledgement_state(&self, operation_id: &str) -> Option<AcknowledgementState> {
        self.lock_state()
            .unresolved
            .values()
            .flatten()
            .find(|entry| entry.operation_id == operation_id)
            .map(RecoveryJournalEntry::acknowledgement_state)
    }

    pub fn is_closing(&self) -> bool {
        self.lock_state().closing
    }

    /// Begins shutdown. In-flight reservations become stale and no new
    /// admission can be granted. Synchronous; safe to call without awaiting.
    pub fn begin_closing(&self) {
        let mut state = self.lock_state();
        state.closing = true;
        state.manual_recovery.clear();
        state.manual_db_started.clear();
        for admission in state.admissions.values_mut() {
            *admission = RepositoryAdmissionState::Closing;
        }
    }

    /// Replaces the in-memory admission projection with the authoritative
    /// unresolved set loaded from the durable journal. Active pre-journal
    /// reservations remain `Starting` only while no durable unresolved entry
    /// exists; `BlockedByUnconfirmed`, `Recovering` and `UncertainAdmission`
    /// reconcile to `Open` only when the durable journal proves there are no
    /// unresolved entries for that repository, otherwise they stay blocked.
    pub fn refresh_entries(&self, entries: Vec<RecoveryJournalEntry>) {
        self.lock_state().refresh_projection(entries);
    }

    /// Reloads unresolved entries from SQLite. The await happens outside the
    /// admission mutex; on timeout/unavailability active admissions transition
    /// to fail-closed `UncertainAdmission`.
    pub async fn refresh_from_journal(&self) -> Result<(), AdmissionError> {
        let journal = self
            .journal
            .clone()
            .ok_or(AdmissionError::JournalUnavailable)?;
        let result = tokio::time::timeout(self.prepare_timeout, journal.load_unresolved()).await;
        match result {
            Ok(Ok(entries)) => {
                self.refresh_entries(entries);
                Ok(())
            }
            Ok(Err(error)) => {
                self.mark_active_uncertain(&format!("journal refresh failed: {error}"));
                Err(AdmissionError::JournalFailed(error.to_string()))
            }
            Err(_) => {
                self.mark_active_uncertain("journal refresh acknowledgement timed out");
                Err(AdmissionError::JournalTimeout)
            }
        }
    }

    fn mark_active_uncertain(&self, reason: &str) {
        self.lock_state().mark_active_uncertain(reason);
    }

    /// Reconciles a blocked or uncertain repository against the authoritative
    /// durable journal before a new operation attempts reservation. This never
    /// replays a previous operation and never clears a repository that still
    /// has an unresolved journal entry.
    pub(crate) async fn reconcile_before_new_operation(
        &self,
        repository_key: &str,
    ) -> Result<(), AdmissionError> {
        match self.admission_state(repository_key) {
            RepositoryAdmissionState::BlockedByUnconfirmed { .. }
            | RepositoryAdmissionState::UncertainAdmission { .. } => {
                self.refresh_from_journal().await
            }
            _ => Ok(()),
        }
    }

    /// Atomically reserves exclusive admission for a repository operation.
    /// Fails closed if any unresolved journal entry, active reservation or
    /// uncertain admission exists for the repository.
    pub(crate) fn try_reserve(
        &self,
        repository_key: &str,
        operation_id: &str,
    ) -> Result<AdmissionReservation, AdmissionError> {
        if repository_key.is_empty() || operation_id.is_empty() {
            return Err(AdmissionError::InvalidReservation);
        }
        let token = ConfirmationToken::generate().map_err(|_| AdmissionError::RandomUnavailable)?;
        let reservation_id = token.as_hex();
        let mut state = self.lock_state();
        if state.closing {
            return Err(AdmissionError::Closing);
        }
        if state.manual_recovery.contains_key(repository_key) {
            return Err(AdmissionError::ManualRecoveryInProgress);
        }
        let current = state.admission_for(repository_key);
        if !current.is_open() {
            return Err(AdmissionError::Blocked(current));
        }
        if !state.pending_ids(repository_key).is_empty() {
            return Err(AdmissionError::Blocked(
                RepositoryAdmissionState::BlockedByUnconfirmed {
                    pending_operation_ids: state.pending_ids(repository_key),
                },
            ));
        }
        state.admissions.insert(
            repository_key.to_owned(),
            RepositoryAdmissionState::Starting {
                operation_id: operation_id.to_owned(),
                reservation_id: reservation_id.clone(),
            },
        );
        Ok(AdmissionReservation {
            repository_key: repository_key.to_owned(),
            operation_id: operation_id.to_owned(),
            reservation_id,
        })
    }

    /// Reserves repository admission for a preflight that must complete before
    /// the durable recovery journal is written. The reservation is held until
    /// either the journal prepare is attempted, or a safe pre-journal abort.
    pub(crate) fn reserve_for_preflight(
        &self,
        repository_key: &str,
        operation_id: &str,
    ) -> Result<AdmissionReservation, AdmissionError> {
        self.try_reserve(repository_key, operation_id)
    }

    pub(crate) fn try_reserve_manual_recovery(
        &self,
        repository_key: &str,
        target_operation_id: &str,
    ) -> Result<ManualRecoveryReservation, AdmissionError> {
        if repository_key.is_empty() || target_operation_id.is_empty() {
            return Err(AdmissionError::InvalidReservation);
        }
        let token = ConfirmationToken::generate().map_err(|_| AdmissionError::RandomUnavailable)?;
        let request_id = token.as_hex();
        let mut state = self.lock_state();
        if state.closing {
            return Err(AdmissionError::Closing);
        }
        if state.manual_recovery.contains_key(repository_key) {
            return Err(AdmissionError::ManualRecoveryInProgress);
        }
        match state.admission_for(repository_key) {
            RepositoryAdmissionState::BlockedByUnconfirmed {
                pending_operation_ids,
            } if pending_operation_ids
                .iter()
                .any(|operation_id| operation_id == target_operation_id) => {}
            other => return Err(AdmissionError::Blocked(other)),
        }
        let reservation = ManualRecoveryReservation {
            repository_key: repository_key.to_owned(),
            target_operation_id: target_operation_id.to_owned(),
            request_id,
        };
        state
            .manual_recovery
            .insert(repository_key.to_owned(), reservation.clone());
        Ok(reservation)
    }

    fn manual_reservation_matches(
        state: &RecoveryState,
        reservation: &ManualRecoveryReservation,
    ) -> bool {
        matches!(
            state.manual_recovery.get(&reservation.repository_key),
            Some(current) if current == reservation
        )
    }

    pub(crate) fn validate_manual_recovery_reservation(
        &self,
        reservation: &ManualRecoveryReservation,
    ) -> Result<(), AdmissionError> {
        let state = self.lock_state();
        if state.closing || !Self::manual_reservation_matches(&state, reservation) {
            return Err(AdmissionError::ManualRecoveryStale);
        }
        Ok(())
    }

    pub(crate) fn abort_manual_recovery_before_db(
        &self,
        reservation: &ManualRecoveryReservation,
    ) -> Result<(), AdmissionError> {
        let mut state = self.lock_state();
        if state.closing
            || !Self::manual_reservation_matches(&state, reservation)
            || state.manual_db_started.contains(reservation.request_id())
        {
            return Err(AdmissionError::ManualRecoveryStale);
        }
        state.manual_recovery.remove(&reservation.repository_key);
        Ok(())
    }

    pub(crate) fn mark_manual_recovery_db_started(
        &self,
        reservation: &ManualRecoveryReservation,
    ) -> Result<(), AdmissionError> {
        let mut state = self.lock_state();
        if state.closing || !Self::manual_reservation_matches(&state, reservation) {
            return Err(AdmissionError::ManualRecoveryStale);
        }
        state
            .manual_db_started
            .insert(reservation.request_id.clone());
        Ok(())
    }

    pub(crate) fn release_manual_recovery_reservation(
        &self,
        reservation: &ManualRecoveryReservation,
    ) {
        let mut state = self.lock_state();
        if Self::manual_reservation_matches(&state, reservation) {
            state.manual_recovery.remove(&reservation.repository_key);
            state.manual_db_started.remove(reservation.request_id());
        }
    }

    pub(crate) fn mark_manual_recovery_uncertain(
        &self,
        reservation: &ManualRecoveryReservation,
        reason: &str,
    ) {
        let mut state = self.lock_state();
        if state.closing || !Self::manual_reservation_matches(&state, reservation) {
            return;
        }
        state.manual_recovery.remove(&reservation.repository_key);
        state.manual_db_started.remove(reservation.request_id());
        state.admissions.insert(
            reservation.repository_key.clone(),
            RepositoryAdmissionState::UncertainAdmission {
                operation_id: reservation.request_id.clone(),
                reason: reason.to_owned(),
            },
        );
    }

    /// Performs the durable unresolved-entry check after taking the
    /// reservation and outside the admission mutex. Any unresolved entry for
    /// the repository keeps it blocked. Read failures become uncertain.
    pub(crate) async fn verify_durable_open(
        &self,
        reservation: &AdmissionReservation,
    ) -> Result<(), AdmissionError> {
        let journal = self
            .journal
            .clone()
            .ok_or(AdmissionError::JournalUnavailable)?;
        match tokio::time::timeout(self.prepare_timeout, journal.load_unresolved()).await {
            Ok(Ok(entries)) => {
                let pending_operation_ids: Vec<String> = entries
                    .iter()
                    .filter(|entry| {
                        entry.repository_key == reservation.repository_key
                            && entry.phase != RecoveryPhase::Resolved
                    })
                    .map(|entry| entry.operation_id.clone())
                    .collect();
                let has_pending = !pending_operation_ids.is_empty();
                let mut state = self.lock_state();
                if state.closing || !Self::reservation_matches(&state, reservation) {
                    return Err(AdmissionError::StaleReservation);
                }
                if has_pending {
                    let blocked = RepositoryAdmissionState::BlockedByUnconfirmed {
                        pending_operation_ids,
                    };
                    state
                        .admissions
                        .insert(reservation.repository_key.clone(), blocked.clone());
                    state.prepare_started.remove(&reservation.operation_id);
                    return Err(AdmissionError::Blocked(blocked));
                }
                Ok(())
            }
            Ok(Err(error)) => {
                self.fail_prepare_uncertain(
                    reservation,
                    format!("durable recovery check failed: {error}"),
                )?;
                Err(AdmissionError::JournalFailed(error.to_string()))
            }
            Err(_) => {
                self.fail_prepare_uncertain(
                    reservation,
                    "durable recovery check acknowledgement timed out".to_owned(),
                )?;
                Err(AdmissionError::JournalTimeout)
            }
        }
    }

    /// Marks that the journal prepare command is about to be sent. After this
    /// point the reservation can no longer be safely aborted back to Open.
    pub(crate) fn mark_prepare_started(
        &self,
        reservation: &AdmissionReservation,
    ) -> Result<(), AdmissionError> {
        let mut state = self.lock_state();
        if state.closing || !Self::reservation_matches(&state, reservation) {
            return Err(AdmissionError::StaleReservation);
        }
        state
            .prepare_started
            .insert(reservation.operation_id.clone());
        Ok(())
    }

    /// Safely releases a reservation after caller-side request construction
    /// failed but before any journal prepare command was sent to the DB Actor.
    /// Caller must not have issued any durable write for this reservation.
    pub(crate) fn abort_before_journal_prepare(
        &self,
        reservation: &AdmissionReservation,
    ) -> Result<(), AdmissionError> {
        let mut state = self.lock_state();
        if state.closing || !Self::reservation_matches(&state, reservation) {
            return Err(AdmissionError::StaleReservation);
        }
        state.prepare_started.remove(&reservation.operation_id);
        state.admissions.remove(&reservation.repository_key);
        Ok(())
    }

    /// Safely releases a reservation only when no journal command was sent.
    pub(crate) fn abort_pre_journal(
        &self,
        reservation: &AdmissionReservation,
    ) -> Result<(), AdmissionError> {
        let mut state = self.lock_state();
        if !Self::reservation_matches(&state, reservation)
            || state.prepare_started.contains(&reservation.operation_id)
        {
            return Err(AdmissionError::StaleReservation);
        }
        if matches!(
            state.admissions.get(&reservation.repository_key),
            Some(RepositoryAdmissionState::Starting { .. })
        ) {
            state.admissions.remove(&reservation.repository_key);
        }
        Ok(())
    }

    fn reservation_matches(state: &RecoveryState, reservation: &AdmissionReservation) -> bool {
        matches!(
            state.admissions.get(&reservation.repository_key),
            Some(RepositoryAdmissionState::Starting {
                operation_id,
                reservation_id,
            }) if operation_id == &reservation.operation_id
                && reservation_id == &reservation.reservation_id
        )
    }

    pub(crate) fn confirm_prepare_accepted(
        &self,
        reservation: &AdmissionReservation,
    ) -> Result<(), AdmissionError> {
        let mut state = self.lock_state();
        if state.closing || !Self::reservation_matches(&state, reservation) {
            return Err(AdmissionError::StaleReservation);
        }
        state.prepare_started.remove(&reservation.operation_id);
        state.admissions.insert(
            reservation.repository_key.clone(),
            RepositoryAdmissionState::Recovering {
                operation_ids: vec![reservation.operation_id.clone()],
            },
        );
        Ok(())
    }

    pub(crate) fn fail_prepare_uncertain(
        &self,
        reservation: &AdmissionReservation,
        reason: String,
    ) -> Result<(), AdmissionError> {
        let mut state = self.lock_state();
        if state.closing || !Self::reservation_matches(&state, reservation) {
            return Err(AdmissionError::StaleReservation);
        }
        state.prepare_started.remove(&reservation.operation_id);
        state.admissions.insert(
            reservation.repository_key.clone(),
            RepositoryAdmissionState::UncertainAdmission {
                operation_id: reservation.operation_id.clone(),
                reason,
            },
        );
        Ok(())
    }

    /// Completes the durable launch protocol for a reservation that has
    /// already completed preflight and been marked as preparing the journal.
    pub(crate) async fn launch_reserved(
        &self,
        reservation: &AdmissionReservation,
        launcher: &DurableLauncher,
        request: DurableLaunchRequest,
    ) -> Result<DurableJob, AdmissionError> {
        if request.repository_key != reservation.repository_key
            || request.operation_id != reservation.operation_id
        {
            return Err(AdmissionError::InvalidReservation);
        }
        {
            let state = self.lock_state();
            if state.closing || !Self::reservation_matches(&state, reservation) {
                return Err(AdmissionError::StaleReservation);
            }
            if !state.prepare_started.contains(&reservation.operation_id) {
                return Err(AdmissionError::StaleReservation);
            }
        }
        let journal = self
            .journal
            .clone()
            .ok_or(AdmissionError::JournalUnavailable)?;
        let prepared = match launcher.prepare_request(request) {
            Ok(prepared) => prepared,
            Err(error) => {
                let _ = self.abort_before_journal_prepare(reservation);
                return Err(AdmissionError::LaunchFailed(error.to_string()));
            }
        };
        let prepare_future = journal.prepare_entry(prepared.entry.clone());
        let outcome = tokio::time::timeout(self.prepare_timeout, prepare_future).await;
        match outcome {
            Err(_) => {
                let _ = self.fail_prepare_uncertain(
                    reservation,
                    "journal prepare acknowledgement timed out".to_owned(),
                );
                return Err(AdmissionError::JournalTimeout);
            }
            Ok(Err(error)) => {
                let message = error.to_string();
                let _ = self.fail_prepare_uncertain(
                    reservation,
                    format!("journal prepare failed: {message}"),
                );
                return Err(AdmissionError::JournalFailed(message));
            }
            Ok(Ok(())) => {}
        }
        self.confirm_prepare_accepted(reservation)?;
        match launcher.launch_prepared(prepared).await {
            Ok(job) => Ok(job),
            Err(error) => {
                let _ = self.refresh_from_journal().await;
                Err(AdmissionError::LaunchFailed(error.to_string()))
            }
        }
    }

    fn mark_repository_uncertain(&self, repository_key: &str, operation_id: &str, reason: &str) {
        let mut state = self.lock_state();
        if state.closing {
            return;
        }
        let matches_active = match state.admissions.get(repository_key) {
            Some(RepositoryAdmissionState::Starting {
                operation_id: current,
                ..
            }) => current == operation_id,
            Some(RepositoryAdmissionState::Recovering { operation_ids }) => {
                operation_ids.iter().any(|id| id == operation_id)
            }
            _ => false,
        };
        if matches_active {
            state.admissions.insert(
                repository_key.to_owned(),
                RepositoryAdmissionState::UncertainAdmission {
                    operation_id: operation_id.to_owned(),
                    reason: reason.to_owned(),
                },
            );
        }
    }

    /// Executes the H5 admission protocol: reserve under mutex, await durable
    /// journal prepare ACK outside the mutex, fail closed on timeout/lost ACK,
    /// then only enable `DurableLauncher::launch_prepared`.
    pub(crate) async fn begin_durable_launch(
        &self,
        launcher: &DurableLauncher,
        request: DurableLaunchRequest,
    ) -> Result<DurableJob, AdmissionError> {
        let journal = self
            .journal
            .clone()
            .ok_or(AdmissionError::JournalUnavailable)?;
        let prepared = launcher
            .prepare_request(request)
            .map_err(|error| AdmissionError::LaunchFailed(error.to_string()))?;
        let repository_key = prepared.entry.repository_key.clone();
        let operation_id = prepared.entry.operation_id.clone();
        let reservation = self.try_reserve(&repository_key, &operation_id)?;
        let prepare_future = journal.prepare_entry(prepared.entry.clone());
        let outcome = tokio::time::timeout(self.prepare_timeout, prepare_future).await;
        match outcome {
            Err(_) => {
                let _ = self.fail_prepare_uncertain(
                    &reservation,
                    "journal prepare acknowledgement timed out".to_owned(),
                );
                return Err(AdmissionError::JournalTimeout);
            }
            Ok(Err(error)) => {
                let message = error.to_string();
                let _ = self.fail_prepare_uncertain(
                    &reservation,
                    format!("journal prepare failed: {message}"),
                );
                return Err(AdmissionError::JournalFailed(message));
            }
            Ok(Ok(())) => {}
        }
        self.confirm_prepare_accepted(&reservation)?;
        match launcher.launch_prepared(prepared).await {
            Ok(job) => Ok(job),
            Err(error) => {
                let _ = self.refresh_from_journal().await;
                Err(AdmissionError::LaunchFailed(error.to_string()))
            }
        }
    }

    /// Completes an admitted job and reconciles the projection with SQLite.
    /// A completion timeout is an uncertain admission; the journal remains the
    /// durable source of truth and no automatic retry/replay is performed.
    pub(crate) async fn complete_admitted_job(
        &self,
        repository_key: &str,
        operation_id: &str,
        job: DurableJob,
        outcome: OperationOutcome,
        resolution: RecoveryResolution,
    ) -> Result<(), AdmissionError> {
        let completion =
            match tokio::time::timeout(self.prepare_timeout, job.complete(outcome, resolution))
                .await
            {
                Ok(result) => result,
                Err(_) => {
                    self.mark_repository_uncertain(
                        repository_key,
                        operation_id,
                        "durable completion acknowledgement timed out",
                    );
                    let _ = self.refresh_from_journal().await;
                    return Err(AdmissionError::JournalTimeout);
                }
            };
        let refresh = self.refresh_from_journal().await;
        match completion {
            Ok(()) => refresh,
            Err(error) => {
                self.mark_repository_uncertain(
                    repository_key,
                    operation_id,
                    "durable completion failed; recovery verification required",
                );
                let _ = refresh;
                Err(AdmissionError::LaunchFailed(error.to_string()))
            }
        }
    }
}

/// Kept as an application-layer alias for existing call sites.
pub type RecoveryCoordinator = RecoveryService;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalInspectionTarget {
    pub job_name: String,
    pub pid: u32,
    pub created_at: String,
    pub session_id: u32,
}

pub trait LocalJobInspector: Send + Sync {
    fn inspect_owned_job(
        &self,
        target: &LocalInspectionTarget,
        timeout: Duration,
    ) -> Result<ProcessConfirmation, String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartupInspectionLimits {
    pub max_entries: usize,
    pub per_entry_timeout: Duration,
    pub total_timeout: Duration,
}

impl Default for StartupInspectionLimits {
    fn default() -> Self {
        Self {
            max_entries: STARTUP_INSPECTION_MAX_ENTRIES,
            per_entry_timeout: STARTUP_INSPECTION_PER_ENTRY_TIMEOUT,
            total_timeout: STARTUP_INSPECTION_TOTAL_TIMEOUT,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StartupInspectionReport {
    /// Entries that entered a bounded local inspection/assessment branch.
    pub considered: usize,
    /// Trusted process confirmations newly persisted during this startup pass.
    pub confirmed: usize,
    /// Entries ineligible for local inspection or outside the inspection budget.
    pub skipped: usize,
    /// Eligible local process inspections that returned invalid/unconfirmed evidence.
    pub failed: usize,
    /// Launch-failure entries assessed and intentionally left blocked pending
    /// separate recovery verification evidence (never auto-resolved).
    pub launch_failures_blocked: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryStartupError {
    PersistenceFailed(String),
    PersistenceTimeout,
}

impl fmt::Display for RecoveryStartupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PersistenceFailed(message) => {
                write!(
                    formatter,
                    "failed to persist startup confirmation: {message}"
                )
            }
            Self::PersistenceTimeout => {
                formatter.write_str("startup confirmation persistence timed out")
            }
        }
    }
}

impl std::error::Error for RecoveryStartupError {}

fn has_launch_failure_requirement(entry: &RecoveryJournalEntry) -> bool {
    entry
        .recovery_requirements
        .iter()
        .any(|requirement| requirement.code == LAUNCH_FAILURE_VERIFICATION_REQUIRED)
}

fn is_launch_failure_assessment_candidate(entry: &RecoveryJournalEntry) -> bool {
    has_launch_failure_requirement(entry)
        && entry.phase == RecoveryPhase::OutcomeRecorded
        && entry.process_state == ProcessState::NotCreated
}

fn validate_not_created_launch_failure(entry: &RecoveryJournalEntry) -> Result<(), &'static str> {
    if entry.recovery_state != JournalRecoveryState::Blocked {
        return Err("launch-failure entry is not in blocked recovery state");
    }
    if !matches!(
        entry.outcome,
        Some(OperationOutcome::Failed | OperationOutcome::Unconfirmed)
    ) {
        return Err("launch-failure outcome is not a failed/unconfirmed terminal outcome");
    }
    if entry.process_confirmed_at.is_none() {
        return Err("launch-failure process confirmation timestamp is missing");
    }
    let confirmation = entry
        .process_confirmation
        .as_ref()
        .ok_or("launch-failure entry lacks a trusted process confirmation")?;
    confirmation
        .validate()
        .map_err(|_| "stored launch-failure process confirmation is invalid")?;
    if confirmation.state() != ConfirmedProcessState::NotCreated
        || confirmation.method() != ConfirmationMethod::NoProcessCreated
        || !confirmation.is_confirmed_terminal_or_not_created()
    {
        return Err("launch-failure process confirmation does not prove not-created");
    }
    if entry.process_pid.is_some()
        || entry.process_created_at.is_some()
        || entry.session_id.is_some()
    {
        return Err("not-created launch-failure entry contains process identity fields");
    }
    if let Some(job_name) = confirmation.job_name() {
        if job_name != entry.job_name {
            return Err("not-created confirmation job name does not match journal entry");
        }
    }
    Ok(())
}

fn local_job_inspection_target(entry: &RecoveryJournalEntry) -> Option<LocalInspectionTarget> {
    if entry.process_confirmation.is_some()
        || !matches!(
            entry.phase,
            RecoveryPhase::ProcessAssigned
                | RecoveryPhase::ResumeAuthorized
                | RecoveryPhase::OutcomeRecorded
        )
        || !matches!(
            entry.process_state,
            ProcessState::SuspendedInJob
                | ProcessState::Running
                | ProcessState::TerminateRequested
                | ProcessState::Unknown
        )
    {
        return None;
    }
    let pid = entry.process_pid.filter(|pid| *pid > 0)?;
    let created_at = entry
        .process_created_at
        .as_ref()
        .filter(|created| !created.is_empty())?
        .clone();
    let session_id = entry.session_id?;
    Some(LocalInspectionTarget {
        job_name: entry.job_name.clone(),
        pid,
        created_at,
        session_id,
    })
}

/// Bounded local inspection performed at startup after journal blocks are
/// restored. Existing trusted launch-failure confirmations are validated and
/// explicitly left blocked because H4 forbids auto-resolving launch failures.
/// Only missing process confirmations with a recoverable local job/process
/// identity are inspected and persisted; no process is terminated, no remote
/// verification is attempted and no entry is auto-resolved.
pub async fn run_startup_local_inspection(
    journal: Arc<dyn RecoveryJournalStore>,
    entries: &[RecoveryJournalEntry],
    inspector: &dyn LocalJobInspector,
    limits: StartupInspectionLimits,
) -> Result<StartupInspectionReport, RecoveryStartupError> {
    let started = Instant::now();
    let mut report = StartupInspectionReport::default();
    for entry in entries {
        if entry.phase == RecoveryPhase::Resolved {
            continue;
        }
        if is_launch_failure_assessment_candidate(entry) {
            if report.considered >= limits.max_entries || started.elapsed() >= limits.total_timeout
            {
                report.skipped += 1;
                continue;
            }
            report.considered += 1;
            report.launch_failures_blocked += 1;
            match validate_not_created_launch_failure(entry) {
                Ok(()) => {
                    tracing::warn!(
                        component = "app",
                        operation = "startup.recovery",
                        kind = entry.kind.as_str(),
                        phase = entry.phase.as_str(),
                        process_state = entry.process_state.as_str(),
                        requirement = LAUNCH_FAILURE_VERIFICATION_REQUIRED,
                        "launch-failure entry has a trusted not-created confirmation; repository remains blocked pending separate recovery verification evidence"
                    );
                }
                Err(reason) => {
                    report.failed += 1;
                    tracing::error!(
                        component = "app",
                        operation = "startup.recovery",
                        kind = entry.kind.as_str(),
                        phase = entry.phase.as_str(),
                        process_state = entry.process_state.as_str(),
                        reason,
                        "launch-failure entry evidence is insufficient; repository remains blocked"
                    );
                }
            }
            continue;
        }
        let Some(target) = local_job_inspection_target(entry) else {
            report.skipped += 1;
            continue;
        };
        if report.considered >= limits.max_entries || started.elapsed() >= limits.total_timeout {
            report.skipped += 1;
            continue;
        }
        let remaining = limits.total_timeout.saturating_sub(started.elapsed());
        let timeout = limits.per_entry_timeout.min(remaining);
        if timeout.is_zero() {
            report.skipped += 1;
            continue;
        }
        report.considered += 1;
        match inspector.inspect_owned_job(&target, timeout) {
            Ok(confirmation) => {
                if confirmation.validate().is_err()
                    || !confirmation.is_confirmed_terminal_or_not_created()
                {
                    report.failed += 1;
                    continue;
                }
                let persist =
                    journal.confirm_process_state(entry.operation_id.clone(), confirmation);
                match tokio::time::timeout(STARTUP_PERSIST_TIMEOUT, persist).await {
                    Ok(Ok(())) => {
                        report.confirmed += 1;
                        if has_launch_failure_requirement(entry) {
                            report.launch_failures_blocked += 1;
                        }
                    }
                    Ok(Err(error)) => {
                        return Err(RecoveryStartupError::PersistenceFailed(error.to_string()));
                    }
                    Err(_) => return Err(RecoveryStartupError::PersistenceTimeout),
                }
            }
            Err(_) => {
                report.failed += 1;
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::recovery::{
        AcknowledgementState, ConfirmationMethod, ConfirmedProcessState, NewRecoveryEntry,
        OperationOutcome, OperationRecoveryKind, ProcessState, RecoveryBaseline, RecoveryPayload,
        RecoveryState as DomainRecoveryState,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Notify;

    fn entry(id: &str, repo: &str, outcome: Option<OperationOutcome>) -> RecoveryJournalEntry {
        RecoveryJournalEntry {
            operation_id: id.to_owned(),
            repository_key: repo.to_owned(),
            kind: OperationRecoveryKind::Push,
            phase: RecoveryPhase::ResumeAuthorized,
            job_name: format!("EasyGitJob-{id}"),
            process_pid: Some(10),
            process_created_at: Some("1".to_owned()),
            process_state: ProcessState::Running,
            process_confirmed_at: None,
            process_confirmation: None,
            session_id: Some(1),
            resume_authorized_at: Some(1),
            recovery_state: DomainRecoveryState::Required,
            recovery_verified_at: None,
            recovery_classification: None,
            recovery_requirements: Vec::new(),
            recovery_verification: None,
            baseline: RecoveryBaseline::default(),
            payload: RecoveryPayload::default(),
            outcome,
            acknowledged_at: None,
            created_at: 1,
            updated_at: 1,
            resolved_at: None,
        }
    }

    fn confirmation() -> ProcessConfirmation {
        ProcessConfirmation::confirmed_for_tests(
            ConfirmedProcessState::TerminatedConfirmed,
            Some("EasyGitJob-1".to_owned()),
            Some(10),
            Some("1".to_owned()),
            Some(1),
            Some(0),
            ConfirmationMethod::JobActiveProcessesZero,
            Vec::new(),
            100,
        )
        .expect("confirmation")
    }

    fn not_created_confirmation(job_name: Option<&str>) -> ProcessConfirmation {
        ProcessConfirmation::confirmed_for_tests(
            ConfirmedProcessState::NotCreated,
            job_name.map(str::to_owned),
            None,
            None,
            None,
            None,
            ConfirmationMethod::NoProcessCreated,
            Vec::new(),
            100,
        )
        .expect("not-created confirmation")
    }

    fn launch_failure_entry(id: &str, repo: &str) -> RecoveryJournalEntry {
        let mut value = entry(id, repo, Some(OperationOutcome::Failed));
        value.kind = OperationRecoveryKind::Stage;
        value.phase = RecoveryPhase::OutcomeRecorded;
        value.process_pid = None;
        value.process_created_at = None;
        value.process_state = ProcessState::NotCreated;
        value.process_confirmed_at = Some(100);
        value.process_confirmation = Some(not_created_confirmation(None));
        value.session_id = None;
        value.resume_authorized_at = None;
        value.recovery_state = DomainRecoveryState::Blocked;
        value.recovery_requirements = vec![RecoveryRequirement::new(
            LAUNCH_FAILURE_VERIFICATION_REQUIRED,
            "Launch failed; recovery verification is required before resolution",
        )];
        value
    }

    #[test]
    fn unresolved_entries_block_only_their_repository() {
        let service = RecoveryService::from_entries(vec![entry("1", "repo-a", None)]);
        assert!(service.blocks_write_or_remote("repo-a"));
        assert!(!service.blocks_write_or_remote("repo-b"));
        assert!(matches!(
            service.admission_state("repo-a"),
            RepositoryAdmissionState::BlockedByUnconfirmed { pending_operation_ids }
                if pending_operation_ids == vec!["1".to_owned()]
        ));
        assert_eq!(service.unresolved_count(), 1);
    }

    #[test]
    fn acknowledgement_does_not_clear_repository_block() {
        let mut acknowledged = entry("1", "repo-a", Some(OperationOutcome::Unconfirmed));
        acknowledged.acknowledged_at = Some(123);
        let service = RecoveryService::from_entries(vec![acknowledged]);
        assert_eq!(
            service.acknowledgement_state("1"),
            Some(AcknowledgementState::Acknowledged)
        );
        assert!(service.blocks_write_or_remote("repo-a"));
    }

    #[test]
    fn resolved_entries_are_not_restored_as_blocks() {
        let mut resolved_entry = entry("1", "repo-a", Some(OperationOutcome::Failed));
        resolved_entry.phase = RecoveryPhase::Resolved;
        resolved_entry.resolved_at = Some(2);
        let service = RecoveryService::from_entries(vec![resolved_entry]);
        assert!(!service.blocks_write_or_remote("repo-a"));
    }

    #[test]
    fn multiple_unconfirmed_operations_keep_repository_blocked() {
        let service = RecoveryService::from_entries(vec![
            entry("1", "repo-a", Some(OperationOutcome::Unconfirmed)),
            entry("2", "repo-a", Some(OperationOutcome::Unconfirmed)),
        ]);
        assert_eq!(service.unresolved_count(), 2);
        assert!(matches!(
            service.admission_state("repo-a"),
            RepositoryAdmissionState::BlockedByUnconfirmed { pending_operation_ids }
                if pending_operation_ids == vec!["1".to_owned(), "2".to_owned()]
        ));
    }

    #[tokio::test]
    async fn uncertain_admission_reconciles_only_from_durable_journal_and_releases_next_write() {
        let journal = StubJournal::default();
        let port: Arc<dyn RecoveryJournalStore> = Arc::new(journal.clone());
        let service = RecoveryService::with_journal(port, Vec::new());
        let reservation = service.try_reserve("repo-a", "op-1").expect("reserve");
        service
            .confirm_prepare_accepted(&reservation)
            .expect("prepare ack");
        service.mark_repository_uncertain("repo-a", "op-1", "lost resolution ack");
        assert!(matches!(
            service.admission_state("repo-a"),
            RepositoryAdmissionState::UncertainAdmission { .. }
        ));
        service
            .refresh_from_journal()
            .await
            .expect("authoritative empty journal");
        assert!(service.admission_state("repo-a").is_open());
        assert!(service.try_reserve("repo-a", "op-2").is_ok());

        let blocked_service = RecoveryService::with_journal(Arc::new(journal.clone()), Vec::new());
        let reservation = blocked_service
            .try_reserve("repo-a", "op-3")
            .expect("reserve blocked candidate");
        blocked_service
            .confirm_prepare_accepted(&reservation)
            .expect("ack");
        blocked_service.mark_repository_uncertain("repo-a", "op-3", "timeout");
        journal.state.lock().expect("lock").refresh_entries = vec![entry(
            "pending",
            "repo-a",
            Some(OperationOutcome::Unconfirmed),
        )];
        blocked_service
            .refresh_from_journal()
            .await
            .expect("load pending");
        assert!(matches!(
            blocked_service.admission_state("repo-a"),
            RepositoryAdmissionState::BlockedByUnconfirmed { pending_operation_ids }
                if pending_operation_ids == vec!["pending".to_owned()]
        ));
        assert!(matches!(
            blocked_service.try_reserve("repo-a", "op-4"),
            Err(AdmissionError::Blocked(
                RepositoryAdmissionState::BlockedByUnconfirmed { .. }
            ))
        ));

        journal.state.lock().expect("lock").refresh_entries.clear();
        blocked_service
            .refresh_from_journal()
            .await
            .expect("load resolved empty");
        assert!(blocked_service.admission_state("repo-a").is_open());
        assert!(blocked_service.try_reserve("repo-a", "op-5").is_ok());
    }

    #[tokio::test]
    async fn blocked_projection_reconciles_only_from_authoritative_journal() {
        let journal = StubJournal::default();
        journal.state.lock().expect("lock").refresh_entries = vec![entry(
            "pending",
            "repo-a",
            Some(OperationOutcome::Unconfirmed),
        )];
        let service = RecoveryService::with_journal(Arc::new(journal.clone()), Vec::new());
        service
            .refresh_from_journal()
            .await
            .expect("load pending projection");
        assert!(matches!(
            service.admission_state("repo-a"),
            RepositoryAdmissionState::BlockedByUnconfirmed { pending_operation_ids }
                if pending_operation_ids == vec!["pending".to_owned()]
        ));

        // A pending durable entry still keeps the projection blocked even if
        // another refresh is requested while it remains unresolved.
        service
            .refresh_from_journal()
            .await
            .expect("refresh pending projection");
        assert!(matches!(
            service.admission_state("repo-a"),
            RepositoryAdmissionState::BlockedByUnconfirmed { .. }
        ));

        // Only the authoritative journal proving no unresolved entries may
        // clear a stale blocked projection for the next reservation.
        journal.state.lock().expect("lock").refresh_entries.clear();
        service
            .refresh_from_journal()
            .await
            .expect("load empty journal");
        assert!(service.admission_state("repo-a").is_open());
        let reservation = service
            .try_reserve("repo-a", "op-next")
            .expect("reserve after authoritative refresh");
        assert!(matches!(
            service.admission_state("repo-a"),
            RepositoryAdmissionState::Starting { .. }
        ));
        service
            .abort_pre_journal(&reservation)
            .expect("abort before journal");
        assert!(service.admission_state("repo-a").is_open());
    }

    #[tokio::test]
    async fn request_preparation_failure_can_abort_only_before_journal_prepare() {
        let journal = StubJournal::default();
        let service = RecoveryService::with_journal(Arc::new(journal), Vec::new());
        let reservation = service.try_reserve("repo-a", "op-1").expect("reserve");
        service
            .mark_prepare_started(&reservation)
            .expect("mark preparing");
        assert!(matches!(
            service.abort_pre_journal(&reservation),
            Err(AdmissionError::StaleReservation)
        ));
        assert!(matches!(
            service.admission_state("repo-a"),
            RepositoryAdmissionState::Starting { .. }
        ));
        service
            .abort_before_journal_prepare(&reservation)
            .expect("prepare_request failure had no journal write");
        assert!(service.admission_state("repo-a").is_open());
        assert!(service.try_reserve("repo-a", "op-2").is_ok());
    }

    #[tokio::test]
    async fn starting_reservation_survives_empty_refresh_but_blocks_on_durable_unresolved() {
        let journal = StubJournal::default();
        let port: Arc<dyn RecoveryJournalStore> = Arc::new(journal.clone());
        let service = RecoveryService::with_journal(port, Vec::new());
        let reservation = service.try_reserve("repo-a", "op-1").expect("reserve");
        service.refresh_from_journal().await.expect("empty refresh");
        assert!(matches!(
            service.admission_state("repo-a"),
            RepositoryAdmissionState::Starting { .. }
        ));
        assert!(matches!(
            service.try_reserve("repo-a", "op-2"),
            Err(AdmissionError::Blocked(
                RepositoryAdmissionState::Starting { .. }
            ))
        ));
        journal.state.lock().expect("lock").refresh_entries = vec![entry(
            "pending",
            "repo-a",
            Some(OperationOutcome::Unconfirmed),
        )];
        service
            .refresh_from_journal()
            .await
            .expect("pending refresh");
        assert!(matches!(
            service.admission_state("repo-a"),
            RepositoryAdmissionState::BlockedByUnconfirmed { pending_operation_ids }
                if pending_operation_ids == vec!["pending".to_owned()]
        ));
        assert!(matches!(
            service.abort_pre_journal(&reservation),
            Err(AdmissionError::StaleReservation)
        ));
    }

    #[test]
    fn new_entry_validation_is_preserved() {
        let entry = NewRecoveryEntry {
            operation_id: "1".to_owned(),
            repository_key: "repo".to_owned(),
            kind: OperationRecoveryKind::Stage,
            job_name: "EasyGitJob-1".to_owned(),
            baseline: RecoveryBaseline::default(),
            payload: RecoveryPayload::default(),
        };
        assert!(entry.validate().is_ok());
    }

    #[derive(Default)]
    struct StubJournalState {
        confirmations: Vec<(String, ProcessConfirmation)>,
        prepare_fail: bool,
        prepare_started: Option<Arc<Notify>>,
        prepare_release: Option<Arc<Notify>>,
        prepare_forever: bool,
        refresh_entries: Vec<RecoveryJournalEntry>,
    }

    #[derive(Clone, Default)]
    struct StubJournal {
        state: Arc<Mutex<StubJournalState>>,
    }

    impl RecoveryJournalStore for StubJournal {
        fn prepare_entry<'a>(
            &'a self,
            _entry: NewRecoveryEntry,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            let state = Arc::clone(&self.state);
            Box::pin(async move {
                let (started, release, forever, fail) = {
                    let state = state.lock().expect("lock");
                    (
                        state.prepare_started.clone(),
                        state.prepare_release.clone(),
                        state.prepare_forever,
                        state.prepare_fail,
                    )
                };
                if let Some(started) = started {
                    started.notify_one();
                }
                if forever {
                    std::future::pending::<()>().await;
                }
                if let Some(release) = release {
                    release.notified().await;
                }
                if fail {
                    Err(RecoveryStoreError::OperationFailed("denied".to_owned()))
                } else {
                    Ok(())
                }
            })
        }

        fn mark_process_assigned<'a>(
            &'a self,
            _operation_id: String,
            _pid: u32,
            _created_at: Option<String>,
            _session_id: Option<u32>,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            Box::pin(async { Ok(()) })
        }

        fn mark_resume_authorized<'a>(
            &'a self,
            _operation_id: String,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            Box::pin(async { Ok(()) })
        }

        fn record_terminal_outcome<'a>(
            &'a self,
            _operation_id: String,
            _outcome: OperationOutcome,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            Box::pin(async { Ok(()) })
        }

        fn confirm_process_state<'a>(
            &'a self,
            operation_id: String,
            confirmation: ProcessConfirmation,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            let state = Arc::clone(&self.state);
            Box::pin(async move {
                state
                    .lock()
                    .expect("lock")
                    .confirmations
                    .push((operation_id, confirmation));
                Ok(())
            })
        }

        fn block_recovery_entry<'a>(
            &'a self,
            _operation_id: String,
            _requirements: Vec<RecoveryRequirement>,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            Box::pin(async { Ok(()) })
        }

        fn verify_and_resolve_recovery_entry<'a>(
            &'a self,
            _operation_id: String,
            _resolution: RecoveryResolution,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            Box::pin(async { Ok(()) })
        }

        fn verify_and_resolve_manual_launch_failure_recovery_entry<'a>(
            &'a self,
            _operation_id: String,
            _resolution: RecoveryResolution,
        ) -> BoxFuture<'a, Result<(), RecoveryStoreError>> {
            Box::pin(async { Ok(()) })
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
            let state = Arc::clone(&self.state);
            Box::pin(async move { Ok(state.lock().expect("lock").refresh_entries.clone()) })
        }

        fn load_entry<'a>(
            &'a self,
            operation_id: String,
        ) -> BoxFuture<'a, Result<Option<RecoveryJournalEntry>, RecoveryStoreError>> {
            let state = Arc::clone(&self.state);
            Box::pin(async move {
                Ok(state
                    .lock()
                    .expect("lock")
                    .refresh_entries
                    .iter()
                    .find(|entry| entry.operation_id == operation_id)
                    .cloned())
            })
        }
    }

    fn test_spec() -> crate::application::git_process::GitProcessSpec {
        crate::application::git_process::GitProcessSpec::new(
            crate::application::git_process::GitExecutable::new(
                std::env::current_exe().expect("current exe"),
            )
            .expect("executable"),
            Vec::new(),
            std::env::temp_dir(),
            crate::application::git_process::GitExecutionProfile::LocalWrite,
            None,
        )
        .expect("spec")
    }

    fn test_request(op: &str, repo: &str) -> DurableLaunchRequest {
        DurableLaunchRequest {
            operation_id: op.to_owned(),
            repository_key: repo.to_owned(),
            kind: OperationRecoveryKind::Commit,
            baseline: RecoveryBaseline::default(),
            payload: RecoveryPayload::default(),
            process: test_spec(),
        }
    }

    struct NeverLauncher {
        calls: Arc<AtomicUsize>,
    }

    impl crate::application::durable_launch::JobProcessLauncher for NeverLauncher {
        fn launch_suspended(
            &self,
            _job_name: String,
            _spec: crate::application::git_process::GitProcessSpec,
        ) -> Result<
            Box<dyn crate::application::durable_launch::SuspendedProcessControl>,
            crate::application::durable_launch::ProcessLaunchFailure,
        > {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err(crate::application::durable_launch::ProcessLaunchFailure {
                message: "must not launch".to_owned(),
                process_state: ProcessState::NotCreated,
                cleanup_errors: Vec::new(),
                confirmation: None,
            })
        }
    }

    #[tokio::test]
    async fn admission_reservation_is_exclusive_and_marks_recovering_after_ack() {
        let service = RecoveryService::from_entries(Vec::new());
        let reservation = service.try_reserve("repo-a", "op-1").expect("reserve");
        assert_eq!(reservation.repository_key(), "repo-a");
        assert_eq!(reservation.operation_id(), "op-1");
        assert_eq!(reservation.reservation_id().len(), 64);
        assert!(matches!(
            service.admission_state("repo-a"),
            RepositoryAdmissionState::Starting { operation_id, .. } if operation_id == "op-1"
        ));
        assert!(matches!(
            service.try_reserve("repo-a", "op-2"),
            Err(AdmissionError::Blocked(
                RepositoryAdmissionState::Starting { .. }
            ))
        ));
        service.confirm_prepare_accepted(&reservation).expect("ack");
        assert!(matches!(
            service.admission_state("repo-a"),
            RepositoryAdmissionState::Recovering { operation_ids } if operation_ids == vec!["op-1".to_owned()]
        ));
        assert_eq!(
            service.confirm_prepare_accepted(&reservation),
            Err(AdmissionError::StaleReservation)
        );
        service.refresh_entries(Vec::new());
        assert!(service.admission_state("repo-a").is_open());
    }

    #[test]
    fn stale_reservation_and_closing_are_fail_closed() {
        let service = RecoveryService::from_entries(Vec::new());
        let stale = service.try_reserve("repo-a", "op-1").expect("reserve");
        service.begin_closing();
        assert_eq!(
            service.admission_state("repo-a"),
            RepositoryAdmissionState::Closing
        );
        assert_eq!(
            service.confirm_prepare_accepted(&stale),
            Err(AdmissionError::StaleReservation)
        );
        assert!(matches!(
            service.try_reserve("repo-a", "op-2"),
            Err(AdmissionError::Closing)
        ));
        service.refresh_entries(Vec::new());
        assert_eq!(
            service.admission_state("repo-a"),
            RepositoryAdmissionState::Closing
        );
    }

    #[tokio::test]
    async fn prepare_await_does_not_hold_mutex_and_timeout_becomes_uncertain() {
        let journal = StubJournal::default();
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        {
            let mut state = journal.state.lock().expect("lock");
            state.prepare_fail = true;
            state.prepare_started = Some(Arc::clone(&started));
            state.prepare_release = Some(Arc::clone(&release));
        }
        let journal_port: Arc<dyn RecoveryJournalStore> = Arc::new(journal);
        let service = RecoveryService::with_prepare_timeout(
            Some(Arc::clone(&journal_port)),
            Vec::new(),
            Duration::from_millis(500),
        );
        let calls = Arc::new(AtomicUsize::new(0));
        let launcher = DurableLauncher::new(
            journal_port,
            Arc::new(NeverLauncher {
                calls: Arc::clone(&calls),
            }),
        );
        let task_service = service.clone();
        let task = tokio::spawn(async move {
            task_service
                .begin_durable_launch(&launcher, test_request("op-1", "repo-a"))
                .await
        });
        started.notified().await;
        let observed = tokio::time::timeout(
            Duration::from_millis(200),
            tokio::task::spawn_blocking({
                let service = service.clone();
                move || service.admission_state("repo-a")
            }),
        )
        .await
        .expect("admission mutex must not be held across journal await")
        .expect("join");
        assert!(matches!(
            observed,
            RepositoryAdmissionState::Starting { .. }
        ));
        release.notify_one();
        let result = task.await.expect("task");
        assert!(matches!(
            result,
            Err(AdmissionError::LaunchFailed(_)) | Err(AdmissionError::JournalFailed(_))
        ));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(matches!(
            service.admission_state("repo-a"),
            RepositoryAdmissionState::UncertainAdmission { .. }
        ));
        assert!(matches!(
            service.try_reserve("repo-a", "op-2"),
            Err(AdmissionError::Blocked(
                RepositoryAdmissionState::UncertainAdmission { .. }
            ))
        ));

        let timeout_journal = StubJournal::default();
        timeout_journal.state.lock().expect("lock").prepare_forever = true;
        let timeout_port: Arc<dyn RecoveryJournalStore> = Arc::new(timeout_journal);
        let timeout_service = RecoveryService::with_prepare_timeout(
            Some(Arc::clone(&timeout_port)),
            Vec::new(),
            Duration::from_millis(25),
        );
        let timeout_launcher = DurableLauncher::new(
            timeout_port,
            Arc::new(NeverLauncher {
                calls: Arc::clone(&calls),
            }),
        );
        assert_eq!(
            timeout_service
                .begin_durable_launch(&timeout_launcher, test_request("op-1", "repo-a"))
                .await
                .err(),
            Some(AdmissionError::JournalTimeout)
        );
        assert!(matches!(
            timeout_service.admission_state("repo-a"),
            RepositoryAdmissionState::UncertainAdmission { .. }
        ));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    struct FakeInspector {
        calls: Arc<AtomicUsize>,
        confirmation: ProcessConfirmation,
    }

    impl LocalJobInspector for FakeInspector {
        fn inspect_owned_job(
            &self,
            _target: &LocalInspectionTarget,
            _timeout: Duration,
        ) -> Result<ProcessConfirmation, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.confirmation.clone())
        }
    }

    #[tokio::test]
    async fn startup_inspection_persists_confirmations_within_bounds_and_never_resolves() {
        let journal = StubJournal::default();
        let port: Arc<dyn RecoveryJournalStore> = Arc::new(journal.clone());
        let mut first = entry("1", "repo-a", Some(OperationOutcome::Unconfirmed));
        first.phase = RecoveryPhase::OutcomeRecorded;
        let mut second = entry("2", "repo-b", Some(OperationOutcome::Unconfirmed));
        second.phase = RecoveryPhase::OutcomeRecorded;
        let mut no_identity = entry("3", "repo-c", Some(OperationOutcome::Unconfirmed));
        no_identity.process_pid = None;
        let calls = Arc::new(AtomicUsize::new(0));
        let inspector = FakeInspector {
            calls: Arc::clone(&calls),
            confirmation: confirmation(),
        };
        let report = run_startup_local_inspection(
            port,
            &[first, second, no_identity],
            &inspector,
            StartupInspectionLimits {
                max_entries: 1,
                per_entry_timeout: Duration::from_millis(100),
                total_timeout: Duration::from_secs(1),
            },
        )
        .await
        .expect("inspection");
        assert_eq!(report.considered, 1);
        assert_eq!(report.confirmed, 1);
        assert_eq!(report.skipped, 2);
        assert_eq!(report.failed, 0);
        assert_eq!(report.launch_failures_blocked, 0);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(journal.state.lock().expect("lock").confirmations.len(), 1);
        assert_eq!(journal.state.lock().expect("lock").confirmations[0].0, "1");
    }

    #[tokio::test]
    async fn startup_inspection_assesses_confirmed_launch_failure_and_keeps_it_blocked() {
        let journal = StubJournal::default();
        let port: Arc<dyn RecoveryJournalStore> = Arc::new(journal.clone());
        let calls = Arc::new(AtomicUsize::new(0));
        let inspector = FakeInspector {
            calls: Arc::clone(&calls),
            confirmation: confirmation(),
        };
        let launch_failure = launch_failure_entry("old", "repo-a");
        let report = run_startup_local_inspection(
            port,
            &[launch_failure],
            &inspector,
            StartupInspectionLimits::default(),
        )
        .await
        .expect("inspection");
        assert_eq!(report.considered, 1);
        assert_eq!(report.confirmed, 0);
        assert_eq!(report.skipped, 0);
        assert_eq!(report.failed, 0);
        assert_eq!(report.launch_failures_blocked, 1);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(journal.state.lock().expect("lock").confirmations.is_empty());
    }

    #[tokio::test]
    async fn startup_inspection_fails_closed_for_insufficient_launch_failure_evidence() {
        let journal = StubJournal::default();
        let port: Arc<dyn RecoveryJournalStore> = Arc::new(journal.clone());
        let calls = Arc::new(AtomicUsize::new(0));
        let inspector = FakeInspector {
            calls: Arc::clone(&calls),
            confirmation: confirmation(),
        };
        let mut missing_confirmation = launch_failure_entry("missing", "repo-a");
        missing_confirmation.process_confirmation = None;
        missing_confirmation.process_confirmed_at = None;
        let mut mismatched_confirmation = launch_failure_entry("mismatch", "repo-b");
        mismatched_confirmation.process_confirmation =
            Some(not_created_confirmation(Some("EasyGitJob-foreign")));
        let report = run_startup_local_inspection(
            port,
            &[missing_confirmation, mismatched_confirmation],
            &inspector,
            StartupInspectionLimits::default(),
        )
        .await
        .expect("inspection");
        assert_eq!(report.considered, 2);
        assert_eq!(report.confirmed, 0);
        assert_eq!(report.failed, 2);
        assert_eq!(report.launch_failures_blocked, 2);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(journal.state.lock().expect("lock").confirmations.is_empty());
    }

    #[tokio::test]
    async fn startup_inspection_skips_ineligible_entries_without_hiding_them() {
        let journal = StubJournal::default();
        let port: Arc<dyn RecoveryJournalStore> = Arc::new(journal.clone());
        let calls = Arc::new(AtomicUsize::new(0));
        let inspector = FakeInspector {
            calls: Arc::clone(&calls),
            confirmation: confirmation(),
        };
        let mut unknown_launch_failure = launch_failure_entry("unknown", "repo-a");
        unknown_launch_failure.process_state = ProcessState::Unknown;
        unknown_launch_failure.process_confirmation = None;
        unknown_launch_failure.process_confirmed_at = None;
        unknown_launch_failure.recovery_requirements = vec![RecoveryRequirement::new(
            "launch_process_state_unconfirmed",
            "Launch failed without trusted process state",
        )];
        let mut already_confirmed =
            entry("confirmed", "repo-b", Some(OperationOutcome::Unconfirmed));
        already_confirmed.phase = RecoveryPhase::OutcomeRecorded;
        already_confirmed.process_state = ProcessState::TerminatedConfirmed;
        already_confirmed.process_confirmed_at = Some(100);
        already_confirmed.process_confirmation = Some(confirmation());
        let report = run_startup_local_inspection(
            port,
            &[unknown_launch_failure, already_confirmed],
            &inspector,
            StartupInspectionLimits::default(),
        )
        .await
        .expect("inspection");
        assert_eq!(report.considered, 0);
        assert_eq!(report.confirmed, 0);
        assert_eq!(report.skipped, 2);
        assert_eq!(report.failed, 0);
        assert_eq!(report.launch_failures_blocked, 0);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn manual_recovery_reservation_is_exclusive_and_blocks_normal_writes() {
        let journal = StubJournal::default();
        let port: Arc<dyn RecoveryJournalStore> = Arc::new(journal);
        let service = RecoveryService::with_journal(
            port,
            vec![
                launch_failure_entry("old-a", "repo-a"),
                launch_failure_entry("old-b", "repo-b"),
            ],
        );
        let reservation_a = service
            .try_reserve_manual_recovery("repo-a", "old-a")
            .expect("manual reserve a");
        assert!(matches!(
            service.try_reserve("repo-a", "new-write"),
            Err(AdmissionError::ManualRecoveryInProgress)
        ));
        assert!(matches!(
            service.try_reserve_manual_recovery("repo-a", "old-a"),
            Err(AdmissionError::ManualRecoveryInProgress)
        ));
        let reservation_b = service
            .try_reserve_manual_recovery("repo-b", "old-b")
            .expect("different repository remains independent");
        assert_ne!(reservation_a.request_id(), reservation_b.request_id());
        assert!(service
            .validate_manual_recovery_reservation(&reservation_a)
            .is_ok());
        service
            .abort_manual_recovery_before_db(&reservation_a)
            .expect("abort before db");
        assert!(matches!(
            service.abort_manual_recovery_before_db(&reservation_a),
            Err(AdmissionError::ManualRecoveryStale)
        ));
        assert!(matches!(
            service.try_reserve("repo-a", "new-write"),
            Err(AdmissionError::Blocked(
                RepositoryAdmissionState::BlockedByUnconfirmed { .. }
            ))
        ));
        let reacquired = service
            .try_reserve_manual_recovery("repo-a", "old-a")
            .expect("reacquire after pre-db abort");
        service
            .mark_manual_recovery_db_started(&reacquired)
            .expect("mark db started");
        assert!(matches!(
            service.abort_manual_recovery_before_db(&reacquired),
            Err(AdmissionError::ManualRecoveryStale)
        ));
        service.release_manual_recovery_reservation(&reacquired);
        service.release_manual_recovery_reservation(&reservation_b);
    }

    #[tokio::test]
    async fn manual_recovery_uncertain_and_closing_fail_closed() {
        let journal = StubJournal::default();
        let port: Arc<dyn RecoveryJournalStore> = Arc::new(journal);
        let service =
            RecoveryService::with_journal(port, vec![launch_failure_entry("old", "repo-a")]);
        let reservation = service
            .try_reserve_manual_recovery("repo-a", "old")
            .expect("reserve");
        service
            .mark_manual_recovery_db_started(&reservation)
            .expect("started");
        service.mark_manual_recovery_uncertain(&reservation, "lost ack");
        assert!(matches!(
            service.admission_state("repo-a"),
            RepositoryAdmissionState::UncertainAdmission { .. }
        ));
        assert!(matches!(
            service.try_reserve_manual_recovery("repo-a", "old"),
            Err(AdmissionError::Blocked(
                RepositoryAdmissionState::UncertainAdmission { .. }
            ))
        ));

        let closing_service = RecoveryService::with_journal(
            Arc::new(StubJournal::default()),
            vec![launch_failure_entry("old", "repo-b")],
        );
        let reservation = closing_service
            .try_reserve_manual_recovery("repo-b", "old")
            .expect("reserve before closing");
        closing_service.begin_closing();
        assert!(matches!(
            closing_service.validate_manual_recovery_reservation(&reservation),
            Err(AdmissionError::ManualRecoveryStale)
        ));
        assert!(matches!(
            closing_service.try_reserve_manual_recovery("repo-b", "old"),
            Err(AdmissionError::Closing)
        ));
        assert_eq!(
            closing_service.admission_state("repo-b"),
            RepositoryAdmissionState::Closing
        );
    }
}
