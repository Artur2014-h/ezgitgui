import { useI18n } from '../../i18n';
import type { GitFileDiffDto } from '../../types/ipc';
import styles from './Changes.module.css';

export interface BinaryDiffNoticeProps {
  diff: GitFileDiffDto;
}

export function BinaryDiffNotice({ diff }: BinaryDiffNoticeProps) {
  const { t } = useI18n();
  const pathLabel = diff.oldPath
    ? `${diff.oldPath} → ${diff.path}`
    : diff.path;

  return (
    <div className={styles.binaryNotice} role="status">
      <div className={styles.binaryMark} aria-hidden="true">
        01
      </div>
      <div className={styles.binaryContent}>
        <h3 className={styles.binaryTitle}>
          {t('changes.diff.binaryTitle')}
        </h3>
        <p className={styles.binaryDescription}>
          {t('changes.diff.binaryDescription')}
        </p>
        <p className={styles.binaryMeta}>{pathLabel}</p>
        <p className={styles.binaryMeta}>
          <span className={styles.statsAdditions}>
            {t('changes.diff.additions', {
              count: diff.stats.additions,
            })}
          </span>{' '}
          <span className={styles.statsDeletions}>
            {t('changes.diff.deletions', {
              count: diff.stats.deletions,
            })}
          </span>
        </p>
      </div>
    </div>
  );
}
