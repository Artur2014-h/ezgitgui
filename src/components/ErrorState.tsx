import { useI18n } from '../i18n';

export interface ErrorStateProps {
  title: string;
  description?: string;
  code?: string;
  onRetry?: () => void;
  retryLabel?: string;
}

export function ErrorState({
  title,
  description,
  code,
  onRetry,
  retryLabel,
}: ErrorStateProps) {
  const { t } = useI18n();
  return (
    <div className="error-state" role="alert">
      <div className="error-state__mark" aria-hidden="true">
        !
      </div>
      <div>
        <h2 className="error-state__title">{title}</h2>
        {description ? (
          <p className="error-state__description">{description}</p>
        ) : null}
        {code ? (
          <p className="error-state__code">{t('errors.code', { code })}</p>
        ) : null}
        {onRetry ? (
          <button type="button" className="button button--secondary" onClick={onRetry}>
            {retryLabel ?? t('states.retry')}
          </button>
        ) : null}
      </div>
    </div>
  );
}
