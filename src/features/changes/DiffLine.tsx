import type { DiffLineDto } from '../../types/ipc';
import styles from './Changes.module.css';

export interface DiffLineProps {
  line: DiffLineDto;
}

export function DiffLine({ line }: DiffLineProps) {
  const prefix =
    line.kind === 'addition' ? '+' : line.kind === 'deletion' ? '-' : ' ';
  return (
    <div
      className={`${styles.diffRow} ${styles.unifiedLine}`}
      data-kind={line.kind}
      role="row"
    >
      <span className={styles.lineNumber} role="cell">
        {line.oldLine ?? ''}
      </span>
      <span className={styles.lineNumber} role="cell">
        {line.newLine ?? ''}
      </span>
      <span className={styles.linePrefix} role="cell">
        {prefix}
      </span>
      <span className={styles.lineContent} role="cell">
        {line.content}
      </span>
    </div>
  );
}
