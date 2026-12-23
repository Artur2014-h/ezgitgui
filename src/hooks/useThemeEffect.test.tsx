import { act, renderHook, waitFor } from '@testing-library/react';
import { QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
}));

import { invoke } from '@tauri-apps/api/core';

import { useThemeEffect } from './useThemeEffect';
import { createTestQueryClient } from '../test/testUtils';
import { queryKeys } from './queryKeys';
import type { SettingsDto } from '../types/ipc';

const mockedInvoke = vi.mocked(invoke);
const currentSettings: SettingsDto = { locale: 'en', theme: 'light', mode: 'simple' };

function wrapperFor(queryClient: ReturnType<typeof createTestQueryClient>) {
  return function Wrapper({ children }: { children: ReactNode }) {
    return (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    );
  };
}

describe('useThemeEffect', () => {
  beforeEach(() => {
    mockedInvoke.mockReset();
    mockedInvoke.mockImplementation(async (command: string) => {
      if (command === 'settings_get') {
        return { settings: currentSettings };
      }
      return { accepted: true };
    });
    document.documentElement.removeAttribute('data-theme');
  });

  it('applies confirmed theme changes and reacts to system preference changes', async () => {
    let darkMatches = false;
    let listener: ((event: MediaQueryListEvent) => void) | undefined;
    const originalMatchMedia = window.matchMedia;
    window.matchMedia = vi.fn().mockImplementation((query: string) => ({
      get matches() {
        return darkMatches;
      },
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn((_event: string, handler: (event: MediaQueryListEvent) => void) => {
        listener = handler;
      }),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }));

    const queryClient = createTestQueryClient();
    const { unmount } = renderHook(() => useThemeEffect(), {
      wrapper: wrapperFor(queryClient),
    });
    await waitFor(() =>
      expect(document.documentElement.dataset.theme).toBe('light'),
    );

    await act(async () => {
      queryClient.setQueryData(queryKeys.settings, {
        settings: { locale: 'en', theme: 'dark', mode: 'simple' },
      });
    });
    await waitFor(() =>
      expect(document.documentElement.dataset.theme).toBe('dark'),
    );

    await act(async () => {
      queryClient.setQueryData(queryKeys.settings, {
        settings: { locale: 'en', theme: 'system', mode: 'simple' },
      });
    });
    await waitFor(() => expect(listener).toBeDefined());
    act(() => {
      darkMatches = true;
      listener?.({ matches: true } as MediaQueryListEvent);
    });
    await waitFor(() =>
      expect(document.documentElement.dataset.theme).toBe('dark'),
    );

    unmount();
    window.matchMedia = originalMatchMedia;
  });
});
