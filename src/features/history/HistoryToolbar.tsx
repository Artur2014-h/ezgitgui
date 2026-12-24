import { useI18n } from '../../i18n';
import type { HistoryFilterDto, HistoryRefDto } from '../../types/ipc';
import styles from './History.module.css';

export interface HistoryToolbarProps {
  filter: HistoryFilterDto;
  refs: HistoryRefDto[];
  disabled: boolean;
  loading: boolean;
  loadingMore: boolean;
  cancelling: boolean;
  operationPresent: boolean;
  onFilterChange: (filter: HistoryFilterDto) => void;
  onRefresh: () => void;
  onCancel: () => void;
}

export function HistoryToolbar({
  filter,
  refs,
  disabled,
  loading,
  loadingMore,
  cancelling,
  operationPresent,
  onFilterChange,
  onRefresh,
  onCancel,
}: HistoryToolbarProps) {
  const { t } = useI18n();
  const branches = refs.filter((ref) => ref.kind === 'branch');
  const tags = refs.filter((ref) => ref.kind === 'tag');
  const active = loading || loadingMore || cancelling;
  const selectedRefName =
    filter.kind === 'branch' || filter.kind === 'tag' ? filter.name ?? '' : '';

  const selectRefKind = (kind: 'branch' | 'tag') => {
    const candidates = kind === 'branch' ? branches : tags;
    const currentName =
      filter.kind === kind && filter.name ? filter.name : null;
    const name = currentName ?? candidates[0]?.shortName ?? '';
    if (name) {
      onFilterChange({ kind, name });
    }
  };

  return (
    <div className={styles.toolbarControls}>
      <div
        className={styles.filterGroup}
        role="group"
        aria-label={t('history.filter.label')}
      >
        <button
          type="button"
          className={`${styles.filterButton} ${
            filter.kind === 'head' ? styles.filterButtonActive : ''
          }`}
          aria-pressed={filter.kind === 'head'}
          disabled={disabled}
          onClick={() => onFilterChange({ kind: 'head', name: null })}
        >
          {t('history.filter.head')}
        </button>
        <button
          type="button"
          className={`${styles.filterButton} ${
            filter.kind === 'allLocalRefs' ? styles.filterButtonActive : ''
          }`}
          aria-pressed={filter.kind === 'allLocalRefs'}
          disabled={disabled}
          onClick={() => onFilterChange({ kind: 'allLocalRefs', name: null })}
        >
          {t('history.filter.allLocalRefs')}
        </button>
        <button
          type="button"
          className={`${styles.filterButton} ${
            filter.kind === 'branch' ? styles.filterButtonActive : ''
          }`}
          aria-pressed={filter.kind === 'branch'}
          disabled={disabled || (branches.length === 0 && filter.kind !== 'branch')}
          onClick={() => selectRefKind('branch')}
        >
          {t('history.filter.branches')}
        </button>
        <button
          type="button"
          className={`${styles.filterButton} ${
            filter.kind === 'tag' ? styles.filterButtonActive : ''
          }`}
          aria-pressed={filter.kind === 'tag'}
          disabled={disabled || (tags.length === 0 && filter.kind !== 'tag')}
          onClick={() => selectRefKind('tag')}
        >
          {t('history.filter.tags')}
        </button>
      </div>

      {filter.kind === 'branch' ? (
        <label className={styles.refSelectLabel}>
          <span>{t('history.filter.branchSelect')}</span>
          <select
            className={styles.refSelect}
            value={selectedRefName}
            disabled={disabled}
            onChange={(event) => {
              if (event.target.value) {
                onFilterChange({ kind: 'branch', name: event.target.value });
              }
            }}
          >
            {selectedRefName === '' ? (
              <option value="">
                {t('history.filter.selectPlaceholder')}
              </option>
            ) : null}
            {branches.map((ref) => (
              <option key={ref.fullName} value={ref.shortName}>
                {ref.shortName}
              </option>
            ))}
          </select>
        </label>
      ) : null}

      {filter.kind === 'tag' ? (
        <label className={styles.refSelectLabel}>
          <span>{t('history.filter.tagSelect')}</span>
          <select
            className={styles.refSelect}
            value={selectedRefName}
            disabled={disabled}
            onChange={(event) => {
              if (event.target.value) {
                onFilterChange({ kind: 'tag', name: event.target.value });
              }
            }}
          >
            {selectedRefName === '' ? (
              <option value="">
                {t('history.filter.selectPlaceholder')}
              </option>
            ) : null}
            {tags.map((ref) => (
              <option key={ref.fullName} value={ref.shortName}>
                {ref.shortName}
              </option>
            ))}
          </select>
        </label>
      ) : null}

      <div className={styles.toolbarActions}>
        <button
          type="button"
          className="button button--secondary"
          onClick={onRefresh}
          disabled={disabled || active}
        >
          {t('history.refresh')}
        </button>
        {active ? (
          <div
            className={styles.operationIndicator}
            role="status"
            aria-live="polite"
          >
            <span className={styles.spinner} aria-hidden="true" />
            <span className={styles.operationLabel}>
              {cancelling
                ? t('history.cancelling')
                : loadingMore
                  ? t('history.loadingMore')
                  : t('history.loadingStatus')}
            </span>
            {operationPresent ? (
              <button
                type="button"
                className={styles.cancelButton}
                onClick={onCancel}
                disabled={cancelling}
                aria-label={t('history.cancelLabel')}
              >
                {t('history.cancel')}
              </button>
            ) : null}
          </div>
        ) : null}
      </div>
    </div>
  );
}
