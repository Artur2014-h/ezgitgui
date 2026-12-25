# ezgitgui

**Powerful Git. Simple Experience.**

ezgitgui — настольный Git-клиент для Windows 10/11, объединяющий простоту использования для начинающих и расширенные возможности для опытных разработчиков.

> Статус: архитектура Stage 0 утверждена; исторический Stage 0 documentation reconciliation — completed (final consistency audit passed 2026-12-22 относится к историческому срезу Stage 0; текущая документация Stage 5.4/5.4.1 синхронизирована в рамках Stage 5.4.1). **Stage 1 — Backend Foundation completed; Stage 2 — IPC Contracts, Events & Diagnostics completed; Stage 3 — React Frontend completed; Stage 4 — Changes and Diff: 4.0 Architecture Freeze, 4.1 Domain, 4.2 Git Infrastructure Foundations, 4.3 Git Status & Diff Parsing, 4.4 Git Changes Integration, 4.5 Operation Management, IPC & Error Mapping, 4.6 React Frontend Changes UI, 4.7 Git Changes Frontend Performance Optimization (authorized frontend-only scope), 4.7.1 Tauri Event Integration Fix, 4.7.2 Independent Scrolling for Changes Panels, 4.8 Integration, Quality & Security Hardening, 4.10 Production Blockers Remediation and Stage 5.1 Write Infrastructure + Hardening H1–H5, Stage 5.2 Local Git Write Operations (Stage/Unstage/Commit, IPC v2; Discard deferred), Stage 5.3 Read-Only Commit Graph & History Foundation (5.3.1–5.3.7, IPC v3), Stage 5.4 History Read-Only Extensions (body/search/path history, snapshot-scoped commit diff, IPC v4) and Stage 5.4.1 Bugfix & Hardening (F-01–F-04) completed; Stage 5 Final Closure and subsequent stages not started.** Проверки Stage 5.4.1 и актуальный единый `UNVERIFIED` checklist — в `PROGRESS.md`; real Windows GUI/Tauri runtime для History остаётся `UNVERIFIED`; Stage 5 не объявляется production-ready. Проверки Stage 5.1 (Hardening H1–H5): см. `PROGRESS.md`; Discard отложен (NOT IMPLEMENTED), remote команды, recovery UI и remote verification не реализованы; GCM/browser/hooks/signing runtime, real crash/restart и power loss/kernel crash остаются `UNVERIFIED` (future Windows runtime validation; отдельный этап не назначен) — актуальный единый checklist и Open decisions в `PROGRESS.md`. `RecoveryService`/`DurableLauncher` подключены к production write IPC Stage 5.2; автоматическая терминация orphan Job при startup — OPEN (текущая policy без auto-kill). Ранее выполненные Stage 4.10 frontend/release smoke проверки сохранены в `PROGRESS.md`. Single-Instance Guard прошёл Final Read-only Audit **PASS WITH NON-BLOCKING NOTES**; Stage 5.2 Stage/Unstage/Commit и IPC v2 реализованы; Discard отложен. Release/operations guide: [docs/release.md](docs/release.md).

## Возможности (Roadmap)

- Simple Mode и Advanced Mode
- Локальные репозитории, changes, diff, commit graph, ветки, merge/rebase, конфликты, remotes, stash, tags, worktrees
- Встроенный терминал (ConPTY)
- GitHub App + Device Flow: репозитории, Pull Requests, Reviews, Issues, Actions, Notifications, Releases, Search
- Аналитика репозитория, локализация English/Русский, темы Light/Dark/System

Полный план: [ROADMAP.md](ROADMAP.md). Архитектура и статусы решений: [ARCHITECTURE.md](ARCHITECTURE.md). Контекст и открытые вопросы: [PROJECT_CONTEXT.md](PROJECT_CONTEXT.md).

## Требования

- Windows 10/11
- Node.js (точная минимальная версия не утверждена)
- Rust (stable) и Cargo (точная минимальная версия не утверждена)
- Tauri 2 CLI
- Git (используется read-only Changes/Diff и History контурами; минимальная версия не утверждена)

Package manager не подтверждён: черновой каркас использует `npm` и `package-lock.json`.

## Разработка

Текущее состояние Stage 5: Stage 5.1/5.2 local writes, Stage 5.2.7 explicit manual recovery resolution для failed trusted NotCreated Stage/Unstage/Commit entries и Stage 5.4/5.4.1 read-only History extensions реализованы. `RecoveryService`/`DurableLauncher` подключены к production write IPC Stage 5.2 (Stage/Unstage/Commit); Discard отложен/NOT IMPLEMENTED; remote команды не подключены; автоматическая терминация orphan Job при startup остаётся **OPEN** (текущая policy без auto-kill); manual resolution для ambiguous Push/Pull/AliveOutsideJob обязательна и не реализована; full recovery UI/first-run state machine остаются Open. Актуальные проверки Stage 5.4.1 и единый `UNVERIFIED` checklist (real crash/restart, `KILL_ON_JOB_CLOSE` abnormal exit, minimal Windows, fallback `AssignProcessToJobObject`, real Tauri unresolved-journal startup, GCM/browser/hooks/signing runtime, power loss, kernel crash) и Open decisions — в `PROGRESS.md`. Stage 5 не объявляется production-ready. Package manager остаётся неподтверждённым: черновой каркас использует `npm` и `package-lock.json`; точные версии инструментов не утверждены.

```powershell
npm install
npm run tauri dev
```

Полезные команды черновика:

```powershell
npm run dev            # только frontend (Vite)
npm run build          # production build frontend
npm run typecheck      # tsc --noEmit
npm run lint           # ESLint
npm test               # Vitest
cargo test --features test-support --manifest-path src-tauri/Cargo.toml
cargo check --all-targets --features test-support --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings
```

Windows integration tests требуют feature `test-support`: без неё `cargo test` их не запускает. Они используют test-only helper `single_instance_test_helper`, проверяют `run_guarded` с тестовым именем mutex и не являются полным production Tauri application run. Frontend-проверки Stage 4.10 (`typecheck`/`lint`/`test`/`build`) выполнены; `npm run tauri build` собрал release exe и MSI/NSIS bundles. Rust-проверки Stage 4.10 (240 unit + 19 integration, fmt/clippy) — passed. Release runtime smoke с изолированным временным `LOCALAPPDATA` выполнен успешно (first launch создаёт БД/логи; recovery marker даёт exit 1 без создания/изменения данных; zero-byte DB даёт exit 1 с сохранением DB/WAL/SHM). Clean-VM установка, signing, updater и WebView2 provisioning — `NOT VERIFIED` (подробности в `PROGRESS.md` и `docs/release.md`).

## Структура

- `src-tauri/` — Rust/Tauri 2 backend (domain/application/infrastructure/commands, Database Actor, diagnostics/security, Single-Instance Guard `src/single_instance.rs`, integration tests `tests/`); release executable/bundles собираются в `src-tauri/target/release/`.
- `docs/release.md` — release/operations guide (verified build mechanics, prerequisites, startup diagnostics, backup/recovery behavior, Open decisions).
- `src-tauri/gen/schemas/` — Tauri generated schemas (`acl-manifests.json`, `capabilities.json`, `desktop-schema.json`, `windows-schema.json`); политика хранения не утверждена.
- `src/types/generated/` — TypeScript bindings, генерируемые ts-rs (единственный target; `src-tauri/src/types/generated/` отсутствует).
- `src/` — frontend React/TypeScript modules (bootstrap, app shell, settings/app-info, changes UI, history UI, services, stores, hooks, i18n, styles, tests); `src/features/changes/` — ChangesPage/FileList/DiffViewer и тесты; `src/features/history/` — HistoryPage/Toolbar/List/CommitGraph/CommitDetails и тесты.
- `dist/` — результат `npm run build` (Vite production frontend bundle); не является Tauri/release installer build.
- `docs/adr/` — каталог и файлы ADR отсутствуют; статусы ADR зафиксированы в [ARCHITECTURE.md](ARCHITECTURE.md).
- Корневые документы: [AGENTS.md](AGENTS.md), [ARCHITECTURE.md](ARCHITECTURE.md), [PROJECT_CONTEXT.md](PROJECT_CONTEXT.md), [PROGRESS.md](PROGRESS.md), [ROADMAP.md](ROADMAP.md), [CHANGELOG.md](CHANGELOG.md).

## Лицензия

Лицензия ещё не выбрана. Файл `LICENSE` не создаётся до явного решения владельца проекта.

## Stage 5.2 — Local Git write operations (implemented scope; current IPC protocol is 4)

- The Changes UI supports explicit-file **Stage**, **Unstage** and staged-only **Commit** through typed IPC write commands. These commands were introduced in IPC protocol version 2; the current global IPC protocol is version 4 (see the read-only History extensions below). There is no Stage All and no Discard. Discard is intentionally deferred pending a separate TOCTOU/security design; no unsafe placeholder is present.
- Local writes use repository-scoped admission keyed by the common Git directory, a durable recovery journal, controlled Git process launch, trusted process confirmation and postcondition verification through the Database Actor. Linked worktrees of one repository conflict; independent repositories can run concurrently within the existing limit of 4 operations.
- Commands (for development/contracts): `git_preflight_write`, `git_get_repository_state`, `git_start_stage`, `git_start_unstage`, `git_start_commit`; `git_get_operation` now includes `writeResult`.
- Commit keeps Git hooks enabled and signing controlled by Git config; message is sent to `git commit -F -` via stdin (max 64 KiB). Uncertain outcomes are blocked, never auto-retried.
- Automated checks are recorded in `PROGRESS.md`; real Windows runtime crash/restart, `KILL_ON_JOB_CLOSE`, fallback Job assignment, real Tauri startup with unresolved recovery journal, and real signing/hook/credential runtime scenarios remain `UNVERIFIED`.

## UI note — repository context, Git Operations tab and localization

The repository path field is permanent in the top application bar and shared by all tabs. Changes shows review/diff only; **Git Operations** contains Stage/Unstage/Commit controls, operation progress/cancel and localized recovery status without raw enum names. Select All is placed next to the **Changed files** list header and is UI-only (all/partial/indeterminate, list-reactive, eligible paths only, never starts writes). Tab order is Changes → History → Git Operations → Settings → About. Git console windows are suppressed with Windows `CREATE_NO_WINDOW` on both read-only and Job Object write launch paths. Startup recovery inspects/assesses unresolved entries, including confirmed NotCreated launch failures, but keeps genuine launch failures blocked under H4 pending separate proof/manual resolution; an existing local entry remains blocked. Real visual GUI verification remains `UNVERIFIED` in this automation environment; release Tauri build was not rerun.

Read-only local history is available in the **History / История** tab (Changes → History → Git Operations → Settings → About) through IPC protocol 4 (`git_start_history`, `git_start_commit_diff`, `GetOperationResponse.historyResult`/`commitDiffResult`). It shows `HEAD`, all local refs, or a single local branch/tag with a custom SVG commit graph, virtualized list, bounded commit body/details, search over bounded captured metadata, validated repository-relative path history, and read-only first-parent/root commit diff for the selected commit. No remote refs, working-tree/index mutation, patch apply, graph mutating actions, Discard, history mutation or automatic retry are included. Backend snapshots are in-memory only (idle TTL 5 min, max 8 LRU, default page 100/max 200, max 2000 commits/512 refs, opaque single-use cursors, stale-ref fail-closed). Automated checks are recorded in `PROGRESS.md`; real visual GUI/Tauri/WebView2 runtime and Windows VM restrictions remain `UNVERIFIED`.

### Manual Recovery Resolution (Stage 5.2.7)

Git Operations now offers an explicit **Inspect and resolve recovery** action for strictly eligible old launch-failure entries (`stage`/`unstage`/`commit`, `outcome_recorded`, `blocked`, `failed`, trusted `not_created`/`no_process_created` confirmation, `launch_failure_verification_required`, complete baseline and matching canonical repository/worktree). Resolution is manual-only and never runs from startup: backend performs bounded read-only double snapshots, requires exact baseline/HEAD/index/worktree match and no lock artifacts, validates strict typed evidence atomically in Database Actor, and opens admission only after authoritative journal refresh. Existing unresolved entries remain blocked unless verification succeeds; unsupported/mismatched/legacy cases stay blocked. See `PROGRESS.md` and `ARCHITECTURE.md` for evidence schema, DB invariants and TOCTOU limitations; real visual GUI/runtime remains `UNVERIFIED`.
