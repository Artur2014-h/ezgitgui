import {
  MutationCache,
  QueryCache,
  QueryClient,
} from '@tanstack/react-query';

import { reportDiagnostic } from '../services/ipc/diagnosticsService';
import { normalizeAppError } from '../types/ipc';

export function createAppQueryClient(): QueryClient {
  const report = (operation: string, error: unknown) => {
    const appError = normalizeAppError(error);
    void reportDiagnostic({
      level: 'error',
      component: 'ipc',
      operation,
      message: appError.message,
      errorCode: appError.code,
    });
  };

  return new QueryClient({
    defaultOptions: {
      queries: {
        refetchOnWindowFocus: true,
        retry: false,
      },
      mutations: {
        retry: false,
      },
    },
    queryCache: new QueryCache({
      onError: (error, query) => {
        report(`query.${query.queryKey.join('.')}`, error);
      },
    }),
    mutationCache: new MutationCache({
      onError: (error, _variables, _context, mutation) => {
        const key = mutation.options.mutationKey;
        const label = Array.isArray(key) ? key.join('.') : 'mutation';
        report(`mutation.${label}`, error);
      },
    }),
  });
}
