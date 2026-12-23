import { useI18n } from '../../i18n';
import type { OperationStatusDto } from '../../types/ipc';
import styles from './Changes.module.css';

export interface OperationIndicatorProps {
  label: string;
  state: OperationStatusDto | null;
  active: boolean;
  cancelling?: boolean;
  onCancel?: () => void;
  cancelDisabled?: boolean;
}

export function OperationIndicator({
  label,
  state,
  active,
  cancelling = false,
  onCancel,
  cancelDisabled = false,
}: OperationIndicatorProps) {
  const { t } = useI18n();
  if (!active) {
    return null;
  }
  const isCancelling = state === 'cancelling' || cancelling;
  const showCancel =
    Boolean(onCancel) &&
    (state === 'running' || state === 'cancelling' || cancelling);

  return (
    <div
      className={styles.operationIndicator}
      role="status"
      aria-live="polite"
    >
      <span className={styles.spinner} aria-hidden="true" />
      <span className={styles.operationLabel}>
        {isCancelling ? t('changes.operationCancelling') : label}
      </span>
      {showCancel ? (
        <button
          type="button"
          className={styles.cancelButton}
          onClick={onCancel}
          disabled={cancelDisabled || isCancelling}
          aria-label={t('changes.operationCancelLabel')}
        >
          {isCancelling
            ? t('changes.operationCancelling')
            : t('changes.operationCancel')}
        </button>
      ) : null}
    </div>
  );
}
