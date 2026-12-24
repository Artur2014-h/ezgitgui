use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::domain::changes::RepoPath;
use crate::domain::local_write::{MAX_LOCAL_WRITE_PATHS, MAX_LOCAL_WRITE_PATH_CHARS};
use crate::domain::recovery::{
    ConfirmationMethod, ConfirmedProcessState, LocalRecoveryVerification, OperationOutcome,
    OperationRecoveryKind, ProcessConfirmation, RecoveryBaseline, RecoveryClassification,
    RecoveryJournalEntry, RecoveryPhase, RecoveryResolution, RecoveryState,
    LAUNCH_FAILURE_VERIFICATION_REQUIRED,
};

pub const MANUAL_LAUNCH_FAILURE_EVIDENCE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManualRecoveryAction {
    ResolveLaunchFailure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualProcessConfirmationRef {
    pub state: ConfirmedProcessState,
    pub method: ConfirmationMethod,
    pub job_name: Option<String>,
    pub pid: Option<u32>,
    pub created_at: Option<String>,
    pub session_id: Option<u32>,
    pub active_processes: Option<u32>,
    pub observed_at: i64,
}

impl ManualProcessConfirmationRef {
    pub fn from_confirmation(confirmation: &ProcessConfirmation) -> Self {
        Self {
            state: confirmation.state(),
            method: confirmation.method(),
            job_name: confirmation.job_name().map(str::to_owned),
            pid: confirmation.pid(),
            created_at: confirmation.created_at().map(str::to_owned),
            session_id: confirmation.session_id(),
            active_processes: confirmation.active_processes(),
            observed_at: confirmation.observed_at(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualRecoveryBaselineEvidence {
    pub snapshot_hash: String,
    pub generation: u64,
    pub head_oid: Option<String>,
    pub head_ref: Option<String>,
    pub index_fingerprint: String,
    pub worktree_fingerprint: String,
}

impl ManualRecoveryBaselineEvidence {
    pub fn from_recovery_baseline(baseline: &RecoveryBaseline) -> Option<Self> {
        Some(Self {
            snapshot_hash: baseline.snapshot_hash.clone(),
            generation: baseline.generation,
            head_oid: baseline.head_oid.clone(),
            head_ref: baseline.head_ref.clone(),
            index_fingerprint: baseline.index_fingerprint.clone()?,
            worktree_fingerprint: baseline.worktree_fingerprint.clone()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualPathIndexEntry {
    pub mode: String,
    pub oid: String,
    pub stage: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualPathObservation {
    pub path: String,
    pub index_status: String,
    pub worktree_status: String,
    pub index_entries: Vec<ManualPathIndexEntry>,
    pub worktree_digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualRecoveryObservedEvidence {
    pub snapshot_hash: String,
    pub head_oid: Option<String>,
    pub head_ref: Option<String>,
    pub index_fingerprint: String,
    pub worktree_fingerprint: String,
    pub lock_artifacts_present: bool,
    pub unexpected_mutation_detected: bool,
    pub selected_paths: Vec<String>,
    pub path_observations: Vec<ManualPathObservation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualResolutionConfirmation {
    pub explicit_user_action: bool,
    pub action: ManualRecoveryAction,
    pub request_id: String,
    pub initiated_at: i64,
}

/// Strict typed evidence for explicit manual recovery resolution of a launch
/// failure whose trusted process confirmation proves that no process was
/// created. Unknown fields and unsupported schema versions are rejected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualLaunchFailureEvidence {
    pub schema_version: u32,
    pub recovery_operation_id: String,
    pub manual_request_id: String,
    pub repository_key: String,
    pub worktree_key: String,
    pub kind: OperationRecoveryKind,
    pub process_confirmation_ref: ManualProcessConfirmationRef,
    pub baseline: ManualRecoveryBaselineEvidence,
    pub observed: ManualRecoveryObservedEvidence,
    pub stable_snapshot_hashes: [String; 2],
    pub manual_confirmation: ManualResolutionConfirmation,
    pub observed_at: i64,
    pub verified_at: i64,
}

impl ManualLaunchFailureEvidence {
    pub fn from_json(value: &str) -> Result<Self, String> {
        serde_json::from_str::<Self>(value)
            .map_err(|error| format!("manual recovery evidence is invalid: {error}"))
    }

    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self)
            .map_err(|error| format!("cannot serialize manual recovery evidence: {error}"))
    }
}

pub fn is_manual_launch_failure_eligible(entry: &RecoveryJournalEntry) -> bool {
    entry.phase == RecoveryPhase::OutcomeRecorded
        && entry.recovery_state == RecoveryState::Blocked
        && entry.outcome == Some(OperationOutcome::Failed)
        && entry.process_state == crate::domain::recovery::ProcessState::NotCreated
        && matches!(
            entry.kind,
            OperationRecoveryKind::Stage
                | OperationRecoveryKind::Unstage
                | OperationRecoveryKind::Commit
        )
        && !entry.recovery_requirements.is_empty()
        && entry
            .recovery_requirements
            .iter()
            .all(|requirement| requirement.code == LAUNCH_FAILURE_VERIFICATION_REQUIRED)
        && entry.recovery_verification.is_none()
        && entry.recovery_verified_at.is_none()
        && entry.recovery_classification.is_none()
        && entry.resolved_at.is_none()
        && entry.process_pid.is_none()
        && entry.process_created_at.is_none()
        && entry.session_id.is_none()
        && entry.process_confirmed_at.is_some()
        && entry
            .process_confirmation
            .as_ref()
            .is_some_and(|confirmation| validate_process_confirmation(entry, confirmation).is_ok())
        && entry
            .payload
            .worktree_key
            .as_deref()
            .is_some_and(|key| !key.is_empty())
        && manual_baseline(entry).is_some()
        && normalize_selected_paths(&entry.payload.paths).is_ok()
}

fn manual_baseline(entry: &RecoveryJournalEntry) -> Option<ManualRecoveryBaselineEvidence> {
    if entry.baseline.snapshot_hash.is_empty()
        || entry.baseline.generation == 0
        || entry
            .baseline
            .index_fingerprint
            .as_deref()
            .is_none_or(str::is_empty)
        || entry
            .baseline
            .worktree_fingerprint
            .as_deref()
            .is_none_or(str::is_empty)
    {
        return None;
    }
    ManualRecoveryBaselineEvidence::from_recovery_baseline(&entry.baseline)
}

fn normalize_selected_paths(paths: &[String]) -> Result<Vec<String>, String> {
    if paths.is_empty() || paths.len() > MAX_LOCAL_WRITE_PATHS {
        return Err("selected path count is outside supported bounds".to_owned());
    }
    let mut total_chars = 0_usize;
    let mut unique = BTreeSet::new();
    for raw in paths {
        let parsed = RepoPath::parse(raw)
            .map_err(|_| "selected path is not a valid repository path".to_owned())?;
        total_chars = total_chars.saturating_add(parsed.as_str().len());
        if total_chars > MAX_LOCAL_WRITE_PATH_CHARS {
            return Err("selected paths exceed supported size bounds".to_owned());
        }
        if !unique.insert(parsed.as_str().to_owned()) {
            return Err("selected paths contain duplicates".to_owned());
        }
    }
    let sorted: Vec<String> = unique.into_iter().collect();
    if sorted != paths {
        return Err("selected paths must be sorted and unique".to_owned());
    }
    Ok(sorted)
}

fn valid_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn valid_oid(value: &str) -> bool {
    (value.len() == 40 || value.len() == 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 512
        && !value
            .chars()
            .any(|character| character.is_control() || character == '\0')
}

fn valid_status(value: &str) -> bool {
    matches!(
        value,
        "none"
            | "modified"
            | "added"
            | "deleted"
            | "renamed"
            | "copied"
            | "type_changed"
            | "unmerged"
            | "untracked"
    )
}

fn valid_optional_string(value: &Option<String>) -> bool {
    value
        .as_deref()
        .is_none_or(|item| !item.is_empty() && !item.contains('\0'))
}

fn validate_process_confirmation(
    entry: &RecoveryJournalEntry,
    confirmation: &ProcessConfirmation,
) -> Result<(), String> {
    confirmation
        .validate()
        .map_err(|_| "stored process confirmation is invalid".to_owned())?;
    if !confirmation.is_confirmed_terminal_or_not_created()
        || confirmation.state() != ConfirmedProcessState::NotCreated
        || confirmation.method() != ConfirmationMethod::NoProcessCreated
    {
        return Err("process confirmation is not trusted not-created evidence".to_owned());
    }
    if confirmation.pid().is_some()
        || confirmation.created_at().is_some()
        || confirmation.session_id().is_some()
        || confirmation.active_processes().is_some()
    {
        return Err("not-created confirmation contains process identity fields".to_owned());
    }
    if let Some(job_name) = confirmation.job_name() {
        if job_name != entry.job_name {
            return Err("not-created confirmation job name does not match journal".to_owned());
        }
    }
    if entry.process_confirmed_at.is_none()
        || entry.process_state != crate::domain::recovery::ProcessState::NotCreated
        || entry.process_pid.is_some()
        || entry.process_created_at.is_some()
        || entry.session_id.is_some()
    {
        return Err("journal process state is not a trusted not-created state".to_owned());
    }
    Ok(())
}

/// Validates manual launch-failure resolution evidence against the immutable
/// authoritative journal entry and the outer recovery resolution envelope.
/// This validator is intentionally separate from the LocalWriteEvidence path.
pub fn validate_manual_launch_failure_resolution_for_entry(
    entry: &RecoveryJournalEntry,
    resolution: &RecoveryResolution,
) -> Result<(), String> {
    if !is_manual_launch_failure_eligible(entry) {
        return Err(
            "recovery entry is not eligible for manual launch-failure resolution".to_owned(),
        );
    }
    if resolution.classification != RecoveryClassification::Failed {
        return Err("manual launch-failure resolution classification must be failed".to_owned());
    }
    if resolution.remote.is_some() {
        return Err("manual launch-failure resolution must not contain remote evidence".to_owned());
    }
    if resolution.verified_at <= 0 {
        return Err("manual launch-failure verification timestamp is required".to_owned());
    }
    let stored_confirmation = entry
        .process_confirmation
        .as_ref()
        .ok_or_else(|| "recovery entry lacks trusted process confirmation".to_owned())?;
    validate_process_confirmation(entry, stored_confirmation)?;
    if stored_confirmation != &resolution.process_confirmation {
        return Err(
            "resolution process confirmation does not match stored confirmation".to_owned(),
        );
    }
    let local = resolution
        .local
        .as_ref()
        .ok_or_else(|| "manual launch-failure resolution requires local evidence".to_owned())?;
    if !local.validate_identity(&entry.operation_id, &entry.repository_key, entry.kind) {
        return Err(
            "manual recovery local verification identity does not match journal".to_owned(),
        );
    }
    if local.classification != RecoveryClassification::Failed
        || local.verified_at <= 0
        || local.verified_at != resolution.verified_at
    {
        return Err("manual recovery local verification summary is inconsistent".to_owned());
    }
    let evidence = ManualLaunchFailureEvidence::from_json(&local.evidence_json)?;
    if evidence.schema_version != MANUAL_LAUNCH_FAILURE_EVIDENCE_SCHEMA_VERSION {
        return Err("unsupported manual recovery evidence schema version".to_owned());
    }
    if !valid_identifier(&evidence.recovery_operation_id)
        || evidence.recovery_operation_id != entry.operation_id
        || !valid_identifier(&evidence.manual_request_id)
    {
        return Err("manual recovery evidence operation/request identity is invalid".to_owned());
    }
    if evidence.repository_key != entry.repository_key {
        return Err("manual recovery evidence repository key does not match journal".to_owned());
    }
    let worktree_key = entry
        .payload
        .worktree_key
        .as_deref()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "journal payload lacks worktree identity".to_owned())?;
    if evidence.worktree_key != worktree_key {
        return Err("manual recovery evidence worktree key does not match journal".to_owned());
    }
    if evidence.kind != entry.kind
        || !matches!(
            evidence.kind,
            OperationRecoveryKind::Stage
                | OperationRecoveryKind::Unstage
                | OperationRecoveryKind::Commit
        )
    {
        return Err(
            "manual recovery evidence kind is unsupported or does not match journal".to_owned(),
        );
    }
    let expected_confirmation_ref =
        ManualProcessConfirmationRef::from_confirmation(stored_confirmation);
    if evidence.process_confirmation_ref != expected_confirmation_ref {
        return Err("manual recovery confirmation reference does not match journal".to_owned());
    }
    let expected_baseline = manual_baseline(entry)
        .ok_or_else(|| "journal baseline is incomplete for manual recovery".to_owned())?;
    if evidence.baseline != expected_baseline {
        return Err("manual recovery baseline evidence does not match journal".to_owned());
    }
    if evidence.baseline.generation != entry.baseline.generation
        || !valid_sha256_hex(&evidence.baseline.snapshot_hash)
        || !valid_sha256_hex(&evidence.baseline.index_fingerprint)
        || !valid_sha256_hex(&evidence.baseline.worktree_fingerprint)
    {
        return Err("manual recovery baseline hash/generation is invalid".to_owned());
    }
    if evidence
        .baseline
        .head_oid
        .as_deref()
        .is_some_and(|oid| !valid_oid(oid))
        || !valid_optional_string(&evidence.baseline.head_ref)
    {
        return Err("manual recovery baseline HEAD/ref is invalid".to_owned());
    }
    let observed = &evidence.observed;
    if !valid_sha256_hex(&observed.snapshot_hash)
        || observed.snapshot_hash != evidence.baseline.snapshot_hash
        || evidence.stable_snapshot_hashes[0] != evidence.baseline.snapshot_hash
        || evidence.stable_snapshot_hashes[1] != evidence.baseline.snapshot_hash
    {
        return Err(
            "manual recovery observed/stable snapshot hashes do not match baseline".to_owned(),
        );
    }
    if observed.head_oid != evidence.baseline.head_oid
        || observed.head_ref != evidence.baseline.head_ref
        || observed.index_fingerprint != evidence.baseline.index_fingerprint
        || observed.worktree_fingerprint != evidence.baseline.worktree_fingerprint
    {
        return Err(
            "manual recovery observed HEAD/index/worktree does not match baseline".to_owned(),
        );
    }
    if observed
        .head_oid
        .as_deref()
        .is_some_and(|oid| !valid_oid(oid))
        || !valid_sha256_hex(&observed.index_fingerprint)
        || !valid_sha256_hex(&observed.worktree_fingerprint)
        || !valid_optional_string(&observed.head_ref)
    {
        return Err(
            "manual recovery observed HEAD/index/worktree fingerprint is invalid".to_owned(),
        );
    }
    if observed.lock_artifacts_present || observed.unexpected_mutation_detected {
        return Err("manual recovery evidence reports locks or unexpected mutation".to_owned());
    }
    let selected_paths = normalize_selected_paths(&entry.payload.paths)?;
    if observed.selected_paths != selected_paths
        || observed.path_observations.len() != selected_paths.len()
    {
        return Err("manual recovery selected paths do not match journal payload".to_owned());
    }
    for (observation, expected_path) in observed.path_observations.iter().zip(&selected_paths) {
        if observation.path != *expected_path
            || !valid_status(&observation.index_status)
            || !valid_status(&observation.worktree_status)
            || observation
                .worktree_digest
                .as_deref()
                .is_some_and(|digest| !valid_sha256_hex(digest))
        {
            return Err("manual recovery path observation is invalid".to_owned());
        }
        for index_entry in &observation.index_entries {
            if !matches!(index_entry.mode.len(), 6)
                || !index_entry
                    .mode
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'7'))
                || !valid_oid(&index_entry.oid)
                || index_entry.stage > 3
            {
                return Err("manual recovery index observation is invalid".to_owned());
            }
        }
    }
    if !evidence.manual_confirmation.explicit_user_action
        || evidence.manual_confirmation.action != ManualRecoveryAction::ResolveLaunchFailure
        || evidence.manual_confirmation.request_id != evidence.manual_request_id
        || evidence.manual_confirmation.initiated_at <= 0
        || evidence.observed_at <= 0
        || evidence.verified_at <= 0
        || evidence.manual_confirmation.initiated_at > evidence.observed_at
        || evidence.observed_at > evidence.verified_at
        || evidence.verified_at != resolution.verified_at
    {
        return Err("manual recovery confirmation metadata or timestamps are invalid".to_owned());
    }
    validate_local_summary(local, entry, &evidence, resolution)
}

fn validate_local_summary(
    local: &LocalRecoveryVerification,
    entry: &RecoveryJournalEntry,
    evidence: &ManualLaunchFailureEvidence,
    resolution: &RecoveryResolution,
) -> Result<(), String> {
    let expected_head_before = entry.baseline.head_oid.clone();
    let expected_head_after = evidence.observed.head_oid.clone();
    let expected_index_before = entry
        .baseline
        .index_fingerprint
        .clone()
        .ok_or_else(|| "journal baseline lacks index fingerprint".to_owned())?;
    let expected_worktree_before = entry
        .baseline
        .worktree_fingerprint
        .clone()
        .ok_or_else(|| "journal baseline lacks worktree fingerprint".to_owned())?;
    if local.baseline_snapshot_hash != evidence.baseline.snapshot_hash
        || local.observed_snapshot_hash != evidence.observed.snapshot_hash
        || local.head_before != expected_head_before
        || local.head_after != expected_head_after
        || local.index_before != expected_index_before
        || local.index_after != evidence.observed.index_fingerprint
        || local.worktree_before != expected_worktree_before
        || local.worktree_after != evidence.observed.worktree_fingerprint
        || local.selected_paths != evidence.observed.selected_paths
        || local.classification != resolution.classification
        || local.verified_at != resolution.verified_at
    {
        return Err("manual recovery local verification does not match evidence".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::recovery::{
        ConfirmationMethod, ConfirmedProcessState, ProcessConfirmation, ProcessState,
        RecoveryRequirement, RecoveryResolution, RecoveryState,
    };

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
            1_000,
        )
        .expect("confirmation")
    }

    fn entry() -> RecoveryJournalEntry {
        let hash = "a".repeat(64);
        RecoveryJournalEntry {
            operation_id: "op-1".to_owned(),
            repository_key: "repo-key".to_owned(),
            kind: OperationRecoveryKind::Stage,
            phase: RecoveryPhase::OutcomeRecorded,
            job_name: "EasyGitJob-1".to_owned(),
            process_pid: None,
            process_created_at: None,
            process_state: ProcessState::NotCreated,
            process_confirmed_at: Some(1_000),
            process_confirmation: Some(not_created_confirmation(Some("EasyGitJob-1"))),
            session_id: None,
            resume_authorized_at: None,
            recovery_state: RecoveryState::Blocked,
            recovery_verified_at: None,
            recovery_classification: None,
            recovery_requirements: vec![RecoveryRequirement::new(
                LAUNCH_FAILURE_VERIFICATION_REQUIRED,
                "Launch failed; recovery verification is required before resolution",
            )],
            recovery_verification: None,
            baseline: RecoveryBaseline {
                snapshot_hash: hash.clone(),
                generation: 1,
                head_oid: Some("1".repeat(40)),
                head_ref: Some("refs/heads/main".to_owned()),
                index_fingerprint: Some(hash.clone()),
                worktree_fingerprint: Some(hash.clone()),
            },
            payload: crate::domain::recovery::RecoveryPayload {
                worktree_key: Some("worktree-key".to_owned()),
                paths: vec!["a.txt".to_owned()],
                ..crate::domain::recovery::RecoveryPayload::default()
            },
            outcome: Some(OperationOutcome::Failed),
            acknowledged_at: None,
            created_at: 900,
            updated_at: 1_000,
            resolved_at: None,
        }
    }

    fn evidence_json(entry: &RecoveryJournalEntry) -> String {
        let hash = entry.baseline.snapshot_hash.clone();
        let confirmation = entry.process_confirmation.as_ref().expect("confirm");
        ManualLaunchFailureEvidence {
            schema_version: MANUAL_LAUNCH_FAILURE_EVIDENCE_SCHEMA_VERSION,
            recovery_operation_id: entry.operation_id.clone(),
            manual_request_id: "manual-request-1".to_owned(),
            repository_key: entry.repository_key.clone(),
            worktree_key: "worktree-key".to_owned(),
            kind: entry.kind,
            process_confirmation_ref: ManualProcessConfirmationRef::from_confirmation(confirmation),
            baseline: manual_baseline(entry).expect("baseline"),
            observed: ManualRecoveryObservedEvidence {
                snapshot_hash: hash.clone(),
                head_oid: entry.baseline.head_oid.clone(),
                head_ref: entry.baseline.head_ref.clone(),
                index_fingerprint: entry.baseline.index_fingerprint.clone().expect("index"),
                worktree_fingerprint: entry
                    .baseline
                    .worktree_fingerprint
                    .clone()
                    .expect("worktree"),
                lock_artifacts_present: false,
                unexpected_mutation_detected: false,
                selected_paths: vec!["a.txt".to_owned()],
                path_observations: vec![ManualPathObservation {
                    path: "a.txt".to_owned(),
                    index_status: "modified".to_owned(),
                    worktree_status: "modified".to_owned(),
                    index_entries: vec![ManualPathIndexEntry {
                        mode: "100644".to_owned(),
                        oid: "2".repeat(40),
                        stage: 0,
                    }],
                    worktree_digest: Some(hash.clone()),
                }],
            },
            stable_snapshot_hashes: [hash.clone(), hash],
            manual_confirmation: ManualResolutionConfirmation {
                explicit_user_action: true,
                action: ManualRecoveryAction::ResolveLaunchFailure,
                request_id: "manual-request-1".to_owned(),
                initiated_at: 1_000,
            },
            observed_at: 1_001,
            verified_at: 1_002,
        }
        .to_json()
        .expect("json")
    }

    fn resolution_for(entry: &RecoveryJournalEntry, evidence_json: String) -> RecoveryResolution {
        let hash = entry.baseline.snapshot_hash.clone();
        RecoveryResolution {
            classification: RecoveryClassification::Failed,
            process_confirmation: entry.process_confirmation.clone().expect("confirm"),
            local: Some(LocalRecoveryVerification {
                operation_id: entry.operation_id.clone(),
                repository_key: entry.repository_key.clone(),
                kind: entry.kind,
                baseline_snapshot_hash: hash.clone(),
                observed_snapshot_hash: hash.clone(),
                head_before: entry.baseline.head_oid.clone(),
                head_after: entry.baseline.head_oid.clone(),
                index_before: entry.baseline.index_fingerprint.clone().expect("index"),
                index_after: entry.baseline.index_fingerprint.clone().expect("index"),
                worktree_before: entry
                    .baseline
                    .worktree_fingerprint
                    .clone()
                    .expect("worktree"),
                worktree_after: entry
                    .baseline
                    .worktree_fingerprint
                    .clone()
                    .expect("worktree"),
                selected_paths: vec!["a.txt".to_owned()],
                evidence_json,
                classification: RecoveryClassification::Failed,
                verified_at: 1_002,
            }),
            remote: None,
            verified_at: 1_002,
        }
    }

    #[test]
    fn validates_strict_manual_launch_failure_evidence() {
        let entry = entry();
        let resolution = resolution_for(&entry, evidence_json(&entry));
        assert!(validate_manual_launch_failure_resolution_for_entry(&entry, &resolution).is_ok());
    }

    #[test]
    fn rejects_unknown_fields_and_schema_versions() {
        let entry = entry();
        let mut value: serde_json::Value =
            serde_json::from_str(&evidence_json(&entry)).expect("value");
        value
            .as_object_mut()
            .expect("object")
            .insert("unexpected".to_owned(), serde_json::json!(true));
        let resolution = resolution_for(&entry, serde_json::to_string(&value).expect("json"));
        assert!(validate_manual_launch_failure_resolution_for_entry(&entry, &resolution).is_err());

        let mut value: serde_json::Value =
            serde_json::from_str(&evidence_json(&entry)).expect("value");
        value
            .as_object_mut()
            .expect("object")
            .insert("schema_version".to_owned(), serde_json::json!(2));
        let resolution = resolution_for(&entry, serde_json::to_string(&value).expect("json"));
        assert!(validate_manual_launch_failure_resolution_for_entry(&entry, &resolution).is_err());
    }

    #[test]
    fn rejects_baseline_identity_confirmation_locks_and_time_mismatches() {
        let entry = entry();
        let base = evidence_json(&entry);
        let resolution = resolution_for(&entry, base);
        assert!(validate_manual_launch_failure_resolution_for_entry(&entry, &resolution).is_ok());

        let mut mismatch = entry.clone();
        mismatch.baseline.head_oid = Some("3".repeat(40));
        assert!(
            validate_manual_launch_failure_resolution_for_entry(&mismatch, &resolution).is_err()
        );

        let mut unsupported = entry.clone();
        unsupported.kind = OperationRecoveryKind::Push;
        assert!(
            validate_manual_launch_failure_resolution_for_entry(&unsupported, &resolution).is_err()
        );

        let mut locked: serde_json::Value =
            serde_json::from_str(&evidence_json(&entry)).expect("value");
        locked["observed"]["lock_artifacts_present"] = serde_json::json!(true);
        let locked_resolution =
            resolution_for(&entry, serde_json::to_string(&locked).expect("json"));
        assert!(
            validate_manual_launch_failure_resolution_for_entry(&entry, &locked_resolution)
                .is_err()
        );

        let mut bad_time: serde_json::Value =
            serde_json::from_str(&evidence_json(&entry)).expect("value");
        bad_time["manual_confirmation"]["initiated_at"] = serde_json::json!(1_003);
        let bad_time_resolution =
            resolution_for(&entry, serde_json::to_string(&bad_time).expect("json"));
        assert!(
            validate_manual_launch_failure_resolution_for_entry(&entry, &bad_time_resolution)
                .is_err()
        );
    }

    #[test]
    fn rejects_invalid_missing_or_mismatched_process_confirmation() {
        let mut missing = entry();
        missing.process_confirmation = None;
        missing.process_confirmed_at = None;
        let resolution = resolution_for(&entry(), evidence_json(&entry()));
        assert!(
            validate_manual_launch_failure_resolution_for_entry(&missing, &resolution).is_err()
        );

        let mut legacy = entry();
        legacy.process_confirmation = Some(not_created_confirmation(None));
        assert!(is_manual_launch_failure_eligible(&legacy));
        let resolution = resolution_for(&legacy, evidence_json(&legacy));
        assert!(validate_manual_launch_failure_resolution_for_entry(&legacy, &resolution).is_ok());

        let mut mismatch = entry();
        mismatch.job_name = "EasyGitJob-other".to_owned();
        assert!(!is_manual_launch_failure_eligible(&mismatch));
        let resolution = resolution_for(&mismatch, evidence_json(&mismatch));
        assert!(
            validate_manual_launch_failure_resolution_for_entry(&mismatch, &resolution).is_err()
        );
    }
}
