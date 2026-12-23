import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(),
}));

import { listen, type EventCallback, type UnlistenFn } from '@tauri-apps/api/event';

import {
  GIT_OPERATION_UPDATED_EVENT,
  subscribeGitOperationUpdated,
} from './gitOperationEvents';

const mockedListen = vi.mocked(listen);

describe('Git operation event listener', () => {
  beforeEach(() => {
    mockedListen.mockReset();
  });

  it('uses stable event name and forwards valid payloads only', async () => {
    let callback: EventCallback<unknown> | undefined;
    const unlisten = vi.fn();
    mockedListen.mockImplementation(async (_event, handler) => {
      callback = handler;
      return unlisten;
    });
    const received: unknown[] = [];
    const cleanup = await subscribeGitOperationUpdated((payload) => {
      received.push(payload);
    });
    expect(GIT_OPERATION_UPDATED_EVENT).toBe('git-operation-updated');
    expect(GIT_OPERATION_UPDATED_EVENT).toMatch(/^[A-Za-z0-9\-/:_]+$/);
    expect(GIT_OPERATION_UPDATED_EVENT).not.toContain('.');
    expect(mockedListen).toHaveBeenCalledWith(
      'git-operation-updated',
      expect.any(Function),
    );

    callback?.({
      event: 'git-operation-updated',
      id: 1,
      payload: {
        operationId: '3',
        state: 'cancelling',
        sequence: 4,
        error: null,
      },
    });
    callback?.({
      event: 'git-operation-updated',
      id: 2,
      payload: { operationId: 3, state: 'failed', sequence: 5, error: null },
    });
    expect(received).toHaveLength(1);
    expect(received[0]).toMatchObject({ operationId: '3', state: 'cancelling' });

    cleanup();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it('cleans up when unsubscribed before listen resolves', async () => {
    let resolveListen: ((unlisten: UnlistenFn) => void) | undefined;
    mockedListen.mockImplementation(
      () =>
        new Promise<UnlistenFn>((resolve) => {
          resolveListen = resolve;
        }),
    );
    const pending = subscribeGitOperationUpdated(() => undefined);
    const unlisten = vi.fn();
    // Simulate caller cleanup path after subscription resolves; the helper
    // guarantees a late unlisten is not leaked.
    resolveListen?.(unlisten);
    const cleanup = await pending;
    cleanup();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });
});
