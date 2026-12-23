import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

vi.mock('../services/ipc/diagnosticsService', () => ({
  reportDiagnostic: vi.fn().mockResolvedValue(undefined),
}));

import { reportDiagnostic } from '../services/ipc/diagnosticsService';
import { AppErrorBoundary } from './AppErrorBoundary';
import { I18nProvider } from '../i18n';

function Boom(): never {
  throw new Error('render exploded secret-token=abc C:\\Users\\Alice\\app.tsx');
}

describe('AppErrorBoundary', () => {
  it('renders fallback and reports sanitizable error to diagnostics', () => {
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const mockedReport = vi.mocked(reportDiagnostic);
    render(
      <I18nProvider locale="en">
        <AppErrorBoundary>
          <Boom />
        </AppErrorBoundary>
      </I18nProvider>,
    );

    expect(screen.getByText('The interface hit an unexpected error.')).toBeVisible();
    expect(mockedReport).toHaveBeenCalledWith(
      expect.objectContaining({
        level: 'error',
        component: 'app-shell',
        operation: 'react.error-boundary',
        errorCode: 'FRONTEND_RENDER_ERROR',
      }),
    );
    consoleError.mockRestore();
  });
});
