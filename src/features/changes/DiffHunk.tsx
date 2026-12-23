import { useI18n } from '../../i18n';
import type { DiffHunkDto } from '../../types/ipc';
import type { DiffViewMode } from './diffModel';
import { formatHunkHeader } from './diffModel';
import styles from './Changes.module.css';

export interface DiffHunkProps {
  hunk: DiffHunkDto;
  hunkIndex: number;
  mode: DiffViewMode;
}

export function DiffHunk({ hunk, hunkIndex, mode }: DiffHunkProps) {
  const { t } = useI18n();
  return (
    <div
      className={`${styles.diffRow} ${styles.hunkRow}`}
      role="row"
      data-mode={mode}
    >
      <span
        className={styles.hunkHeader}
        role="cell"
        title={t('changes.diff.hunkLabel', { index: hunkIndex + 1 })}
      >
        {formatHunkHeader(hunk)}
      </span>
    </div>
  );
}
