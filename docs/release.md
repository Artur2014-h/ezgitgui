# ezgitgui — Release and Operations Guide

This document describes the **verified mechanics** of the current Windows/Tauri build and the remaining release decisions that are still **Open**. It does not by itself establish production readiness.

> Current implementation status: Stage 5.4 (History read-only extensions, IPC protocol `4`) and Stage 5.4.1 (F-01–F-04 bugfix/hardening) are implemented within the read-only scope. Stage 5 Final Closure is not performed, Stage 5 is not production-ready, Discard remains deferred/NOT IMPLEMENTED, and real Tauri/WebView2/clean-VM runtime checks remain `UNVERIFIED`. Sections below describing earlier stages are historical snapshots; see `PROGRESS.md` for the latest checks and unified `UNVERIFIED` checklist.

## 1. Scope and release decisions

Current application metadata comes from `package.json`, `src-tauri/Cargo.toml`, and `src-tauri/tauri.conf.json`:

- product name: `EasyGit`
- version: `0.1.0`
- identifier: `com.easygit.app` (legacy draft identifier; final decision is Open)
- data directory at runtime: `%LOCALAPPDATA%\EasyGit`
- database file: `%LOCALAPPDATA%\EasyGit\data\easygit.db`

The following decisions remain **Open** and must not be treated as approved release policy:

- package manager (`npm` is used by the current draft, lockfiles are present)
- final application identifier and data path/database name
- license
- minimum supported Windows, Rust, Node.js, Git, and WebView2 versions
- signing certificate/publisher/timestamp policy
- updater/update channel policy
- WebView2 installer/offline provisioning policy (`bundle.windows` is not configured)
- toolchain pinning beyond the currently observed workspace versions

## 2. Requirements for a release build

Observed workspace tool versions during Stage 4.10 (not an approved minimum-version policy):

- Windows 10/11 x64
- Rust/Cargo `1.100.1`
- Node.js `26.15.0`, npm `11.21.3`
- Git `2.56.1.windows.2` (required for Git Changes and read-only History; not required for app bootstrap/settings)
- Tauri 2 CLI and WebView2 runtime supplied by the platform or installer policy

`Cargo.toml` declares `rust-version = "1.92"` as package metadata; the approved minimum supported versions remain Open.

Install frontend dependencies using the selected package manager. With the current draft `npm` and lockfile:

```powershell
npm ci
```

Do not commit signing secrets or credentials. No signing/updater workflow is configured.

## 3. Build commands

Frontend verification:

```powershell
npm run typecheck
npm run lint
npm run test
npm run build
```

Rust verification:

```powershell
cargo fmt --manifest-path src-tauri/Cargo.toml --check
cargo check --manifest-path src-tauri/Cargo.toml --all-targets --features test-support
cargo test --manifest-path src-tauri/Cargo.toml --features test-support
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets --all-features -- -D warnings
```

Tauri production/release build (runs `beforeBuildCommand: npm run build` and embeds `frontendDist: ../dist`):

```powershell
npm run tauri build
```

Release profile intentionally preserves `panic = "unwind"`; Worker/Observer panic containment relies on unwind semantics. LTO, stripping, signing, and installer/WebView2 policy changes require explicit decisions.

Release artifacts are produced under `src-tauri/target/release/bundle/` (MSI/NSIS for the current `targets: "all"` configuration on Windows) and the release executable under `src-tauri/target/release/`. `dist/` is only the frontend production bundle, not a Tauri installer.

## 4. Windows installation and runtime prerequisites

- The application uses WebView2. The repository does not yet configure a `bundle.windows` installation policy; Tauri defaults and offline behavior must be verified for the chosen release policy.
- SQLite stores setting/application data under `%LOCALAPPDATA%\EasyGit`. Ensure the standard user can read/write that directory; restricted rights behavior should be tested on an isolated VM.
- Git Changes require a working Git executable. Resolution order is:
  1. approved well-known Git for Windows locations under `ProgramFiles`, `ProgramFiles(x86)`, and `LOCALAPPDATA\Programs`;
  2. absolute entries of inherited `PATH` in order.
  Only regular executable files are accepted; `.cmd`/`.bat` and relative paths are rejected. There is no UI/config setting for a custom executable path in Stage 4.10.
- If Git is absent or cannot be resolved, application startup and settings remain available; Changes reports the localized safe error with code `GIT_EXECUTABLE_NOT_FOUND` and does not expose `PATH` or absolute executable paths.

## 5. Startup failures and diagnostics

Database startup runs before Tauri App creation (S1). If startup fails, the process exits with code `1` without creating a Tauri window. Early failures are written to:

- Windows debugger via `OutputDebugStringW`;
- a sanitized persistent bootstrap log at `%LOCALAPPDATA%\EasyGit\logs\startup-error.log` when that directory is writable;
- fallback `%TEMP%\EasyGit\startup-error.log` when the primary log directory cannot be opened.

Each bootstrap line contains `error_code=...` (`STARTUP_PATHS_FAILED`, `STARTUP_RUNTIME_DIRS_FAILED`, `STARTUP_LOGGING_FAILED`, `DB_STARTUP_FAILED`, `STARTUP_RECOVERY_JOURNAL_FAILED`, `TAURI_BUILD_FAILED`), `primary=...` and separate `cleanup[...]` fields. `cleanup` failures are recorded separately from the primary startup error and `cleanup.other` is not dropped. User-facing diagnostic text is sanitized (secrets/absolute paths are redacted). A native Windows error dialog is **not** shown because no additional Windows API feature/dependency was authorized in Stage 4.10; this remains a documented limitation.

## 6. Database backup, recovery, and manual handling

- SQLite runs through the Database Actor with WAL, `synchronous=FULL`, `foreign_keys=ON`, `busy_timeout=5000`, and `wal_autocheckpoint=1000`.
- Before migrating an existing valid database version, a verified backup is written to `%LOCALAPPDATA%\EasyGit\backups\easygit.db.bak-*`. Temporary backup files are created exclusively for the current attempt; verified backups survive migration failure. Stage 5.1 adds additive recovery journal migrations v2 (`operation_recovery_journal`) and v3 (`0003_recovery_verification.sql`, process/recovery evidence + SQL invariants; legacy v2 resolved rows converted fail-closed to blocked/unknown), using the existing migration runner and backup flow.
- `recovery.json`, `recovery.json.tmp`, `data.failed-*`, `data.restore-*`, and `data.corrupt-*` cause fail-closed startup. The database is not opened or changed automatically.
- Existing zero-byte `easygit.db` and existing non-initialized empty databases are blocked and preserved. Existing databases with valid old schemas migrate with backup; corrupt/too-new databases stop with a safe error.
- Canonical `easygit.db`, WAL/SHM, published backups, stale temp files, and recovery artifacts are never automatically deleted or restored. Manual recovery/cleanup requires an explicit user decision; the full first-run marker/state machine and recovery UI remain Open.

## 7. Release verification status

Historical Stage 5.1 Hardening H1–H5 actual verification (2026-12-23):

- Rust only (backend-only hardening; frontend not modified): `cargo fmt --check`, `cargo check --all-targets --features test-support`, `cargo test --features test-support` (**300 unit + 19 integration**), `cargo clippy --all-targets --all-features -- -D warnings`, `cargo clippy --all-targets -- -D warnings` — passed. Frontend checks, Tauri/release build and release smoke were not rerun in H1–H5; current runtime/UNVERIFIED checklist is in `PROGRESS.md`.
- `NOT RUN`/`UNVERIFIED` in this hardening pass: frontend typecheck/lint/test/build, `npm run tauri build`, release runtime smoke, real crash/restart Job recovery, `KILL_ON_JOB_CLOSE` at abnormal application termination, minimum supported Windows version, fallback `AssignProcessToJobObject` failure path, real Tauri startup with unresolved recovery journal, GCM runtime, browser authentication runtime, hooks runtime, signing runtime, power loss, and kernel crash. Rust unit/integration checks and observation of `PROC_THREAD_ATTRIBUTE_JOB_LIST` only on the current Windows environment are not proof of real crash recovery or of behavior on all supported Windows versions. See the unified Stage 5.1 checklist and Open decisions in `PROGRESS.md`.
- **Historical Stage 5.1 note (2026-12-23; at that time Stage 5.2 had not started):** Stage 5.1 H1–H5 was infrastructure hardening only; `DurableLauncher`/`RecoveryService::begin_durable_launch` admission/launch API was not yet connected to production IPC/write/remote commands and Stage 5.2 had not started at that point. Stage 5.2 local writes and Stage 5.2.7 manual recovery resolution were implemented later (see below); remote commands remain unimplemented. Automatic orphan Job termination at startup remains **OPEN** (current startup policy: bounded inspection, confirmation only with sufficient evidence, otherwise blocked/Unknown; no automatic kill); manual resolution for ambiguous Push/Pull/AliveOutsideJob remains mandatory and unimplemented, while the separate explicit manual flow for failed trusted NotCreated Stage/Unstage/Commit entries is implemented in Stage 5.2.7.

Stage 4.10 actual verification (2026-12-23):

- Rust: `cargo fmt --check`, `cargo test --features test-support` (240 unit + 19 integration), `cargo clippy --all-targets --all-features -- -D warnings`, `cargo clippy --all-targets -- -D warnings` — passed.
- Frontend: `npm run typecheck`, `npm run lint`, `npm run test` (16 files / 119 tests), `npm run build` — passed.
- Release build: `npm run tauri build` — passed; produced `src-tauri/target/release/easygit.exe` (13,270,528 bytes), `bundle/msi/EasyGit_0.1.0_x64_en-US.msi` (4,878,336 bytes), `bundle/nsis/EasyGit_0.1.0_x64-setup.exe` (3,399,729 bytes). Tauri emitted a non-blocking warning for the existing Open `com.easygit.app` identifier; Rust release compilation succeeded without warnings.
- Release runtime smoke with isolated temporary `LOCALAPPDATA`: first launch stayed running, created `EasyGit\data\easygit.db` (4096 bytes) plus WAL/SHM and a rolling log file, and exited `0` after graceful window close; with `EasyGit\recovery.json` the process exited `1`, did not create `data`, preserved the marker, and wrote sanitized `logs\startup-error.log`; with an existing zero-byte `EasyGit\data\easygit.db` plus WAL/SHM sentinels the process exited `1`, preserved DB bytes (0) and WAL/SHM, and wrote sanitized bootstrap diagnostics. Isolated temp data was removed afterward.
- `NOT VERIFIED`: clean Windows 10/11 VM installation/upgrade/uninstall of MSI/NSIS, signing/Authenticode, updater, WebView2 offline provisioning, native error dialog, Playwright/tauri-driver E2E, production behavior under permission-denied/corrupt-disk conditions beyond unit tests.
- Open release decisions remain Open: package manager, final identifier/data path/DB name, license, minimum versions, signing/updater/WebView2 policy, toolchain pinning.

A successful frontend build or `npm run tauri build` is not equivalent to verified clean-VM installation, signing, updater behavior, or production readiness.

## Stage 5.2 — Local Git write operation notes

- At Stage 5.2, IPC protocol version was `2`; the current protocol version is `4` per Stage 5.4/5.4.1 below. Frontend/backend must match the version handshake before using write or history commands.
- Implemented local writes: explicit-file Stage (tracked modified/deleted and explicitly selected untracked regular files), existing-HEAD Unstage, and staged-only Commit. Discard and Stage All are not available.
- Local write timeout is 60 seconds via the existing `LocalWrite` profile; hooks and Git-config signing remain enabled. Commit message input is limited to 64 KiB and passed via stdin.
- Write admission is exclusive per common Git directory; different repositories can proceed independently up to the existing global limit of 4 active operations. A blocked/uncertain repository must not be retried as if the result were unknown success; restart reads the recovery journal fail-closed.
- Shutdown does not gracefully close the Database Actor while write operations remain unconfirmed; the app exits 1 and leaves canonical database files untouched.
- Windows runtime scenarios not exercised by automated unit/integration tests remain `UNVERIFIED`: real crash/power loss/kernel restart Job recovery, `KILL_ON_JOB_CLOSE` abnormal-exit behavior, fallback `AssignProcessToJobObject`, real Tauri startup with unresolved recovery entries, actual signing/GPG/SSH/hook agents and Windows reparse-permission combinations.

## Recovery admission reconciliation and UI follow-up notes

- Local write admission now reconciles stale blocked/uncertain/recovering projections only against the authoritative durable recovery journal before serving/starting writes; at that follow-up point an existing genuine unresolved launch-failure entry still kept the repository blocked (no auto-resolve/replay/retry, no fake confirmation). Explicit manual recovery resolution was later added in Stage 5.2.7 below; full recovery UI/first-run state machine remain unimplemented. The Git Operations UI includes a UI-only Select All next to the `Changed files / Изменённые файлы` header (partial/indeterminate aware, eligible files only, responsive wrap; never triggers Git writes), tabs render Changes → Git Operations → Settings → About, and Recovery messages are localized EN/RU without raw admission enum names. Automated checks are recorded in `PROGRESS.md`; real Windows/Tauri runtime and release smoke remain `UNVERIFIED` until separately run.

## Recovery startup inspection & Select All header follow-up notes

- Startup recovery now assesses confirmed `not_created` launch-failure entries (`launch_failure_verification_required`) instead of silently skipping them, validates trusted confirmation/journal evidence, fails closed when evidence is insufficient, and keeps launch failures blocked (no auto-resolve). Isolated temp-LOCALAPPDATA runtime smoke with a copied unresolved journal logged `unresolved_entries=1 inspected=1 confirmed=0 skipped=0 inspection_errors=0 launch_failures_blocked=1`; the genuine old entry remains blocked pending a future explicit manual-resolution contract. Visual GUI/banner, Select All interaction, hidden console windows and release Tauri smoke remain `UNVERIFIED`.
- Select All moved from `WriteActionsPanel` to the `Changed files` header via `ChangesFileList` `headerAction`; UI-only behavior and Git Operations/Changes separation are unchanged.

## Stage 5.2.7 — Manual Recovery Resolution release notes

- Manual-only resolution flow supports only failed trusted `not_created`/`no_process_created` Stage/Unstage/Commit entries with complete exact baseline and canonical repository/worktree match; backend performs two bounded read-only snapshots, strict typed evidence validation, atomic Database Actor resolution and repository-scoped manual reservation. Startup remains auto-resolve-free; lock/mismatch/unsupported/legacy cases remain blocked.
- IPC adds safe recovery issues to repository state, `git_resolve_manual_recovery` command (only path + recoveryId), safe reason codes and localized Git Operations inspect/action/status UI with no automatic invocation/retry. Existing protocol version remains 2; generated TS updated via ts-rs. Old unresolved entry remains blocked until explicit inspection succeeds; residual external TOCTOU and real Windows GUI/runtime/release smoke remain `UNVERIFIED`.

## Stage 5.4 — History Read-Only Extensions release notes

- IPC protocol is `4`; new bounded search/path fields on `git_start_history`, bounded commit body, `git_start_commit_diff` snapshot-scoped read-only diff and required nullable `commitDiffResult` are additive frontend/backend contract updates. Generated TS bindings are regenerated through ts-rs.
- All History extensions remain read-only: no working tree/index mutation, patch apply, remote refs, graph mutating actions, auto retry or automatic recovery resolution. Commit diff uses first-parent/root semantics with fixed Git args and existing output/timeout/cancel limits. Discard remains deferred.
- Automated checks are recorded in `PROGRESS.md`; real Tauri/WebView2 GUI runtime, Windows Job Object/crash/restart/signing/GCM/hooks, clean VM installer/upgrade/uninstall and WebView2 provisioning remain `UNVERIFIED`/`NOT VERIFIED`.

## Stage 5.4.1 — Bugfix & Hardening release notes

- **F-01:** successful empty `git log` for validated tips/path with no matches returns an empty snapshot/page; malformed/oversized non-empty output still fails strict parser/runner limits.
- **F-02:** page requests strictly match stored filter and optional search/path presence/value (`None` never matches `Some`); mismatch returns `HISTORY_REQUEST_INVALID` without consuming the cursor.
- **F-03:** explicit tests cover all `History*` public error mappings, categories, safe messages and absence of `INTERNAL_ERROR` collapse.
- **F-04:** active status/contract/release/security documentation synchronized with Stage 5.4/5.4.1; historical Stage 5.2 `not started` notes marked historical; Stage 5 is not declared production-ready.
- IPC protocol remains `4`; no new commands, operations, migrations, Recovery invariant changes, `single_instance.rs` changes or Discard implementation. Automated checks are recorded in `PROGRESS.md`; real Tauri/WebView2/clean-VM/Windows runtime validation and Stage 5 Final Closure remain `UNVERIFIED`/not performed.