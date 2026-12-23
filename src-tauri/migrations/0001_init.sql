-- EasyGit schema v1 (Stage 0 approved data model).
-- Executed inside a transaction owned by the migration runner.

CREATE TABLE schema_migrations (
    version    INTEGER PRIMARY KEY,
    applied_at INTEGER NOT NULL,
    checksum   TEXT NOT NULL
);

CREATE TABLE repositories (
    id             TEXT PRIMARY KEY,
    path           TEXT NOT NULL,
    path_key       TEXT NOT NULL UNIQUE,
    name           TEXT NOT NULL CHECK (length(trim(name)) > 0),
    added_at       INTEGER NOT NULL,
    last_opened_at INTEGER,
    is_favorite    INTEGER NOT NULL DEFAULT 0 CHECK (is_favorite IN (0, 1)),
    sort_order     INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX idx_repositories_last_opened
    ON repositories (last_opened_at DESC);

CREATE INDEX idx_repositories_favorites
    ON repositories (is_favorite, sort_order)
    WHERE is_favorite = 1;

CREATE TABLE repository_metadata_cache (
    repository_id TEXT NOT NULL REFERENCES repositories (id) ON DELETE CASCADE,
    cache_key     TEXT NOT NULL CHECK (length(cache_key) > 0),
    value_json    TEXT NOT NULL CHECK (json_valid(value_json)),
    etag          TEXT,
    fetched_at    INTEGER NOT NULL,
    expires_at    INTEGER,
    payload_bytes INTEGER NOT NULL CHECK (payload_bytes >= 0),
    PRIMARY KEY (repository_id, cache_key)
);

CREATE INDEX idx_repo_meta_expires
    ON repository_metadata_cache (expires_at);

CREATE INDEX idx_repo_meta_fetched
    ON repository_metadata_cache (fetched_at);

CREATE TABLE app_settings (
    key        TEXT PRIMARY KEY CHECK (length(key) > 0),
    value_json TEXT NOT NULL CHECK (json_valid(value_json)),
    updated_at INTEGER NOT NULL
);

CREATE TABLE user_preferences (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    repository_id TEXT REFERENCES repositories (id) ON DELETE CASCADE,
    key           TEXT NOT NULL CHECK (length(key) > 0),
    value_json    TEXT NOT NULL CHECK (json_valid(value_json)),
    updated_at    INTEGER NOT NULL,
    UNIQUE (repository_id, key)
);

CREATE UNIQUE INDEX idx_user_preferences_global_key
    ON user_preferences (key)
    WHERE repository_id IS NULL;

CREATE TABLE github_accounts (
    id                       TEXT PRIMARY KEY,
    provider                 TEXT NOT NULL CHECK (provider = 'github'),
    provider_user_id         TEXT NOT NULL,
    login                    TEXT NOT NULL,
    avatar_url               TEXT,
    granted_permissions_json TEXT NOT NULL CHECK (json_valid(granted_permissions_json)),
    credential_ref           TEXT NOT NULL UNIQUE,
    token_expires_at         INTEGER,
    refresh_token_expires_at INTEGER,
    auth_state               TEXT NOT NULL CHECK (auth_state IN ('connected', 'needs_reauth')),
    created_at               INTEGER NOT NULL,
    last_validated_at        INTEGER,
    UNIQUE (provider, provider_user_id)
);

CREATE TABLE github_cache (
    account_id    TEXT NOT NULL REFERENCES github_accounts (id) ON DELETE CASCADE,
    cache_key     TEXT NOT NULL CHECK (length(cache_key) > 0),
    payload_json  TEXT NOT NULL CHECK (json_valid(payload_json)),
    etag          TEXT,
    fetched_at    INTEGER NOT NULL,
    expires_at    INTEGER NOT NULL,
    payload_bytes INTEGER NOT NULL CHECK (payload_bytes >= 0),
    PRIMARY KEY (account_id, cache_key)
);

CREATE INDEX idx_github_cache_expires
    ON github_cache (expires_at);

CREATE INDEX idx_github_cache_fetched
    ON github_cache (fetched_at);
