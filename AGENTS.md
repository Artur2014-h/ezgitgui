# AGENTS.md — инструкции для OpenCode и разработчиков ezgitgui

## Статус Stage 1

- **Stage 1 — Backend Foundation completed; Stage 2 — IPC Contracts, Events & Diagnostics completed; Stage 3 — React Frontend completed; Stage 4 — Changes and Diff: 4.0 Architecture Freeze, 4.1 Domain, 4.2 Git Infrastructure Foundations, 4.3 Git Status & Diff Parsing, 4.4 Git Changes Integration, 4.5 Operation Management, IPC & Error Mapping, 4.6 React Frontend Changes UI, 4.7 Git Changes Frontend Performance Optimization (authorized frontend-only scope), 4.7.1 Tauri Event Integration Fix, 4.7.2 Independent Scrolling for Changes Panels and 4.8 Integration, Quality & Security Hardening completed; Git write operations and Stage 5+ not started.**
- Stage 1–3 layers, approved Database Actor lifecycle, typed IPC DTOs, frontend diagnostics, settings-updated event, ts-rs generation and React frontend are implemented and verified in the current scope. Stage 4 architecture is frozen in documentation; Domain Layer 4.1, Git Infrastructure Foundations 4.2, Git Status & Diff Parsing 4.3, Git Changes Integration 4.4, Operation Management/IPC/Error Mapping 4.5, React Frontend Changes UI 4.6, Git Changes Frontend Performance Optimization 4.7 (frontend-only authorized scope), Tauri Event Integration Fix 4.7.1, Independent Scrolling for Changes Panels 4.7.2 and Integration, Quality & Security Hardening 4.8 are implemented/tested; Git write operations and Stage 5+ require separate authorization. Stage 4.8: Rust 207 unit + 19 integration and frontend 16 files / 119 tests passed, real `npm run tauri dev` WebView smoke performed with isolated temporary data, full Tauri production/release build not verified. Stage 1 ранее был приостановлен и не объявляется автоматически подтверждённым.

## Обязательный порядок перед началом этапа

1. Проверь `git status`, текущую ветку и последние коммиты.
2. Прочитай `AGENTS.md`, `PROGRESS.md`, `ROADMAP.md`, `ARCHITECTURE.md`, `PROJECT_CONTEXT.md`.
3. Проверь незавершённые изменения; не перезаписывай пользовательскую работу.
4. Не выполняй destructive Git-команды (`reset --hard`, `clean -fdx`, `checkout -- .`).

## Название и статусы решений

- Название проекта — только **ezgitgui**. Устаревшие технические идентификаторы допустимы только в контексте совместимости и миграции.
- Не выдавай **Proposed** или **Open** за **Accepted**. Статусы и открытые вопросы зафиксированы в `ARCHITECTURE.md` и `PROJECT_CONTEXT.md`.
- Черновой код, конфигурации и зависимости Stage 1 не являются подтверждением архитектурного решения.
- Не выбирай самостоятельно package manager, app identifier, путь данных, имя БД или лицензию.

## Архитектурные правила

- Поток: React UI → typed IPC → Rust application layer → domain/adapters. UI не вызывает Git CLI, SQLite или GitHub API напрямую.
- Git CLI является основой текущего архитектурного направления: команды строятся через типизированный `GitCommand` builder, без shell-интерполяции, без произвольного IPC `argv`, с валидацией refs, revisions и pathspec и защитой от path traversal/symlink escapes. Альтернативный read-only `git2` остаётся **Proposed/Open**; окончательное решение по нему не считается закрытым без отдельного подтверждения.
- SQLite — только через DB-актор (`infrastructure::database::Database`), один OS-поток, WAL, `synchronous=FULL`, встроенные миграции с SHA-256 checksum. `Connection` не покидает воркер. Конкретная транзакционная политика (`TransactionBehavior`) не зафиксирована как Accepted.
- Single-instance: приложение работает в режиме одного экземпляра. Guard устанавливается до любых файловых операций startup и удерживается на протяжении жизненного цикла приложения. Второй экземпляр не выполняет операции с каталогами, БД, backup и recovery.
- First-run: запрещено автоматически удалять канонические файлы БД `easygit.db`, `easygit.db-wal`, `easygit.db-shm`. Ограниченная очистка допустима только для временных/staging-файлов, созданных текущей попыткой, с доказуемым владением; при сомнении файлы сохраняются. First-run требует явной state machine; незавершённое состояние диагностируется; автоматическое продолжение разрешено только для однозначно подтверждённого безопасного состояния; каноническая БД и пользовательские данные не удаляются автоматически. Существующий zero-byte `easygit.db` без валидного first-run marker блокирует запуск и сохраняется для диагностики.
- Recovery: любой recovery-артефакт (`recovery.json`, `recovery.json.tmp`, `data.failed-*`, `data.restore-*`, `data.corrupt-*`) приводит startup в fail-closed; БД не открывается и не изменяется автоматически; recovery допускается только после явного решения пользователя.
- Backup: используется SQLite Online Backup API; создание backup защищается от конфликтов имён и гонок; временные файлы создаются эксклюзивно и принадлежат конкретной попытке; проверенный backup сохраняется при ошибке миграции; автоматическое восстановление не выполняется.
- DB Actor shutdown: `Closed` и успешный shutdown допускаются только после подтверждённого завершения worker-а, успешного join, доступного `ShutdownReport` и подтверждённого закрытия соединения; ACK учитывается в отчёте, но при подтверждённом Observer/отчёте его отсутствие само по себе не делает shutdown неуспешным. Checkpoint учитывается отдельно: неполный `wal_checkpoint(TRUNCATE)` фиксируется как отдельный результат/предупреждение и сам по себе не доказывает неуспех `conn.close()`; ошибка `conn.close()` или неподтверждённое завершение worker-а исключают успешный shutdown. Deadline: ACK 5s, overall 10s; timeout → `Unconfirmed`, не `Closed`.
- Детали startup/recovery/DB lifecycle (формат и lifecycle first-run marker; точные состояния и переходы first-run state machine; правила автоматического продолжения; lifecycle recovery-артефактов, включая `recovery.json`/`recovery.json.tmp` и каталоги `data.failed-*`/`data.restore-*`/`data.corrupt-*`; recovery UI, ручная процедура и процедура замены каталогов; правила quarantine; backup retention; политика backup для fresh DB; дополнительные проверки backup и конкретные механизмы защиты от конфликтов имён и гонок; `TransactionBehavior`; точные поля/ограничения/индексы SQLite-схемы; алгоритм `path_key`) остаются **Open** и не выбираются самостоятельно; см. `ARCHITECTURE.md` §2 и §11.
- Single-instance guard реализован: Windows named mutex `Local\ezgitgui_single_instance`, existence-based модель, тихий выход второго экземпляра, exit codes `0`/`1`/`2`; Final Read-only Audit: **PASS WITH NON-BLOCKING NOTES**; детали и тесты — `src-tauri/src/single_instance.rs`, `src-tauri/tests/`, `ARCHITECTURE.md` §2, `PROJECT_CONTEXT.md`.
- Секреты — только Windows Credential Manager. Никогда не логируй токены, `Authorization`, `device_code`, `user_code`.
- Frontend: Zustand (UI-состояние) + TanStack Query (IPC-данные), CSS Modules + токены дизайн-системы, без внешней UI-библиотеки.
- Все пользовательские строки — через i18n (`src/i18n`), ключи `en` и `ru` должны совпадать.
- Никаких `any` без обоснования, никаких фиктивных реализаций и TODO вместо обязательной функциональности.
- Destructive-операции Git требуют явного подтверждения пользователя и `ConfirmationPolicy` на backend.
- JobManager для выполнявшихся jobs следует штатной модели `Queued → Running → Finishing → Completed`; `Running → Completed` запрещён, `Abandoned` не равен `Completed(Failed)`. Путь never-started jobs (`Queued → Finishing → Completed` или прямой `Queued → Completed`) и область `SkippedAtShutdown` — **Proposed/Open**; остальные детали ADR-006, включая Proposed/Open-механизмы, — в `ARCHITECTURE.md`.

## Стиль кода

- Rust: `cargo fmt`, `cargo clippy -- -D warnings`; доменные ошибки и `AppError` для IPC (ADR-009).
- TypeScript: strict mode, ESLint, функциональные компоненты, типизированные IPC-сервисы.
- Не создавай монолитные файлы и пустые модули «на будущее».

## Тестирование

- Rust: unit + integration (`cargo test --features test-support`; без `test-support` integration tests не выполняются), временные каталоги для БД; реальные пользовательские данные не использовать.
- Frontend: Vitest + React Testing Library, IPC замокан.
- E2E: Playwright + `tauri-driver` (добавляется на поздних этапах).
- Не заявляй об успешных тестах, если они не запускались.

## Git workflow

- Основная ветка: `main`.
- Не делай commit/push без явного указания пользователя.
- Не меняй remotes, не делай force push.

## Документация

- После каждого этапа обновляй `PROGRESS.md`, `ROADMAP.md`, `CHANGELOG.md`, при необходимости `ARCHITECTURE.md` и `PROJECT_CONTEXT.md`.
- Документация должна соответствовать реальному состоянию кода и явно разделять Accepted, Proposed и Open.
- Файлы ADR и каталог `docs/adr/` сейчас отсутствуют; статусы ADR зафиксированы в `ARCHITECTURE.md`. Не создавай фиктивные ADR и не дублируй существующие документы.

## Открытые вопросы

Package manager (черновой каркас использует `npm`, выбор не подтверждён), лицензия, app identifier, путь данных и имя БД, GitHub App/`client_id`, минимальные версии Rust/Git/Windows/WebView2, остальные числовые параметры (кроме подтверждённых `busy_timeout=5000` и `wal_autocheckpoint=1000`), детали startup/recovery/DB lifecycle (first-run marker/state machine/автопродолжение, lifecycle recovery-артефактов, recovery UI/ручная процедура/процедура замены каталогов, quarantine, backup retention/политика fresh DB/дополнительные проверки, DB Actor timeouts (кроме подтверждённого `busy_timeout=5000`)/поведение при timeout, точный порядок checkpoint/close, `TransactionBehavior`, поля/индексы схемы, `path_key`), детали ADR-006 и ADR-008/015/017/018, `deny_unknown_fields` в ADR-019 — см. `PROJECT_CONTEXT.md` и `ARCHITECTURE.md`.
