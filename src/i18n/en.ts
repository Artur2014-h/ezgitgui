export const en = {
  'app.title': 'ezgitgui',
  'app.tagline': 'Local Git workspace',

  'nav.label': 'Primary navigation',
  'nav.appInfo': 'About',
  'nav.changes': 'Changes',
  'nav.history': 'History',
  'nav.operations': 'Git Operations',
  'nav.settings': 'Settings',

  'repository.label': 'Repository path',
  'repository.placeholder': 'C:\\path\\to\\repository',
  'repository.open': 'Open',
  'repository.active': 'Active repository: {path}',
  'repository.none': 'Repository: not selected',

  'operations.title': 'Git Operations',
  'operations.description':
    'Stage, unstage and commit selected repository changes through typed backend admission.',
  'operations.loadingStatus': 'Loading repository changes…',
  'operations.errorTitle': 'Could not load Git operations',
  'operations.noRepositoryTitle': 'No repository selected',
  'operations.noRepositoryDescription':
    'Enter a repository path in the top bar and choose Open to run Git operations.',
  'operations.emptyTitle': 'No changes to operate on',
  'operations.emptyDescription':
    'This repository has no staged, unstaged or untracked changes.',
  'operations.selectAll': 'Select all',
  'operations.admission.open': 'Writes are available for this repository.',
  'operations.admission.blocked':
    'Writes to this repository are temporarily blocked. Recovery verification is required.',
  'operations.admission.uncertain':
    'The previous write outcome could not be confirmed. Writes remain blocked until recovery verification.',
  'operations.admission.recovering':
    'A Git write operation is already running in this repository. Wait for it to finish.',
  'operations.admission.starting':
    'A Git write operation is starting in this repository. Wait for it to finish.',
  'operations.admission.closing':
    'Writes are unavailable while the application is shutting down.',
  'operations.recovery.issueKind.stage': 'Stage',
  'operations.recovery.issueKind.unstage': 'Unstage',
  'operations.recovery.issueKind.discard': 'Discard',
  'operations.recovery.issueKind.commit': 'Commit',
  'operations.recovery.issueKind.fetch': 'Fetch',
  'operations.recovery.issueKind.push': 'Push',
  'operations.recovery.issueKind.pull': 'Pull',
  'operations.recovery.action.resolveFor':
    'Inspect and resolve recovery: {kind}',
  'operations.recovery.action.inspecting': 'Inspecting repository…',
  'operations.recovery.status.resolved': 'Recovery entry resolved.',
  'operations.recovery.status.stillBlocked':
    'Recovery verification did not resolve the entry. The repository remains blocked.',
  'operations.recovery.status.uncertain':
    'Recovery resolution status could not be confirmed. Refresh the repository state before trying again.',
  'operations.recovery.reason.RECOVERY_ENTRY_NOT_FOUND':
    'The recovery entry is no longer pending.',
  'operations.recovery.reason.RECOVERY_ENTRY_INELIGIBLE':
    'This recovery entry is not eligible for manual resolution.',
  'operations.recovery.reason.RECOVERY_IDENTITY_MISMATCH':
    'The selected repository does not match the recovery entry identity.',
  'operations.recovery.reason.RECOVERY_WORKTREE_MISMATCH':
    'The selected worktree does not match the recovery entry identity.',
  'operations.recovery.reason.RECOVERY_BASELINE_MISMATCH':
    'The repository state no longer matches the stored recovery baseline.',
  'operations.recovery.reason.RECOVERY_EVIDENCE_INSUFFICIENT':
    'Available recovery evidence is insufficient for safe manual resolution.',
  'operations.recovery.reason.RECOVERY_LOCK_ARTIFACTS_PRESENT':
    'Repository lock artifacts are present. Remove them outside the application and inspect again.',
  'operations.recovery.reason.RECOVERY_INSPECTION_IN_PROGRESS':
    'A recovery inspection is already running for this repository.',
  'operations.recovery.reason.RECOVERY_RESOLUTION_UNCERTAIN':
    'The recovery resolution result could not be confirmed. The repository remains blocked until state is reconciled.',

  'shell.collapse': 'Collapse sidebar',
  'shell.expand': 'Expand sidebar',
  'shell.content': 'Main content',

  'status.ready': 'Local database ready',
  'status.version': 'App v{version}',
  'status.schema': 'Schema v{schema}',
  'status.section': 'Section: {section}',

  'states.loading': 'Loading…',
  'states.bootstrap': 'Starting ezgitgui…',
  'states.retry': 'Retry',
  'states.close': 'Close',
  'states.errorTitle': 'Something went wrong',
  'states.loadFailed': 'Failed to load application data.',

  'appInfo.title': 'Application information',
  'appInfo.description':
    'Runtime metadata reported by the local Rust backend over typed IPC.',
  'appInfo.name': 'Application',
  'appInfo.version': 'Version',
  'appInfo.ipc': 'IPC protocol',
  'appInfo.schema': 'Database schema',
  'appInfo.ipcValue': 'v{value}',

  'settings.title': 'Settings',
  'settings.description':
    'Settings are persisted locally in SQLite through the database actor.',
  'settings.locale.label': 'Language',
  'settings.locale.en': 'English',
  'settings.locale.ru': 'Русский',
  'settings.theme.label': 'Theme',
  'settings.theme.system': 'System',
  'settings.theme.light': 'Light',
  'settings.theme.dark': 'Dark',
  'settings.mode.label': 'Interface mode',
  'settings.mode.simple': 'Simple',
  'settings.mode.advanced': 'Advanced',
  'settings.save': 'Save settings',
  'settings.saving': 'Saving…',
  'settings.reset': 'Reset changes',
  'settings.saved': 'Settings saved.',
  'settings.unsaved': 'You have unsaved changes.',
  'settings.unsavedConfirm':
    'You have unsaved settings changes. Discard them and leave this section?',
  'settings.validation.locale': 'Choose a supported language.',
  'settings.validation.theme': 'Choose a supported theme.',
  'settings.validation.mode': 'Choose a supported mode.',
  'settings.loadFailed': 'Failed to load settings.',

  'notifications.saved': 'Settings saved successfully.',
  'notifications.saveFailed': 'Could not save settings.',

  'errors.requestFailed': 'The request could not be completed.',
  'errors.invalidResponse': 'The backend returned an unexpected response.',
  'errors.boundaryTitle': 'The interface hit an unexpected error.',
  'errors.boundaryDescription':
    'The error was reported to the local diagnostics channel. Reload the window to continue.',
  'errors.reload': 'Reload application',
  'errors.code': 'Error code: {code}',

  'changes.title': 'Changes',
  'changes.description':
    'Review staged, unstaged and untracked changes in the selected repository.',
  'changes.repositoryLabel': 'Repository path',
  'changes.repositoryPlaceholder': 'C:\\path\\to\\repository',
  'changes.repositoryLoad': 'Load',
  'changes.refresh': 'Refresh',
  'changes.modeLabel': 'Diff layout',
  'changes.modeUnified': 'Unified',
  'changes.modeSideBySide': 'Side-by-side',
  'changes.scopeLabel': 'Diff scope',
  'changes.scope.staged': 'Staged',
  'changes.scope.unstaged': 'Unstaged',
  'changes.scope.untracked': 'Untracked',
  'changes.status.none': 'Unchanged',
  'changes.status.modified': 'Modified',
  'changes.status.added': 'Added',
  'changes.status.deleted': 'Deleted',
  'changes.status.renamed': 'Renamed',
  'changes.status.copied': 'Copied',
  'changes.status.typeChanged': 'Type changed',
  'changes.status.unmerged': 'Unmerged',
  'changes.status.untracked': 'Untracked',
  'changes.listLabel': 'Changed files',
  'changes.fileStatus': '{scope}: {status}',
  'changes.noRepositoryTitle': 'No repository selected',
  'changes.noRepositoryDescription':
    'Enter a repository path in the top bar and choose Open to review changes.',
  'changes.emptyTitle': 'No changes',
  'changes.emptyDescription':
    'This repository has no staged, unstaged or untracked changes.',
  'changes.selectFileTitle': 'Select a file',
  'changes.selectFileDescription':
    'Choose a changed file to view its diff.',
  'changes.loadingStatus': 'Loading repository changes…',
  'changes.operationLoadingStatus': 'Loading changes…',
  'changes.operationRefreshingStatus': 'Refreshing changes…',
  'changes.operationLoadingDiff': 'Loading diff…',
  'changes.operationCancelling': 'Cancelling…',
  'changes.operationCancel': 'Cancel',
  'changes.operationCancelLabel': 'Cancel running operation',
  'changes.diff.loading': 'Loading diff…',
  'changes.diff.label': 'Diff for {path}',
  'changes.diff.panelLabel': 'Diff viewer',
  'changes.diff.old': 'Old',
  'changes.diff.new': 'New',
  'changes.diff.noNewline': '\\ No newline at end of file',
  'changes.diff.binaryTitle': 'Binary file',
  'changes.diff.binaryDescription':
    'This file is binary; textual diff is not available.',
  'changes.diff.empty': 'No textual changes to display.',
  'changes.diff.modeOnly': 'File mode changed; no textual content changes.',
  'changes.diff.modeChanged': 'Mode changed',
  'changes.diff.deleted': 'Deleted file',
  'changes.diff.binaryBadge': 'Binary',
  'changes.diff.additions': '+{count}',
  'changes.diff.deletions': '-{count}',
  'changes.diff.statsLabel': '{additions} additions, {deletions} deletions',
  'changes.diff.emptySide': 'No line',
  'changes.diff.hunkLabel': 'Hunk {index}',
  'changes.errorTitle': 'Could not load changes',
  'changes.diffErrorTitle': 'Could not load diff',
  'changes.selectForAction': 'Select {path} for a Git write operation',
  'changes.write.title': 'Local Git writes',
  'changes.write.selectedCount': '{count} selected',
  'changes.write.stageSelected': 'Stage selected',
  'changes.write.unstageSelected': 'Unstage selected',
  'changes.write.commitMessage': 'Commit message',
  'changes.write.commitPlaceholder': 'Describe the staged changes',
  'changes.write.messageBytes': '{count} / 65536 bytes',
  'changes.write.commitConfirm':
    'I confirm that only already staged changes will be committed.',
  'changes.write.commitStaged': 'Commit staged ({count})',
  'changes.write.operationState': 'Operation state: {state}',
  'changes.write.result':
    'Outcome: {outcome}. Changed paths: {changed}. Unchanged paths: {unchanged}.',
  'changes.write.recoveryRequired':
    'Recovery verification is required. Do not retry automatically.',
  'changes.write.selectionHint': 'Staged files in this change list: {staged}',
  'changes.write.noSelection': 'No files selected for write operations.',
  'changes.write.removeSelection': 'Remove {path} from selection',
  'changes.writeErrors.default': 'The write operation could not be completed.',
  'changes.writeErrors.WRITE_REQUEST_INVALID': 'The write request is invalid.',
  'changes.writeErrors.WRITE_SNAPSHOT_STALE':
    'The repository changed. Refresh changes and try again.',
  'changes.writeErrors.WRITE_SNAPSHOT_UNAVAILABLE':
    'The repository snapshot could not be read safely.',
  'changes.writeErrors.REPOSITORY_WRITE_IN_PROGRESS':
    'Another write operation is already active for this repository.',
  'changes.writeErrors.REPOSITORY_RECOVERY_BLOCKED':
    'Writes to this repository are temporarily blocked. Recovery verification is required.',
  'changes.writeErrors.REPOSITORY_ADMISSION_UNCERTAIN':
    'The previous write outcome could not be confirmed. Writes remain blocked until recovery verification.',
  'changes.writeErrors.RECOVERY_INSPECTION_IN_PROGRESS':
    'A manual recovery inspection is already running for this repository.',
  'changes.writeErrors.REPOSITORY_LOCKED':
    'Repository lock artifacts are present and are not removed automatically.',
  'changes.writeErrors.WRITE_OUTCOME_UNCONFIRMED':
    'The write outcome could not be confirmed; recovery verification is required.',
  'changes.writeErrors.UNMERGED_PATH_UNSUPPORTED':
    'Unmerged paths are not supported.',
  'changes.writeErrors.UNSUPPORTED_PATH_KIND':
    'The selected path has an unsupported file type.',
  'changes.writeErrors.UNBORN_HEAD_UNSTAGE_UNSUPPORTED':
    'Unstaging is not supported before the first commit.',
  'changes.writeErrors.NOTHING_TO_STAGE': 'No selected file has changes to stage.',
  'changes.writeErrors.NOTHING_TO_UNSTAGE':
    'No selected file has staged changes to unstage.',
  'changes.writeErrors.NOTHING_TO_COMMIT': 'There are no staged changes to commit.',
  'changes.writeErrors.COMMIT_MESSAGE_INVALID':
    'Enter a non-empty message under 64 KiB without NUL characters.',
  'changes.writeErrors.GIT_REPOSITORY_INVALID':
    'The repository identity could not be validated.',
  'changes.writeErrors.GIT_EXECUTABLE_NOT_FOUND':
    'Git is not installed or could not be found.',
  'changes.writeErrors.GIT_CANCELLED': 'The Git write operation was cancelled.',
  'changes.errors.default': 'The changes request could not be completed.',
  'changes.errors.VALIDATION_ERROR': 'The changes request is invalid.',
  'changes.errors.GIT_REPOSITORY_NOT_FOUND':
    'The repository could not be found.',
  'changes.errors.GIT_REPOSITORY_INVALID':
    'The repository path is not a valid Git repository.',
  'changes.errors.GIT_EXECUTABLE_NOT_FOUND':
    'Git is not installed or could not be found.',
  'changes.errors.GIT_EXECUTION_FAILED':
    'The Git operation could not be completed.',
  'changes.errors.GIT_TIMEOUT': 'The Git operation timed out.',
  'changes.errors.GIT_CANCELLED': 'The Git operation was cancelled.',
  'changes.errors.GIT_OUTPUT_INVALID': 'The Git output could not be read.',
  'changes.errors.GIT_UNSUPPORTED_ENCODING':
    'A file name uses an unsupported encoding.',
  'changes.errors.GIT_PATH_INVALID': 'The repository path is invalid.',
  'changes.errors.GIT_DIFF_TOO_LARGE': 'The diff is too large to display.',
  'changes.errors.GIT_FILE_TOO_LARGE': 'The file is too large to display.',
  'changes.errors.OPERATION_NOT_FOUND':
    'The operation is no longer available.',
  'changes.errors.OPERATION_ALREADY_FINISHED':
    'The operation has already finished.',
  'changes.errors.TOO_MANY_OPERATIONS':
    'Too many Git operations are running. Try again.',
  'changes.errors.INTERNAL_ERROR': 'An unexpected error occurred.',

  'history.title': 'History',
  'history.description':
    'Browse local commits and their graph metadata without changing the repository.',
  'history.noRepositoryTitle': 'No repository selected',
  'history.noRepositoryDescription':
    'Enter a repository path in the top bar and choose Open to browse local history.',
  'history.filter.label': 'History filter',
  'history.filter.head': 'HEAD',
  'history.search.label': 'Search history',
  'history.search.placeholder': 'Message, body or author',
  'history.search.submit': 'Search',
  'history.search.clear': 'Clear',
  'history.path.label': 'History path',
  'history.path.placeholder': 'src/file.ts',
  'history.path.submit': 'Filter path',
  'history.path.clear': 'Clear',
  'history.diff.title': 'Commit diff',
  'history.diff.loading': 'Loading commit diff…',
  'history.diff.empty': 'No changes in this commit.',
  'history.diff.binary': 'Binary',
  'history.diff.modeChanged': 'Mode changed',
  'history.diff.cancelLabel': 'Cancel commit diff operation',
  'history.diff.idle': 'Select a commit',
  'history.details.body': 'Body',
  'history.filter.allLocalRefs': 'All local refs',
  'history.filter.branches': 'Branches',
  'history.filter.tags': 'Tags',
  'history.filter.branchSelect': 'Local branch',
  'history.filter.tagSelect': 'Local tag',
  'history.filter.selectPlaceholder': 'Select a ref',
  'history.refresh': 'Refresh',
  'history.loadingStatus': 'Loading local history…',
  'history.loadingMore': 'Loading more commits…',
  'history.cancelling': 'Cancelling…',
  'history.cancel': 'Cancel',
  'history.cancelLabel': 'Cancel running history operation',
  'history.listLabel': 'Local commits',
  'history.commitCount': '{count} loaded',
  'history.loadMore': 'Load more',
  'history.limitReached':
    'The loaded commit limit (2000) was reached. Narrow the filter to inspect further history.',
  'history.emptyTitle': 'No commits found',
  'history.emptyDescription':
    'No local commits match the selected history filter.',
  'history.errorTitle': 'Could not load history',
  'history.loadMoreErrorTitle': 'Could not load more commits',
  'history.retry': 'Try again',
  'history.details.title': 'Commit details',
  'history.details.emptyTitle': 'Select a commit',
  'history.details.emptyDescription':
    'Choose a commit to inspect its metadata.',
  'history.details.oid': 'Commit OID',
  'history.details.parents': 'Parents',
  'history.details.noParents': 'No parents (root commit)',
  'history.details.author': 'Author',
  'history.details.committer': 'Committer',
  'history.details.authorDate': 'Authored',
  'history.details.committerDate': 'Committed',
  'history.details.subject': 'Subject',
  'history.details.refs': 'Refs',
  'history.details.noRefs': 'No local refs at this commit',
  'history.details.metadataOnly':
    'Read-only commit metadata only; diffs and patches are not loaded.',
  'history.refKind.branch': 'Branch',
  'history.refKind.tag': 'Tag',
  'history.headMarker': 'HEAD',
  'history.errors.default': 'The history request could not be completed.',
  'history.errors.VALIDATION_ERROR': 'The history request is invalid.',
  'history.errors.GIT_REPOSITORY_NOT_FOUND':
    'The repository could not be found.',
  'history.errors.GIT_REPOSITORY_INVALID':
    'The repository path is not a valid Git repository.',
  'history.errors.GIT_EXECUTABLE_NOT_FOUND':
    'Git is not installed or could not be found.',
  'history.errors.GIT_EXECUTION_FAILED':
    'The Git operation could not be completed.',
  'history.errors.GIT_TIMEOUT': 'The Git operation timed out.',
  'history.errors.GIT_CANCELLED': 'The Git history operation was cancelled.',
  'history.errors.GIT_OUTPUT_INVALID':
    'The Git history output could not be read.',
  'history.errors.GIT_PATH_INVALID': 'The repository path is invalid.',
  'history.errors.GIT_OUTPUT_TOO_LARGE':
    'The Git history output exceeds the allowed size.',
  'history.errors.OPERATION_NOT_FOUND':
    'The operation is no longer available.',
  'history.errors.OPERATION_ALREADY_FINISHED':
    'The operation has already finished.',
  'history.errors.TOO_MANY_OPERATIONS':
    'Too many Git operations are running. Try again.',
  'history.errors.INTERNAL_ERROR': 'An unexpected error occurred.',
  'history.errors.HISTORY_REQUEST_INVALID': 'The history request is invalid.',
  'history.errors.HISTORY_SNAPSHOT_NOT_FOUND':
    'The history snapshot was not found. Refresh the list.',
  'history.errors.HISTORY_SNAPSHOT_EXPIRED':
    'The history snapshot expired. Refresh the list to continue.',
  'history.errors.HISTORY_CURSOR_INVALID':
    'The history cursor is invalid. Refresh the list.',
  'history.errors.HISTORY_SNAPSHOT_STALE':
    'Repository refs changed while reading history. Refresh the list.',
  'history.errors.HISTORY_REF_NOT_FOUND':
    'The selected local ref was not found.',
  'history.errors.HISTORY_TOO_MANY_REFS':
    'The repository has too many local refs to browse history.',
} as const;

export type I18nKey = keyof typeof en;
