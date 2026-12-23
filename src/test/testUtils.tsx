import type { ReactElement } from 'react';
import { render } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';

import { I18nProvider } from '../i18n';
import { useAppStore } from '../stores/appStore';
import type { Locale } from '../types/ipc';

export function createTestQueryClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false, gcTime: 0 },
      mutations: { retry: false },
    },
  });
}

export function resetUiStore(): void {
  useAppStore.setState({
    activeSection: 'app-info',
    sidebarCollapsed: false,
    settingsDirty: false,
    changesRepositoryPath: '',
    notification: null,
  });
}

export function renderWithQuery(
  ui: ReactElement,
  options: { locale?: Locale; queryClient?: QueryClient } = {},
) {
  const queryClient = options.queryClient ?? createTestQueryClient();
  const result = render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider locale={options.locale ?? 'en'}>{ui}</I18nProvider>
    </QueryClientProvider>,
  );
  return { ...result, queryClient };
}
