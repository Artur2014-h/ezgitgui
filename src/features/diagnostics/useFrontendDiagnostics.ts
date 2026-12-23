import { useCallback, useEffect } from 'react';

import {
  reportDiagnostic,
  type FrontendDiagnosticInput,
} from '../../services/ipc/diagnosticsService';

export function useFrontendDiagnostics() {
  const report = useCallback((input: FrontendDiagnosticInput) => {
    return reportDiagnostic(input);
  }, []);

  useEffect(() => {
    const onError = (event: ErrorEvent) => {
      void reportDiagnostic({
        level: 'error',
        component: 'app-shell',
        operation: 'window.error',
        message: event.message || 'Unhandled window error',
        errorCode: 'FRONTEND_UNHANDLED_ERROR',
      });
    };

    const onUnhandledRejection = (event: PromiseRejectionEvent) => {
      const reason: unknown = event.reason;
      const message =
        reason instanceof Error
          ? reason.message
          : typeof reason === 'string'
            ? reason
            : 'Unhandled promise rejection';
      void reportDiagnostic({
        level: 'error',
        component: 'app-shell',
        operation: 'window.unhandledrejection',
        message,
        errorCode: 'FRONTEND_UNHANDLED_ERROR',
      });
    };

    window.addEventListener('error', onError);
    window.addEventListener('unhandledrejection', onUnhandledRejection);
    return () => {
      window.removeEventListener('error', onError);
      window.removeEventListener('unhandledrejection', onUnhandledRejection);
    };
  }, []);

  return { report };
}
