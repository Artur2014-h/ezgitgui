-- Stage 5.1 hardening: durable process/recovery verification and invariants.
-- Migration v1 and v2 remain unchanged; this migration only adds columns,
-- converts legacy v2 resolved rows to explicitly unverified blocked entries,
-- and installs SQL triggers protecting resolution invariants.

ALTER TABLE operation_recovery_journal
    ADD COLUMN process_state TEXT NOT NULL DEFAULT 'unknown'
    CHECK (process_state IN ('not_created','suspended','running',
                             'terminate_requested','terminated_confirmed','unknown'));
ALTER TABLE operation_recovery_journal ADD COLUMN process_confirmed_at INTEGER;
ALTER TABLE operation_recovery_journal ADD COLUMN process_confirmation_json TEXT
    CHECK (process_confirmation_json IS NULL OR json_valid(process_confirmation_json));
ALTER TABLE operation_recovery_journal ADD COLUMN session_id INTEGER
    CHECK (session_id IS NULL OR session_id >= 0);
ALTER TABLE operation_recovery_journal ADD COLUMN resume_authorized_at INTEGER;
ALTER TABLE operation_recovery_journal
    ADD COLUMN recovery_state TEXT NOT NULL DEFAULT 'required'
    CHECK (recovery_state IN ('required','blocked','verified'));
ALTER TABLE operation_recovery_journal ADD COLUMN recovery_verified_at INTEGER;
ALTER TABLE operation_recovery_journal ADD COLUMN recovery_classification TEXT
    CHECK (recovery_classification IS NULL OR recovery_classification IN
        ('succeeded','partially_succeeded','failed','cancelled'));
ALTER TABLE operation_recovery_journal ADD COLUMN recovery_requirements_json TEXT
    CHECK (recovery_requirements_json IS NULL OR json_valid(recovery_requirements_json));
ALTER TABLE operation_recovery_journal ADD COLUMN recovery_verification_json TEXT
    CHECK (recovery_verification_json IS NULL OR json_valid(recovery_verification_json));

-- Legacy v2 resolved entries have no v3 evidence. Never silently trust them:
-- restore them as unresolved, process-unknown, blocked entries while preserving
-- historical outcome and the old resolution timestamp in requirements JSON.
UPDATE operation_recovery_journal
SET phase = 'outcome_recorded',
    process_state = 'unknown',
    recovery_state = 'blocked',
    recovery_requirements_json = json_object(
        'requirements',
        json_array(json_object(
            'code', 'legacy_v2_resolution_without_v3_evidence',
            'message', 'Legacy v2 resolution lacked trusted process and recovery verification evidence'
        )),
        'legacy_resolved_at', resolved_at,
        'legacy_recovery_classification', recovery_classification
    ),
    recovery_verified_at = NULL,
    recovery_classification = NULL,
    resolved_at = NULL
WHERE phase = 'resolved';

UPDATE operation_recovery_journal
SET process_state = CASE
        WHEN phase = 'prepared' THEN 'not_created'
        WHEN phase = 'process_assigned' THEN 'suspended'
        WHEN phase = 'resume_authorized' THEN 'running'
        ELSE 'unknown'
    END,
    resume_authorized_at = CASE
        WHEN phase = 'resume_authorized' THEN COALESCE(resume_authorized_at, updated_at)
        ELSE resume_authorized_at
    END
WHERE phase != 'resolved' AND phase != 'outcome_recorded';

CREATE TRIGGER recovery_resolved_immutable
BEFORE UPDATE ON operation_recovery_journal
WHEN OLD.phase = 'resolved'
BEGIN
    SELECT RAISE(ABORT, 'resolved recovery entry is immutable');
END;

CREATE TRIGGER recovery_unresolved_delete_forbidden
BEFORE DELETE ON operation_recovery_journal
BEGIN
    SELECT RAISE(ABORT, 'recovery journal entries are immutable and cannot be deleted');
END;

CREATE TRIGGER recovery_insert_guard
BEFORE INSERT ON operation_recovery_journal
WHEN NEW.phase != 'prepared'
    OR NEW.process_state != 'not_created'
    OR NEW.process_pid IS NOT NULL
    OR NEW.process_created_at IS NOT NULL
    OR NEW.process_confirmed_at IS NOT NULL
    OR NEW.process_confirmation_json IS NOT NULL
    OR NEW.session_id IS NOT NULL
    OR NEW.resume_authorized_at IS NOT NULL
    OR NEW.recovery_state != 'required'
    OR NEW.recovery_verified_at IS NOT NULL
    OR NEW.recovery_classification IS NOT NULL
    OR NEW.recovery_requirements_json IS NOT NULL
    OR NEW.recovery_verification_json IS NOT NULL
    OR NEW.outcome IS NOT NULL
    OR NEW.acknowledged_at IS NOT NULL
    OR NEW.resolved_at IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'new recovery entry must start in prepared/not_created/required state');
END;

CREATE TRIGGER recovery_identity_immutable
BEFORE UPDATE ON operation_recovery_journal
WHEN NEW.operation_id IS NOT OLD.operation_id
    OR NEW.repository_key IS NOT OLD.repository_key
    OR NEW.kind IS NOT OLD.kind
    OR NEW.job_name IS NOT OLD.job_name
    OR NEW.baseline_json IS NOT OLD.baseline_json
    OR NEW.payload_json IS NOT OLD.payload_json
    OR NEW.created_at IS NOT OLD.created_at
BEGIN
    SELECT RAISE(ABORT, 'recovery entry identity metadata is immutable');
END;

CREATE TRIGGER recovery_process_identity_immutable
BEFORE UPDATE ON operation_recovery_journal
WHEN (OLD.process_pid IS NOT NULL AND NEW.process_pid IS NOT OLD.process_pid)
    OR (OLD.process_created_at IS NOT NULL AND NEW.process_created_at IS NOT OLD.process_created_at)
    OR (OLD.session_id IS NOT NULL AND NEW.session_id IS NOT OLD.session_id)
BEGIN
    SELECT RAISE(ABORT, 'process identity fields are immutable once assigned');
END;

CREATE TRIGGER recovery_phase_transition_guard
BEFORE UPDATE ON operation_recovery_journal
WHEN NOT (
    (OLD.phase = 'prepared' AND NEW.phase IN ('prepared', 'process_assigned', 'outcome_recorded')) OR
    (OLD.phase = 'process_assigned' AND NEW.phase IN ('process_assigned', 'resume_authorized', 'outcome_recorded')) OR
    (OLD.phase = 'resume_authorized' AND NEW.phase IN ('resume_authorized', 'outcome_recorded')) OR
    (OLD.phase = 'outcome_recorded' AND NEW.phase IN ('outcome_recorded', 'resolved')) OR
    (OLD.phase = 'resolved' AND NEW.phase = 'resolved')
)
BEGIN
    SELECT RAISE(ABORT, 'invalid recovery phase transition');
END;

CREATE TRIGGER recovery_phase_state_guard
BEFORE UPDATE ON operation_recovery_journal
WHEN
    (NEW.phase = 'prepared' AND (
        NEW.process_state NOT IN ('not_created', 'unknown')
        OR NEW.outcome IS NOT NULL
        OR NEW.resume_authorized_at IS NOT NULL
    ))
    OR (NEW.phase = 'process_assigned' AND (
        NEW.process_state NOT IN ('suspended', 'terminated_confirmed', 'unknown')
        OR NEW.outcome IS NOT NULL
        OR NEW.resume_authorized_at IS NOT NULL
        OR NEW.process_pid IS NULL
    ))
    OR (NEW.phase = 'resume_authorized' AND (
        NEW.process_state NOT IN ('running', 'terminated_confirmed', 'unknown')
        OR NEW.outcome IS NOT NULL
        OR NEW.process_pid IS NULL
        OR NEW.process_created_at IS NULL
        OR NEW.session_id IS NULL
        OR NEW.resume_authorized_at IS NULL
    ))
    OR (NEW.phase = 'outcome_recorded' AND (
        NEW.outcome IS NULL
        OR NEW.process_state NOT IN ('not_created', 'suspended', 'running',
                                     'terminated_confirmed', 'unknown')
    ))
    OR (NEW.phase = 'resolved' AND NEW.outcome IS NULL)
    OR (NEW.process_state = 'running' AND NEW.phase NOT IN ('resume_authorized', 'outcome_recorded'))
    OR (NEW.process_state = 'suspended' AND NEW.phase NOT IN ('process_assigned', 'outcome_recorded'))
    OR (NEW.process_state = 'not_created' AND NEW.phase NOT IN ('prepared', 'outcome_recorded', 'resolved'))
    OR (NEW.process_state = 'not_created' AND NEW.phase = 'outcome_recorded'
        AND NEW.outcome IS NOT NULL
        AND NEW.outcome NOT IN ('failed', 'unconfirmed', 'cancelled'))
    OR (NEW.process_state = 'terminated_confirmed' AND (
        NEW.process_confirmed_at IS NULL
        OR NEW.process_confirmation_json IS NULL
        OR NEW.phase NOT IN ('process_assigned', 'resume_authorized', 'outcome_recorded', 'resolved')
    ))
    OR (NEW.process_state = 'unknown' AND NEW.phase = 'resolved')
BEGIN
    SELECT RAISE(ABORT, 'invalid phase/process_state combination');
END;

CREATE TRIGGER recovery_outcome_guard
BEFORE UPDATE ON operation_recovery_journal
WHEN NEW.outcome IS NOT OLD.outcome
BEGIN
    SELECT RAISE(ABORT, 'recorded operation outcome is immutable')
    WHERE OLD.outcome IS NOT NULL;
    SELECT RAISE(ABORT, 'operation outcome must be terminal')
    WHERE NEW.outcome IS NULL
       OR NEW.outcome NOT IN ('succeeded','partially_succeeded','failed','cancelled','unconfirmed');
    SELECT RAISE(ABORT, 'operation outcome requires outcome_recorded phase')
    WHERE NEW.phase != 'outcome_recorded';
END;

CREATE TRIGGER recovery_process_confirmation_guard
BEFORE UPDATE ON operation_recovery_journal
WHEN NEW.process_confirmed_at IS NOT OLD.process_confirmed_at
    OR NEW.process_confirmation_json IS NOT OLD.process_confirmation_json
BEGIN
    SELECT RAISE(ABORT, 'process confirmation replacement is forbidden')
    WHERE OLD.process_confirmed_at IS NOT NULL OR OLD.process_confirmation_json IS NOT NULL;
    SELECT RAISE(ABORT, 'process confirmation requires timestamp and JSON together')
    WHERE (NEW.process_confirmed_at IS NULL) != (NEW.process_confirmation_json IS NULL);
    SELECT RAISE(ABORT, 'process confirmation requires validated state')
    WHERE NEW.process_confirmation_json IS NOT NULL
      AND (
          NEW.process_state NOT IN ('not_created', 'terminated_confirmed')
          OR NEW.process_confirmed_at IS NULL
          OR json_type(NEW.process_confirmation_json) != 'object'
      );
    SELECT RAISE(ABORT, 'process confirmation state does not match journal process state')
    WHERE NEW.process_confirmation_json IS NOT NULL
      AND COALESCE(json_extract(NEW.process_confirmation_json, '$.state'), '') != NEW.process_state;
    SELECT RAISE(ABORT, 'terminated confirmation requires PID, creation time and session')
    WHERE NEW.process_state = 'terminated_confirmed'
      AND (
          NEW.process_pid IS NULL
          OR NEW.process_created_at IS NULL
          OR NEW.session_id IS NULL
          OR COALESCE(json_extract(NEW.process_confirmation_json, '$.pid'), 0) != NEW.process_pid
          OR COALESCE(json_extract(NEW.process_confirmation_json, '$.created_at'), '') != NEW.process_created_at
          OR COALESCE(json_extract(NEW.process_confirmation_json, '$.session_id'), -1) != NEW.session_id
          OR COALESCE(json_extract(NEW.process_confirmation_json, '$.job_name'), '') != NEW.job_name
      );
    SELECT RAISE(ABORT, 'process confirmation method/active state is invalid')
    WHERE NEW.process_confirmation_json IS NOT NULL
      AND (
          (json_extract(NEW.process_confirmation_json, '$.state') = 'terminated_confirmed'
           AND json_extract(NEW.process_confirmation_json, '$.method') = 'job_active_processes_zero'
           AND COALESCE(json_extract(NEW.process_confirmation_json, '$.active_processes'), -1) != 0)
          OR (json_extract(NEW.process_confirmation_json, '$.state') = 'not_created'
              AND (json_extract(NEW.process_confirmation_json, '$.method') != 'no_process_created'
                   OR json_extract(NEW.process_confirmation_json, '$.pid') IS NOT NULL))
          OR (json_extract(NEW.process_confirmation_json, '$.state') = 'not_created'
              AND (NEW.process_pid IS NOT NULL OR NEW.process_created_at IS NOT NULL OR NEW.session_id IS NOT NULL))
      );
    SELECT RAISE(ABORT, 'process confirmation contains blocking cleanup diagnostics')
    WHERE NEW.process_confirmation_json IS NOT NULL
      AND (
          json_type(NEW.process_confirmation_json, '$.cleanup_diagnostics') != 'array'
          OR EXISTS (
              SELECT 1
              FROM json_each(NEW.process_confirmation_json, '$.cleanup_diagnostics')
              WHERE COALESCE(json_extract(value, '$.blocking'), 1) != 0
          )
      );
END;

CREATE TRIGGER recovery_process_confirmation_immutable
BEFORE UPDATE ON operation_recovery_journal
WHEN OLD.process_confirmed_at IS NOT NULL
    AND (
        NEW.process_state IS NOT OLD.process_state
        OR NEW.process_confirmed_at IS NOT OLD.process_confirmed_at
        OR NEW.process_confirmation_json IS NOT OLD.process_confirmation_json
        OR NEW.process_pid IS NOT OLD.process_pid
        OR NEW.process_created_at IS NOT OLD.process_created_at
        OR NEW.session_id IS NOT OLD.session_id
    )
BEGIN
    SELECT RAISE(ABORT, 'stored process confirmation is immutable');
END;

CREATE TRIGGER recovery_resolution_guard
BEFORE UPDATE ON operation_recovery_journal
WHEN NEW.phase = 'resolved'
    OR NEW.recovery_state IN ('verified', 'blocked')
    OR NEW.recovery_classification IS NOT NULL
    OR NEW.recovery_verified_at IS NOT NULL
    OR NEW.recovery_verification_json IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'resolved recovery entry is invalid')
    WHERE NEW.phase = 'resolved'
      AND (
          OLD.phase != 'outcome_recorded'
          OR NEW.outcome IS NULL
          OR NEW.recovery_state != 'verified'
          OR NEW.recovery_verified_at IS NULL
          OR NEW.recovery_classification IS NULL
          OR NEW.recovery_classification NOT IN ('succeeded','partially_succeeded','failed','cancelled')
          OR NEW.process_confirmed_at IS NULL
          OR NEW.process_state NOT IN ('not_created','terminated_confirmed')
          OR NEW.process_confirmation_json IS NULL
          OR COALESCE(json_extract(NEW.process_confirmation_json, '$.state'), '')
              != NEW.process_state
          OR NEW.recovery_verification_json IS NULL
          OR COALESCE(json_extract(NEW.recovery_verification_json, '$.classification'), '')
              != NEW.recovery_classification
          OR NEW.resolved_at IS NULL
      );
    SELECT RAISE(ABORT, 'resolved recovery entry must not contain blocking process diagnostics')
    WHERE NEW.phase = 'resolved'
      AND NEW.process_confirmation_json IS NOT NULL
      AND EXISTS (
          SELECT 1 FROM json_each(NEW.process_confirmation_json, '$.cleanup_diagnostics')
          WHERE COALESCE(json_extract(value, '$.blocking'), 1) != 0
      );
    SELECT RAISE(ABORT, 'recovery verification evidence requires resolved phase')
    WHERE (NEW.recovery_verification_json IS NOT NULL
           OR NEW.recovery_verified_at IS NOT NULL
           OR NEW.recovery_classification IS NOT NULL)
      AND NEW.phase != 'resolved';
    SELECT RAISE(ABORT, 'verified recovery state requires resolved phase')
    WHERE NEW.recovery_state = 'verified' AND NEW.phase != 'resolved';
    SELECT RAISE(ABORT, 'blocked recovery state cannot be resolved')
    WHERE NEW.recovery_state = 'blocked' AND NEW.phase = 'resolved';
    SELECT RAISE(ABORT, 'blocked recovery state requires requirements JSON')
    WHERE NEW.recovery_state = 'blocked'
      AND (NEW.recovery_requirements_json IS NULL
           OR json_type(NEW.recovery_requirements_json, '$.requirements') != 'array'
           OR json_array_length(NEW.recovery_requirements_json, '$.requirements') = 0);
    SELECT RAISE(ABORT, 'blocked recovery state is invalid')
    WHERE NEW.recovery_state = 'blocked'
      AND NEW.recovery_verified_at IS NOT NULL;
END;

CREATE TRIGGER recovery_acknowledgement_guard
BEFORE UPDATE ON operation_recovery_journal
WHEN NEW.acknowledged_at IS NOT OLD.acknowledged_at
BEGIN
    SELECT RAISE(ABORT, 'acknowledgement must not alter phase or recovery state')
    WHERE NEW.phase != OLD.phase
       OR NEW.recovery_state != OLD.recovery_state
       OR NEW.outcome IS NOT OLD.outcome
       OR NEW.resolved_at IS NOT OLD.resolved_at
       OR NEW.process_state != OLD.process_state;
    SELECT RAISE(ABORT, 'acknowledged entry cannot be unresolved or cleared')
    WHERE NEW.phase = 'resolved'
       OR NEW.acknowledged_at IS NULL;
END;
