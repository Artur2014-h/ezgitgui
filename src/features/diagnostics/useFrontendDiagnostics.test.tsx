import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

vi.mock('../../services/ipc/diagnosticsService', () => ({
  reportDiagnostic: vi.fn().mockResolvedValue(undefined),
}));

import { reportDiagnostic } from '../../services/ipc/diagnosticsService';
import { useFrontendDiagnostics } from './useFrontendDiagnostics';

describe('useFrontendDiagnostics', () => {
  it('reports window errors and removes listeners on unmount', () => {
    const mockedReport = vi.mocked(reportDiagnostic);
    mockedReport.mockClear();
    const { unmount } = renderHook(() => useFrontendDiagnostics());
    act(() => {
      window.dispatchEvent(
        new ErrorEvent('error', {
          message: 'unhandled token=secret C:\\Users\\Alice\\file.ts',
        }),
      );
    });
    expect(mockedReport).toHaveBeenCalledWith(
      expect.objectContaining({
        level: 'error',
        component: 'app-shell',
        operation: 'window.error',
        errorCode: 'FRONTEND_UNHANDLED_ERROR',
      }),
    );
    const calls = mockedReport.mock.calls.length;
    unmount();
    act(() => {
      window.dispatchEvent(new ErrorEvent('error', { message: 'after unmount' }));
    });
    expect(mockedReport.mock.calls.length).toBe(calls);
  });

  it('supports unhandled rejection events', () => {
    const mockedReport = vi.mocked(reportDiagnostic);
    mockedReport.mockClear();
    renderHook(() => useFrontendDiagnostics());
    act(() => {
      const event = new Event('unhandledrejection') as PromiseRejectionEvent;
      Object.defineProperty(event, 'reason', {
        value: new Error('rejected reason'),
      });
      window.dispatchEvent(event);
    });
    expect(mockedReport).toHaveBeenCalledWith(
      expect.objectContaining({
        operation: 'window.unhandledrejection',
        errorCode: 'FRONTEND_UNHANDLED_ERROR',
      }),
    );
  });
});
