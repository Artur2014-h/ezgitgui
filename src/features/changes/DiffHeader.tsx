import { useI18n } from '../../i18n';
import type { DiffScopeDto, GitFileDiffDto } from '../../types/ipc';
import { scopeLabelKey } from './changesModel';
import styles from './Changes.module.css';

export interface DiffHeaderProps {
  path: string;
  oldPath: string | null;
  diff: GitFileDiffDto | null;
  availableScopes: DiffScopeDto[];
  scope: DiffScopeDto;
  onScopeChange?: (scope: DiffScopeDto) => void;
  isDeleted?: boolean;
}

export function DiffHeader({
  path,
  oldPath,
  diff,
  availableScopes,
  scope,
  onScopeChange,
  isDeleted = false,
}: DiffHeaderProps) {
  const { t } = useI18n();
  const displayPath = oldPath ? `${oldPath} → ${path}` : path;

  return (
    <header className={styles.diffHeader}>
      <div className={styles.diffTitleBlock}>
        <h2 className={styles.diffPath} title={displayPath}>
          {displayPath}
        </h2>
        <div className={styles.diffMeta}>
          {diff ? (
            <span
              className={styles.stats}
              aria-label={t('changes.diff.statsLabel', {
                additions: diff.stats.additions,
                deletions: diff.stats.deletions,
              })}
            >
              <span className={styles.statsAdditions}>
                {t('changes.diff.additions', {
                  count: diff.stats.additions,
                })}
              </span>
              <span className={styles.statsDeletions}>
                {t('changes.diff.deletions', {
                  count: diff.stats.deletions,
                })}
              </span>
            </span>
          ) : null}
          {diff?.isBinary ? (
            <span className={styles.metaBadge}>
              {t('changes.diff.binaryBadge')}
            </span>
          ) : null}
          {diff?.modeChanged ? (
            <span className={styles.metaBadge}>
              {t('changes.diff.modeChanged')}
            </span>
          ) : null}
          {isDeleted ? (
            <span className={styles.metaBadgeDanger}>
              {t('changes.diff.deleted')}
            </span>
          ) : null}
        </div>
      </div>

      {availableScopes.length > 0 ? (
        <div
          className={styles.scopeSwitcher}
          role="group"
          aria-label={t('changes.scopeLabel')}
        >
          {availableScopes.map((item) => (
            <button
              key={item}
              type="button"
              className={`${styles.scopeButton} ${
                item === scope ? styles.scopeButtonActive : ''
              }`}
              aria-pressed={item === scope}
              onClick={() => onScopeChange?.(item)}
            >
              {t(scopeLabelKey(item))}
            </button>
          ))}
        </div>
      ) : null}
    </header>
  );
}
