import styles from './Changes.module.css';

export interface ChangesEmptyStateProps {
  title: string;
  description: string;
  compact?: boolean;
}

export function ChangesEmptyState({
  title,
  description,
  compact = false,
}: ChangesEmptyStateProps) {
  return (
    <div
      className={`${styles.emptyState} ${compact ? styles.emptyStateCompact : ''}`}
      role="status"
    >
      <div className={styles.emptyMark} aria-hidden="true">
        ±
      </div>
      <div>
        <h2 className={styles.emptyTitle}>{title}</h2>
        <p className={styles.emptyDescription}>{description}</p>
      </div>
    </div>
  );
}
