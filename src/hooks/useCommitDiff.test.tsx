import type { ReactNode } from 'react';
import { act, renderHook, waitFor } from '@testing-library/react';
import { QueryClientProvider } from '@tanstack/react-query';
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../services/ipc/historyService', () => ({
  startGitHistory: vi.fn(),
  startGitCommitDiff: vi.fn(),
}));
vi.mock('../services/ipc/changesService', () => ({
  getGitOperation: vi.fn(),
  cancelGitOperation: vi.fn(),
}));
vi.mock('../services/events/gitOperationEvents', () => ({
  subscribeGitOperationUpdated: vi.fn(),
}));
vi.mock('../services/ipc/diagnosticsService', () => ({
  reportDiagnostic: vi.fn().mockResolvedValue(undefined),
}));

import { cancelGitOperation, getGitOperation } from '../services/ipc/changesService';
import { subscribeGitOperationUpdated } from '../services/events/gitOperationEvents';
import { startGitCommitDiff } from '../services/ipc/historyService';
import { createTestQueryClient } from '../test/testUtils';
import type {
  AppError,
  CommitDiffDto,
  GetOperationResponse,
  GitOperationUpdatedEvent,
} from '../types/ipc';
import { useCommitDiff } from './useCommitDiff';

const mockedStart = vi.mocked(startGitCommitDiff);
const mockedGet = vi.mocked(getGitOperation);
const mockedCancel = vi.mocked(cancelGitOperation);
const mockedSubscribe = vi.mocked(subscribeGitOperationUpdated);

const snapshotId = 'a'.repeat(64);
const commitOid = 'b'.repeat(40);
const parentOid = 'c'.repeat(40);

const diff: CommitDiffDto = {
  snapshotId,
  commitOid,
  parentOid,
  files: [
    {
      path: 'src/a.txt',
      oldPath: null,
      isBinary: false,
      modeChanged: false,
      hunks: [
        {
          oldStart: 0,
          oldLines: 0,
          newStart: 1,
          newLines: 1,
          header: '@@ -0,0 +1 @@',
          lines: [
            {
              kind: 'addition',
              oldLine: null,
              newLine: 1,
              content: 'hello',
              noNewline: false,
            },
          ],
        },
      ],
      stats: { additions: 1, deletions: 0 },
    },
  ],
};

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolver, rejecter) => {
    resolve = resolver;
    reject = rejecter;
  });
  return { promise, resolve, reject };
}

interface PendingGet {
  id: string;
  promise: Promise<GetOperationResponse>;
  resolve: (value: GetOperationResponse) => void;
  reject: (reason?: unknown) => void;
  settled: boolean;
}

let pendingGets: PendingGet[] = [];
let listeners = new Set<(event: GitOperationUpdatedEvent) => void>();

function wrapper({ children }: { children: ReactNode }) {
  return (
    <QueryClientProvider client={createTestQueryClient()}>
      {children}
    </QueryClientProvider>
  );
}

function response(
  operationId: string,
  overrides: Partial<GetOperationResponse> = {},
): GetOperationResponse {
  return {
    operationId,
    state: 'running',
    sequence: 1,
    status: null,
    fileDiff: null,
    writeResult: null,
    historyResult: null,
    commitDiffResult: null,
    error: null,
    ...overrides,
  };
}

async function resolveGet(index: number, value: GetOperationResponse) {
  const pending = pendingGets[index];
  if (!pending || pending.settled) {
    throw new Error(`missing Get ${index}`);
  }
  pending.settled = true;
  await act(async () => {
    pending.resolve(value);
    await pending.promise;
  });
}

async function rejectGet(index: number, error: unknown) {
  const pending = pendingGets[index];
  if (!pending || pending.settled) {
    throw new Error(`missing Get ${index}`);
  }
  pending.settled = true;
  await act(async () => {
    pending.reject(error);
    await pending.promise.catch(() => undefined);
  });
}

async function emit(event: GitOperationUpdatedEvent) {
  await act(async () => {
    for (const listener of [...listeners]) {
      listener(event);
    }
    await Promise.resolve();
  });
}

beforeEach(() => {
  pendingGets = [];
  listeners = new Set();
  mockedStart.mockReset();
  mockedGet.mockReset();
  mockedCancel.mockReset();
  mockedSubscribe.mockReset();
  mockedStart.mockResolvedValue({ operationId: '10', state: 'running' });
  mockedGet.mockImplementation((id) => {
    const d = deferred<GetOperationResponse>();
    pendingGets.push({
      id,
      promise: d.promise,
      resolve: d.resolve,
      reject: d.reject,
      settled: false,
    });
    return d.promise;
  });
  mockedCancel.mockResolvedValue({
    operationId: '10',
    state: 'cancelling',
    accepted: true,
  });
  mockedSubscribe.mockImplementation(async (handler) => {
    listeners.add(handler);
    return () => {
      listeners.delete(handler);
    };
  });
});

describe('useCommitDiff', () => {
  it('starts with typed identifiers and waits for reconcile before applying', async () => {
    const { result } = renderHook(
      () => useCommitDiff('C:/repo', snapshotId, commitOid),
      { wrapper },
    );
    await waitFor(() => expect(mockedStart).toHaveBeenCalledTimes(1));
    expect(mockedStart).toHaveBeenCalledWith({
      repositoryPath: 'C:/repo',
      snapshotId,
      commitOid,
    });
    await waitFor(() => expect(pendingGets).toHaveLength(1));
    expect(pendingGets[0]?.id).toBe('10');
    await resolveGet(0, response('10'));
    await emit({
      operationId: '10',
      state: 'succeeded',
      sequence: 2,
      error: null,
    });
    await waitFor(() => expect(pendingGets).toHaveLength(2));
    expect(result.current.diff).toBeNull();
    expect(result.current.loading).toBe(true);
    await resolveGet(
      1,
      response('10', {
        state: 'succeeded',
        sequence: 2,
        commitDiffResult: diff,
      }),
    );
    await waitFor(() => expect(result.current.diff).toEqual(diff));
    expect(result.current.loading).toBe(false);
    expect(result.current.error).toBeNull();
  });

  it('exposes a reconcile Get failure without exposing raw details', async () => {
    const { result } = renderHook(
      () => useCommitDiff('C:/repo', snapshotId, commitOid),
      { wrapper },
    );
    await waitFor(() => expect(pendingGets).toHaveLength(1));
    await resolveGet(0, response('10'));
    await emit({
      operationId: '10',
      state: 'succeeded',
      sequence: 2,
      error: null,
    });
    await waitFor(() => expect(pendingGets).toHaveLength(2));
    const error: AppError = {
      category: 'Internal',
      code: 'GIT_EXECUTION_FAILED',
      message: 'The Git command failed.',
      retryable: false,
    };
    await rejectGet(1, error);
    await waitFor(() =>
      expect(result.current.error?.code).toBe('GIT_EXECUTION_FAILED'),
    );
    expect(result.current.error?.code).not.toBe('INTERNAL_ERROR');
    expect(result.current.loading).toBe(false);
    expect(result.current.diff).toBeNull();
  });

  it('rejects an inconsistent result and does not request diff for null selection', async () => {
    const { result, rerender } = renderHook(
      ({ oid }: { oid: string | null }) =>
        useCommitDiff('C:/repo', snapshotId, oid),
      { wrapper, initialProps: { oid: null as string | null } },
    );
    expect(mockedStart).not.toHaveBeenCalled();
    rerender({ oid: commitOid });
    await waitFor(() => expect(mockedStart).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(pendingGets).toHaveLength(1));
    await resolveGet(0, response('10'));
    await emit({
      operationId: '10',
      state: 'succeeded',
      sequence: 2,
      error: null,
    });
    await waitFor(() => expect(pendingGets).toHaveLength(2));
    await resolveGet(
      1,
      response('10', {
        state: 'succeeded',
        sequence: 2,
        commitDiffResult: { ...diff, snapshotId: 'd'.repeat(64) },
      }),
    );
    await waitFor(() =>
      expect(result.current.error?.code).toBe('INTERNAL_ERROR'),
    );
    expect(result.current.diff).toBeNull();
  });
});
