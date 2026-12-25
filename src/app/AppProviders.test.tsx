import { beforeEach, describe, expect, it, vi } from 'vitest';
import userEvent from '@testing-library/user-event';
import { render, screen, waitFor, within } from '@testing-library/react';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
}));
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(),
}));

import { invoke, type InvokeArgs } from '@tauri-apps/api/core';
import { listen, type EventCallback } from '@tauri-apps/api/event';

import { AppShell } from './AppShell';
import { AppProviders } from './AppProviders';
import appStyles from './AppShell.module.css';
import { resetUiStore } from '../test/testUtils';
import { useAppStore } from '../stores/appStore';
import { isRecord, type GetAppInfoResponse, type SettingsDto } from '../types/ipc';

const mockedInvoke = vi.mocked(invoke);
const mockedListen = vi.mocked(listen);

const appInfo: GetAppInfoResponse = {
  name: 'ezgitgui',
  version: '0.1.0',
  ipcProtocolVersion: 4,
  schemaVersion: 1,
};

function setupBackend(initial: SettingsDto) {
  let current = initial;
  const info = appInfo;
  let failAppInfo = false;
  let settingsGetCalls = 0;
  let nextOperation = 1;
  const statusCalls: string[] = [];
  mockedInvoke.mockImplementation(async (command: string, args?: InvokeArgs) => {
    switch (command) {
      case 'git_get_repository_state':
        return {
          admissionState: 'open',
          recoveryRequired: false,
          writeAllowed: true,
          recoveryIssues: [],
        };
      case 'git_start_status': {
        const request = isRecord(args) ? args.request : undefined;
        if (isRecord(request) && typeof request.repositoryPath === 'string') {
          statusCalls.push(request.repositoryPath);
        }
        return { operationId: String(nextOperation++), state: 'running' };
      }
      case 'git_get_operation': {
        const request = isRecord(args) ? args.request : undefined;
        const operationId =
          isRecord(request) && typeof request.operationId === 'string'
            ? request.operationId
            : '1';
        return {
          operationId,
          state: 'succeeded',
          sequence: 1,
          status: { files: [] },
          fileDiff: null,
          writeResult: null,
          historyResult: null,
          commitDiffResult: null,
          error: null,
        };
      }
      case 'app_get_info':
        if (failAppInfo) {
          throw {
            category: 'Database',
            code: 'DB_INIT_FAILED',
            message: 'The local database could not be initialized.',
            retryable: false,
          };
        }
        return info;
      case 'settings_get':
        settingsGetCalls += 1;
        return { settings: current };
      case 'settings_update': {
        const request = isRecord(args) ? args.request : undefined;
        if (
          isRecord(request) &&
          isRecord(request.settings)
        ) {
          const settings = request.settings;
          current = {
            locale: settings.locale === 'ru' ? 'ru' : 'en',
            theme:
              settings.theme === 'dark'
                ? 'dark'
                : settings.theme === 'light'
                  ? 'light'
                  : 'system',
            mode: settings.mode === 'advanced' ? 'advanced' : 'simple',
          };
        }
        return { settings: current };
      }
      case 'report_frontend_diagnostic':
        return { accepted: true };
      default:
        throw new Error(`Unexpected command ${command}`);
    }
  });
  return {
    setSettings(next: SettingsDto) {
      current = next;
    },
    setFailAppInfo(value: boolean) {
      failAppInfo = value;
    },
    settingsGetCalls: () => settingsGetCalls,
    statusCalls: () => statusCalls,
    info: () => info,
  };
}

describe('AppProviders + AppShell', () => {
  beforeEach(() => {
    resetUiStore();
    mockedInvoke.mockReset();
    mockedListen.mockReset();
    mockedListen.mockResolvedValue(vi.fn());
    document.documentElement.removeAttribute('data-theme');
  });

  it('boots, shows App Info, navigates to Settings and applies confirmed locale/theme only after save', async () => {
    setupBackend({ locale: 'en', theme: 'light', mode: 'simple' });
    const unlisten = vi.fn();
    let eventCallback: EventCallback<unknown> | undefined;
    mockedListen.mockImplementation(async (_event, handler) => {
      eventCallback = handler;
      return unlisten;
    });
    const user = userEvent.setup();
    const { unmount } = render(
      <AppProviders>
        <AppShell />
      </AppProviders>,
    );

    expect(
      await screen.findByText('Application information'),
    ).toBeVisible();
    expect(mockedListen).toHaveBeenCalledWith(
      'settings-updated',
      expect.any(Function),
    );
    expect(screen.getByText('0.1.0')).toBeVisible();
    expect(document.documentElement.dataset.theme).toBe('light');

    await user.click(screen.getByRole('button', { name: 'Settings' }));
    expect(await screen.findByRole('heading', { name: 'Settings' })).toBeVisible();

    await user.selectOptions(screen.getByLabelText('Language'), 'ru');
    await user.selectOptions(screen.getByLabelText('Theme'), 'dark');
    expect(document.documentElement.dataset.theme).toBe('light');
    expect(screen.getByText('You have unsaved changes.')).toBeVisible();
    await user.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Настройки сохранены.')).toBeVisible();
    await waitFor(() =>
      expect(document.documentElement.dataset.theme).toBe('dark'),
    );
    expect(await screen.findByRole('heading', { name: 'Настройки' })).toBeVisible();
    expect(screen.getByText('Настройки успешно сохранены.')).toBeVisible();
    expect(mockedInvoke).toHaveBeenCalledWith('settings_update', {
      request: {
        settings: { locale: 'ru', theme: 'dark', mode: 'simple' },
      },
    });

    // The event invalidates the settings query and causes a fresh IPC read.
    const getCallsBefore = (mockedInvoke.mock.calls.filter(([cmd]) => cmd === 'settings_get')).length;
    eventCallback?.({
      event: 'settings-updated',
      id: 1,
      payload: { settings: { locale: 'ru', theme: 'dark', mode: 'simple' } },
    });
    await waitFor(() =>
      expect(
        mockedInvoke.mock.calls.filter(([cmd]) => cmd === 'settings_get').length,
      ).toBeGreaterThan(getCallsBefore),
    );

    await user.click(screen.getByRole('button', { name: 'Изменения' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Изменения' }),
    ).toBeVisible();
    expect(appStyles.contentChanges).toBeTruthy();
    expect(screen.getByRole('main').className.split(' ')).toContain(
      appStyles.contentChanges,
    );
    expect(screen.getByText('Репозиторий не выбран')).toBeVisible();
    expect(mockedInvoke).not.toHaveBeenCalledWith(
      'git_start_status',
      expect.anything(),
    );

    unmount();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it('shows bootstrap error and retries app info request', async () => {
    const backend = setupBackend({ locale: 'en', theme: 'system', mode: 'simple' });
    backend.setFailAppInfo(true);
    const user = userEvent.setup();
    render(
      <AppProviders>
        <AppShell />
      </AppProviders>,
    );
    expect(await screen.findByText('Failed to load application data.')).toBeVisible();
    expect(screen.getByText('Error code: DB_INIT_FAILED')).toBeVisible();
    backend.setFailAppInfo(false);
    await user.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await screen.findByText('Application information')).toBeVisible();
  });

  it('refetches settings through IPC when Settings section mounts again', async () => {
    setupBackend({ locale: 'en', theme: 'system', mode: 'simple' });
    const user = userEvent.setup();
    render(
      <AppProviders>
        <AppShell />
      </AppProviders>,
    );
    await screen.findByText('Application information');
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    await screen.findByLabelText('Language');
    const before = (mockedInvoke.mock.calls.filter(([cmd]) => cmd === 'settings_get')).length;
    await user.click(screen.getByRole('button', { name: 'About' }));
    await screen.findByText('Application information');
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    await screen.findByLabelText('Language');
    await waitFor(() =>
      expect(
        mockedInvoke.mock.calls.filter(([cmd]) => cmd === 'settings_get').length,
      ).toBeGreaterThan(before),
    );
  });

  it('keeps the repository field visible and active context persistent across tabs', async () => {
    const backend = setupBackend({ locale: 'en', theme: 'system', mode: 'simple' });
    const user = userEvent.setup();
    render(
      <AppProviders>
        <AppShell />
      </AppProviders>,
    );
    await screen.findByText('Application information');
    const repositoryInput = screen.getByLabelText('Repository path');
    expect(repositoryInput).toBeVisible();
    expect(useAppStore.getState().activeRepositoryPath).toBe('');

    await user.type(repositoryInput, 'C:/repo');
    await user.click(screen.getByRole('button', { name: 'Open' }));
    expect(await screen.findByText('Active repository: C:/repo')).toBeVisible();
    expect(useAppStore.getState().activeRepositoryPath).toBe('C:/repo');
    expect(mockedInvoke).toHaveBeenCalledWith('git_get_repository_state', {
      request: { repositoryPath: 'C:/repo' },
    });

    await user.click(screen.getByRole('button', { name: 'Changes' }));
    expect(await screen.findByRole('heading', { name: 'Changes' })).toBeVisible();
    expect(screen.getByLabelText('Repository path')).toBe(repositoryInput);
    expect(repositoryInput).toHaveValue('C:/repo');
    await waitFor(() =>
      expect(backend.statusCalls()).toContain('C:/repo'),
    );

    await user.click(screen.getByRole('button', { name: 'Git Operations' }));
    expect(
      await screen.findByRole('heading', { name: 'Git Operations' }),
    ).toBeVisible();
    expect(screen.getByLabelText('Repository path')).toBe(repositoryInput);
    expect(repositoryInput).toHaveValue('C:/repo');
    expect(useAppStore.getState().activeRepositoryPath).toBe('C:/repo');
    expect(
      await screen.findByRole('button', { name: /Stage selected/ }),
    ).toBeVisible();

    await user.click(screen.getByRole('button', { name: 'About' }));
    expect(await screen.findByText('Application information')).toBeVisible();
    expect(screen.getByLabelText('Repository path')).toBeVisible();
    expect(screen.getByLabelText('Repository path')).toHaveValue('C:/repo');
    expect(useAppStore.getState().activeRepositoryPath).toBe('C:/repo');
  });

  it('renders tabs in Changes → History → Git Operations → Settings → About order with localized active state', async () => {
    const cases = [
      {
        settings: { locale: 'en', theme: 'system', mode: 'simple' } as SettingsDto,
        navLabel: 'Primary navigation',
        labels: ['Changes', 'History', 'Git Operations', 'Settings', 'About'],
      },
      {
        settings: { locale: 'ru', theme: 'system', mode: 'simple' } as SettingsDto,
        navLabel: 'Основная навигация',
        labels: ['Изменения', 'История', 'Git-операции', 'Настройки', 'О приложении'],
      },
    ];
    for (const item of cases) {
      resetUiStore();
      setupBackend(item.settings);
      const user = userEvent.setup();
      const view = render(
        <AppProviders>
          <AppShell />
        </AppProviders>,
      );
      const nav = await screen.findByRole('navigation', {
        name: item.navLabel,
      });
      const buttons = within(nav).getAllByRole('button');
      expect(
        buttons.map(
          (button) =>
            button.querySelector('span:last-child')?.textContent?.trim(),
        ),
      ).toEqual(item.labels);
      expect(buttons[4]).toHaveAttribute('aria-current', 'page');
      await user.click(buttons[2]!);
      expect(buttons[2]).toHaveAttribute('aria-current', 'page');
      expect(buttons[4]).not.toHaveAttribute('aria-current');
      expect(useAppStore.getState().activeSection).toBe('operations');
      view.unmount();
    }
  });
});
