import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
}));

import { invoke } from '@tauri-apps/api/core';

import { getGitOperation } from './changesService';
import { startGitCommitDiff, startGitHistory } from './historyService';
import type { HistoryPageDto } from '../../types/ipc';

const mockedInvoke = vi.mocked(invoke);

const page: HistoryPageDto = {
  snapshotId: 'a'.repeat(64),
  filter: { kind: 'head', name: null },
  headOid: '1'.repeat(40),
  headBranch: 'main',
  refs: [
    {
      fullName: 'refs/heads/main',
      shortName: 'main',
      kind: 'branch',
      targetOid: '1'.repeat(40),
    },
  ],
  commits: [
    {
      oid: '1'.repeat(40),
      parents: [],
      authorName: 'Alice',
      authorEmail: 'alice@example.com',
      authorTimestamp: 1700000000,
      committerName: 'Alice',
      committerEmail: 'alice@example.com',
      committerTimestamp: 1700000001,
      subject: 'Initial commit',
      body: '',
    },
  ],
  nextCursor: 'b'.repeat(64),
  hasMore: true,
  reachedLimit: false,
};

describe('History IPC service', () => {
  beforeEach(() => {
    mockedInvoke.mockReset();
  });

  it('starts a history snapshot with nullable paging fields', async () => {
    mockedInvoke.mockResolvedValue({ operationId: '9', state: 'running' });
    const response = await startGitHistory({ repositoryPath: 'C:/repo' });
    expect(response.operationId).toBe('9');
    expect(mockedInvoke).toHaveBeenCalledWith('git_start_history', {
      request: {
        repositoryPath: 'C:/repo',
        filter: null,
        pageSize: null,
        snapshotId: null,
        cursor: null,
        search: null,
        path: null,
      },
    });
  });

  it('forwards filter, page size, snapshot and cursor unchanged', async () => {
    mockedInvoke.mockResolvedValue({ operationId: '10', state: 'running' });
    await startGitHistory({
      repositoryPath: 'C:/repo',
      filter: { kind: 'branch', name: 'main' },
      pageSize: 50,
      snapshotId: 'a'.repeat(64),
      cursor: 'b'.repeat(64),
    });
    expect(mockedInvoke).toHaveBeenCalledWith('git_start_history', {
      request: {
        repositoryPath: 'C:/repo',
        filter: { kind: 'branch', name: 'main' },
        pageSize: 50,
        snapshotId: 'a'.repeat(64),
        cursor: 'b'.repeat(64),
        search: null,
        path: null,
      },
    });
  });

  it('rejects an invalid start operation shape', async () => {
    mockedInvoke.mockResolvedValue({ operationId: 9, state: 'running' });
    await expect(
      startGitHistory({ repositoryPath: 'C:/repo' }),
    ).rejects.toMatchObject({ code: 'INTERNAL_ERROR' });
  });

  it('starts a snapshot-scoped commit diff with only safe typed identifiers', async () => {
    mockedInvoke.mockResolvedValue({ operationId: '11', state: 'running' });
    const response = await startGitCommitDiff({
      repositoryPath: 'C:/repo',
      snapshotId: 'a'.repeat(64),
      commitOid: 'b'.repeat(40),
    });
    expect(response.operationId).toBe('11');
    expect(mockedInvoke).toHaveBeenCalledWith('git_start_commit_diff', {
      request: {
        repositoryPath: 'C:/repo',
        snapshotId: 'a'.repeat(64),
        commitOid: 'b'.repeat(40),
      },
    });
  });

  it('validates the required nullable historyResult in operation responses', async () => {
    mockedInvoke.mockResolvedValue({
      operationId: '9',
      state: 'succeeded',
      sequence: 2,
      status: null,
      fileDiff: null,
      writeResult: null,
      historyResult: page,
      commitDiffResult: null,
      error: null,
    });
    const response = await getGitOperation('9');
    expect(response.historyResult?.commits[0]?.subject).toBe('Initial commit');
  });

  it('rejects operation responses without historyResult or with a malformed page', async () => {
    mockedInvoke.mockResolvedValue({
      operationId: '9',
      state: 'succeeded',
      sequence: 2,
      status: null,
      fileDiff: null,
      writeResult: null,
      error: null,
    });
    await expect(getGitOperation('9')).rejects.toMatchObject({
      code: 'INTERNAL_ERROR',
    });

    mockedInvoke.mockResolvedValue({
      operationId: '9',
      state: 'succeeded',
      sequence: 2,
      status: null,
      fileDiff: null,
      writeResult: null,
      historyResult: { ...page, commits: 'invalid' },
      commitDiffResult: null,
      error: null,
    });
    await expect(getGitOperation('9')).rejects.toMatchObject({
      code: 'INTERNAL_ERROR',
    });
  });
});
