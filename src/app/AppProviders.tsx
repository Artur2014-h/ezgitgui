import { useState, type ReactNode } from 'react';
import { QueryClientProvider } from '@tanstack/react-query';

import { AppErrorBoundary } from '../components/AppErrorBoundary';
import { ErrorState } from '../components/ErrorState';
import { LoadingState } from '../components/LoadingState';
import { useFrontendDiagnostics } from '../features/diagnostics/useFrontendDiagnostics';
import { useAppEvents } from '../hooks/useAppEvents';
import { useAppInfo } from '../hooks/useAppInfo';
import { useSettings } from '../hooks/useSettings';
import { useThemeEffect } from '../hooks/useThemeEffect';
import { I18nProvider, useI18n } from '../i18n';
import { createAppQueryClient } from './queryClient';

function AppRuntimeContent({ children }: { children: ReactNode }) {
  const { t } = useI18n();
  const appInfo = useAppInfo();
  const settings = useSettings();

  if (appInfo.isPending || settings.isPending) {
    return <LoadingState label={t('states.bootstrap')} />;
  }

  if (appInfo.isError) {
    return (
      <div className="app-bootstrap">
        <ErrorState
          title={t('states.loadFailed')}
          description={appInfo.error.message}
          code={appInfo.error.code}
          onRetry={() => {
            void appInfo.refetch();
          }}
        />
      </div>
    );
  }

  if (settings.isError) {
    return (
      <div className="app-bootstrap">
        <ErrorState
          title={t('settings.loadFailed')}
          description={settings.error.message}
          code={settings.error.code}
          onRetry={() => {
            void settings.refetch();
          }}
        />
      </div>
    );
  }

  return <AppErrorBoundary>{children}</AppErrorBoundary>;
}

function AppRuntime({ children }: { children: ReactNode }) {
  const settings = useSettings();
  useAppEvents();
  useFrontendDiagnostics();
  useThemeEffect();
  const locale = settings.data?.settings.locale ?? 'en';

  return (
    <I18nProvider locale={locale}>
      <AppRuntimeContent>{children}</AppRuntimeContent>
    </I18nProvider>
  );
}

export function AppProviders({ children }: { children: ReactNode }) {
  const [queryClient] = useState(createAppQueryClient);
  return (
    <QueryClientProvider client={queryClient}>
      <AppRuntime>{children}</AppRuntime>
    </QueryClientProvider>
  );
}
