import type { Translate } from '../../i18n';
import type { I18nKey } from '../../i18n/en';
import type {
  AppError,
  ChangedFileDto,
  ChangeStatusDto,
  DiffScopeDto,
  OperationStatusDto,
} from '../../types/ipc';

const SCOPE_ORDER: readonly DiffScopeDto[] = [
  'staged',
  'unstaged',
  'untracked',
];

export interface FileStatusBadge {
  scope: DiffScopeDto;
  status: ChangeStatusDto;
}

export function availableScopes(file: ChangedFileDto): DiffScopeDto[] {
  const scopes = new Set<DiffScopeDto>();
  if (file.indexStatus !== 'none') {
    scopes.add('staged');
  }
  if (file.worktreeStatus === 'untracked') {
    scopes.add('untracked');
  } else if (file.worktreeStatus !== 'none') {
    scopes.add('unstaged');
  }
  return SCOPE_ORDER.filter((scope) => scopes.has(scope));
}

export function defaultScope(file: ChangedFileDto): DiffScopeDto | null {
  const scopes = availableScopes(file);
  if (scopes.includes('unstaged')) {
    return 'unstaged';
  }
  if (scopes.includes('staged')) {
    return 'staged';
  }
  if (scopes.includes('untracked')) {
    return 'untracked';
  }
  return null;
}

export function fileStatusBadges(file: ChangedFileDto): FileStatusBadge[] {
  const badges: FileStatusBadge[] = [];
  if (file.indexStatus !== 'none') {
    badges.push({ scope: 'staged', status: file.indexStatus });
  }
  if (file.worktreeStatus === 'untracked') {
    badges.push({ scope: 'untracked', status: 'untracked' });
  } else if (file.worktreeStatus !== 'none') {
    badges.push({ scope: 'unstaged', status: file.worktreeStatus });
  }
  return badges;
}

export function basename(path: string): string {
  const index = path.lastIndexOf('/');
  return index === -1 ? path : path.slice(index + 1) || path;
}

export function statusLabelKey(status: ChangeStatusDto): I18nKey {
  switch (status) {
    case 'none':
      return 'changes.status.none';
    case 'modified':
      return 'changes.status.modified';
    case 'added':
      return 'changes.status.added';
    case 'deleted':
      return 'changes.status.deleted';
    case 'renamed':
      return 'changes.status.renamed';
    case 'copied':
      return 'changes.status.copied';
    case 'typeChanged':
      return 'changes.status.typeChanged';
    case 'unmerged':
      return 'changes.status.unmerged';
    case 'untracked':
      return 'changes.status.untracked';
  }
}

export function scopeLabelKey(scope: DiffScopeDto): I18nKey {
  switch (scope) {
    case 'staged':
      return 'changes.scope.staged';
    case 'unstaged':
      return 'changes.scope.unstaged';
    case 'untracked':
      return 'changes.scope.untracked';
  }
}

export function statusShortLabel(status: ChangeStatusDto): string {
  switch (status) {
    case 'none':
      return '·';
    case 'modified':
      return 'M';
    case 'added':
      return 'A';
    case 'deleted':
      return 'D';
    case 'renamed':
      return 'R';
    case 'copied':
      return 'C';
    case 'typeChanged':
      return 'T';
    case 'unmerged':
      return 'U';
    case 'untracked':
      return '?';
  }
}

export function isOperationActive(
  state: OperationStatusDto | null | undefined,
): boolean {
  return state === 'running' || state === 'cancelling';
}

const CHANGE_ERROR_KEYS: Record<string, I18nKey> = {
  VALIDATION_ERROR: 'changes.errors.VALIDATION_ERROR',
  GIT_REPOSITORY_NOT_FOUND: 'changes.errors.GIT_REPOSITORY_NOT_FOUND',
  GIT_REPOSITORY_INVALID: 'changes.errors.GIT_REPOSITORY_INVALID',
  GIT_EXECUTABLE_NOT_FOUND: 'changes.errors.GIT_EXECUTABLE_NOT_FOUND',
  GIT_EXECUTION_FAILED: 'changes.errors.GIT_EXECUTION_FAILED',
  GIT_TIMEOUT: 'changes.errors.GIT_TIMEOUT',
  GIT_CANCELLED: 'changes.errors.GIT_CANCELLED',
  GIT_OUTPUT_INVALID: 'changes.errors.GIT_OUTPUT_INVALID',
  GIT_UNSUPPORTED_ENCODING: 'changes.errors.GIT_UNSUPPORTED_ENCODING',
  GIT_PATH_INVALID: 'changes.errors.GIT_PATH_INVALID',
  GIT_DIFF_TOO_LARGE: 'changes.errors.GIT_DIFF_TOO_LARGE',
  GIT_FILE_TOO_LARGE: 'changes.errors.GIT_FILE_TOO_LARGE',
  OPERATION_NOT_FOUND: 'changes.errors.OPERATION_NOT_FOUND',
  OPERATION_ALREADY_FINISHED: 'changes.errors.OPERATION_ALREADY_FINISHED',
  TOO_MANY_OPERATIONS: 'changes.errors.TOO_MANY_OPERATIONS',
  INTERNAL_ERROR: 'changes.errors.INTERNAL_ERROR',
};

export function localizeChangesError(error: AppError, t: Translate): string {
  const key = CHANGE_ERROR_KEYS[error.code] ?? 'changes.errors.default';
  return t(key);
}
