-- Stage 5.1: additive recovery journal for write/remote operations.
-- Rows are durable before any process is created and remain unresolved until
-- the operation outcome is verified. No credentials, tokens or user content
-- are stored in this table.

CREATE TABLE operation_recovery_journal (
    operation_id       TEXT PRIMARY KEY CHECK (length(operation_id) > 0),
    repository_key     TEXT NOT NULL CHECK (length(repository_key) > 0),
    kind               TEXT NOT NULL CHECK (kind IN (
        'stage', 'unstage', 'discard', 'commit', 'fetch', 'push', 'pull'
    )),
    phase              TEXT NOT NULL CHECK (phase IN (
        'prepared', 'process_assigned', 'resume_authorized',
        'outcome_recorded', 'resolved'
    )),
    job_name           TEXT NOT NULL UNIQUE CHECK (length(job_name) > 0),
    process_pid        INTEGER CHECK (process_pid IS NULL OR process_pid > 0),
    process_created_at TEXT,
    baseline_json      TEXT NOT NULL CHECK (json_valid(baseline_json)),
    payload_json       TEXT NOT NULL CHECK (json_valid(payload_json)),
    outcome            TEXT CHECK (outcome IS NULL OR outcome IN (
        'queued', 'running', 'cancelling', 'succeeded',
        'partially_succeeded', 'failed', 'cancelled', 'unconfirmed'
    )),
    acknowledged_at    INTEGER,
    created_at         INTEGER NOT NULL,
    updated_at         INTEGER NOT NULL,
    resolved_at        INTEGER
);

CREATE INDEX idx_recovery_journal_unresolved
    ON operation_recovery_journal (phase, created_at);

CREATE INDEX idx_recovery_journal_repository
    ON operation_recovery_journal (repository_key, phase);
