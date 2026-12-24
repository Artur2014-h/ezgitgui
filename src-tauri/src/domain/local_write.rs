use serde::{Deserialize, Serialize};

use crate::domain::recovery::{
    ConfirmedProcessState, OperationOutcome, OperationRecoveryKind, RecoveryClassification,
    RecoveryJournalEntry, RecoveryResolution,
};

pub const LOCAL_WRITE_EVIDENCE_SCHEMA_VERSION: u32 = 1;
pub const MAX_LOCAL_WRITE_PATHS: usize = 256;
pub const MAX_LOCAL_WRITE_PATH_CHARS: usize = 16 * 1024;
pub const MAX_COMMIT_MESSAGE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalWriteKind {
    Stage,
    Unstage,
    Commit,
}

impl LocalWriteKind {
    pub fn recovery_kind(self) -> OperationRecoveryKind {
        match self {
            Self::Stage => OperationRecoveryKind::Stage,
            Self::Unstage => OperationRecoveryKind::Unstage,
            Self::Commit => OperationRecoveryKind::Commit,
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "stage" => Some(Self::Stage),
            "unstage" => Some(Self::Unstage),
            "commit" => Some(Self::Commit),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stage => "stage",
            Self::Unstage => "unstage",
            Self::Commit => "commit",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalWriteOutcome {
    Succeeded,
    PartiallySucceeded,
    Failed,
    Cancelled,
    Unconfirmed,
}

impl LocalWriteOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::PartiallySucceeded => "partially_succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Unconfirmed => "unconfirmed",
        }
    }

    pub fn to_operation_outcome(self) -> OperationOutcome {
        match self {
            Self::Succeeded => OperationOutcome::Succeeded,
            Self::PartiallySucceeded => OperationOutcome::PartiallySucceeded,
            Self::Failed => OperationOutcome::Failed,
            Self::Cancelled => OperationOutcome::Cancelled,
            Self::Unconfirmed => OperationOutcome::Unconfirmed,
        }
    }

    pub fn classification(self) -> Option<RecoveryClassification> {
        match self {
            Self::Succeeded => Some(RecoveryClassification::Succeeded),
            Self::PartiallySucceeded => Some(RecoveryClassification::PartiallySucceeded),
            Self::Failed => Some(RecoveryClassification::Failed),
            Self::Cancelled => Some(RecoveryClassification::Cancelled),
            Self::Unconfirmed => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalWritePathState {
    Untracked,
    Modified,
    Added,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Unmerged,
    Clean,
}

impl LocalWritePathState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Untracked => "untracked",
            Self::Modified => "modified",
            Self::Added => "added",
            Self::Deleted => "deleted",
            Self::Renamed => "renamed",
            Self::Copied => "copied",
            Self::TypeChanged => "type_changed",
            Self::Unmerged => "unmerged",
            Self::Clean => "clean",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalWriteConfirmationRef {
    pub job_name: String,
    pub pid: u32,
    pub created_at: String,
    pub session_id: u32,
    pub method: String,
    pub state: String,
}

impl LocalWriteConfirmationRef {
    pub fn from_confirmation(confirmation: &crate::domain::recovery::ProcessConfirmation) -> Self {
        Self {
            job_name: confirmation.job_name().unwrap_or("").to_owned(),
            pid: confirmation.pid().unwrap_or(0),
            created_at: confirmation.created_at().unwrap_or("").to_owned(),
            session_id: confirmation.session_id().unwrap_or(0),
            method: confirmation.method().as_str().to_owned(),
            state: match confirmation.state() {
                ConfirmedProcessState::NotCreated => "not_created",
                ConfirmedProcessState::TerminatedConfirmed => "terminated_confirmed",
            }
            .to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathVerificationEvidence {
    pub path: String,
    pub processed: bool,
    pub before_state: LocalWritePathState,
    pub after_state: LocalWritePathState,
    pub before_index_oid: Option<String>,
    pub after_index_oid: Option<String>,
    pub before_worktree_digest: Option<String>,
    pub after_worktree_digest: Option<String>,
    pub expected_postcondition: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommitVerificationEvidence {
    pub commit_oid: String,
    pub parent_oids: Vec<String>,
    pub expected_tree_fingerprint: String,
    pub commit_tree_fingerprint: String,
    pub parent_matches_expected: bool,
    pub tree_matches_expected: bool,
    pub head_ref_unchanged: bool,
    pub index_unchanged: bool,
    pub hook_exit_warning: bool,
}

/// Strictly typed local-write verification evidence stored in
/// `LocalRecoveryVerification.evidence_json`. Unknown fields are rejected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalWriteEvidence {
    pub schema_version: u32,
    pub operation_id: String,
    pub repository_key: String,
    pub worktree_key: String,
    pub kind: OperationRecoveryKind,
    pub selected_paths: Vec<String>,
    pub baseline_snapshot_hash: String,
    pub observed_snapshot_hash: String,
    pub head_before: Option<String>,
    pub head_after: Option<String>,
    pub head_ref_before: Option<String>,
    pub head_ref_after: Option<String>,
    pub index_before: String,
    pub index_after: String,
    pub worktree_before: String,
    pub worktree_after: String,
    pub expected_postconditions: Vec<String>,
    pub confirmation_ref: LocalWriteConfirmationRef,
    pub terminal_outcome: OperationOutcome,
    pub classification: RecoveryClassification,
    pub lock_artifacts_present: bool,
    pub unexpected_mutation_detected: bool,
    pub path_results: Vec<PathVerificationEvidence>,
    pub commit_verification: Option<CommitVerificationEvidence>,
    pub verified_at: i64,
}

impl LocalWriteEvidence {
    pub fn from_json(value: &str) -> Result<Self, String> {
        serde_json::from_str::<Self>(value)
            .map_err(|error| format!("local write evidence is invalid: {error}"))
    }

    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|error| format!("cannot serialize evidence: {error}"))
    }
}

/// Validates typed evidence against the immutable journal entry and the
/// resolution being committed. This is called by the Database Actor inside the
/// resolution transaction before any state changes are written.
pub fn validate_local_write_resolution(
    entry: &RecoveryJournalEntry,
    resolution: &RecoveryResolution,
) -> Result<(), String> {
    let local = resolution
        .local
        .as_ref()
        .ok_or_else(|| "local write resolution requires local verification".to_owned())?;
    let evidence = LocalWriteEvidence::from_json(&local.evidence_json)?;
    if evidence.schema_version != LOCAL_WRITE_EVIDENCE_SCHEMA_VERSION {
        return Err("unsupported local write evidence schema version".to_owned());
    }
    if evidence.operation_id != entry.operation_id
        || evidence.repository_key != entry.repository_key
        || evidence.kind != entry.kind
    {
        return Err("local write evidence identity does not match journal entry".to_owned());
    }
    if evidence.baseline_snapshot_hash != entry.baseline.snapshot_hash
        || local.baseline_snapshot_hash != entry.baseline.snapshot_hash
    {
        return Err("local write evidence baseline snapshot does not match journal".to_owned());
    }
    if evidence.observed_snapshot_hash != local.observed_snapshot_hash
        || evidence.head_before != local.head_before
        || evidence.head_after != local.head_after
        || evidence.index_before != local.index_before
        || evidence.index_after != local.index_after
        || evidence.worktree_before != local.worktree_before
        || evidence.worktree_after != local.worktree_after
        || evidence.selected_paths != local.selected_paths
    {
        return Err("local write evidence conflicts with local verification summary".to_owned());
    }
    let mut payload_paths = entry.payload.paths.clone();
    payload_paths.sort();
    let mut selected = evidence.selected_paths.clone();
    selected.sort();
    if payload_paths != selected || evidence.selected_paths.is_empty() {
        return Err("local write evidence paths do not match journal payload".to_owned());
    }
    let worktree_key = entry
        .payload
        .worktree_key
        .as_deref()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "local write journal payload lacks worktree identity".to_owned())?;
    if evidence.worktree_key != worktree_key {
        return Err("local write evidence worktree identity does not match journal".to_owned());
    }
    if evidence.classification != resolution.classification
        || evidence.verified_at != resolution.verified_at
        || local.verified_at != resolution.verified_at
    {
        return Err("local write evidence classification or timestamp mismatch".to_owned());
    }
    let outcome = entry
        .outcome
        .ok_or_else(|| "local write resolution requires terminal outcome".to_owned())?;
    if evidence.terminal_outcome != outcome {
        return Err("local write evidence outcome does not match journal".to_owned());
    }
    if evidence.lock_artifacts_present {
        return Err(
            "local write resolution is forbidden while lock artifacts are present".to_owned(),
        );
    }
    if evidence.unexpected_mutation_detected {
        return Err("local write resolution is forbidden after unexpected mutation".to_owned());
    }
    if evidence.expected_postconditions.is_empty()
        || evidence.expected_postconditions.len() != evidence.selected_paths.len()
    {
        return Err("local write evidence requires one expected postcondition per path".to_owned());
    }
    if evidence.path_results.len() != evidence.selected_paths.len() {
        return Err("local write evidence requires one result per selected path".to_owned());
    }
    let mut result_paths: Vec<String> = evidence
        .path_results
        .iter()
        .map(|result| result.path.clone())
        .collect();
    result_paths.sort();
    let mut selected_sorted = evidence.selected_paths.clone();
    selected_sorted.sort();
    if result_paths != selected_sorted {
        return Err("local write path results do not match selected paths".to_owned());
    }
    for result in &evidence.path_results {
        if result.before_worktree_digest != result.after_worktree_digest && result.processed {
            // Clean filters do not change the worktree. A changed worktree
            // digest is only allowed for untracked/deleted transitions.
            let permitted_untracked_unchanged = result.before_state
                == LocalWritePathState::Untracked
                && result.after_state == LocalWritePathState::Untracked;
            if !permitted_untracked_unchanged {
                return Err(format!(
                    "local write path {} changed in worktree during operation",
                    result.path
                ));
            }
        }
        if !result.processed
            && (result.before_state != result.after_state
                || result.before_index_oid != result.after_index_oid
                || result.before_worktree_digest != result.after_worktree_digest)
        {
            return Err(format!(
                "unprocessed local write path {} does not match baseline",
                result.path
            ));
        }
        if result.processed && result.expected_postcondition.trim().is_empty() {
            return Err("processed local write path lacks expected postcondition".to_owned());
        }
    }
    let processed = evidence
        .path_results
        .iter()
        .filter(|item| item.processed)
        .count();
    match resolution.classification {
        RecoveryClassification::Succeeded => {
            if processed != evidence.path_results.len() {
                return Err("succeeded local write requires every path processed".to_owned());
            }
        }
        RecoveryClassification::PartiallySucceeded => {
            if entry.kind == OperationRecoveryKind::Commit {
                return Err("commit PartiallySucceeded is never auto-resolvable".to_owned());
            }
            if processed == 0 || processed == evidence.path_results.len() {
                return Err(
                    "partial local write requires both processed and unprocessed paths".to_owned(),
                );
            }
        }
        RecoveryClassification::Failed | RecoveryClassification::Cancelled => {
            if processed != 0
                || evidence.head_before != evidence.head_after
                || evidence.index_before != evidence.index_after
                || evidence.worktree_before != evidence.worktree_after
            {
                return Err("failed or cancelled local write must prove unchanged state".to_owned());
            }
        }
    }
    let confirmation = &resolution.process_confirmation;
    let reference = &evidence.confirmation_ref;
    if confirmation.job_name() != Some(reference.job_name.as_str())
        || confirmation.pid() != Some(reference.pid)
        || confirmation.created_at() != Some(reference.created_at.as_str())
        || confirmation.session_id() != Some(reference.session_id)
        || confirmation.method().as_str() != reference.method
        || match confirmation.state() {
            ConfirmedProcessState::NotCreated => "not_created",
            ConfirmedProcessState::TerminatedConfirmed => "terminated_confirmed",
        } != reference.state
    {
        return Err("local write evidence process confirmation reference mismatch".to_owned());
    }
    match entry.kind {
        OperationRecoveryKind::Commit => validate_commit_evidence(&evidence, resolution)?,
        OperationRecoveryKind::Stage | OperationRecoveryKind::Unstage => {
            if evidence.commit_verification.is_some() {
                return Err("commit verification evidence is only valid for Commit".to_owned());
            }
            if entry.kind == OperationRecoveryKind::Unstage && evidence.head_before.is_none() {
                return Err("Unstage recovery evidence requires an existing HEAD".to_owned());
            }
        }
        _ => return Err("local write validator received an unrelated operation kind".to_owned()),
    }
    Ok(())
}

fn validate_commit_evidence(
    evidence: &LocalWriteEvidence,
    resolution: &RecoveryResolution,
) -> Result<(), String> {
    if resolution.classification == RecoveryClassification::PartiallySucceeded {
        return Err("commit PartiallySucceeded is never auto-resolvable".to_owned());
    }
    if resolution.classification == RecoveryClassification::Succeeded {
        let commit = evidence
            .commit_verification
            .as_ref()
            .ok_or_else(|| "commit resolution requires commit verification evidence".to_owned())?;
        let expected_head = evidence
            .head_after
            .as_deref()
            .ok_or_else(|| "successful commit requires observed HEAD".to_owned())?;
        if commit.commit_oid != expected_head || evidence.head_before == evidence.head_after {
            return Err("commit evidence does not identify a new HEAD commit".to_owned());
        }
        if !commit.parent_matches_expected
            || !commit.tree_matches_expected
            || !commit.head_ref_unchanged
            || !commit.index_unchanged
            || commit.expected_tree_fingerprint != commit.commit_tree_fingerprint
        {
            return Err("commit evidence postconditions are not proven".to_owned());
        }
        match evidence.head_before.as_deref() {
            Some(before) => {
                if commit.parent_oids != [before.to_owned()] {
                    return Err("commit parent does not match previous HEAD".to_owned());
                }
            }
            None => {
                if !commit.parent_oids.is_empty() {
                    return Err("root commit must not have parents".to_owned());
                }
            }
        }
    } else if let Some(commit) = evidence.commit_verification.as_ref() {
        if commit.parent_matches_expected
            || commit.tree_matches_expected
            || commit.head_ref_unchanged
            || commit.index_unchanged
        {
            return Err(
                "non-success commit evidence cannot claim commit postconditions".to_owned(),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::recovery::{
        ConfirmationMethod, ConfirmedProcessState, LocalRecoveryVerification, ProcessConfirmation,
        ProcessState, RecoveryPhase, RecoveryRequirement, RecoveryState,
    };

    fn confirmation() -> ProcessConfirmation {
        ProcessConfirmation::confirmed_for_tests(
            ConfirmedProcessState::TerminatedConfirmed,
            Some("EasyGitJob-1".to_owned()),
            Some(42),
            Some("12345".to_owned()),
            Some(1),
            Some(0),
            ConfirmationMethod::JobActiveProcessesZero,
            Vec::new(),
            100,
        )
        .expect("confirmation")
    }

    fn evidence_json() -> String {
        let confirmation = confirmation();
        LocalWriteEvidence {
            schema_version: LOCAL_WRITE_EVIDENCE_SCHEMA_VERSION,
            operation_id: "op-1".to_owned(),
            repository_key: "repo-key".to_owned(),
            worktree_key: "worktree-key".to_owned(),
            kind: OperationRecoveryKind::Stage,
            selected_paths: vec!["a.txt".to_owned()],
            baseline_snapshot_hash: "snap-before".to_owned(),
            observed_snapshot_hash: "snap-after".to_owned(),
            head_before: Some("head".to_owned()),
            head_after: Some("head".to_owned()),
            head_ref_before: Some("refs/heads/main".to_owned()),
            head_ref_after: Some("refs/heads/main".to_owned()),
            index_before: "idx-before".to_owned(),
            index_after: "idx-after".to_owned(),
            worktree_before: "wt".to_owned(),
            worktree_after: "wt".to_owned(),
            expected_postconditions: vec!["selected path staged".to_owned()],
            confirmation_ref: LocalWriteConfirmationRef::from_confirmation(&confirmation),
            terminal_outcome: OperationOutcome::Succeeded,
            classification: RecoveryClassification::Succeeded,
            lock_artifacts_present: false,
            unexpected_mutation_detected: false,
            path_results: vec![PathVerificationEvidence {
                path: "a.txt".to_owned(),
                processed: true,
                before_state: LocalWritePathState::Modified,
                after_state: LocalWritePathState::Clean,
                before_index_oid: Some("old".to_owned()),
                after_index_oid: Some("new".to_owned()),
                before_worktree_digest: Some("wt-digest".to_owned()),
                after_worktree_digest: Some("wt-digest".to_owned()),
                expected_postcondition: "selected path staged".to_owned(),
            }],
            commit_verification: None,
            verified_at: 100,
        }
        .to_json()
        .expect("json")
    }

    fn entry_and_resolution(json: String) -> (RecoveryJournalEntry, RecoveryResolution) {
        let confirmation = confirmation();
        let local = LocalRecoveryVerification {
            operation_id: "op-1".to_owned(),
            repository_key: "repo-key".to_owned(),
            kind: OperationRecoveryKind::Stage,
            baseline_snapshot_hash: "snap-before".to_owned(),
            observed_snapshot_hash: "snap-after".to_owned(),
            head_before: Some("head".to_owned()),
            head_after: Some("head".to_owned()),
            index_before: "idx-before".to_owned(),
            index_after: "idx-after".to_owned(),
            worktree_before: "wt".to_owned(),
            worktree_after: "wt".to_owned(),
            selected_paths: vec!["a.txt".to_owned()],
            evidence_json: json,
            classification: RecoveryClassification::Succeeded,
            verified_at: 100,
        };
        let entry = RecoveryJournalEntry {
            operation_id: "op-1".to_owned(),
            repository_key: "repo-key".to_owned(),
            kind: OperationRecoveryKind::Stage,
            phase: RecoveryPhase::OutcomeRecorded,
            job_name: "EasyGitJob-1".to_owned(),
            process_pid: Some(42),
            process_created_at: Some("12345".to_owned()),
            process_state: ProcessState::TerminatedConfirmed,
            process_confirmed_at: Some(100),
            process_confirmation: Some(confirmation.clone()),
            session_id: Some(1),
            resume_authorized_at: Some(90),
            recovery_state: RecoveryState::Required,
            recovery_verified_at: None,
            recovery_classification: None,
            recovery_requirements: Vec::<RecoveryRequirement>::new(),
            recovery_verification: None,
            baseline: crate::domain::recovery::RecoveryBaseline {
                snapshot_hash: "snap-before".to_owned(),
                ..crate::domain::recovery::RecoveryBaseline::default()
            },
            payload: crate::domain::recovery::RecoveryPayload {
                worktree_key: Some("worktree-key".to_owned()),
                paths: vec!["a.txt".to_owned()],
                ..crate::domain::recovery::RecoveryPayload::default()
            },
            outcome: Some(OperationOutcome::Succeeded),
            acknowledged_at: None,
            created_at: 1,
            updated_at: 100,
            resolved_at: None,
        };
        let resolution = RecoveryResolution {
            classification: RecoveryClassification::Succeeded,
            process_confirmation: confirmation,
            local: Some(local),
            remote: None,
            verified_at: 100,
        };
        (entry, resolution)
    }

    #[test]
    fn typed_local_write_evidence_is_validated_and_unknown_fields_are_rejected() {
        let (entry, resolution) = entry_and_resolution(evidence_json());
        assert!(validate_local_write_resolution(&entry, &resolution).is_ok());

        let mut value: serde_json::Value =
            serde_json::from_str(&evidence_json()).expect("parse evidence");
        value
            .as_object_mut()
            .expect("object")
            .insert("unexpected".to_owned(), serde_json::json!(true));
        let tampered_json = serde_json::to_string(&value).expect("serialize");
        let (entry, resolution) = entry_and_resolution(tampered_json);
        assert!(validate_local_write_resolution(&entry, &resolution).is_err());
    }

    #[test]
    fn commit_partially_succeeded_is_always_rejected() {
        let (mut entry, mut resolution) = entry_and_resolution(evidence_json());
        entry.kind = OperationRecoveryKind::Commit;
        resolution.classification = RecoveryClassification::PartiallySucceeded;
        assert!(validate_local_write_resolution(&entry, &resolution).is_err());
    }
}
