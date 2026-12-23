import { act, renderHook, waitFor } from '@testing-library/react';
import { QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(),
}));

import { listen, type EventCallback, type UnlistenFn } from '@tauri-apps/api/event';

import {
  SETTINGS_UPDATED_EVENT,
  subscribeSettingsUpdated,
} from './appEvents';
import { useAppEvents } from '../../hooks/useAppEvents';
import { createTestQueryClient } from '../../test/testUtils';
import { queryKeys } from '../../hooks/queryKeys';

const mockedListen = vi.mocked(listen);

describe('useAppEvents', () => {
  beforeEach(() => {
    mockedListen.mockReset();
  });

  it('subscribes once and invalidates settings on valid event', async () => {
    let callback: EventCallback<unknown> | undefined;
    const unlisten = vi.fn();
    mockedListen.mockImplementation(async (_event, handler) => {
      callback = handler;
      return unlisten;
    });
    expect(SETTINGS_UPDATED_EVENT).toBe('settings-updated');
    expect(SETTINGS_UPDATED_EVENT).toMatch(/^[A-Za-z0-9\-/:_]+$/);
    expect(SETTINGS_UPDATED_EVENT).not.toContain('.');
    const queryClient = createTestQueryClient();
    const invalidate = vi.spyOn(queryClient, 'invalidateQueries');
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    );
    const { unmount } = renderHook(() => useAppEvents(), { wrapper });

    await waitFor(() => expect(mockedListen).toHaveBeenCalledTimes(1));
    expect(mockedListen).toHaveBeenCalledWith(
      'settings-updated',
      expect.any(Function),
    );
    act(() => {
      callback?.({
        event: 'settings-updated',
        id: 1,
        payload: {
          settings: { locale: 'ru', theme: 'dark', mode: 'advanced' },
        },
      });
    });
    await waitFor(() =>
      expect(invalidate).toHaveBeenCalledWith({ queryKey: queryKeys.settings }),
    );

    act(() => {
      callback?.({
        event: 'settings-updated',
        id: 2,
        payload: { invalid: true },
      });
    });
    expect(invalidate).toHaveBeenCalledTimes(1);

    unmount();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it('validates and emits settings-updated through the service wrapper', async () => {
    let callback: EventCallback<unknown> | undefined;
    const unlisten = vi.fn();
    mockedListen.mockImplementation(async (_event, handler) => {
      callback = handler;
      return unlisten;
    });
    const received: unknown[] = [];
    const cleanup = await subscribeSettingsUpdated((payload) => {
      received.push(payload);
    });
    expect(mockedListen).toHaveBeenCalledWith(
      SETTINGS_UPDATED_EVENT,
      expect.any(Function),
    );
    callback?.({
      event: SETTINGS_UPDATED_EVENT,
      id: 1,
      payload: { settings: { locale: 'en', theme: 'light', mode: 'simple' } },
    });
    callback?.({
      event: SETTINGS_UPDATED_EVENT,
      id: 2,
      payload: { settings: { locale: 'en', theme: 'light', mode: 'unknown' } },
    });
    expect(received).toEqual([
      { settings: { locale: 'en', theme: 'light', mode: 'simple' } },
    ]);
    cleanup();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it('cleans up listener when unmounted before listen resolves', async () => {
    let resolveListen: ((unlisten: UnlistenFn) => void) | undefined;
    const unlisten = vi.fn();
    mockedListen.mockImplementation(
      () =>
        new Promise<UnlistenFn>((resolve) => {
          resolveListen = resolve;
        }),
    );
    const queryClient = createTestQueryClient();
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    );
    const { unmount } = renderHook(() => useAppEvents(), { wrapper });
    unmount();
    resolveListen?.(unlisten);
    await waitFor(() => expect(unlisten).toHaveBeenCalledTimes(1));
  });
});
