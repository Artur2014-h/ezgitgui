import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
}));

import { invoke } from '@tauri-apps/api/core';

import {
  cancelGitOperation,
  getGitOperation,
  resolveManualRecovery,
  startGitFileDiff,
  startGitStatus,
} from './changesService';

const mockedInvoke = vi.mocked(invoke);

const started = { operationId: '7', state: 'running' };

describe('Git changes IPC service', () => {
  beforeEach(() => {
    mockedInvoke.mockReset();
  });

  it('starts status with typed request and string operation id', async () => {
    mockedInvoke.mockResolvedValue(started);
    const response = await startGitStatus('C:/repo');
    expect(response.operationId).toBe('7');
    expect(mockedInvoke).toHaveBeenCalledWith('git_start_status', {
      request: { repositoryPath: 'C:/repo' },
    });
  });

  it('starts file diff with nullable oldPath and scope', async () => {
    mockedInvoke.mockResolvedValue(started);
    await startGitFileDiff({
      repositoryPath: 'C:/repo',
      path: 'file.txt',
      scope: 'unstaged',
    });
    expect(mockedInvoke).toHaveBeenCalledWith('git_start_file_diff', {
      request: {
        repositoryPath: 'C:/repo',
        path: 'file.txt',
        oldPath: null,
        scope: 'unstaged',
      },
    });

    mockedInvoke.mockClear();
    await startGitFileDiff({
      repositoryPath: 'C:/repo',
      path: 'new.txt',
      oldPath: 'old.txt',
      scope: 'staged',
    });
    expect(mockedInvoke).toHaveBeenCalledWith('git_start_file_diff', {
      request: {
        repositoryPath: 'C:/repo',
        path: 'new.txt',
        oldPath: 'old.txt',
        scope: 'staged',
      },
    });
  });

  it('gets operation status with typed result shape', async () => {
    mockedInvoke.mockResolvedValue({
      operationId: '7',
      state: 'succeeded',
      sequence: 2,
      status: {
        files: [
          {
            path: 'file.txt',
            originalPath: null,
            indexStatus: 'modified',
            worktreeStatus: 'modified',
          },
        ],
      },
      fileDiff: null,
      writeResult: null,
      historyResult: null,
      commitDiffResult: null,
      error: null,
    });
    const response = await getGitOperation('7');
    expect(response.state).toBe('succeeded');
    expect(response.status?.files[0]?.indexStatus).toBe('modified');
    expect(mockedInvoke).toHaveBeenCalledWith('git_get_operation', {
      request: { operationId: '7' },
    });
  });

  it('cancels operation and validates accepted flag', async () => {
    mockedInvoke.mockResolvedValue({
      operationId: '7',
      state: 'cancelling',
      accepted: true,
    });
    const response = await cancelGitOperation('7');
    expect(response.accepted).toBe(true);
    expect(response.state).toBe('cancelling');
    expect(mockedInvoke).toHaveBeenCalledWith('git_cancel_operation', {
      request: { operationId: '7' },
    });
  });

  it('invokes manual recovery with only repository path and recovery id', async () => {
    mockedInvoke.mockResolvedValue({
      recoveryId: 'old-1',
      status: 'stillBlocked',
      reasonCode: 'RECOVERY_BASELINE_MISMATCH',
      admissionState: 'blockedByUnconfirmed',
      recoveryRequired: true,
      writeAllowed: false,
      remainingIssues: [
        {
          recoveryId: 'old-1',
          kind: 'stage',
          reasonCode: 'RECOVERY_EVIDENCE_INSUFFICIENT',
          eligibleForManualResolution: true,
        },
      ],
    });
    const response = await resolveManualRecovery('C:/repo', 'old-1');
    expect(response.status).toBe('stillBlocked');
    expect(response.reasonCode).toBe('RECOVERY_BASELINE_MISMATCH');
    expect(mockedInvoke).toHaveBeenCalledWith('git_resolve_manual_recovery', {
      request: {
        repositoryPath: 'C:/repo',
        recoveryId: 'old-1',
      },
    });
  });

  it('rejects invalid response guards safely', async () => {
    mockedInvoke.mockResolvedValue({ operationId: 7, state: 'running' });
    await expect(startGitStatus('C:/repo')).rejects.toMatchObject({
      category: 'Internal',
      code: 'INTERNAL_ERROR',
    });

    mockedInvoke.mockResolvedValue({
      operationId: '7',
      state: 'succeeded',
      sequence: 1,
      status: { files: [{ path: 'x' }] },
      fileDiff: null,
      writeResult: null,
      historyResult: null,
      commitDiffResult: null,
      error: null,
    });
    await expect(getGitOperation('7')).rejects.toMatchObject({
      category: 'Internal',
      code: 'INTERNAL_ERROR',
    });
  });
});
