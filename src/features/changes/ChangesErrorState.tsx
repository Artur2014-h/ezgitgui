import { ErrorState } from '../../components/ErrorState';
import { useI18n } from '../../i18n';
import type { I18nKey } from '../../i18n/en';
import type { AppError } from '../../types/ipc';
import { localizeChangesError } from './changesModel';

export interface ChangesErrorStateProps {
  error: AppError;
  titleKey: I18nKey;
  onRetry?: () => void;
}

export function ChangesErrorState({
  error,
  titleKey,
  onRetry,
}: ChangesErrorStateProps) {
  const { t } = useI18n();
  return (
    <ErrorState
      title={t(titleKey)}
      description={localizeChangesError(error, t)}
      code={error.code}
      onRetry={onRetry}
      retryLabel={t('states.retry')}
    />
  );
}
