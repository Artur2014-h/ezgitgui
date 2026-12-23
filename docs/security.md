# ezgitgui — Security Rules (Stage 1–4)

## Git CLI Security (Stage 4 — Changes and Diff)

- Git is invoked only in Rust Infrastructure via `std::process::Command::new("git")`; no shell (`cmd /C`, PowerShell, `sh -c`), no raw frontend `argv`.
- Typed `GitCommand` builder is mandatory; user paths are passed only after validation and `--`.
- Required status flags: `--literal-pathspecs`, `-c core.fsmonitor=false`, `-c status.renames=true`, `status --porcelain=v2 -z --untracked-files=all`.
- Required diff flags: `--literal-pathspecs`, `-c core.fsmonitor=false`, `diff --no-ext-diff --no-textconv --no-color --find-renames --unified=3 [--cached] -- <path> [<old_path>]`.
- Controlled environment: `GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0`, `GIT_PAGER=cat`; external fsmonitor/diff/textconv programs disabled. `PATH` is inherited from the parent environment for executable lookup, so the current threat model trusts the parent environment/installed Git; this is not an isolation boundary against a compromised user environment.
- `RepoPath`: relative only; absolute/drive-relative/UNC/`..`/`.`/NUL/control characters rejected; normalized `/`. Symlinks escaping repository root are never read. Invalid UTF-8 content is Binary; invalid UTF-8 filename returns `GIT_UNSUPPORTED_ENCODING` (no lossy conversion). Synthetic untracked diff rejects symlinks, Windows junctions/reparse points and non-regular files; uses canonical root, component metadata checks, Windows `FILE_FLAG_OPEN_REPARSE_POINT`, handle metadata and `(length, modified)` snapshots (TOCTOU cannot be eliminated absolutely and is documented honestly).
- Repository root marker (`RepositoryRoot`): canonicalizes the existing directory and checks existence of `<root>/.git`, accepting both a `.git` directory and the `.git` file marker used by worktrees/submodules. The entry type (including possible symlink/reparse forms) is not classified separately and `.git` contents are never read by `RepositoryRoot`. This is an accepted threat-model boundary: Git CLI itself validates the repository, `.git` data is never sent to the frontend, and untracked-file reads still enforce canonical containment and no-follow/symlink/reparse checks. Any future feature that reads `.git` directly requires separate marker hardening.
- Bounded process execution: timeout 10s, diff stdout 2 MiB, stderr 64 KiB, untracked file 1 MiB, max diff lines 100 000, max parallel Git operations 4, status stdout 8 MiB; stdout/stderr read in parallel; kill + wait on cancellation/timeout/limit with bounded 1s cleanup wait; no orphan child processes. The timeout budget starts before spawn and reader-thread setup and is enforced in the wait loop as soon as the child exists. OS process spawn itself is a blocking call and cannot be interrupted by the timeout; if spawn blocks, the timeout is applied only once control returns to the loop.
- Cancellation uses `operationId` (decimal string, process-unique monotonic `u64`, not authorization) + `AtomicBool` token; late results of cancelled operations are never shown; registry entries expire after TTL. Completion TTL 5 minutes, max 16 completed entries, 16 MiB result budget; active operations are never evicted. OperationRegistry is the single application-wide admission control (`MAX_PARALLEL_OPERATIONS = 4`, fail-fast `TOO_MANY_OPERATIONS`, no unbounded queue); adapter has no second limiter. Terminal state is set once; state/result storage is bounded and cleaned opportunistically without polling.
- Expected cancellation outcomes (`GIT_CANCELLED`, `OPERATION_ALREADY_FINISHED`, `OPERATION_NOT_FOUND`) are classified as benign and logged at debug level in application/command/runner paths so they do not create false alarms. Unexpected failures still log at warn/error level; cleanup failures and real process errors are never hidden.
- IPC commands `git_start_status`, `git_start_file_diff`, `git_get_operation`, `git_cancel_operation` accept only request DTOs with `deny_unknown_fields`; operationId is parsed as a validated decimal string; shutdown state rejects new operations. Operation events (`git-operation-updated`) are emitted only after state updates, never carry result/diff content, and emission failure does not roll back state. Frontend receives safe `AppError` codes only; cleanup failures and raw technical causes remain in Rust diagnostics.
- Shutdown order: forbid new Git operations, cancel active operations, await bounded shutdown (`10s` policy), collect cleanup diagnostics, then continue existing Database Actor shutdown, and release the Single-Instance Guard only after `run_inner` returns. Unconfirmed Git shutdown is reported as Unconfirmed (exit code 1) rather than claimed successful.
- Frontend never receives stderr, Git commands, absolute internal paths or stack traces; errors use safe `AppError` codes.
- Known performance notes (not correctness/security defects, not redesigned): `OperationRegistry::get_operation` clones the snapshot under the registry mutex, DTO conversion copies strings, `git_get_operation`/`git_cancel_operation` are synchronous Tauri commands, and event publication runs while the registry mutex is held. Dev runtime smoke with 10 000-file status and a 400-line/wide diff observed low-millisecond command durations and no UI freeze; this is indicative only, not a production benchmark or proof against all contention.

## Tauri permissions and CSP

- `src-tauri/capabilities/default.json` keeps only `core:default` on the `main` window; no plugin/system permissions are added without documented need.
- `src-tauri/tauri.conf.json` keeps strict CSP: `default-src 'self'`, `object-src 'none'`, `frame-src 'none'`, `base-uri 'self'`, `form-action 'none'`; no remote content or `unsafe-eval` in production.
- Frontend receives no filesystem/SQL access. All database operations go through typed IPC commands and the Tauri-managed `AppState`/application services.

## IPC boundary

- Commands use command-specific request/response DTOs; request DTOs use `#[serde(deny_unknown_fields)]` for Settings/Diagnostics and all Stage 4 Changes request DTOs (`StartGitStatusRequest`, `StartGitFileDiffRequest`, `GetOperationRequest`, `CancelOperationRequest`, plus `SettingsDto`/`UpdateSettingsRequest`). A universal rule for future DTOs remains Open.
- `GetAppInfoResponse` omits the absolute internal `data_dir`; paths remain backend-only.
- No `Database` handle, `rusqlite::Connection`, application internals or `AppError` diagnostics are exposed directly to IPC.
- All command failures use the unified `AppError` envelope; technical causes stay in Rust tracing/`OutputDebugStringW` diagnostics.
- Stable error categories and codes are documented in `docs/error-codes.md`.

## Frontend diagnostics

- Only `report_frontend_diagnostic` is accepted; no arbitrary frontend log-file writes.
- Fixed level and component enums, operation format/length, message length, optional allow-listed error code.
- Default rate limit: 20 accepted diagnostics per 60 seconds.
- Sanitization is a line-based heuristic policy shared by the frontend sender and the Rust backend; it is not a guarantee for arbitrary free-form text. Never send secrets in diagnostics.
  - Authorization headers (case-insensitive): `Authorization: Bearer <value>`, `Authorization: Basic <value>`, `authorization=bearer <value>`, `Proxy-Authorization: ...`; any value after the header separator is replaced and the rest of that line is redacted.
  - Cookies: `Cookie: ...`, `Set-Cookie: ...`, including multiple cookies on one line; the header value through end of line is redacted.
  - Sensitive key assignments with `:` or `=` and optional spaces around the separator: keys containing `token`, `password`, `passwd`, `secret`, `api_key`, `apikey`, `authorization`, `cookie`, or `credential` (for example `token: ...`, `token = ...`, `api_key: ...`, `access_token: ...`, `refresh_token: ...`); the value token or quoted value is replaced with `[REDACTED]`.
  - Known GitHub token prefixes (`ghp_`, `github_pat_`, `gho_`, `ghu_`, `ghs_`, `ghr_`): whole token replaced with `[REDACTED]`.
  - Absolute paths: Windows drive paths (`C:\...`, `C:/...`), UNC (`\\server\...`, `//...`) and POSIX paths (`/home/...`) are replaced with `[path]`. Quoted or bracketed paths (including spaces) are redacted as one unit; an unquoted absolute path redacts through the end of the line so partial path components cannot leak.
  - Stack-trace lines (`at `, `File "`, `stack trace`, `traceback`) are dropped; messages are truncated to 1024 characters after sanitization.
- Limitations: heuristic sanitization may not recognize unknown or malformed secret formats, secrets split across lines, or encodings outside the supported list. Raw messages are never logged before sanitization; sanitized diagnostics are written through existing Rust `tracing`. Tests cover supported forms and safe-text preservation without using real secrets.

## Database and filesystem safety

- Canonical DB `easygit.db`, WAL/SHM, backup and recovery artifacts are never automatically deleted, restored or overwritten by migration/startup failure paths.
- Database Actor connection ownership remains exclusively in the worker OS thread; shutdown uses `ShutdownReport` and never reports `Closed` without confirmed connection close and worker completion.
- Single-Instance Guard (`single_instance.rs`) and its Windows mutex model/ACL are unchanged.

## Generated contracts

- `ts-rs` is the only Rust → TypeScript generator; generated files live in `src/types/generated/`.
- A Rust test verifies generated TypeScript matches the Rust DTO contract; generated files are not edited manually.
