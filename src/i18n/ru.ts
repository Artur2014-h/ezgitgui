import type { I18nKey } from './en';

export const ru: Record<I18nKey, string> = {
  'app.title': 'ezgitgui',
  'app.tagline': 'Локальное рабочее пространство Git',

  'nav.label': 'Основная навигация',
  'nav.appInfo': 'О приложении',
  'nav.changes': 'Изменения',
  'nav.settings': 'Настройки',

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
    'Укажите путь к репозиторию и нажмите «Открыть», чтобы просмотреть изменения.',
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
};
