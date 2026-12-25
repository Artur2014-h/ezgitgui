# ezgitgui — Error Categories and Codes

The IPC error envelope is `AppError`:

```ts
type AppError = {
  category: "Validation" | "NotFound" | "Conflict" | "Database" | "Permission" | "Io" | "Internal" | "Unavailable";
  code: string;
  message: string;
  details?: unknown; // only safe structured details, never automatic technical details
  retryable: boolean;
};
```

Internal technical causes are kept in Rust diagnostics/logging (`DiagnosticContext` and tracing) and are not serialized into `AppError`.

## Categories

| Category | Usage |
|---|---|
| `Validation` | Invalid IPC input, domain/application validation, diagnostic payload validation |
| `NotFound` | Requested entity/resource does not exist |
| `Conflict` | State conflict (reserved for future domain operations) |
| `Database` | Database startup, schema, migration, corruption, operation failures |
| `Permission` | Permission/capability failures |
| `Io` | Filesystem/I/O failures |
| `Internal` | Internal serialization/unexpected application failures |
| `Unavailable` | Database worker unavailable, shutting down, timeout, queue full, rate limit |

## Stable Codes

### General

- `VALIDATION_ERROR`
- `INTERNAL_ERROR`

### Database / lifecycle

- `DB_CLOSED`
- `DB_TIMEOUT`
- `DB_INIT_FAILED`
- `DB_IO_ERROR`
- `DB_ERROR`
- `DB_QUEUE_FULL`
- `DB_SHUTTING_DOWN`
- `DB_SHUTDOWN_FAILED`
- `DB_WORKER_UNAVAILABLE`
- `DB_SCHEMA_TOO_NEW`
- `DB_MIGRATION_STATE_CORRUPT`
- `DB_MIGRATION_FAILED`
- `DB_CORRUPT`
- `DB_BACKUP_FAILED`
- `DB_RECOVERY_REQUIRED`
- `DB_FIRST_RUN_BLOCKED`
- `DB_UNSUPPORTED_LAYOUT`

### Git / Changes & Diff / Operations (Stage 4.5)

Stage 4.5 finalizes the stable public Git/operation codes, superseding the earlier Stage 4.0 placeholder names (`GIT_UNAVAILABLE`, `GIT_INVALID_REPOSITORY`, `GIT_COMMAND_FAILED`, `GIT_TOO_MANY_OPERATIONS`). No duplicate aliases are emitted.

- `GIT_REPOSITORY_NOT_FOUND` — repository path does not exist (`NotFound`)
- `GIT_REPOSITORY_INVALID` — path is not a valid Git worktree / repository path (`Validation`)
- `GIT_EXECUTABLE_NOT_FOUND` — Git executable is unavailable (`Unavailable`)
- `GIT_EXECUTION_FAILED` — Git command/process/file read failed, shutdown unavailable (`Internal`/`Io`/`Conflict`/`Unavailable` as mapped)
- `GIT_TIMEOUT` — Git operation exceeded 10s (`Unavailable`, retryable)
- `GIT_CANCELLED` — operation cancelled (`Unavailable`)
- `GIT_OUTPUT_INVALID` — machine-readable Git status/diff output could not be parsed (`Internal`)
- `GIT_UNSUPPORTED_ENCODING` — invalid UTF-8 in a filename; lossy conversion is forbidden (`Validation`)
- `GIT_PATH_INVALID` — invalid, non-regular, symlink/reparse or escaping repository path (`Validation`)
- `GIT_DIFF_TOO_LARGE` — Git/diff output exceeds approved limits (2 MiB stdout, 8 MiB status stdout, 100 000 lines) (`Validation`)
- `GIT_FILE_TOO_LARGE` — untracked file exceeds 1 MiB read limit (`Validation`)
- `OPERATION_NOT_FOUND` — unknown, expired or removed operationId (`NotFound`); frontend stops retrying that ID and handles cleanup failures silently
- `OPERATION_ALREADY_FINISHED` — cancel requested for a terminal operation (`Conflict`); expected cancel/complete race is not a successful cancellation and triggers terminal-state reconciliation
- `TOO_MANY_OPERATIONS` — more than 4 active Git operations (`Unavailable`, retryable)
- `INTERNAL_ERROR` — internal/serialization/operation-result-too-large/storage failure (`Internal`)

### Diagnostics

- `DIAGNOSTIC_RATE_LIMITED`
- `FRONTEND_RENDER_ERROR`
- `FRONTEND_UNHANDLED_ERROR`
- `FRONTEND_EVENT_ERROR`
- `FRONTEND_UNKNOWN`

## Mapping Rules

- `DbError::Closed` → `Database` / `DB_CLOSED`
- `DbError::ShuttingDown` → `Unavailable` / `DB_SHUTTING_DOWN`
- `DbError::QueueFull` → `Unavailable` / `DB_QUEUE_FULL`
- `DbError::ShutdownFailed` → `Unavailable` / `DB_SHUTDOWN_FAILED`
- `DbError::WorkerUnavailable | WorkerGone` → `Unavailable` / `DB_WORKER_UNAVAILABLE`
- `DbError::Timeout` → `Unavailable` / `DB_TIMEOUT`
- `DbError::Init` → `Database` / `DB_INIT_FAILED`
- `DbError::Io` → `Io` / `DB_IO_ERROR`
- SQLite / operation failures → `Database` / `DB_ERROR`
- Schema/migration/corruption/backup/startup-blocked errors keep their specific stable codes.
- `DB_RECOVERY_REQUIRED` — fail-closed startup when `recovery.json`, `recovery.json.tmp`, or any `data.failed-*`/`data.restore-*`/`data.corrupt-*` entry is present or cannot be reliably inspected; no file is changed.
- `DB_UNSUPPORTED_LAYOUT` — invalid layout, existing zero-byte `easygit.db`, symlink/reparse/non-regular/non-directory layout; no automatic initialization or file removal is performed. Existing nonzero non-initialized/corrupt/too-new databases fail through the schema/migration/corruption error codes.
- `DB_FIRST_RUN_BLOCKED` — missing database next to existing data or first-run evidence that prevents safe creation of a new database; existing files are preserved.
- `DB_BACKUP_FAILED` — backup creation/publication failed; public message stays generic and cleanup failures are retained separately in diagnostics.

Raw `rusqlite::Error`, I/O errors, filesystem paths, SQL text and stack traces must never be placed into `AppError.message` or `details` automatically.

### Git Mapping Rules (Stage 4.5)

- Internal `ChangesError` is mapped to `AppError` in `application::git_ports`; stderr, raw command lines, absolute paths, raw Git output, file content, environment variables, secrets, stack traces and raw cleanup/system messages remain in Rust diagnostics only.
- `RepositoryNotFound` → `NotFound` / `GIT_REPOSITORY_NOT_FOUND`; invalid repository path/repository → `Validation` / `GIT_REPOSITORY_INVALID`.
- Invalid/escaping/non-regular/symlink/reparse path → `Validation` / `GIT_PATH_INVALID`; invalid UTF-8 filename → `Validation` / `GIT_UNSUPPORTED_ENCODING`.
- Missing executable → `Unavailable` / `GIT_EXECUTABLE_NOT_FOUND`; Git executable discovery uses approved well-known Windows installation locations followed by absolute PATH entries only (regular `.exe`/executable file; relative/empty PATH entries, directories, `.cmd` and `.bat` are rejected; no shell/where/PowerShell/cmd invocation); the resolved absolute executable is passed to `Command::new`. Non-zero Git exit/spawn/stream/process failures → `Internal` / `GIT_EXECUTION_FAILED`; file read/changed/untracked shutdown conditions map to `Io`/`Conflict`/`Unavailable` with `GIT_EXECUTION_FAILED`.
- Timeout → `Unavailable` / `GIT_TIMEOUT` (`retryable: true`); cancellation → `Unavailable` / `GIT_CANCELLED`; too many operations → `Unavailable` / `TOO_MANY_OPERATIONS` (`retryable: true`).
- Status/diff parse failures and invalid status/diff results → `Internal` / `GIT_OUTPUT_INVALID`; output/file/diff limits → `Validation` / `GIT_DIFF_TOO_LARGE` or `GIT_FILE_TOO_LARGE`; partial output is never success.
- Unknown/expired operationId → `NotFound` / `OPERATION_NOT_FOUND`; cancel terminal operation → `Conflict` / `OPERATION_ALREADY_FINISHED`; invalid operationId/request → `Validation` / `VALIDATION_ERROR`; result storage budget failure/internal failure → `Internal` / `INTERNAL_ERROR`.
- Cleanup failures (`CleanupFailure`) are retained in typed diagnostics/registry reports and never serialized into the public `AppError` message or `details`.

## Stage 5.2 — Local Git Write Operations

Stable write-operation codes (all use the unified `AppError` envelope; no raw stderr, argv, file content, commit message or absolute paths are returned):

| Code | Category | Meaning |
|---|---|---|
| `WRITE_REQUEST_INVALID` | Validation | Invalid write request, path count/size, duplicate path, or Commit with path arguments |
| `WRITE_SNAPSHOT_STALE` | Conflict | Repository snapshot changed between preflight and execution |
| `WRITE_SNAPSHOT_UNAVAILABLE` | Unavailable | Snapshot or identity could not be read safely |
| `REPOSITORY_WRITE_IN_PROGRESS` | Conflict | Another write operation holds the repository/common-dir admission |
| `REPOSITORY_RECOVERY_BLOCKED` | Conflict | Repository has unresolved recovery state |
| `REPOSITORY_ADMISSION_UNCERTAIN` | Conflict | Lost ACK/timeout left admission uncertain; no automatic retry |
| `REPOSITORY_LOCKED` | Conflict | Known Git lock artifact exists and is not removed automatically |
| `WRITE_OUTCOME_UNCONFIRMED` | Conflict | Process/evidence postconditions were ambiguous; recovery verification required |
| `UNMERGED_PATH_UNSUPPORTED` | Validation | Unmerged path/entry selected |
| `UNSUPPORTED_PATH_KIND` | Validation | Symlink/reparse/junction/submodule/type-change/non-regular path |
| `UNBORN_HEAD_UNSTAGE_UNSUPPORTED` | Validation | Unstage requested before the first commit |
| `NOTHING_TO_STAGE` | Validation | No selected path has unstaged changes |
| `NOTHING_TO_UNSTAGE` | Validation | No selected path has staged changes |
| `NOTHING_TO_COMMIT` | Validation | No staged changes |
| `COMMIT_MESSAGE_INVALID` | Validation | Empty/blank, >64 KiB, or NUL-containing commit message |
| `WRITE_OPERATION_FAILED` | Internal | Process/verification established a failed operation without a more specific public cause |

`UNCONFIRMED` is represented by a failed operation with `WRITE_OUTCOME_UNCONFIRMED` and a `writeResult.outcome = "unconfirmed"`; it is never reported as success. Discard is not implemented and has no command/error surface.

## Stage 5.2.7 — Manual Recovery Resolution

Manual recovery reason/error codes are safe localized strings; commands never return filesystem paths, stderr, hashes, ProcessConfirmation JSON or evidence:

| Code | Category / Usage | Meaning |
|---|---|---|
| `RECOVERY_ENTRY_NOT_FOUND` | stillBlocked reason | Target recovery entry is no longer pending/resolved or unknown |
| `RECOVERY_ENTRY_INELIGIBLE` | stillBlocked reason | Entry phase/outcome/kind/requirements do not match the supported manual scope |
| `RECOVERY_IDENTITY_MISMATCH` | stillBlocked reason | Selected canonical common-dir key differs from journal identity |
| `RECOVERY_WORKTREE_MISMATCH` | stillBlocked reason | Selected worktree key differs from journal payload |
| `RECOVERY_BASELINE_MISMATCH` | stillBlocked reason | Current snapshot/HEAD/index/worktree differs from baseline or snapshots were unstable |
| `RECOVERY_EVIDENCE_INSUFFICIENT` | stillBlocked reason | Missing/invalid confirmation, incomplete baseline/paths or other insufficient evidence |
| `RECOVERY_LOCK_ARTIFACTS_PRESENT` | stillBlocked reason | Git lock artifacts are present; app never removes them |
| `RECOVERY_INSPECTION_IN_PROGRESS` | Conflict / stillBlocked reason | Another manual or normal repository reservation is active |
| `RECOVERY_RESOLUTION_UNCERTAIN` | uncertain reason / `Unavailable` | DB timeout/lost ACK or refresh failure; fail-closed, no automatic retry or success claim |

## Stage 5.3 — Read-Only Commit Graph & History Foundation (historical IPC protocol version 3 contract; extended by Stage 5.4/5.4.1)

History uses the unified `AppError` envelope; responses contain only safe stable codes/messages, never stderr, argv, absolute paths, raw log output or environment data.

| Code | Category | Meaning |
|---|---|---|
| `HISTORY_REQUEST_INVALID` | Validation | Invalid history filter/name combination, page size, request shape (e.g. snapshotId/cursor not paired), or page request snapshot context mismatch (filter/search/path presence or value) |
| `HISTORY_CURSOR_INVALID` | Validation | Malformed, already-consumed, mismatched or out-of-bounds page cursor |
| `HISTORY_SNAPSHOT_NOT_FOUND` | NotFound | Snapshot unknown or evicted by LRU/cleanup; reload history |
| `HISTORY_SNAPSHOT_EXPIRED` | Unavailable (retryable) | Snapshot idle TTL (5 min) elapsed; reload history |
| `HISTORY_SNAPSHOT_STALE` | Conflict (retryable) | Local refs changed between before/after capture; no partial snapshot stored, no auto retry |
| `HISTORY_REF_NOT_FOUND` | NotFound | Selected local branch/tag does not exist in the snapshot |
| `HISTORY_TOO_MANY_REFS` | Validation | Repository has more than 512 local refs |
| `GIT_OUTPUT_TOO_LARGE` | Validation | History stdout exceeded 2 MiB read-only runner limit |

- Non-empty malformed/oversized history, refs, or `git log` output, duplicate commit OIDs, invalid timestamps/OIDs and metadata limit violations map to `GIT_OUTPUT_INVALID` (`Internal`) / `GIT_OUTPUT_TOO_LARGE` as appropriate. A successful empty `git log` result for validated tips (including a valid `RepoPath` with no matching commits) is valid and returns an empty snapshot/page, never `GIT_OUTPUT_INVALID`; a valid empty repository is handled before log. Git non-zero/spawn/read failures map to `GIT_EXECUTION_FAILED`, timeout/cancellation to `GIT_TIMEOUT`/`GIT_CANCELLED` as for other read-only Git operations.
- History operations share `OperationRegistry`: `TOO_MANY_OPERATIONS`, `OPERATION_NOT_FOUND`, `OPERATION_ALREADY_FINISHED` retain their existing semantics.
- No OIDs, revisions, raw ref names, offsets, format strings, argv or environment variables are accepted from the frontend.

## Stage 5.4 / 5.4.1 — History Read-Only Extensions & Hardening

No new public history error codes were introduced by Stage 5.4 or Stage 5.4.1; the mapping table above remains authoritative.

- Page requests with an omitted/different filter, or mismatched `search`/`path` presence or value, return `HISTORY_REQUEST_INVALID` before consuming the single-use cursor. A valid path with no matching commits returns an empty page rather than any parse error.
- Stage 5.4.1 explicitly tests all `History*` mappings for exact code/category/message/retryable, safe details and absence of accidental `INTERNAL_ERROR` collapse; IPC protocol remains `4`.