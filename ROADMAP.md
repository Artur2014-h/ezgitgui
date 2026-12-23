# ezgitgui — Roadmap

> Отметка `[x]` ставится только по проверенному результату. Черновые файлы Stage 1 не считаются завершёнными пунктами. Все 12 этапов и их состав сохраняются.

| Этап | Название | Статус |
|---|---|---|
| Stage 0 | Product Architecture | Completed |
| Stage 1 | Foundation | Completed (Stage 1 scope) — Backend Foundation, IPC/events/diagnostics and React frontend completed; subsequent progress tracked under their stages |
| Stage 2 | Git Core | Planned |
| Stage 3 | Repository Manager | Planned |
| Stage 4 | Changes and Diff | 4.0 Architecture Freeze, 4.1 Domain, 4.2 Git Infrastructure Foundations, 4.3 Git Status & Diff Parsing, 4.4 Git Changes Integration, 4.5 Operation Management, IPC & Error Mapping, 4.6 React Frontend Changes UI, 4.7 Git Changes Frontend Performance Optimization (authorized frontend-only scope), 4.7.1 Tauri Event Integration Fix, 4.7.2 Independent Scrolling for Changes Panels, 4.8 Integration, Quality & Security Hardening and 4.10 Production Blockers Remediation (F-01–F-06 within allowed scope) completed; Stage 5.1 Write Infrastructure + Hardening H1–H5 completed as infrastructure-only foundation (не Git write/remote feature completion): additive recovery journal migrations v2/v3 via Database Actor, SQL/DB resolution invariants, validated `GitProcessSpec`/controlled env, safeguarded Job Object launcher/private `ProcessConfirmation`, bounded startup local inspection/`RecoveryService` admission states, fail-closed durable completion; intended `DurableLauncher`/admission path not yet wired to production IPC; Git write commands (staging/unstage/discard/commit), remote/UI commands and Stage 5.2+ pending |
| Stage 5 | Commit Graph | Planned |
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
  - Stage 4.6 completed: frontend review UI (repository path input, ChangesPage/ChangesFileList, Unified/Side-by-side DiffViewer, staged/unstaged/untracked viewing, i18n/styles/tests). Stage 4.7 authorized frontend-only performance optimization completed: stale operation cancellation, StrictMode/focus/visibility/event-order fixes, memoized and virtualized ChangesFileList. Stage 4.7.1 Tauri event integration fix completed: canonical event names `settings-updated`/`git-operation-updated`, cancellation race hardening, repository path/`.git` file worktree verification. Stage 4.7.2 independent scrolling completed: fixed-height Changes layout with separate scroll containers for file list and diff viewer. Stage 4.8 Integration, Quality & Security Hardening completed: diagnostics sanitizers (Authorization/Cookie/assignments/paths), operation lifecycle cleanup ordering, ARIA table semantics, heights pruning, runner timeout budget, benign cancellation logging, documentation sync and real Tauri dev WebView runtime smoke. Stage 4.10 Production Blockers Remediation completed within allowed scope: fail-closed recovery/zero-byte DB gate (`StartupMode::FirstLaunch` only), early startup diagnostics via `OutputDebugStringW` + sanitized bootstrap log, exclusive backup temp with separated cleanup errors, deterministic Git executable discovery, `panic = "unwind"` release profile and release documentation; native Windows error dialog, signing/updater/WebView2 policy and clean-VM verification remain Open/NOT VERIFIED. Git write-операции (file/hunk staging, unstage, discard, commit) остаются не реализованными; Stage 5.2+ не начат. Stage 5.1 Write Infrastructure + Hardening H1–H5 completed as infrastructure-only foundation: recovery journal migrations v2/v3 and SQL/DB invariants through Database Actor, CSPRNG/job names, validated `GitProcessSpec`/controlled environment, private Job Object launcher/private `ProcessConfirmation` (trust via crate + DB validation), bounded startup local inspection/`RecoveryService` admission states, fail-closed durable completion; Stage 5.1 H1–H5 — infrastructure hardening, не Git write/remote feature completion; intended `DurableLauncher`/`RecoveryService::begin_durable_launch` boundary not yet wired to production IPC/write/remote commands. Автоматическая терминация orphan Job при startup остаётся **OPEN** (текущая policy: bounded inspection, confirmation при достаточных доказательствах, иначе блокировка, без auto-kill); manual resolution для ambiguous Push/Pull/AliveOutsideJob обязательна и не реализована; единый `UNVERIFIED` checklist — в `PROGRESS.md`. UI/IPC write commands не добавлялись. Commit Graph roadmap placement остаётся OPEN.

## Stage 5 — Commit Graph

- [ ] History, interactive graph, branches/tags/HEAD, filters, search, virtualization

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
