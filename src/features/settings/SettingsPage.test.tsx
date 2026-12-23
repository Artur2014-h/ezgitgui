import { beforeEach, describe, expect, it, vi } from 'vitest';
import userEvent from '@testing-library/user-event';
import { screen, waitFor } from '@testing-library/react';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
}));

import { invoke } from '@tauri-apps/api/core';

import { resetUiStore, renderWithQuery } from '../../test/testUtils';
import { SettingsPage } from './SettingsPage';
import type { AppError, SettingsDto } from '../../types/ipc';

const mockedInvoke = vi.mocked(invoke);
const initialSettings: SettingsDto = {
  locale: 'en',
  theme: 'light',
  mode: 'simple',
};

const initialResponse = { settings: initialSettings };

function mockSettingsGet(settings = initialResponse) {
  mockedInvoke.mockImplementation(async (command: string) => {
    if (command === 'settings_get') {
      return settings;
    }
    throw new Error(`Unexpected command ${command}`);
  });
}

describe('SettingsPage', () => {
  beforeEach(() => {
    resetUiStore();
    mockedInvoke.mockReset();
  });

  it('shows loading state while settings query is pending', () => {
    mockedInvoke.mockImplementation(() => new Promise(() => undefined));
    renderWithQuery(<SettingsPage />);
    expect(screen.getByRole('status')).toHaveTextContent('Loading');
  });

  it('shows backend error safely and retries', async () => {
    const backendError: AppError = {
      category: 'Unavailable',
      code: 'DB_WORKER_UNAVAILABLE',
      message: 'The local database worker is unavailable.',
      retryable: false,
    };
    mockedInvoke.mockImplementation(async (command: string) => {
      if (command === 'settings_get') {
        throw backendError;
      }
      return { settings: initialSettings };
    });
    const user = userEvent.setup();
    renderWithQuery(<SettingsPage />);
    expect(await screen.findByText('Failed to load settings.')).toBeVisible();
    expect(screen.getByText('Error code: DB_WORKER_UNAVAILABLE')).toBeVisible();
    mockedInvoke.mockImplementation(async (command: string) => {
      if (command === 'settings_get') {
        return { settings: initialSettings };
      }
      throw new Error(`Unexpected command ${command}`);
    });
    await user.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await screen.findByLabelText('Language')).toBeVisible();
  });

  it('loads settings, preserves draft on refetch and saves confirmed update', async () => {
    mockSettingsGet();
    const updateResponse = {
      settings: { locale: 'ru', theme: 'dark', mode: 'advanced' },
    };
    mockedInvoke.mockImplementation(async (command: string) => {
      if (command === 'settings_get') {
        return initialResponse;
      }
      if (command === 'settings_update') {
        return updateResponse;
      }
      throw new Error(`Unexpected command ${command}`);
    });
    const user = userEvent.setup();
    const { queryClient } = renderWithQuery(<SettingsPage />);
    const locale = await screen.findByLabelText('Language');
    const theme = screen.getByLabelText('Theme');
    const mode = screen.getByLabelText('Interface mode');
    expect(locale).toHaveValue('en');

    await user.selectOptions(locale, 'ru');
    await user.selectOptions(theme, 'dark');
    await user.selectOptions(mode, 'advanced');
    expect(screen.getByText('You have unsaved changes.')).toBeVisible();
    expect(locale).toHaveValue('ru');

    await user.click(screen.getByRole('button', { name: 'Save settings' }));
    await waitFor(() =>
      expect(screen.getByText('Settings saved.')).toBeVisible(),
    );
    expect(mockedInvoke).toHaveBeenCalledWith('settings_update', {
      request: {
        settings: { locale: 'ru', theme: 'dark', mode: 'advanced' },
      },
    });
    expect(queryClient.getQueryData(['settings'])).toEqual(updateResponse);
  });

  it('keeps unsaved draft and displays error when backend update fails', async () => {
    const failure: AppError = {
      category: 'Database',
      code: 'DB_ERROR',
      message: 'A local database error occurred.',
      retryable: true,
    };
    mockedInvoke.mockImplementation(async (command: string) => {
      if (command === 'settings_get') {
        return initialResponse;
      }
      if (command === 'settings_update') {
        throw failure;
      }
      throw new Error(`Unexpected command ${command}`);
    });
    const user = userEvent.setup();
    const { queryClient } = renderWithQuery(<SettingsPage />);
    const theme = await screen.findByLabelText('Theme');
    await user.selectOptions(theme, 'dark');
    await user.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Could not save settings.')).toBeVisible();
    expect(screen.getByText('A local database error occurred. (DB_ERROR)')).toBeVisible();
    expect(theme).toHaveValue('dark');
    expect(screen.queryByText('Settings saved.')).not.toBeInTheDocument();
    expect(queryClient.getQueryData(['settings'])).toEqual(initialResponse);
  });
});
