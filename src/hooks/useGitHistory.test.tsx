import type { ReactNode } from 'react';
import { act, renderHook, waitFor } from '@testing-library/react';
import { QueryClientProvider, type QueryClient } from '@tanstack/react-query';
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../services/ipc/historyService', () => ({
  startGitHistory: vi.fn(),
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
import {
  startGitHistory,
  type StartGitHistoryInput,
} from '../services/ipc/historyService';
import { createTestQueryClient } from '../test/testUtils';
import type {
  AppError,
  GetOperationResponse,
  GitOperationUpdatedEvent,
  HistoryCommitDto,
  HistoryPageDto,
  HistoryRefDto,
  HistoryFilterDto,
} from '../types/ipc';
import { useGitHistory } from './useGitHistory';

const mockedStart = vi.mocked(startGitHistory);
const mockedGet = vi.mocked(getGitOperation);
const mockedCancel = vi.mocked(cancelGitOperation);
const mockedSubscribe = vi.mocked(subscribeGitOperationUpdated);

const oid = (value: number) => value.toString(16).padStart(40, '0');

function commit(
  value: number,
  parents: number[],
  subject: string,
  overrides: Partial<HistoryCommitDto> = {},
): HistoryCommitDto {
  return {
    oid: oid(value),
    parents: parents.map(oid),
    authorName: 'Alice',
    authorEmail: 'alice@example.com',
    authorTimestamp: 1700000000 + value,
    committerName: 'Bob',
    committerEmail: 'bob@example.com',
    committerTimestamp: 1700001000 + value,
    subject,
    body: '',
    ...overrides,
  };
}

const c1 = commit(1, [], 'Initial commit');
const c2 = commit(2, [1], 'Add history UI');
const c3 = commit(3, [2], 'Merge feature');
const c4 = commit(4, [3], 'Next page commit');

const refs: HistoryRefDto[] = [
  {
    fullName: 'refs/heads/main',
    shortName: 'main',
    kind: 'branch',
    targetOid: c3.oid,
  },
];

const SNAPSHOT_A = 'a'.repeat(64);
const SNAPSHOT_B = 'b'.repeat(64);
const CURSOR = 'c'.repeat(64);

function page(overrides: Partial<HistoryPageDto> = {}): HistoryPageDto {
  return {
    snapshotId: SNAPSHOT_A,
    filter: { kind: 'head', name: null },
    headOid: c3.oid,
    headBranch: 'main',
    refs,
    commits: [c3, c2, c1],
    nextCursor: null,
    hasMore: false,
    reachedLimit: false,
    ...overrides,
  };
}

function running(operationId: string, sequence = 1): GetOperationResponse {
  return {
    operationId,
    state: 'running',
    sequence,
    status: null,
    fileDiff: null,
    writeResult: null,
    historyResult: null,
    commitDiffResult: null,
    error: null,
  };
}

function succeeded(
  operationId: string,
  result: HistoryPageDto,
  sequence = 2,
): GetOperationResponse {
  return {
    operationId,
    state: 'succeeded',
    sequence,
    status: null,
    fileDiff: null,
    writeResult: null,
    historyResult: result,
    commitDiffResult: null,
    error: null,
  };
}

function failed(
  operationId: string,
  error: AppError,
  sequence = 2,
): GetOperationResponse {
  return {
    operationId,
    state: 'failed',
    sequence,
    status: null,
    fileDiff: null,
    writeResult: null,
    historyResult: null,
    commitDiffResult: null,
    error,
  };
}

function cancelled(
  operationId: string,
  error: AppError,
  sequence = 2,
): GetOperationResponse {
  return {
    operationId,
    state: 'cancelled',
    sequence,
    status: null,
    fileDiff: null,
    writeResult: null,
    historyResult: null,
    commitDiffResult: null,
    error,
  };
}

function event(
  operationId: string,
  state: GitOperationUpdatedEvent['state'],
  sequence: number,
  error: AppError | null = null,
): GitOperationUpdatedEvent {
  return { operationId, state, sequence, error };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolver, rejecter) => {
    resolve = resolver;
    reject = rejecter;
  });
  return { promise, resolve, reject };
}

type Listener = (payload: GitOperationUpdatedEvent) => void;

interface PendingGet {
  operationId: string;
  promise: Promise<GetOperationResponse>;
  resolve: (value: GetOperationResponse) => void;
  reject: (reason?: unknown) => void;
  settled: boolean;
}

let nextOperationId = 1;
let startInputs: StartGitHistoryInput[] = [];
let pendingGets: PendingGet[] = [];
let listeners = new Set<Listener>();
let unlistenCalls = 0;

function wrapperFor(queryClient: QueryClient) {
  return function Wrapper({ children }: { children: ReactNode }) {
    return (
      <QueryClientProvider client={queryClient}>
        {children}
      </QueryClientProvider>
    );
  };
}

function renderHistory(repositoryPath = 'C:/repo') {
  const queryClient = createTestQueryClient();
  const rendered = renderHook(() => useGitHistory(repositoryPath), {
    wrapper: wrapperFor(queryClient),
  });
  return { ...rendered, queryClient };
}

function renderHistoryWithRepository(initialRepository: string) {
  const queryClient = createTestQueryClient();
  const rendered = renderHook(
    ({ repositoryPath }: { repositoryPath: string }) =>
      useGitHistory(repositoryPath),
    {
      initialProps: { repositoryPath: initialRepository },
      wrapper: wrapperFor(queryClient),
    },
  );
  return { ...rendered, queryClient };
}

async function resolveGet(index: number, response: GetOperationResponse) {
  const pending = pendingGets[index];
  if (!pending || pending.settled) {
    throw new Error(`Expected unsettled Get request at index ${index}`);
  }
  pending.settled = true;
  await act(async () => {
    pending.resolve(response);
    await pending.promise;
  });
}

async function rejectGet(index: number, error: unknown) {
  const pending = pendingGets[index];
  if (!pending || pending.settled) {
    throw new Error(`Expected unsettled Get request at index ${index}`);
  }
  pending.settled = true;
  await act(async () => {
    pending.reject(error);
    await pending.promise.catch(() => undefined);
  });
}

async function emitEvent(payload: GitOperationUpdatedEvent) {
  await act(async () => {
    for (const listener of [...listeners]) {
      listener(payload);
    }
    await Promise.resolve();
  });
}

async function waitForPendingGets(count: number) {
  await waitFor(() => expect(pendingGets).toHaveLength(count));
}

async function waitForStarts(count: number) {
  await waitFor(() => expect(startInputs).toHaveLength(count));
}

async function finishInitialSuccess(
  result: ReturnType<typeof renderHistory>['result'],
  historyPage: HistoryPageDto,
  operationId = '1',
) {
  await waitForStarts(1);
  await waitForPendingGets(1);
  await resolveGet(0, running(operationId));
  await waitFor(() => expect(result.current.operationState).toBe('running'));
  await emitEvent(event(operationId, 'succeeded', 2));
  await waitForPendingGets(2);
  await resolveGet(1, succeeded(operationId, historyPage));
  await waitFor(() => expect(result.current.data).not.toBeNull());
  expect(result.current.loading).toBe(false);
}

beforeEach(() => {
  nextOperationId = 1;
  startInputs = [];
  pendingGets = [];
  listeners = new Set();
  unlistenCalls = 0;
  mockedStart.mockReset();
  mockedGet.mockReset();
  mockedCancel.mockReset();
  mockedSubscribe.mockReset();

  mockedStart.mockImplementation(async (input) => {
    startInputs.push(input);
    return {
      operationId: String(nextOperationId++),
      state: 'running',
    };
  });
  mockedGet.mockImplementation((operationId) => {
    const pending = deferred<GetOperationResponse>();
    const entry: PendingGet = {
      operationId,
      promise: pending.promise,
      resolve: pending.resolve,
      reject: pending.reject,
      settled: false,
    };
    pendingGets.push(entry);
    return entry.promise;
  });
  mockedCancel.mockImplementation(async (operationId) => ({
    operationId,
    state: 'cancelling',
    accepted: true,
  }));
  mockedSubscribe.mockImplementation(async (handler) => {
    listeners.add(handler);
    return () => {
      listeners.delete(handler);
      unlistenCalls += 1;
    };
  });
});

describe('useGitHistory terminal event reconciliation', () => {
  it('waits for reconcile Get after a terminal event and applies the page once', async () => {
    const { result, queryClient } = renderHistory();
    const setQueryData = vi.spyOn(queryClient, 'setQueryData');
    await finishInitialSuccess(result, page());

    expect(result.current.initialError).toBeNull();
    expect(result.current.moreError).toBeNull();
    expect(result.current.loading).toBe(false);
    expect(result.current.data?.commits.map((entry) => entry.oid)).toEqual([
      c3.oid,
      c2.oid,
      c1.oid,
    ]);
    expect(setQueryData).toHaveBeenCalledTimes(1);
  });

  it('does not process a terminal event before the initial Get resolves', async () => {
    const { result } = renderHistory();
    await waitForStarts(1);
    await waitForPendingGets(1);

    await emitEvent(event('1', 'succeeded', 2));
    // The initial Get is still in flight; the event must not be processed as a
    // final history result and must not trigger a concurrent reconcile yet.
    expect(pendingGets).toHaveLength(1);
    expect(result.current.initialError).toBeNull();
    expect(result.current.data).toBeNull();
    expect(result.current.loading).toBe(true);

    await resolveGet(0, running('1', 1));
    // The stale running response is older than the terminal event, so the
    // operation hook reconciles again instead of rolling the state back.
    await waitForPendingGets(2);
    expect(result.current.initialError).toBeNull();
    expect(result.current.loading).toBe(true);

    await resolveGet(1, succeeded('1', page(), 2));
    await waitFor(() => expect(result.current.data?.commits).toHaveLength(3));
    expect(result.current.initialError).toBeNull();
    expect(result.current.loading).toBe(false);
  });

  it('exposes the real OPERATION_NOT_FOUND reconcile error without INTERNAL_ERROR', async () => {
    const { result } = renderHistory();
    const notFound: AppError = {
      category: 'NotFound',
      code: 'OPERATION_NOT_FOUND',
      message: 'The Git operation was not found.',
      retryable: false,
    };
    await waitForStarts(1);
    await waitForPendingGets(1);
    await resolveGet(0, running('1'));
    await emitEvent(event('1', 'succeeded', 2));
    await waitForPendingGets(2);

    await rejectGet(1, notFound);
    await waitFor(() =>
      expect(result.current.initialError?.code).toBe('OPERATION_NOT_FOUND'),
    );
    expect(result.current.initialError?.code).not.toBe('INTERNAL_ERROR');
    expect(result.current.loading).toBe(false);
    expect(result.current.data).toBeNull();
    expect(pendingGets).toHaveLength(2);

    await act(async () => {
      await Promise.resolve();
    });
    expect(pendingGets).toHaveLength(2);
  });

  it('exposes a reconcile IPC failure instead of the missing-page error', async () => {
    const { result } = renderHistory();
    const ipcError: AppError = {
      category: 'Internal',
      code: 'GIT_EXECUTION_FAILED',
      message: 'The Git command failed.',
      retryable: false,
    };
    await waitForStarts(1);
    await waitForPendingGets(1);
    await resolveGet(0, running('1'));
    await emitEvent(event('1', 'succeeded', 2));
    await waitForPendingGets(2);

    await rejectGet(1, ipcError);
    await waitFor(() =>
      expect(result.current.initialError?.code).toBe('GIT_EXECUTION_FAILED'),
    );
    expect(result.current.initialError?.code).not.toBe('INTERNAL_ERROR');
    expect(result.current.loading).toBe(false);
    expect(result.current.data).toBeNull();
    expect(pendingGets).toHaveLength(2);
  });

  it('does not automatically retry a failed initial Get on rerenders', async () => {
    const { result, rerender } = renderHistory();
    const ipcError: AppError = {
      category: 'Internal',
      code: 'GIT_EXECUTION_FAILED',
      message: 'The Git command failed.',
      retryable: false,
    };
    await waitForStarts(1);
    await waitForPendingGets(1);
    await rejectGet(0, ipcError);
    await waitFor(() =>
      expect(result.current.initialError?.code).toBe('GIT_EXECUTION_FAILED'),
    );
    expect(result.current.loading).toBe(false);

    rerender();
    rerender();
    await act(async () => {
      await Promise.resolve();
    });
    expect(pendingGets).toHaveLength(1);
    expect(startInputs).toHaveLength(1);
  });

  it('reports an inconsistent succeeded result without a page only after reconcile', async () => {
    const { result } = renderHistory();
    await waitForStarts(1);
    await waitForPendingGets(1);
    await resolveGet(0, running('1'));
    await emitEvent(event('1', 'succeeded', 2));
    await waitForPendingGets(2);

    await resolveGet(1, {
      ...succeeded('1', page()),
      historyResult: null,
    commitDiffResult: null,
    });
    await waitFor(() =>
      expect(result.current.initialError?.code).toBe('INTERNAL_ERROR'),
    );
    expect(result.current.loading).toBe(false);
    expect(result.current.data).toBeNull();
  });

  it('ignores stale and duplicate terminal events without re-applying the page', async () => {
    const { result, queryClient } = renderHistory();
    const setQueryData = vi.spyOn(queryClient, 'setQueryData');
    await finishInitialSuccess(result, page());
    expect(setQueryData).toHaveBeenCalledTimes(1);

    await emitEvent(event('1', 'succeeded', 2));
    await emitEvent(event('1', 'running', 1));
    await emitEvent(event('other', 'succeeded', 99));
    await act(async () => {
      await Promise.resolve();
    });
    expect(pendingGets).toHaveLength(2);
    expect(setQueryData).toHaveBeenCalledTimes(1);

    // A newer duplicate terminal event triggers a reconcile Get, but the
    // already-processed operation id must not apply the page again.
    await emitEvent(event('1', 'succeeded', 3));
    await waitForPendingGets(3);
    await resolveGet(2, succeeded('1', page(), 3));
    await act(async () => {
      await Promise.resolve();
    });
    expect(setQueryData).toHaveBeenCalledTimes(1);
    expect(result.current.data?.commits).toHaveLength(3);
    expect(result.current.initialError).toBeNull();
  });
});

describe('useGitHistory pagination and snapshot safety', () => {
  it('waits for the Load More reconcile before appending, deduplicates OIDs and keeps the cursor until success', async () => {
    const { result } = renderHistory();
    const firstPage = page({
      commits: [c3, c2],
      nextCursor: CURSOR,
      hasMore: true,
    });
    await finishInitialSuccess(result, firstPage);
    await waitFor(() => expect(result.current.data?.commits).toHaveLength(2));

    act(() => {
      result.current.loadMore();
    });
    await waitForStarts(2);
    expect(startInputs[1]).toEqual({
      repositoryPath: 'C:/repo',
      filter: { kind: 'head', name: null },
      pageSize: null,
      snapshotId: SNAPSHOT_A,
      cursor: CURSOR,
      search: null,
      path: null,
    });
    await waitForPendingGets(3);
    await resolveGet(2, running('2'));

    await emitEvent(event('2', 'succeeded', 2));
    await waitForPendingGets(4);
    // The terminal event has no result yet: nothing may be appended or lost.
    expect(result.current.loadingMore).toBe(true);
    expect(result.current.moreError).toBeNull();
    expect(result.current.data?.commits).toHaveLength(2);
    expect(result.current.data?.nextCursor).toBe(CURSOR);
    expect(result.current.data?.hasMore).toBe(true);

    // Include a duplicate c2 to verify frontend append deduplication.
    await resolveGet(
      3,
      succeeded(
        '2',
        page({
          commits: [c2, c1],
          nextCursor: null,
          hasMore: false,
        }),
      ),
    );
    await waitFor(() =>
      expect(result.current.data?.commits.map((entry) => entry.oid)).toEqual([
        c3.oid,
        c2.oid,
        c1.oid,
      ]),
    );
    expect(result.current.loadingMore).toBe(false);
    expect(result.current.moreError).toBeNull();
    expect(result.current.data?.nextCursor).toBeNull();
  });

  it.each(['HISTORY_SNAPSHOT_STALE', 'HISTORY_SNAPSHOT_EXPIRED'] as const)(
    'blocks Load More after %s and requires explicit refresh',
    async (code) => {
      const { result } = renderHistory();
      const firstPage = page({
        commits: [c3, c2],
        nextCursor: CURSOR,
        hasMore: true,
      });
      await finishInitialSuccess(result, firstPage);
      await waitFor(() => expect(result.current.data?.commits).toHaveLength(2));

      act(() => {
        result.current.loadMore();
      });
      await waitForStarts(2);
      await waitForPendingGets(3);
      await resolveGet(2, running('2'));
      await emitEvent(event('2', 'succeeded', 2));
      await waitForPendingGets(4);
      await resolveGet(
        3,
        failed('2', {
          category: code === 'HISTORY_SNAPSHOT_EXPIRED' ? 'Unavailable' : 'Conflict',
          code,
          message: 'snapshot unavailable',
          retryable: true,
        }),
      );
      await waitFor(() => expect(result.current.moreError?.code).toBe(code));
      expect(result.current.data?.commits).toHaveLength(2);
      expect(result.current.loadingMore).toBe(false);
      expect(startInputs).toHaveLength(2);
      expect(pendingGets).toHaveLength(4);

      act(() => {
        result.current.loadMore();
      });
      await act(async () => {
        await Promise.resolve();
      });
      expect(startInputs).toHaveLength(2);
      expect(pendingGets).toHaveLength(4);

      act(() => {
        result.current.refresh();
      });
      await waitForStarts(3);
      expect(startInputs[2]).toEqual({
        repositoryPath: 'C:/repo',
        filter: { kind: 'head', name: null },
        pageSize: null,
        snapshotId: null,
        cursor: null,
        search: null,
        path: null,
      });
    },
  );

  it('marks a mismatched snapshot page as stale and does not mix snapshots', async () => {
    const { result } = renderHistory();
    await finishInitialSuccess(
      result,
      page({ commits: [c3, c2], nextCursor: CURSOR, hasMore: true }),
    );
    await waitFor(() => expect(result.current.data?.commits).toHaveLength(2));
    act(() => {
      result.current.loadMore();
    });
    await waitForStarts(2);
    await waitForPendingGets(3);
    await resolveGet(2, running('2'));
    await emitEvent(event('2', 'succeeded', 2));
    await waitForPendingGets(4);
    await resolveGet(3, succeeded('2', page({ snapshotId: SNAPSHOT_B, commits: [c4] })));
    await waitFor(() =>
      expect(result.current.moreError?.code).toBe('HISTORY_SNAPSHOT_STALE'),
    );
    expect(result.current.data?.snapshotId).toBe(SNAPSHOT_A);
    expect(result.current.data?.commits.map((entry) => entry.oid)).toEqual([
      c3.oid,
      c2.oid,
    ]);
    expect(result.current.loadingMore).toBe(false);
  });

  it('respects the backend loaded-commit limit and does not request more pages', async () => {
    const { result } = renderHistory();
    const limitedCommits: HistoryCommitDto[] = [];
    for (let value = 2000; value >= 1; value -= 1) {
      limitedCommits.push(commit(value, [], `Limit commit ${value}`));
    }
    await finishInitialSuccess(
      result,
      page({
        commits: limitedCommits,
        headOid: limitedCommits[0]!.oid,
        nextCursor: null,
        hasMore: false,
        reachedLimit: true,
      }),
    );
    expect(result.current.data?.commits).toHaveLength(2000);
    expect(result.current.data?.reachedLimit).toBe(true);
    expect(result.current.data?.hasMore).toBe(false);
    expect(startInputs).toHaveLength(1);

    act(() => {
      result.current.loadMore();
    });
    await act(async () => {
      await Promise.resolve();
    });
    expect(startInputs).toHaveLength(1);
  });

  it('ignores an old Load More response and terminal event after Refresh', async () => {
    const { result } = renderHistory();
    await finishInitialSuccess(
      result,
      page({ commits: [c3, c2], nextCursor: CURSOR, hasMore: true }),
    );
    await waitFor(() => expect(result.current.data?.commits).toHaveLength(2));

    act(() => {
      result.current.loadMore();
    });
    await waitForStarts(2);
    await waitForPendingGets(3);
    // Refresh while the Load More Get is still pending.
    act(() => {
      result.current.refresh();
    });
    await waitForStarts(3);
    await waitForPendingGets(4);
    expect(startInputs[2]).toMatchObject({
      repositoryPath: 'C:/repo',
      snapshotId: null,
      cursor: null,
    });

    // The old Load More Get resolves after the new snapshot request started.
    await resolveGet(
      2,
      succeeded(
        '2',
        page({ commits: [c4], nextCursor: null, hasMore: false }),
      ),
    );
    await emitEvent(event('2', 'succeeded', 2));
    await act(async () => {
      await Promise.resolve();
    });
    expect(result.current.data).toBeNull();
    expect(result.current.loading).toBe(true);
    expect(result.current.moreError).toBeNull();

    await resolveGet(3, running('3'));
    await emitEvent(event('3', 'succeeded', 2));
    await waitForPendingGets(5);
    await resolveGet(
      4,
      succeeded(
        '3',
        page({
          snapshotId: SNAPSHOT_B,
          commits: [c4],
          nextCursor: null,
          hasMore: false,
        }),
      ),
    );
    await waitFor(() =>
      expect(result.current.data?.snapshotId).toBe(SNAPSHOT_B),
    );
    expect(result.current.data?.commits.map((entry) => entry.oid)).toEqual([
      c4.oid,
    ]);
    expect(result.current.moreError).toBeNull();
  });
});

describe('useGitHistory request identity, cancellation and lifecycle', () => {
  it('does not apply repository A results to repository B', async () => {
    const { result, rerender } = renderHistoryWithRepository('C:/repo-a');
    await waitForStarts(1);
    await waitForPendingGets(1);
    expect(startInputs[0]?.repositoryPath).toBe('C:/repo-a');
    await resolveGet(0, running('1'));
    await emitEvent(event('1', 'succeeded', 2));
    await waitForPendingGets(2);

    rerender({ repositoryPath: 'C:/repo-b' });
    await waitForStarts(2);
    expect(startInputs[1]?.repositoryPath).toBe('C:/repo-b');
    await waitForPendingGets(3);

    await resolveGet(1, succeeded('1', page({ commits: [c3] })));
    await act(async () => {
      await Promise.resolve();
    });
    expect(result.current.data).toBeNull();
    expect(result.current.initialError).toBeNull();
    expect(result.current.loading).toBe(true);

    await resolveGet(2, running('2'));
    await emitEvent(event('2', 'succeeded', 2));
    await waitForPendingGets(4);
    await resolveGet(
      3,
      succeeded(
        '2',
        page({ snapshotId: SNAPSHOT_B, commits: [c4] }),
      ),
    );
    await waitFor(() =>
      expect(result.current.data?.snapshotId).toBe(SNAPSHOT_B),
    );
    expect(result.current.data?.commits.map((entry) => entry.oid)).toEqual([
      c4.oid,
    ]);
  });

  it('does not apply a previous filter result or terminal event to the new filter', async () => {
    const { result } = renderHistory();
    await waitForStarts(1);
    await waitForPendingGets(1);
    await resolveGet(0, running('1'));
    await emitEvent(event('1', 'succeeded', 2));
    await waitForPendingGets(2);

    act(() => {
      result.current.setFilter({ kind: 'branch', name: 'main' });
    });
    await waitForStarts(2);
    expect(startInputs[1]?.filter).toEqual({ kind: 'branch', name: 'main' });
    await waitForPendingGets(3);

    await resolveGet(1, succeeded('1', page({ commits: [c3] })));
    await emitEvent(event('1', 'succeeded', 2));
    await act(async () => {
      await Promise.resolve();
    });
    expect(result.current.data).toBeNull();
    expect(result.current.initialError).toBeNull();
    expect(result.current.loading).toBe(true);

    await resolveGet(2, running('2'));
    await emitEvent(event('2', 'succeeded', 2));
    await waitForPendingGets(4);
    const branchFilter: HistoryFilterDto = { kind: 'branch', name: 'main' };
    await resolveGet(
      3,
      succeeded('2', page({ filter: branchFilter, commits: [c2] })),
    );
    await waitFor(() =>
      expect(result.current.data?.filter).toEqual(branchFilter),
    );
    expect(result.current.data?.commits.map((entry) => entry.oid)).toEqual([
      c2.oid,
    ]);
  });

  it('treats an inconsistent page filter as stale instead of applying it', async () => {
    const { result } = renderHistory();
    await waitForStarts(1);
    await waitForPendingGets(1);
    await resolveGet(0, running('1'));
    await emitEvent(event('1', 'succeeded', 2));
    await waitForPendingGets(2);
    await resolveGet(
      1,
      succeeded(
        '1',
        page({ filter: { kind: 'allLocalRefs', name: null } }),
      ),
    );
    await waitFor(() =>
      expect(result.current.initialError?.code).toBe('HISTORY_SNAPSHOT_STALE'),
    );
    expect(result.current.data).toBeNull();
    expect(result.current.loading).toBe(false);
  });

  it('rejects a cancelled running operation instead of applying success', async () => {
    const { result } = renderHistory();
    const cancelledError: AppError = {
      category: 'Unavailable',
      code: 'GIT_CANCELLED',
      message: 'The Git operation was cancelled.',
      retryable: false,
    };
    await waitForStarts(1);
    await waitForPendingGets(1);
    await resolveGet(0, running('1'));
    await waitFor(() => expect(result.current.operationState).toBe('running'));

    let cancelPromise!: Promise<void>;
    await act(async () => {
      cancelPromise = result.current.cancel();
      await Promise.resolve();
    });
    await waitForPendingGets(2);
    await resolveGet(1, cancelled('1', cancelledError));
    await act(async () => {
      await cancelPromise;
    });
    await waitFor(() =>
      expect(result.current.initialError?.code).toBe('GIT_CANCELLED'),
    );
    expect(result.current.data).toBeNull();
    expect(result.current.loading).toBe(false);
  });

  it('cancels a Start response that becomes stale before resolution', async () => {
    const pendingStart = deferred<{
      operationId: string;
      state: 'running';
    }>();
    mockedStart.mockImplementationOnce(async (input) => {
      startInputs.push(input);
      return pendingStart.promise;
    });
    const { result, unmount } = renderHistory();
    await waitForStarts(1);
    unmount();
    await act(async () => {
      pendingStart.resolve({ operationId: '99', state: 'running' });
      await pendingStart.promise;
    });
    await waitFor(() => expect(mockedCancel).toHaveBeenCalledWith('99'));
    expect(pendingGets).toHaveLength(0);
    expect(result.current.data).toBeNull();
  });

  it('cleans up event listeners on unmount and does not accumulate them on remount', async () => {
    const first = renderHistory();
    await waitForStarts(1);
    await waitForPendingGets(1);
    expect(listeners.size).toBe(1);

    first.unmount();
    await waitFor(() => expect(listeners.size).toBe(0));
    expect(unlistenCalls).toBeGreaterThanOrEqual(1);

    const second = renderHistory();
    await waitForStarts(2);
    await waitForPendingGets(2);
    expect(listeners.size).toBe(1);
    expect(pendingGets[0]?.operationId).toBe('1');
    expect(pendingGets[1]?.operationId).toBe('2');
    second.unmount();
    await waitFor(() => expect(listeners.size).toBe(0));
  });

  it('clears loading immediately when a terminal operation snapshot arrives after reconcile error recovery', async () => {
    const { result } = renderHistory();
    await finishInitialSuccess(result, page());
    expect(result.current.loading).toBe(false);
    // A duplicate terminal event must not put the already-loaded list back into
    // the full-page loading state.
    await emitEvent(event('1', 'succeeded', 4));
    await waitForPendingGets(3);
    expect(result.current.loading).toBe(false);
    expect(result.current.data?.commits).toHaveLength(3);
    await resolveGet(2, succeeded('1', page(), 4));
    await act(async () => {
      await Promise.resolve();
    });
    expect(result.current.loading).toBe(false);
    expect(result.current.data?.commits).toHaveLength(3);
  });
});
