import type { I18nKey } from './en';

export const ru: Record<I18nKey, string> = {
  'app.title': 'ezgitgui',
  'app.tagline': 'Локальное рабочее пространство Git',

  'nav.label': 'Основная навигация',
  'nav.appInfo': 'О приложении',
  'nav.changes': 'Изменения',
  'nav.history': 'История',
  'nav.operations': 'Git-операции',
  'nav.settings': 'Настройки',

  'repository.label': 'Путь к репозиторию',
  'repository.placeholder': 'C:\\путь\\к\\репозиторию',
  'repository.open': 'Открыть',
  'repository.active': 'Активный репозиторий: {path}',
  'repository.none': 'Репозиторий: не выбран',

  'operations.title': 'Git-операции',
  'operations.description':
    'Индексация, удаление из индекса и коммит выбранных изменений через типизированный backend.',
  'operations.loadingStatus': 'Загрузка изменений репозитория…',
  'operations.errorTitle': 'Не удалось загрузить Git-операции',
  'operations.noRepositoryTitle': 'Репозиторий не выбран',
  'operations.noRepositoryDescription':
    'Введите путь к репозиторию в верхней панели и нажмите «Открыть».',
  'operations.emptyTitle': 'Нет изменений для операций',
  'operations.emptyDescription':
    'В этом репозитории нет проиндексированных, неиндексированных или неотслеживаемых изменений.',
  'operations.selectAll': 'Выбрать все',
  'operations.admission.open': 'Запись в этот репозиторий доступна.',
  'operations.admission.blocked':
    'Запись в этом репозитории временно заблокирована. Требуется проверка состояния восстановления (Recovery).',
  'operations.admission.uncertain':
    'Результат предыдущей записи не подтверждён. Запись остаётся заблокированной до проверки восстановления (Recovery).',
  'operations.admission.recovering':
    'В этом репозитории уже выполняется операция записи Git. Дождитесь её завершения.',
  'operations.admission.starting':
    'В этом репозитории запускается операция записи Git. Дождитесь её завершения.',
  'operations.admission.closing':
    'Запись недоступна, пока приложение завершает работу.',
  'operations.recovery.issueKind.stage': 'Индексация',
  'operations.recovery.issueKind.unstage': 'Удаление из индекса',
  'operations.recovery.issueKind.discard': 'Discard',
  'operations.recovery.issueKind.commit': 'Коммит',
  'operations.recovery.issueKind.fetch': 'Fetch',
  'operations.recovery.issueKind.push': 'Push',
  'operations.recovery.issueKind.pull': 'Pull',
  'operations.recovery.action.resolveFor':
    'Проверить и разрешить восстановление: {kind}',
  'operations.recovery.action.inspecting': 'Проверка репозитория…',
  'operations.recovery.status.resolved': 'Запись восстановления разрешена.',
  'operations.recovery.status.stillBlocked':
    'Проверка не разрешила запись. Репозиторий остаётся заблокированным.',
  'operations.recovery.status.uncertain':
    'Не удалось подтвердить результат разрешения восстановления. Обновите состояние репозитория перед повторной попыткой.',
  'operations.recovery.reason.RECOVERY_ENTRY_NOT_FOUND':
    'Запись восстановления больше не ожидает разрешения.',
  'operations.recovery.reason.RECOVERY_ENTRY_INELIGIBLE':
    'Эта запись восстановления не подходит для ручного разрешения.',
  'operations.recovery.reason.RECOVERY_IDENTITY_MISMATCH':
    'Выбранный репозиторий не соответствует идентификатору записи восстановления.',
  'operations.recovery.reason.RECOVERY_WORKTREE_MISMATCH':
    'Выбранный worktree не соответствует идентификатору записи восстановления.',
  'operations.recovery.reason.RECOVERY_BASELINE_MISMATCH':
    'Текущее состояние репозитория больше не совпадает с сохранённым baseline восстановления.',
  'operations.recovery.reason.RECOVERY_EVIDENCE_INSUFFICIENT':
    'Доступных доказательств восстановления недостаточно для безопасного ручного разрешения.',
  'operations.recovery.reason.RECOVERY_LOCK_ARTIFACTS_PRESENT':
    'Обнаружены lock-файлы репозитория. Удалите их вне приложения и повторите проверку.',
  'operations.recovery.reason.RECOVERY_INSPECTION_IN_PROGRESS':
    'Для этого репозитория уже выполняется проверка восстановления.',
  'operations.recovery.reason.RECOVERY_RESOLUTION_UNCERTAIN':
    'Не удалось подтвердить результат разрешения восстановления. Репозиторий остаётся заблокированным до сверки состояния.',

  'shell.collapse': 'Свернуть боковую панель',
  'shell.expand': 'Развернуть боковую панель',
  'shell.content': 'Основное содержимое',

  'status.ready': 'Локальная база данных готова',
  'status.version': 'Версия {version}',
  'status.schema': 'Схема v{schema}',
  'status.section': 'Раздел: {section}',

  'states.loading': 'Загрузка…',
  'states.bootstrap': 'Запуск ezgitgui…',
  'states.retry': 'Повторить',
  'states.close': 'Закрыть',
  'states.errorTitle': 'Что-то пошло не так',
  'states.loadFailed': 'Не удалось загрузить данные приложения.',

  'appInfo.title': 'Информация о приложении',
  'appInfo.description':
    'Сведения о среде выполнения, полученные от локального Rust backend по типизированному IPC.',
  'appInfo.name': 'Приложение',
  'appInfo.version': 'Версия',
  'appInfo.ipc': 'Протокол IPC',
  'appInfo.schema': 'Схема базы данных',
  'appInfo.ipcValue': 'v{value}',

  'settings.title': 'Настройки',
  'settings.description':
    'Настройки сохраняются локально в SQLite через database actor.',
  'settings.locale.label': 'Язык',
  'settings.locale.en': 'English',
  'settings.locale.ru': 'Русский',
  'settings.theme.label': 'Тема',
  'settings.theme.system': 'Системная',
  'settings.theme.light': 'Светлая',
  'settings.theme.dark': 'Тёмная',
  'settings.mode.label': 'Режим интерфейса',
  'settings.mode.simple': 'Простой',
  'settings.mode.advanced': 'Расширенный',
  'settings.save': 'Сохранить настройки',
  'settings.saving': 'Сохранение…',
  'settings.reset': 'Сбросить изменения',
  'settings.saved': 'Настройки сохранены.',
  'settings.unsaved': 'Есть несохранённые изменения.',
  'settings.unsavedConfirm':
    'Есть несохранённые изменения настроек. Сбросить их и покинуть раздел?',
  'settings.validation.locale': 'Выберите поддерживаемый язык.',
  'settings.validation.theme': 'Выберите поддерживаемую тему.',
  'settings.validation.mode': 'Выберите поддерживаемый режим.',
  'settings.loadFailed': 'Не удалось загрузить настройки.',

  'notifications.saved': 'Настройки успешно сохранены.',
  'notifications.saveFailed': 'Не удалось сохранить настройки.',

  'errors.requestFailed': 'Не удалось выполнить запрос.',
  'errors.invalidResponse': 'Backend вернул неожиданный ответ.',
  'errors.boundaryTitle': 'В интерфейсе произошла непредвиденная ошибка.',
  'errors.boundaryDescription':
    'Ошибка отправлена в локальный канал диагностики. Перезагрузите окно, чтобы продолжить.',
  'errors.reload': 'Перезагрузить приложение',
  'errors.code': 'Код ошибки: {code}',

  'changes.title': 'Изменения',
  'changes.description':
    'Просматривайте индексированные, неиндексированные и неотслеживаемые изменения выбранного репозитория.',
  'changes.repositoryLabel': 'Путь к репозиторию',
  'changes.repositoryPlaceholder': 'C:\\путь\\к\\репозиторию',
  'changes.repositoryLoad': 'Открыть',
  'changes.refresh': 'Обновить',
  'changes.modeLabel': 'Режим просмотра diff',
  'changes.modeUnified': 'Общий',
  'changes.modeSideBySide': 'Рядом',
  'changes.scopeLabel': 'Область diff',
  'changes.scope.staged': 'Индексировано',
  'changes.scope.unstaged': 'Неиндексировано',
  'changes.scope.untracked': 'Неотслеживается',
  'changes.status.none': 'Без изменений',
  'changes.status.modified': 'Изменён',
  'changes.status.added': 'Добавлен',
  'changes.status.deleted': 'Удалён',
  'changes.status.renamed': 'Переименован',
  'changes.status.copied': 'Скопирован',
  'changes.status.typeChanged': 'Тип изменён',
  'changes.status.unmerged': 'Не разрешён конфликт',
  'changes.status.untracked': 'Неотслеживаемый',
  'changes.listLabel': 'Изменённые файлы',
  'changes.fileStatus': '{scope}: {status}',
  'changes.noRepositoryTitle': 'Репозиторий не выбран',
  'changes.noRepositoryDescription':
    'Введите путь к репозиторию в верхней панели и нажмите «Открыть» для просмотра изменений.',
  'changes.emptyTitle': 'Изменений нет',
  'changes.emptyDescription':
    'В репозитории нет индексированных, неиндексированных или неотслеживаемых изменений.',
  'changes.selectFileTitle': 'Выберите файл',
  'changes.selectFileDescription':
    'Выберите изменённый файл, чтобы просмотреть его diff.',
  'changes.loadingStatus': 'Загрузка изменений репозитория…',
  'changes.operationLoadingStatus': 'Загрузка изменений…',
  'changes.operationRefreshingStatus': 'Обновление изменений…',
  'changes.operationLoadingDiff': 'Загрузка diff…',
  'changes.operationCancelling': 'Отмена…',
  'changes.operationCancel': 'Отменить',
  'changes.operationCancelLabel': 'Отменить выполняемую операцию',
  'changes.diff.loading': 'Загрузка diff…',
  'changes.diff.label': 'Diff для {path}',
  'changes.diff.panelLabel': 'Просмотр diff',
  'changes.diff.old': 'Старая версия',
  'changes.diff.new': 'Новая версия',
  'changes.diff.noNewline': '\\ Нет новой строки в конце файла',
  'changes.diff.binaryTitle': 'Бинарный файл',
  'changes.diff.binaryDescription':
    'Это бинарный файл; текстовый diff недоступен.',
  'changes.diff.empty': 'Нет текстовых изменений для отображения.',
  'changes.diff.modeOnly':
    'Режим файла изменён; текстовых изменений содержимого нет.',
  'changes.diff.modeChanged': 'Режим изменён',
  'changes.diff.deleted': 'Удалённый файл',
  'changes.diff.binaryBadge': 'Бинарный',
  'changes.diff.additions': '+{count}',
  'changes.diff.deletions': '-{count}',
  'changes.diff.statsLabel': 'Добавлений: {additions}, удалений: {deletions}',
  'changes.diff.emptySide': 'Нет строки',
  'changes.diff.hunkLabel': 'Фрагмент {index}',
  'changes.errorTitle': 'Не удалось загрузить изменения',
  'changes.diffErrorTitle': 'Не удалось загрузить diff',
  'changes.selectForAction':
    'Выбрать {path} для операции записи Git',
  'changes.write.title': 'Локальные операции записи Git',
  'changes.write.selectedCount': 'Выбрано: {count}',
  'changes.write.stageSelected': 'Индексировать выбранные',
  'changes.write.unstageSelected': 'Убрать из индекса выбранные',
  'changes.write.commitMessage': 'Сообщение коммита',
  'changes.write.commitPlaceholder': 'Опишите проиндексированные изменения',
  'changes.write.messageBytes': '{count} / 65536 байт',
  'changes.write.commitConfirm':
    'Подтверждаю: будет создан коммит только из уже проиндексированных изменений.',
  'changes.write.commitStaged': 'Создать коммит ({count})',
  'changes.write.operationState': 'Состояние операции: {state}',
  'changes.write.result':
    'Результат: {outcome}. Изменено путей: {changed}. Без изменений: {unchanged}.',
  'changes.write.recoveryRequired':
    'Требуется проверка recovery. Не повторяйте операцию автоматически.',
  'changes.write.selectionHint':
    'Проиндексированных файлов в списке изменений: {staged}',
  'changes.write.noSelection': 'Файлы для операций записи не выбраны.',
  'changes.write.removeSelection': 'Убрать {path} из выбора',
  'changes.writeErrors.default': 'Не удалось выполнить операцию записи.',
  'changes.writeErrors.WRITE_REQUEST_INVALID': 'Запрос записи некорректен.',
  'changes.writeErrors.WRITE_SNAPSHOT_STALE':
    'Репозиторий изменился. Обновите изменения и повторите попытку.',
  'changes.writeErrors.WRITE_SNAPSHOT_UNAVAILABLE':
    'Не удалось безопасно прочитать снимок состояния репозитория.',
  'changes.writeErrors.REPOSITORY_WRITE_IN_PROGRESS':
    'Для этого репозитория уже выполняется операция записи.',
  'changes.writeErrors.REPOSITORY_RECOVERY_BLOCKED':
    'Запись в этом репозитории временно заблокирована. Требуется проверка состояния восстановления (Recovery).',
  'changes.writeErrors.REPOSITORY_ADMISSION_UNCERTAIN':
    'Результат предыдущей записи не подтверждён. Запись остаётся заблокированной до проверки восстановления (Recovery).',
  'changes.writeErrors.RECOVERY_INSPECTION_IN_PROGRESS':
    'Для этого репозитория уже выполняется ручная проверка восстановления.',
  'changes.writeErrors.REPOSITORY_LOCKED':
    'Обнаружены lock-файлы репозитория; они не удаляются автоматически.',
  'changes.writeErrors.WRITE_OUTCOME_UNCONFIRMED':
    'Результат записи не подтверждён; требуется проверка recovery.',
  'changes.writeErrors.UNMERGED_PATH_UNSUPPORTED':
    'Неразрешённые конфликтные пути не поддерживаются.',
  'changes.writeErrors.UNSUPPORTED_PATH_KIND':
    'Выбранный путь имеет неподдерживаемый тип файла.',
  'changes.writeErrors.UNBORN_HEAD_UNSTAGE_UNSUPPORTED':
    'Удаление из индекса недоступно до первого коммита.',
  'changes.writeErrors.NOTHING_TO_STAGE':
    'У выбранных файлов нет изменений для индексации.',
  'changes.writeErrors.NOTHING_TO_UNSTAGE':
    'У выбранных файлов нет проиндексированных изменений.',
  'changes.writeErrors.NOTHING_TO_COMMIT':
    'Нет проиндексированных изменений для коммита.',
  'changes.writeErrors.COMMIT_MESSAGE_INVALID':
    'Введите непустое сообщение до 64 КиБ без NUL-символов.',
  'changes.writeErrors.GIT_REPOSITORY_INVALID':
    'Не удалось проверить идентификатор репозитория.',
  'changes.writeErrors.GIT_EXECUTABLE_NOT_FOUND':
    'Git не установлен или не найден.',
  'changes.writeErrors.GIT_CANCELLED': 'Операция записи Git отменена.',
  'changes.errors.default': 'Не удалось выполнить запрос изменений.',
  'changes.errors.VALIDATION_ERROR': 'Запрос изменений некорректен.',
  'changes.errors.GIT_REPOSITORY_NOT_FOUND': 'Репозиторий не найден.',
  'changes.errors.GIT_REPOSITORY_INVALID':
    'Указанный путь не является корректным Git-репозиторием.',
  'changes.errors.GIT_EXECUTABLE_NOT_FOUND':
    'Git не установлен или не найден.',
  'changes.errors.GIT_EXECUTION_FAILED':
    'Не удалось выполнить операцию Git.',
  'changes.errors.GIT_TIMEOUT': 'Операция Git превысила лимит времени.',
  'changes.errors.GIT_CANCELLED': 'Операция Git отменена.',
  'changes.errors.GIT_OUTPUT_INVALID':
    'Не удалось прочитать вывод Git.',
  'changes.errors.GIT_UNSUPPORTED_ENCODING':
    'Имя файла использует неподдерживаемую кодировку.',
  'changes.errors.GIT_PATH_INVALID': 'Путь к репозиторию некорректен.',
  'changes.errors.GIT_DIFF_TOO_LARGE':
    'Diff слишком большой для отображения.',
  'changes.errors.GIT_FILE_TOO_LARGE':
    'Файл слишком большой для отображения.',
  'changes.errors.OPERATION_NOT_FOUND':
    'Операция больше недоступна.',
  'changes.errors.OPERATION_ALREADY_FINISHED':
    'Операция уже завершена.',
  'changes.errors.TOO_MANY_OPERATIONS':
    'Выполняется слишком много операций Git. Повторите попытку.',
  'changes.errors.INTERNAL_ERROR': 'Произошла непредвиденная ошибка.',

  'history.title': 'История',
  'history.description':
    'Просмотр локальных коммитов и графа без изменения репозитория.',
  'history.noRepositoryTitle': 'Репозиторий не выбран',
  'history.noRepositoryDescription':
    'Укажите путь к репозиторию в верхней панели и нажмите «Открыть», чтобы просмотреть локальную историю.',
  'history.filter.label': 'Фильтр истории',
  'history.filter.head': 'HEAD',
  'history.search.label': 'Поиск по истории',
  'history.search.placeholder': 'Сообщение, описание или автор',
  'history.search.submit': 'Найти',
  'history.search.clear': 'Очистить',
  'history.path.label': 'Путь в истории',
  'history.path.placeholder': 'src/file.ts',
  'history.path.submit': 'Фильтр пути',
  'history.path.clear': 'Очистить',
  'history.diff.title': 'Diff коммита',
  'history.diff.loading': 'Загрузка diff коммита…',
  'history.diff.empty': 'В этом коммите нет изменений.',
  'history.diff.binary': 'Бинарный файл',
  'history.diff.modeChanged': 'Изменён режим',
  'history.diff.cancelLabel': 'Отменить операцию diff коммита',
  'history.diff.idle': 'Выберите коммит',
  'history.details.body': 'Описание',
  'history.filter.allLocalRefs': 'Все локальные ссылки',
  'history.filter.branches': 'Ветки',
  'history.filter.tags': 'Теги',
  'history.filter.branchSelect': 'Локальная ветка',
  'history.filter.tagSelect': 'Локальный тег',
  'history.filter.selectPlaceholder': 'Выберите ссылку',
  'history.refresh': 'Обновить',
  'history.loadingStatus': 'Загрузка локальной истории…',
  'history.loadingMore': 'Загрузка следующих коммитов…',
  'history.cancelling': 'Отмена…',
  'history.cancel': 'Отмена',
  'history.cancelLabel': 'Отменить текущую операцию истории',
  'history.listLabel': 'Локальные коммиты',
  'history.commitCount': 'Загружено: {count}',
  'history.loadMore': 'Загрузить ещё',
  'history.limitReached':
    'Достигнут предел загруженных коммитов (2000). Уточните фильтр, чтобы продолжить просмотр.',
  'history.emptyTitle': 'Коммиты не найдены',
  'history.emptyDescription':
    'Нет локальных коммитов, соответствующих выбранному фильтру.',
  'history.errorTitle': 'Не удалось загрузить историю',
  'history.loadMoreErrorTitle': 'Не удалось загрузить следующие коммиты',
  'history.retry': 'Повторить',
  'history.details.title': 'Сведения о коммите',
  'history.details.emptyTitle': 'Выберите коммит',
  'history.details.emptyDescription':
    'Выберите коммит, чтобы просмотреть его метаданные.',
  'history.details.oid': 'OID коммита',
  'history.details.parents': 'Родители',
  'history.details.noParents': 'Нет родителей (корневой коммит)',
  'history.details.author': 'Автор',
  'history.details.committer': 'Коммиттер',
  'history.details.authorDate': 'Дата авторства',
  'history.details.committerDate': 'Дата коммита',
  'history.details.subject': 'Тема',
  'history.details.refs': 'Ссылки',
  'history.details.noRefs': 'На этом коммите нет локальных ссылок',
  'history.details.metadataOnly':
    'Только метаданные коммита в режиме чтения; diff и патчи не загружаются.',
  'history.refKind.branch': 'Ветка',
  'history.refKind.tag': 'Тег',
  'history.headMarker': 'HEAD',
  'history.errors.default': 'Не удалось выполнить запрос истории.',
  'history.errors.VALIDATION_ERROR': 'Запрос истории некорректен.',
  'history.errors.GIT_REPOSITORY_NOT_FOUND': 'Репозиторий не найден.',
  'history.errors.GIT_REPOSITORY_INVALID':
    'Указанный путь не является корректным Git-репозиторием.',
  'history.errors.GIT_EXECUTABLE_NOT_FOUND':
    'Git не установлен или не найден.',
  'history.errors.GIT_EXECUTION_FAILED':
    'Не удалось выполнить операцию Git.',
  'history.errors.GIT_TIMEOUT':
    'Операция Git превысила лимит времени.',
  'history.errors.GIT_CANCELLED': 'Операция истории Git отменена.',
  'history.errors.GIT_OUTPUT_INVALID':
    'Не удалось корректно прочитать вывод Git.',
  'history.errors.GIT_PATH_INVALID': 'Путь к репозиторию некорректен.',
  'history.errors.GIT_OUTPUT_TOO_LARGE':
    'Вывод истории Git превышает допустимый размер.',
  'history.errors.OPERATION_NOT_FOUND': 'Операция больше недоступна.',
  'history.errors.OPERATION_ALREADY_FINISHED': 'Операция уже завершена.',
  'history.errors.TOO_MANY_OPERATIONS':
    'Выполняется слишком много операций Git. Повторите попытку.',
  'history.errors.INTERNAL_ERROR': 'Произошла непредвиденная ошибка.',
  'history.errors.HISTORY_REQUEST_INVALID': 'Запрос истории некорректен.',
  'history.errors.HISTORY_SNAPSHOT_NOT_FOUND':
    'Снимок истории не найден. Обновите список.',
  'history.errors.HISTORY_SNAPSHOT_EXPIRED':
    'Снимок истории устарел. Обновите список, чтобы продолжить.',
  'history.errors.HISTORY_CURSOR_INVALID':
    'Недопустимый курсор истории. Обновите список.',
  'history.errors.HISTORY_SNAPSHOT_STALE':
    'Ссылки репозитория изменились во время чтения истории. Обновите список.',
  'history.errors.HISTORY_REF_NOT_FOUND':
    'Выбранная локальная ссылка не найдена.',
  'history.errors.HISTORY_TOO_MANY_REFS':
    'В репозитории слишком много локальных ссылок для просмотра истории.',
};
