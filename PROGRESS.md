# ezgitgui — Progress

> Примечание: разделы ниже по этапам являются историческими снимками на момент выполнения соответствующего этапа (включая старые счётчики тестов и временные статусы). Актуальное состояние и последние проверки — в последнем разделе `Stage 5 Closure Remediation — AUD-01–AUD-04` ниже и в `PROJECT_CONTEXT.md`; исторические счётчики не переписывались.

## Stage 0 — Architecture Reconciliation — Completed (Stage 0–1 scope)

- Зафиксированы утверждённые решения для Stage 1: порядок startup Guard → AppPaths → runtime dirs → logging → `database::open` → Tauri Builder/App → manage/build/run → outer shutdown → logger drop → Guard close; ошибка DB startup даёт exit code `1` и не создаёт Tauri App.
- Зафиксированы Database Actor lifecycle: постоянный Worker Observer владеет `JoinHandle`; Admission Gate на mutex; ordinary queue 256 + резервный Shutdown slot; одна Shutdown Attempt; состояния `Open/Closing/Unconfirmed/Closed/ShutdownFailed`; deadline ACK 5s / overall 10s; `ShutdownReport`/`ShutdownError`; cleanup errors отдельно от primary startup error; `synchronous=FULL`; canonical DB/WAL/SHM/backup не удаляются и не восстанавливаются автоматически.
- Зафиксированы границы слоёв Domain → Application → Infrastructure, единый `AppError`, структурированный logging с fallback `OutputDebugStringW`; Single-Instance Guard не изменяется.
- Файлы ADR и каталог `docs/adr/` отсутствуют; вымышленные ADR не создавались.

## Stage 1 — Backend Foundation — Completed (Stage 1 scope)

**Статус:** Backend Foundation реализован и проверен; Stage 2 (IPC DTO, events, TS generation path) и последующие этапы не начинались.

### Реализовано

- **Domain:** `domain/settings.rs` — `Locale`, `ThemePreference`, `AppMode`, `AppSettings` + доменная валидация.
- **Application:** `application/ports.rs` (`SettingsRepository`, `RepositoryError`, `BoxFuture`), `application/settings.rs` (`SettingsService` без зависимости от SQLite), `application/app_info.rs`.
- **Infrastructure:** `infrastructure/database/*` (перенос `database`, добавлен `repository.rs`), `infrastructure/filesystem/paths.rs`; `single_instance.rs` не изменялся.
- **Errors:** `errors/` — `AppError` с `ErrorCategory` (`Validation/NotFound/Conflict/Database/Permission/Io/Internal/Unavailable`), стабильные коды, `DiagnosticContext` не сериализуется в IPC; технические причины маппятся в безопасные сообщения и логируются на Rust-стороне.
- **Logging:** `logging/mod.rs` — structured fields/request id helper; `logging/diagnostics.rs` — независимый `OutputDebugStringW` fallback для критических ошибок.
- **Database Actor lifecycle (Stage 1):**
  - S1: `database::open` перенесён до Tauri Builder в `app/lifecycle.rs`; startup error → exit code `1` без Tauri App;
  - `StartupError` хранит `primary` и `CleanupErrors` раздельно; `prepare_connection` сохраняет ошибку close;
  - постоянный Worker Observer владеет `JoinHandle`, `catch_unwind`, фиксирует panic/`ObserverFailed`; panic в `OPEN` → `ShutdownFailed`;
  - Admission Gate: `Mutex<GateState>` + `ordinary_outstanding`; ordinary capacity 256, bounded `mpsc` capacity 257 с резервным Shutdown slot; Worker уменьшает счётчик при получении команды;
  - `ShutdownAttempt`: одна Attempt на Actor, `T0 + 5s`/`T0 + 10s`, повторные вызовы присоединяются, timeout → `Unconfirmed`, поздний Observer обновляет Attempt;
  - `ShutdownReport`/`ShutdownError`: checkpoint, connection close, worker join/panic, observer status, ACK, timeout, cleanup errors; `Closed` только при `Succeeded` close + `JoinedOk` worker;
  - `synchronous=FULL`, WAL, foreign keys, busy timeout 5000, autocheckpoint 1000; добавлен `quick_check` перед `integrity_check`; canonical DB/WAL/SHM/backup не удаляются.
- **Application lifecycle:** `app/state.rs` содержит только `AppInfo` и `SettingsService`; `commands.rs` использует application layer и логирует request id/duration; существующие команды `app_get_info`, `settings_get`, `settings_update` сохранены.
- **Generated TS:** ts-rs обновил `AppError.ts` (добавлен `category`) и создал `ErrorCategory.ts` в `src-tauri/src/types/generated/`.

### Изменённые/созданные файлы

- Созданы: `src-tauri/src/app/{mod.rs,lifecycle.rs,state.rs}`, `application/{mod.rs,ports.rs,settings.rs,app_info.rs}`, `domain/{mod.rs,settings.rs}`, `errors/{mod.rs,app_error.rs,codes.rs,diagnostic.rs}`, `logging/diagnostics.rs`, `infrastructure/{mod.rs}`, `infrastructure/filesystem/{mod.rs,paths.rs}` (paths перенесён), `infrastructure/database/repository.rs`.
- Перенесены: `database/*` → `infrastructure/database/*`; `paths.rs` → `infrastructure/filesystem/paths.rs`; `logging.rs` → `logging/mod.rs`; `state.rs` → `app/state.rs`; `info.rs` → `application/app_info.rs`.
- Изменены: `src-tauri/src/lib.rs`, `src-tauri/src/commands.rs`, `src-tauri/src/infrastructure/database/{actor.rs,error.rs,mod.rs,verify.rs,startup.rs,migrations.rs}`, `src-tauri/src/types/generated/AppError.ts`, `src-tauri/src/types/generated/AppInfo.ts` (перегенерация ts-rs), документация.
- Удалены: `src-tauri/src/error.rs`, `src-tauri/src/services/{mod.rs,settings.rs}` (заменены слоями `errors/`, `application/`, `domain/`).
- Документация: `ARCHITECTURE.md`, `PROJECT_CONTEXT.md`, `PROGRESS.md`, `AGENTS.md`.

### Проверки

- `cargo fmt --check` — **passed**.
- `cargo check --all-targets --features test-support` — **passed**.
- `cargo test --features test-support` — **passed**: 35 unit tests + 5 Windows integration tests (0 failed; doc-tests 0).
- `cargo clippy --all-targets --all-features -- -D warnings` — **passed**.
- Frontend/Tauri production build не запускались: Stage 2–6 не начинались.

### Оставшиеся ограничения / следующий шаг

- Stage 2: command-specific DTO (`GetAppInfoResponse` без `data_dir`, `GetSettingsResponse`, `UpdateSettingsRequest/Response` с `deny_unknown_fields`, frontend diagnostics DTO), Tauri events (`settings-updated`), единый экспорт ts-rs в `src/types/generated/`, удаление абсолютного пути из IPC.
- Полный Tauri build, frontend `src/`, integration tests, security review, release build — Stage 3–6.
- `single_instance.rs` не изменялся; Guard Final Audit остаётся **PASS WITH NON-BLOCKING NOTES**.

## Stage 2 — IPC Contracts, Events & Diagnostics — Completed

### Реализовано

- **Command DTO:**
  - `GetAppInfoResponse` (`commands/app_info.rs`) — `name`, `version`, `ipcProtocolVersion`, `schemaVersion`; абсолютный `data_dir` в IPC не передаётся;
  - `SettingsDto`, `Locale`, `ThemePreference`, `AppMode`, `GetSettingsResponse`, `UpdateSettingsRequest`, `UpdateSettingsResponse` (`commands/settings.rs`); `UpdateSettingsRequest` и `SettingsDto` используют `deny_unknown_fields`;
  - доменные типы очищены от Serde/ts-rs, mapping DTO ↔ Domain выполняется на IPC-границе;
  - `AppInfo` остаётся внутренним backend-типом (включая `data_dir`) и не сериализуется в IPC.
- **Frontend diagnostics:** команда `report_frontend_diagnostic` с `ReportFrontendDiagnosticRequest/Response`, `DiagnosticLevel` (`error/warn/info/debug/trace`), `FrontendDiagnosticComponent` (`app-bootstrap/app-shell/settings/ipc/store/events`); `application/diagnostics.rs` валидирует operation/error code/length, применяет rate limit 20 событий / 60 секунд, sanitizer (bearer/token/password/secret/cookie/authorization, GitHub token prefixes, абсолютные пути, stack traces, truncation ≤1024) и пишет через tracing.
- **Events:** typed `settings-updated` (`SettingsUpdatedEvent { settings: SettingsDto }`); emission выполняется только после подтверждённого `SettingsService::update`; ошибка emission логируется и не отменяет сохранение; event не заменяет IPC response.
- **ts-rs:** export_to переведён на `../../src/types/generated/` (target `src/types/generated/`); удалена старая копия `src-tauri/src/types/generated/`; добавлен тест `ts_contract::tests::generated_typescript_matches_rust_contracts` для проверки соответствия generated TypeScript и Rust DTO.
- **Security:** CSP и capabilities не расширялись (`core:default`); добавлены/обновлены `docs/ipc-contracts.md`, `docs/error-codes.md`, `docs/security.md`.

### Изменённые/созданные/удалённые файлы Stage 2

- Созданы: `src-tauri/src/commands/{mod.rs,app_info.rs,settings.rs,diagnostics.rs,events.rs}`, `src-tauri/src/application/diagnostics.rs`, `src-tauri/src/ts_contract.rs`, `docs/ipc-contracts.md`, `docs/error-codes.md`, `docs/security.md`, generated-файлы в `src/types/generated/`.
- Изменены: `src-tauri/src/app/{lifecycle.rs,state.rs}`, `src-tauri/src/application/{mod.rs,settings.rs,app_info.rs}`, `src-tauri/src/domain/settings.rs`, `src-tauri/src/errors/{mod.rs,app_error.rs,codes.rs}`, `src-tauri/src/lib.rs`, `src-tauri/src/application/diagnostics.rs`.
- Удалены: `src-tauri/src/commands.rs` (разделён на `commands/`), старая generated-копия `src-tauri/src/types/generated/`.
- Документация: `ARCHITECTURE.md`, `PROJECT_CONTEXT.md`, `PROGRESS.md`, `AGENTS.md`, `ROADMAP.md`, `CHANGELOG.md`, `README.md`.
- `single_instance.rs` и Database Actor production-логика не изменялись.

### Проверки Stage 2

- `cargo fmt --check` — **passed**.
- `cargo check --all-targets --features test-support` — **passed**.
- `cargo test --features test-support` — **passed**: 56 unit tests + 5 Windows integration tests (0 failed; doc-tests 0).
- `cargo clippy --all-targets --all-features -- -D warnings` — **passed**.
- ts-rs consistency test — **passed** (`generated_typescript_matches_rust_contracts`).
- Frontend-команды, Tauri production build и запуск приложения не выполнялись: Stage 3+ не начинались.

### Оставшиеся ограничения / следующий шаг

- Stage 3: React bootstrap, AppShell, Settings UI/AppInfo UI, Zustand, TanStack Query, i18n, frontend diagnostics client, frontend tests.
- Stage 4–6: integration tests, security review, documentation/quality, Tauri/release build и финальная проверка.

## Stage 3 — React Frontend — Completed

### Реализовано

- **React bootstrap:** `src/main.tsx`, `src/App.tsx`, `src/app/AppProviders.tsx`, `src/app/AppShell.tsx`, `src/app/queryClient.ts`.
- **UI:** Sidebar/Topbar/Content/StatusBar, App Info, Settings; loading/error/success/dirty states; light/dark/system темы; CSS Modules + `tokens.css`/`global.css`; адаптивная вёрстка и focus states; фиктивные Git-разделы не добавлялись.
- **State:** Zustand `appStore.ts` только UI/session state (active section, sidebar, dirty flag, temporary notifications); TanStack Query — `appInfo`, `settings`, mutations, cache invalidation/refetch.
- **IPC services:** typed `invokeCommand` + runtime guards; `app_get_info`, `settings_get`, `settings_update` (точная форма `{ request: { settings } }`), `report_frontend_diagnostic`; нормализация ошибок без `any`.
- **Settings:** `SettingsPage`, `SettingsForm`, `useSettingsForm`, `settingsValidation`; локальный draft, валидация, сохранение, ошибка backend без ложного успеха, cache обновляется только после подтверждения, предупреждение о несохранённых изменениях (beforeunload и навигация).
- **Events:** `settings-updated` listener с очисткой при unmount, защитой от поздней подписки и invalidation settings query; восстановление через `settings_get` при mount/focus/повторном входе.
- **i18n/theme:** `en`/`ru` словари и провайдер; переключение языка после подтверждённого сохранения; тема `system/light/dark` через `data-theme` + `matchMedia` listener; CSS fallback для prefers-color-scheme.
- **Frontend diagnostics:** `useFrontendDiagnostics`, `FrontendDiagnosticReporter`, `AppErrorBoundary`; sanitization, rate limiting, allow-listed error codes, отсутствие бесконечных циклов при ошибке отправки.
- **Config/tests:** `eslint.config.js`, `src/test/setup.ts`, `src/test/testUtils.tsx`; 28 frontend tests (10 files) с Vitest + Testing Library.

### Файлы Stage 3

- Созданы: `eslint.config.js`; `src/main.tsx`, `src/App.tsx`; `src/app/{AppProviders.tsx,AppProviders.test.tsx,AppShell.tsx,AppShell.module.css,queryClient.ts}`; `src/components/{AppErrorBoundary.tsx,AppErrorBoundary.test.tsx,ErrorState.tsx,LoadingState.tsx,StatusBar.tsx}`; `src/features/app-info/AppInfoPage.tsx`; `src/features/diagnostics/{useFrontendDiagnostics.ts,useFrontendDiagnostics.test.tsx}`; `src/features/settings/{SettingsPage.tsx,SettingsPage.test.tsx,SettingsForm.tsx,useSettingsForm.ts,useSettingsForm.test.tsx,settingsValidation.ts,settingsValidation.test.ts}`; `src/services/events/{appEvents.ts,appEvents.test.tsx}`; `src/services/ipc/{invoke.ts,appService.ts,settingsService.ts,diagnosticsService.ts,ipcServices.test.ts}`; `src/stores/appStore.ts`; `src/hooks/{queryKeys.ts,useAppInfo.ts,useSettings.ts,useAppEvents.ts,useThemeEffect.ts,useThemeEffect.test.tsx}`; `src/i18n/{index.ts,en.ts,ru.ts,i18n.test.ts}`; `src/styles/{tokens.css,global.css}`; `src/types/ipc.ts`; `src/test/{setup.ts,testUtils.tsx}`.
- Изменены: документация (`ARCHITECTURE.md`, `PROJECT_CONTEXT.md`, `PROGRESS.md`, `AGENTS.md`, `ROADMAP.md`, `CHANGELOG.md`, `README.md`).
- Rust backend, `single_instance.rs` и Database Actor в Stage 3 не изменялись; generated-файлы в `src/types/generated/` использованы без ручного редактирования.

### Проверки Stage 3

- `npm run typecheck` — **passed**.
- `npm run lint` — **passed**.
- `npm run test` — **passed**: 10 test files, 28 tests.
- `npm run build` — **passed** (`dist/index.html`, CSS, JS собраны Vite).
- Rust проверки (без изменений Rust, финальная регрессия): `cargo fmt --check`, `cargo check --all-targets --features test-support`, `cargo test --features test-support` (56 unit + 5 integration), `cargo clippy --all-targets --all-features -- -D warnings` — **passed**.
- Полный Tauri production build и запуск приложения не выполнялись (Stage 6); Stage 4 не начинался.

### Оставшиеся ограничения / следующий шаг

- Stage 4: интеграционные проверки, security review, проверка реального Tauri IPC/event flow, возможные integration tests.
- Stage 5–6: документационная финализация, полный Tauri build, release build, запуск приложения и финальная проверка.

## Stage 4 — Changes and Diff

### Stage 4.0 — Architecture Freeze — Completed (Documentation Only)

**Статус:** утверждённая архитектура Stage 4 зафиксирована в существующей проектной документации. Rust/React/TS-код не создавался и не изменялся; Cargo/package не изменялись; сборки и тесты не запускались; Stage 4.1 не начинался.

#### Изменённые документы

- `ARCHITECTURE.md` — добавлен раздел Stage 4 (границы слоёв, `GitChangesPort`/`ChangesService`/`CliGitChangesAdapter`, Git CLI security, Status/Diff, лимиты, Process Runner, Cancellation, Paths/Encoding, IPC, Frontend, порядок подэтапов 4.0–4.7).
- `PROJECT_CONTEXT.md` — статус Stage 4.0 и зафиксированные параметры.
- `PROGRESS.md` — этот раздел и порядок подэтапов.
- `docs/ipc-contracts.md` — контракты `changes_get_status`, `changes_get_diff`, `changes_cancel`, DTO и ограничения.
- `docs/error-codes.md` — стабильные Git error codes и правила маппинга.
- `docs/security.md` — Git CLI security, лимиты, process/cancellation и path/encoding правила.

#### Зафиксированные решения Stage 4

- **Границы:** Git CLI вызывается только из Rust Infrastructure через typed `GitCommand` builder и `std::process::Command::new("git")`; frontend не запускает Git; Domain не зависит от Tauri/SQLite/Git CLI/IPC; Application работает через `GitChangesPort`.
- **Git CLI security:** без shell/произвольного argv; `--literal-pathspecs`, `--no-ext-diff`, `--no-textconv`, `--no-color`, `--` перед путями; контролируемое окружение; `-c core.fsmonitor=false`; внешние diff/textconv/fsmonitor отключены; stderr/команды/абсолютные пути/stack traces не передаются в frontend.
- **Status:** `git status --porcelain=v2 -z --untracked-files=all`; поддержка `Modified/Added/Deleted/Renamed/Copied/TypeChanged/Unmerged/Untracked`; staged и unstaged независимо.
- **Diff Engine:** Unified Diff, несколько hunks, Context/Addition/Deletion, `No newline at end of file`, Rename, Binary, Empty, mode-only, synthetic diff для untracked без изменения репозитория.
- **Лимиты (утверждены):** Git timeout `10s`; Diff stdout `2 MiB`; Git stderr `64 KiB`; untracked file `1 MiB`; max Diff lines `100 000`; max parallel Git operations `4`. Для Status утверждён отдельный параметр `STATUS_STDOUT_LIMIT = 8 MiB` (Stage 4.3; обоснование: ~80–100 байт на запись porcelain v2, покрывает порядка 80–100 тыс. изменённых файлов; не меняет Diff-лимиты). Все значения — централизованные константы; превышение → типизированная ошибка; частичный Diff не является успешным результатом.
- **Process Runner:** параллельное чтение stdout/stderr, ограниченная память, timeout, cancellation, `kill()` + `wait()`, отсутствие дочерних процессов, безопасное завершение reader threads, диагностика через tracing; последовательное чтение stdout/stderr запрещено.
- **Cancellation:** `operationId` идентифицирует операцию; `CancellationToken` на `AtomicBool`; отмена завершает и ожидает Git-процесс; повторная отмена идемпотентна; поздний результат не отображается; registry очищается; максимум 4 параллельные операции.
- **Paths/Encoding:** `RepoPath` — только относительный `/`-путь; запрещены absolute/drive-relative/UNC/`..`/`.`/NUL/control; symlink за пределы репозитория не читаются; невалидный UTF-8 содержимого → Binary; невалидный UTF-8 имени → `GIT_UNSUPPORTED_ENCODING`; lossy-преобразование запрещено.
- **IPC:** `changes_get_status`, `changes_get_diff`, `changes_cancel`; request DTO camelCase + `deny_unknown_fields`; ts-rs — единственный генератор; frontend runtime guards; ошибки через `AppError` и стабильные коды.
- **Frontend:** TanStack Query для server state, Zustand только UI state, отдельные hooks status/diff, operationId/cancellation, stale-result protection, CSS Modules/tokens, EN/RU, Light/Dark/System; при отсутствии Repository Manager используется ручной ввод пути репозитория.

#### Порядок подэтапов Stage 4 (детально — ARCHITECTURE.md §4)

1. **4.0 Architecture Freeze** — документационная фиксация (выполнено).
2. **4.1 Domain** — `domain/changes.rs`, доменные инварианты, unit tests.
3. **4.2 Git Infrastructure Foundations** — typed `GitCommand`, path validation, bounded runner, timeout/cancel/caps, `GitError` + tests.
4. **4.3 Git Status** — porcelain v2 `-z` parser/adapter, статусы, status limit confirmation, fixtures + integration temp repo.
5. **4.4 Diff Engine** — Unified Diff parser, untracked synthetic diff, rename/binary/empty/mode-only, лимиты + tests.
6. **4.5 Application + IPC** — `GitChangesPort`, `ChangesService`, `OperationRegistry`, error mapping, DTO/commands, ts-rs, registry/parallel limit tests.
7. **4.6 React Frontend** — changes services/hooks/UI/DiffViewer, cancellation/stale protection, i18n/styles, Vitest.
8. **4.7 Integration & Quality** — temp-Git integration tests, security review, docs/PROGRESS, доступные проверки.

#### Открытые технические параметры (до соответствующих подэтапов)

- `STATUS_STDOUT_LIMIT`: `8 MiB` — утверждён в Stage 4.3.
- `PROCESS_CLEANUP_TIMEOUT`: `1s` — утверждён в Stage 4.3.
- Точный формат/длина `operationId` (Proposed: 1–64 символа `[A-Za-z0-9._-]`) — фиксируется в 4.5.
- Точная Git-конфигурация/порог включения copy detection для `Copied` — проверить в 4.3/4.4 на целевой версии Git.

#### Проверки Stage 4.0

- Сборки, тесты, cargo/npm-команды и Git-команды, изменяющие состояние, **не запускались**.
- Изменялись только существующие Markdown-документы; Rust/React/TS/Cargo/package не изменялись.

### Stage 4.1 — Domain — Completed

**Статус:** Domain Layer для Changes and Diff реализован и проверен; Infrastructure/Git CLI, Application, IPC и Frontend не изменялись; Stage 4.2 не начинался.

#### Файлы

- Создан: `src-tauri/src/domain/changes.rs`.
- Изменены: `src-tauri/src/domain/mod.rs` (`pub mod changes;`), `src-tauri/src/lib.rs` (`pub mod domain;` для публичной доступности доменных типов без dead_code), документация (`ARCHITECTURE.md`, `PROJECT_CONTEXT.md`, `AGENTS.md`, `docs/ipc-contracts.md`, `ROADMAP.md`, `CHANGELOG.md`).

#### Реализованные доменные типы

- `RepoPath` + `RepoPathError`: относительный `/`-путь; strict UTF-8 `from_bytes`; запрет absolute/UNC/drive-absolute/drive-relative, `..`, `.`, пустых компонентов, `\`, `:`, NUL и control chars; без файловых операций и symlink resolution.
- `ChangeStatus`: `None`, `Modified`, `Added`, `Deleted`, `Renamed`, `Copied`, `TypeChanged`, `Unmerged`, `Untracked`.
- `ChangedFile` + `ChangedFileError`: независимые `index_status`/`worktree_status`, `original_path` для rename/copy, инварианты untracked/no-change/rename.
- `DiffScope`: `Staged`, `Unstaged`, `Untracked`.
- `DiffLineKind`: `Context`, `Addition`, `Deletion`.
- `DiffLine`: kind, old/new line numbers, content, `no_newline` flag (маркер `\ No newline at end of file` на предыдущей строке); проверка line-number инвариантов.
- `DiffHunk`: old/new start/lines, header, lines; проверка counts, start и последовательности номеров строк.
- `DiffStats`: additions/deletions, `Default`, `from_hunks`; stats `FileDiff` вычисляются из hunks.
- `FileDiff`: path/old_path/scope, `is_binary`, `mode_changed`, hunks, stats; constructors `new`, `empty`, `binary`, `mode_only`; инварианты binary/no-hunks, old_path != path, untracked без old_path; поддержка multi-hunk, rename, mode-only и synthetic untracked диффов.

#### Тесты

- 10 новых unit-тестов в `domain/changes.rs`: валидные/невалидные `RepoPath`, побайтовый UTF-8, все `ChangeStatus`, staged/unstaged независимость, invalid `ChangedFile`, `DiffLineKind`/no-newline, invalid line numbers, multi-hunk stats, untracked synthetic diff, empty/binary/rename/mode-only, hunk counts/sequence/start.
- Регрессия: `cargo test --features test-support` — **67 unit tests + 5 integration tests passed**.

#### Проверки

- `cargo fmt --check` — **passed**.
- `cargo check --all-targets --features test-support` — **passed**.
- `cargo test --features test-support` — **passed** (67 unit + 5 integration).
- `cargo clippy --all-targets --all-features -- -D warnings` — **passed**.
- Зависимости Cargo не менялись. Frontend/Tauri build не запускались.

#### Открытые вопросы

- `STATUS_STDOUT_LIMIT` (`8 MiB`) утверждён в Stage 4.3.
- Точный формат/length `operationId` — фиксируется в 4.5.
- Copy detection config/порог для `Copied` проверяется в 4.3/4.4.

#### Следующий шаг

Stage 4.2 — Git Infrastructure Foundations — только после отдельного разрешения пользователя.

### Stage 4.2 — Git Infrastructure Foundations — Completed

**Статус:** инфраструктурный фундамент Git реализован и проверен; `git status`/Unified Diff парсеры, `CliGitChangesAdapter`, `GitChangesPort`, `ChangesService`, IPC и Frontend не изменялись; Stage 4.3 не начинался.

#### Созданные/изменённые файлы

- Созданы: `src-tauri/src/infrastructure/git/{mod.rs,git_command.rs,runner.rs,error.rs,cancellation.rs,limits.rs,path.rs}`, `src-tauri/tests/git_infrastructure.rs`, `src-tauri/tests/support/git_runner_helper.rs`.
- Изменены: `src-tauri/src/infrastructure/mod.rs` (`pub mod git;`), `src-tauri/Cargo.toml` (test-only binary `git_runner_test_helper` с `required-features = ["test-support"]`; зависимости не добавлялись/не менялись), документация (`ARCHITECTURE.md`, `PROJECT_CONTEXT.md`, `PROGRESS.md`, `AGENTS.md`, `ROADMAP.md`, `CHANGELOG.md`, `README.md`).

#### Реализовано

- **`GitCommand` (исторический снимок Stage 4.1; с Stage 4.10 используется resolved absolute executable):** только `std::process::Command::new(...)`, без shell; typed `status`/`diff` construction; `RepositoryRoot` cwd; `--literal-pathspecs`, `-c core.fsmonitor=false`, `-c status.renames=true` для status; `--no-ext-diff`, `--no-textconv`, `--no-color`, `--find-renames`, `--unified=3`, optional `--cached`, `--` перед пользовательскими `RepoPath` для diff; `env_clear` + allowlist безопасных parent vars + `GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0`, `GIT_PAGER=cat`; untracked diff и одинаковый old/new path отклоняются на этапе configuration.
- **`RepositoryRoot` / path:** проверка существующего каталога, canonicalize root, `.git` marker, лексический join для отсутствующих путей и `resolve_existing_within_repository` с canonical containment (symlink escape → `PathInvalid`).
- **Runner:** `GitRunner::run` исполняет только `GitCommand`; параллельные stdout/stderr reader threads; ограничение памяти во время чтения (chunk 8 KiB, лимит проверяется до append); `RunOptions` с timeout/stdout/stderr/cancellation; polling `try_wait`; timeout/cancel/limit/read error инициируют termination; `kill` + bounded wait (`PROCESS_CLEANUP_TIMEOUT = 1s`, утверждён в 4.3); reader threads join с bounded ожиданием; cleanup errors сохраняются отдельно от primary error; `NonZeroExit` хранит stderr только внутри; tracing не логирует stderr/argv/пути.
- **`CancellationToken`:** `Arc<AtomicBool>`, shared clone, idempotent cancel; предварительная отмена не запускает процесс; гонка cancel/normal exit детерминированно разрешается проверкой токена до классификации успеха.
- **`GitError`:** внутренние категории configuration/executable/spawn/non-zero/timeout/cancelled/stdout limit/stderr limit/stream read/kill/wait/cleanup, repository/path validation; `CleanupError` для kill/wait/reader cleanup; отсутствие публичного изменения IPC-контрактов (маппинг в `AppError` — Stage 4.5).
- **Лимиты:** централизованы `GIT_TIMEOUT = 10s`, `DIFF_STDOUT_LIMIT = 2 MiB`, `GIT_STDERR_LIMIT = 64 KiB`, `UNTRACKED_FILE_LIMIT = 1 MiB`, `MAX_DIFF_LINES = 100_000`, `MAX_PARALLEL_OPERATIONS = 4`; `STATUS_STDOUT_LIMIT = 8 MiB` и `PROCESS_CLEANUP_TIMEOUT = 1s` утверждены в Stage 4.3.

#### Тесты

- Unit: `GitCommand` flags/env/path separator/untracked rejection; controlled env удаляет `GIT_*`/секреты; `RepositoryRoot` и symlink escape (на Windows symlink test явно пропускается при отсутствии прав); limits; cancellation; `GitError` display/cleanup; runner success/non-zero/missing executable/timeout/cancellation/repeated cancellation/cancel-before-spawn/cancel-vs-exit race/stdout+stderr caps/parallel piping/read errors/reader panic cleanup/reader thread limit stops early и marker-проверки отсутствия позднего завершения процесса.
- Integration (`tests/git_infrastructure.rs`): временный Git-репозиторий, `GitCommand::status` + runner через контролируемое окружение, `GitCommand::diff` с option-like именем файла (`dir/-leading name.txt`) после `--`.
- Итог `cargo test --features test-support`: **91 unit tests + 7 integration tests passed** (2 git infrastructure + 5 single-instance).

#### Проверки

- `cargo fmt --check` — **passed**.
- `cargo check --all-targets --features test-support` — **passed**.
- `cargo test --features test-support` — **passed** (91 unit + 7 integration).
- `cargo clippy --all-targets --all-features -- -D warnings` — **passed**.
- Frontend build и полный Tauri production build не запускались.

#### Открытые вопросы / ограничения

- `PROCESS_CLEANUP_TIMEOUT = 1s`: bounded wait/join после kill/exit; утверждён в Stage 4.3.
- `STATUS_STDOUT_LIMIT` (`8 MiB`) утверждён в Stage 4.3.
- Внутренние `GitErrorKind::CommandConfiguration`, `StderrLimitExceeded`, cleanup/process errors пока не имеют отдельных публичных кодов в `docs/error-codes.md`; маппинг в стабильные `AppError` коды и возможное уточнение документации — Stage 4.5 (публичный контракт самовольно не менялся).
- Reader threads с блокирующим чтением не могут быть принудительно прерваны, если внешний процесс-наследник удерживает pipe; при штатной работе `GitCommand` внешние helper-программы запрещены, child kill+wait закрывает pipe, а превышение cleanup timeout фиксируется как `ReaderJoinTimedOut` и не скрывается.
- `RepositoryRoot` проверяет наличие `.git`, но полноценная Git-валидация worktree и status/stdout limit — Stage 4.3.
- `operationId`/`OperationRegistry` и лимит 4 параллельных операций — Stage 4.5.

#### Следующий шаг

Stage 4.3 — Git Status — только после отдельного разрешения пользователя.

### Stage 4.3 — Git Status & Diff Parsing — Completed

**Статус:** parsing layer для `git status --porcelain=v2 -z` и Unified Diff реализован и проверен; approved параметры Stage 4.2 зафиксированы. Synthetic untracked diff, `CliGitChangesAdapter`, `GitChangesPort`, `ChangesService`, `OperationRegistry`, IPC и Frontend не реализовывались; Stage 4.4 не начинался.

#### Созданные/изменённые файлы

- Созданы: `src-tauri/src/infrastructure/git/status.rs`, `src-tauri/src/infrastructure/git/diff.rs`.
- Изменены: `src-tauri/src/infrastructure/git/mod.rs` (публикация parser modules и re-exports), `src-tauri/src/infrastructure/git/limits.rs` (`STATUS_STDOUT_LIMIT`, `PROCESS_CLEANUP_TIMEOUT`), `src-tauri/src/infrastructure/git/runner.rs` (использование утверждённой константы без изменения поведения), `src-tauri/src/domain/changes.rs` (`FileStatus`, valid zero-count `DiffHunk` range, `ChangedFile::file_status`), `src-tauri/tests/git_infrastructure.rs` (integration parsing реального Git output), документация (`ARCHITECTURE.md`, `PROJECT_CONTEXT.md`, `PROGRESS.md`, `ROADMAP.md`, `CHANGELOG.md`, `AGENTS.md`, `README.md`, `docs/security.md`, `docs/ipc-contracts.md`).

#### Утверждённые параметры

- `STATUS_STDOUT_LIMIT = 8 MiB` — утверждён, статус Proposed удалён; используется в integration test и доступен из `infrastructure::git::limits`.
- `PROCESS_CLEANUP_TIMEOUT = 1s` — утверждён, статус Proposed удалён; используется runner для bounded wait/join.
- Дублирующие значения не создавались; централизация сохранена в `limits.rs`.

#### Status parser (`status.rs`)

- Модели: `ParsedStatus`, `StatusEntry`, `StatusKind` (`Ordinary`, `Renamed`, `Copied`, `Unmerged`, `Untracked`, `Ignored`); `FileStatus` вынесен в Domain как пара `index`/`worktree`.
- Записи: `1` (ordinary), `2` (rename/copy с отдельным NUL-terminated source path), `u` (unmerged), `?` (untracked), `!` (ignored).
- Проверки: NUL-терминация каждого поля, отсутствие пустых/лишних записей, строгий разбор полей по одному разделителю, XY statuses и combinations, submodule field (`N...`/`S...`), 6-значные octal modes, object IDs 40/64 hex, rename/copy score `R/C` + 0–100 и соответствие XY, source path non-empty и не равен path.
- Пути: `StatusEntry` хранит original path bytes в `Vec<u8>` без потерь; `try_path`/`try_original_path` выполняют строгое UTF-8/RepoPath-преобразование; не-UTF-8 путь не превращается в lossy строку (`RepoPathError::InvalidUtf8`).
- Ошибки: `StatusParseError { kind, record_index, offset }`; Display содержит только тип и числовую позицию, без raw output/путей.

#### Diff parser (`diff.rs`)

- Модели: `ParsedDiff` (список domain `FileDiff`), переиспользованы domain `FileDiff`, `DiffHunk`, `DiffLine`, `DiffLineKind`, `DiffScope`, `DiffStats`.
- Поддержано: `diff --git` (включая quoted paths и пути с пробелами), `index`, `old/new mode`, `new/deleted file mode`, `similarity/dissimilarity index`, `rename/copy from/to`, `---`/`+++` с `/dev/null` и trailing tab, `Binary files ... differ`, `@@` hunk headers, несколько hunks и файлов, context/addition/deletion, `\ No newline at end of file` на предыдущей строке.
- Проверки: порядок секций и metadata pairs, корректность index/mode/percentage/rename metadata, диапазоны hunk (включая valid `-2,0`), счётчики hunk, префиксы строк, отсутствие content у binary, UTF-8 заголовков и content, конвертация путей в `RepoPath` (InvalidPath / InvalidPathEncoding), `MAX_DIFF_LINES = 100_000` считается по строкам входа с ранним отказом `TooManyLines`.
- Diff не применяется к файлам и не изменяет репозиторий.
- Ошибки: `DiffParseError { kind, line, file_index }`; Display не содержит raw diff, путей или контента.

#### Domain изменения

- Добавлен `FileStatus { index, worktree }` с `new`/`is_unmodified`; `ChangedFile::file_status()` возвращает пару.
- `DiffHunk::new` теперь принимает valid unified diff zero-count ranges с ненулевым start (`@@ -2,0 +3 @@`), при этом `start == 0` с положительным count по-прежнему отклоняется.

#### Тесты

- Status: ordinary/staged/unstaged/both/added/deleted/type-changed, untracked, ignored, rename/copy, unmerged XY set, spaces/Unicode/non-UTF-8 bytes, multiple records, SHA-256 OIDs, empty input, missing NUL, empty/trailing record, unknown record type, malformed fields, invalid XY/submodule/modes/OIDs/scores/source path, safe Display, arbitrary input no-panic.
- Diff: ordinary/staged scope/multiple files/deleted/new/empty/mode-only/rename/copy/binary, spaces/tabs/quoted escapes, multiple hunks + zero-count range, no-newline markers, invalid headers/ranges/counters/prefixes/markers/metadata/incomplete sections, binary with content, invalid UTF-8 path/content, `MAX_DIFF_LINES`, truncated/arbitrary input no-panic.
- Fuzz-инфраструктура (cargo-fuzz/proptest) в проекте отсутствует; зависимости не добавлялись, вместо этого добавлены deterministic property-oriented robustness tests на truncation и pseudo-random bytes.
- Integration (`tests/git_infrastructure.rs`): parsing реального `git status` (modified/staged/rename/untracked) и `git diff` во временном репозитории.
- Итог: **124 unit tests + 7 integration tests passed** (2 git infrastructure + 5 single-instance).

#### Проверки

- `cargo fmt --check` — **passed**.
- `cargo check --all-targets --features test-support` — **passed**.
- `cargo test --features test-support` — **passed** (124 unit + 7 integration).
- `cargo clippy --all-targets --all-features -- -D warnings` — **passed**.
- Frontend build и полный Tauri production build не запускались.

#### Ограничения / открытые вопросы

- Synthetic untracked diff и адаптер (`CliGitChangesAdapter`) — Stage 4.4+; `GitChangesPort`/`ChangesService`/`OperationRegistry`/IPC — Stage 4.5.
- Diff content в Domain хранится как UTF-8 `String`; невалидный UTF-8 в diff content даёт typed `InvalidUtf8Content`, lossy-преобразование отсутствует. Если для tracked-файлов потребуется трактовать такой diff как Binary, это решение нужно принять в Stage 4.4 (архитектурное правило «invalid UTF-8 content → Binary» относится к untracked file read).
- Публичный маппинг parse errors в `AppError` коды (`GIT_OUTPUT_INVALID`, `GIT_UNSUPPORTED_ENCODING`, `GIT_PATH_INVALID`, `GIT_DIFF_TOO_LARGE`) — Stage 4.5; публичные IPC коды не менялись.
- Парсер ожидает стандартные `a/`/`b/` prefixes и английский no-newline marker (контролируемое окружение Git не задаёт локализацию/префиксы); нестандартные пользовательские конфиги diff prefixes в Stage 4.3 не поддерживаются.
- Для очень больших diff parser сначала проверяет line limit на всём входе (до семантического разбора), что соответствует утверждённому `MAX_DIFF_LINES`.
- CRLF-разделители строк в diff нормализуются (trailing `\r` удаляется при разбиении на строки); diff не применяется к файлам, поэтому содержимое файлов не изменяется.
- Git quoted paths декодируются по C-style/octal escape-правилам; парсер не теряет исходные path bytes status-записей и не выполняет lossy-преобразование UTF-8.

#### Следующий шаг

Stage 4.4 — Diff Engine / synthetic untracked diff и adapter — только после отдельного разрешения пользователя.

### Stage 4.4 — Git Changes Integration — Completed

**Статус:** Application port/service и Infrastructure CLI adapter/synthetic untracked diff реализованы и проверены; IPC/DTO, `OperationRegistry`, `AppError` mapping, Frontend и Stage 4.5 не начинались.

#### Созданные/изменённые файлы

- Созданы: `src-tauri/src/application/cancellation.rs`, `src-tauri/src/application/git_ports.rs`, `src-tauri/src/application/changes.rs`, `src-tauri/src/infrastructure/git/adapter.rs`, `src-tauri/src/infrastructure/git/untracked.rs`, `src-tauri/tests/git_changes.rs`.
- Изменены: `src-tauri/src/application/mod.rs`, `src-tauri/src/infrastructure/git/cancellation.rs` (re-export Application token), `src-tauri/src/infrastructure/git/mod.rs`, `src-tauri/src/lib.rs` (`pub mod application;` для интеграционных тестов/порта), документация (`ARCHITECTURE.md`, `PROJECT_CONTEXT.md`, `PROGRESS.md`, `ROADMAP.md`, `CHANGELOG.md`, `AGENTS.md`, `README.md`, `docs/security.md`).

#### Application Layer

- **`GitChangesPort`** (`application/git_ports.rs`): read-only операции `get_status(repository_path, CancellationToken) -> Vec<ChangedFile>` и `get_file_diff(repository_path, path, old_path, scope, CancellationToken) -> FileDiff`; только Domain-типы, `BoxFuture`, `CancellationToken`; без Tauri, IPC, `std::process::Command` и Infrastructure.
- **`CancellationToken`** перенесён в `application/cancellation.rs` и re-exported из `infrastructure::git` для обратной совместимости; `OperationRegistry` не добавлялся.
- **`ChangesService`** (`application/changes.rs`): проверяет непустой repository path, запрещает old_path для `DiffScope::Untracked` и old_path == path, проверяет cancellation до/после вызова порта, не возвращает поздний успешный результат после отмены, сохраняет типизированные ошибки порта и cleanup-детали.
- **`ChangesError` / `ChangesErrorKind` / `CleanupFailure`**: различают repository errors, invalid path/encoding, invalid request, Git unavailable/command failed/execution failed/output limit/timeout/cancelled, status/diff parsing с позицией и причиной, invalid status/diff result, untracked too large, diff too large, binary category, file read/changed/not regular/reparse point, too many operations и internal; cleanup-ошибки хранятся отдельным списком и не подменяют первичную причину. Публичный `AppError` mapping не реализован (Stage 4.5).

#### Infrastructure Layer

- **`CliGitChangesAdapter`** (`infrastructure/git/adapter.rs`):
  - `get_status`: `RepositoryRoot` → `GitCommand::status` → `GitRunner` (`STATUS_STDOUT_LIMIT = 8 MiB`, timeout/stderr limits/cancellation) → `parse_status` → `ChangedFile` с независимыми staged/unstaged статусами; ignored записи исключаются; не-UTF-8 имя → `UnsupportedPathEncoding`.
  - `get_file_diff`: `Staged` → `GitCommand::diff(--cached)`, `Unstaged` → `GitCommand::diff`, `Untracked` → synthetic `FileDiff` без Git; пустой tracked-diff → `FileDiff::empty`; multi-file/invalid result → typed error; частичный результат не возвращается.
  - Blocking Git/file работа выполняется через `tokio::task::spawn_blocking`; cancellation передаётся в `RunOptions`/untracked reader; поздний успех после отмены превращается в `Cancelled`, существующая ошибка с cleanup сохраняется.
  - **Параллельность:** fail-fast limiter на `MAX_PARALLEL_OPERATIONS = 4` без внутренней очереди; 5-я одновременная операция получает `TooManyOperations`; permit освобождается при успехе/ошибке/отмене/panic; `OperationRegistry` не создавался.
  - Error mapping `GitError`/`StatusParseError`/`DiffParseError`/`RepoPathError`/`UntrackedDiffError` сохраняет причину/позицию/cleanup.
- **Synthetic Untracked Diff** (`infrastructure/git/untracked.rs`):
  - Создаёт `FileDiff` напрямую (hunk `@@ -0,0 +1,N @@`, addition lines, no-newline на последней строке); не генерирует Unified Diff текст, не вызывает Git, не создаёт временные файлы и не изменяет исходный файл.
  - Размер: `UNTRACKED_FILE_LIMIT = 1 MiB` проверяется по metadata до open, по metadata открытого handle, и в bounded-чтении (8 KiB chunks); `MAX_DIFF_LINES = 100_000` проверяется при построении строк. Превышения → `TooLarge`/`TooManyLines` (adapter: `UntrackedTooLarge`/`DiffTooLarge`).
  - Пустой файл → empty `FileDiff`; UTF-8 текст → добавления; NUL/invalid UTF-8/управляющие байты (кроме `\n`/`\r`/`\t`) → `is_binary = true` без lossy-преобразования.
  - Безопасность чтения: `RepoPath` + canonical `RepositoryRoot`; проверка каждого компонента на symlink/reparse point (на Windows `FILE_ATTRIBUTE_REPARSE_POINT`); запрет не-regular-file; canonical containment; Windows open с `FILE_FLAG_OPEN_REPARSE_POINT`; проверка metadata открытого handle; snapshots `(length, modified)` до open / после read / по финальному пути обнаруживают изменение или удаление файла.
  - TOCTOU: абсолютная защита не заявляется; использованы no-follow open, handle metadata, snapshots и повторная проверка пути; узкое окно гонки ОС документировано.

#### Тесты

- Application: fake port проверяет передачу request/path/old_path/scope, валидацию параметров, propagation typed error с cleanup, pre-cancel без вызова порта, отмену и подавление позднего успеха.
- Adapter unit: limiter cap 4/release/thread-safety, error mappings всех категорий, сохранение cleanup, pre-cancel без Git, отклонение old_path у untracked.
- Untracked unit: text/UTF-8/no-newline, empty, binary (NUL/invalid UTF-8/control), exactly 1 MiB, >1 MiB, >100k lines, missing file, directory, traversal rejection, removal/change между validation и open, metadata snapshot change, cancellation, symlink (тест явно пропускается на хосте без прав), Windows junction (`mklink /J`, выполнен и отклонён).
- Integration (`tests/git_changes.rs`): временные Git-репозитории — empty/clean repo, staged/unstaged status и независимые diff для одного файла, rename metadata, untracked synthetic text/binary/over-limit, Git errors, cancellation, typed errors без partial result.
- Итог: **151 unit tests + 16 integration tests passed** (2 `git_infrastructure` + 9 `git_changes` + 5 `single_instance`).

#### Проверки

- `cargo fmt --check` — **passed**.
- `cargo check --all-targets --features test-support` — **passed**.
- `cargo test --features test-support` — **passed** (151 unit + 16 integration).
- `cargo clippy --all-targets --all-features -- -D warnings` — **passed**.
- Frontend build и полный Tauri production build не запускались.

#### Ограничения / открытые вопросы

- `OperationRegistry`, `operationId`, `changes_get_status`/`changes_get_diff`/`changes_cancel`, IPC DTO, ts-rs и `AppError` mapping — Stage 4.5.
- Параллельный limiter действует в пределах экземпляра `CliGitChangesAdapter`; глобальный реестр операций с `operationId` — Stage 4.5.
- Абсолютная TOCTOU-защита файловой системы не гарантируется; snapshots/no-follow open снижают риск, но внешняя замена файла в узком окне ОС может быть не обнаружена. На non-Windows нет `FILE_FLAG_OPEN_REPARSE_POINT`; проект ориентирован на Windows.
- Бинарные untracked/parsed diff возвращаются как `FileDiff { is_binary: true }`, а не как ошибка; `ChangesErrorKind::BinaryFile` присутствует в error taxonomy для явного различения binary-категории.
- Символьные ссылки в unit-тесте untracked пропускаются, если Windows-хост не разрешает создание symlink (в текущем прогоне прав не было); junction-тест выполнен.
- Diff-контент tracked-файлов по-прежнему должен быть валидным UTF-8 (иначе `InvalidUtf8Content`); поведение binary при invalid UTF-8 tracked-diff может быть уточнено в следующих этапах.

#### Следующий шаг

Stage 4.5 — Application IPC/OperationRegistry/AppError mapping — только после отдельного разрешения пользователя.

### Stage 4.5 — Operation Management, IPC & Error Mapping — Completed

**Статус:** `OperationRegistry`, operationId/state machine, admission control, TTL/memory budget, async start/get/cancel, typed IPC DTO/commands/ts-rs, AppError mapping, typed operation event, frontend IPC/event/hook integration, bounded shutdown и документация реализованы и проверены. Полноценный Git UI/Stage 4.6 и Stage 4.7 не начинались; Database Actor/Single-Instance Guard/single_instance.rs/migrations/Stage 2-3 contracts не изменялись по поведению.

#### Созданные/изменённые файлы

- Созданы Rust: `src-tauri/src/application/operations.rs` (`OperationId`, `OperationState`, `OperationRegistry`, `OperationResult`, `OperationSnapshot`, `OperationUpdate`, `OperationEventSink`, `OperationShutdownReport`), `src-tauri/src/commands/changes.rs` (DTO/commands/validation/mapping), `src-tauri/src/app/operation_events.rs` (`TauriOperationEventSink`), `src-tauri/tests/git_operations.rs`.
- Созданы frontend: `src/services/ipc/changesService.ts`, `src/services/ipc/changesService.test.ts`, `src/services/events/gitOperationEvents.ts`, `src/services/events/gitOperationEvents.test.tsx`, `src/hooks/useGitOperation.ts`, `src/hooks/useGitOperation.test.tsx`.
- Сгенерированы ts-rs: `OperationIdDto.ts`, `OperationStatusDto.ts`, `DiffScopeDto.ts`, `ChangeStatusDto.ts`, `DiffLineKindDto.ts`, `ChangedFileDto.ts`, `GitStatusDto.ts`, `DiffLineDto.ts`, `DiffHunkDto.ts`, `DiffStatsDto.ts`, `GitFileDiffDto.ts`, `StartGitStatusRequest.ts`, `StartGitFileDiffRequest.ts`, `GetOperationRequest.ts`, `GetOperationResponse.ts`, `CancelOperationRequest.ts`, `CancelOperationResponse.ts`, `StartGitOperationResponse.ts`, `GitOperationUpdatedEvent.ts` в `src/types/generated/`.
- Изменены Rust: `src-tauri/src/app/{state.rs,lifecycle.rs,mod.rs}`, `src-tauri/src/commands/{mod.rs,events.rs}`, `src-tauri/src/application/{mod.rs,git_ports.rs,changes.rs,diagnostics.rs}`, `src-tauri/src/infrastructure/git/{adapter.rs,limits.rs}`, `src-tauri/src/errors/codes.rs`, `src-tauri/src/ts_contract.rs`.
- Изменены frontend: `src/types/ipc.ts`, `src/services/ipc/diagnosticsService.ts`.
- Документация: `ARCHITECTURE.md`, `PROJECT_CONTEXT.md`, `PROGRESS.md`, `ROADMAP.md`, `CHANGELOG.md`, `AGENTS.md`, `README.md`, `docs/ipc-contracts.md`, `docs/error-codes.md`, `docs/security.md`.

#### OperationRegistry и operationId

- `OperationRegistry` — единственный экземпляр в `AppState`; Application не зависит от Tauri/IPC DTO (события через `OperationEventSink`).
- `OperationId` — внутренний `u64` (старт с 1), CAS-генератор с checked_add и контролируемой ошибкой при overflow; в JSON/DTO передаётся десятичной строкой (`OperationIdDto = string`), без JS number хранения; ID не переиспользуется и не является авторизацией.
- Состояния: `Running`, `Cancelling`, `Succeeded`, `Failed`, `Cancelled`. Терминальное состояние выставляется один раз; двойное завершение игнорируется; повторная отмена идемпотентна (`accepted=false` в `Cancelling`); отмена терминальной операции — `OPERATION_ALREADY_FINISHED`; неизвестный/истёкший ID — `OPERATION_NOT_FOUND`; отменённая операция не может стать `Succeeded`.
- Panic внутренней Tokio-задачи перехватывается supervisor-ом (`JoinError`) и превращается в безопасную `Failed(Internal)`, слот освобождается; supervisor handles хранятся в Registry (не detached).

#### Admission control, TTL и память

- `MAX_PARALLEL_OPERATIONS = 4` перенесён в Application (`application/operations.rs`), Infrastructure `limits.rs` re-export-ит его. Внутренний limiter `CliGitChangesAdapter` удалён; Registry — единственный admission control. 5-я активная операция получает `TOO_MANY_OPERATIONS` сразу, без очереди; слот освобождается при успехе, ошибке, отмене и panic.
- TTL завершённых: `5 minutes`; максимум завершённых записей: `16`; бюджет результатов: `16 MiB`. Оценка размера учитывает строки/пути/metadata/headers/hunks/error reasons/cleanup с saturating-арифметикой. Активные записи не вытесняются. Очистка TTL/вытеснение выполняются opportunistically при операциях Registry (без бесконечного polling loop). Oversized результат → `ResultTooLarge`/`Failed` с диагностикой (`INTERNAL_ERROR`).

#### Async запуск, IPC commands/DTO

- Flow: validate → shutdown check → admission → id/token → register Running (Running event) → supervisor spawn `ChangesService` (внутри adapter `spawn_blocking`) → terminal result/event → slot release.
- `commands/changes.rs`: `git_start_status`, `git_start_file_diff` (async commands для runtime-контекста spawn), `git_get_operation`, `git_cancel_operation`; request DTO camelCase + `deny_unknown_fields`, nullable `oldPath` (omitted/`null` accepted), operationId strict decimal validation, repository path/RepoPath/DiffScope validation, safe mapping.
- DTO: `OperationIdDto` (string newtype), `OperationStatusDto`, `DiffScopeDto`, `ChangeStatusDto`, `DiffLineKindDto`, `ChangedFileDto`, `GitStatusDto`, `DiffLineDto`, `DiffHunkDto`, `DiffStatsDto`, `GitFileDiffDto`, Start/Get/Cancel request/response, `GitOperationUpdatedEvent`. `GetOperationResponse` содержит `operationId`, `state`, `sequence: number`, nullable `status`/`fileDiff`/`error`; binary/empty/rename/staged-unstaged semantics сохранены. ts-rs consistency test расширен всеми DTO.
- Events: `git-operation-updated` (`GitOperationUpdatedEvent { operationId, state, sequence, error }`) через `OperationEventSink`/`TauriOperationEventSink`, attach в Tauri `setup`; emission только после state update; ошибка emit логируется и не откатывает Registry; payload не содержит result/diff.

#### AppError mapping

- `ChangesError::to_app_error` в `application/git_ports.rs`; добавлены stable codes в `errors/codes.rs` и `docs/error-codes.md`: `GIT_REPOSITORY_NOT_FOUND`, `GIT_REPOSITORY_INVALID`, `GIT_EXECUTABLE_NOT_FOUND`, `GIT_EXECUTION_FAILED`, `GIT_TIMEOUT`, `GIT_CANCELLED`, `GIT_OUTPUT_INVALID`, `GIT_UNSUPPORTED_ENCODING`, `GIT_PATH_INVALID`, `GIT_DIFF_TOO_LARGE`, `GIT_FILE_TOO_LARGE`, `OPERATION_NOT_FOUND`, `OPERATION_ALREADY_FINISHED`, `TOO_MANY_OPERATIONS`, `INTERNAL_ERROR` (ранее Proposed-имена Stage 4.0 заменены без дублирующих кодов).
- Публичные сообщения статические/безопасные; `details` не заполняются; stderr, raw Git output, абсолютные пути, контент, env/секреты, stack traces и cleanup/system details не попадают в frontend (cleanup остаётся в `CleanupFailure`/tracing/diagnostics). Diagnostics allowlist backend/frontend дополнен новыми кодами.

#### Frontend integration (без Git UI)

- `services/ipc/changesService.ts`: typed Start/Get/Cancel wrappers с generated DTO guards; `services/events/gitOperationEvents.ts`: typed listener `git-operation-updated` с cleanup; `types/ipc.ts`: imports/exports generated DTO + runtime guards (operationId decimal string, operation state, status/diff dto, event, error).
- `hooks/useGitOperation.ts`: string operationId, loading/cancelling/error/cancelled state, sequence-based stale event/response protection, recovery of missed terminal event через `git_get_operation` (mount/refresh/focus/visibility), cancel IPC + safe unknown/expired handling, event subscription cleanup/unmount. Existing AppProviders/QueryClient/Zustand/TanStack Query/Stage 3 UI не изменялись; полноценный ChangesPage/DiffViewer не создавался.

#### Shutdown lifecycle

- `app/lifecycle.rs`: подняты `CliGitChangesAdapter → ChangesService → OperationRegistry` в `AppState`; `TauriOperationEventSink` attach в `setup`; shutdown sequence: `shutdown_operations(&lifecycle_operations)` (forbid new, cancel active, bounded wait, cleanup diagnostics) → `shutdown_database(&lifecycle_db)` → return; Single-Instance Guard закрывается в `run_guarded` только после `run_inner` (existing order). `Unconfirmed` Git operation shutdown логируется, даёт exit code `1` и не утверждает успешное завершение. Database Actor deadlines/Closed invariants, `single_instance.rs` и migrations не изменялись.

#### Тесты

- Rust unit: 19 `OperationRegistry` тестов (IDs/overflow, state transitions, double completion, cancel/idempotent/terminal, unknown, TTL only completed, max completed eviction, memory budget eviction/oversized, 4 parallel/5th rejected, panic slot release, failed error cleanup, shutdown cancel/cleanup, bounded timeout/Unconfirmed/retry, cancel-complete race, failed event no rollback, diff event no payload, operationId parsing, request validation before admission); AppError mapping all codes/safe display/cleanup estimated; commands/DTO serde deny unknown/nullable/float none, validation/mapping, command flow, cancel finished/repeated, error mapping; events payload; ts-rs consistency all DTO files; existing Stage 0–4.4 tests.
- Rust integration: `tests/git_operations.rs` (real temp repos: registry status/diff operations, shutdown bounded/reject new work); existing `git_changes` 9, `git_infrastructure` 2, `single_instance` 5.
- Итог Rust: **198 unit + 18 integration passed**.
- Frontend: `changesService.test.ts` (5), `gitOperationEvents.test.tsx` (2), `useGitOperation.test.tsx` (5) + existing Stage 3 tests → **13 files / 40 tests passed**; `npm run typecheck`, `npm run lint`, `npm run build` passed.

#### Проверки

- `cargo fmt --check` — **passed**.
- `cargo check --all-targets --features test-support` — **passed**.
- `cargo test --features test-support` — **passed** (198 unit + 18 integration).
- `cargo clippy --all-targets --all-features -- -D warnings` — **passed**.
- `npm run typecheck` — **passed**.
- `npm run lint` — **passed**.
- `npm run test` — **passed** (13 files, 40 tests).
- `npm run build` — **passed**.
- Полный Tauri/release production build и запуск готового приложения не выполнялись.

#### Открытые вопросы / ограничения

- Полноценный Git UI (`ChangesPage`/`ChangesFileList`/`DiffViewer`, i18n/style UI) — Stage 4.6; `useGitOperation` — низкоуровневый application/frontend integration hook без UI.
- Full Tauri app runtime shutdown ordering не проверялся end-to-end production-запуском (Tauri build/launch вне Stage 4.5 проверок); порядок зафиксирован в `lifecycle.rs`, registry shutdown/DB Actor/single-instance покрыты раздельными тестами. Tauri runtime shutdown + блокирующий `spawn_blocking` могут дать `Unconfirmed` при превышении `OPERATION_SHUTDOWN_TIMEOUT = 10s`, это честно диагностируется.
- Завершённые результаты чистятся opportunistic (при start/get/cancel/finish/shutdown), без background polling; память ограничена бюджетом/TTL/максимумом записей.
- `ResultTooLarge`/overflow/internal cleanup остаются безопасными `INTERNAL_ERROR`; публичные коды Stage 4.0 placeholder заменены Stage 4.5 списком; при необходимости отдельной миграции внешних клиентов старых Proposed-кодов нет (они не были реализованы).
- Frontend event listener fallback focus/visibility refresh покрыт тестами; при полной потере событий UI может вызвать `refresh()`/`git_get_operation`.

#### Следующий шаг

Stage 4.6 — React Frontend Changes UI — выполнено (см. следующий раздел).

### Stage 4.6 — React Frontend Changes UI — Completed

**Статус:** frontend-раздел Git Changes UI (`ChangesPage`/`ChangesFileList`/`DiffViewer`, i18n, стили и тесты) реализован и проверен. Rust backend, IPC-контракты/DTO, SQLite/migrations, Database Actor, Single-Instance Guard, а также существующие `changesService`/`gitOperationEvents`/`useGitOperation` по поведению не изменялись. Git write-операции (staging/unstage/commit/discard и т.п.) не добавлялись; Stage 4.7+ не начинались.

#### Созданные/изменённые файлы

- Созданы frontend: `src/features/changes/{changesModel.ts,diffModel.ts,ChangesPage.tsx,ChangesToolbar.tsx,ChangesFileList.tsx,ChangesFileItem.tsx,OperationIndicator.tsx,ChangesEmptyState.tsx,ChangesErrorState.tsx,DiffHeader.tsx,DiffViewer.tsx,DiffHunk.tsx,DiffLine.tsx,BinaryDiffNotice.tsx,Changes.module.css}`.
- Созданы тесты: `src/features/changes/{ChangesPage.test.tsx,ChangesFileList.test.tsx,DiffViewer.test.tsx}`.
- Изменены frontend: `src/app/AppShell.tsx` (навигация и рендер ChangesPage), `src/components/StatusBar.tsx` (название раздела), `src/stores/appStore.ts` (`changes` section + `changesRepositoryPath`), `src/hooks/queryKeys.ts` (ключи status/diff/diffRoot), `src/i18n/en.ts`, `src/i18n/ru.ts` (полный блок `changes.*` и `nav.changes`), `src/test/testUtils.tsx` (reset `changesRepositoryPath`), `src/app/AppProviders.test.tsx` (навигация в Changes и отсутствие IPC до выбора репозитория).
- Документация: `ARCHITECTURE.md`, `PROJECT_CONTEXT.md`, `PROGRESS.md`, `ROADMAP.md`, `CHANGELOG.md`, `AGENTS.md`, `README.md`.

#### Реализовано

- **ChangesPage:** ручной ввод `repositoryPath` (пока нет Repository Manager), `Load`/`Refresh`, загрузка status и diff только через существующие typed IPC wrappers `startGitStatus`/`startGitFileDiff` и `useGitOperation`; TanStack Query используется как кэш результатов (`changesStatus`/`changesDiff`, `diffRoot` invalidation), Zustand хранит только UI state (`changes` section и путь репозитория). Запросы защищены generation-счётчиками от устаревших start/result; смена репозитория очищает выбранный файл, diff request и старые queries; ошибки отображаются локализованно без raw backend-деталей; retry и отмена выполняются через существующие операции. Начатый status/diff запрос показывает индикатор операции с кнопкой Cancel; при смене запроса/размонтировании поздние ответы игнорируются.
- **ChangesFileList/ChangesFileItem:** одна запись на `ChangedFileDto.path`, все статусы (`modified/added/deleted/renamed/copied/typeChanged/unmerged/untracked`) с текстовыми badges и коротким символом (не только цвет), staged/unstaged/untracked комбинации, rename `oldPath → path`, отдельные `path` и basename; корректно отображаются одинаковые basename, Unicode, пробелы и длинные пути.
- **DiffHeader/DiffViewer:** заголовок пути/rename, stats `+N/-N`, badges Binary/Mode changed/Deleted file, переключатель только доступных `DiffScopeDto` (`staged`/`unstaged`/`untracked`); Unified и Side-by-side строятся из одного `GitFileDiffDto` без повторного Git-запроса при смене режима. Поддержаны hunk headers, номера строк, context/addition/deletion, несколько hunks, `\ No newline at end of file`, rename, deleted files, binary notice, empty/mode-only notices; side-by-side выравнивает последовательные deletion/addition lines и сохраняет все строки.
- **Большие diff:** собственный windowed-рендер строк (фиксированная высота 24px, порог 200 строк, overscan 8, clamp при изменении размера) без добавления библиотеки виртуализации; строки не обрезаются и не теряются, доступны прокруткой; длинные строки не truncate-ятся. Синтаксическая подсветка не реализована: библиотека подсветки не утверждена/не установлена, поэтому текст выводится безопасными React-узлами (без `dangerouslySetInnerHTML`).
- **UI/темы/доступность:** все пользовательские строки вынесены в `en`/`ru` (включая error-code mapping); стили только через существующие CSS tokens/Modules (light/dark/system), глобальные focus-visible states, `aria-pressed` на переключателях, роли/лейблы для операций и пустых состояний, `@media (prefers-reduced-motion: reduce)` для spinner. Никакие новые UI-библиотеки/зависимости не добавлялись.

#### Тесты

- `ChangesPage.test.tsx` (10): загрузка репозитория, выбор файла, переключение scope/layout без повторного diff-запроса, empty/refresh, локализованные ошибки без утечки raw деталей, failed operation + retry, cancellation через IPC, terminal event recovery (`git_get_operation`), stale diff response при быстром переключении файлов, reload diff при Refresh, очистка старого репозитория/кэша, русская локализация UI.
- `ChangesFileList.test.tsx` (2): все статусы и комбинированные staged/unstaged badges, rename, выбор/`aria-pressed`, дублирующиеся basenames/Unicode/длинные пути.
- `DiffViewer.test.tsx` (9): unified, side-by-side выравнивание, multi-hunk/no-newline, binary/empty/mode-only, deleted file, длинные строки, windowed-рендер большого diff с прокруткой, DiffHeader scope/rename/stats, проверка CSS на использование только определённых design tokens, поддержку dark/system и reduced-motion.
- Регрессия: существующие Stage 3/4.5 тесты (services/events/`useGitOperation`/settings/providers) сохранены; в `AppProviders` добавлена проверка перехода в Changes. Итог: **16 test files / 61 tests passed**.

#### Проверки

- `npm run typecheck` — **passed**.
- `npm run lint` — **passed**.
- `npm run test` — **passed** (16 files, 61 tests).
- `npm run build` — **passed**.
- Rust-проверки в этом подэтапе не запускались: Rust-код и Cargo-зависимости не изменялись; последние зафиксированные Rust-проверки Stage 4.5 (198 unit + 18 integration) остаются актуальными для неизменённого backend.
- Полный Tauri/release production build и запуск production-приложения не выполнялись (Stage 6/поздние этапы).

#### Ограничения / открытые вопросы

- Repository Manager отсутствует: путь вводится вручную (зафиксированный Stage 4.0 UI-подход).
- Нет syntax highlighting и внешней virtualization-библиотеки: подсветка не добавлялась, большой diff рендерится простыми строками с windowed-окном; это осознанное ограничение без добавления зависимостей.
- UI только просматривает status/diff; file/hunk staging, unstage, discard, commit и прочие изменяющие Git операции относятся к последующим этапам и не реализованы.
- Stage 4.7 (Integration & Quality), Stage 5+ не начинались.

#### Следующий шаг

Stage 4.7 — Git Changes Frontend Performance Optimization (разрешённый frontend-only объём) — выполнено (см. следующий раздел).

### Stage 4.7 — Git Changes Frontend Performance Optimization — Completed (authorized frontend-only scope)

**Статус:** разрешённая frontend-only оптимизация Git Changes реализована и проверена. Изменялись только frontend-файлы и документация; Rust-код, IPC-контракты/DTO, Git-команды/флаги, SQLite/migrations, Database Actor, Single-Instance Guard и зависимости не изменялись. Остальной объём Stage 4.7 Integration & Quality/security и последующие этапы не начинались; Git write-операции (staging/unstage/commit/discard) отсутствуют.

#### Созданные/изменённые файлы

- Создан: `src/services/ipc/operationCancellation.ts` (`requestCancelOperation`, `cancelOperationSilently`).
- Изменены frontend: `src/hooks/useGitOperation.ts`, `src/features/changes/ChangesPage.tsx`, `src/features/changes/ChangesFileList.tsx`, `src/features/changes/ChangesFileItem.tsx`, `src/features/changes/Changes.module.css`, `src/types/ipc.ts` (`isTerminalOperationStatus`).
- Изменены тесты: `src/hooks/useGitOperation.test.tsx`, `src/features/changes/ChangesPage.test.tsx`, `src/features/changes/ChangesFileList.test.tsx`.
- Документация: `ARCHITECTURE.md`, `PROJECT_CONTEXT.md`, `PROGRESS.md`, `CHANGELOG.md` (и синхронные статусные пометки в `ROADMAP.md`, `AGENTS.md`, `README.md`).

#### Реализовано

- **Отмена устаревших операций:** эффекты запуска `startGitStatus`/`startGitFileDiff` в `ChangesPage` хранят полученный `operationId` и при cleanup (Refresh, смена репозитория, выбор другого файла, смена `DiffScope`, замена запроса, unmount) отменяют активную операцию через существующий `cancelGitOperation`. Терминальные состояния (`succeeded`/`failed`/`cancelled`) не отменяются. Если `operationId` приходит после unmount/замены запроса, операция тихо отменяется, а состояние UI не обновляется.
- **Безопасная семантика отмены:** `cancelOperationSilently` возвращает `true` только при `accepted === true`; `requestCancelOperation` классифицирует `accepted`, `not-accepted`, benign `OPERATION_ALREADY_FINISHED`/`OPERATION_NOT_FOUND` и ошибки IPC. Явный `cancel` в `useGitOperation` дедуплицирует параллельные/повторные вызовы, при `OPERATION_ALREADY_FINISHED` восстанавливает терминальный snapshot через `get_operation` (не выдавая отмену за успешную), при `OPERATION_NOT_FOUND` безопасно снимает состояние, а при гонке с terminal event не перезаписывает терминальный результат/loading. Silent-отмена не считает успехом `accepted=false` или ошибки.
- **React StrictMode:** старт status/diff откладывается на один microtask с локальной проверкой `active`/sequence; throw-away mount effect в StrictMode отменяется до отправки `git_start_status`/`git_start_file_diff`. Глобальные флаги отсутствуют; обычный повторный mount/Refresh запускает новую операцию.
- **Focus/Visibility recovery:** `useGitOperation` не вызывает `git_get_operation` для терминальных состояний; для `running`/`cancelling` выполняет recovery без переключения `isLoading`, без параллельных запросов (single-flight `inFlightRef`) и с сохранением generation/sequence защиты. Ошибки IPC завершают loading и показывают ошибку.
- **Порядок подписки и terminal events:** listener `git-operation-updated` регистрируется до первоначального `git_get_operation`; события, пришедшие во время subscribe/Get, применяются с sequence-проверкой. Если in-flight Get вернул snapshot со stale sequence, выполняется ограниченный reconciliation fetch (до 4 попыток, без polling). Terminal event во время initial Get или до завершения subscribe не теряется; stale event/response не перезаписывает новое состояние; unsubscribe выполняется при смене operationId/unmount.
- **Виртуализация `ChangesFileList`:** `ChangesFileList` и `ChangesFileItem` обёрнуты в `React.memo`; `basename`/badges вычисляются один раз на список в `useMemo`; `t` передаётся prop (элементы не подписываются на i18n-контекст); обработчики стабильны (`useCallback`). Рендерятся только видимые строки + overscan 6: offsets/размеры строк вычисляются с измерением через `ResizeObserver` (fallback-оценки 64/86 px), видимое окно находится бинарным поиском, строки позиционируются абсолютно внутри `ul` с общей высотой. Выбранный и focused элементы остаются смонтированными вне окна; поддержаны прокрутка к выбранному, сохранение focus при scroll/refresh, `aria-pressed`/`aria-setsize`/`aria-posinset`, порядок файлов, rename, Unicode, длинные пути и все статусы. Реализована клавиатурная навигация ArrowUp/Down/PageUp/PageDown/Home/End (перемещает focus; Enter/Space активирует кнопку). Компромисс доступности: элементы вне видимого окна доступны клавиатурно через эту навигацию, а не через последовательный Tab; выбранный/focused элементы всегда присутствуют в DOM.
- **Измерения DOM (jsdom):** для 100/1 000/5 000/10 000 файлов при fallback viewport 720 px и оценке строки 64 px смонтировано 18 `li` вверху/внизу и 24 в середине (проверено assert ≤25 и точными значениями в тестах); дополнительные выбранный/focused элементы добавляются в пределах лимита. Реальные браузерные метрики/профилирование React не выполнялись.

#### Тесты

- `useGitOperation.test.tsx` (18): subscribe-before-get, обновления событий, stale sequence/response reconciliation, terminal focus/visibility skip (succeeded/failed/cancelled), running recovery без параллельных запросов и loading-toggle, terminal event во время initial Get и до subscribe, повторная/параллельная отмена, гонка cancel/terminal, `OPERATION_ALREADY_FINISHED`, `OPERATION_NOT_FOUND`, IPC-ошибки без вечного loading, cleanup listener, silent cancel без false success.
- `ChangesPage.test.tsx` (20): существующие UI/race/refresh/error/локализация тесты + отмена status/diff на unmount, Refresh, смене репозитория/файла/scope, late operationId после unmount/замены запроса, отсутствие дубля `git_start_status` в StrictMode, обычный повторный mount создаёт новую операцию, stale результаты не меняют UI.
- `ChangesFileList.test.tsx` (12): 100/1 000/5 000/10 000 файлов, точные лимиты DOM, реальные scroll-позиции и порядок без потерь, выбор, прокрутка к выбранному, refresh/уменьшение/увеличение списка, rename/Unicode/длинные пути/все статусы, keyboard-навигация, focus при обновлении и прокрутке.
- Итог: **16 test files / 94 tests passed**.

#### Проверки

- `npm run typecheck` — **passed**.
- `npm run lint` — **passed**.
- `npm run test` — **passed** (16 files, 94 tests).
- `npm run build` — **passed**.
- Rust-проверки не запускались: Rust-код и Cargo/package-зависимости не изменялись; последние Stage 4.5 проверки (198 unit + 18 integration) остаются актуальными для неизменённого backend.
- Полный Tauri/release production build и запуск production-приложения не выполнялись; commit/push не выполнялись.

#### Ограничения

- Виртуализация использует оценки высот до `ResizeObserver`; в jsdom измерения высот недоступны, поэтому тесты проверяют fallback-оценки (реальные браузерные размеры/перфоманс требуют отдельного профилирования).
- Клавиатурная навигация по файлам вне видимого окна доступна через Arrow/Page/Home/End, не через Tab (ограничение windowed-списка); Enter/Space сохраняют активацию кнопки.
- Backend/Git-флаги/FSMonitor/untracked cache/IPC-контракты не менялись; известные backend-ограничения и дальнейшие оптимизации относятся к последующим разрешённым этапам.
- Остальной объём Stage 4.7 (Integration & Quality/security review) и Stage 4.8+/Stage 5 не начаты.

### Stage 4.7.1 — Tauri Event Integration Fix — Completed (authorized narrow fix)

**Статус:** устранены ошибки Tauri event names, обнаруженные при реальном `npm run tauri dev`; исследованы и обработаны ожидаемые cancellation-гонки и `GIT_REPOSITORY_INVALID`; backend `OperationRegistry`, Database Actor, Single-Instance Guard, Git commands/flags, SQLite/migrations и shutdown lifecycle не изменялись (кроме rename event constants/labels и добавления Rust tests).

#### Найденные причины

- **Tauri event names:** прежние имена событий с точками запрещены Tauri runtime (допустимы только alphanumeric, `-`, `/`, `:`, `_`); отсюда `only alphanumeric, '-', '/', ':', '_' permitted` и ошибки subscribe/emit. Канонические имена: `settings-updated`, `git-operation-updated`.
- **OPERATION_ALREADY_FINISHED / OPERATION_NOT_FOUND:** ожидаемые исходы гонок cancel/complete, повторного cancel после terminal/`cancelling`, очистки заменённых/unmount-операций и поздних `operationId`; не являются успешной отменой и не должны приводить к бесконечным повторам. Frontend теперь не отправляет cancel для известных terminal/`cancelling` состояний и синхронизирует refs через `useLayoutEffect`; benign cleanup-ошибки не показываются в UI; backend semantics сохранены.
- **GIT_REPOSITORY_INVALID (`repository root has no .git entry`):** backend корректно отклоняет существующую директорию без `.git` (например, подкаталог/нерепозиторий). Frontend передаёт trimmed nonempty path, не запускает запросы для пустого пути, отменяет/игнорирует устаревшие операции после смены репозитория и не показывает stale-ошибки. `RepositoryRoot` сохраняет canonicalization и проверку `.git`, принимает `.git` directory и `.git` file (worktree/submodule); добавлен реальный `git worktree add` integration test. Security-проверки не ослаблялись.

#### Изменённые/созданные файлы

- Rust: `src-tauri/src/commands/events.rs`, `commands/settings.rs`, `application/operations.rs`, `infrastructure/git/path.rs` (test), `src-tauri/tests/git_changes.rs` (worktree test).
- Frontend: `src/services/events/appEvents.ts`, `gitOperationEvents.ts`, `src/hooks/useAppEvents.ts`, `src/hooks/useGitOperation.ts`, `src/features/changes/ChangesPage.tsx`, `src/services/ipc/operationCancellation.ts`, `src/services/events/appEvents.test.tsx`, `gitOperationEvents.test.tsx`, `src/hooks/useGitOperation.test.tsx`, `src/features/changes/ChangesPage.test.tsx`, `src/app/AppProviders.test.tsx`.
- Документация: `ARCHITECTURE.md`, `PROJECT_CONTEXT.md`, `PROGRESS.md`, `CHANGELOG.md`, `ROADMAP.md`, `AGENTS.md`, `README.md`, `docs/ipc-contracts.md`, `docs/error-codes.md`, `docs/security.md`.

#### Проверки и тесты

- Frontend `npm run typecheck`, `npm run lint`, `npm run test` (16 files / 101 tests), `npm run build` — passed.
- Rust `cargo fmt --check`, `cargo check --all-targets --features test-support`, `cargo test --features test-support` (200 unit + 19 integration), `cargo clippy --all-targets --all-features -- -D warnings` — passed.
- Event tests: Tauri-совместимость имён, subscribe/emit/payload validation/unsubscribe, recovery через `settings_get`/`git_get_operation`, sequence/stale ordering.
- Cancellation/path tests: cancel/complete race, repeated cancel, terminal/cancelling skip, `OPERATION_ALREADY_FINISHED`, `OPERATION_NOT_FOUND`, Refresh/repo switch/unmount, late request, blank/invalid/rapid repo path.
- Полный Tauri/release production build и запуск production-приложения не выполнялись; commit/push не выполнялись.

### Stage 4.7.2 — Independent Scrolling for Changes Panels — Completed

**Статус:** layout Changes переведён на фиксированную доступную высоту с двумя независимыми scroll-контейнерами (список файлов и Diff Viewer); общий вертикальный скролл страницы/панелей убран. Изменялись только frontend CSS/tests и документация; Rust/Cargo/IPC/events/SQLite/Git commands не изменялись.

#### Причина общего скролла

- `AppShell` `.content` использовал `overflow:auto`, а `.changesPage` — `min-height:100%` без ограничения высоты; `.workspace` не имел `height:100%`/`overflow:hidden`; `.diffPanel` имел `min-height:320px`, `.diffViewport` — `max-height:min(68vh,720px)`; из-за этого страница/родительский контейнер могли прокручиваться целиком, а не только панели.

#### Реализовано

- `AppShell`: для `activeSection === 'changes'` main получает класс `contentChanges` (`display:flex; flex-direction:column; overflow:hidden; min-height:0; min-width:0`), обычный `.content` для остальных разделов сохраняет `overflow:auto`; `.workspace` AppShell — `height:100%; min-height:0; overflow:hidden`.
- `.changesPage` — `flex:1 1 0; height:100%; min-height:0; min-width:0; overflow:hidden`; `.toolbar`, `.panelHeader`, `.diffHeader`, `.sideColumnLabels` — `flex:0 0 auto`; `.contentArea`, `.workspace`, `.fileListPanel`, `.diffPanel`, `.diffViewer`, `.diffBody` — flex/grid с `min-height:0`; `.workspace` — `grid-template-rows:minmax(0,1fr); height:100%; overflow:hidden`; удалены `min-height:320px`, `max-height:min(68vh,720px)`, media-фиксированные `max-height:260px`/`min-height:360px`.
- Левая панель: `.fileListViewport` — `flex:1 1 0; min-height:0; overflow-y:auto; overflow-x:hidden; overscroll-behavior:contain`; заголовок и счётчик вне scroll-контейнера. Виртуализация/`ResizeObserver`/overscan/scroll-to-selected/keyboard/focus/ARIA сохранены.
- Правая панель: `.diffBody` — `flex:1 1 0; min-height:0; overflow:auto`; `.diffViewer` — `flex:1 1 0; min-height:0; overflow:hidden`; `.diffViewport` — `flex:1 1 0; min-height:0; overflow:auto` (горизонтальный скролл длинных строк внутри diff); заголовок выбранного файла/scope переключатель и column labels закреплены.
- На `<900px`: workspace — `grid-template-columns:minmax(0,1fr); grid-template-rows:minmax(0,0.4fr) minmax(0,0.6fr)`.

#### Файлы

- Изменены: `src/app/AppShell.tsx`, `src/app/AppShell.module.css`, `src/features/changes/Changes.module.css`, `src/features/changes/ChangesPage.test.tsx`, `src/features/changes/DiffViewer.test.tsx`, `src/app/AppProviders.test.tsx`.
- Документация: `ARCHITECTURE.md`, `PROJECT_CONTEXT.md`, `PROGRESS.md`, `CHANGELOG.md`, `ROADMAP.md`, `AGENTS.md`, `README.md`.

#### Тесты и проверки

- Добавлены тесты: статическая проверка layout CSS (`contentChanges`, `changesPage`, `contentArea`, `workspace`, panels, fixed headers, scroll viewports, отсутствие max-height/min-height хак); runtime jsdom — независимые `scrollTop` списка и Diff Viewer, выбор файла вне видимой области, empty/loading/error layout wrappers, resize, сохранение виртуализации (500/1000 files, 300-line diff) и bounded DOM; AppProviders проверяет `contentChanges` на main.
- Frontend: `npm run typecheck`, `npm run lint`, `npm run test` (16 files / 105 tests), `npm run build` — passed.
- Rust-код не изменялся; последние Rust-проверки Stage 4.7.1 (200 unit + 19 integration, fmt/check/clippy) остаются актуальными.
- Реальная проверка в Tauri WebView не выполнялась; jsdom проверяет DOM/CSS-структуру и scrollTop-независимость, но не реальную геометрию/инерцию прокрутки WebView — требуется runtime verification.

### Stage 4.8 — Integration, Quality & Security Hardening — Completed

**Статус:** Stage 4.8 выполнен в разрешённом scope: исправлены подтверждённые P1/P2 дефекты, выполнена реальная проверка Tauri/WebView runtime, синхронизирована документация. Защищённые компоненты (Database Actor, SQLite schema/migrations, WAL, Single-Instance Guard/`Local\ezgitgui_single_instance`, DB/operation shutdown lifecycle, утверждённые Git flags, `OperationRegistry` state machine/admission control) не изменялись; новые зависимости, commit/push и Stage 5 не выполнялись.

#### T1 — Security: diagnostics sanitizers

- Синхронно переписаны `src-tauri/src/application/diagnostics.rs` и `src/services/ipc/diagnosticsService.ts` на линейный сканер без сложных regex: заголовки `Authorization`/`Proxy-Authorization` (Bearer/Basic/любое значение), `Cookie`/`Set-Cookie` (включая несколько cookies) в `:` и `=` формах, case-insensitive; значение заголовка до конца строки редактируется. Чувствительные key assignments (`token`, `password`, `passwd`, `secret`, `api_key`, `apikey`, `authorization`, `cookie`, `credential`) с `:`/`=` и пробелами вокруг разделителя; значение (обычное/quoted) редактируется. GitHub prefixes `ghp_`/`github_pat_`/`gho_`/`ghu_`/`ghs_`/`ghr_` редактируются целым токеном. Абсолютные пути Windows drive/UNC/POSIX: quoted/bracketed пути с пробелами редактируются целиком как единица; неэкранированный абсолютный путь редактируется до конца строки, чтобы исключить утечку остатка пути.
- Ограничения явно документированы в `docs/security.md`: sanitizer — эвристическая политика для свободного текста, не гарантирует распознавание любых секретов; секреты запрещено передавать в diagnostics; сообщения никогда не логируются до sanitization. Stack-trace строки и лимиты 4096 raw / 1024 sanitized сохранены.
- Добавлены Rust unit tests (Authorization Bearer/Basic/equals/case, Cookie/Set-Cookie с несколькими cookies, чувствительные ключи с `:`/`=`/пробелами, GitHub prefixes, mixed text/несколько секретов, Windows quoted/bracketed/unquoted пути с пробелами, UNC, safe-text negative) и frontend tests в `ipcServices.test.ts`; существующие security tests сохранены.

#### T2 — Operation lifecycle cleanup ordering

- Причина: `useLayoutEffect` обновлял `statusOperationStateRef`/`diffOperationStateRef` по признаку соответствия текущему запросу до passive cleanup предыдущего effect; при Refresh/смене файла/scope/репозитория ref обнулялся и cleanup отправлял лишний `git_cancel_operation` для уже terminal-операции (`OPERATION_ALREADY_FINISHED`).
- Решение: `ChangesPage` отслеживает состояние операций в `Map<OperationIdDto, OperationStatusDto>` отдельно для status и diff; layout effect записывает состояние наблюдаемой операции по `operationId`, cleanup читает состояние конкретного `operationId`, удаляет запись и вызывает `shouldRequestCancellation`. `OperationRegistry`/backend cancellation semantics, `cancelOperationSilently`, `shouldRequestCancellation`, late operationId, StrictMode microtask, sequence/generation и stale-result guards сохранены.
- Добавлены регрессионные тесты `ChangesPage.test.tsx`: terminal status + Refresh; terminal diff + Refresh/смена scope/смена файла; terminal status/diff + смена repository path; terminal + повторная смена generation — cancel не вызывается. Существующие running-cancel/Refresh/файл/scope/репозиторий/unmount/late-operationId/StrictMode тесты сохранены.

#### T4 — Quality hardening (подтверждённые findings)

- **Diff panel a11y:** при отсутствии выбранного файла `aria-label` использует новый i18n ключ `changes.diff.panelLabel` (`Diff viewer` / `Просмотр diff`), а не пустой путь; тест на region label добавлен.
- **DiffViewer semantics:** строки/ячейки помещены в корректный `role="table"` (в virtual window — `role="rowgroup"`), стили и keyboard navigation не менялись; тесты проверяют table/row/cell для unified/side-by-side/windowed.
- **ChangesFileList heights cleanup:** добавлен effect, удаляющий измерения путей, исчезнувших из списка, без сброса scroll position и без re-render при отсутствии удалённых путей; добавлены тесты на pruning/повторное появление и сохранение scroll.
- **GitRunner timeout:** `Instant::now()` перенесён до `command.spawn()` и создания reader threads; deadline проверяется в первом цикле после появления child. Блокирующий OS spawn не может быть прерван таймаутом — это явно задокументировано в коде, `docs/security.md` и `ARCHITECTURE.md`; cleanup kill+wait+join (1s) сохранён.
- **Benign cancellation logging:** `OPERATION_ALREADY_FINISHED`/`OPERATION_NOT_FOUND` классифицируются helper-ом в `errors/codes.rs`, `to_app_error` логирует `OperationNotFound`/`OperationAlreadyFinished`/`Cancelled` на debug, `log_command_result` — benign race outcomes на debug, `GitRunner` — `Cancelled` на debug; остальные ошибки и cleanup failures остаются error/warn. Добавлен unit test классификации; реальный dev-лог подтвердил отсутствие WARN/ERROR при отмене после исправления.
- **RepositoryRoot `.git` marker:** поведение `exists()` сохранено (`.git` directory и `.git` file worktree/submodule поддержаны), добавлен документирующий комментарий и threat-model запись в `docs/security.md`/`ARCHITECTURE.md`: тип/symlink/reparse `.git` не классифицируется, содержимое `.git` не читается, canonical containment/no-follow проверки untracked не ослаблены.
- **OperationRegistry performance notes:** без рефакторинга protected Registry; в dev runtime логах измерены длительности IPC команд: `git_start_status` (14 вызовов: avg 2.29 ms, max 12 ms), `git_start_file_diff` (8: avg 1.5 ms, max 5 ms), `git_get_operation` (41: avg 0.61 ms, max 9 ms), `git_cancel_operation` (2: max 0 ms); status 10 000 файлов выполнялся ~137–257 ms, end-to-end загрузка 10 000 файлов в dev WebView ~677 ms. Это ориентировочные dev-измерения, не production benchmark; отдельная latency публикации события под mutex не измерялась, clone/DTO/sync-handler/emit-under-mutex остаются задокументированными P2 limitations.

#### T3 — Real Tauri/WebView runtime verification

- Запуск: реальный `npm run tauri dev` (Tauri/Rust dev build + Vite + WebView2), `LOCALAPPDATA` процесса изолирован во временном каталоге `...\Temp\opencode\stage48-runtime\localappdata` (первый запуск создал новую БД в изолированном каталоге; пользовательский `%LOCALAPPDATA%\EasyGit` не изменялся). Взаимодействие с реальным WebView2 выполнялось через Chrome DevTools Protocol (`Runtime.evaluate`, `Input.dispatchMouseEvent` для настоящих wheel-событий, `Browser.setWindowBounds`); Playwright/tauri-driver и новые зависимости не добавлялись. Временные Git-репозитории (обычный, worktree, 100/1 000/10 000 файлов, пустой) созданы в изолированном временном каталоге; после проверки собственные временные ресурсы удалены.
- **Settings events:** `settings_update` через реальный IPC сохранил настройки и эмитировал `settings-updated` (payload `SettingsDto`), WebView получил событие, frontend инвалидировал/обновил settings query и UI переключился на русский/light; после `Page.reload` приложение восстановило сохранённые настройки через `settings_get`. Ошибка emit не отменяет save — подтверждено Rust unit test; в реальном WebView ошибку emit не инжектировали.
- **Git operation events:** `git-operation-updated` приходил в WebView для status/diff операций (`running → succeeded`, `sequence` монотонен, payload без `status`/`fileDiff`); реальная отмена через Cancel button дала `running → cancelling → cancelled`, UI показал локализованную `GIT_CANCELLED`; повторный `git_cancel_operation` вернул benign `OPERATION_ALREADY_FINISHED`. При terminal diff смене файла, Refresh и смене repository path события `cancelling`/`cancelled` для terminal-операций отсутствовали; старый выбор очищен при смене репозитория; события не содержали result/diff. Recovery результата через `git_get_operation` подтверждена отображением данных после terminal event; принудительный пропуск события в реальном WebView не инжектировался (unit tests покрывают missed/reordered events).
- **Layout/scroll/resize:** реальный WebView (1360×844 inner, dpr 1.25) — документ/`body`/`main` без общего overflow (`scrollWidth == clientWidth`, `scrollHeight == clientHeight`); ChangesPage/contentArea/workspace `overflow:hidden`; file list и diff viewport имеют собственные `overflow-y:auto`/`overflow:auto`, headers фиксированы (top delta 0 при прокрутке). Для diff 401 строка/широкой строки: `scrollHeight=9624 > clientHeight=501`, `scrollWidth=16160 > clientWidth=699`, при этом ширина документа осталась 1360 и окно не прокручивалось; горизонтальный wheel прокрутил только diff (`scrollLeft=300`). Реальные wheel-события прокручивали diff (`500 → 800`) и отдельно file list (`0 → 400`) без прокрутки страницы; keyboard ArrowDown/scroll-to-selected/focus preservation работают (focused node остаётся смонтирован и в фокусе). Resize окна до 1080×700 и восстановление: layout остаётся без overflow, панели/headers сохраняют геометрию и независимую прокрутку.
- **Состояния и объёмы:** worktree с `.git` file marker загрузил `src/lib.rs` и `worktree note.txt`, diff содержит `worktree line`; empty repo показал `No changes`; несуществующий repo показал локализованную ошибку `The repository could not be found.` с кодом `GIT_REPOSITORY_NOT_FOUND` без утечки raw path; loading state (`Loading changes…`/`Loading repository changes…`) наблюдался. Репозитории 100/1 000/10 000 файлов: загрузка ~272/276/677 ms (dev WebView), смонтировано 15 `li` вверху/внизу и ≤23–24 при прокрутке (bounded virtualization), последний файл доступен прокруткой; список не вызывал горизонтального/страничного overflow.
- **Найденный runtime-дефект:** в первом runtime-прогоне отмена писала `WARN git process failed ... error=git operation was cancelled`; исправлено (debug-классификация `Cancelled`), после пересборки dev watcher и повторной реальной отмены в логе только `DEBUG ... git process cancelled` и debug benign outcomes, WARN/ERROR отсутствуют. Других новых runtime-дефектов Stage 4.8 не обнаружено.
- **Ограничения runtime:** проверялся dev build (`npm run tauri dev`), не production/release bundle; `<900px` CSS-ветка не наблюдалась при resize из-за `minWidth=1080` текущего окна (статическая CSS-проверка сохранена); ручное визуальное взаимодействие человеком не выполнялось — использован реальный WebView2 через CDP.

#### Изменённые/созданные файлы Stage 4.8

- Rust: `src-tauri/src/application/diagnostics.rs`, `src-tauri/src/application/git_ports.rs`, `src-tauri/src/commands/mod.rs`, `src-tauri/src/errors/codes.rs`, `src-tauri/src/errors/diagnostic.rs`, `src-tauri/src/infrastructure/git/runner.rs`, `src-tauri/src/infrastructure/git/path.rs` (только комментарий/threat model).
- Frontend: `src/services/ipc/diagnosticsService.ts`, `src/features/changes/ChangesPage.tsx`, `src/features/changes/ChangesFileList.tsx`, `src/features/changes/DiffViewer.tsx`, `src/i18n/en.ts`, `src/i18n/ru.ts`.
- Тесты: `src/services/ipc/ipcServices.test.ts`, `src/features/changes/ChangesPage.test.tsx`, `src/features/changes/ChangesFileList.test.tsx`, `src/features/changes/DiffViewer.test.tsx`, Rust unit tests в `application/diagnostics.rs` и `errors/codes.rs`.
- Документация: `ARCHITECTURE.md`, `ROADMAP.md`, `PROJECT_CONTEXT.md`, `README.md`, `AGENTS.md`, `docs/ipc-contracts.md`, `docs/security.md`, `PROGRESS.md`, `CHANGELOG.md`.
- Не изменялись: Database Actor/SQLite schema/migrations/WAL, Single-Instance Guard и production mutex name, DB/operation shutdown lifecycle, утверждённые Git flags/path validation, `OperationRegistry` state machine/admission control, Cargo/package dependencies. Временные runtime-данные и тестовые репозитории создавались только в изолированном temp-каталоге.

#### Проверки Stage 4.8 (фактические результаты)

- `cargo fmt --check` — **passed**.
- `cargo check --all-targets --features test-support` — **passed**.
- `cargo test --features test-support` — **passed**: 207 unit + 19 integration (10 `git_changes` + 2 `git_infrastructure` + 2 `git_operations` + 5 `single_instance`) + 0 doc-tests.
- `cargo clippy --all-targets --all-features -- -D warnings` — **passed**.
- `npm run typecheck` — **passed**.
- `npm run lint` — **passed**.
- `npm run test` — **passed**: 16 files / 119 tests.
- `npm run build` — **passed** (Vite production frontend bundle `dist/`).
- `npm run tauri dev` — **выполнен** реальный dev-запуск и остановка после проверки; production/release Tauri bundle не собирался.
- Commit/push не выполнялись; `main` без коммитов; все файлы untracked (как и до Stage 4.8).

#### Оставшиеся ограничения / P2

- Sanitizer остаётся эвристическим для произвольного free-form текста; неизвестные/многострочные/нетипичные форматы секретов не гарантируются — секреты нельзя передавать в diagnostics.
- `RepositoryRoot` не классифицирует тип/symlink/reparse `.git` marker (документированная граница threat model).
- Performance findings OperationRegistry (snapshot clone под mutex, DTO copies, sync get/cancel handlers, event emit под mutex) не перепроектировались; dev-замеры низколатентные, production-профилирование отсутствует.
- `<900px` CSS-ветка layout не проверена в реальном окне из-за `minWidth=1080`; jsdom-проверки не заменяют реальную геометрию WebView.
- Полный Tauri production/release build, запуск release-приложения и E2E Playwright/tauri-driver (с отдельным разрешением) не выполнялись; Git write-операции и Stage 5+ не начаты.

### Stage 4.10 — Production Blockers Remediation (F-01–F-06) — Completed within allowed scope

**Статус:** устранены F-01, F-02, F-03, F-04 и F-06; F-05 выполнен в разрешённом объёме (release profile, документация, реальная release-сборка и runtime smoke). Защищённые инварианты сохранены: S1 (`database::open` до Tauri Builder, exit code `1`), Database Actor admission/shutdown/quarantine protocol, WAL/`synchronous=FULL`/`foreign_keys=ON`/`busy_timeout=5000`/`wal_autocheckpoint=1000`, неизменная SQLite schema, типизированные Git args/flags/env, `GIT_OPTIONAL_LOCKS=0`/`GIT_TERMINAL_PROMPT=0`/`GIT_PAGER=cat`, timeout/cancellation/cleanup, read-only Changes semantics, Single-Instance Guard. Новые зависимости, Windows features, package manager/app identifier/app data path/DB name/license/signing/updater/WebView2 policy не менялись.

#### F-01 — Recovery fail-closed

- `infrastructure/database/startup.rs` проверяет `recovery.json`, `recovery.json.tmp`, `data.failed-*`, `data.restore-*`, `data.corrupt-*` до любого открытия БД; при наличии/ошибке проверки startup блокируется с `DB_RECOVERY_REQUIRED`, БД и артефакты не изменяются.
- `NotFound` отделён от остальных ошибок metadata/read_dir/access; ошибки доступа fail-closed. Recovery markers проверяются через `symlink_metadata` без следования (broken symlink/reparse detected). Layout paths (`EasyGit` root, `data`, `backups`, `easygit.db`) также проверяются без следования; symlink/reparse/non-regular/non-directory layout отклоняются с `DB_UNSUPPORTED_LAYOUT`.
- Missing data при наличии recovery/unknown/backup evidence блокируется с `DB_FIRST_RUN_BLOCKED`; recovery UI/процедуры и first-run marker/state machine не реализовывались (Open).

#### F-02 — Zero-byte DB and fresh migration gate

- `Database::open`/`prepare_connection` принимают `StartupMode`; fresh migration разрешена только для `StartupMode::FirstLaunch` (подтверждённого startup inspection). `FirstLaunch` отказывается открывать уже существующий файл БД.
- Существующий zero-byte `easygit.db` блокируется до `Connection::open` с `DB_UNSUPPORTED_LAYOUT` и сохраняется byte-for-byte вместе с WAL/SHM. Существующая ненулевая неинициализированная/пустая БД (`MigrationStateCorrupt`), повреждённая и too-new БД (`SchemaTooNew`) отклоняются без изменения данных; fresh-миграция не выполняется.
- Валидная старая Existing-схема проверяется `validate_existing_database` и pre-configuration `integrity_check`, затем проходит backup и миграцию; canonical DB/WAL/SHM/backup не удаляются и не восстанавливаются.

#### F-03 — Early startup diagnostics

- `logging/early.rs` пишет `error_code=... primary=... cleanup[...]` в Windows debugger (`OutputDebugStringW`) и sanitized persistent bootstrap log `%LOCALAPPDATA%\EasyGit\logs\startup-error.log` (fallback `%TEMP%\EasyGit\startup-error.log`, symlink/bootstrap path reject).
- `app/lifecycle.rs` сообщает ранние ошибки AppPaths, runtime dirs, logging init, DB startup, Tauri build и cleanup; `logging::init` возвращает `LoggingInit { guard, file_sink_error }` (ошибки создания каталога и `try_init` больше не скрываются `.ok()`/eprintln-only).
- Primary и cleanup ошибки разделены и sanitized; `cleanup.connection_close/worker_join/worker_panic/other` и `DbError::BackupFailed.cleanup_failures` сохраняются раздельно. Native Windows error dialog не добавлен, т.к. `MessageBoxW` потребовал бы нового `windows-sys` feature/разрешения; ограничение документировано в `docs/release.md`.

#### F-04 — Backup temp ownership and cleanup visibility

- `migrations.rs` резервирует temp эксклюзивно через `OpenOptions::create_new(true)` с retry на `AlreadyExists` и уникальными именами `easygit.db.bak-v{from}-{stamp}[-attempt].tmp`; existing final `easygit.db.bak-*` и foreign temp не перезаписываются.
- Проверяются metadata reserved temp, version и integrity backup; cleanup удаляет только temp текущей попытки; ошибки cleanup возвращаются отдельно в `DbError::BackupFailed { message, cleanup_failures }` (не теряются и не смешиваются с primary). Stale temp и verified backup сохраняются; `let _ = remove_file` отсутствует.
- Исправлен cleanup helper так, чтобы `NotFound` считалось успехом, а прочие ошибки возвращались как cleanup diagnostics.

#### F-06 — Git executable discovery

- Добавлен `infrastructure/git/git_executable.rs`: детерминированный resolver `well-known Windows Git locations (ProgramFiles, ProgramFiles(x86), LOCALAPPDATA\Programs → Git\cmd, Git\bin) → только абсолютные PATH entries`; пустые/относительные entries, directories, `.cmd`/`.bat` отклоняются; поддерживаются spaces/Unicode/quoted PATH; выбирается первый валидный regular file.
- `GitCommand::prepare(&GitExecutable)` и `GitRunner::run` передают resolved absolute executable в `Command::new`; flags, controlled env, timeout/cancellation/cleanup сохранены. При отсутствии Git возвращается typed `ExecutableNotFound` → `GIT_EXECUTABLE_NOT_FOUND` без раскрытия путей/PATH; shell/where.exe/PowerShell/cmd/registry/disk scan не используются, new UI/DB setting не добавлялся.

#### F-05 — Production/release process

- В `[profile.release]` явно закреплён `panic = "unwind"` (worker/observer panic containment); `acquire_named` gated `#[cfg(feature = "test-support")]`, чтобы release build не содержал dead-code warning.
- Создан `docs/release.md`: Open-решения (package manager, identifier/data path/DB name/license/min versions/signing/updater/WebView2/toolchain pinning) явно не выбирались; документированы prerequisites, команды сборки/проверок, артефакты, runtime/startup/backup/Git behavior и ограничения.
- Выполнена реальная `npm run tauri build`; получены release executable и MSI/NSIS bundles (см. проверки ниже). Clean Windows 10/11 VM/installer/signing/updater/WebView2 offline provisioning не проверялись и остаются `NOT VERIFIED`.

#### Изменённые/созданные файлы Stage 4.10

- Rust: `src-tauri/src/infrastructure/database/{startup.rs,actor.rs,migrations.rs,error.rs,mod.rs}`, `src-tauri/src/errors/app_error.rs`, `src-tauri/src/application/diagnostics.rs`, `src-tauri/src/logging/{mod.rs,early.rs}`, `src-tauri/src/app/lifecycle.rs`, `src-tauri/src/infrastructure/git/{git_executable.rs,git_command.rs,runner.rs,mod.rs}`, `src-tauri/src/single_instance.rs` (только test-support cfg для `acquire_named`), `src-tauri/Cargo.toml` (`panic = "unwind"`).
- Документация: `docs/release.md`, `docs/security.md`, `docs/error-codes.md`, `ARCHITECTURE.md`, `PROJECT_CONTEXT.md`, `AGENTS.md`, `ROADMAP.md`, `README.md`, `PROGRESS.md`, `CHANGELOG.md`.

#### Проверки Stage 4.10 (фактические результаты)

- `cargo fmt --check` — **passed**.
- `cargo test --features test-support` — **passed**: **240 unit + 19 integration** (10 `git_changes` + 2 `git_infrastructure` + 2 `git_operations` + 5 `single_instance`) + 0 doc-tests.
- `cargo clippy --all-targets --all-features -- -D warnings` — **passed**.
- `cargo clippy --all-targets -- -D warnings` (default features) — **passed**.
- `npm run typecheck` — **passed**.
- `npm run lint` — **passed**.
- `npm run test` — **passed**: 16 files / 119 tests.
- `npm run build` — **passed** (Vite production frontend bundle `dist/`, также выполняется как `beforeBuildCommand` в `npm run tauri build`).
- `npm run tauri build` — **passed**; release executable `src-tauri/target/release/easygit.exe`, MSI `src-tauri/target/release/bundle/msi/EasyGit_0.1.0_x64_en-US.msi`, NSIS `src-tauri/target/release/bundle/nsis/EasyGit_0.1.0_x64-setup.exe` (первая сборка dependencies ~13m, затем инкрементальная пересборка после final code edits). Tauri warning о `.app` identifier — известное Open-решение, identifier не менялся.
- Release runtime smoke (isolated `LOCALAPPDATA`, release `easygit.exe`) — **passed**:
  - first launch: process remains running, created `EasyGit\data\easygit.db` (4096 bytes) + WAL/SHM, `logs\easygit.log.2026-12-23`, exit code `0` after graceful window close;
  - `recovery.json` present: exit code `1`, `data` not created, marker preserved byte-for-byte, `logs\startup-error.log` created with `error_code=DB_STARTUP_FAILED` and recovery message, no absolute path/secret leak;
  - existing zero-byte `easygit.db` with WAL/SHM sentinels: exit code `1`, DB stayed 0 bytes, WAL/SHM preserved, only original entries in `data`, `logs\startup-error.log` created with empty-database message and no absolute path leak.
  - Temporary isolated runtime directory removed after verification; user `%LOCALAPPDATA%\EasyGit` was not touched.
- Release artifacts: `src-tauri/target/release/easygit.exe` (13,270,528 bytes), `bundle/msi/EasyGit_0.1.0_x64_en-US.msi` (4,878,336 bytes), `bundle/nsis/EasyGit_0.1.0_x64-setup.exe` (3,399,729 bytes). Tauri emitted only a non-blocking warning about the existing Open `com.easygit.app` identifier; Rust release build produced no warnings after gating test-only `acquire_named`.
- Не проверялось / `NOT VERIFIED`: установка MSI/NSIS на чистую Windows 10/11 VM, signing/Authenticode, updater, WebView2 offline provisioning, native error dialog, E2E Playwright/tauri-driver, реальное поведение при нехватке прав/повреждённом диске за пределами unit tests.

### Stage 5.1 — Write Infrastructure + Hardening H1–H5 — Completed (infrastructure only)

**Статус:** реализован только инфраструктурный фундамент Stage 5 (+ Hardening H1–H5 по утверждённому Hardening Design Addendum); Stage 5.2, пользовательские Git write/remote команды и recovery UI не начинались. `RecoveryService::begin_durable_launch` и `DurableLauncher` пока не подключены к production IPC/write/remote командам (их admission/launch protocol проверяется тестами). Существующие read-only Git команды, Database Actor shutdown protocol, Single-Instance Guard, startup-lock/exit code 1 и `synchronous=FULL`/WAL сохранены.

#### Реализовано

- **Зависимости:** прямая `getrandom = "0.3"`; `windows-sys 0.61.2` features: `Win32_System_JobObjects`, `Win32_System_Pipes`, `Win32_System_RemoteDesktop` (последняя для `ProcessIdToSessionId`); новых crate сверх `getrandom` нет.
- **CSPRNG:** `application/csp_rng.rs` — 256-bit random hex, `ConfirmationToken` (constant-time, redacted Debug), `generate_job_name()`; ошибка CSPRNG fail-closed.
- **Recovery Journal (migrations v2 + v3):** `0002_recovery_journal.sql` не редактировался в рамках hardening-pass; добавлена additive `0003_recovery_verification.sql` (v1/v2 checksums не менялись в этом pass; независимая проверка неизменности через git history ограничена, поскольку baseline Stage 5.1 не закоммичен): `process_state`, `process_confirmed_at`, `process_confirmation_json`, `session_id`, `resume_authorized_at`, `recovery_state`, `recovery_classification`, SQL triggers на допустимые phase transitions, immutable resolved/outcome/confirmation/identity, запрет удаления записей, запрет blocking diagnostics/Unknown в resolved, запрет resolve без подтверждения/evidence, ack не меняет phase/recovery state. Legacy v2 resolved rows конвертируются в `outcome_recorded` + `process_state=unknown` + `recovery_state=blocked` с требованием `legacy_v2_resolution_without_v3_evidence`; legacy metadata (`legacy_resolved_at`, `legacy_recovery_classification`) сохраняется внутри `recovery_requirements_json`, но отдельные typed-поля истории в текущем `RecoveryJournalEntry` не предоставляются. Backup/migration flow сохранён.
- **Database Actor commands:** `prepare_recovery_entry`, `mark_process_assigned` (обязательные PID/creation/session), `mark_resume_authorized`, `record_terminal_outcome` (terminal outcome, prepared без подтверждения → process unknown), `confirm_process_state`, `block_recovery_entry`, `verify_and_resolve_recovery_entry` (атомарная transaction с проверкой identity/evidence/classification), `acknowledge_recovery_entry`, `load_unresolved_recovery_entries`; старый unrestricted `resolve` удалён; только существующий Database Actor/соединение. Текущие recovery-транзакции используют `TransactionBehavior::Immediate` как факт реализации; это не меняет Open-статус `TransactionBehavior` как архитектурной политики.
- **Domain/Application recovery contracts:** независимые `OperationOutcome`, `ProcessState`, `RecoveryPhase`, `RecoveryState`, `AcknowledgementState`, `RepositoryAdmissionState` (`Open/BlockedByUnconfirmed/Recovering/Starting/UncertainAdmission/Closing`), `ProcessConfirmation` (private fields; `from_trusted_observation` — validated `pub(crate)` constructor; текущие production call sites — `JobProcess::confirm_and_terminate`/`recover_named_job`; существуют test-only constructors; доверие обеспечивается границей crate/module, проверками и валидацией Database Actor, это не cryptographic attestation и не абсолютная compile-time sealed producer guarantee; DB validation, blocking diagnostics), `CleanupDiagnostic` с централизованной blocking-классификацией, `LocalRecoveryVerification`, `RemoteRecoveryVerification`, `RecoveryRequirement`, `RecoveryResolution`, `RecoveryClassification`, `RecoveryService` (совместимый `RecoveryCoordinator` — только alias).
- **H1 Process hardening:** `application/git_process.rs` — `GitExecutable` (absolute regular non-symlink `.exe`, rejects `.cmd`/`.bat`/dirs/missing), `GitProcessSpec` (private fields; validated `Vec<OsString>` args с NUL rejection; typed `GitExecutionProfile`; stdin limit; controlled environment allowlist built internally), `GitExecutionProfile` 10s/60s/120s; `ProcessLaunchConfig` удалён. Read-only `GitCommand` сохраняет собственный typed command builder. `JobProcess`/`WindowsJobProcessLauncher`/`job_process` module privatized; `DurableLauncher` — intended application boundary для будущих production Git operations, `launch_prepared` имеет `pub(crate)` visibility; фактически production launch/admission call sites пока отсутствуют (только тесты); оба пути используют централизованные `SAFE_PARENT_ENV_KEYS`/`REQUIRED_GIT_ENV` и `env_clear`/explicit env block.
- **H2 Process confirmation hardening:** `ProcessConfirmation` fields state/job_name/PID/creation/session/ActiveProcesses/method/observed_at/cleanup diagnostics; DB validates job_name/PID/creation/session/ActiveProcesses==0/no blocking diagnostics/immutability/no replacement. Reader result wait ограничен через `recv_timeout`; последующий `JoinHandle::join()` после получения результата не имеет собственного timeout; `stdin_writer.join()` также не ограничен отдельным timeout; cleanup diagnostics сохраняются при раннем cleanup. `recover_named_job` is bounded, checks PID creation/session even when Job NotFound/PID reused/session mismatch/process alive (ветка `SessionMismatch` реализована), refuses `TerminateProcess` outside Job (only `TerminateJobObject`), and startup inspection passes allow-termination=false so orphan jobs are never killed automatically; current startup policy — bounded inspection, confirmation only при наличии достаточных доказательств, иначе блокировка; `ProcessIdToSessionId` checks session.
- **H3/H4 Durable launch/recovery hardening:** prepare/launch split; `DurableLauncher::launch_prepared` имеет `pub(crate)` visibility и не защищён private visibility; `RecoveryService::begin_durable_launch` — intended admission path, который резервирует admission под mutex, ждёт DB prepare ACK и затем вызывает `launch_prepared`; production IPC/write/remote команды к нему на момент Stage 5.1 ещё не были подключены (исторический статус; актуальный Stage 5.2 — ниже), runtime не принуждает к вызову `begin_durable_launch` перед каждым производственным запуском. Lost ACK/timeout → `UncertainAdmission` fail-closed; stale reservation/closing protection; no mutex held across DB await; `DurableJob::complete` requires terminal outcome, actual confirmed process termination, matching trusted `ProcessConfirmation`, terminal classification, required local/remote evidence, and atomic DB verify/resolve; launch failure never resolves; journal errors preserve durable unresolved state/block; local terminal state is not durable resolution.
- **H5 Startup/recovery service:** startup order Guard (lib.rs) → DB open → journal load fail-closed → blocks restored in `RecoveryService` → bounded local inspection (≤16 entries, 500ms/entry, 2s total) → persist trusted confirmations only → reload → Tauri UI; no GCM/network/browser/replay; no automatic orphan Job kill; shutdown calls `begin_closing()` before operations/DB shutdown; Stage 5.2 queue/fairness not implemented. `RecoveryService` projection синхронизируется с journal при startup/refresh/после операций; `begin_durable_launch` и admission API не подключены к IPC.
- **Windows Job Object launcher:** unique named Job (`EasyGitJob-` + 256-bit), `KILL_ON_JOB_CLOSE`, breakaway запрещён, handle inheritance ограничен pipe handles через `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`, suspended creation, atomic `PROC_THREAD_ATTRIBUTE_JOB_LIST` fallback `AssignProcessToJobObject` before resume, `ResumeThread` only explicitly; process wait/cleanup в production использует `WaitForSingleObject`; ADR-006 `ProcessTree`/`TerminationHandle` остаются Proposed/Open и не реализованы; bounded stdout/stderr/stdin; timeout/cancellation; `ActiveProcesses==0`; cleanup diagnostics blocking/non-blocking.
- **Execution profiles:** `GitExecutionProfile::{ReadOnly, LocalWrite, RemoteWrite}` 10s/60s/120s; read-only Stage 4 runner/limits/flags unchanged (shared env constants centralized).
- **Test helpers:** `git_runner_test_helper` modes `stdin-echo`/`spawn-child-sleep`.

#### Изменённые/созданные файлы Stage 5.1

- Созданы: `src-tauri/migrations/0002_recovery_journal.sql`, `src-tauri/migrations/0003_recovery_verification.sql`, `src-tauri/src/domain/recovery.rs`, `src-tauri/src/application/{csp_rng.rs,git_process.rs,recovery.rs,durable_launch.rs}`, `src-tauri/src/infrastructure/git/job_process.rs`, `src-tauri/src/infrastructure/database/recovery.rs`.
- Изменены: `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/src/domain/mod.rs`, `src-tauri/src/application/mod.rs`, `src-tauri/src/infrastructure/database/{mod.rs,actor.rs,migrations.rs}`, `src-tauri/src/infrastructure/git/{mod.rs,limits.rs,git_command.rs,git_executable.rs}`, `src-tauri/src/app/{lifecycle.rs,state.rs}`, `src-tauri/tests/support/git_runner_helper.rs`, документация.

#### Проверки Stage 5.1 (фактические результаты)

- Rust only в hardening-pass: `cargo fmt --check` — **passed**.
- `cargo check --all-targets --features test-support` — **passed**.
- `cargo test --features test-support` — **passed**: **300 unit + 19 integration** (10 `git_changes` + 2 `git_infrastructure` + 2 `git_operations` + 5 `single_instance`) + 0 doc-tests.
- `cargo clippy --all-targets --all-features -- -D warnings` — **passed**.
- `cargo clippy --all-targets -- -D warnings` — **passed**.
- Явно покрыто тестами: fresh/v1→v3 migration + backup, legacy v2 resolved conversion/block, rollback duplicate job, phase transitions, unresolved persistence across reopen, acknowledgement не снимает block, resolved immutability/delete forbidden, forged/non-zero ActiveProcesses/blocking confirmation rejection, forged DB identity mismatch, no resolve without confirmation/evidence, durable protocol failure points, no Resume before durable ACK, process confirmation/identity/actual-termination fail-closed matrix, launch failure never resolves, real Database + Job launcher integration, suspended process/Resume/Job assignment, timeout/cancel/root-exit-with-helper cleanup, ActiveProcesses, stdin/stdout limits, named job NotFound not proof/PID reuse/live refusal/active-job no-kill/no orphan termination, startup inspection bounded/persist-only/no auto-resolve, admission states/exclusivity/stale/closing/no mutex across await/lost-ACK timeout, read-only regression.
- Реализовано, но не имеет отдельного выделенного теста: ветка `SessionMismatch` в `recover_named_job`; boundedness post-recv `JoinHandle::join()` и `stdin_writer.join()` (у них нет отдельного timeout); часть cleanup edge cases проверяется косвенно через timeout/cancel/root-exit сценарии.
- Frontend проверки, Tauri/release build и release runtime smoke в этом hardening-pass не запускались: frontend не изменялся (backend-only hardening).

#### Единый статус гарантий Stage 5.1 (Implemented / Tested / Observed / NOT RUN / OPEN)

**1. Implemented:**
- Recovery journal migrations v2 + additive v3 via существующий Database Actor; SQL triggers/инварианты и атомарный `verify_and_resolve_recovery_entry`; legacy v2 resolved rows → `outcome_recorded`/`unknown`/`blocked`.
- `GitProcessSpec`/`GitExecutable`/controlled environment allowlist; `ProcessLaunchConfig` удалён; `JobProcess`/`WindowsJobProcessLauncher` приватны; `DurableLauncher` — intended boundary для будущих production операций.
- `ProcessConfirmation` (private fields, validated `pub(crate)` constructor, current production call sites `JobProcess::confirm_and_terminate`/`recover_named_job`, test-only constructors; trust = crate/module boundary + validation + Database Actor validation, не cryptographic attestation и не compile-time sealed producer guarantee).
- `DurableJob::complete` fail-closed matrix; startup bounded local inspection (≤16 entries, 500ms/entry, 2s total), persist trusted confirmations, reload projection; `RecoveryService` admission states and stale/closing/uncertain handling; shutdown `begin_closing()`.
- `RecoveryService::begin_durable_launch` и `DurableLauncher::launch_prepared` протестированы как admission/launch protocol, но **не подключены** к production IPC/write/remote командам; `launch_prepared` имеет `pub(crate)` visibility; runtime пока не принуждает production запуск проходить через `begin_durable_launch`.

**2. Covered by automated tests:**
- См. список явно покрытых сценариев выше (300 unit + 19 integration, Rust checks passed).
- Автоматические тесты не доказывают реальное восстановление после crash/power loss; они проверяют только детерминированные ветки/интеграцию с временными БД и Job helper.

**3. Observed only in current Windows environment:**
- `PROC_THREAD_ATTRIBUTE_JOB_LIST` atomic assignment наблюдался только на текущем Windows окружении; это не гарантия для всех поддерживаемых версий Windows.
- Минимальная поддерживаемая версия Windows не утверждена; отдельная проверка на минимальной версии не выполнялась.

**4. NOT RUN / UNVERIFIED runtime scenarios:**
- real crash/restart Job recovery;
- `KILL_ON_JOB_CLOSE` при аварийном завершении приложения;
- минимальная поддерживаемая версия Windows;
- fallback `AssignProcessToJobObject` failure path;
- real Tauri startup с unresolved recovery journal;
- GCM runtime;
- browser authentication runtime;
- hooks runtime;
- signing runtime;
- power loss;
- kernel crash.

Дополнительно в hardening-pass **NOT RUN**: frontend checks, `npm run tauri build`, release runtime smoke (frontend не изменялся). Статические/unit проверки не являются доказательством реального crash recovery.

**5. Owner decisions still OPEN / constraints:**
- Автоматическое завершение orphan Job при startup — **OPEN**; текущая startup policy: bounded inspection, confirmation только при наличии достаточных доказательств, иначе блокировка/Unknown; автоматического kill нет. Текущее безопасное поведение не является утверждённым владельцем постоянным продуктовым решением.
- Manual resolution для ambiguous Push/Pull/AliveOutsideJob обязательна; manual resolution и future recovery UI не реализованы.
- Исторический срез Stage 5.1: на момент того этапа Stage 5.2 ещё не был начат; актуальный статус Stage 5.2 — в разделе Stage 5.2 ниже. На момент Stage 5.1 конкретные Stage/Unstage/Discard/Commit/Fetch/Push/Pull команды, recovery UI, remote verification/GCM/browser integration и `OperationRegistry` runtime states (`Queued`/`Unconfirmed`) ещё не были реализованы (актуальный Stage 5.2 — ниже).
- `TransactionBehavior` остаётся Open как архитектурная политика (текущий код recovery-транзакций использует Immediate как факт реализации, не как Accepted-решение).
- Прочие Open: First-run marker/state machine, recovery UI/процедуры замены каталогов/quarantine, backup retention/fresh-DB policy, DB Actor timeout values (кроме подтверждённых), точные поля/индексы схемы и `path_key`; native Windows error dialog; release decisions (package manager, identifier, data path/DB name, license, min OS/toolchain versions, signing/updater/WebView2 policy); Git executable discovery trusts parent environment/installed Git и не является isolation boundary; custom executable setting отсутствует.

**Caveats по recovery evidence и legacy history:**
- Текущие typed metadata не предназначены для хранения credentials/secrets; `RecoveryResolution.evidence_json` и `RemoteRecoveryVerification.evidence_json` допускают произвольный JSON object. Schema-level secret filtering для произвольного evidence JSON не реализован и не подтверждён. Будущие Stage 5.2+ evidence producers обязаны использовать sanitized, минимальные и структурированные данные; нельзя помещать credentials, URL userinfo, stderr, file contents и секреты в journal.
- Legacy v2 metadata (`legacy_resolved_at`, `legacy_recovery_classification`) сохраняется внутри `recovery_requirements_json`, но отдельные typed-поля истории через текущий `RecoveryJournalEntry` не предоставляются; это не полноценная typed runtime-модель истории.
- `0002_recovery_journal.sql` не редактировался в этом hardening-pass; независимая проверка checksum через git history ограничена, поскольку baseline Stage 5.1 не закоммичен.

### Stage 5.2 — Local Git Write Operations — Completed (partial scope: Discard deferred)

**Статус:** завершены подэтапы 5.2.0 Contracts & Domain, 5.2.1 Repository Identity/Admission/Recovery Integration, 5.2.2 Stage/Unstage, 5.2.4 Commit, 5.2.5 IPC protocol v2 & Frontend, 5.2.6 Final Recovery & Security Verification в автоматизированном объёме. **5.2.3 Discard намеренно НЕ реализован** (deferred; нет command/UI/placeholder). `IPC_PROTOCOL_VERSION = 2`. Additive migration v4 не создавалась (v3 достаточно).

#### Реализовано

- **5.2.0 Contracts/Domain:** `domain/local_write.rs`: `LocalWriteKind`, strict `LocalWriteEvidence` schema v1 (`#[serde(deny_unknown_fields)]`), `PathVerificationEvidence`, `CommitVerificationEvidence`, `LocalWriteConfirmationRef`, `LocalWriteOutcome`, path state/outcome enums; validators `validate_local_write_resolution`/`validate_local_write_unconfirmed`; typed per-operation evidence/path/postcondition constraints. `application/local_write.rs`: `LocalWriteGitPort`, `ResolvedRepository`, `RepositorySnapshot`, snapshot/index/HEAD/tree hashing, per-operation preflight/verification, typed `LocalWriteError`, typed result. Limits: ≤256 paths, ≤16 KiB total path chars, Commit message ≤64 KiB/no NUL, snapshot stdout ≤16 MiB, bounded worktree read chunks. `RecoveryPayload.worktree_key` added as serde-default JSON field (no schema migration).
- **5.2.1 Identity/admission/recovery:** infrastructure `git/local_write.rs` (`CliLocalWriteAdapter`) resolves canonical worktree top-level, absolute git dir and canonical common dir via controlled read-only `GitCommand`/`GitRunner`; coordination key is SHA-256 of canonical common dir, worktree key SHA-256 of canonical worktree root; raw absolute paths are not written to journal. `RecoveryService` extended with `reserve_for_preflight`, `verify_durable_open` (durable unresolved load outside mutex after reservation), `mark_prepare_started`, `abort_pre_journal` only before any DB command, `launch_reserved`, completion timeout/uncertain handling; existing repository-scoped admission maps preserved. Linked worktrees of one common dir conflict; independent repositories proceed; global `OperationRegistry` limit 4 preserved. `DurableJob` gains process-wait result handling and `block_without_confirmation` (never resolves). DB Actor invokes strict local-write validator inside atomic `Immediate` resolution transaction. Shutdown: registry timeout 15s; if write operations remain unconfirmed after shutdown bound, lifecycle logs critical, exits 1, and skips Database Actor graceful shutdown; DB/WAL/SHM are not modified/deleted by that path.
- **5.2.2 Stage/Unstage:** Stage `git add -A -- <paths>` via `GitProcessSpec` LocalWrite profile (literal pathspec, no force/ignored/Stage All/directories); explicit untracked regular files supported; symlink/reparse/junction/non-regular/submodule/unmerged rejected; clean filters accepted because verification compares actual Git index/status/worktree outputs, not raw-byte blob assumptions. Unstage one path-limited index-only `git restore --staged --source=HEAD -- <paths>` command; unborn HEAD rejected (`UNBORN_HEAD_UNSTAGE_UNSUPPORTED`); worktree unchanged; staged new/modified/deleted/rename pair supported after integration tests. Postconditions check index, HEAD, selected worktree digests, unselected index entries, locks/unexpected mutations. Exact-partition `PartiallySucceeded` accepted only with typed evidence and DB validation.
- **5.2.3 Discard:** **NOT IMPLEMENTED**. No production command, no `git restore --worktree`, no frontend action, no placeholder. Reason: TOCTOU overwrite window between last path/snapshot check and Git worktree write cannot be eliminated by post-verification. Requires separate security design and explicit owner risk acceptance. Stage All also absent.
- **5.2.4 Commit:** staged-only `git commit -F -` with message via stdin; hooks enabled, no `--no-verify`; signing via existing Git config, no forced flags; LocalWrite 60s timeout. Verification uses actual new HEAD, commit metadata (exact parent set: old HEAD or empty for root), commit tree entries vs baseline logical staged index, unchanged HEAD ref and logical index, absence of lock artifacts/unexpected mutation. Post-commit nonzero with exact commit → `Succeeded` + hook warning; failing pre-commit without mutation → `Failed` resolved only with evidence; pre-commit hook mutating index/tree → `Unconfirmed`/blocked; Commit `PartiallySucceeded` never auto-resolved. Cancel/timeout after exact commit yields `Succeeded`; no automatic retry; lost DB ACK/timeout leaves admission uncertain/blocked and never creates a second commit. Root commit supported.
- **5.2.5 IPC/frontend:** `IPC_PROTOCOL_VERSION` 1→2. Commands `git_preflight_write`, `git_get_repository_state`, `git_start_stage`, `git_start_unstage`, `git_start_commit`; DTOs strict camelCase/deny_unknown_fields; `GetOperationResponse.writeResult` required nullable; ts-rs bindings regenerated and contract test passes. OperationRegistry supports write operation results/cancel/admission/status; global 4-limit remains. Frontend: file checkboxes, Stage selected/Unstage selected, Commit form with 64 KiB byte counter, explicit confirmation checkbox, operation progress/cancel/result, blocked/recovery-required banner; i18n EN/RU; no Stage All/Discard; no Git logic in React; no success shown for uncertain state.
- **5.2.6 verification:** typed evidence tests, strict DB validation, GPU-independent recovery logic, real Git integration tests (temporary repositories only), real Job Object process launch/wait/confirmation on Windows. Test coverage includes Stage/Unstage/Commit round trip, untracked explicit stage, staged rename pair, root commit, post-commit nonzero success, failing pre-commit failure/resolution, hook index mutation Unconfirmed/block, stale snapshot, unborn Unstage rejection, lock artifact block/preservation, cancellation before launch and reservation release, durable unresolved entry blocking, competing reservation, linked worktree common-dir exclusion, independent repository parallelism, unknown evidence field rejection, Commit partial rejection.

#### Проверки (фактические результаты)

- `cargo fmt --all -- --check` — **passed**.
- `cargo check --all-targets --features test-support` — **passed**.
- `cargo test --features test-support` — **passed: 325 unit + 19 integration** (10 `git_changes` + 2 `git_infrastructure` + 2 `git_operations` + 5 `single_instance`) + 0 doc-tests; 0 failed.
- `cargo clippy --all-targets --all-features -- -D warnings` — **passed**.
- `cargo clippy --all-targets -- -D warnings` (default feature set) — **passed**.
- `cargo check --all-targets` (without `test-support`) — **passed**.
- `npm run typecheck` — **passed**.
- `npm run lint` — **passed**.
- `npm test -- --run` — **passed: 17 test files / 121 tests**, 0 failed.
- `npm run build` — **passed** (Vite production bundle, dist generated).
- `npm run tauri build` / release runtime smoke — **NOT RUN** in Stage 5.2 campaign; release packaging/real Tauri runtime not re-verified here.

#### UNVERIFIED / NOT RUN runtime scenarios

- real crash/restart Job recovery and startup with unresolved recovery journal in a real Tauri app;
- `KILL_ON_JOB_CLOSE` abnormal-exit behavior, power loss, kernel crash;
- minimal supported Windows version and fallback `AssignProcessToJobObject` failure path;
- real GPG/SSH signing agents, Git hooks interacting with real user configuration, GCM/browser auth runtime;
- real Windows reparse/junction/ACL permission matrices beyond automated temp-repo tests;
- release installer/MSI/NSIS build and smoke in this campaign.

#### Known limitations / Open decisions

- Discard deferred pending separate security design + explicit owner approval (residual TOCTOU overwrite risk).
- Hooks remain trusted user code; arbitrary hook side effects outside observed HEAD/index/selected worktree snapshot, and escaped/breakaway child processes, cannot be exhaustively detected.
- `evidence_json` strict typed validation applies to Stage/Unstage/Commit; generic/legacy kinds keep JSON-object validation only. No schema-level secret filtering beyond typed minimal fields.
- Automatic orphan Job termination at startup remains **OPEN** (current no-auto-kill policy unchanged).
- `TransactionBehavior::Immediate` remains implementation fact, not an Accepted architectural policy; manual recovery for ambiguous Push/Pull/AliveOutsideJob and recovery UI remain unimplemented.

### Stage 5.2 follow-up — UI Navigation & Git Process Window Fix — Completed

- **Причина окон Git:** production read-only `GitRunner` запускал `GitCommand` через `std::process::Command::spawn` без Windows `CREATE_NO_WINDOW`. В GUI-процессе Tauri каждый console-subsystem Git process мог создавать видимое временное окно. Stage/Unstage/Commit preflight выполняет несколько read-only Git-команд (`rev-parse`, `status`, `ls-files`, `ls-tree`, metadata/HEAD), поэтому окна появлялись множественно. Job Object write path уже передавал `CREATE_NO_WINDOW`; launch architecture не менялась.
- **Windows launch config:** `GitCommand::prepare` применяет `creation_flags(CREATE_NO_WINDOW)` на Windows; stdio pipes/null/stdin остались без изменений, stderr/диагностика не скрывались. `job_process.rs` вынес `JOB_CREATE_FLAGS = CREATE_SUSPENDED | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT` и использует его в существующем `CreateProcessW`; `CREATE_NEW_CONSOLE` нигде не используется. Добавлены Windows-specific tests на константы launch flags. DurableLauncher/Job Object/ProcessConfirmation/Recovery invariants не изменялись.
- **UI architecture:** `AppShell` получил постоянную верхнюю область `RepositoryContextBar` с полем пути и кнопкой Open вне вкладок; ввод валидируется через backend `getRepositoryState`, ошибка локализуется без утечки пути/деталей, предыдущий активный repository сохраняется при ошибке. Единый common state — `activeRepositoryPath` в Zustand store; все вкладки используют его, смена пути очищает кэш старого repository и перезапускает status/diff. Input/панель не размонтируются при переключении вкладок; страницы имеют `key={activeRepositoryPath}` для сброса локального transient UI.
- **Navigation:** добавлена вкладка **Git Operations / Git-операции** (`AppSection = operations`, EN/RU `nav.operations`), StatusBar/AppShell title обновлены. `WriteActionsPanel` и тест перенесены в `src/features/operations/`; на вкладке Git Operations есть shared status hook `useRepositoryStatus`, список файлов с checkboxes, Stage selected/Unstage selected, Commit form (message validation, 64 KiB byte counter, confirmation checkbox), progress/cancel/result/recovery banner, errors. Changes сохраняет только review/diff UI и больше не дублирует write controls. Stage All и Discard отсутствуют.
- **Frontend tests:** добавлены проверки постоянного top repository field и сохранения active repository между Changes/Git Operations/App Info; backend-validated смена repository context; ошибка invalid path сохраняет прежний active path; Git Operations содержит Stage/Unstage/Commit и не содержит Stage All/Discard; Changes не дублирует write controls; EN/RU локализация.
- **Проверки:** `cargo fmt --all -- --check` — passed; `cargo check --all-targets --features test-support` — passed; `cargo check --all-targets` — passed; `cargo clippy --all-targets --all-features -- -D warnings` — passed; `cargo clippy --all-targets -- -D warnings` — passed; `cargo test --features test-support` — passed: **327 unit + 19 integration** (0 failed); `npm run typecheck` — passed; `npm run lint` — passed; `npm test -- --run` — passed: **19 files / 127 tests**; `npm run build` — passed.
- **Backend behavior:** Stage/Unstage/Commit verification, admission, recovery evidence, IPC DTO/commands, `IPC_PROTOCOL_VERSION=2`, SQLite schema и `single_instance.rs` не изменялись. Discard не реализован. Commit/push не выполнялись.
- **UNVERIFIED:** реальная визуальная GUI-проверка на Windows desktop и гашение окон реальными hooks/GPG/SSH agents; `npm run tauri build`/release smoke не перезапускались. `CREATE_NO_WINDOW` на верхнеуровневом Git-процессе не позволяет приложению принудительно управлять флагами процессов, которые hooks или сторонние инструменты запускают самостоятельно (например, hook, намеренно создающий новую консоль); это остаётся ограничением текущей Windows process architecture.

### Stage 5.2 follow-up — Recovery Admission Reconciliation, Select All & Navigation Order — Completed (backend reconciliation + UI; existing genuine journal entry remains blocked)

**Статус:** backend reconciliation/reservation fixes и UI-only улучшения реализованы и проверены. Существующая реальная unresolved-запись recovery journal в локальных данных приложения остаётся заблокированной по H4 (`launch_failure_never_resolves`) — это корректное поведение, а не дефект проекции; автоматически не снималась и не изменялась.

#### Диагностика `BlockedByUnconfirmed`

- Фактическая копия journal из локальных данных приложения показала существующую запись `kind=stage`, `phase=outcome_recorded`, `process_state=not_created`, `process_confirmation=Some`, `outcome=failed`, `recovery_state=blocked`, требование `launch_failure_verification_required`, один payload path и job `EasyGitJob-...`. В логах: `git_start_stage`, затем `WRITE_OUTCOME_UNCONFIRMED`, при следующем startup `unresolved_entries=1`, `inspected=0`. Это подлинный unresolved launch failure: H4 запрещает автоматический resolve, evidence отсутствует, manual recovery UI не реализован. Запись нельзя удалять/подменять; она остаётся blocked до отдельного доказанного/manual решения.
- Независимо от существующей записи найдены и исправлены backend-дефекты жизненного цикла admission projection/reservation:
  - `RecoveryState::refresh_projection` не согласовывал `BlockedByUnconfirmed`/`UncertainAdmission`/`Recovering` с авторитетным пустым durable journal, поэтому устаревшая in-memory проекция могла оставаться blocked до перезапуска;
  - `RecoveryService::launch_reserved` оставлял `Starting` reservation при ошибке `launcher.prepare_request` до отправки journal prepare;
  - новая write-операция не сверяла stale blocked/uncertain projection с durable journal перед reservation.
- UI-баннер Recovery также показывал сырое `admissionState` значение (`state: blockedByUnconfirmed`), что маскировало реальную причину и нарушало локализацию.

#### Backend fixes and invariants preserved

- `refresh_projection` теперь: `BlockedByUnconfirmed`/`Recovering`/`UncertainAdmission` → `Open` только если авторитетный durable journal не содержит unresolved entries для repository; при наличии pending entries состояние становится `BlockedByUnconfirmed`; live `Starting` reservation сохраняется только при пустом unresolved set и иначе становится blocked; `Closing` сохраняется. Await DB выполняется вне admission mutex.
- Добавлены `reconcile_before_new_operation` (refresh только для blocked/uncertain projection перед reservation в `LocalWriteService::execute`) и `abort_before_journal_prepare` (безопасное освобождение reservation только при ошибке подготовки запроса до journal prepare; `abort_pre_journal` после `mark_prepare_started` по-прежнему отклоняется). Auto replay/retry, auto-resolve ambiguous states, fake `ProcessConfirmation`, auto orphan kill и ослабление SQL/H1–H5 invariants не добавлялись. Discard/Stage All/Unstage All отсутствуют.
- Единая production-цепочка сохранена: `OperationRegistry → RecoveryService admission → durable journal → DurableLauncher/Job Object → ProcessConfirmation → postcondition verification → atomic Database Actor resolution`.
- Добавлены regression tests: stale blocked/uncertain projection очищается только из авторитетного journal и остаётся blocked при pending; pre-journal request failure освобождает reservation только до journal command; real-Git integration tests для lost resolution ACK (reconciliation, следующий write без replay), lost prepare ACK (blocked, restart, независимый repository), failed operation с подтверждённым завершением и последующим write, успешный write освобождает admission.

#### UI changes

- **Select All — только UI selection:** checkbox в Git Operations header; `operationsModel.ts` централизует `isStageableFile`, `isUnstageableFile`, `isSelectableForWrite`, `isStagedForCommit`, `expandedUnstagePaths`, `admissionMessageKey`. Select All поддерживает checked/partial/indeterminate, пересчитывается при изменении списка файлов, выбирает только operation-eligible пути (unmerged/typeChanged и неподдерживаемые отклоняются), не запускает preflight/Git writes; строки невыбираемых файлов disabled.
- **Порядок вкладок:** Changes → Git Operations → Settings → About (EN/RU одинаково; EN `nav.appInfo` = `About`, RU = `О приложении`).
- **Recovery localization:** все `AdmissionStateDto` значения отображаются локализованными сообщениями без raw enum/debug names; exact EN `"Writes to this repository are temporarily blocked. Recovery verification is required."`; exact RU `"Запись в этом репозитории временно заблокирована. Требуется проверка состояния восстановления (Recovery)."`; write error mapping `REPOSITORY_RECOVERY_BLOCKED`/`REPOSITORY_ADMISSION_UNCERTAIN` также локализован. Ошибка/блокировка не запускает auto retry.

#### Проверки (фактические результаты)

- `cargo fmt --all -- --check` — **passed**.
- `cargo check --all-targets --features test-support` — **passed**.
- `cargo check --all-targets` — **passed**.
- `cargo test --features test-support` — **passed: 333 unit + 19 integration** (10 `git_changes` + 2 `git_infrastructure` + 2 `git_operations` + 5 `single_instance`) + 0 doc-tests; 0 failed.
- `cargo clippy --all-targets --all-features -- -D warnings` — **passed**.
- `cargo clippy --all-targets -- -D warnings` — **passed**.
- `npm run typecheck` — **passed**.
- `npm run lint` — **passed**.
- `npm test -- --run` — **passed: 20 test files / 136 tests**, 0 failed.
- `npm run build` — **passed**.
- Commit/push не выполнялись; `IPC_PROTOCOL_VERSION=2`, SQLite schema/migrations, `single_instance.rs` и Discard-статус не изменялись.

#### UNVERIFIED / ограничения

- Существующая реальная unresolved launch-failure запись в локальных данных не снята автоматически и остаётся `BlockedByUnconfirmed`; manual resolution/recovery UI по-прежнему не реализованы (отдельное Open-решение).
- `npm run tauri build`/release smoke, реальная визуальная GUI-проверка, реальные Windows crash/restart Job recovery, `KILL_ON_JOB_CLOSE`, fallback Job assignment, real Tauri startup с unresolved journal, signing/GCM/browser/hooks runtime, power loss/kernel crash остаются `UNVERIFIED`.

### Stage 5.2 follow-up — Recovery Startup Inspection & Select All Header — Completed (inspection/assessment + UI; existing unresolved entry remains blocked)

**Статус:** устранена причина, по которой startup inspection не обрабатывал существующую unresolved launch-failure запись; добавлена явная fail-closed оценка launch-failure evidence, при этом запись не разрешается автоматически. Select All перенесён к заголовку `Changed files / Изменённые файлы`. Реальная старая запись остаётся `BlockedByUnconfirmed` по H4; её разрешение не заявляется.

#### Диагностика startup `inspected=0`

- Полный flow: `database::open` → `initialize_recovery` (`load_unresolved_recovery_entries` SQLite, `WHERE phase != 'resolved'`) → `RecoveryService::with_journal` → `run_startup_local_inspection` → reload unresolved → `refresh_entries` → `AppState`/`RecoveryService` → `git_get_repository_state` → `AdmissionStateDto` → localized `WriteActionsPanel` banner. Startup никогда не выполняет auto-resolve/auto-replay.
- В `run_startup_local_inspection` был ранний фильтр `if phase == Resolved || process_confirmation.is_some() { continue; }`. Старая запись имеет `process_confirmation=Some` (trusted NotCreated), поэтому она пропускалась до любых counters (`inspected/confirmed/skipped/errors` все 0). Даже без этого фильтра старая запись `process_state=not_created` не имеет PID/creation/session и не могла попасть в PID/job inspection. Отдельной ветки для `launch_failure_verification_required` / `NotCreated` не существовало.
- `ProcessConfirmation` старой записи создан доверенным process module (`job_process::JobProcessError::launch_failure_confirmation` через `ProcessConfirmation::from_trusted_observation`) со state `not_created`, method `no_process_created`, пустыми PID/creation/session/ActiveProcesses/cleanup diagnostics и `job_name=null`; DB принял его в phase `prepared`/`outcome_recorded`, после чего `record_terminal_outcome(Failed)` сохранил `process_state=not_created`, а `block_recovery_entry` записал `launch_failure_verification_required` и `recovery_state=blocked`. Это валидная по текущему контракту trusted-подтверждение отсутствия процесса, но не RecoveryResolution и не доказательство неизменности репозитория/результата для разрешения launch failure.
- Старая запись не имеет `recovery_verification_json`, `LocalRecoveryVerification` и typed `LocalWriteEvidence`; baseline/payload содержат только snapshot hash/HEAD/ref/fingerprints, worktree key и paths. Локальный путь репозитория в journal не хранится. `launch_failure_never_resolves` запрещает автоматическое разрешение. Запись в пользовательских данных не изменялась/не удалялась; manual recovery UI отсутствует.

#### Исправление Recovery startup inspection

- `run_startup_local_inspection` теперь явно распознаёт launch-failure assessment candidates (`launch_failure_verification_required`, phase `outcome_recorded`, process_state `not_created`, outcome `failed`/`unconfirmed`) и проверяет существующие evidence: `recovery_state=blocked`, наличие terminal outcome, `process_confirmed_at`, trusted `ProcessConfirmation`, его validation, `not_created`/`no_process_created`, отсутствие PID/creation/session и совпадение job_name (если job_name присутствует; `null` разрешён для legacy-записей).
- Валидная но недостаточная для resolution запись учитывается (`considered/inspected++`, `launch_failures_blocked++`, `confirmed` не увеличивается, DB не пишется) и явно логируется как остающаяся blocked. Недостаточные/невалидные evidence (нет confirmation, неверный state/method/job_name, конфликт identity/phase) дают `failed++` и `launch_failures_blocked++`, остаются blocked (fail-closed). Неподходящие записи (unknown launch failure без process identity, уже подтверждённые non-launch записи, вне бюджета) теперь явно считаются в `skipped`, а не исчезают бесследно.
- PID/job inspection ограничен допустимыми phase (`process_assigned`/`resume_authorized`/`outcome_recorded`), process_state (`suspended`/`running`/`terminate_requested`/`unknown`) и валидным process identity; тип операции не фильтруется (все local/remote kinds допускаются к локальной проверке). Бюджет ≤16 entries / 500ms per entry / 2s total сохранён; `recover_named_job` по-прежнему вызывается с `allow_job_termination=false`.
- `StartupInspectionReport` расширен полем `launch_failures_blocked`; lifecycle log содержит `launch_failures_blocked`. `run_startup_local_inspection` не вызывает `verify_and_resolve_recovery_entry`, не меняет confirmation/resolution, не запускает Git и не освобождает admission.
- Новые launch-failure confirmations из `job_process` теперь привязываются к `job_name` (`Some(job_name)`), что усиливает provenance; старые подтверждения с `job_name=null` остаются валидными по существующему контракту. `launch_failure_never_resolves`, no auto-resolve/replay/retry, no auto orphan kill, SQL triggers и DB validation не ослаблялись.

#### Результат для старой unresolved-записи

- Запись **остаётся blocked** (`BlockedByUnconfirmed`): текущие recovery-контракты не содержат достаточного resolution evidence, а H4 прямо запрещает auto-resolve launch failure. `outcome=failed` и `not_created` не используются как самостоятельное разрешение; новая startup-проверка лишь подтверждает наличие trusted NotCreated confirmation и недостаточность evidence для resolution.
- Необходимый будущий recovery-дизайн (не реализован в этом Build): отдельная явная manual-resolution процедура с пользовательским подтверждением, которая (1) получает активный repository path и заново вычисляет repository/worktree keys, (2) снимает свежий bounded snapshot и доказывает совпадение с baseline snapshot hash/HEAD/index/worktree fingerprint (отсутствие мутаций), (3) формирует typed launch-failure evidence schema (operation kind, baseline hash, observed hash, unchanged path/index/worktree, trusted NotCreated confirmation ref с корректной обработкой job_name/optional PID, timestamp, explicit manual confirmation), (4) валидирует evidence в Database Actor внутри atomic resolution transaction и разрешает только `outcome_recorded`/`blocked`/`not_created`/`failed|unconfirmed` с неизменным репозиторием, (5) не меняет SQL trigger-инварианты и не вводит auto-resolve. До отдельного owner approval/manual UI запись должна оставаться blocked.

#### Select All UI

- Select All перенесён из `WriteActionsPanel` к заголовку `Changed files / Изменённые файлы` в `ChangesFileList` через `headerAction`; `OperationsPage` владеет checkbox/ref/indeterminate state, `ChangesFileList` рендерит его рядом с заголовком и count. CSS `panelHeader`/`panelHeaderMeta` допускают аккуратный flex-wrap на узких экранах.
- Сохранены checked/indeterminate/unchecked, реакция на изменение списка, выбор только operation-eligible путей, disabled для unsupported/ineligible файлов; Select All остаётся UI-only и не вызывает preflight/Git writes. `WriteActionsPanel` больше не принимает `selectablePaths`/`onSelectionChange`; Stage/Unstage/Commit controls не изменены. Changes остаётся review/diff, Git Operations содержит write controls; Stage All/Unstage All/Discard отсутствуют.
- Recovery banner по-прежнему показывает локализованные сообщения для каждого `AdmissionStateDto` (EN/RU, exact blocked text), без raw enum/debug names и без скрытия блокировки.

#### Проверки (фактические результаты)

- `cargo fmt --all -- --check` — **passed**.
- `cargo check --all-targets --features test-support` — **passed**.
- `cargo check --all-targets` — **passed**.
- `cargo test --features test-support` — **passed: 337 unit + 19 integration** (10 `git_changes` + 2 `git_infrastructure` + 2 `git_operations` + 5 `single_instance`) + 0 doc-tests; 0 failed. Добавлены tests для confirmed launch-failure assessment, insufficient evidence fail-closed, ineligible launch/confirmed entries skipped, lifecycle DB startup preserving block, job_name binding нового confirmation; сохранены admission reconciliation/lost ACK/restart/independent repo tests.
- `cargo clippy --all-targets --all-features -- -D warnings` — **passed**.
- `cargo clippy --all-targets -- -D warnings` — **passed**.
- `npm run typecheck` — **passed**.
- `npm run lint` — **passed**.
- `npm test -- --run` — **passed: 20 test files / 137 tests**, 0 failed. Добавлены/обновлены тесты Select All в заголовке `Changed files` (EN/RU), отсутствие Select All в write panel, headerAction в `ChangesFileList`, indeterminate/list-change/no-Git-side-effects.
- `npm run build` — **passed**.
- **Windows runtime smoke (isolated temp `LOCALAPPDATA`, copied unresolved journal, debug exe):** приложение запустилось, открыло existing schema v3 DB; startup log показал `unresolved_entries=1 inspected=1 confirmed=0 skipped=0 inspection_errors=0 launch_failures_blocked=1` и отдельную запись о trusted not-created confirmation, остающейся blocked. Реальные пользовательские данные не запускались/не изменялись; process остановлен после проверки лога. Визуальная проверка Recovery banner/Select All и наблюдение отсутствия console windows вручную не выполнялись (`UNVERIFIED`), Tauri release build не перезапускался.

#### UNVERIFIED / ограничения

- Старая unresolved launch-failure запись остаётся blocked; разрешение не выполнено (нет достаточного evidence/контракта manual resolution).
- Визуальная Windows GUI-проверка Select All/переноса на узких экранах, Recovery banner, отсутствие видимых Git console windows при реальных preflight/hooks/GPG/SSH, release Tauri build/smoke остаются `UNVERIFIED`.
- Real crash/restart Job recovery, `KILL_ON_JOB_CLOSE`, fallback Job assignment, signing/GCM/browser/hooks runtime, power loss/kernel crash остаются `UNVERIFIED`.

### Stage 5.2.7 — Manual Recovery Resolution — Completed (manual-only, strict evidence; old entry still requires explicit future user action)

**Статус:** реализован отдельный manual-only flow для строго ограниченного случая `stage`/`unstage`/`commit` + `outcome_recorded` + `blocked` + `outcome=failed` + trusted `not_created`/`no_process_created` + `launch_failure_verification_required`, с полным совпадением baseline/identity и двумя стабильными read-only snapshots. Автоматический startup flow по-прежнему ничего не разрешает. Конкретная старая unresolved-запись в пользовательских данных не изменялась и остаётся blocked до явного пользовательского действия и успешной проверки.

#### 5.2.7.1 Contracts & validators

- Добавлен `domain/manual_recovery.rs`: строгие (`deny_unknown_fields`) `ManualLaunchFailureEvidence` schema v1, отдельные `ManualRecoveryBaselineEvidence` / `ManualRecoveryObservedEvidence` / `ManualPathObservation` / `ManualPathIndexEntry` / `ManualProcessConfirmationRef` / `ManualResolutionConfirmation`.
- Schema version строго 1; поддерживаются только Stage/Unstage/Commit; outcome/classification строго failed; process state strictly not_created; confirmation strictly no_process_created без PID/creation/session/active_processes; legacy `job_name=null` допустим, новый `job_name` обязан совпадать с journal; remote evidence запрещён; неизвестные поля/версии отклоняются.
- Валидатор `validate_manual_launch_failure_resolution_for_entry` проверяет evidence относительно immutable journal entry, baseline/generation/hashes, HEAD/ref/index/worktree fingerprints, selected paths/per-path observations, stable snapshot hashes, lock/unexpected mutation flags, timestamps и outer `RecoveryResolution`. Существующий `LocalWriteEvidence` validator не ослаблялся.

#### 5.2.7.2 Database Actor manual resolution

- Добавлена отдельная DB Actor команда/метод `verify_and_resolve_manual_launch_failure_recovery_entry` и read-only `load_recovery_entry`.
- Внутри `TransactionBehavior::Immediate` entry загружается заново, проверяется strict manual validator, затем выполняется conditional UPDATE только при `phase='outcome_recorded' AND recovery_state='blocked' AND outcome='failed' AND resolved_at IS NULL AND recovery_verification_json IS NULL`; affected rows обязан быть 1; commit только после проверки.
- Обычный `verify_and_resolve_recovery_entry` явно отклоняет записи с `launch_failure_verification_required` — обходного пути нет. Trigger invariants не изменялись; migration v4 не потребовалась (v3 schema/triggers достаточны).
- Lost ACK/timeout не считается успехом: DB command не повторяется автоматически, выполняется только authoritative readback через `refresh_from_journal`; при невозможности подтвердить состояние сохраняется uncertain/block, после рестарта состояние определяется фактическим journal.

#### 5.2.7.3 Read-only inspection

- Добавлен узкий `LocalWriteInspectionPort` (только resolve + capture snapshot; без build_process/write). `ManualRecoveryService` выполняет bounded read-only inspection с повторным canonical repository/worktree identity check до/между/после snapshots.
- Снимаются два последовательных bounded snapshot (`S1`,`S2`) через существующий read-only snapshot v1: проверяются HEAD OID/ref, logical index fingerprint, HEAD tree, selected paths/worktree fingerprint/hash, snapshot hash v1, lock artifacts, filesystem/symlink/reparse errors.
- Разрешение возможно только при `S1.hash == S2.hash == baseline.snapshot_hash`, совпадении HEAD/ref/index/worktree fingerprints и worktree key/paths, отсутствии lock artifacts. Иначе block сохраняется. Внешние процессы не блокируются: остаточный TOCTOU risk после последнего snapshot документирован; manual inspection не выполняет Git write, а последующий обычный write всё равно проходит собственный fresh preflight.

#### 5.2.7.4 RecoveryService reservation/orchestration

- Добавлен отдельный `ManualRecoveryReservation` (repository-scoped, target operation ID, backend-generated request ID) и `try_reserve_manual_recovery`; он отклоняет Closing, active normal reservation и другую manual reservation того же repository. Normal `try_reserve` отклоняет запись при активной manual reservation (`RECOVERY_INSPECTION_IN_PROGRESS`); независимые repository keys остаются параллельными.
- Or `ManualRecoveryService`: explicit request → canonicalization → authoritative refresh → manual reservation → eligibility check → read-only inspection → backend evidence construction → reservation/db-start validation → atomic DB Actor operation → authoritative journal refresh → projection reconciliation → reservation release → response. Admission становится Open только по authoritative journal без unresolved entries; при других unresolved entries блокировка сохраняется. DB await никогда не выполняется под admission mutex; stale/closing reservation fail-closed.

#### 5.2.7.5 IPC/DTO/errors

- `RepositoryStateResponse` расширен безопасным `recoveryIssues` (`recoveryId`, `kind`, `reasonCode`, `eligibleForManualResolution`); никакие paths/hashes/stderr/ProcessConfirmation/evidence не передаются.
- Добавлена команда `git_resolve_manual_recovery` с `ResolveManualRecoveryRequest { repositoryPath, recoveryId }` (`deny_unknown_fields`), response `{ recoveryId, status: resolved|stillBlocked|uncertain, reasonCode, admissionState, recoveryRequired, writeAllowed, remainingIssues }`. Frontend не может передать evidence/classification/baseline/confirmation.
- Добавлены безопасные reason/error codes: `RECOVERY_ENTRY_NOT_FOUND`, `RECOVERY_ENTRY_INELIGIBLE`, `RECOVERY_IDENTITY_MISMATCH`, `RECOVERY_WORKTREE_MISMATCH`, `RECOVERY_BASELINE_MISMATCH`, `RECOVERY_EVIDENCE_INSUFFICIENT`, `RECOVERY_LOCK_ARTIFACTS_PRESENT`, `RECOVERY_INSPECTION_IN_PROGRESS`, `RECOVERY_RESOLUTION_UNCERTAIN`. `IPC_PROTOCOL_VERSION` остался 2; ts-rs bindings regenerated штатным тестом.

#### 5.2.7.6 Frontend Git Operations UI

- Recovery banner показывает локализованный список issues и причину; для eligible issue доступна явная кнопка `Inspect and resolve recovery: {kind}`. На время запроса кнопка disabled/показывается `Inspecting repository…`.
- После ответа UI обязательно запрашивает актуальный `getRepositoryState`; success показывается только после authoritative ответа/refresh, stillBlocked сохраняет banner, uncertain не показывает success, automatic retry отсутствует. Manual command не вызывается на mount/refresh/открытии вкладки.
- EN/RU полностью синхронизированы; Changes остаётся review/diff; Git Operations содержит Stage/Unstage/Commit; порядок вкладок и Select All в заголовке Changed files сохранены; Stage All/Unstage All/Discard отсутствуют.

#### Проверки (фактические результаты)

- `cargo fmt --all -- --check` — passed.
- `cargo check --all-targets --features test-support` — passed.
- `cargo check --all-targets` — passed.
- `cargo test --features test-support` — passed: **363 unit + 19 integration** (0 failed).
- `cargo clippy --all-targets --all-features -- -D warnings` — passed.
- `cargo clippy --all-targets -- -D warnings` — passed.
- `npm run typecheck` — passed.
- `npm run lint` — passed.
- `npm test -- --run` — passed: **20 test files / 143 tests**, 0 failed.
- `npm run build` — passed.
- Добавлены tests: domain evidence validation (valid/unknown fields/schema/baseline/confirmation/locks/timestamps); DB actor atomic/manual-only gate/wrong entry/duplicate/rollback/restart; RecoveryService manual reservation/manual-manual/manual-normal/independence/closing/stale/uncertain; real-Git service tests exact match/head-index-worktree mismatch/locks/identity/linked worktree/incomplete baseline/unsupported kind/unstable snapshots/concurrent manual/lost ACK timeout; frontend banner/eligibility/button/pending/success/stillBlocked/uncertain/no-auto-call/EN-RU/no-evidence request.

#### UNVERIFIED / ограничения

- Конкретная старая unresolved-запись в пользовательских данных не разрешалась; она остаётся blocked до запуска новой сборки, открытия правильного repository и явного нажатия manual resolution при точном совпадении baseline.
- Реальная визуальная GUI-проверка нового Recovery banner/кнопки, Tauri release build/smoke, ручное наблюдение console windows, реальные crash/restart Job recovery, `KILL_ON_JOB_CLOSE`, fallback Job assignment, signing/GCM/browser/hooks runtime, power loss/kernel crash остаются `UNVERIFIED`.

---

## Stage 5.3 — Read-Only Commit Graph & History Foundation — Completed (read-only implementation scope)

**Статус:** подэтапы 5.3.1–5.3.7 реализованы в утверждённом Stage 5.3.0 Architecture Freeze scope (`READY FOR IMPLEMENTATION`). Это только read-only локальная история (`refs/heads/*`, `refs/tags/*`, `HEAD`) и её UI; удалённые refs, `--all`, произвольные revisions/OID/offsets/format strings, diff/patch коммитов, поиск по истории, Repository Manager, GitHub, recovery/SQL изменения и новые mutating-операции не добавлялись. Commit/push не выполнялись; изменения оставлены в рабочем дереве.

### 5.3.1 Domain

- Добавлен `src-tauri/src/domain/history.rs`: `CommitOid` (40 hex SHA-1 или 64 hex SHA-256), `LocalRefName`/`LocalRefKind`/`LocalRef` (canonical `refs/heads/*` и `refs/tags/*` с Git-валидацией short name, запрет option-like/`..`/`@{`/control/`\`/`:`/`?`/`*`/`[`), `LocalRefsSnapshot` (детерминированная сортировка по full name, ≤512 local refs, запрет дублей), `HistoryFilter` (`Head`, `AllLocalRefs`, `LocalBranch`, `LocalTag`), `HistoryCommit` (OID, parents ≤64, author/committer name/email ≤512 bytes, timestamps, subject ≤1024 bytes; без body/diff), `HistorySnapshotId`/`HistoryCursor` (64 lowercase hex, 256-bit opaque), `HistoryPage`.
- Замороженные лимиты: `DEFAULT_PAGE_SIZE=100`, `MAX_PAGE_SIZE=200`, `MAX_LOADED_COMMITS=2000`, `MAX_LOCAL_REFS=512`. Строгий decimal timestamp parser; controlled invalid-UTF-8 decoding с заменой на U+FFFD и fail-closed проверкой byte limit/NUL; silent truncation отсутствует. Фильтр `Head`/`AllLocalRefs`/branch/tag маппится в дедуплицированные OID tips в детерминированном порядке; имена ref не передаются в Git.

### 5.3.2 Git Infrastructure

- Добавлен `src-tauri/src/infrastructure/git/history.rs` (`CliGitHistoryAdapter`, strict parsers, `HistoryParseError`) и типизированные builders в `git_command.rs`: `local_symbolic_head`, `local_head_oid`, `local_local_refs` (`for-each-ref --sort=refname` только `refs/heads`/`refs/tags`, фиксированный NUL format), `local_history_log` (validated deduplicated OID tips, `--no-color --no-show-signature --no-decorate --encoding=UTF-8 --topo-order -z`, фиксированный `--format`, `--max-count`, завершающий `--`; без shell/ref names/произвольных revisions).
- Используется существующий read-only `GitRunner`/`GitExecutionProfile::ReadOnly` (10s timeout, 2 MiB stdout limit, controlled env, `CREATE_NO_WINDOW`, cancellation). Parsers: строгий разбор `for-each-ref` (5 NUL-полей, branch обязан указывать на commit; lightweight tag → commit, annotated tag с peel → commit, tag на tree/blob пропускается без ложного tip; malformed output валит всё чтение), strict `git log -z` (ровно 9 полей на запись, malformed/duplicate/empty output fail-closed, invalid UTF-8 заменяется U+FFFD в пределах лимита, metadata limits превышение — ошибка). Ошибки маппятся в `ChangesError`/`AppError`, cleanup diagnostics сохраняются только в Rust.

### 5.3.3 Application / OperationRegistry

- Добавлен `src-tauri/src/application/history.rs` (`HistoryService`, `HistoryRequest`, `GitHistoryPort` в `git_ports.rs`): backend-owned immutable snapshots с TTL 5 минут idle, максимум 8 snapshots, LRU eviction, без persistence. Snapshot ID/cursor — 256-bit CSPRNG (`random_hex_32`), single-use cursor, привязанные к repository path и filter; stale detection до и после `git log` (`read_refs` до/после, сравнение полного snapshot; изменение → `HISTORY_SNAPSHOT_STALE`), проверка границ offset/overlap, дубликаты OID и лишние записи log → parse error; никакого auto retry/reconstruction. Unborn HEAD/пустой набор tips → пустая страница с проверкой стабильности refs. `MAX_LOADED_COMMITS+1` запрос помечает `reached_limit` и обрезает до 2000.
- `OperationRegistry` расширен `start_history` и `OperationResult::History`; создано подключение в lifecycle (`HistoryService` + `CliGitHistoryAdapter`), `OperationRegistry::new_with_history`/`new_with_writes` с history. History использует существующий `OperationRegistry` как единственный limiter/admission gate (лимит 4, state machine, TTL/result budget, cancellation, shutdown); `HistoryService` не зависит от `RecoveryService`, `DurableLauncher`, Database Actor, SQLite write API или local write services. SQLite schema/migrations v1–v3, Recovery invariants и `single_instance.rs` не изменялись.

### 5.3.4 IPC protocol v3

- `IPC_PROTOCOL_VERSION` повышен `2 → 3`. Добавлена команда `git_start_history` с `StartGitHistoryRequest { repositoryPath, filter?: HistoryFilterDto, pageSize?, snapshotId?, cursor? }` (`deny_unknown_fields`, camelCase); `snapshotId` и `cursor` обязаны передаваться вместе и только как 64 lowercase hex; `pageSize` 1–200 (default 100); `filter.kind` ∈ `head|allLocalRefs|branch|tag` (branch/tag требуют canonical name, head/allLocalRefs запрещают name).
- `GetOperationResponse` получил required nullable `historyResult: HistoryPageDto | null`. DTO: `HistoryPageDto { snapshotId, filter, headOid, headBranch, refs, commits, nextCursor, hasMore, reachedLimit }`, `HistoryRefDto { fullName, shortName, kind, targetOid }`, `HistoryCommitDto { oid, parents, authorName, authorEmail, authorTimestamp, committerName, committerEmail, committerTimestamp, subject }`, enums `HistoryFilterKindDto`/`HistoryRefKindDto`. ts-rs bindings сгенерированы штатно (`HistoryCommitDto.ts`, `HistoryFilterDto.ts`, `HistoryFilterKindDto.ts`, `HistoryPageDto.ts`, `HistoryRefDto.ts`, `HistoryRefKindDto.ts`, `StartGitHistoryRequest.ts`, обновлён `GetOperationResponse.ts`); ручное редактирование generated-файлов не выполнялось.
- Безопасные коды ошибок: `GIT_OUTPUT_TOO_LARGE`, `HISTORY_REQUEST_INVALID`, `HISTORY_SNAPSHOT_NOT_FOUND`, `HISTORY_SNAPSHOT_EXPIRED`, `HISTORY_CURSOR_INVALID`, `HISTORY_SNAPSHOT_STALE`, `HISTORY_REF_NOT_FOUND`, `HISTORY_TOO_MANY_REFS`. stderr, argv, абсолютные пути, raw log output не возвращаются frontend.

### 5.3.5 Frontend IPC client & hooks

- Обновлены `src/types/ipc.ts` (history DTO types/guards), `queryKeys.ts`, `useGitOperation.ts` (`historyResult` merge), `services/ipc/historyService.ts` (`startGitHistory` с валидацией ответа), `hooks/useGitHistory.ts`: initial/pagination requests через `git_start_history` и существующий `useGitOperation`, stale guards по repository/filter/snapshot, отмена/cleanup, обработка terminal errors и refresh-required кодов (`HISTORY_SNAPSHOT_NOT_FOUND`/`EXPIRED`/`CURSOR_INVALID`/`STALE`/`REQUEST_INVALID`), без auto-retry и без frontend OID/revision/offset. Хук избегает render-time ref writes и дублирующихся no-op запросов filter.

### 5.3.6 History / Graph UI

- Новая вкладка **History / История** между Changes и Git Operations: порядок вкладок `Changes → History → Git Operations → Settings → About`; `AppSection`/`src/stores/appStore.ts`, `AppShell`, `StatusBar`, `RepositoryContextBar` и i18n EN/RU обновлены; пользовательские строки локализованы.
- Реализованы `src/features/history/`: `HistoryPage` (initial loading/empty/error/list, load more, cancel/refresh, refresh-required notice, reached-limit notice), `HistoryToolbar` (filter: HEAD / All Local Refs / branch / tag; refs приходят из snapshot, frontend не делает Git discovery; refresh/cancel), `HistoryList` (custom virtualization при >60 строках, фиксированная высота строки, keyboard/ARIA, selected state), `CommitGraph` (собственный SVG-lane layout без внешних graph/UI библиотек), `CommitDetails` (OID/parents/author/committer/timestamps/subject/refs/HEAD marker; без body/diff/patch), `historyModel.ts` (детерминированный lane layout, фильтры, локализация ошибок, форматирование времени), `History.module.css` на дизайн-токенах. Внешние graph/UI зависимости не добавлялись. Изменения не дублируют write controls; Changes остаётся review/diff; Stage All/Discard/новые write-команды отсутствуют.

### 5.3.7 Integration, performance, documentation & checks

- Интеграционный тест `src-tauri/tests/git_history.rs` (2 теста): real-Git local refs/filters/pagination + отсутствие мутаций репозитория; unborn repository → пустая history для HEAD/All Local Refs при symbolic HEAD. Frontend тесты: `HistoryPage.test.tsx` (9), `historyModel.test.ts` (6), `historyService.test.ts` (4), обновлены `AppProviders.test.tsx` (protocol 3, пять вкладок/порядок), `useGitOperation`, `changesService` и др. Добавлен unit coverage для domain validation/limits, parser malformed/UTF-8, snapshot TTL/LRU/single-use cursor/stale/limits/duplicates, IPC request validation, OperationRegistry history path.
- **Фактические проверки:** `cargo fmt --all -- --check` — passed; `cargo check --all-targets --features test-support` — passed; `cargo check --all-targets` — passed; `cargo test --features test-support` — passed: **394 unit + 21 integration** (git_changes 10, git_history 2, git_infrastructure 2, git_operations 2, single_instance 5) + 0 doc-tests, 0 failed; `cargo clippy --all-targets --all-features -- -D warnings` — passed; `cargo clippy --all-targets -- -D warnings` — passed; `cargo build` — passed; `npm run typecheck` — passed; `npm run lint` — passed; `npm test -- --run` — passed: **23 files / 164 tests**, 0 failed; `npm run build` — passed; `git diff --check` / `git diff --cached --check` / `git show --check HEAD` — проверены (см. итоговый отчёт).
- **Сохранённые границы:** Stage 5.2.8 `READY WITH RESTRICTIONS` сохраняется; Discard не реализован; Stage All/Unstage All, hunk staging, Fetch/Pull/Push, checkout/merge/rebase/reset/revert/cherry-pick/stash, commit diff/patch, history/path search, Repository Manager, GitHub API/auth, Recovery Journal/SQLite schema changes/migration v4, новые mutating Git операции и Stage 5.4 не добавлялись. Реальные пользовательские данные/БД/journal не изменялись; runtime smoke (если выполнялся) — только isolated temp `LOCALAPPDATA`/disposable repo.
- **UNVERIFIED:** реальная визуальная GUI-проверка History tab/graph/virtualization на Windows desktop/WebView2, реальный Tauri dev/release GUI smoke, production performance на больших репозиториях (замеры не проводились как production benchmark), полный `npm run tauri build`/release smoke и существующий единый Windows runtime checklist Stage 5.1/5.2 остаются `UNVERIFIED` до отдельной Windows runtime validation.

---

## Stage 5.4 — History Read-Only Extensions (WP-0–WP-13) — Completed implementation scope

**Статус:** реализованы read-only расширения History: bounded commit body/details, bounded search, validated path history и snapshot-scoped read-only commit diff, а также read-only graph navigation/selection consistency. `IPC_PROTOCOL_VERSION = 4`; `git_start_commit_diff`, `GetOperationResponse.commitDiffResult`, `StartGitHistoryRequest.search/path`, `HistoryCommitDto.body`, generated ts-rs bindings. Mutating graph actions, Discard, Repository Manager, remote/GitHub, Recovery/DB/migration/trigger changes и Stage 6+ не добавлялись. Никаких commit/push/tag/destructive Git-команд не выполнялось.

- **WP-0/1 closure + edge hardening:** `HistoryCommit` body max 16 KiB strict parser/log format; `HistorySearchQuery` max 256 bytes in-memory metadata search; `RepoPath` validated path with literal `git log -- <path>` (no follow/magic); SHA-1/SHA-256, tags, unborn, linked worktree, cursor/snapshot TTL/LRU, stale refs, duplicate OIDs, event/reconcile race, StrictMode, selection reset, localization/accessibility maintained. Real integration test `history_search_path_body_and_commit_diff_are_bounded_and_read_only` added.
- **WP-7/8/9/10:** `HistoryService::request_commit_diff` validates snapshot/repository/commit membership and first-parent/root semantics; `GitCommand::local_commit_diff` fixed `git diff-tree --no-commit-id --root -p -r --find-renames --no-ext-diff --no-textconv --no-color --unified=3` with validated OIDs and `--`; existing `parse_diff`/2 MiB/100k/timeout/cancellation reused. Frontend `useCommitDiff`, `CommitDiffPanel`, `CommitDetails` body, toolbar search/path forms, selectionKey search/path; no mutating actions.
- **WP-11:** Discard stays deferred; TOCTOU/overwrite, external writer, symlink/reparse, partial-failure and recovery-evidence limitations documented; no `git restore --worktree` implementation or placeholder.
- **WP-12/13:** Repository Manager remains outside Stage 5; manual recovery remains explicit-action/fail-closed/no-replay. **Фактические проверки:** `cargo fmt --all -- --check` — passed; `cargo check --all-targets --features test-support` — passed; `cargo check --all-targets` — passed; `cargo build` — passed; `cargo test --features test-support` — passed: **397 unit + 22 integration** (git_changes 10, git_history 3, git_infrastructure 2, git_operations 2, single_instance 5) + 0 doc-tests, 0 failed; `cargo clippy --all-targets --all-features -- -D warnings` — passed; `cargo clippy --all-targets -- -D warnings` — passed; `npm run typecheck` — passed; `npm run lint` — passed; `npm test -- --run` — passed: **25 files / 195 tests**, 0 failed; `npm run build` — passed; `git diff --check` / `git diff --cached --check` — проверены. Runtime limitations below remain `UNVERIFIED`.

### Stage 5.4 runtime / release limitations (UNVERIFIED)

- Real visual Tauri/WebView2 History runtime smoke (body/search/path/commit diff/graph virtualization/EN-RU/console windows) — `UNVERIFIED` (no GUI/WebView2 session executed in this Build).
- Stage 5.2 restrictions: real Job Object crash/restart, `KILL_ON_JOB_CLOSE`, fallback `AssignProcessToJobObject`, shutdown fence under real unconfirmed write, GPG/SSH/GCM/hooks runtime, clean-VM installer/upgrade/uninstall, WebView2 provisioning, power loss/kernel crash, real unresolved recovery journal startup and manual recovery UI — `UNVERIFIED`/`NOT VERIFIED` (no Windows VM/clean desktop/isolated credentials available in this Build).
- Production performance benchmark on large repositories — not performed; max 2000 commits enforced by existing bounded snapshot tests.

---

## Stage 5.4.1 — Bugfix & Hardening (F-01–F-04) — Completed implementation scope

**Статус:** подтверждённые замечания аудита Stage 5.4 устранены в пределах read-only scope. IPC protocol остаётся `4`; новые команды/операции/миграции не добавлялись. Stage 5 Final Closure и Stage 6+ не выполнялись; Discard остаётся deferred/NOT IMPLEMENTED; commit/push/tag не выполнялись; пользовательские изменения рабочего дерева сохранены.

- **F-01 — Empty Path History:** в `src-tauri/src/infrastructure/git/history.rs` (`read_commits_blocking`) удалена ошибочная конвертация успешного пустого `git log` stdout в `HistoryParse`; strict parser по-прежнему обрабатывает пустой вывод как пустой `Vec<HistoryCommit>`, а non-empty malformed/oversized output отклоняется. Валидный `RepoPath` без совпадений возвращает корректную пустую snapshot/page (`hasMore=false`, `nextCursor=null`, `reachedLimit=false`), не `GIT_OUTPUT_INVALID`. Добавлены integration tests `path_history_accepts_empty_and_matching_results_without_mutating_repository` и `strict_history_log_parser_rejects_malformed_nonempty_output`, существующий unborn test сохранён; strict parser unit tests и timeout/cancellation/stdout limits не ослаблены.
- **F-02 — Strict Snapshot Option Matching:** в `src-tauri/src/application/history.rs` (`page_from_snapshot`) filter/search/path сравниваются строго через `snapshot_field_matches` как `Option` (presence + value). `None` не соответствует `Some`; для filter сохранённое значение всегда каноническое (`Some(Head)` by default), поэтому page-запрос без filter отклоняется. Mismatch возвращает `HISTORY_REQUEST_INVALID` до потребления cursor; repository/snapshot/cursor/page-size validation не изменены. Добавлены unit tests `snapshot_option_field_matching_is_strict_for_filter_search_and_path` (все сочетания Option) и сервисные `page_request_strictly_matches_stored_filter`, `page_request_strictly_matches_stored_search_option`, `page_request_strictly_matches_stored_path_option`; существующая пагинация обновлена на явный filter и проходит.
- **F-03 — History Error Mapping Tests:** в `src-tauri/src/application/git_ports.rs` тест `maps_all_public_git_and_operation_error_codes` дополнен явными проверками всех новых History variants (`HistoryRequestInvalid`, `HistoryOutputTooLarge`, `HistoryParse`, `HistorySnapshotNotFound`, `HistorySnapshotExpired`, `HistoryCursorInvalid`, `HistorySnapshotStale`, `HistoryRefNotFound`, `HistoryTooManyRefs`): точные code/category/message/retryable, отсутствие secrets/paths/stderr/details и отсутствие коллапса в `INTERNAL_ERROR`. Реализация маппинга не требовала изменения семантики.
- **F-04 — Documentation Synchronization:** синхронизированы `ARCHITECTURE.md`, `README.md`, `PROJECT_CONTEXT.md`, `PROGRESS.md`, `ROADMAP.md`, `CHANGELOG.md`, `AGENTS.md`, `docs/ipc-contracts.md`, `docs/security.md`, `docs/error-codes.md`, `docs/release.md`: убрано утверждение о Stage 5.3 как последнем завершённом этапе, отражены Stage 5.4/5.4.1, Discard помечен deferred/NOT IMPLEMENTED, исторические отчёты сохранены, старые statuses Stage 5.2 `not started` явно обозначены как исторические, runtime verification не заявляется выполненной, Stage 5 не объявлен production-ready, UNVERIFIED checklist сохранён.
- **`docs/ipc-contracts.md` / `docs/error-codes.md`:** page requests require exact stored filter/search/path context; omitted search/path matches only snapshots captured without them; empty valid path history returns empty page; malformed non-empty output still maps to `GIT_OUTPUT_INVALID`.
- **Границы:** `HistoryService` не использует `RecoveryService`, `DurableLauncher`, Database Actor/write API; `OperationRegistry` остаётся единственным limiter/admission gate; `single_instance.rs`, Recovery Journal semantics, Database Actor invariants, SQLite migrations v1–v3/triggers и canonical DB/WAL/SHM/backup не изменялись; автоматических replay/retry/resolve/orphan kill нет.

### Stage 5.4.1 final automated checks

- `cargo fmt --all -- --check` — passed.
- `cargo check --all-targets --features test-support` — passed.
- `cargo check --all-targets` — passed.
- `cargo test --features test-support` — passed: **401 unit + 24 integration** (`git_changes` 10, `git_history` 5, `git_infrastructure` 2, `git_operations` 2, `single_instance` 5) + 0 doc-tests, 0 failed.
- `cargo clippy --all-targets --all-features -- -D warnings` — passed.
- `cargo clippy --all-targets -- -D warnings` — passed.
- `cargo build` — passed.
- `npm run typecheck` — passed.
- `npm run lint` — passed.
- `npm test -- --run` — passed: **25 files / 195 tests**, 0 failed.
- `npm run build` — passed.
- `git diff --check` / `git diff --cached --check` / `git show --check HEAD` — passed (exit code 0; `git diff --check` may emit LF→CRLF warnings only).

### Stage 5.4.1 remaining UNVERIFIED (unchanged)

- Реальная визуальная Windows/Tauri/WebView2 History GUI-проверка (body/search/path/commit diff, EN/RU, console windows) — `UNVERIFIED`.
- Stage 5.1/5.2 Windows VM runtime: real Job Object crash/restart, `KILL_ON_JOB_CLOSE`, fallback `AssignProcessToJobObject`, shutdown fence under real unconfirmed write, GPG/SSH/GCM/hooks/signing runtime, clean-VM installer/upgrade/uninstall, WebView2 provisioning, power loss/kernel crash, real unresolved recovery journal startup/manual recovery UI — `UNVERIFIED`/`NOT VERIFIED`.
- Production performance benchmark on large repositories — not performed.
- Stage 5 Final Closure, Stage 6+, remote/GitHub, Repository Manager, mutating graph actions, full Recovery UI/first-run state machine и Discard — не выполнялись/не реализованы.

---

## Stage 5 Closure Remediation — AUD-01–AUD-04

**Статус:** устранены четыре замечания независимого Stage 5 Final Closure Audit в разрешённом scope. Исторические Completion Reports не переписывались; новые команды/операции, изменения Recovery/Database/миграций/DTO/IPC protocol не вносились; commit/push/tag не выполнялись; Stage 6 не начат.

### AUD-01 — Design-freeze traceability

- Созданы самостоятельные traceability-документы:
  - [`docs/stage-5.0-final-architecture-contracts-freeze.md`](docs/stage-5.0-final-architecture-contracts-freeze.md)
  - [`docs/stage-5.2-architecture-contracts-design.md`](docs/stage-5.2-architecture-contracts-design.md)
- Документы разделяют `USER-APPROVED`, `DOCUMENTED`, `IMPLEMENTED` и `NOT TRACEABLE`, фиксируют только подтверждённые решения/контракты и явно отмечают, что отдельные исторические approval/freeze-артефакты Stage 5.0/5.2 и Hardening Design Addendum в репозитории отсутствуют (`NOT TRACEABLE`). Позднейшая реализация не представлена как предварительное утверждение; фиктивные ADR не создавались; `docs/adr/` отсутствует.
- Обновлены ссылки и фактический статус в `ARCHITECTURE.md` (раздел «Stage 5 design-freeze traceability»), `PROJECT_CONTEXT.md` и `PROGRESS.md`.
- Stage 5.2 зафиксирован с историческим `IPC_PROTOCOL_VERSION = 2` (текущий глобальный protocol — `4`), Discard 5.2.3 — deferred/NOT IMPLEMENTED, `TransactionBehavior` policy — Open, runtime — `UNVERIFIED`.

### AUD-02 — README IPC protocol

- `README.md`: заголовок раздела Stage 5.2 и текст о write commands обновлены: команды были введены в IPC protocol version 2, текущая глобальная версия — `4`; историческое описание Stage 5.2 отделено от актуальной версии.
- Подтверждение: `src-tauri/src/application/app_info.rs` содержит `IPC_PROTOCOL_VERSION = 4`; остальные активные упоминания в `README.md` соответствуют protocol 4 или явно историческим этапам (v2/v3).

### AUD-03 — History parser comment

- `src-tauri/src/infrastructure/git/history.rs` (`parse_history_log_output` comment): «exact nine fields» заменено на «exact ten fields (including the bounded commit body)». Parser logic, `LOG_FIELD_COUNT = 10`, формат Git output, лимиты и тесты не изменялись.

### AUD-04 — HEAD badge in CommitDetails

- `src/features/history/CommitDetails.tsx`: `HEAD` badge теперь рендерится независимо от наличия local refs внутри `styles.detailsRefs`; `No local refs at this commit` отображается при отсутствии refs; branch/tag badges сохранены; дублирование HEAD badge отсутствует. History DTO, snapshot semantics, backend и i18n keys не изменялись.
- Добавлен `src/features/history/CommitDetails.test.tsx` с четырьмя сценариями: HEAD + local refs; detached HEAD без local refs (HEAD badge + no-refs notice); non-HEAD без local refs (нет HEAD badge, есть no-refs notice); non-HEAD с local refs (нет HEAD badge, есть branch badge). Все сценарии проходят.

### AUD remediation checks

- `npm run typecheck` — exit 0.
- `npm run lint` — exit 0.
- `npm test -- --run` — exit 0; **26 test files / 199 tests passed**.
- `npm run build` — exit 0.
- `cargo fmt --all -- --check` — exit 0.
- `git diff --check` / `git diff --cached --check` — exit 0.
- Полный Rust test/build/clippy gate не перезапускался: Rust source change ограничен комментарием; Stage 5.4.1 полный Rust gate остаётся историческим зафиксированным результатом (401 unit + 24 integration). Runtime-проверки не выполнялись и остаются `UNVERIFIED`.
