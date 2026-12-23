import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
}));

import { invoke } from '@tauri-apps/api/core';

import { getAppInfo } from './appService';
import {
  FrontendDiagnosticReporter,
  sanitizeFrontendDiagnosticMessage,
} from './diagnosticsService';
import { getSettings, updateSettings } from './settingsService';
import type {
  ReportFrontendDiagnosticRequest,
  ReportFrontendDiagnosticResponse,
  SettingsDto,
} from '../../types/ipc';

const mockedInvoke = vi.mocked(invoke);
const settings: SettingsDto = {
  locale: 'ru',
  theme: 'dark',
  mode: 'advanced',
};

describe('IPC services', () => {
  beforeEach(() => {
    mockedInvoke.mockReset();
  });

  it('calls app_get_info and returns validated DTO', async () => {
    mockedInvoke.mockResolvedValue({
      name: 'ezgitgui',
      version: '0.1.0',
      ipcProtocolVersion: 1,
      schemaVersion: 1,
    });
    const result = await getAppInfo();
    expect(result.name).toBe('ezgitgui');
    expect(mockedInvoke).toHaveBeenCalledWith('app_get_info', undefined);
  });

  it('rejects invalid response shapes with a safe internal error', async () => {
    mockedInvoke.mockResolvedValue({ invalid: true });
    await expect(getAppInfo()).rejects.toMatchObject({
      category: 'Internal',
      code: 'INTERNAL_ERROR',
      message: 'Received an invalid response from the backend.',
    });
  });

  it('uses exact settings_update request argument shape', async () => {
    mockedInvoke.mockResolvedValue({ settings });
    const result = await updateSettings(settings);
    expect(mockedInvoke).toHaveBeenCalledWith('settings_update', {
      request: { settings },
    });
    expect(result.settings).toEqual(settings);
  });

  it('calls settings_get', async () => {
    mockedInvoke.mockResolvedValue({ settings });
    const result = await getSettings();
    expect(mockedInvoke).toHaveBeenCalledWith('settings_get', undefined);
    expect(result.settings.locale).toBe('ru');
  });

  it('normalizes rejected IPC errors without leaking arbitrary data', async () => {
    mockedInvoke.mockRejectedValue(new Error('C:\\secret\\path'));
    await expect(getSettings()).rejects.toMatchObject({
      category: 'Internal',
      code: 'INTERNAL_ERROR',
      message: 'An unexpected error occurred.',
    });
  });
});

describe('frontend diagnostics', () => {
  it('sanitizes secrets, absolute paths and stack traces', () => {
    const sanitized = sanitizeFrontendDiagnosticMessage(
      'failed Bearer abc123 token=secret C:\\Users\\Alice\\app.tsx\n    at render (C:\\Users\\Alice\\app.tsx:1:2)',
    );
    expect(sanitized).not.toContain('abc123');
    expect(sanitized).not.toContain('secret');
    expect(sanitized).not.toContain('C:\\Users');
    expect(sanitized).not.toContain('render');
    expect(sanitized).toContain('[REDACTED]');
    expect(sanitized).toContain('[path]');
  });

  it('redacts authorization headers and assignments in all supported forms', () => {
    const cases: [string, string][] = [
      ['Authorization: Bearer fakeBearer123', 'fakeBearer123'],
      ['authorization: basic fakeBasic123', 'fakeBasic123'],
      ['AUTHORIZATION = bearer fakeEquals123', 'fakeEquals123'],
      ['authorization=bearer fakeLower123', 'fakeLower123'],
    ];
    for (const [raw, secret] of cases) {
      const sanitized = sanitizeFrontendDiagnosticMessage(raw);
      expect(sanitized).not.toContain(secret);
      expect(sanitized).toContain('[REDACTED]');
    }
  });

  it('redacts cookie and set-cookie headers with multiple cookies', () => {
    const values = [
      'Cookie: session=fakeSessionValue; theme=fakeThemeValue; token=fakeCookieToken',
      'Set-Cookie: session=fakeSetCookieValue; Path=/; HttpOnly',
      'cookie: session=fakeLowerCookieValue',
    ];
    for (const raw of values) {
      const sanitized = sanitizeFrontendDiagnosticMessage(raw);
      expect(sanitized).not.toContain('fakeSessionValue');
      expect(sanitized).not.toContain('fakeSetCookieValue');
      expect(sanitized).not.toContain('fakeThemeValue');
      expect(sanitized).not.toContain('fakeCookieToken');
      expect(sanitized).not.toContain('fakeLowerCookieValue');
      expect(sanitized).toContain('[REDACTED]');
    }
  });

  it('redacts sensitive keys with colons, equals signs and spaces around separators', () => {
    const cases: [string, string][] = [
      ['token: fakeColonToken', 'fakeColonToken'],
      ['token = fakeEqualsToken', 'fakeEqualsToken'],
      ['api_key: fakeApiKey', 'fakeApiKey'],
      ['PASSWORD : fakePassword', 'fakePassword'],
      ['secret = fakeSecret', 'fakeSecret'],
      ['access_token: fakeAccessToken', 'fakeAccessToken'],
      ['refresh_token = fakeRefreshToken', 'fakeRefreshToken'],
      ['my_api_key=fakeEmbeddedKey', 'fakeEmbeddedKey'],
    ];
    for (const [raw, secret] of cases) {
      const sanitized = sanitizeFrontendDiagnosticMessage(raw);
      expect(sanitized).not.toContain(secret);
      expect(sanitized).toContain('[REDACTED]');
    }
  });

  it('redacts github token prefixes and multiple secrets in mixed text', () => {
    const raw =
      'failed login token: fakeMixedToken ghp_fakeGithubPat github_pat_fakeFinePat password = fakeMixedPassword gho_fakeO ghu_fakeU ghs_fakeS ghr_fakeR';
    const sanitized = sanitizeFrontendDiagnosticMessage(raw);
    for (const secret of [
      'fakeMixedToken',
      'ghp_fakeGithubPat',
      'github_pat_fakeFinePat',
      'fakeMixedPassword',
      'gho_fakeO',
      'ghu_fakeU',
      'ghs_fakeS',
      'ghr_fakeR',
    ]) {
      expect(sanitized).not.toContain(secret);
    }
    expect(sanitized).toContain('failed login');
    expect(sanitized).toContain('[REDACTED]');
  });

  it('redacts windows paths with spaces, quotes, brackets and separators', () => {
    const quoted = sanitizeFrontendDiagnosticMessage(
      'failed opening "C:\\Users\\Alice\\My Documents\\My File.txt" while loading',
    );
    expect(quoted).not.toContain('C:\\Users');
    expect(quoted).not.toContain('My Documents');
    expect(quoted).not.toContain('My File');
    expect(quoted).toContain('[path]');
    expect(quoted).toContain('while loading');

    const bracketed = sanitizeFrontendDiagnosticMessage(
      'failed opening (C:\\Users\\Alice\\My Documents\\My File.txt) while loading',
    );
    expect(bracketed).not.toContain('C:\\Users');
    expect(bracketed).not.toContain('My Documents');
    expect(bracketed).toContain('while loading');

    const unquoted = sanitizeFrontendDiagnosticMessage(
      'failed C:\\Users\\Alice\\My Documents\\My File.txt raw tail C:\\Users\\Alice\\Second File.txt',
    );
    expect(unquoted).not.toContain('C:\\Users');
    expect(unquoted).not.toContain('My Documents');
    expect(unquoted).not.toContain('Second File');
    expect(unquoted).toContain('[path]');

    const unc = sanitizeFrontendDiagnosticMessage(
      'failed \\\\server\\share\\My Folder\\file.txt',
    );
    expect(unc).not.toContain('server');
    expect(unc).not.toContain('My Folder');
    expect(unc).toContain('[path]');
  });

  it('keeps ordinary safe diagnostic text unchanged', () => {
    expect(
      sanitizeFrontendDiagnosticMessage('settings update completed with 3 warnings'),
    ).toBe('settings update completed with 3 warnings');
    expect(
      sanitizeFrontendDiagnosticMessage('render: completed in 25 ms'),
    ).toBe('render: completed in 25 ms');
    expect(
      sanitizeFrontendDiagnosticMessage('tokenizer initialized'),
    ).toBe('tokenizer initialized');
  });

  it('sends sanitized request and drops unknown error codes', async () => {
    const requests: ReportFrontendDiagnosticRequest[] = [];
    const reporter = new FrontendDiagnosticReporter(async (request) => {
      requests.push(request);
      return { accepted: true };
    });
    await reporter.report({
      level: 'error',
      component: 'settings',
      operation: 'settings.save!',
      message: 'token=secret123 C:\\Users\\Alice\\db.sqlite',
      errorCode: 'NOT_ALLOWED',
    });
    expect(requests).toHaveLength(1);
    expect(requests[0]?.operation).toBe('settings.save');
    expect(requests[0]?.message).toContain('[REDACTED]');
    expect(requests[0]?.message).toContain('[path]');
    expect(requests[0]?.errorCode).toBeUndefined();
  });

  it('rate limits diagnostics in a sliding window and swallows send failures', async () => {
    let now = 1_000;
    let calls = 0;
    const reporter = new FrontendDiagnosticReporter(
      async () => {
        calls += 1;
        return { accepted: true };
      },
      () => now,
    );
    for (let index = 0; index < 25; index += 1) {
      await reporter.report({
        level: 'warn',
        component: 'ipc',
        operation: 'ipc.test',
        message: `event ${index}`,
      });
    }
    expect(calls).toBe(20);
    now += 60_001;
    await reporter.report({
      level: 'warn',
      component: 'ipc',
      operation: 'ipc.test',
      message: 'new window',
    });
    expect(calls).toBe(21);

    const failing = new FrontendDiagnosticReporter(async () => {
      throw new Error('transport failed');
    });
    await expect(
      failing.report({
        level: 'error',
        component: 'ipc',
        operation: 'ipc.test',
        message: 'one failure',
      }),
    ).resolves.toBeUndefined();
  });

  it('sends report_frontend_diagnostic with typed request', async () => {
    const response: ReportFrontendDiagnosticResponse = { accepted: true };
    mockedInvoke.mockResolvedValue(response);
    const reporter = new FrontendDiagnosticReporter(async (request) => {
      return mockedInvoke<ReportFrontendDiagnosticResponse>(
        'report_frontend_diagnostic',
        { request },
      );
    });
    await reporter.report({
      level: 'warn',
      component: 'events',
      operation: 'events.listen',
      message: 'listener failed',
    });
    expect(mockedInvoke).toHaveBeenCalledWith('report_frontend_diagnostic', {
      request: {
        level: 'warn',
        component: 'events',
        operation: 'events.listen',
        message: 'listener failed',
      },
    });
  });
});
