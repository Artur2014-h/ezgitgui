# ezgitgui — Roadmap

> Отметка `[x]` ставится только по проверенному результату. Черновые файлы Stage 1 не считаются завершёнными пунктами. Все 12 этапов и их состав сохраняются.

| Этап | Название | Статус |
|---|---|---|
| Stage 0 | Product Architecture | Completed |
| Stage 1 | Foundation | Completed (Stage 1 scope) — Backend Foundation, IPC/events/diagnostics and React frontend completed; subsequent progress tracked under their stages |
| Stage 2 | Git Core | Planned |
| Stage 3 | Repository Manager | Planned |
| Stage 4 | Changes and Diff | 4.0 Architecture Freeze, 4.1 Domain, 4.2 Git Infrastructure Foundations, 4.3 Git Status & Diff Parsing, 4.4 Git Changes Integration, 4.5 Operation Management, IPC & Error Mapping, 4.6 React Frontend Changes UI, 4.7 Git Changes Frontend Performance Optimization (authorized frontend-only scope), 4.7.1 Tauri Event Integration Fix, 4.7.2 Independent Scrolling for Changes Panels, 4.8 Integration, Quality & Security Hardening and 4.10 Production Blockers Remediation (F-01–F-06 within allowed scope) completed; Stage 5.1 Write Infrastructure + Hardening H1–H5 completed as infrastructure-only foundation (не Git write/remote feature completion): additive recovery journal migrations v2/v3 via Database Actor, SQL/DB resolution invariants, validated `GitProcessSpec`/controlled env, safeguarded Job Object launcher/private `ProcessConfirmation`, bounded startup local inspection/`RecoveryService` admission states, fail-closed durable completion; Stage 5.2 Local Git Write Operations completed for Stage/Unstage/Commit (IPC v2, recovery integration, frontend controls); Discard deferred (not implemented); later Stage 5 read-only extensions and manual recovery resolution are tracked in Stage 5 rows below; Stage 6+ pending |
| Stage 5 | Commit Graph | Local write foundation/manual resolution and read-only history: Stage 5.2 Stage/Unstage/Commit (Discard deferred/NOT IMPLEMENTED), Read-Only Commit Graph & History Foundation (5.3.1–5.3.7), History Read-Only Extensions (5.4: bounded commit body/details, bounded metadata search, literal path history, snapshot-scoped read-only commit diff, IPC protocol v4) and Stage 5.4.1 Bugfix & Hardening (F-01–F-04: empty path-history handling, strict snapshot context matching, History error mapping tests, documentation sync) completed; custom SVG graph, virtualization, EN/RU, read-only navigation; Stage 5 Final Closure not performed; mutating graph actions, remote/GitHub, Repository Manager and Stage 6+ not started; real GUI/Tauri/WebView2 and Windows VM runtime smoke remain `UNVERIFIED` |
| Stage 6 | Advanced Git Operations | Planned |
| Stage 7 | Remote Operations | Planned |
| Stage 8 | Advanced Tools | Planned |
| Stage 9 | GitHub Authentication and API | Planned |
| Stage 10 | GitHub Workspace | Planned |
| Stage 11 | Analytics and Polish | Planned |
| Stage 12 | Testing, Security and Release | Planned |

## Stage 1 — Foundation

- [ ] Документация Stage 0 и ADR в репозитории *(исторический Stage 0 documentation reconciliation — completed; final consistency audit passed 2026-12-22 относится к тому срезу; текущая документация Stage 5.1 H1–H5 требует отдельной повторной сверки; файлы ADR и `docs/adr/` отсутствуют — требуется отдельное разрешение)*
- [ ] Инициализация Tauri 2 + React + TypeScript + Vite
- [ ] Rust backend: errors, logging, SQLite actor + migrations
- [ ] IPC foundation (`app_get_info`, `settings_get`, `settings_update`)
- [ ] App shell (Sidebar, Topbar, Content, StatusBar)
- [ ] Design system foundation (tokens, themes, primitives)
- [ ] i18n (en/ru), Simple/Advanced Mode, Settings page
- [ ] Тесты Rust + frontend, проверки fmt/clippy/tsc/eslint/build

## Stage 2 — Git Core

- [ ] Git executable detection
- [ ] GitAdapter (интерфейсы по областям ответственности) + CliGitEngine
- [ ] Repository discovery, status, init, clone
- [ ] Git error handling, integration tests

## Stage 3 — Repository Manager

- [ ] Repository list, add, clone, recent, favorites, details, switching

## Stage 4 — Changes and Diff

- [ ] Working tree, staged/unstaged, Diff Viewer, file/hunk staging, discard, commit
  - Stage 4.6 completed: frontend review UI (repository path input, ChangesPage/ChangesFileList, Unified/Side-by-side DiffViewer, staged/unstaged/untracked viewing, i18n/styles/tests). Stage 4.7 authorized frontend-only performance optimization completed: stale operation cancellation, StrictMode/focus/visibility/event-order fixes, memoized and virtualized ChangesFileList. Stage 4.7.1 Tauri event integration fix completed: canonical event names `settings-updated`/`git-operation-updated`, cancellation race hardening, repository path/`.git` file worktree verification. Stage 4.7.2 independent scrolling completed: fixed-height Changes layout with separate scroll containers for file list and diff viewer. Stage 4.8 Integration, Quality & Security Hardening completed: diagnostics sanitizers (Authorization/Cookie/assignments/paths), operation lifecycle cleanup ordering, ARIA table semantics, heights pruning, runner timeout budget, benign cancellation logging, documentation sync and real Tauri dev WebView runtime smoke. Stage 4.10 Production Blockers Remediation completed within allowed scope: fail-closed recovery/zero-byte DB gate (`StartupMode::FirstLaunch` only), early startup diagnostics via `OutputDebugStringW` + sanitized bootstrap log, exclusive backup temp with separated cleanup errors, deterministic Git executable discovery, `panic = "unwind"` release profile and release documentation; native Windows error dialog, signing/updater/WebView2 policy and clean-VM verification remain Open/NOT VERIFIED. Stage 5.2 реализует explicit-file Stage/Unstage/Commit и IPC v2; Discard отложен; hunk staging и remote не реализованы. Stage 5.1 Write Infrastructure + Hardening H1–H5 completed as infrastructure-only foundation: recovery journal migrations v2/v3 and SQL/DB invariants through Database Actor, CSPRNG/job names, validated `GitProcessSpec`/controlled environment, private Job Object launcher/private `ProcessConfirmation` (trust via crate + DB validation), bounded startup local inspection/`RecoveryService` admission states, fail-closed durable completion; Stage 5.1 H1–H5 — infrastructure hardening, не Git write/remote feature completion; `RecoveryService`/`DurableLauncher` подключены к production write IPC Stage 5.2 (Stage/Unstage/Commit); Discard отложен; remote commands не подключены. Автоматическая терминация orphan Job при startup остаётся **OPEN** (текущая policy: bounded inspection, confirmation при достаточных доказательствах, иначе блокировка, без auto-kill); manual resolution для ambiguous Push/Pull/AliveOutsideJob обязательна и не реализована; единый `UNVERIFIED` checklist — в `PROGRESS.md`. UI/IPC write commands Stage/Unstage/Commit добавлены (IPC v2); Discard отложен. Commit Graph roadmap placement остаётся OPEN.

## Stage 5 — Commit Graph

- [ ] History, interactive graph, branches/tags/HEAD, filters, search, virtualization
  - **Stage 5.3 Read-Only Commit Graph & History Foundation (5.3.1–5.3.7) completed (historical baseline):** local-only `refs/heads/*`/`refs/tags/*`/HEAD history, strict parser/limits, backend-owned immutable snapshots (page 100 default/max 200, max 2000 commits, max 512 refs, 8 snapshots LRU, TTL 5 min idle, opaque 256-bit single-use cursors, stale-ref fail-closed), IPC protocol v3 (`git_start_history`, `GetOperationResponse.historyResult`), History tab between Changes and Git Operations with custom SVG lane graph, virtualization, HEAD/all-local-refs/branch/tag filters, metadata-only commit details; no remote-tracking refs, no `--all`, no commit diff/patch or search at that stage. Stage 5.4 read-only extensions are documented below; interactive/mutating graph operations remain unimplemented; real GUI/Tauri runtime remains `UNVERIFIED`.

## Stage 6 — Advanced Git Operations

- [ ] Branches, merge, rebase, cherry-pick, revert, reset, conflicts, stash, tags, reflog, bisect

## Stage 7 — Remote Operations

- [ ] Remotes, fetch, pull, push, upstream, ahead/behind, auth errors

## Stage 8 — Advanced Tools

- [ ] Integrated Terminal (ConPTY), worktrees, submodules, hotkeys, performance

## Stage 9 — GitHub Authentication and API

- [ ] GitHub App Device Flow, credential storage, API client, rate limits, repositories, Dashboard

## Stage 10 — GitHub Workspace

- [ ] Pull Requests, Reviews, Issues, Comments, Actions, Notifications, Releases, Search

## Stage 11 — Analytics and Polish

- [ ] Repository analytics, themes, localization, accessibility, UX polish

## Stage 12 — Testing, Security and Release

- [ ] Full testing, security audit, performance, Windows 10/11, CI/CD, installer, docs, release

## Stage 5.2 — Local Git Write Operations (implemented scope)

- **Completed:** 5.2.0 Contracts & Domain Models; 5.2.1 Repository Identity, Admission & Recovery Integration; 5.2.2 Stage/Unstage; 5.2.4 Commit; 5.2.5 IPC protocol v2 & frontend write controls; 5.2.6 Final Recovery & Security Verification (automated scope).
- **Deferred / not implemented:** 5.2.3 Discard is intentionally omitted because of unresolved TOCTOU overwrite risk around `git restore --worktree`; needs separate security design and explicit owner risk acceptance. Stage All is not implemented.
- **Verification status:** automated Rust/frontend checks are recorded in `PROGRESS.md`; real Windows crash/restart, `KILL_ON_JOB_CLOSE`, fallback Job assignment, real Tauri startup with unresolved journal and real signing/GCM/browser/hooks runtimes remain `UNVERIFIED`. Stage 4.11 is not created. Remote/Fetch/Push/Pull, full Recovery UI/first-run and Stage 6+ remain pending; explicit manual recovery resolution was added in Stage 5.2.7 below.

## Stage 5.2 follow-up — UI Navigation & Git Process Window Fix (completed)

- Persistent top repository context bar, dedicated Git Operations tab (Stage/Unstage/Commit), Changes review-only, localized EN/RU, and Windows `CREATE_NO_WINDOW` suppression for read-only Git and Job Object write launch paths. Backend write behavior/Discard status unchanged; real GUI window-visibility check remains `UNVERIFIED`.

## Stage 5.2 follow-up — Recovery Admission Reconciliation, Select All & Navigation Order (completed)

- **Recovery admission:** fixed stale blocked/uncertain/recovering projection reconciliation against the authoritative durable journal, pre-journal request-failure reservation leak, and pre-reservation reconciliation for new writes; H4 still keeps genuine unresolved launch-failure entries blocked (no auto-resolve/replay, no fake confirmation). Existing local unresolved entry remains blocked pending separate proof/manual resolution; manual recovery UI remains Open.
- **UI:** Select All is UI-only with partial/indeterminate state, list-change reactivity and operation-eligible filtering; tab order is Changes → Git Operations → Settings → About; Recovery messages are localized EN/RU without raw enum names and never auto-retry.
- **Verification:** Rust **333 unit + 19 integration**, frontend **20 files / 136 tests**, typecheck/lint/build/check/clippy/fmt passed; real Windows/Tauri runtime scenarios remain `UNVERIFIED`.

## Stage 5.2 follow-up — Recovery Startup Inspection & Select All Header (completed)

- **Startup inspection:** fixed silent skip of confirmed launch-failure entries; added explicit NotCreated launch-failure assessment, fail-closed insufficient-evidence handling, counted skipped ineligible entries, job_name binding for new launch-failure confirmations. Valid launch-failure entries still remain blocked under H4 `launch_failure_never_resolves`; old entry remains blocked (no auto-resolve, no journal edit). Proposed manual resolution contract documented.
- **Select All:** moved to `Changed files / Изменённые файлы` header; UI-only checked/indeterminate/unchecked, list-reactive, eligible paths only, responsive wrap; no Git side effects.
- **Verification:** Rust **337 unit + 19 integration**, frontend **20 files / 137 tests**, all fmt/check/clippy/typecheck/lint/test/build passed; isolated-LocalAppData startup smoke showed `inspected=1`, `launch_failures_blocked=1`. Visual GUI/release smoke remain `UNVERIFIED`.

## Stage 5.3 — Read-Only Commit Graph & History Foundation (completed implementation scope)

- **Backend:** Domain history types/limits/validation; strict `for-each-ref` and fixed-format `git log -z` parsing/Typed GitCommand builders; `HistoryService` with backend-owned immutable snapshots (TTL 5 min idle, 8 snapshots LRU, 256-bit opaque single-use cursors, stale refs before/after log fail-closed, max 2000 commits, max 512 refs); existing `OperationRegistry` remains the sole limiter/admission gate; no Recovery/DurableLauncher/Database Actor/write API usage; SQLite schema/migrations v1–v3 and `single_instance.rs` unchanged.
- **IPC:** protocol version 3; `git_start_history` with validated request (`repositoryPath`, optional filter/pageSize/snapshotId/cursor, `deny_unknown_fields`), `GetOperationResponse.historyResult`; safe history error codes; ts-rs bindings generated.
- **Frontend:** typed history service/guards, `useGitHistory` with stale guards/cancellation/pagination, new **History / История** tab in order Changes → History → Git Operations → Settings → About, toolbar filters (HEAD / All Local Refs / local branch / local tag), custom SVG lane graph (no external graph/UI library), virtualized list, commit details (metadata only, no diff), EN/RU i18n.
- **Checks:** Rust fmt/check/clippy/tests and frontend typecheck/lint/tests/build passed (final counts in `PROGRESS.md`); integration tests cover local refs/filters/pagination/no-mutation and unborn repository. Real Windows GUI/Tauri runtime and existing Stage 5.1/5.2 `UNVERIFIED` runtime checklist remain `UNVERIFIED`; no commit/push.

## Stage 5.4 — History Read-Only Extensions (completed implementation scope)

- **Implementation:** bounded `HistoryCommitDto.body` (16 KiB), bounded in-memory search (256 bytes; subject/body/author/committer metadata; ≤2000 captured commits), validated literal `RepoPath` path history, snapshot-scoped read-only commit diff (`git_start_commit_diff`, `GetOperationResponse.commitDiffResult`), fixed first-parent/root `git diff-tree` semantics with existing 2 MiB/100k/timeout/cancellation and Diff parser limits; IPC protocol 4; generated bindings; History toolbar search/path, body details, `useCommitDiff`/CommitDiffPanel, EN/RU; no mutating graph actions/working-tree changes.
- **Deferred/out of scope:** Discard remains NOT IMPLEMENTED pending separate TOCTOU security design/owner risk acceptance; Repository Manager, full Recovery UI/first-run, remote/GitHub and Stage 6+ not started; `single_instance.rs`, Recovery migrations/triggers and canonical DB/WAL/SHM/backup unchanged.
- **Verification:** automated checks recorded in `PROGRESS.md`; real Tauri/WebView2 GUI runtime and Stage 5.1/5.2 Windows VM restrictions remain `UNVERIFIED`.
- **Stage 5.4.1 Bugfix & Hardening (F-01–F-04) completed:** successful empty `git log` for validated tips/path with no matches returns an empty snapshot/page (never `HistoryParse`/`GIT_OUTPUT_INVALID`); non-empty malformed/oversized output still fails strict parser/runner; page requests require strict `Option` equality for stored filter/search/path presence and value before consuming cursor (mismatch `HISTORY_REQUEST_INVALID`); History error mapping test covers all `History*` variants with exact safe code/category/message and no `INTERNAL_ERROR` collapse; active documentation synchronized. IPC remains protocol 4; no new commands/operations/migrations/Recovery changes; Discard remains deferred/NOT IMPLEMENTED; Stage 5 Final Closure and Stage 6+ not started; runtime remains `UNVERIFIED`.

## Stage 5.2.7 — Manual Recovery Resolution (completed implementation)

- **Manual-only flow:** strict typed evidence, dedicated atomic Database Actor operation, read-only double-snapshot baseline/identity verification, repository-scoped manual reservation/orchestration, safe IPC issues/command/reason codes and explicit Git Operations Recovery UI with EN/RU. Only failed trusted-NotCreated Stage/Unstage/Commit entries with exact repository match can resolve; startup auto flow never resolves. Old entry remains blocked until explicit successful user inspection; runtime GUI/release/TOCTOU limitations documented in `PROGRESS.md`.
