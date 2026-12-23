# ezgitgui

**Powerful Git. Simple Experience.**

ezgitgui — настольный Git-клиент для Windows 10/11, объединяющий простоту использования для начинающих и расширенные возможности для опытных разработчиков.

> Статус: архитектура Stage 0 утверждена; **Documentation reconciliation — completed; final consistency audit passed (2026-12-22).** **Stage 1 — Backend Foundation completed; Stage 2 — IPC Contracts, Events & Diagnostics completed; Stage 3 — React Frontend completed; Stage 4 — Changes and Diff: 4.0 Architecture Freeze, 4.1 Domain, 4.2 Git Infrastructure Foundations, 4.3 Git Status & Diff Parsing, 4.4 Git Changes Integration, 4.5 Operation Management, IPC & Error Mapping, 4.6 React Frontend Changes UI, 4.7 Git Changes Frontend Performance Optimization (authorized frontend-only scope), 4.7.1 Tauri Event Integration Fix, 4.7.2 Independent Scrolling for Changes Panels, 4.8 Integration, Quality & Security Hardening and 4.10 Production Blockers Remediation (F-01–F-06 within allowed scope) completed; Git write operations and subsequent stages not started.** Проверки Stage 4.10: frontend `typecheck`/`lint`/`test` (16 files / 119 tests)/`build` — passed; Rust `fmt`/`test` (240 unit + 19 integration)/`clippy` (all-features и default) — passed; реальная `npm run tauri build` — passed (release exe, MSI, NSIS); release runtime smoke с изолированным `LOCALAPPDATA` — passed (first launch, recovery fail-closed, zero-byte DB gate). Не проверялись: чистая Windows VM/установка MSI/NSIS, signing, updater, WebView2 offline provisioning. Single-Instance Guard прошёл Final Read-only Audit **PASS WITH NON-BLOCKING NOTES**; Git write-операции и Stage 5 не начаты. Release/operations guide: [docs/release.md](docs/release.md).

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
- Git (используется реализованным read-only Stage 4 Changes/Diff контуром; минимальная версия не утверждена)

Package manager не подтверждён: черновой каркас использует `npm` и `package-lock.json`.

## Разработка

Frontend-проверки Stage 4.10: `npm run typecheck`, `npm run lint`, `npm run test` (16 files / 119 tests), `npm run build` — passed. Rust-проверки Stage 4.10: `cargo fmt --check`, `cargo test --features test-support` (240 unit + 19 integration), `cargo clippy --all-targets --all-features -- -D warnings`, `cargo clippy --all-targets -- -D warnings` — passed. Реальная `npm run tauri build` выполнена: собраны `src-tauri/target/release/easygit.exe`, MSI и NSIS bundles (release runtime smoke и ограничения — в `PROGRESS.md` и `docs/release.md`). Clean Windows VM installation, signing, updater и WebView2 provisioning не проверялись. Package manager остаётся неподтверждённым: черновой каркас использует `npm` и `package-lock.json`; точные версии инструментов не утверждены.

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
- `src/` — frontend React/TypeScript modules (bootstrap, app shell, settings/app-info, changes UI, services, stores, hooks, i18n, styles, tests); `src/features/changes/` — ChangesPage/FileList/DiffViewer и тесты.
- `dist/` — результат `npm run build` (Vite production frontend bundle); не является Tauri/release installer build.
- `docs/adr/` — каталог и файлы ADR отсутствуют; статусы ADR зафиксированы в [ARCHITECTURE.md](ARCHITECTURE.md).
- Корневые документы: [AGENTS.md](AGENTS.md), [ARCHITECTURE.md](ARCHITECTURE.md), [PROJECT_CONTEXT.md](PROJECT_CONTEXT.md), [PROGRESS.md](PROGRESS.md), [ROADMAP.md](ROADMAP.md), [CHANGELOG.md](CHANGELOG.md).

## Лицензия

Лицензия ещё не выбрана. Файл `LICENSE` не создаётся до явного решения владельца проекта.
