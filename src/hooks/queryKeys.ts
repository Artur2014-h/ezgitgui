import type { DiffScopeDto } from '../types/ipc';

export const queryKeys = {
  appInfo: ['app', 'info'] as const,
  settings: ['settings'] as const,
  changes: ['git', 'changes'] as const,
  changesStatus: (repositoryPath: string) =>
    ['git', 'changes', 'status', repositoryPath] as const,
  changesDiffRoot: (repositoryPath: string) =>
    ['git', 'changes', 'diff', repositoryPath] as const,
  changesDiff: (
    repositoryPath: string,
    path: string,
    oldPath: string | null,
    scope: DiffScopeDto,
  ) =>
    [
      'git',
      'changes',
      'diff',
      repositoryPath,
      path,
      oldPath,
      scope,
    ] as const,
};
