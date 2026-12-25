import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { UnlistenFn } from '@tauri-apps/api/event';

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

import {
  cancelGitOperation,
  getGitOperation,
} from '../services/ipc/changesService';
import { subscribeGitOperationUpdated } from '../services/events/gitOperationEvents';
import { cancelOperationSilently } from '../services/ipc/operationCancellation';
import type {
  AppError,
  GetOperationResponse,
  GitOperationUpdatedEvent,
  GitStatusDto,
  OperationStatusDto,
} from '../types/ipc';
import { useGitOperation } from './useGitOperation';

const mockedGet = vi.mocked(getGitOperation);
const mockedCancel = vi.mocked(cancelGitOperation);
const mockedSubscribe = vi.mocked(subscribeGitOperationUpdated);

const cancelledError: AppError = {
  category: 'Unavailable',
  code: 'GIT_CANCELLED',
  message: 'The Git operation was cancelled.',
  retryable: false,
};

const alreadyFinishedError: AppError = {
  category: 'Conflict',
  code: 'OPERATION_ALREADY_FINISHED',
  message: 'The Git operation has already finished.',
  retryable: false,
};

const notFoundError: AppError = {
  category: 'NotFound',
  code: 'OPERATION_NOT_FOUND',
  message: 'The Git operation was not found.',
  retryable: false,
};

function snapshot(
  overrides: Partial<GetOperationResponse> = {},
): GetOperationResponse {
  return {
    operationId: '1',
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

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolver, rejecter) => {
    resolve = resolver;
    reject = rejecter;
  });
  return { promise, resolve, reject };
}

const statusResult: GitStatusDto = {
  files: [
    {
      path: 'src/lib.rs',
      originalPath: null,
      indexStatus: 'modified',
      worktreeStatus: 'none',
    },
  ],
};

describe('useGitOperation', () => {
  beforeEach(() => {
    mockedGet.mockReset();
    mockedCancel.mockReset();
    mockedSubscribe.mockReset();
    mockedSubscribe.mockResolvedValue(() => undefined);
    Object.defineProperty(document, 'visibilityState', {
      configurable: true,
      value: 'visible',
    });
  });

  it('subscribes before loading, updates from events and fetches result on terminal event', async () => {
    mockedGet.mockResolvedValueOnce(snapshot());
    mockedGet.mockResolvedValueOnce(
      snapshot({
        state: 'succeeded',
        sequence: 3,
        status: statusResult,
      }),
    );
    let eventHandler: ((payload: GitOperationUpdatedEvent) => void) | undefined;
    const unlisten = vi.fn();
    mockedSubscribe.mockImplementation(async (handler) => {
      eventHandler = handler;
      return unlisten;
    });

    const { result, unmount } = renderHook(() => useGitOperation('1'));
    expect(mockedGet).not.toHaveBeenCalled();
    await waitFor(() =>
      expect(mockedSubscribe).toHaveBeenCalledTimes(1),
    );
    await waitFor(() =>
      expect(result.current.operation?.state).toBe('running'),
    );
    expect(mockedGet).toHaveBeenCalledTimes(1);
    expect(result.current.isLoading).toBe(false);

    act(() => {
      eventHandler?.({
        operationId: '1',
        state: 'cancelling',
        sequence: 2,
        error: null,
      });
    });
    expect(result.current.operation?.state).toBe('cancelling');
    expect(mockedGet).toHaveBeenCalledTimes(1);

    act(() => {
      eventHandler?.({
        operationId: '1',
        state: 'succeeded',
        sequence: 3,
        error: null,
      });
    });
    await waitFor(() =>
      expect(result.current.operation?.status).toEqual(statusResult),
    );
    expect(result.current.operation?.state).toBe('succeeded');
    expect(mockedGet).toHaveBeenCalledTimes(2);

    unmount();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it('ignores stale event sequences and reconciles a stale in-flight response', async () => {
    const initial = deferred<GetOperationResponse>();
    const refresh = deferred<GetOperationResponse>();
    mockedGet.mockReturnValueOnce(initial.promise).mockReturnValueOnce(refresh.promise);
    let eventHandler: ((payload: GitOperationUpdatedEvent) => void) | undefined;
    mockedSubscribe.mockImplementation(async (handler) => {
      eventHandler = handler;
      return () => undefined;
    });

    const { result } = renderHook(() => useGitOperation('1'));
    await waitFor(() => expect(mockedGet).toHaveBeenCalledTimes(1));
    expect(result.current.isLoading).toBe(true);

    const failedError: AppError = {
      category: 'Internal',
      code: 'GIT_EXECUTION_FAILED',
      message: 'The Git command failed.',
      retryable: false,
    };
    act(() => {
      eventHandler?.({
        operationId: '1',
        state: 'failed',
        sequence: 5,
        error: failedError,
      });
    });
    await waitFor(() =>
      expect(result.current.operation?.state).toBe('failed'),
    );
    // No parallel recovery request while the initial Get is still in flight.
    expect(mockedGet).toHaveBeenCalledTimes(1);

    await act(async () => {
      initial.resolve(snapshot({ state: 'succeeded', sequence: 1 }));
    });
    await waitFor(() => expect(mockedGet).toHaveBeenCalledTimes(2));
    await act(async () => {
      refresh.resolve(
        snapshot({
          state: 'failed',
          sequence: 5,
          error: failedError,
        }),
      );
    });
    await waitFor(() => expect(result.current.error?.code).toBe('GIT_EXECUTION_FAILED'));
    expect(result.current.operation?.state).toBe('failed');

    act(() => {
      eventHandler?.({
        operationId: '1',
        state: 'running',
        sequence: 2,
        error: null,
      });
      eventHandler?.({
        operationId: 'other',
        state: 'succeeded',
        sequence: 99,
        error: null,
      });
    });
    expect(result.current.operation?.state).toBe('failed');
    expect(mockedGet).toHaveBeenCalledTimes(2);
  });

  it('does not fetch terminal operations on focus or visibility', async () => {
    mockedGet.mockResolvedValueOnce(
      snapshot({
        state: 'succeeded',
        sequence: 2,
        status: statusResult,
      }),
    );
    const { result } = renderHook(() => useGitOperation('1'));
    await waitFor(() =>
      expect(result.current.operation?.state).toBe('succeeded'),
    );
    expect(mockedGet).toHaveBeenCalledTimes(1);

    await act(async () => {
      window.dispatchEvent(new Event('focus'));
      document.dispatchEvent(new Event('visibilitychange'));
      await Promise.resolve();
    });
    expect(mockedGet).toHaveBeenCalledTimes(1);
    expect(result.current.isLoading).toBe(false);
    expect(result.current.operation?.status).toEqual(statusResult);
  });

  it.each([
    ['succeeded', { state: 'succeeded' as OperationStatusDto, sequence: 2 }],
    [
      'failed',
      {
        state: 'failed' as OperationStatusDto,
        sequence: 2,
        error: alreadyFinishedError,
      },
    ],
    [
      'cancelled',
      {
        state: 'cancelled' as OperationStatusDto,
        sequence: 2,
        error: cancelledError,
      },
    ],
  ])('skips focus recovery for terminal %s state', async (_label, overrides) => {
    mockedGet.mockResolvedValueOnce(snapshot(overrides));
    const { result } = renderHook(() => useGitOperation('1'));
    await waitFor(() =>
      expect(result.current.operation?.state).toBe(overrides.state),
    );
    expect(mockedGet).toHaveBeenCalledTimes(1);

    await act(async () => {
      window.dispatchEvent(new Event('focus'));
      document.dispatchEvent(new Event('visibilitychange'));
      await Promise.resolve();
    });
    expect(mockedGet).toHaveBeenCalledTimes(1);
    expect(result.current.isLoading).toBe(false);
  });

  it('recovers running operations on focus and visibility without parallel requests or loading toggle', async () => {
    mockedGet.mockResolvedValueOnce(snapshot());
    const recovery = deferred<GetOperationResponse>();
    mockedGet.mockReturnValueOnce(recovery.promise);
    const { result } = renderHook(() => useGitOperation('1'));
    await waitFor(() =>
      expect(result.current.operation?.state).toBe('running'),
    );
    expect(result.current.isLoading).toBe(false);

    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
      document.dispatchEvent(new Event('visibilitychange'));
      window.dispatchEvent(new Event('focus'));
    });
    await waitFor(() => expect(mockedGet).toHaveBeenCalledTimes(2));
    expect(result.current.isLoading).toBe(false);
    expect(result.current.operation?.state).toBe('running');

    await act(async () => {
      recovery.resolve(
        snapshot({
          state: 'succeeded',
          sequence: 2,
          status: statusResult,
        }),
      );
    });
    await waitFor(() =>
      expect(result.current.operation?.state).toBe('succeeded'),
    );
    expect(mockedGet).toHaveBeenCalledTimes(2);
    expect(result.current.operation?.status).toEqual(statusResult);
  });

  it('keeps manual refresh working and still skips focus after it completes', async () => {
    mockedGet.mockResolvedValueOnce(snapshot());
    mockedGet.mockResolvedValueOnce(
      snapshot({
        state: 'succeeded',
        sequence: 2,
        status: statusResult,
      }),
    );
    const { result } = renderHook(() => useGitOperation('1'));
    await waitFor(() =>
      expect(result.current.operation?.state).toBe('running'),
    );

    await act(async () => {
      await result.current.refresh();
    });
    expect(result.current.operation?.state).toBe('succeeded');
    expect(mockedGet).toHaveBeenCalledTimes(2);

    act(() => {
      window.dispatchEvent(new Event('focus'));
    });
    expect(mockedGet).toHaveBeenCalledTimes(2);
  });

  it('does not lose a terminal event that arrives during the initial Get', async () => {
    const initial = deferred<GetOperationResponse>();
    const terminal = deferred<GetOperationResponse>();
    mockedGet
      .mockReturnValueOnce(initial.promise)
      .mockReturnValueOnce(terminal.promise);
    let eventHandler: ((payload: GitOperationUpdatedEvent) => void) | undefined;
    mockedSubscribe.mockImplementation(async (handler) => {
      eventHandler = handler;
      return () => undefined;
    });

    const { result } = renderHook(() => useGitOperation('1'));
    await waitFor(() => expect(mockedGet).toHaveBeenCalledTimes(1));

    act(() => {
      eventHandler?.({
        operationId: '1',
        state: 'succeeded',
        sequence: 3,
        error: null,
      });
    });
    expect(mockedGet).toHaveBeenCalledTimes(1);

    await act(async () => {
      initial.resolve(snapshot({ state: 'running', sequence: 1 }));
    });
    await waitFor(() => expect(mockedGet).toHaveBeenCalledTimes(2));
    await act(async () => {
      terminal.resolve(
        snapshot({
          state: 'succeeded',
          sequence: 3,
          status: statusResult,
        }),
      );
    });
    await waitFor(() =>
      expect(result.current.operation?.status).toEqual(statusResult),
    );
    expect(result.current.operation?.state).toBe('succeeded');
    expect(result.current.isLoading).toBe(false);
  });

  it('handles a terminal event delivered before subscription resolves', async () => {
    const subscribe = deferred<UnlistenFn>();
    let eventHandler: ((payload: GitOperationUpdatedEvent) => void) | undefined;
    mockedSubscribe.mockImplementation((handler) => {
      eventHandler = handler;
      return subscribe.promise;
    });
    mockedGet.mockResolvedValueOnce(
      snapshot({
        state: 'succeeded',
        sequence: 3,
        status: statusResult,
      }),
    );
    const unlisten = vi.fn();
    const { result, unmount } = renderHook(() => useGitOperation('1'));
    await waitFor(() =>
      expect(mockedSubscribe).toHaveBeenCalledTimes(1),
    );
    expect(mockedGet).not.toHaveBeenCalled();

    act(() => {
      eventHandler?.({
        operationId: '1',
        state: 'succeeded',
        sequence: 3,
        error: null,
      });
    });
    expect(mockedGet).not.toHaveBeenCalled();

    await act(async () => {
      subscribe.resolve(unlisten);
    });
    await waitFor(() =>
      expect(result.current.operation?.status).toEqual(statusResult),
    );
    expect(mockedGet).toHaveBeenCalledTimes(1);
    expect(result.current.operation?.state).toBe('succeeded');
    unmount();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it('cancels once while a cancellation is pending and handles repeated support', async () => {
    mockedGet.mockResolvedValueOnce(snapshot());
    const cancel = deferred<Awaited<ReturnType<typeof cancelGitOperation>>>();
    mockedCancel.mockReturnValueOnce(cancel.promise);
    mockedGet.mockResolvedValueOnce(
      snapshot({
        state: 'cancelled',
        sequence: 3,
        error: cancelledError,
      }),
    );
    const { result } = renderHook(() => useGitOperation('1'));
    await waitFor(() =>
      expect(result.current.operation?.state).toBe('running'),
    );

    let firstPromise: Promise<void> | undefined;
    let secondPromise: Promise<void> | undefined;
    act(() => {
      firstPromise = result.current.cancel();
      secondPromise = result.current.cancel();
    });
    expect(mockedCancel).toHaveBeenCalledTimes(1);
    expect(mockedCancel).toHaveBeenCalledWith('1');
    expect(result.current.isCancelling).toBe(true);

    await act(async () => {
      cancel.resolve({
        operationId: '1',
        state: 'cancelling',
        accepted: true,
      });
      await Promise.all([firstPromise, secondPromise]);
    });
    await waitFor(() =>
      expect(result.current.operation?.state).toBe('cancelled'),
    );
    expect(result.current.operation?.error).toEqual(cancelledError);
    expect(result.current.isCancelling).toBe(false);
    expect(mockedCancel).toHaveBeenCalledTimes(1);
  });

  it('handles cancel racing with a terminal event without overwriting terminal state', async () => {
    mockedGet.mockResolvedValueOnce(snapshot());
    const cancel = deferred<Awaited<ReturnType<typeof cancelGitOperation>>>();
    mockedCancel.mockReturnValueOnce(cancel.promise);
    let eventHandler: ((payload: GitOperationUpdatedEvent) => void) | undefined;
    mockedSubscribe.mockImplementation(async (handler) => {
      eventHandler = handler;
      return () => undefined;
    });
    mockedGet.mockResolvedValue(
      snapshot({
        state: 'succeeded',
        sequence: 4,
        status: statusResult,
      }),
    );
    const { result } = renderHook(() => useGitOperation('1'));
    await waitFor(() =>
      expect(result.current.operation?.state).toBe('running'),
    );

    let cancelPromise: Promise<void> | undefined;
    act(() => {
      cancelPromise = result.current.cancel();
    });
    await waitFor(() => expect(mockedCancel).toHaveBeenCalledTimes(1));

    act(() => {
      eventHandler?.({
        operationId: '1',
        state: 'succeeded',
        sequence: 4,
        error: null,
      });
    });
    await waitFor(() =>
      expect(result.current.operation?.status).toEqual(statusResult),
    );
    await act(async () => {
      cancel.resolve({
        operationId: '1',
        state: 'cancelling',
        accepted: true,
      });
      await cancelPromise;
    });
    expect(result.current.operation?.state).toBe('succeeded');
    expect(result.current.operation?.status).toEqual(statusResult);
    expect(result.current.error).toBeNull();
  });

  it('reconciles OPERATION_ALREADY_FINISHED as a terminal state without fake success', async () => {
    mockedGet.mockResolvedValueOnce(snapshot());
    mockedCancel.mockRejectedValueOnce(alreadyFinishedError);
    mockedGet.mockResolvedValueOnce(
      snapshot({
        state: 'succeeded',
        sequence: 3,
        status: statusResult,
      }),
    );
    const { result } = renderHook(() => useGitOperation('1'));
    await waitFor(() =>
      expect(result.current.operation?.state).toBe('running'),
    );

    await act(async () => {
      await result.current.cancel();
    });
    await waitFor(() =>
      expect(result.current.operation?.state).toBe('succeeded'),
    );
    expect(result.current.operation?.status).toEqual(statusResult);
    expect(result.current.error).toBeNull();
    expect(result.current.isCancelling).toBe(false);
    expect(mockedGet).toHaveBeenCalledTimes(2);
  });

  it('reports OPERATION_NOT_FOUND from cancel safely without leaving loading state', async () => {
    mockedGet.mockResolvedValueOnce(snapshot());
    mockedCancel.mockRejectedValueOnce(notFoundError);
    const { result } = renderHook(() => useGitOperation('1'));
    await waitFor(() =>
      expect(result.current.operation?.state).toBe('running'),
    );

    await act(async () => {
      await result.current.cancel();
    });
    expect(result.current.error?.code).toBe('OPERATION_NOT_FOUND');
    expect(result.current.operation).toBeNull();
    expect(result.current.isLoading).toBe(false);
    expect(result.current.isCancelling).toBe(false);
  });

  it('clears loading and exposes IPC errors when Get fails', async () => {
    const ipcError: AppError = {
      category: 'Unavailable',
      code: 'INTERNAL_ERROR',
      message: 'The operation could not be read.',
      retryable: true,
    };
    mockedGet.mockRejectedValueOnce(ipcError);
    const { result } = renderHook(() => useGitOperation('1'));
    await waitFor(() =>
      expect(result.current.error?.code).toBe('INTERNAL_ERROR'),
    );
    expect(result.current.isLoading).toBe(false);
    expect(result.current.operation).toBeNull();
  });

  it('continues loading state after subscribe failure and cleans up expired operation listener', async () => {
    mockedSubscribe.mockRejectedValueOnce(new Error('listen failed'));
    mockedGet.mockRejectedValueOnce(notFoundError);
    const { result, rerender } = renderHook(
      ({ id }: { id: string | null }) => useGitOperation(id),
      { initialProps: { id: '1' } as { id: string | null } },
    );
    await waitFor(() =>
      expect(result.current.error?.code).toBe('OPERATION_NOT_FOUND'),
    );
    expect(result.current.operation).toBeNull();
    expect(result.current.isLoading).toBe(false);
    expect(mockedGet).toHaveBeenCalledTimes(1);

    rerender({ id: null });
    expect(mockedGet).toHaveBeenCalledTimes(1);
    expect(result.current.isLoading).toBe(false);
  });

  it('does not request cancellation for an already terminal operation', async () => {
    mockedGet.mockResolvedValueOnce(
      snapshot({
        state: 'succeeded',
        sequence: 2,
        status: statusResult,
      }),
    );
    const { result } = renderHook(() => useGitOperation('1'));
    await waitFor(() =>
      expect(result.current.operation?.state).toBe('succeeded'),
    );

    await act(async () => {
      await result.current.cancel();
    });
    expect(mockedCancel).not.toHaveBeenCalled();
    expect(result.current.operation?.state).toBe('succeeded');
    expect(result.current.operation?.status).toEqual(statusResult);
    expect(result.current.error).toBeNull();
  });

  it('does not request cancellation again when operation is already cancelling', async () => {
    mockedGet.mockResolvedValueOnce(snapshot());
    let eventHandler: ((payload: GitOperationUpdatedEvent) => void) | undefined;
    mockedSubscribe.mockImplementation(async (handler) => {
      eventHandler = handler;
      return () => undefined;
    });
    const { result } = renderHook(() => useGitOperation('1'));
    await waitFor(() =>
      expect(result.current.operation?.state).toBe('running'),
    );
    act(() => {
      eventHandler?.({
        operationId: '1',
        state: 'cancelling',
        sequence: 2,
        error: null,
      });
    });
    expect(result.current.operation?.state).toBe('cancelling');

    await act(async () => {
      await result.current.cancel();
    });
    expect(mockedCancel).not.toHaveBeenCalled();
    expect(result.current.operation?.state).toBe('cancelling');
  });

  it('does not treat an unconfirmed silent cancellation as successful', async () => {
    mockedCancel.mockResolvedValueOnce({
      operationId: '1',
      state: 'cancelling',
      accepted: false,
    });
    await expect(cancelOperationSilently('1')).resolves.toBe(false);

    mockedCancel.mockRejectedValueOnce(alreadyFinishedError);
    await expect(cancelOperationSilently('1')).resolves.toBe(false);

    mockedCancel.mockRejectedValueOnce(notFoundError);
    await expect(cancelOperationSilently('1')).resolves.toBe(false);

    mockedCancel.mockResolvedValueOnce({
      operationId: '1',
      state: 'cancelling',
      accepted: true,
    });
    await expect(cancelOperationSilently('1')).resolves.toBe(true);
  });

  it('cleans up listener on operation change and unmount', async () => {
    const unlistenFirst = vi.fn();
    const unlistenSecond = vi.fn();
    mockedSubscribe
      .mockResolvedValueOnce(unlistenFirst)
      .mockResolvedValueOnce(unlistenSecond);
    mockedGet.mockResolvedValue(snapshot({ operationId: '1' }));
    const { rerender, unmount } = renderHook(
      ({ id }: { id: string | null }) => useGitOperation(id),
      { initialProps: { id: '1' } as { id: string | null } },
    );
    await waitFor(() => expect(mockedSubscribe).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(mockedGet).toHaveBeenCalledTimes(1));

    rerender({ id: '2' });
    expect(unlistenFirst).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(mockedSubscribe).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(mockedGet).toHaveBeenCalledTimes(2));

    unmount();
    expect(unlistenSecond).toHaveBeenCalledTimes(1);
  });
});
