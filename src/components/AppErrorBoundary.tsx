import { Component, type ReactNode } from 'react';

import { reportDiagnostic } from '../services/ipc/diagnosticsService';
import { ErrorState } from './ErrorState';
import { useI18n } from '../i18n';

interface ErrorBoundaryProps {
  children: ReactNode;
}

interface ErrorBoundaryState {
  hasError: boolean;
}

function BoundaryFallback() {
  const { t } = useI18n();
  return (
    <ErrorState
      title={t('errors.boundaryTitle')}
      description={t('errors.boundaryDescription')}
      onRetry={() => window.location.reload()}
      retryLabel={t('errors.reload')}
    />
  );
}

export class AppErrorBoundary extends Component<
  ErrorBoundaryProps,
  ErrorBoundaryState
> {
  state: ErrorBoundaryState = { hasError: false };

  static getDerivedStateFromError(): ErrorBoundaryState {
    return { hasError: true };
  }

  componentDidCatch(error: Error): void {
    void reportDiagnostic({
      level: 'error',
      component: 'app-shell',
      operation: 'react.error-boundary',
      message: error.message || 'React render error',
      errorCode: 'FRONTEND_RENDER_ERROR',
    });
  }

  render() {
    if (this.state.hasError) {
      return <BoundaryFallback />;
    }
    return this.props.children;
  }
}
