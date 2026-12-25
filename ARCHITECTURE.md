# ezgitgui — Architecture

> Статус: архитектура Stage 0 утверждена; **Stage 0 documentation reconciliation — historical status (завершено 2026-12-22; final consistency audit passed относится к тому историческому срезу, а не к текущей документации Stage 5.1 H1–H5; актуальная сверка документации Stage 5.4/5.4.1 выполнена отдельно в рамках Stage 5.4.1).** **Stage 1 — Backend Foundation completed; Stage 2 — IPC Contracts, Events & Diagnostics completed; Stage 3 — React Frontend completed; Stage 4 — Changes and Diff: 4.0 Architecture Freeze, 4.1 Domain, 4.2 Git Infrastructure Foundations, 4.3 Git Status & Diff Parsing, 4.4 Git Changes Integration, 4.5 Operation Management, IPC & Error Mapping, 4.6 React Frontend Changes UI, 4.7 Git Changes Frontend Performance Optimization (authorized frontend-only scope), 4.7.1 Tauri Event Integration Fix, 4.7.2 Independent Scrolling for Changes Panels, 4.8 Integration, Quality & Security Hardening, 4.10 Production Blockers Remediation and Stage 5.1 Write Infrastructure + Hardening H1–H5, Stage 5.2 Local Git Write Operations (Stage/Unstage/Commit, IPC protocol v2; Discard deferred), Stage 5.3 Read-Only Commit Graph & History Foundation (5.3.1–5.3.7, IPC protocol v3, read-only local history only), Stage 5.4 History Read-Only Extensions (bounded body/search/path history, snapshot-scoped read-only commit diff, IPC protocol v4) and Stage 5.4.1 Bugfix & Hardening (F-01–F-04) completed; Stage 5.2 follow-ups implemented; Stage 5 Final Closure and subsequent stages not started.** Stage 4.10/5.1/5.2/5.3/5.4/5.4.1 details, actual checks и единый `UNVERIFIED` checklist записаны в `PROGRESS.md`; release-ограничения — в `docs/release.md`. Файлы ADR в репозитории отсутствуют; статусы решений сведены в §10.

Обозначения статусов:

- **Accepted** — решение подтверждено утверждённым контекстом Stage 0.
- **Proposed** — техническое предложение, которое ещё не утверждено.
- **Open** — вопрос требует отдельного выбора или подтверждения.

Черновой код и конфигурации Stage 1 не являются основанием для статуса **Accepted**.

---

## 1. Обзор и технологический стек

### Accepted

- Название проекта — **ezgitgui**.
- Платформа — Windows 10/11.
- Стек: Tauri 2, Rust, React, TypeScript, Vite, SQLite.
- Режимы работы: Simple и Advanced.
- Все 12 этапов Roadmap сохраняются без изменения состава.
- Поток управления: React UI → типизированный IPC → Rust application layer → domain/adapters. UI не вызывает Git CLI, SQLite или GitHub API напрямую.
- Git Engine строится вокруг `git` CLI и типизированного построения команд; Git не зависит от GitHub.
- Секреты GitHub хранятся только в Windows Credential Manager.
- Frontend: Zustand для UI-состояния, TanStack Query для IPC-данных, CSS Modules и токены дизайн-системы, без внешней UI-библиотеки.
- Все пользовательские строки проходят через i18n; ключи `en` и `ru` должны совпадать.
- Destructive-операции Git требуют явного подтверждения пользователя и `ConfirmationPolicy` на backend.

### Proposed / Open

- Конкретные библиотеки и их версии, не перечисленные выше как Accepted, не считаются утверждёнными. Черновой каркас использует, в частности, `rusqlite`, `ts-rs` и `thiserror`; это факт черновика, а не автоматическое архитектурное решение.
- `git2` как read-only движок за feature flag после замеров — **Proposed/Open**, не утверждённая зависимость.
- Точные версии Rust, Git, Node.js, Windows и WebView2 — **Open**.
- Package manager, app identifier, путь данных, имя БД, лог-файлов и лицензия — **Open** (см. `PROJECT_CONTEXT.md`).
- Числовые параметры, кроме явно указанных в §2, — **Open**.

---

## 2. Database Actor (ADR-003)

### Accepted

- SQLite используется только через DB-актор. Единственный владелец SQLite connection (в черновике — `rusqlite::Connection`) — отдельный OS-поток; connection не покидает модуль `database`.
- `Database` — cloneable handle. Взаимодействие с актором идёт через bounded Tokio `mpsc` и oneshot-ответы.
- Операции доступа к БД: `db.read`, `db.write`, `db.transaction`.
- Режим WAL и согласованные настройки SQLite. Подтверждённые числовые параметры SQLite: `busy_timeout=5000` (мс) и `wal_autocheckpoint=1000` (страниц); также используются `journal_mode=WAL`, `synchronous=FULL`, `foreign_keys=ON`.
- Миграции выполняются до предоставления `Database` handle. Миграции встроенные; `schema_migrations` служит аудитом с SHA-256 checksum.
- Перед миграциями выполняется backup через SQLite Online Backup API.
- Создание backup должно быть защищено от конфликтов имён и гонок; временные файлы создаются эксклюзивно и принадлежат конкретной попытке; проверенный backup сохраняется при ошибке миграции; автоматическое восстановление не выполняется. Конкретные механизмы защиты остаются **Open**.
- Выполняются проверка целостности и проверка foreign keys.
- Приложение работает в режиме одного экземпляра. Guard устанавливается до любых файловых операций startup и удерживается на протяжении жизненного цикла приложения. Второй экземпляр не выполняет операции с каталогами, БД, backup и recovery.
- Реализация single-instance guard (утверждена пользователем): Windows named mutex `Local\ezgitgui_single_instance` в namespace `Local\`, existence-based модель через `CreateMutexW(nullptr, FALSE, name)` с `lpMutexAttributes = NULL`; без `WaitForSingleObject`, `ReleaseMutex`, PID-файлов и lock-файлов. Второй экземпляр тихо завершается с кодом `0`, ошибка acquire — `1`, ошибка явного `CloseHandle` — `2`; диагностика через `OutputDebugStringW`. Guard удерживается до завершения `app.run()` и DB shutdown, logger уничтожается до явного `guard.close()`. Final Read-only Audit: **PASS WITH NON-BLOCKING NOTES**; ограничения реализации зафиксированы в `PROJECT_CONTEXT.md`.
- При первом запуске запрещено автоматически удалять канонические файлы БД `easygit.db`, `easygit.db-wal` и `easygit.db-shm`. Ограниченная очистка допустима только для временных/staging-файлов, созданных текущей попыткой, с доказуемым владением; при сомнении файлы сохраняются.
- Любой recovery-артефакт (`recovery.json`, `recovery.json.tmp`, каталоги `data.failed-*`, `data.restore-*`, `data.corrupt-*`) приводит startup в режим fail-closed: БД не открывается и не изменяется автоматически; recovery допускается только после явного решения пользователя.
- Существующий zero-byte `easygit.db` без валидного first-run marker блокирует запуск; файл сохраняется для диагностики и не считается автоматически новой БД.
- First-run требует явной state machine. Незавершённая инициализация диагностируется по состоянию и marker; пользовательские данные и каноническая БД не удаляются автоматически; автоматическое продолжение разрешено только для однозначно подтверждённого безопасного состояния.
- Shutdown имеет состояния `Open → Closing → Closed`, а также `Unconfirmed` и `ShutdownFailed`; новые запросы во время закрытия/неподтверждённого завершения не принимаются (`ShuttingDown`), очередь дренируется. `Closed` и успешный shutdown допускаются только после подтверждённого завершения worker-а и успешного закрытия соединения; `ShutdownReport` и Join Observer подтверждают результат. Checkpoint учитывается отдельно от закрытия соединения: неполный `wal_checkpoint(TRUNCATE)` фиксируется как отдельный результат/предупреждение и сам по себе не доказывает неуспех `conn.close()`; ошибка `conn.close()` или неподтверждённое завершение worker-а исключают успешный shutdown. ACK-фаза — не более 5 секунд, общий shutdown deadline — 10 секунд; timeout даёт `Unconfirmed`, не `Closed`.
- **Утверждённый lifecycle (Stage 0 reconciliation):** Single-Instance Guard удерживается первым; затем `AppPaths`, runtime directories, logging, `database::open()` **до** создания Tauri Builder/App; при ошибке DB startup приложение завершается кодом `1` без создания Tauri App. После успешного open создаётся `AppState`/application services, `Builder::manage`, `builder.build()`, `app.run()`; shutdown выполняет единственный внешний lifecycle после возврата `app.run()` (или при ошибке `builder.build()`), затем logger освобождается, затем `guard.close()`. `RunEvent::Exit` не запускает независимый shutdown, `.ok()` не используется.
- **Database Actor ownership (Stage 0 reconciliation):** постоянный Worker Observer создаётся при `Database::open()` и единолично владеет `JoinHandle` worker-а; Shutdown Attempt подписывается на результат Observer. Admission Gate — один mutex, защищающий ActorState и порядок принятия/enqueue; обычная очередь ограничена 256 командами, Shutdown использует отдельный резервный слот и не конкурирует за обычное место; повторные shutdown присоединяются к одной Attempt; ошибки cleanup сохраняются отдельно от первичной ошибки startup; canonical DB/WAL/SHM/backup не удаляются и не восстанавливаются автоматически.

### Proposed / Open

- `TransactionBehavior::Immediate` — факт чернового кода, не подтверждённое решение. Конкретная политика транзакций остаётся **Open**.
- Числовые параметры запросов и иные параметры DB Actor, кроме подтверждённых `busy_timeout=5000`, `wal_autocheckpoint=1000`, ordinary queue capacity `256`, shutdown ACK `5s` и overall deadline `10s`, остаются **Open**.
- Точный порядок checkpoint и close зафиксирован в реализации Stage 1 (checkpoint → close); дополнительные диагностические проверки `quick_check`/`integrity_check` сверх startup и backup-верификации остаются **Open**.
- Точный формат и lifecycle first-run marker, точные состояния и переходы first-run state machine, правила автоматического продолжения — **Open**.
- Lifecycle recovery-артефактов, включая поведение и обработку `recovery.json` и `recovery.json.tmp`, а также обработку каталогов `data.failed-*`, `data.restore-*` и `data.corrupt-*`, — **Open**; в Stage 4.10 реализовано только безопасное fail-closed обнаружение и блокирование запуска без открытия/изменения БД. Recovery UI/процедуры замены каталогов/quarantine не реализованы.
- Правила quarantine и его политика — **Open**.
- Recovery UI, ручная процедура восстановления и процедура замены каталогов — **Open**.
- Backup retention policy, политика backup для fresh DB, дополнительные проверки backup и конкретные механизмы защиты от конфликтов имён и гонок — **Open**.
- **Stage 1 Backend Foundation завершён (в рамках Stage 1):** слои Domain/Application/Infrastructure/Errors/Logging и Database Actor lifecycle реализованы и проверены; first-run marker/state machine, recovery UI/quarantine, backup retention/дополнительные проверки, `TransactionBehavior`, точные поля схемы (`path_key`), frontend/Stage 3+ остаются **Open/Proposed** вне выполненного объёма. **Stage 4.10** дополнительно реализовал fail-closed обнаружение всех recovery-артефактов, блокирование zero-byte существующей БД до `Connection::open`, `StartupMode::FirstLaunch` только для fresh migration, exclusive backup temp/ownership и separated cleanup errors, early startup diagnostics (`OutputDebugStringW` + sanitized bootstrap log) и deterministic Git executable discovery; first-run marker/state machine и recovery UI по-прежнему не реализованы и остаются **Open**.
- Точные детали migration runner сверх перечисленного выше — **Open**.

### Текущие ограничения Single-Instance Guard

- `database::open` вынесен из Tauri `.setup` в `app/lifecycle.rs` до Builder; ошибка DB startup возвращает exit code `1` без создания Tauri App (S1 реализован в Stage 1).
- `shutdown().ok()` удалён; внешний lifecycle вызывает `Database::shutdown()` после `app.run()` или при ошибке `builder.build()` и обрабатывает `Result<ShutdownReport, ShutdownError>`.
- `lpMutexAttributes = NULL`: стандартный Windows security descriptor; принятое ограничение threat model — другой процесс с соответствующими правами в той же logon-сессии может заранее создать объект с production-именем и повлиять на запуск. ACL не менялся.
- Завершение: обычный путь использует явный `close()`; при panic может сработать `Drop` fallback; при abort/`process::exit` Rust `Drop` не гарантируется, Windows закрывает handles процесса, exit code `2` не гарантируется во всех аварийных сценариях.
- Windows integration tests требуют feature `test-support`; используются test-only helper `single_instance_test_helper` и `run_guarded` с тестовым именем mutex; полный production Tauri application run не проверялся.

### Реализованная модульная структура (Stage 1 Backend Foundation)

```text
src-tauri/src/
  main.rs
  lib.rs                 // composition root: Guard → run_inner → guard.close
  app/
    lifecycle.rs         // S1 startup, Tauri build/run, outer shutdown
    state.rs             // Tauri state: AppInfo + application SettingsService
  commands/
    app_info.rs          // GetAppInfoResponse + app_get_info
    settings.rs          // SettingsDto, Get/Update request/response + commands
    diagnostics.rs       // ReportFrontendDiagnosticRequest/Response + command
    events.rs            // SettingsUpdatedEvent + settings-updated
    mod.rs               // command logging helper
  application/
    ports.rs             // SettingsRepository port + RepositoryError
    settings.rs          // SettingsService use cases
    app_info.rs          // internal AppInfo (not serializable)
    diagnostics.rs       // frontend diagnostics validation/rate limiting/sanitization
  domain/
    settings.rs          // Locale, ThemePreference, AppMode, AppSettings invariants
  errors/
    app_error.rs         // AppError + ErrorCategory, sanitized mapping
    codes.rs             // stable codes
    diagnostic.rs        // internal DiagnosticContext (not serialized)
  logging/
    mod.rs               // tracing init (reports file-sink/subscriber errors)
    diagnostics.rs       // OutputDebugStringW critical fallback
    early.rs             // sanitized persistent startup bootstrap diagnostics
  infrastructure/
    database/
      actor.rs           // Worker + Observer + Admission Gate + Shutdown Attempt
      migrations.rs, verify.rs, startup.rs, error.rs, repository.rs
    filesystem/
      paths.rs
    git/
      git_executable.rs  // deterministic Git executable discovery
      git_command.rs, runner.rs, adapter.rs, ...
  single_instance.rs     // unchanged approved Guard
```

### Database Actor lifecycle (Stage 1 реализация)

- **S1 startup:** `app/lifecycle.rs` открывает БД до `tauri::Builder`; ошибка `Database::open`/startup возвращает `StartupError { primary, cleanup }`, логируется и завершает приложение кодом `1` без создания Tauri App.
- **Worker ownership:** `rusqlite::Connection` принадлежит только OS-потоку `easygit-db`; Connection никогда не покидает воркер. `Shutdown` выполняет checkpoint и `conn.close()` в воркере; `Connection::close()` error сохраняется в `ConnectionCloseOutcome::Failed`; Drop возвращённого Connection допускается, приложение повторно `close()` не вызывает.
- **Worker Observer:** создаётся при `Database::open()`, единолично владеет `JoinHandle`, переживает timeout/отмену вызывающего future, фиксирует `WorkerExit`/panic/`ObserverFailed` в общей Attempt; panic в `OPEN` переводит Actor в `ShutdownFailed`. Observer body защищён `catch_unwind`.
- **Admission Gate:** `Mutex<GateState>` защищает `ActorState`, `ordinary_outstanding` и Attempt; проверка состояния + `try_send` синхронны под mutex; effective ordinary capacity 256; bounded `mpsc` capacity 257 с резервным слотом Shutdown; Worker уменьшает `ordinary_outstanding` при получении команды. Shutdown не ждёт свободного места обычной очереди и не удерживает Gate во время ACK/Join.
- **Shutdown Attempt:** одна Attempt на Actor; `T0` фиксируется при первом shutdown; `ack_deadline = T0 + 5s`, `join_deadline = min(T0 + 10s, ack_deadline + 5s)`; повторные вызовы присоединяются к той же Attempt и не сбрасывают deadline; timeout переводит в `Unconfirmed`; поздний успех Observer переводит `Unconfirmed → Closed`, поздняя ошибка → `ShutdownFailed`; `Closed` невозможен без `ConnectionCloseOutcome::Succeeded` и `WorkerJoinOutcome::JoinedOk`.
- **Отчёт и ошибки:** `ShutdownReport` (checkpoint, connection close, worker join, worker panic, observer status, ACK, timeout, cleanup errors) возвращается в `Ok` и вложен в `ShutdownError` при `Err`; `StartupError` хранит `primary` и `CleanupErrors` раздельно. `AppError` преобразуется в безопасный IPC-формат с категориями; технические причины остаются в Rust-логах/`DiagnosticContext`.
- **SQLite:** `journal_mode=WAL`, `synchronous=FULL`, `foreign_keys=ON`, `busy_timeout=5000`, `wal_autocheckpoint=1000`; canonical DB/WAL/SHM/backup не удаляются и не восстанавливаются автоматически.

### IPC Contracts, Events & Diagnostics (Stage 2)

- **Command DTOs:** `app_get_info` → `GetAppInfoResponse` (без абсолютного `data_dir`); `settings_get` → `GetSettingsResponse { settings: SettingsDto }`; `settings_update` → `UpdateSettingsRequest { settings: SettingsDto }` (с `#[serde(deny_unknown_fields)]`) → `UpdateSettingsResponse { settings: SettingsDto }`. Enum DTO: `Locale`, `ThemePreference`, `AppMode`.
- **Frontend diagnostics:** команда `report_frontend_diagnostic` с `ReportFrontendDiagnosticRequest/Response`; фиксированные `DiagnosticLevel` и `FrontendDiagnosticComponent`; операция 1–96 символов `[A-Za-z0-9._-]`; сообщение ≤4096 raw / ≤1024 sanitized; allow-list error code; rate limit 20/60s; sanitizer удаляет bearer/token/password/secret/cookie/authorization значения, GitHub token prefixes, абсолютные пути и stack-trace строки; логирование через tracing.
- **Tauri events:** `settings-updated` с `SettingsUpdatedEvent { settings: SettingsDto }`; событие отправляется только после подтверждённого `SettingsService::update`; ошибка emission логируется и не отменяет сохранение; событие best-effort и не заменяет IPC response; frontend восстанавливает состояние через `settings_get` при пропуске.
- **ts-rs:** единственный генератор; target path `src/types/generated/` (`export_to = "../../src/types/generated/"`); тест `ts_contract::tests::generated_typescript_matches_rust_contracts` сравнивает generated-файлы с Rust DTO; старые копии в `src-tauri/src/types/generated/` удалены.
- **Документация:** `docs/ipc-contracts.md`, `docs/error-codes.md`, `docs/security.md`; capabilities/CSP не расширялись (`core:default`).

### React Frontend (Stage 3)

- **Structure:** `src/main.tsx`, `src/App.tsx`, `src/app/{AppProviders.tsx,AppShell.tsx,queryClient.ts}`, `src/features/settings/*`, `src/features/app-info/AppInfoPage.tsx`, `src/features/diagnostics/useFrontendDiagnostics.ts`, `src/components/*`, `src/services/{ipc,events}/*`, `src/stores/appStore.ts`, `src/hooks/*`, `src/types/ipc.ts`, `src/styles/{tokens.css,global.css}`, `src/i18n/*`, `src/test/*`.
- **Bootstrap/providers:** `AppProviders` создаёт `QueryClient`, подписывается на `settings-updated` (`useAppEvents`), устанавливает глобальные обработчики ошибок (`useFrontendDiagnostics`), применяет подтверждённую тему (`useThemeEffect`), загружает `appInfo`/`settings`, показывает loading/error states и оборачивает UI в `AppErrorBoundary` + `I18nProvider`.
- **State:** `Zustand` хранит только UI/session state (активная секция, collapsed sidebar, `settingsDirty`, `changesRepositoryPath`, временные уведомления); серверные данные (`appInfo`, `settings`, `changes` status/diff) — только в TanStack Query. Настройки обновляются в cache после подтверждённого `UpdateSettingsResponse`; theme/locale применяются только после подтверждения backend. Changes-кэш заполняется только успешными результатами операций и очищается при смене репозитория.
- **UI:** Sidebar/Topbar/Content/StatusBar, App Info (`GetAppInfoResponse` без `data_dir`), Settings form (locale/theme/mode), loading/error/success/dirty states, keyboard focus states, responsive layout, CSS Modules + design tokens light/dark/system. Фиктивные Git-разделы отсутствуют.
- **Settings:** локальный draft в `useSettingsForm` сохраняется при rerender/refetch; `beforeunload` и навигация при dirty предупреждают о несохранённых изменениях; reset возвращает к baseline; ошибка backend отображается безопасно, cache не обновляется.
- **Events/recovery:** `subscribeSettingsUpdated` очищает listener в unmount и защищён от позднего разрешения подписки; событие инвалидирует settings query; при пропущенном событии состояние восстанавливается через `settings_get` при mount/focus/повторном входе в раздел.
- **i18n/theme:** `en`/`ru` dictionaries с fallback на English; выбор сохраняется через backend settings; theme `system/light/dark` применяется через `data-theme` и `matchMedia` listener; CSS tokens поддерживают prefers-color-scheme.
- **Frontend diagnostics:** `FrontendDiagnosticReporter` санитизирует сообщения/operation, ограничивает частоту 20/60s, отбрасывает неизвестные error codes и поглощает собственные ошибки отправки, исключая бесконечные циклы; `AppErrorBoundary` и `useFrontendDiagnostics` отправляют render/unhandled/IPC/event errors через `report_frontend_diagnostic`.
- **Testing:** Vitest + Testing Library: 28 frontend tests (bootstrap/providers/AppShell, settings loading/error/success/draft/validation, update error, App Info via shell, IPC wrapper/error normalization, events subscription/cleanup, missed-event refetch, theme switching/system media, i18n, diagnostics sanitization/rate limit, Error Boundary, unhandled error hook). ESLint config добавлен (`eslint.config.js`).

---

## 3. SQLite Schema

### Accepted

Подтверждён состав таблиц:

- `repositories` — реестр репозиториев;
- `repository_metadata_cache` — кэш метаданных репозиториев;
- `app_settings` — настройки приложения;
- `user_preferences` — пользовательские предпочтения;
- `github_accounts` — метаданные GitHub-аккаунтов без токенов;
- `github_cache` — кэш GitHub-данных;
- `schema_migrations` — аудит применённых миграций и checksum.

### Proposed / Open

- Точные поля, ограничения и индексы сверх подтверждённой структуры таблиц — **Open**.
- Лимиты и политика кэшей, включая FIFO/TTL и допустимые размеры, — **Proposed/Open**.
- Алгоритм `path_key` и идентификации пути репозитория — **Open**; наличие поля в черновой миграции не делает алгоритм утверждённым.
- Детали startup reconciliation и восстановления БД сверх утверждённых в §2 направлений first-run/recovery — **Open**.
- Черновая миграция `0001_init.sql` отражает черновик, а не подтверждённую полную схему.

---

## 4. GitAdapter и Git CLI Security

### Accepted

- Git-операции разделены на интерфейсы по областям ответственности.
- Конкретный CLI Git engine реализует необходимые интерфейсы.
- `GitHandles` предоставляют типизированные handles.
- Git-команды строятся через типизированный `GitCommand` builder.
- Произвольный IPC `argv` отсутствует.
- Shell-интерпретация отсутствует; аргументы передаются без shell.
- Refs, revisions и pathspec валидируются.
- Пути передаются относительно repository root.
- Предусмотрена защита от path traversal и symlink escapes.
- Git output должен быть машиночитаемым.
- Токены не передаются в URL и аргументах команд.

### Proposed / Open

- Точные названия traits, их количество, сигнатуры и распределение методов для будущих Git-операций — **Proposed/Open** (для Stage 4 зафиксированы `GitChangesPort`/`ChangesService`/`CliGitChangesAdapter`, см. ниже). Формулировка «6 traits» не является утверждённой деталью.
- Конкретные флаги и переменные окружения Git вне Stage 4 (например, для будущих write-операций) — **Open**; для Stage 4 safety-флаги зафиксированы ниже.
- Точные числовые лимиты вне Stage 4 — **Open**; лимиты Changes/Diff зафиксированы в Stage 4.0 (см. ниже).
- `git2` — только **Proposed/Open** (read-only за feature flag после замеров, если будет утверждён).

### Stage 4 — Changes and Diff: Architecture Freeze (4.0)

**Статус:** архитектура Stage 4 утверждена пользователем и зафиксирована в подэтапе 4.0. Реализованы 4.1 Domain, 4.2 Git Infrastructure Foundations, 4.3 Git Status & Diff Parsing, 4.4 Git Changes Integration, 4.5 Operation Management, IPC & Error Mapping, 4.6 React Frontend Changes UI, 4.7 Git Changes Frontend Performance Optimization (разрешённый frontend-only объём), 4.7.1 Tauri Event Integration Fix (имена событий и исследование гонок/путей), 4.7.2 Independent Scrolling for Changes Panels (frontend layout), 4.8 Integration, Quality & Security Hardening (логика sanitizer/lifecycle/quality и документация без изменения защищённых компонентов) и 4.10 Production Blockers Remediation (F-01–F-04/F-06 и разрешённый объём F-05); Git write-операции и последующие этапы не начинались. В Stage 4.10 защищённые инварианты Database Actor shutdown/lifecycle, SQLite WAL/настройки/схема, Single-Instance Guard, типизированные Git args/flags/env и operation shutdown сохранены; новые зависимости/Windows features не добавлялись.

#### Границы слоёв и владение

- **Domain:** `domain/changes.rs` — независимые от Tauri/SQLite/Git CLI/IPC типы: `RepoPath`, `ChangeStatus`, `ChangedFile`, `DiffScope`, `DiffLineKind` (`Context`/`Addition`/`Deletion`), `DiffLine` (включая `no_newline: bool` для `\ No newline at end of file`), `DiffHunk`, `DiffStats`, `FileDiff` (включая `mode_changed: bool` для mode-only изменений).
- **Application:** `application/git_ports.rs` — порт `GitChangesPort`, типизированные `ChangesError`, mapping в `AppError`; `application/changes.rs` — `ChangesService`; `application/cancellation.rs` — `CancellationToken`; `application/operations.rs` — `OperationRegistry` (admission, operationId, state machine, TTL/budget, events abstraction, shutdown). Application зависит от Domain и порта, не от `std::process::Command`/Git adapter/Tauri.
- **Infrastructure:** `infrastructure/git/` — `GitCommand` builder, path validation, bounded process runner, status/diff парсеры, synthetic untracked diff (`untracked.rs`), `CliGitChangesAdapter` (`adapter.rs`; без собственного limiter). Git CLI вызывается только здесь.
- **Commands / IPC:** `commands/changes.rs` — DTO и команды `git_start_status`, `git_start_file_diff`, `git_get_operation`, `git_cancel_operation`; `commands/events.rs` — `git-operation-updated`; `app/operation_events.rs` — Tauri event sink.
- **React Frontend:** typed IPC wrappers `changesService`, event subscription, `useGitOperation` hook со stale/event recovery; полноценный Git UI реализован в Stage 4.6 (ChangesPage/ChangesFileList/DiffViewer, см. ниже). Frontend не запускает Git, не работает с filesystem/SQLite и не получает stderr/команды/абсолютные внутренние пути.

#### Git CLI Security

- Запуск только `std::process::Command::new("git")`; shell (`cmd /C`, PowerShell, `sh -c`) запрещён.
- Произвольный `argv` из frontend отсутствует; используется typed `GitCommand` builder.
- Обязательные опции: `--literal-pathspecs`, `--no-ext-diff`, `--no-textconv`, `--no-color`, `--` перед пользовательскими путями.
- Контролируемое окружение: `GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0`, `GIT_PAGER=cat`; внешний fsmonitor отключён (`-c core.fsmonitor=false`); внешние diff/textconv программы запрещены.
- `status`: `git --literal-pathspecs -c core.fsmonitor=false -c status.renames=true status --porcelain=v2 -z --untracked-files=all`.
- `diff`: `git --literal-pathspecs -c core.fsmonitor=false diff --no-ext-diff --no-textconv --no-color --find-renames --unified=3 [--cached] -- <path> [<old_path>]`.
- Frontend никогда не получает stderr, argv/команды, абсолютные пути и stack traces; внутренние причины пишутся в Rust tracing/`DiagnosticContext`.
- Ошибки преобразуются в `AppError` с безопасным сообщением и стабильными кодами; типизированный `GitError` остаётся внутренним.

#### Git Status

- Формат: `--porcelain=v2 -z --untracked-files=all`.
- Поддерживаемые состояния: `Modified`, `Added`, `Deleted`, `Renamed`, `Copied`, `TypeChanged`, `Unmerged`, `Untracked`; `None` для отсутствующей стороны.
- Staged (`index_status`) и unstaged (`worktree_status`) учитываются независимо; файл может иметь оба состояния.
- Rename/copy записи `2 ...` содержат `original_path`; untracked `?` — `worktree_status = Untracked`; unmerged `u` — `Unmerged`.
- Некорректные/неизвестные записи → внутренняя ошибка парсинга, не паника.

#### Diff Engine

- Unified Diff: заголовки файлов, несколько hunks, `Context` / `Addition` / `Deletion`, `No newline at end of file`, `Rename`, `Binary`, `Empty Diff`, mode-only изменения.
- Для untracked-файлов создаётся synthetic unified diff без изменения репозитория (bounded read ≤ 1 MiB); NUL/невалидный UTF-8 в содержимом → Binary.
- Rename: `--find-renames`; diff-ответ содержит `path`/`old_path` и hunks изменений.
- Binary: `is_binary = true`, hunks отсутствуют; Empty: hunks пусты, stats `0/0`; mode-only: пустые hunks + `mode_changed = true` (сохранение метаданных).
- Большой diff не возвращается частично как успешный результат: превышение лимита → типизированная ошибка `GIT_DIFF_TOO_LARGE`.

#### Утверждённые лимиты и параметры

Все значения — централизованные константы (не magic numbers); при превышении — типизированная ошибка; частичный/неполный Diff не считается успешным.

| Параметр | Значение |
|---|---|
| Git timeout | `10s` |
| Diff stdout limit | `2 MiB` |
| Git stderr limit | `64 KiB` |
| Untracked file read limit | `1 MiB` |
| Max Diff lines | `100 000` |
| Max parallel Git operations | `4` — Registry admission control (Stage 4.5) |
| Completed operation TTL | `5 minutes` |
| Max completed operations | `16` |
| Operation result memory budget | `16 MiB` |
| Operation shutdown timeout | `10s` |
| Status stdout limit | `8 MiB` — утверждён в Stage 4.3 |
| Cleanup timeout (kill/wait/reader join) | `1s` — утверждён в Stage 4.3 |

#### Process Runner

- stdout и stderr читаются **параллельно** (отдельные reader threads/channels); последовательное чтение stdout до EOF с последующим чтением stderr запрещено из-за риска deadlock.
- Ограниченное потребление памяти (лимиты выше); timeout 10s (таймер запускается до spawn/reader setup и применяется в цикле ожидания, как только дочерний процесс существует; блокирующий OS spawn таймаутом не прерывается); cancellation через `AtomicBool`.
- При отмене/превышении лимита/timeout: `child.kill()`, обязательный `child.wait()`, безопасное завершение/join reader threads; дочерних процессов не остаётся.
- Ожидаемые cancellation-исходы (`GIT_CANCELLED`, `OPERATION_ALREADY_FINISHED`, `OPERATION_NOT_FOUND`) логируются на debug-уровне, реальные ошибки и cleanup failures — warn/error; stderr не уходит в UI.

#### Cancellation и Operation Registry

- `operationId` идентифицирует отдельную операцию; `CancellationToken` — `Arc<AtomicBool>`.
- Отмена инициирует завершение соответствующего Git-процесса; процесс обязательно kill + wait.
- Повторная отмена идемпотентна; поздний результат отменённой операции не отображается в UI.
- Registry не растёт бесконтрольно: завершённые записи имеют TTL 5 минут, максимум 16 записей и общий бюджет 16 MiB; активные операции не вытесняются; одновременно допускается не более 4 активных Git-операций (единый admission control Registry); превышение — `TOO_MANY_OPERATIONS` (без неограниченной очереди).
- Frontend передаёт operationId (decimal string) и при abort/смене запроса вызывает `git_cancel_operation`; поздние результаты отменённых операций не показываются.

#### Paths и Encoding

- `RepoPath`: только relative components `Normal`; запрещены absolute, drive-relative, UNC, `..`, `.`, NUL и управляющие символы; внутреннее представление `/`.
- Symbolic links, ведущие за пределы репозитория, не читаются; canonicalized root + проверка вхождения; для отсутствующих (deleted/renamed) путей — лексическая проверка.
- `RepositoryRoot` проверяет существование `<root>/.git`, принимая `.git` directory и `.git` file marker (worktree/submodule); тип/symlink/reparse для `.git` отдельно не классифицируется и содержимое `.git` не читается — это принятая граница threat model, а не security boundary; containment/no-follow проверки untracked-чтения сохраняются (см. `docs/security.md`).
- Невалидный UTF-8 в содержимом файла → Binary.
- Невалидный UTF-8 в имени файла → `GIT_UNSUPPORTED_ENCODING`; lossy-преобразование запрещено.

#### IPC Contracts (Stage 4)

- Команды: `git_start_status`, `git_start_file_diff`, `git_get_operation`, `git_cancel_operation`; событие `git-operation-updated`.
- Request DTO: camelCase, `#[serde(deny_unknown_fields)]`; response DTO и enums — через единственный `ts-rs` в `src/types/generated/`; frontend runtime guards обязательны.
- DTO: `GetChangesStatusRequest/Response`, `ChangedFileDto`, `ChangeStatus`, `GetFileDiffRequest/Response`, `DiffScope`, `DiffLineKind`, `DiffLineDto`, `DiffHunkDto`, `DiffStatsDto`, `CancelChangesRequest/Response`.
- Форма invoke: `{ request: { repositoryPath, operationId, ... } }`; контракты детализированы в `docs/ipc-contracts.md`.
- Ошибки — через существующий `AppError` и стабильные Git коды в `docs/error-codes.md`; технические причины не сериализуются.

#### Frontend (Stage 4)

- TanStack Query — серверное состояние (`changes` status/diff queries); Zustand — только UI/session state; отдельные hooks `useChangesStatus`/`useFileDiff`; operationId и cancellation; защита от устаревших результатов (query keys + abort/cancel + cancelQueries).
- CSS Modules + существующие design tokens; Light/Dark/System; полная локализация EN/RU.
- Пока Repository Manager отсутствует, используется ручной ввод пути репозитория (Proposed UI-подход, зафиксирован в Stage 4.0); backend принимает `repositoryPath` в request.
- `ChangesPage`/`ChangesFileList`/`DiffViewer`: staged/unstaged/untracked группы, rename `old → new`, подсветка addition/deletion/context, binary/empty/loading/error/too-large states.

#### Порядок реализации Stage 4

| Подэтап | Цель / ожидаемый результат | Зависимости | Необходимые тесты | Критерии завершения |
|---|---|---|---|---|
| **4.0 Architecture Freeze** | Зафиксировать утверждённые решения, лимиты, контракты и порядок в существующей документации; код не меняется | Утверждённый архитектурный план Stage 4 | Не требуются (документационный подэтап) | Документы обновлены, код/Cargo/package не изменены, отчёт предоставлен |
| **4.1 Domain** | `domain/changes.rs`: `RepoPath`, `ChangeStatus`, `ChangedFile`, diff-модели и инварианты | 4.0 | Unit: path validation, enum/line invariants, сериализация доменных типов при необходимости | Domain компилируется, не зависит от Tauri/SQLite/Git/IPC, unit tests проходят |
| **4.2 Git Infrastructure Foundations** | `GitCommand` builder, path validation, bounded process runner, timeout/cancel/output caps, `GitError` | 4.1 | Unit: args/flags/env, path traversal/symlink, runner timeout/cancel/caps, parallel stdout/stderr, no orphan process | Runner kill+wait, лимиты централизованы, shell отсутствует, тесты проходят |
| **4.3 Git Status & Diff Parsing** | **Выполнено (в объёме Stage 4.3):** `status.rs` porcelain v2 `-z` parser (staged/unstaged/untracked/ignored/rename/copy/unmerged) и `diff.rs` Unified Diff parser (rename/copy/binary/empty/mode-only/no-newline, `MAX_DIFF_LINES`); adapter отложен; `STATUS_STDOUT_LIMIT = 8 MiB` и `PROCESS_CLEANUP_TIMEOUT = 1s` утверждены | 4.2 | Unit fixtures всех статусов/edge cases; integration temp repo; arbitrary/truncated input tests; status limit константа | ParsedStatus/ParsedDiff и typed parse errors реализованы, неизвестные/повреждённые записи не паникуют; adapter/Application/IPC не входят в 4.3 |
| **4.4 Git Changes Integration** | **Выполнено:** `GitChangesPort`, `ChangesService`, `CancellationToken` в Application; `CliGitChangesAdapter`, synthetic untracked diff (`untracked.rs`), typed `ChangesError`; staged/unstaged/untracked независимо; fail-fast limiter `MAX_PARALLEL_OPERATIONS = 4`; тесты Application/adapter/synthetic/integration | 4.2, 4.3 | Unit/application fake port; adapter temp repo staged/unstaged/rename/untracked/empty/errors; untracked limits/security/reparse/race; cancellation/cleanup; limiter | Adapter/Service возвращают Domain-модели, ошибки типизированы, cleanup сохранён, лимиты соблюдены, IPC/DTO не реализованы |
| **4.5 Operation Management, IPC & Error Mapping** | **Выполнено:** `OperationRegistry` (admission 4, u64 string operationId, state machine, TTL 5m/max16/16MiB, shutdown), async start/get/cancel, IPC DTO/commands `git_start_status`/`git_start_file_diff`/`git_get_operation`/`git_cancel_operation`, `git-operation-updated`, `ChangesError → AppError`, ts-rs DTO, frontend wrappers/event/hook | 4.1–4.4, Stage 2 error/ts-rs | Unit registry (IDs/overflow/states/TTL/eviction/budget/4-limit/panic/shutdown/race), IPC DTO/command mapping, mapping all codes, ts-rs consistency, frontend service/event/hook, real temp repo operation integration | Команды зарегистрированы, DTO generated/consistency проходят, ошибки стабильны и безопасны, cancellation/лимит 4/event recovery работают; shutdown упорядочен; тесты проходят |
| **4.6 React Frontend** | **Выполнено:** `ChangesPage`/`ChangesFileList`/`DiffViewer`, `changesModel`/`diffModel`, Changes UI в AppShell/i18n/styles, TanStack Query cache status/diff, `useGitOperation` integration, stale/race protection, cancel/retry, ручной ввод repositoryPath, custom windowed-рендер больших diff, i18n/theme/a11y tests | 4.5, Stage 3 frontend | Vitest: services/guards, hooks/cancel/stale, UI loading/error/rename/binary/empty/too-large, i18n/theme, AppShell nav, CSS token check | UI работает с IPC, не запускает Git, не показывает stderr/absolute paths, все строки i18n, тесты проходят |
| **4.7 Integration & Quality** | Temp-Git integration tests, security review, документация, `PROGRESS.md`, доступные проверки; исправление дефектов | 4.1–4.6 | Rust integration (temp repo), frontend integration, security/limit tests, audit flag/env/path | Все доступные проверки выполнены и зафиксированы честно; документация соответствует коду; Stage 5 не начат |

**4.6 выполнено; разрешённый frontend-only объём Stage 4.7 (Git Changes Frontend Performance Optimization), Stage 4.7.1 (Tauri Event Integration Fix), Stage 4.7.2 (Independent Scrolling for Changes Panels), Stage 4.8 Integration, Quality & Security Hardening и Stage 4.10 Production Blockers Remediation также выполнены (см. ниже). Git write-операции и последующие этапы — только после отдельного разрешения пользователя.**

#### Реализация Stage 4.2 — Git Infrastructure Foundations

- `infrastructure/git/`: `GitCommand` (typed `status`/`diff` command construction; `std::process::Command::new("git")`, `--literal-pathspecs`, `-c core.fsmonitor=false`, `--no-ext-diff/--no-textconv/--no-color`, paths после `--`, контролируемое окружение с `env_clear` + allowlist), `RepositoryRoot` (канонический root и проверка symlink-escape существующих путей), bounded process runner (параллельные reader threads, лимиты по мере чтения, timeout, cancellation через `AtomicBool`, `kill` + bounded `wait`, join reader threads, сохранение cleanup-ошибок), `CancellationToken`, централизованные `limits` и `GitError`.
- `PROCESS_CLEANUP_TIMEOUT = 1s` и `STATUS_STDOUT_LIMIT = 8 MiB` утверждены в Stage 4.3; исторические Proposed-пометки в отчёте 4.2 заменены фактическим статусом.
- Парсеры porcelain v2 / Unified Diff, `CliGitChangesAdapter`, `GitChangesPort`, `ChangesService`, IPC и React в 4.2 не реализовывались.

#### Реализация Stage 4.3 — Git Status & Diff Parsing

- **Status parser:** `infrastructure/git/status.rs` — строгий parser `git status --porcelain=v2 -z` с поддержкой записей `1`, `2`, `u`, `?`, `!`; проверяет NUL-терминацию, количество и разделители полей, XY statuses, submodule state, 6-значные octal modes, object IDs (40/64 hex), rename/copy score и source path. Исходные path bytes сохраняются без потерь; преобразование в `RepoPath` выполняется отдельно и строго (`try_path`/`try_original_path`), без lossy UTF-8.
- **Diff parser:** `infrastructure/git/diff.rs` — parser Unified Diff с `diff --git`, `index`, modes, `---`/`+++`, rename/copy metadata, binary metadata, `@@` hunks, context/addition/deletion, `\ No newline at end of file`, несколькими файлами и несколькими hunks. Проверяет последовательность секций, диапазоны hunk (включая valid zero-count ranges), соответствие counters, допустимость путей, UTF-8 заголовков/контента и лимит `MAX_DIFF_LINES = 100_000`; Git quoted paths декодируются без потерь. Diff не применяется к файлам.
- **Модели данных:** Domain `FileStatus` (`index`/`worktree` pair) и существующие `FileDiff`/`DiffHunk`/`DiffLine`/`DiffLineKind`/`DiffScope`/`DiffStats` переиспользованы; Infrastructure добавляет `ParsedStatus`, `StatusEntry`, `StatusKind` в `status.rs` и `ParsedDiff` в `diff.rs`. Модели не зависят от React/IPC.
- **Ошибки parsing layer:** `StatusParseError`/`StatusParseErrorKind` и `DiffParseError`/`DiffParseErrorKind` содержат только тип ошибки и числовую позицию (record/offset или line/file index), не содержат сырой Git output, пути или контент; маппинг в публичные `AppError` коды — Stage 4.5.
- **Ограничения:** synthetic untracked diff, `CliGitChangesAdapter`, `GitChangesPort`, `ChangesService`, `OperationRegistry`, IPC и React не реализовывались; Diff-контент в Domain представлен UTF-8 строкой, поэтому невалидный UTF-8 в diff content даёт типизированную ошибку `InvalidUtf8Content` (без lossy-преобразования).

#### Реализация Stage 4.4 — Git Changes Integration

- **`GitChangesPort`** (`application/git_ports.rs`): минимальный read-only порт с `get_status(repository_path, CancellationToken) -> Vec<ChangedFile>` и `get_file_diff(repository_path, path, old_path, scope, CancellationToken) -> FileDiff`; использует только Domain-типы и `application::cancellation::CancellationToken`. Application не импортирует Infrastructure, `std::process::Command` или Tauri.
- **`ChangesService`** (`application/changes.rs`): проверяет непустой repository path и инварианты запроса diff (`untracked` без old_path, old_path ≠ path), проверяет cancellation до/после вызова порта; поздний успешный результат после отмены преобразуется в `Cancelled`, типизированные ошибки порта и cleanup-детали сохраняются.
- **`CliGitChangesAdapter`** (`infrastructure/git/adapter.rs`): объединяет `RepositoryRoot`, `GitCommand`, `GitRunner`, `parse_status`, `parse_diff` и `synthetic_untracked_diff`.
  - `get_status`: `git status --porcelain=v2 -z` с `STATUS_STDOUT_LIMIT = 8 MiB`; статус-записи конвертируются в `ChangedFile` с независимыми staged/unstaged статусами; ignored-записи не входят в Domain-список; не-UTF-8 имя → `UnsupportedPathEncoding`.
  - `get_file_diff`: `Staged` → `git diff --cached`, `Unstaged` → `git diff`, `Untracked` → synthetic diff без запуска Git; пустой diff для tracked-файла возвращается как `FileDiff::empty`; multi-file/непредвиденный результат — typed error, частичный результат не возвращается.
  - Ошибки Git/парсеров/путей/untracked отображаются в `ChangesError`/`ChangesErrorKind`; cleanup-ошибки сохраняются отдельным `CleanupFailure` списком и не заменяют первичную причину.
  - Параллельность: в Stage 4.4 adapter содержал внутренний limiter; в Stage 4.5 он удалён, единым admission control стал `OperationRegistry` (max 4, fail-fast `TOO_MANY_OPERATIONS`, без очереди). Blocking Git-работа выполняется через `tokio::task::spawn_blocking`.
- **Synthetic Untracked Diff** (`infrastructure/git/untracked.rs`): строит `FileDiff` напрямую в Domain-модели, без генерации/повторного парсинга Unified Diff и без изменения файла/создания временных файлов.
  - `UNTRACKED_FILE_LIMIT = 1 MiB` проверяется по metadata до открытия, по metadata открытого handle и в процессе bounded-чтения (чанки по 8 KiB); `MAX_DIFF_LINES = 100_000` проверяется при построении additions; превышения → `UntrackedTooLarge`/`DiffTooLarge`.
  - Бинарные признаки (NUL, невалидный UTF-8, управляющие байты кроме `\n`/`\r`/`\t`) → `FileDiff { is_binary: true }` без lossy-преобразования; пустой файл → empty `FileDiff`; текст → один synthetic hunk `@@ -0,0 +1,N @@` с addition-строками и `no_newline` на последней строке при отсутствии завершающего newline.
  - Безопасность: только `RepoPath` + canonical `RepositoryRoot`; проверка каждого компонента на symlink/reparse point (атрибут `FILE_ATTRIBUTE_REPARSE_POINT` на Windows), запрет не-regular-file, canonical containment, открытие финального файла на Windows с `FILE_FLAG_OPEN_REPARSE_POINT`, проверка metadata открытого handle; snapshots `(length, modified)` до открытия/после чтения/по финальному пути обнаруживают удаление/изменение файла между проверкой и чтением.
  - Ограничение TOCTOU: абсолютная защита от гонок файловой системы не заявляется; использованы наиболее безопасные доступные средства (no-follow open, handle metadata, snapshots, повторная проверка пути), но замена/изменение файла внешним процессом в узком окне не исключается на уровне ОС.
- **Ошибки:** Application `ChangesError` различает repository/invalid path/неподдерживаемую кодировку, invalid request, Git executable-not-found/command failed/execution failed/output limit/timeout/cancelled, status/diff parsing с позицией и причиной, invalid status/diff result, untracked too large, diff too large, binary category, file read/changed/not regular/reparse point, too many operations, operation-not-found/already-finished/shutting-down/result-too-large и internal; cleanup-сбои вынесены в `CleanupFailure`. Публичный `AppError` mapping реализован в Stage 4.5.

#### Реализация Stage 4.5 — Operation Management, IPC & Error Mapping

- **`OperationRegistry`** (`application/operations.rs`): единственный экземпляр в `AppState`; не зависит от Tauri/IPC. Генерирует process-unique monotonic `u64` operationId (защищён от overflow, передаётся в JSON/DTO как decimal string, не переиспользуется, не является авторизацией). Состояния: `Running → Cancelling → Cancelled | Succeeded | Failed`; терминальное состояние устанавливается один раз; повторная отмена идемпотентна (`accepted=false` при `Cancelling`); cancel терминальной операции → `OPERATION_ALREADY_FINISHED`; отменённая операция не может позднее стать успешной; двойное завершение игнорируется; panic внутренней задачи преобразуется supervisor-ом в безопасную `Failed`-ошибку и освобождает admission.
- **Admission control:** `MAX_PARALLEL_OPERATIONS = 4` — единственный limiter в Registry (внутренний limiter адаптера удалён); 5-я активная операция получает `TOO_MANY_OPERATIONS` без постановки в очередь; слот освобождается при любом терминальном состоянии/panic; cancellation передаётся в `ChangesService → GitChangesPort → CliGitChangesAdapter → GitRunner`/untracked reader.
- **Асинхронный запуск:** start-команды проверяют вход/shutdown/admission, регистрируют `Running`, публикуют событие и возвращают operationId, не дожидаясь Git. Supervisor запускает `ChangesService` во вложенной Tokio-задаче (внутри adapter используется `spawn_blocking`), перехватывает её panic/JoinError, фиксирует терминальный результат; handles принадлежат Registry (не detached); shutdown ожидает их с ограниченным timeout.
- **TTL и память:** TTL `5 minutes` только для завершённых операций; максимум `16` завершённых записей; общий бюджет `16 MiB` оценивается по строкам/путям/metadata/hunks/header/error reasons с saturating-арифметикой; активные записи никогда не вытесняются; очистка/вытеснение выполняются opportunistically при registry-операциях без polling-loop. Oversized result → `ResultTooLarge`/`Failed` с диагностикой (`INTERNAL_ERROR`), cleanup-ошибки сохраняются.
- **Shutdown:** `OperationRegistry::shutdown()` (timeout `10s`) запрещает новые операции, переводит активные в `Cancelling`, отменяет токены, ожидает task handles, собирает cleanup failures; при превышении политики возвращает `OperationShutdownState::Unconfirmed` (`pending_operations > 0`) и сохраняет handles до повторного ожидания. Lifecycle вызывает shutdown операций до `shutdown_database`, затем возвращает код (1 при Unconfirmed/ошибке), и только после возврата `run_guarded` закрывает Single-Instance Guard; существующие Database Actor deadline/Close-инварианты не изменены.
- **Events:** Application abstraction `OperationEventSink`/`OperationUpdate`; Tauri-реализация `TauriOperationEventSink` устанавливает `AppHandle` в `setup` и эмитит `git-operation-updated` (`GitOperationUpdatedEvent`) после state update. Payload содержит operationId string, state, sequence, optional safe `AppError`, но не result/diff payload. Ошибка emit логируется и не откатывает состояние; Registry — источник истины, frontend восстанавливается через `git_get_operation`.
- **IPC commands/DTO:** `git_start_status`, `git_start_file_diff`, `git_get_operation`, `git_cancel_operation`; request DTO (`StartGitStatusRequest`, `StartGitFileDiffRequest`, `GetOperationRequest`, `CancelOperationRequest`) с camelCase + `deny_unknown_fields`; response DTO (`StartGitOperationResponse`, `GetOperationResponse`, `CancelOperationResponse`, `GitStatusDto`, `GitFileDiffDto`, `ChangedFileDto`, `DiffHunkDto`, `DiffLineDto`, `DiffStatsDto`, enums, `OperationIdDto`) и event DTO генерируются ts-rs в `src/types/generated/`. `GetOperationResponse` содержит `status`/`fileDiff`/`error` как nullable и `sequence: number` для stale-protection.
- **AppError mapping:** `ChangesError::to_app_error` в `application/git_ports.rs`; публичные коды Stage 4.5 (`GIT_REPOSITORY_NOT_FOUND`, `GIT_REPOSITORY_INVALID`, `GIT_EXECUTABLE_NOT_FOUND`, `GIT_EXECUTION_FAILED`, `GIT_TIMEOUT`, `GIT_CANCELLED`, `GIT_OUTPUT_INVALID`, `GIT_UNSUPPORTED_ENCODING`, `GIT_PATH_INVALID`, `GIT_DIFF_TOO_LARGE`, `GIT_FILE_TOO_LARGE`, `OPERATION_NOT_FOUND`, `OPERATION_ALREADY_FINISHED`, `TOO_MANY_OPERATIONS`, `INTERNAL_ERROR`) добавляются в `errors/codes.rs` и `docs/error-codes.md`; старые Proposed-имена Stage 4.0 не дублируются. Сообщения статические/безопасные, `details` не заполняется; stderr/пути/контент/cleanup/stack traces остаются в tracing/diagnostics.
- **Frontend integration (без Git UI):** `src/services/ipc/changesService.ts` typed wrappers Start/Get/Cancel с generated DTO guards; `src/services/events/gitOperationEvents.ts` typed listener с cleanup; `src/hooks/useGitOperation.ts` — operation state tracking, sequence stale-protection, recovery при пропущенном событии (refresh/focus/visibility), cancel/error/loading/cancelled handling, безопасное string-хранение operationId. Существующие AppProviders/QueryClient/Zustand/TanStack Query/Stage 3 UI не изменены; `src/types/ipc.ts` расширен guards, diagnostics allowlist дополнен новыми кодами.
- **Security review:** новых shell/команд/env не добавлено; DTO отклоняют unknown fields; path/operationId валидируются; operationId не используется как авторизация; события не содержат результатов; неограниченных очередей/задач/хранения нет; cleanup failures не попадают в frontend.

#### Реализация Stage 4.6 — React Frontend Changes UI

- **Компоненты/модели:** `src/features/changes/{ChangesPage,ChangesToolbar,ChangesFileList,ChangesFileItem,OperationIndicator,ChangesEmptyState,ChangesErrorState,DiffHeader,DiffViewer,DiffHunk,DiffLine,BinaryDiffNotice}.tsx`, `changesModel.ts`, `diffModel.ts`, `Changes.module.css`; `AppShell.tsx` добавляет секцию `changes`, `StatusBar.tsx` — её название, `appStore.ts` — `changesRepositoryPath`.
- **Данные/состояние:** status и diff запускаются только существующими typed IPC wrappers (`startGitStatus`, `startGitFileDiff`) и отслеживаются `useGitOperation`; Zustand хранит UI state (`changesRepositoryPath`), TanStack Query — кэш результатов (`queryKeys.changesStatus`/`changesDiff`/`changesDiffRoot`), обновляемый только успешными operation result; diff-кэш инвалидируется после успешного status. Запросы имеют generation-защиту от устаревших start/result; смена репозитория очищает выбранный файл, diff request и старые queries; ошибки локализуются по коду без raw backend-деталей; операции можно отменять и повторять; при unmount/новом запросе поздние ответы игнорируются.
- **File list/scope:** один элемент на `ChangedFileDto.path`; независимые badges staged/unstaged/untracked с текстом и символом; rename `oldPath → path`; дублирующиеся basename, Unicode, пробелы и длинные пути сохраняются. В `DiffHeader` переключаются только доступные `DiffScopeDto` (`staged`/`unstaged`/`untracked`).
- **Diff Viewer:** Unified и Side-by-side строятся из одного `GitFileDiffDto` без повторного Git-запроса; поддержаны hunks/line numbers/context/additions/deletions/несколько hunks/no-newline marker/rename/deleted/binary/empty/mode-only; side-by-side выравнивает пары deletion/addition. Большие diff (>200 строк) рендерятся собственным windowed-окном с фиксированной высотой строки и overscan/clamp; без внешней библиотеки виртуализации, без потери строк и без truncation длинных строк. Синтаксическая подсветка не добавлена (нет утверждённой библиотеки); текст выводится React-узлами без raw HTML.
- **i18n/themes/a11y:** полный `changes.*`/`nav.changes` в `en`/`ru` (включая error-code mapping); только существующие CSS tokens/CSS Modules (light/dark/system), глобальные focus-visible states, `aria-pressed`/roles/labels, `prefers-reduced-motion`. Новые UI/state-библиотеки и Cargo/package зависимости не добавлялись.
- **Тесты:** `ChangesPage.test.tsx` (10), `ChangesFileList.test.tsx` (2), `DiffViewer.test.tsx` (9, включая CSS token/theme/reduced-motion проверку), расширен `AppProviders.test.tsx`; итог **16 files / 61 tests passed**; `typecheck`/`lint`/`build` также passed.

#### Реализация Stage 4.7 — Git Changes Frontend Performance Optimization (frontend-only)

- **Отмена операций (`ChangesPage`, `operationCancellation`):** `startGitStatus`/`startGitFileDiff` отслеживают полученный `operationId` в рамках своего эффекта. Cleanup при Refresh, смене репозитория, выборе другого файла, смене `DiffScope`, замене запроса и unmount отменяет активную операцию через существующий `cancelGitOperation`; терминальные состояния не отменяются. Если `operationId` приходит после unmount/замены запроса, полученная операция тихо отменяется, а UI не обновляется. `cancelOperationSilently`/`requestCancelOperation` в `src/services/ipc/operationCancellation.ts` считают отмену успешной только при `accepted === true`, безопасно обрабатывают `OPERATION_ALREADY_FINISHED`, `OPERATION_NOT_FOUND`, повторную отмену и ошибки IPC. Явный `cancel` в `useGitOperation` дедуплицирует параллельные вызовы, не перезаписывает терминальное событие состоянием `cancelling`, а для `OPERATION_ALREADY_FINISHED` восстанавливает терминальный snapshot через `get_operation` (без ложного успеха отмены).
- **StrictMode:** запуск status/diff откладывается на один microtask с локальной проверкой `active` и sequence; throw-away mount effect в React StrictMode отменяется до отправки IPC. Глобальные флаги не используются, обычный повторный mount/Refresh продолжает запускать новую операцию; тест проверяет ровно один `git_start_status` под StrictMode.
- **Focus/Visibility recovery:** `useGitOperation` не вызывает `git_get_operation` для терминальных состояний (`succeeded`/`failed`/`cancelled`). Для `running`/`cancelling` focus/visibility выполняет silent single-flight recovery без переключения `isLoading` и без параллельных запросов; sequence/generation protection сохранены.
- **Порядок подписки и terminal events:** listener `git-operation-updated` регистрируется до первоначального `git_get_operation`; события, пришедшие во время subscribe/Get, применяются с sequence-проверкой. Если in-flight Get вернул snapshot старше уже полученного события, выполняется ограниченный reconciliation fetch (не polling); terminal event не теряется, stale response/event не перезаписывает новое состояние, ошибки IPC снимают loading и показывают ошибку. Unsubscribe выполняется при смене operationId/unmount.
- **Виртуализация `ChangesFileList`:** `ChangesFileList` и `ChangesFileItem` мемоизированы (`React.memo`), `basename`/badges вычисляются один раз на список, `t` передаётся prop вместо `useI18n` в каждом элементе, обработчики стабильны. Список рендерит только видимое окно + overscan 6 через собственный windowed-рендер с измерением высот (`ResizeObserver`, fallback-оценки 64/86 px), бинарным поиском offsets и абсолютным позиционированием строк; выбранный и focused элементы остаются смонтированными вне окна. Порядок, `aria-pressed`, `aria-setsize`/`aria-posinset`, rename/Unicode/длинные пути и все статусы сохранены. Реализованы Arrow/Page/Home/End-навигация по файлам (перемещает focus; Enter/Space активирует кнопку), прокрутка к выбранному элементу при выборе/изменении индекса и сохранение focus при обновлении списка; компромисс — вне видимого окна элементы доступны через стрелочную навигацию, а не через Tab.
- **Измерения/тесты:** `ChangesFileList.test.tsx` проверяет 100/1 000/5 000/10 000 файлов; в jsdom при fallback viewport 720 px и оценке строки 64 px смонтировано 18 `li` вверху/внизу и 24 в середине (лимит ≤25), выбранный/сфокусированный элементы добавляются в пределах лимита; проверены scroll/selection/refresh/focus/keyboard. `useGitOperation.test.tsx` и `ChangesPage.test.tsx` покрывают отмену, гонки cancel/terminal, StrictMode, focus/visibility terminal/running, порядок subscribe/Get, stale events/responses и IPC-ошибки. Итог **16 files / 94 tests passed**; `npm run typecheck`, `npm run lint`, `npm run build` passed. Rust/Cargo/IPC-контракты/DTO/Git-команды/SQLite/Database Actor/Single-Instance Guard не изменялись; Rust-проверки в Stage 4.7 не запускались. Full Tauri/release build и production launch не выполнялись.

#### Реализация Stage 4.7.1 — Tauri Event Integration Fix

- **Tauri event names:** runtime Tauri допускает только alphanumeric и `-`, `/`, `:`, `_`; точки недопустимы. Канонические имена без точек: `settings-updated` и `git-operation-updated`. Синхронизированы Rust-константы `SETTINGS_UPDATED_EVENT`/`GIT_OPERATION_UPDATED_EVENT` и emitters (`commands/settings.rs`, `app/operation_events.rs`), frontend-константы (`services/events/appEvents.ts`, `gitOperationEvents.ts`), `listen`/`subscribe` вызовы, diagnostics operation/message strings, Rust/TS tests и документация (`docs/ipc-contracts.md`, `docs/security.md`, root docs). Payload DTO (`SettingsUpdatedEvent`, `GitOperationUpdatedEvent`) не изменялись; ts-rs regeneration не требовалась.
- **Settings event lifecycle:** `settings_update` сохраняет настройки, затем best-effort эмитит `settings-updated`; ошибка emit логируется (`EVENT_EMIT_FAILED`) и не отменяет подтверждённый save. Frontend `appEvents` валидирует payload, `useAppEvents` инвалидирует settings query и снимает listener при unmount; восстановление через `settings_get` сохранено.
- **Git operation event lifecycle:** `TauriOperationEventSink` эмитит `git-operation-updated` после state update; payload содержит `operationId`, `state`, `sequence`, nullable `error`, но не result/diff. Registry остаётся источником истины; `useGitOperation` регистрирует listener до initial `git_get_operation`, проверяет sequence/stale события, снимает listener при смене `operationId`/unmount и восстанавливается через `git_get_operation`.
- **Cancellation race hardening:** `shouldRequestCancellation` в `operationCancellation.ts` разрешает cancel только для `running`/неизвестного состояния; `ChangesPage` не отменяет известные `terminal`/`cancelling` операции; `ChangesPage` синхронизирует state refs через `useLayoutEffect` (в Stage 4.8 заменено на `Map` по `operationId`, см. ниже); `useGitOperation.cancel` не отправляет cancel для терминальных/уже `cancelling` операций, дедуплицирует повторные вызовы, трактует `OPERATION_ALREADY_FINISHED` как benign terminal reconciliation (не успешную отмену), `OPERATION_NOT_FOUND` — как отсутствующую операцию без бесконечных повторов; silent cleanup по-прежнему возвращает успех только при `accepted === true` и не скрывает дефекты. `OperationRegistry`/backend cancellation semantics не менялись.
- **Repository path / `GIT_REPOSITORY_INVALID`:** аудит подтвердил, что frontend передаёт обрезанный непустой `repositoryPath`, не запускает backend при пустом пути, отменяет/игнорирует устаревшие операции после смены пути и не показывает stale-ошибки старого репозитория. `GIT_REPOSITORY_INVALID: repository root has no .git entry` возвращается backend для существующей директории без `.git` (например, подкаталога/нерепозитория); `RepositoryRoot::new` сохраняет canonicalization и проверку `.git`, принимает как `.git` directory, так и `.git` file (worktree/submodule). Добавлены unit test для `.git` file marker и integration test с реальным `git worktree add`; security-проверки не ослаблены.
- **Проверки:** frontend `npm run typecheck`, `npm run lint`, `npm run test` (16 files/101 tests), `npm run build` — passed; Rust `cargo fmt --check`, `cargo check --all-targets --features test-support`, `cargo test --features test-support` (200 unit + 19 integration), `cargo clippy --all-targets --all-features -- -D warnings` — passed. Database Actor, Single-Instance Guard, Git command flags/security, SQLite schema/migrations и shutdown lifecycle не изменялись; full Tauri/release build и production launch не проверялись.

#### Реализация Stage 4.7.2 — Independent Scrolling for Changes Panels (frontend layout)

- **Удалён общий скролл страницы Changes:** `AppShell` для активного раздела `changes` добавляет `contentChanges` (`display:flex; flex-direction:column; overflow:hidden; min-height:0; min-width:0`) поверх `.content` (для остальных разделов `.content` сохраняет `overflow:auto`). `.workspace` AppShell получил `height:100%; overflow:hidden; min-height:0`, чтобы grid-row `minmax(0,1fr)` не растягивался содержимым.
- **Фиксированная высота Changes:** `.changesPage` — flex column с `flex:1 1 0; height:100%; min-height:0; overflow:hidden`; `.toolbar` — `flex:0 0 auto`; `.contentArea` — flex column `flex:1 1 0; min-height:0; overflow:hidden`; `.workspace` — grid с `grid-template-rows:minmax(0,1fr)`, `flex:1 1 0; height:100%; min-height:0; overflow:hidden`.
- **Левая панель файлов:** `.fileListPanel` — flex column с `height:100%; min-height:0; overflow:hidden`; `.panelHeader` — `flex:0 0 auto` (заголовок и счётчик неподвижны); `.fileListViewport` — `flex:1 1 0; min-height:0; overflow-y:auto; overflow-x:hidden; overscroll-behavior:contain`. Виртуализация, `ResizeObserver`, измерения высот, overscan, scroll-to-selected, keyboard/focus/ARIA сохранены.
- **Правая панель Diff:** `.diffPanel` — flex column `height:100%; min-height:0; overflow:hidden` (удалён прежний `min-height:320px`); `.diffHeader` и `.sideColumnLabels` — `flex:0 0 auto` (неподвижны); `.diffBody` — flex column `flex:1 1 0; min-height:0; overflow:auto`; `.diffViewer` — `flex:1 1 0; min-height:0; overflow:hidden`; `.diffViewport` — `flex:1 1 0; min-height:0; overflow:auto` (удалён `max-height:min(68vh,720px)`). Горизонтальная прокрутка длинных строк остаётся внутри diff viewport; обе панели прокручиваются независимо через собственные scroll-контейнеры. При `<900px` workspace переключается на `grid-template-rows:minmax(0,0.4fr) minmax(0,0.6fr)` без фиксированных `max-height`/`min-height`.
- **Тесты и проверки:** добавлены статическая проверка layout CSS (`DiffViewer.test.tsx`), runtime jsdom-тест независимых `scrollTop` двух контейнеров, выбора файла вне видимой области, состояний empty/loading/error и resize, а также проверка `contentChanges` в `AppProviders.test.tsx`. Итог: **16 files / 105 tests passed**; `npm run typecheck`, `npm run lint`, `npm run test`, `npm run build` — passed. Rust-код не изменялся в Stage 4.7.2 (последние проверки Stage 4.7.1: 200 unit + 19 integration). Реальная проверка в Tauri WebView не выполнялась; jsdom не подтверждает реальную геометрию/инерцию прокрутки WebView, runtime verification рекомендуется отдельно.

#### Реализация Stage 4.8 — Integration, Quality & Security Hardening

- **T1 — Security (diagnostics sanitizers):** `application/diagnostics.rs` и `src/services/ipc/diagnosticsService.ts` синхронно переведены на линейный сканер: заголовки Authorization/Proxy-Authorization/Cookie/Set-Cookie (case-insensitive, `:` и `=` формы, значение до конца строки), чувствительные key assignments (`:`/`=`, пробелы вокруг разделителя), известные GitHub token prefixes, делимитированные (кавычки/скобки) и неэкранированные абсолютные пути (unquoted — до конца строки во избежание частичной утечки); stack-trace/truncation лимиты сохранены. Добавлены Rust/frontend тесты на все поддерживаемые формы, mixed text и safe-text negative; `docs/security.md` явно перечисляет форматы и ограничения heuristic sanitizer.
- **T2 — Operation lifecycle cleanup ordering:** `ChangesPage` хранит наблюдаемое состояние операций в `Map<operationId, state>` (отдельно status/diff) вместо ref, сбрасываемого layout-effect при замене запроса; cleanup читает состояние конкретного `operationId` и удаляет запись. Terminal/`cancelling` операции не отменяются при Refresh/смене файла/scope/repository path/новой generation; running-cancel, late operationId, StrictMode microtask, sequence/generation и stale-result guards сохранены. `OperationRegistry` и backend cancellation semantics не изменялись.
- **T3 — Real Tauri/WebView runtime verification:** выполнен реальный `npm run tauri dev` с изолированным временным `LOCALAPPDATA` (пользовательские данные не затронуты) и WebView2 remote debugging без новых зависимостей. Подтверждены реальные события `settings-updated` и `git-operation-updated`, state transitions `running → succeeded` и `running → cancelling → cancelled`, benign повторная отмена, отсутствие cancel-событий для terminal-операций при смене файла/Refresh/смене репозитория, layout/scroll/fixed headers/горизонтальный scroll только внутри diff, реальные wheel-события, resize 1080×700 и восстановление, worktree `.git` file, empty/loading/error states, репозитории со 100/1 000/10 000 файлов (bounded mounted rows, загрузка ~272/276/677 ms в dev WebView). Полный production/release build не проверялся.
- **T4 — Quality hardening:** `aria-label` diff-панели использует `changes.diff.panelLabel` при отсутствии выбранного файла; DiffViewer строки/ячейки помещены в `role="table"` (`role="rowgroup"` в virtual window); `ChangesFileList` удаляет heights исчезнувших файлов без сброса scroll/лишних re-render; `GitRunner` запускает timeout budget до spawn/reader setup (ограничение блокирующего OS spawn задокументировано); benign cancellation outcomes (`GIT_CANCELLED`, `OPERATION_ALREADY_FINISHED`, `OPERATION_NOT_FOUND`) логируются debug в application/commands/runner (реальные ошибки и cleanup остаются warn/error); `RepositoryRoot` `.git` marker threat model задокументирован без изменения проверок; performance notes (clone snapshot под mutex, DTO copies, sync get/cancel handlers, event emit под mutex) оставлены без рефакторинга и оценены по dev runtime логам как низколатентные (не production benchmark).
- **T5 — Documentation:** синхронизированы `ARCHITECTURE.md`, `ROADMAP.md`, `PROJECT_CONTEXT.md`, `README.md`, `AGENTS.md`, `docs/ipc-contracts.md`, `docs/security.md`, `PROGRESS.md`, `CHANGELOG.md`; исправлены порядок 4.7/4.7.1/4.7.2, устаревший статус Stage 1 в ROADMAP, путь ts-rs, перечень `deny_unknown_fields`, дубли раздела Events.
- **Проверки:** `cargo fmt --check`, `cargo check --all-targets --features test-support`, `cargo test --features test-support` (**207 unit + 19 integration**), `cargo clippy --all-targets --all-features -- -D warnings` — passed; `npm run typecheck`, `npm run lint`, `npm run test` (**16 files / 119 tests**), `npm run build` — passed. Commit/push не выполнялись; Stage 5 не начат.

#### Реализация Stage 4.10 — Production Blockers Remediation (F-01–F-06)

- **F-01 Recovery fail-closed:** `infrastructure/database/startup.rs` проверяет `recovery.json`, `recovery.json.tmp`, `data.failed-*`, `data.restore-*`, `data.corrupt-*` через symlink metadata без следования и блокирует запуск до открытия БД с `DB_RECOVERY_REQUIRED`; `NotFound` отличается от прочих ошибок metadata/read_dir/access, ошибки доступа fail-closed; symlink/reparse layout paths (`EasyGit` root, `data`, `backups`, `easygit.db`) отклоняются без следования; recovery-артефакты и canonical DB/WAL/SHM не изменяются. Recovery UI/процедуры и first-run marker/state machine не реализовывались и остаются **Open**.
- **F-02 Zero-byte DB / fresh gate:** существующий zero-byte `easygit.db` блокируется до `Connection::open` (`DB_UNSUPPORTED_LAYOUT`) и сохраняется byte-for-byte; существующая ненулевая, но неинициализированная/пустая, повреждённая или too-new БД отклоняется без изменения; fresh-миграция разрешена только для `StartupMode::FirstLaunch` (после успешной startup inspection); валидная старая схема проходит проверку schema version и pre-configuration integrity, затем backup и миграцию.
- **F-03 Early startup diagnostics:** `logging/early.rs` пишет `error_code`/`primary`/`cleanup` в Windows debugger (`OutputDebugStringW`) и sanitized persistent bootstrap log `logs/startup-error.log` (fallback `%TEMP%\EasyGit\startup-error.log`); `app/lifecycle.rs` сообщает ошибки AppPaths, runtime dirs, logging init, DB startup, Tauri build и cleanup; `logging::init` возвращает `LoggingInit { guard, file_sink_error }` без `.ok()`-скрытия; primary и cleanup ошибки (включая `cleanup.other` и `DbError::BackupFailed.cleanup_failures`) логируются раздельно; sanitizer применяется до записи. Native Windows error dialog не добавлен: он потребовал бы нового Windows API feature/FFI/dependency сверх разрешённого объёма; ограничение документировано.
- **F-04 Backup temp/ownership:** `migrations.rs` резервирует temp эксклюзивно через `OpenOptions::create_new(true)` с retry на `AlreadyExists` и уникальными именами; existing final backup не перезаписывается; cleanup удаляет только temp текущей попытки; ошибки cleanup возвращаются отдельно (`DbError::BackupFailed { message, cleanup_failures }`); stale temp и verified backup сохраняются.
- **F-05 Production/release process:** добавлен `panic = "unwind"` в `[profile.release]` (Worker/Observer panic containment), создан `docs/release.md` с фактическими командами, наблюдаемыми версиями инструментов, Open-решениями и ограничениями; package manager/app identifier/data path/DB name/лицензия/min OS/signing/updater/WebView2/toolchain pinning не выбирались самостоятельно. Release build/runtime verification results фиксируются в `PROGRESS.md`.
- **F-06 Git executable discovery:** добавлен typed resolver `infrastructure/git/git_executable.rs`: well-known Windows Git locations (`ProgramFiles`, `ProgramFiles(x86)`, `LOCALAPPDATA\Programs`) → только абсолютные `PATH` entries; пустые/относительные entries, directories, `.cmd`/`.bat` отклоняются; canonical absolute path передаётся в `GitCommand::prepare`/`GitRunner::run` как `Command::new(executable)`; поддерживаются spaces/Unicode; при отсутствии — безопасный `GIT_EXECUTABLE_NOT_FOUND` без путей/`PATH`; shell/`where.exe`/PowerShell/cmd/registry/disk scan не используются. Флаги, controlled environment, timeout/cancellation/cleanup не изменялись. Custom executable setting отсутствует (не выдумывался).

- **Stage 5.1 Write Infrastructure + Hardening H1–H5 реализован (infrastructure only):** additive migrations v2 `operation_recovery_journal` и v3 `0003_recovery_verification.sql` (только через существующий Database Actor; текущие recovery-транзакции используют `TransactionBehavior::Immediate` как факт реализации, но `TransactionBehavior` как архитектурная политика остаётся Open; ACK после COMMIT). Recovery journal v3 содержит process/recovery evidence и SQL triggers: допустимые phase transitions, immutable resolved/outcome/confirmation/identity, запрет удаления, запрет resolved Unknown/blocking diagnostics, запрет resolve без trusted process confirmation + local/remote evidence, ack не снимает block; legacy v2 resolved rows конвертируются в `outcome_recorded`/`process_state=unknown`/`recovery_state=blocked` (`legacy_v2_resolution_without_v3_evidence`), legacy metadata сохраняется внутри `recovery_requirements_json` без отдельных typed-полей в `RecoveryJournalEntry`. Актуальная application-модель — `RecoveryService` (совместимый `RecoveryCoordinator` — только alias): admission states `Open/BlockedByUnconfirmed/Recovering/Starting/UncertainAdmission/Closing`, no mutex across DB await, lost ACK/timeout fail-closed `UncertainAdmission`, stale reservation/closing protection, shutdown `begin_closing()` до operations/DB shutdown; startup order Guard → DB open → journal load fail-closed → blocks → bounded local inspection (≤16 entries/500ms/entry/2s total) → persist trusted confirmations → reload → Tauri UI. H1: `GitExecutable`/`GitProcessSpec` (private fields, absolute non-symlink `.exe`, validated `Vec<OsString>` args с NUL rejection, typed `GitExecutionProfile` 10s/60s/120s, stdin limit и controlled environment allowlist), `ProcessLaunchConfig` удалён, read-only `GitCommand` сохраняет typed command builder; `JobProcess`/`WindowsJobProcessLauncher`/`job_process` privatized; `DurableLauncher` — intended boundary для будущих production операций, `launch_prepared` имеет `pub(crate)` visibility. H2: `ProcessConfirmation` — private fields, validated `pub(crate)` constructor `from_trusted_observation`, текущие production call sites `JobProcess::confirm_and_terminate`/`recover_named_job`, test-only constructors; trust обеспечивается crate/module boundary + validation + Database Actor validation (не cryptographic attestation, не compile-time sealed producer guarantee); centralized blocking/non-blocking cleanup diagnostics; reader result wait ограничен через `recv_timeout`, но последующий `JoinHandle::join()` и `stdin_writer.join()` не имеют отдельного timeout; `recover_named_job` bounded, checks PID/creation/session (NotFound не proof), never `TerminateProcess` вне Job. H3/H4: `verify_and_resolve_recovery_entry` — атомарная Immediate transaction с проверкой identity/evidence/classification; `DurableJob::complete` требует terminal outcome, подтверждённое завершение процесса, matching trusted confirmation, evidence и atomic verify/resolve ACK; launch failure never resolves; journal errors сохраняют durable unresolved state/block. H5: `RecoveryService::begin_durable_launch`/DurableLauncher admission/launch protocol проверяется тестами, но **подключён к production write IPC Stage 5.2 (Stage/Unstage/Commit), Discard отложен; remote команды не подключены. Startup policy: bounded inspection, confirmation только при достаточных доказательствах, иначе блокировка/Unknown; автоматический orphan Job kill отсутствует, решение об auto-termination остаётся **OPEN**; manual resolution для ambiguous Push/Pull/AliveOutsideJob обязательна и не реализована; отдельный explicit manual flow для failed trusted NotCreated Stage/Unstage/Commit реализован в Stage 5.2.7; full recovery UI/first-run не реализованы. Production JobProcess использует `WaitForSingleObject` для process wait/cleanup; ADR-006 `ProcessTree`/`TerminationHandle`/`ExecutionResources` остаются Proposed/Open и не реализованы. `TransactionBehavior` остаётся Open; текущие typed journal metadata не предназначены для credentials/secrets, а `evidence_json` допускает произвольный JSON object без schema-level secret filtering — future Stage 5.2+ producers обязаны использовать sanitized/minimal structured evidence и не помещать credentials/URL userinfo/stderr/file contents/секреты в journal. Stage 5.2 реализует Stage/Unstage/Commit, typed evidence и IPC v2; Discard отложен; Fetch/Push/Pull, remote verification/GCM/browser и recovery UI не реализованы. Единый `UNVERIFIED` checklist — в `PROGRESS.md`; сам hardening не является Git write/remote feature completion.

---

## 5. JobManager и ADR-006

### 5.1. Состояния

- `Queued` — job создан, но выполнение не начато. Job не владеет per-repo lock, процессом и `ExecutionResources`.
- `Running` — CAS `Queued → Running` успешно выполнен. Runner получает per-repo lock и `ExecutionResources`; здесь же может происходить ожидание lock и захват ресурсов. Git-операция может быть ещё не запущена.
- `Finishing` — операция завершилась, была отменена, истёк timeout, произошла перехваченная паника, либо отмена прервала ожидание lock. В `Finishing` выполняются post-state refresh (если он предусмотрен; обязательность в конкретных сценариях — **Proposed/Open**, см. §5.9), сериализация результата и cleanup.
- `Completed` — терминальное состояние с доверенным `JobCompletion` (`Succeeded`, `Failed`, `Cancelled`, `TimedOut`; точные payload-типы — **Proposed/Open**).
- `Abandoned` — терминальное состояние без доверенного `JobCompletion`.

`ProcessTree` принадлежит runner; `TerminationHandle` — дубликат handle в `JobEntry`.

### 5.2. CAS-переходы

| Из \ В | Queued | Running | Finishing | Completed | Abandoned |
|---|---|---|---|---|---|
| **Queued** | — | **Разрешён:** runner выигрывает CAS до захвата per-repo lock и `ExecutionResources`. При проигрыше CAS runner не захватывает ресурсы и не начинает выполнение. | **Proposed/Open:** рассматриваемый путь для shutdown или отмены до старта — `Queued → Finishing → Completed(Cancelled, ...)`; ресурсы и процесс отсутствуют, в `Finishing` формируется и сериализуется синтетический результат отмены. Окончательный маршрут не утверждён. | **Не утверждён как Accepted-маршрут.** Выбор между прямым `Queued → Completed` и переходом через `Finishing` — **Open**; прямой переход не представлен окончательно запрещённым. | **Только аварийная фиксация:** невозможность безопасно завершить job или повреждение записи; по нормативному порядку ресурсов и процесса нет. Условия — **Open**; `Completed` запрещён. |
| **Running** | — | — | **Разрешён:** после завершения операции, ошибки, отмены, timeout или перехваченной паники; при отмене во время ожидания per-repo lock; при ошибке захвата lock/ресурсов после успешного CAS. Переход выполняется до post-state refresh (если он выполняется), сериализации и cleanup; cleanup является частью `Finishing`. | **Запрещён, включая shutdown-путь.** | **Только аварийное исключение:** паника вне перехвата, разрушение/abort runner-а, потеря runner-а или невозможность перевести его в `Finishing`. Не применяется для штатной отмены B/C, если runner может войти в `Finishing`. Cleanup не считается подтверждённым. Условия — **Open**. |
| **Finishing** | — | — | — | **Разрешён:** после post-state refresh (если он предусмотрен; обязательность — **Proposed/Open**, см. §5.9), сериализации результата или безопасного fallback до освобождения guard/lock, cleanup, подтверждения завершения процессов либо `NoProcess`, `resources_dropped == true`, освобождения per-repo lock, очистки `TerminationHandle`, выполнения всех инвариантов и выигранного publication gate/CAS. | **Разрешён:** `Unconfirmed`, ошибка cleanup или освобождения ресурсов, паника в `Finishing`/cleanup, невозможность fallback-сериализации, потеря runner-а или shutdown timeout. |
| **Completed** | — | — | — | — (терминальное состояние) | — |
| **Abandoned** | — | — | — | — (терминальное состояние) | — |

Все переходы вне таблицы запрещены. После публикации `Completed` или `Abandoned` терминальное состояние не изменяется.

### 5.3. Единый порядок завершения выполнявшейся job

```text
Queued → Running → Finishing → Completed
```

1. Операция завершается успешно или с ошибкой, отменяется, истекает timeout, либо возникает перехваченная паника. Сюда же относятся отмена во время ожидания per-repo lock и ошибка захвата ресурсов после успешного CAS.
2. Runner выполняет CAS `Running → Finishing`. Cleanup ещё не считается завершённым: он выполняется в `Finishing`.
3. В `Finishing` выполняются:
   - post-state refresh, если он предусмотрен (обязательность в конкретных сценариях — **Proposed/Open**, см. §5.9);
   - сериализация результата **до освобождения guard/lock**;
   - cleanup: при необходимости — инициация и подтверждение завершения всей группы процессов; освобождение ресурсов и per-repo lock; очистка `TerminationHandle`; установка `resources_dropped`.
4. Проверяются все инварианты `Completed`.
5. Только после этого выполняется публикация `Finishing → Completed`. Если безопасное завершение доказать невозможно — `Finishing → Abandoned`.

Точный внутренний порядок refresh и подтверждения завершения процессов внутри `Finishing`, кроме обязательного условия «сериализация до освобождения guard/lock», остаётся **Open**.

### 5.4. Shutdown-порядок

1. Под manager lock устанавливается `shutting_down = true`; новые `start` получают `AppError::SHUTTING_DOWN`.
2. Отменяются ожидающие и выполняющиеся jobs.
3. Для `Running`/`Finishing` сигнализируется отмена; при необходимости инициируется завершение process tree и ожидается подтверждение завершения всей группы процессов.
4. Ожидается cleanup: `resources_dropped`, освобождение per-repo lock и очистка `TerminationHandle`.
5. Для выполнявшихся jobs `Completed` публикуется только после прохождения `Finishing`, сериализации и выполнения всех инвариантов; маршрут публикации never-started job остаётся **Proposed/Open**.
6. Если безопасное завершение или cleanup доказать не удалось — публикуется `Abandoned`, без публикации `Completed`.

Для never-started job в `Queued`:

- **Accepted:** shutdown или отмена выигрывают CAS раньше runner-а и не допускают запуск;
- **Accepted:** ресурсы и процесс отсутствуют; `Queued` job не владеет per-repo lock, процессом и `ExecutionResources`;
- **Proposed/Open:** рассматриваемый путь — `Queued → Finishing → Completed(Cancelled, ...)` с синтетическим результатом; выбор между этим путём и прямым `Queued → Completed` остаётся Open;
- **Proposed/Open:** применение `SkippedAtShutdown` к never-started job при shutdown и его область (только сценарий A или также B при shutdown) не утверждены; обычная пользовательская отмена не должна автоматически получать shutdown-признак;
- **Proposed/Open:** обязательность post-state refresh для never-started job не подтверждена; без refresh актуальность состояния не считается подтверждённой;
- **Accepted:** при невозможности сериализации или нарушении инвариантов — `Abandoned`;
- **Proposed/Open:** переход never-started jobs через `Finishing` и точное DTO-представление `SkippedAtShutdown` остаются незакрытыми.

Аварийный `Drop`/abort может освободить lock до подтверждения завершения процесса, но:

- новые jobs уже отклоняются;
- это не даёт права публиковать `Completed`;
- при отсутствии подтверждения завершения и cleanup job получает `Abandoned`.

Числовые параметры shutdown (grace period, abort wait, termination timeout) — **Open**.

### 5.5. Инварианты `Completed`

**Accepted:**

- `Completed` публикуется только при одновременном выполнении всех применимых условий ниже.
- Для выполнявшихся jobs (`Running`) штатный путь завершения проходит через `Finishing`; переход `Running → Completed` запрещён. Cleanup является частью `Finishing`.
- Терминальный результат должен быть сериализован (успешно либо с безопасным fallback) до публикации `Completed`; для выполнявшихся jobs и маршрута через `Finishing` — до освобождения guard/lock.
- termination proof — `NoProcess` или `Confirmed`, никогда `Unconfirmed`;
- завершение существовавшего/возможного процесса подтверждено корректным механизмом завершения всей группы процессов; `TerminateJobObject` или закрытие handle сами по себе подтверждением не являются;
- `resources_dropped == true`;
- per-repo lock освобождён;
- `TerminationHandle` очищен;
- `Queued` job не владеет per-repo lock, процессом и `ExecutionResources`; для never-started job подтверждено отсутствие/освобождение всех ресурсов;
- ни один другой публикатор не выиграл терминальный переход;
- терминальный снимок доступен waiter-ам.

`Failed` — допустимый исход внутри `Completed` только при выполнении всех этих условий. Ошибка cleanup, `Unconfirmed`, паника вне перехвата или в cleanup запрещают `Completed`. `Cancelled` и `TimedOut` — отдельные исходы `Completed`, а не `Failed`.

**Proposed / Open:**

- Маршрут `Completed` для never-started job: `Queued → Finishing → Completed` или прямой `Queued → Completed` — **Open**. Переход через `Finishing` является предлагаемым вариантом, а не Accepted; прямой переход не является окончательно запрещённым, пока решение Open.
- Условия аварийного `Queued → Abandoned` — **Open**.

### 5.6. Семантика `Abandoned`

**Accepted:**

- `Abandoned` означает отсутствие доверенного `JobCompletion`.
- `Abandoned` не означает, что дочерний процесс или его потомки гарантированно завершены.
- При `Unconfirmed` система не утверждает, что процесс или его потомки завершились.
- После `Abandoned` запрещено публиковать `Completed`; позднее обнаруженное завершение процесса не изменяет терминальное состояние job.
- `Abandoned` не является `Completed(Failed)` и не отображается как обычный `Failed`.
- Система сохраняет доступную диагностическую информацию о неопределённом завершении (critical-лог и отдельная семантика ошибки для waiter-ов).

**Proposed / Open:**

- Состав диагностических полей, формат хранения, срок хранения и API диагностики — **Open**.
- Конкретные коды ошибок waiter-ов (`JOB_ABANDONED`, `SHUTTING_DOWN`, `JOB_NOT_FOUND` и др.) — **Proposed/Open**.
- Диагностика не должна содержать секреты и не должна утверждать завершение процесса, если оно не подтверждено.

### 5.7. `NoProcess`, `Confirmed`, `Unconfirmed`

| Значение | Смысл | Следствие |
|---|---|---|
| `NoProcess` | Доказано, что дочерний процесс не создавался | Это не подтверждённое убийство процесса; ресурсы job всё равно должны быть освобождены |
| `Confirmed` | Процесс существовал, и завершение всей группы процессов подтверждено корректным механизмом | Допустимо для `Completed` при остальных инвариантах |
| `Unconfirmed` | Процесс существовал или мог существовать, но завершение не подтверждено | Всегда ведёт к `Abandoned`; `Completed` запрещён |

При сомнении выбирается `Unconfirmed`, а не `NoProcess`.

**Proposed / Open:**

- Явная типовая модель `NoProcess`/`Confirmed`/`Unconfirmed`, типовая изоляция runner-а, capability-токены и запрет процессных API для `NoProcess` — **Proposed/Open**, если нет прямого подтверждения первоисточником.
- Конкретный механизм подтверждения завершения всей группы процессов: `WaitForSingleObject` на Job Object, `child.wait()`, их комбинация или иной корректный механизм — **Proposed/Open**. `child.wait()` сам по себе подтверждает только прямого ребёнка, а не всех потомков.
- Использование одновременно `WaitForSingleObject` и `child.wait()` не является Accepted-деталью. Вне ADR-006: production Stage 5.1 JobProcess использует `WaitForSingleObject` для ожидания process handle и cleanup; это не означает реализацию `ProcessTree`/`TerminationHandle`/`ExecutionResources` (они остаются Proposed/Open).

### 5.8. Отмена jobs: сценарии A, B, C

`Cancelled` — исход внутри `Completed`. `SkippedAtShutdown` — причина/признак отмены, а не отдельный `JobStatus`; точное DTO-представление — **Proposed/Open**. Область применения `SkippedAtShutdown` (в частности, только сценарий A или также B при shutdown) — **Open**; обычная пользовательская отмена и shutdown-отмена различаются.

| Сценарий | Состояние и CAS | Ресурсы и Git | Путь и результат | Post-state refresh | Примечания |
|---|---|---|---|---|---|
| **A — отмена в `Queued`** | Runner ещё не выиграл CAS `Queued → Running`; shutdown или отмена выигрывают CAS раньше runner-а | Per-repo lock и `ExecutionResources` не захвачены; Git-операция не начиналась; `Queued` не владеет ресурсами | **Proposed/Open:** `Queued → Finishing → Completed(Cancelled, ...)` или прямой `Queued → Completed` — выбор не утверждён; при невозможности сериализации/нарушении инвариантов → `Abandoned` | **Proposed/Open:** обязательность refresh не подтверждена; без подтверждения актуальность состояния не считается доказанной | `SkippedAtShutdown` относится к shutdown-отмене, а не к обычной пользовательской отмене; его применимость к never-started job и к сценарию B при shutdown — **Open**. Прямой `Queued → Completed` не является окончательно запрещённым, пока выбор пути Open |
| **B — отмена в `Running` на ожидании per-repo lock** | CAS `Queued → Running` уже выполнен; runner ожидает per-repo lock | Git-операция ещё не запускалась; процесс не создавался | `Running → Finishing → Completed(Cancelled)`; признак «Git не начинался» — **Proposed/Open** | **Proposed/Open:** обязательность refresh не утверждена; если доказано, что Git не запускался и репозиторий не изменялся этой job, отсутствие refresh может быть обосновано; иначе действовать консервативно как в C | `SkippedAtShutdown` не выставляется автоматически; его применение при shutdown в B — **Open**. Если нельзя доказать отсутствие запуска Git — действовать консервативно как в C. Ошибка получения lock после CAS → `Finishing` с `Failed`/`Cancelled`, не автоматический `Abandoned` |
| **C — отмена после начала Git-операции** | Git-операция уже выполнялась | Требуется подтверждение завершения всей группы процессов | `Running → Finishing → Completed(Cancelled)` либо исходный результат Git, если операция завершилась до применения отмены; при `Unconfirmed` или ошибке cleanup — `Abandoned` | **Proposed/Open:** обязательность refresh в сценарии C не подтверждена утверждённым источником; при отсутствии или неуспехе refresh состояние не считается подтверждённо актуальным | Исходная Git-операция и её результат сохраняются, если операция действительно запускалась. Точная гонка между завершением Git и отменой — **Open** |

Общие правила:

- **Accepted:** отмена до запуска Git и отмена выполняющейся Git-операции различаются; нельзя выдавать одну за другую.
- **Accepted:** в сценарии B нельзя утверждать, что репозиторий изменялся этой job, без доказательства запуска Git.
- **Accepted:** в сценарии C при `Unconfirmed` публикация `Completed` запрещена.
- **Accepted:** если cleanup, освобождение ресурсов или termination proof не подтверждены, публикуется `Abandoned` независимо от сценария.
- **Proposed/Open:** обязательность post-state refresh в каждом из сценариев, включая C, определяется в §5.9; область `SkippedAtShutdown` остаётся **Open**.

### 5.9. Post-state refresh

**Proposed / Open:**

- Нельзя утверждать, что состояние репозитория актуально, если его актуальность не подтверждена. — **Proposed/Open** до подтверждения утверждённым контекстом Stage 0.
- Нельзя выдавать неподтверждённый результат refresh за успешный. — **Proposed/Open** до подтверждения утверждённым контекстом Stage 0.
- Обязательность refresh в конкретных сценариях (включая сценарий C, сценарий B, never-started jobs и read-only операции) не подтверждена утверждённым источником и остаётся **Proposed/Open**.
- Правила refresh для read-only операций, поведение при ошибке или частичном результате, поведение во время shutdown и обработка ошибок обновления после завершения Git-операции — **Proposed/Open**.
- Автоматический фоновый refresh без обоснования не вводится.
- Точный перечень обновляемых данных, классификация read-only операций, таймауты и поведение refresh при shutdown — **Open**.

Таблица ниже описывает **предлагаемые** правила (**Proposed/Open**), а не Accepted-гарантии:

| Случай | Возможен `Completed` | Результат пользователю | Исходный результат Git | Устаревшие данные | Повторное обновление | Что безопасно показать в UI |
|---|---|---|---|---|---|---|
| **Refresh A: Git успешен, refresh не удался** | Да, если сериализация, cleanup и termination подтверждены | Успех Git + отдельное предупреждение о неудачном refresh | Сохраняется полностью | Данные, которые должен был обновить refresh, считаются устаревшими | Предлагается пометить stale и инициировать/предложить повторный refresh; автоматический retry и параметры — Open | Успех операции и предупреждение о возможной устарелости; не показывать непроверенные данные как актуальные |
| **Refresh B: Git завершился ошибкой, refresh также не удался** | Да: `Completed(Failed(исходная ошибка Git))`, если cleanup/termination подтверждены | Исходная ошибка Git + отдельное предупреждение о неудачном refresh | Сохраняется исходная ошибка Git | Те же данные остаются устаревшими | Предлагается пометить stale и инициировать/предложить повторный refresh; параметры — Open | Исходная ошибка Git и отдельное предупреждение; не подменять её ошибкой refresh |
| **Refresh C: refresh завершился частично** | Да: `Completed(исходный исход)`, если cleanup/termination подтверждены и результат сериализован | Исходный результат Git + признак частичного обновления | Сохраняется полностью | Устаревшими считаются только области, которые refresh не подтвердил | Предлагается повторно обновить незавершённые области; модель областей и retry — Open | Исходный результат и сведения о частичной актуальности; не выдавать частичный refresh за полный |

Общие правила:

- **Accepted (общие инварианты ADR-006):** если cleanup, освобождение ресурсов или termination proof не подтверждены — `Abandoned` независимо от случая; если сериализация невозможна даже fallback-путём — `Completed` запрещён.
- **Proposed/Open:** ошибка refresh сама по себе не превращает успешную Git-операцию в `Failed` и не заменяет исходную ошибку Git.
- **Proposed/Open:** обработка ошибок обновления после завершения Git-операции, автоматический retry и поведение при частичном результате определяются в рамках §5.9 и остаются незакрытыми.

### 5.10. Waiter-ы, публикация и событие `job:finished`

**Accepted:**

- Терминальный снимок job неизменяем; waiter-ы получают один и тот же терминальный результат.
- `Abandoned` не превращается в `Completed(Failed)`; waiter получает отдельную семантику `Abandoned`, а не `JobResult`.
- Поздний `jobs_await` после `Abandoned` возвращает тот же терминальный снимок, пока запись job сохраняется в реестре.
- Несколько waiter-ов одной job получают один результат; `jobs_await` не является одноразовым потребителем.
- Событие `job:finished` — уведомление, а не источник истины.
- Победитель публикации — единственный публикатор терминального состояния; два разных терминальных состояния для одной job опубликованы быть не могут.

**Proposed / Open:**

- Конкретная реализация атомарной публикации: единая синхронизированная ячейка/`watch` с полным снимком состояния под publication gate; CAS может выбирать публикатора, но waiter не должен видеть терминальное состояние без payload — **Proposed**.
- Событие `job:finished` отправляется после установки полного терминального снимка; его потеря или падение runner-а после установки снимка не должны лишать waiter-ов результата.
- Если runner упал до установки снимка, система должна обнаружить это (join/Drop/reaper) и опубликовать `Abandoned` через тот же publication gate; `Completed` не публикуется.
- Атомарность изменения состояния, отправка события и получение результата через `jobs_await` — разные уровни; атомарность нескольких независимых каналов не заявляется.
- Коды ошибок waiter-ов (`JOB_ABANDONED`, `SHUTTING_DOWN`, `JOB_NOT_FOUND`), TTL/eviction и точные payload-типы `JobStatus`/`JobCompletion`/`JobAwaitResponse` — **Proposed/Open**.
- После eviction/TTL поздний `jobs_await` получает согласованную ошибку; конкретный код и срок хранения — **Open**.

### 5.11. Сводка Accepted / Proposed / Open по ADR-006

| Категория | Содержание |
|---|---|
| **Accepted** | Состояния `Queued`, `Running`, `Finishing`, `Completed`, `Abandoned`; CAS `Queued → Running` до захвата per-repo lock и `ExecutionResources`; `Queued` не владеет per-repo lock, процессом и `ExecutionResources`; запрет `Running → Completed`; выполнявшиеся jobs в штатном сценарии проходят через `Finishing`; cleanup является частью `Finishing`; результат сериализуется до публикации `Completed` (для выполнявшихся jobs и маршрута через `Finishing` — до освобождения guard/lock); терминальный результат публикуется только после необходимых проверок, cleanup и освобождения ресурсов; инварианты `Completed` (выбор маршрута never-started jobs остаётся **Open**); shutdown-порядок; `ProcessTree`/`TerminationHandle`; `TerminateJobObject` и закрытие handle не являются подтверждением; `Unconfirmed → Abandoned`; ошибка cleanup запрещает `Completed`; `Failed` только при безопасном завершении; `Abandoned` — отдельное терминальное состояние без доверенного `JobCompletion`, не равное `Completed(Failed)`, не доказывающее завершение процессов; неизменяемый терминальный снимок; `job:finished` — уведомление; waiter-ы получают один результат; в сценарии C подтверждение завершения процессов обязательно. |
| **Proposed** | Переход never-started jobs через `Finishing` как предлагаемый маршрут; post-state refresh, включая два инварианта **Proposed/Open** до подтверждения (нельзя утверждать актуальность состояния репозитория без подтверждения; нельзя выдавать неподтверждённый результат refresh за успешный); обязательность post-state refresh в конкретных сценариях (включая сценарий C, B, never-started jobs и read-only операции); правила refresh при ошибке/частичном результате, во время shutdown и обработка ошибок refresh после завершения Git-операции; явная типовая модель `NoProcess`/`Confirmed`/`Unconfirmed` и типовая изоляция; конкретный механизм подтверждения завершения группы процессов; publication-ячейка/`watch`; fallback-сериализация; признак «Git не начинался»; автоматический retry; диагностические поля/формат/срок хранения; коды ошибок waiter-ов; TTL/eviction; payload-типы. |
| **Open** | Подтвердить путь never-started jobs (`Queued → Finishing → Completed` против прямого `Queued → Completed`); подтвердить область `SkippedAtShutdown` (только A или также B при shutdown); подтвердить аварийные условия `Running → Abandoned` и `Queued → Abandoned`; подтвердить механизм подтверждения завершения группы процессов; подтвердить необходимость типовой изоляции `NoProcess`; подтвердить publication-механизм; подтвердить fallback-сериализацию; подтвердить коды ошибок, TTL, payload-типы и числовые параметры; подтвердить два refresh-инварианта (актуальность состояния только при подтверждении; неподтверждённый refresh не считать успешным); подтвердить обязательность refresh в конкретных сценариях и поведение refresh при ошибке/частичном результате, для read-only операций и при shutdown; подтвердить точную гонку отмены и завершения Git в сценарии C. |

---

## 6. Git Recovery (ADR-018)

### Accepted

- Не доверять только кэшированному состоянию.
- Не выполнять автоматический rollback.
- Не удалять stale `index.lock` без проверки процессов и явного подтверждения пользователя.
- Не удалять автоматически прерванные clone directories.
- Восстановление операций должно учитывать реальное состояние Git.

### Proposed / Open

- Детальная реализация ADR-018, алгоритмы startup reconciliation и восстановления остаются **Proposed/Open**.
- Детали проверки процессов, классификации прерванных операций и пользовательских сценариев восстановления — **Open**.

---

## 7. IPC и Frontend

### Accepted

- Tauri commands и типизированные DTO.
- Единый error envelope `AppError` в рамках ADR-009.
- Zustand — для UI-состояния; TanStack Query — для IPC-данных.
- JobManager и жизненный цикл `jobId`.
- События прогресса и завершения: `job:progress`, `job:finished`; `job:finished` остаётся уведомлением, а не источником истины.
- IPC protocol version handshake: `IPC_PROTOCOL_VERSION` возвращается через `app_get_info` и проверяется frontend при старте; при несовпадении показывается блокирующий экран.
- Для Stage 2+ — типизированные `JobResult`/`SerializedResult` и runtime-валидаторы.
- i18n с типизированными словарями `en`/`ru` и проверкой паритета ключей.
- CSS Modules и токены дизайн-системы; без внешней UI-библиотеки.

### Proposed / Open

- Область действия `deny_unknown_fields`: только входящие DTO или все IPC-DTO — **Open**. Ни один вариант не является Accepted.
- Инструмент генерации TypeScript-контракта (`ts-rs` — факт черновика, не утверждённое решение), DTO profile, `IpcContract`, `DTO_VERSION` — **Proposed/Open**.
- Точные поля `JobResult`, `SerializedResult`, `JobAwaitResponse` и поведение при ошибке runtime-валидации — **Proposed/Open**.
- Дополнительные frontend-библиотеки — **Proposed/Open**.
- Точные capabilities, CSP/allowlist и permissions — **Proposed/Open**; черновая конфигурация не считается утверждённой.
- Команды Stage 1 (`app_get_info`, `settings_get`, `settings_update`) присутствуют в черновом каркасе, но их готовность не подтверждена.

---

## 8. GitHub Integration (ADR-004)

### Accepted

- Абстракция `GitProvider`.
- GitHub App и OAuth 2.0 Device Flow.
- Секреты хранятся только в Windows Credential Manager.
- Токены отсутствуют в SQLite и frontend.
- SQLite хранит только метаданные GitHub-интеграции.

### Proposed / Open

- Детали refresh, retry, revocation и формат credential blob — **Proposed/Open**.
- Владелец GitHub App, `client_id`, permissions, включение Device Flow и мультиаккаунтность в UI — **Open**.
- Точные методы `GitProvider`, политика rate limit, пагинации, ETag-кэша и отмены запросов — **Proposed/Open**.

---

## 9. Данные и совместимость legacy-идентификаторов

Черновой каркас использует устаревшие технические идентификаторы. Они приведены только в контексте совместимости и не являются актуальным названием проекта или утверждённым выбором:

- bundle identifier: `com.easygit.app`;
- каталог данных: `%LOCALAPPDATA%\EasyGit\`;
- активная БД: `data\easygit.db` (+ `-wal`, `-shm`);
- резервные копии: `backups\easygit.db.bak-*`;
- маркер восстановления: `recovery.json`;
- логи: `logs\` с префиксом `easygit.log*`;
- имена пакета/крейта чернового каркаса также не переименовывались.

**Open:**

- Оставить legacy app identifier или выбрать новый.
- Оставить legacy путь данных/имя БД или переходить на новые имена; нужна ли автоматическая миграция и по какой процедуре.
- Судьба старых логов, backup и recovery-артефактов.
- Package manager, имя пакета/крейта и внешние URL/remote.

До отдельного решения нельзя слепо переименовывать эти идентификаторы: смена пути данных или app identifier может сделать существующие данные невидимыми и нарушить обновление приложения. Автоматическая миграция пользовательских данных не утверждена.

---

## 10. Статусы ADR

Файлы ADR и каталог `docs/adr/` в репозитории отсутствуют. Ниже зафиксированы статусы решений; создание файлов ADR требует отдельного разрешения и не выполняется через выдумывание содержания.

| ADR | Статус | Примечание |
|---|---|---|
| ADR-001–ADR-007 | **Accepted** | Ядро утверждено; ADR-003 — Database Actor (см. §2), ADR-004 — GitHub Integration, ADR-006 — JobManager (см. §5); открытые детали перечислены в §2, §5 и §11 |
| ADR-008 | **Proposed** | Детали не утверждены; открытые вопросы — в §11 |
| ADR-009–ADR-014 | **Accepted** | Ядро утверждено; ADR-011 — дизайн-система, ADR-012 — i18n; открытые детали — в §7 и §11 |
| ADR-015 | **Proposed** | Детали не утверждены |
| ADR-016 | **Accepted** | Открытые детали — в §11 |
| ADR-017 | **Proposed** | Детали не утверждены; алгоритм `path_key`/идентификации пути — Open |
| ADR-018 | **Proposed** | Утверждённые принципы Git recovery — в §6; детали реализации — Proposed/Open |
| ADR-019 | **Accepted** | Ядро IPC/версионирования утверждено; `deny_unknown_fields` — **Open**; генератор TS-контракта и поля DTO — Proposed/Open |

---

## 11. Сводка открытых вопросов

1. Package manager (черновой каркас использует `npm`, выбор не подтверждён).
2. App identifier: оставить legacy `com.easygit.app` или выбрать новый.
3. Путь данных, имя БД, логов и backup; необходимость и процедура миграции существующих данных.
4. Лицензия; файл `LICENSE` не создаётся до решения.
5. GitHub App: владелец, `client_id`, Device Flow, permissions; мультиаккаунтность.
6. Минимальные версии Rust, Git, Windows и WebView2.
7. Числовые параметры: TTL и лимиты кэшей, TTL результатов jobs, лимит параллельных jobs, shutdown grace, abort wait, termination timeout, остальные таймауты и числовые параметры БД (кроме подтверждённых `busy_timeout=5000` и `wal_autocheckpoint=1000`), refresh timeout и др.
8. ADR-006: путь never-started jobs (`Queued → Finishing → Completed` против прямого `Queued → Completed`); область `SkippedAtShutdown` (только A или также B при shutdown); аварийные условия `Running → Abandoned` и `Queued → Abandoned`; механизм подтверждения завершения группы процессов; типовая изоляция `NoProcess`; publication-механизм; fallback-сериализация; коды ошибок waiter-ов, TTL и payload-типы; обязательность refresh в конкретных сценариях (включая C, B, never-started jobs и read-only операции); правила refresh для read-only операций; поведение refresh при ошибке/частичном результате и при shutdown; подтвердить два refresh-инварианта (актуальность состояния только при подтверждении; неподтверждённый refresh не считать успешным); точная гонка отмены и завершения Git.
9. ADR-019: область `deny_unknown_fields`; инструмент генерации TypeScript-контракта; DTO profile, `DTO_VERSION`, `IpcContract`; точные поля DTO и поведение при ошибке runtime-валидации.
10. ADR-008, ADR-015, ADR-017, ADR-018: политика кэша (включая FIFO/TTL), методы `GitProvider`, алгоритм `path_key`/file ID, startup reconciliation и детали Git recovery.
11. Детали startup/recovery/DB lifecycle (см. §2): `TransactionBehavior` и иные транзакционные политики; числовые параметры DB Actor, кроме подтверждённых `busy_timeout=5000` и `wal_autocheckpoint=1000`; точные timeout-значения, кроме подтверждённого `busy_timeout=5000`, точный порядок checkpoint и close, поведение при ошибках и timeout shutdown; формат и lifecycle first-run marker; точные состояния и переходы first-run state machine; правила автоматического продолжения; lifecycle recovery-артефактов, включая `recovery.json`/`recovery.json.tmp` и каталоги `data.failed-*`/`data.restore-*`/`data.corrupt-*`; recovery UI, ручная процедура и процедура замены каталогов; правила quarantine; backup retention; политика backup для fresh DB; дополнительные проверки backup и конкретные механизмы защиты от конфликтов имён и гонок; точные поля, ограничения и индексы SQLite-схемы (алгоритм `path_key` — п. 10).
12. Внешние GitHub URL/remote, подпись установщика и стратегия обновлений.
13. Неподтверждённые библиотеки, флаги, env-переменные и алгоритмы.

## Stage 5.2 — Local Git Write Operations (accepted implementation scope)

Статус: реализованы подэтапы 5.2.0–5.2.2, 5.2.4–5.2.6; **5.2.3 Discard намеренно отложен (NOT IMPLEMENTED)**. Architecture Freeze Stage 5.2 подтверждён как фактическая реализация данного scope.

- **Contracts/domain:** типизированные `LocalWriteKind`, `RepositoryIdentity`/`ResolvedRepository`, `RepositorySnapshot`, `LocalWriteEvidence` v1 (`deny_unknown_fields`), ошибки записи и per-operation валидаторы. Commit message ограничен 64 KiB, передаётся через stdin. Выбор путей ограничен (≤256, суммарный размер ≤16 KiB path chars); слишком большой набор отклоняется, а не дробится на скрытые процессы.
- **Identity/admission:** canonical worktree root + canonical common Git dir через controlled read-only Git commands; `repository_key` = SHA-256 common-dir, `worktree_key` = SHA-256 worktree root; raw absolute paths в journal не пишутся. `RecoveryService` расширен preflight reservation, durable unresolved recheck, `mark_prepare_started`, `abort_pre_journal` (только до DB-команды), `launch_reserved`, `complete_admitted_job` с completion timeout/uncertain path. Admission отдельный по repository, общий common-dir блокирует linked worktrees; глобальный OperationRegistry limit=4 сохраняется.
- **Stage/Unstage:** Stage — `git add -A -- <paths>` с literal pathspec, explicit regular tracked/untracked, без Stage All/force/ignored. Unstage — `git restore --staged --source=HEAD -- <paths>` одной path-limited index-only командой; unborn HEAD отклоняется; worktree не изменяется; rename pair передаётся вместе. Postconditions проверяются по фактическим status/index/HEAD/worktree snapshot, включая clean filters (поэтому blob OID не угадывается из raw bytes).
- **Commit:** `git commit -F -`, hooks enabled, signing via Git config, 60s LocalWrite profile. Проверяются новый HEAD, точный parent set (обычный commit = old HEAD; root commit = empty set), commit tree равен baseline staged logical index, HEAD ref transition, logical index unchanged, отсутствие lock artifacts/unexpected mutations. Post-commit nonzero при точном commit → `Succeeded` + hook warning; tree/parent/HEAD mismatch или hook-mutated index → `Unconfirmed`/blocked. Всегда no automatic retry; root commit поддержан.
- **Recovery semantics:** `Failed`/`Cancelled` требуют доказательства неизменного baseline; `PartiallySucceeded` разрешён только для Stage/Unstage при точном доказательстве all processed expected + all unprocessed baseline + no unselected changes/locks/blocking cleanup + точном process confirmation. Commit partial запрещён. Unconfirmed пишется как unresolved `blocked`, не resolve. Database Actor проверяет typed evidence в atomic Immediate resolution transaction. v3 schema достаточно, v4 migration не нужна.
- **Shutdown/IPC/frontend:** OperationRegistry shutdown timeout 15s; при unconfirmed write operations DB Actor graceful shutdown не выполняется, exit code 1. `IPC_PROTOCOL_VERSION=2`; команды preflight/state/stage/unstage/commit; typed DTO/ts-rs/guards; frontend чекбоксы выбора файлов, Stage/Unstage, Commit form с message limit/confirmation, operation progress/cancel, blocked/recovery banner; нет Stage All/Discard, нет Git logic в React.
- **Discard (deferred):** не реализован; причина — residual TOCTOU/overwrite risk у `git restore --worktree`; residual risk не устраняется snapshot/post-verification. Требуется отдельный security design и явное owner decision.
- **Границы:** hooks/signing являются trusted user configuration; side effects вне наблюдаемого snapshot scope и процессы, покинувшие Job, не гарантированно обнаруживаются. Real crash/restart, `KILL_ON_JOB_CLOSE`, fallback Job assignment, real Tauri unresolved-journal startup, signing/GCM/browser/hooks runtime, power loss/kernel crash — `UNVERIFIED`.

## Stage 5.2 follow-up — UI repository context and Windows process launch flags

- **Windows Git process launch:** all production Git launches suppress console windows. Read-only `GitCommand`/`GitRunner` sets `CREATE_NO_WINDOW` via `std::os::windows::process::CommandExt::creation_flags(0x08000000)`; Job Object write launch keeps suspended launch → Job assignment → durable `mark_resume_authorized` → `ResumeThread` and passes `CREATE_SUSPENDED | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT` to existing `CreateProcessW`. No `CREATE_NEW_CONSOLE`; stdio pipes and stderr diagnostics unchanged.
- **Frontend repository context:** single global `activeRepositoryPath` in `useAppStore`; persistent `RepositoryContextBar` is part of `AppShell` outside tab content and validates user input via existing typed IPC `git_get_repository_state` (no client-side Git discovery/validation). Changes and Git Operations consume the same context; repository change clears old changes/diff query cache and remounts dependent page-local state.
- **Tabs/navigation:** `AppSection` adds `operations`; Changes retains review/diff only; Git Operations hosts moved `WriteActionsPanel` with shared `useRepositoryStatus` hook, file selection, Stage/Unstage/Commit controls, byte counter/confirmation, progress/cancel and recovery state. Stage All and Discard remain absent; backend contracts unchanged.

## Stage 5.2 follow-up — Recovery admission reconciliation, Select All & navigation order

- **Recovery projection reconciliation:** `RecoveryState::refresh_projection` reconciles `BlockedByUnconfirmed`/`Recovering`/`UncertainAdmission` with the authoritative durable journal: blocked/uncertain states clear to `Open` only when no unresolved entry exists for that repository, otherwise they remain/revert to `BlockedByUnconfirmed`; a live `Starting` reservation survives only while the journal has no unresolved entry, and `Closing` is preserved. `RecoveryService::reconcile_before_new_operation` performs this authoritative refresh before a new write reservation when the in-memory projection is blocked/uncertain. `abort_before_journal_prepare` safely releases a reservation when request preparation fails before any journal command; `abort_pre_journal` still refuses once `mark_prepare_started` was called. No automatic resolve/replay/retry, process confirmation fabrication, orphan kill or SQL/admission relaxation is introduced.
- **Genuine unresolved entry:** an existing local journal entry with `phase=outcome_recorded`, `process_state=not_created`, confirmed process, `outcome=failed`, `recovery_state=blocked` and `launch_failure_verification_required` remains a real unresolved launch failure. H4 `launch_failure_never_resolves` requires it to stay blocked until separate proof/manual resolution; manual recovery UI remains unimplemented and the entry was not edited/deleted.
- **Select All and UI model:** `operationsModel.ts` centralizes Stage/Unstage/Selectability/Commit eligibility and Admission message keys. Select All is UI selection only: checked/partial/indeterminate state, reacts to list changes, selects only operation-eligible files, disables ineligible rows, and never invokes preflight or Git writes.
- **Navigation and localization:** tab order is Changes → Git Operations → Settings → About in EN/RU; every `AdmissionStateDto` displays a localized human message (no raw enum/debug state) including exact EN/RU blocked Recovery notices and localized write error codes.

## Stage 5.2 follow-up — Recovery startup inspection & Select All header

- **Startup inspection root cause and fix:** `run_startup_local_inspection` previously skipped entries with an existing `ProcessConfirmation` before counting and had no launch-failure assessment branch; `not_created` entries also lack PID/creation/session so could never enter PID/job inspection. Startup now explicitly assesses `launch_failure_verification_required` + `outcome_recorded`/`not_created` entries: validates blocked state, failed/unconfirmed outcome, trusted NotCreated/NoProcessCreated `ProcessConfirmation`, absent process identity and optional job-name binding; valid entries are counted as inspected/launch-failure-blocked but never resolved; invalid/missing evidence fails closed; ineligible/confirmed non-launch entries are counted as skipped. `StartupInspectionReport` adds `launch_failures_blocked`; lifecycle log emits it. PID/job inspection is restricted to allowed phases/process states/valid identity and all operation kinds remain eligible; budgets and no-termination policy are unchanged.
- **ProcessConfirmation provenance:** new `job_process` launch-failure confirmations include `job_name`; legacy `job_name=null` NotCreated confirmations remain valid under the current contract. The old unresolved entry's trusted confirmation proves only that no process was created; it does not supply local recovery evidence.
- **Old unresolved entry remains blocked:** existing entry has no `RecoveryResolution`, `LocalRecoveryVerification` or typed `LocalWriteEvidence`, and H4 `launch_failure_never_resolves` forbids auto-resolve. It stays `BlockedByUnconfirmed`; no journal row was edited/deleted. A future manual-resolution contract is proposed in `PROGRESS.md`: explicit user confirmation + fresh bounded repository snapshot matching baseline + typed launch-failure evidence validated atomically by Database Actor.
- **Select All location:** moved to the `Changed files / Изменённые файлы` header (`ChangesFileList` `headerAction`); `OperationsPage` owns the checkbox/indeterminate state, list-reactivity and eligible-path filtering; responsive wrap is supported. Changes stays review/diff, Git Operations keeps Stage/Unstage/Commit, and Select All never invokes preflight/Git writes.

## Stage 5.2.7 — Manual Recovery Resolution

- **Manual-only scope:** a separate user-initiated flow can resolve only `stage`/`unstage`/`commit` entries in `outcome_recorded`/`blocked` with `outcome=failed`, `process_state=not_created`, trusted `no_process_created` confirmation and `launch_failure_verification_required`; baseline/identity must be complete and current repository must match exactly. All other entries stay blocked. Startup auto flow remains `launch_failure_never_resolves`; no auto-replay/retry/orphan termination/fake confirmation.
- **Typed evidence:** `ManualLaunchFailureEvidence` schema v1 (`deny_unknown_fields`) stores separate baseline/observed data, two stable snapshot hashes, per-path observations and explicit manual confirmation metadata. `validate_manual_launch_failure_resolution_for_entry` validates identity, immutable entry baseline, confirmation, timestamps, locks/unexpected mutation and local summary; existing LocalWriteEvidence is not relaxed.
- **DB Actor/triggers:** separate `verify_and_resolve_manual_launch_failure_recovery_entry` uses an Immediate transaction, reloads target entry inside transaction, validates strict evidence and conditionally updates only `outcome_recorded`/`blocked`/`failed`/`resolved_at IS NULL`/`verification IS NULL`; existing v3 triggers unchanged and sufficient, no migration v4. Normal resolution API rejects `launch_failure_verification_required`. Lost ACK/timeout never auto-retries; authoritative journal readback/restart determines state.
- **Inspection/reservation:** narrow `LocalWriteInspectionPort` performs read-only snapshot only; `ManualRecoveryService` rechecks canonical repo/worktree identity around two bounded snapshots (S1/S2 equal baseline hash, HEAD/ref/index/worktree, no locks). `ManualRecoveryReservation` is repository-scoped, excludes normal writes and other manual checks for same repo, permits independent repos; no DB await under mutex; Admission opens only after authoritative refresh confirms all unresolved entries gone. External processes are not locked; residual post-snapshot TOCTOU is documented, and subsequent writes still perform fresh preflight.
- **IPC/UI:** `RepositoryStateResponse.recoveryIssues` exposes safe issue records; `git_resolve_manual_recovery` accepts only repositoryPath/recoveryId and returns resolved/stillBlocked/uncertain + safe reason codes/admission/remaining issues. Git Operations Recovery banner lists localized issues and an explicit Inspect-and-resolve action with pending/success/stillBlocked/uncertain states; no auto invocation/retry and no frontend evidence. EN/RU complete; prior tabs/Select All/Changes separation preserved.
- **Limits:** old unresolved entry remains blocked until explicit successful manual inspection; unsupported/legacy/incomplete/lock/mismatch cases remain blocked; external TOCTOU and real Windows GUI/runtime guarantees remain `UNVERIFIED`.

## Stage 5.3 — Read-Only Commit Graph & History Foundation (5.3.1–5.3.7)

Статус: read-only реализация в утверждённом Stage 5.3.0 Architecture Freeze scope. Никаких mutating/destructive Git-команд, remote refs, `--all`, commit diff/patch, history/path search, Recovery/SQLite изменений или внешних graph/UI-библиотек не добавлено. Stage 5.2.8 `READY WITH RESTRICTIONS` и существующий единый `UNVERIFIED` runtime checklist сохраняются.

- **Data boundary (`5.3.1`):** `domain/history.rs` валидирует OID (40/64 hex), canonical short refs (`refs/heads/*`, `refs/tags/*`), local-refs snapshot (≤512 refs, deterministic sort, no duplicates), typed filters (`Head`, `AllLocalRefs`, single local branch/tag), commit metadata (parents ≤64, identity ≤512 bytes, subject ≤1024, timestamps, no body/diff), opaque 64-hex snapshot/cursor tokens, strict byte limits (no silent truncation), controlled invalid-UTF-8 replacement. `LocalRefsSnapshot::resolve_tips` produces deduplicated validated OID tips only; ref names never reach `git log`.
- **Read-only Git adapter (`5.3.2`):** `infrastructure/git/history.rs` + `GitCommand` builders use existing read-only `GitRunner` profile (10s timeout, 2 MiB stdout, controlled env, `CREATE_NO_WINDOW`, cancellation). `for-each-ref` reads only `refs/heads`/`refs/tags` with fixed format; `git log` uses fixed format, `--topo-order`, `-z`, validated tip OIDs, `--max-count` ≤2001 and terminating `--`. Strict parser fails whole read on malformed/oversized/duplicate data; annotated tags peeled to commits, non-commit tags skipped; invalid UTF-8 replaced with U+FFFD within byte limit. Adapter has no second limiter.
- **Service/snapshots (`5.3.3`):** `HistoryService` owns immutable backend snapshots bound to repository path + filter; TTL 5 min idle, max 8 snapshots LRU, no persistence; 256-bit CSPRNG IDs/cursors; single-use cursors; page read never invokes Git; initial capture reads refs before and after log and fails with `HISTORY_SNAPSHOT_STALE` if changed (no auto retry/reconstruction); max loaded commits 2000 with `reachedLimit`; default page 100, max 200. `OperationRegistry` remains the sole admission/limiter/cancellation/TTL/result-budget gate via `OperationResult::History`. `HistoryService` has no dependency on `RecoveryService`, `DurableLauncher`, Database Actor, SQLite write APIs or write services; migrations v1–v3/triggers and `single_instance.rs` untouched.
- **IPC protocol 3 (`5.3.4`):** `git_start_history` accepts only `{ repositoryPath, filter?, pageSize?, snapshotId?, cursor? }` (`deny_unknown_fields`); page requests require both opaque snapshotId and cursor; no frontend OID/revision/offset/argv/format string. `GetOperationResponse.historyResult` is required nullable; typed DTOs and ts-rs bindings generated. Error codes documented in `docs/error-codes.md`. Safe messages only; stderr/argv/absolute paths/raw log output never returned.
- **Frontend (`5.3.5`–`5.3.6`):** `useGitHistory` drives typed history operations/pagination through `useGitOperation` with repository/filter/snapshot stale guards, cancellation and explicit refresh-required handling; no automatic retry. History tab sits between Changes and Git Operations (`Changes → History → Git Operations → Settings → About`). UI: filters (HEAD default, All Local Refs, local branch/tag from backend snapshot), Refresh/Cancel/Load More, custom SVG stacked lane graph in TypeScript (no external graph/UI library), list virtualization above 60 rows, commit details metadata only, EN/RU i18n, empty/loading/error/unborn states. Changes remains review/diff only; no Stage All/Unstage All/Discard or new write controls.
- **Invariants/limitations:** read-only local history only; no remote-tracking refs, no `--all`, no intervention in working tree/index. Snapshot consistency is bounded by before/after refs comparison (refs may change again after capture; snapshot remains immutable backend data until TTL/eviction). Performance measurements on very large histories were not treated as production benchmark; real Windows GUI/Tauri runtime verification remains `UNVERIFIED` and is tracked in `PROGRESS.md`.

## Stage 5.4 — History Read-Only Extensions (WP-5–WP-12 implementation scope)

**Статус:** реализованы только read-only расширения History в утверждённом данным Build задании. Stage 6/7/9/12, mutating graph actions, remote refs и Discard не добавлялись; `single_instance.rs`, Recovery/DB/migrations/triggers не изменялись. IPC protocol повышен `3 → 4`.

- **Commit Details (`5.4.1`):** `HistoryCommitDto.body` — bounded commit body (16 KiB), strict parser field 10, invalid UTF-8 U+FFFD within raw byte limit, NUL rejected, no silent truncation; UI `CommitDetails` отображает body с `white-space: pre-wrap`, metadata-only panel сохранена; diff в body field отсутствует.
- **Search (`5.4.2`):** typed `search` в `StartGitHistoryRequest` (≤256 bytes, trim, NUL/control rejection); backend case-insensitive substring matching в памяти snapshot по subject/body/author/committer metadata. Запрос не передаётся в Git; snapshot связан с search; pagination/cursor/stale/limit остаются прежними; max captured 2000 commits.
- **Path History (`5.4.3`):** typed `path` — validated `RepoPath` (repository-relative `/`, no absolute/UNC/drive/`..`/NUL/symlink traversal); literal pathspec после `--` в `git log`; no `--follow`/rename tracking/pathspec magic; snapshot связан с path; search+path комбинируются в одном snapshot.
- **Commit Diff (`5.4.4`):** `git_start_commit_diff { repositoryPath, snapshotId, commitOid }` (`deny_unknown_fields`); OID/snapshot validation, commit must belong to snapshot/repository; `GetOperationResponse.commitDiffResult` required nullable; DTO `CommitDiffDto`/`CommitDiffFileDto` (no scope); non-root first-parent, root `--root`, merge first-parent; `--find-renames`, no ext-diff/textconv/color, binary/mode stats, existing 2 MiB/100k limits/timeout/cancellation; diff-tree fixed args + validated OIDs + terminating `--`; no working tree/index mutation/patch apply. Frontend `useCommitDiff` + `CommitDiffPanel` показывает loading/cancel/error/empty/binary/hunks/stats для выбранного коммита.
- **Graph/Navigation (`5.4.5`):** read-only selection/details/search/path/filter/refresh/load-more/local-ref navigation; `selectionKey` включает repository/filter/search/path/snapshot; при смене контекста selection сбрасывается, diff-запрос отменяется/игнорируется; mutating actions (checkout/merge/rebase/reset/cherry-pick/revert/stash) не реализованы.
- **Discard (`WP-11`):** остаётся **deferred / NOT IMPLEMENTED**. Security analysis: `git restore --worktree` имеет residual TOCTOU между последним observation/baseline и записью в worktree; внешний concurrent writer/symlink/reparse/lock/partial-failure не могут быть доказательно исключены текущей архитектурой без отдельного atomic/OS-level design и owner risk acceptance. Никакой обходной реализации/placeholder не добавлено.
- **Stage 5.2 restrictions audit (`WP-3/WP-4`):** статически подтверждены существующие fail-closed invariants (Recovery journal v2/v3 triggers, no DB await under admission mutex, no auto replay/resolve/orphan kill, canonical DB/WAL/SHM/backup preservation, fixed Job Object/no shell/controlled env/timeouts). Реальные Windows crash/restart, `KILL_ON_JOB_CLOSE`, fallback job assignment, shutdown fence under real write, GPG/SSH/GCM/hooks runtime, clean VM installer/upgrade/uninstall, WebView2 provisioning, power loss/kernel crash и реальный Tauri/WebView2 History GUI smoke не выполнялись в этом Build и остаются `UNVERIFIED` (нет VM/чистого desktop/credentials); автоматические Rust/frontend/integration проверки — см. `PROGRESS.md`.
- **WP-12 boundary review:** Repository Manager отсутствует (manual path context bar) и оставлен вне Stage 5.4; manual recovery остаётся explicit-user-action-only through `git_resolve_manual_recovery`, repository/baseline identity checks, fail-closed admission, no replay/auto-resolution; full Recovery UI/first-run state machine/quarantine остаются Open.

## Stage 5.4.1 — Bugfix & Hardening (F-01–F-04)

**Статус:** исправлены подтверждённые замечания аудита Stage 5.4 в пределах read-only scope; IPC protocol остаётся `4`, новые команды/операции/миграции не добавлялись. Stage 5 Final Closure и Stage 6+ не выполнялись; Discard остаётся deferred/NOT IMPLEMENTED; runtime/Windows checklist остаётся `UNVERIFIED`.

- **F-01 — empty Path History:** успешный `git log` с пустым stdout для валидных tips и валидного `RepoPath` без совпадений возвращает пустой `Vec<HistoryCommit>` и корректную пустую snapshot/page (`hasMore=false`, `nextCursor=null`, `reachedLimit=false`), а не `HistoryParse`/`GIT_OUTPUT_INVALID`. Non-empty malformed/oversized output по-прежнему отклоняется strict parser/runner; timeout/cancellation/stdout limits не изменялись. Добавлены integration tests на path без совпадений, path с совпадениями, unborn repository (существующий) и strict malformed parser.
- **F-02 — strict snapshot context:** `page_from_snapshot` сравнивает сохранённые и запрошенные filter/search/path строго как `Option` (включая presence/absence); `None` не соответствует `Some`, значения должны совпадать. Mismatch возвращает `HISTORY_REQUEST_INVALID` до потребления cursor; repository identity/snapshotId/cursor/page-size validation не ослаблены. Для filter сохранённое значение каноническое (`Some(Head)` при default), поэтому page-запрос без filter отклоняется; snapshot filter `None` в модели не представим. Добавлены unit tests на все сочетания Option и сервисные проверки с сохранением cursor/pagination.
- **F-03 — History error mapping coverage:** тест `maps_all_public_git_and_operation_error_codes` явно проверяет `HistoryRequestInvalid`, `HistoryOutputTooLarge`, `HistoryParse`, `HistorySnapshotNotFound`, `HistorySnapshotExpired`, `HistoryCursorInvalid`, `HistorySnapshotStale`, `HistoryRefNotFound`, `HistoryTooManyRefs`: точный публичный code/category/message/retryable, отсутствие secret/path/stderr/details и отсутствие коллапса в `INTERNAL_ERROR`.
- **F-04 — documentation synchronization:** актуальные статусы в `ARCHITECTURE.md`, `README.md`, `PROJECT_CONTEXT.md`, `PROGRESS.md`, `ROADMAP.md`, `CHANGELOG.md`, `AGENTS.md`, `docs/ipc-contracts.md`, `docs/security.md`, `docs/error-codes.md`, `docs/release.md` синхронизированы с Stage 5.4/5.4.1; исторические срезы помечены как исторические, включая Stage 5.2 `not started`; Stage 5.4/5.4.1 не объявляется production-ready; UNVERIFIED checklist сохранён.
- **Границы:** `HistoryService` по-прежнему не зависит от Recovery/Database/write API; `OperationRegistry` — единственный limiter; `single_instance.rs`, Recovery Journal semantics, Database Actor invariants, SQLite migrations/triggers и canonical data не изменялись; никаких автоматических replay/retry/resolve/orphan kill нет. Фактические проверки и runtime-ограничения — в `PROGRESS.md`.

### Stage 5 design-freeze traceability (Stage 5 Closure Remediation, AUD-01)

- [Stage 5.0 — Final Architecture & Contracts Freeze (traceability record)](docs/stage-5.0-final-architecture-contracts-freeze.md): фиксирует только подтверждённые DOCUMENTED/IMPLEMENTED решения и границы; отдельный исторический Stage 5.0 freeze/approval-артефакт и Hardening Design Addendum в репозитории отсутствуют, поэтому pre-implementation `USER-APPROVED` статус — `NOT TRACEABLE`. Документ не переписывает историю и не выдаёт позднейшую реализацию за предварительное утверждение.
- [Stage 5.2 — Architecture & Contracts Design (traceability record)](docs/stage-5.2-architecture-contracts-design.md): фиксирует подтверждённые Stage 5.2 contracts/implementation (`04a644d`), сохраняет `IPC_PROTOCOL_VERSION = 2` как исторический контракт Stage 5.2 (текущий глобальный protocol — `4`), Discard 5.2.3 — deferred/NOT IMPLEMENTED; pre-implementation approval record и owner risk acceptance для Discard остаются `NOT TRACEABLE`/`OPEN`.
