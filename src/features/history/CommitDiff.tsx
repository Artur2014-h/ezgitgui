import { useI18n } from '../../i18n';
import type { AppError, CommitDiffDto } from '../../types/ipc';
import { localizeHistoryError } from './historyModel';
import styles from './History.module.css';

export interface CommitDiffPanelProps {
  diff: CommitDiffDto | null;
  loading: boolean;
  error: AppError | null;
  cancelling: boolean;
  operationPresent: boolean;
  onCancel: () => void;
}

export function CommitDiffPanel({
  diff,
  loading,
  error,
  cancelling,
  operationPresent,
  onCancel,
}: CommitDiffPanelProps) {
  const { t } = useI18n();

  return (
    <section
      className={styles.commitDiffSection}
      aria-label={t('history.diff.title')}
    >
      <div className={styles.commitDiffHeader}>
        <h3 className={styles.panelTitle}>{t('history.diff.title')}</h3>
        {loading ? (
          <div className={styles.commitDiffHeader}>
            <span className={styles.commitDiffMeta} role="status">
              {cancelling
                ? t('history.cancelling')
                : t('history.diff.loading')}
            </span>
            {operationPresent ? (
              <button
                type="button"
                className={styles.cancelButton}
                onClick={onCancel}
                disabled={cancelling}
                aria-label={t('history.diff.cancelLabel')}
              >
                {t('history.cancel')}
              </button>
            ) : null}
          </div>
        ) : null}
      </div>

      {error ? (
        <div className={styles.inlineError} role="alert">
          <div>
            <div>{localizeHistoryError(error, t)}</div>
            <div className={styles.inlineErrorCode}>
              {t('errors.code', { code: error.code })}
            </div>
          </div>
        </div>
      ) : null}

      {!loading && !error && diff && diff.files.length === 0 ? (
        <p className={styles.commitDiffMeta}>{t('history.diff.empty')}</p>
      ) : null}

      {!error && diff
        ? diff.files.map((file) => (
            <article key={`${file.oldPath ?? ''}\u0000${file.path}`} className={styles.commitDiffFile}>
              <div className={styles.commitDiffPath}>
                {file.oldPath ? `${file.oldPath} → ${file.path}` : file.path}
              </div>
              <div className={styles.commitDiffMeta}>
                +{file.stats.additions} -{file.stats.deletions}
                {file.isBinary ? ` · ${t('history.diff.binary')}` : ''}
                {file.modeChanged ? ` · ${t('history.diff.modeChanged')}` : ''}
              </div>
              {file.hunks.map((hunk, hunkIndex) => (
                <pre key={`${hunk.header}-${hunkIndex}`} className={styles.commitDiffHunk}>
                  <span className={styles.commitDiffLine} data-kind="context">
                    {hunk.header}
                  </span>
                  {hunk.lines.map((line, lineIndex) => (
                    <span
                      key={`${line.oldLine ?? 'x'}-${line.newLine ?? 'y'}-${lineIndex}`}
                      className={styles.commitDiffLine}
                      data-kind={line.kind}
                    >
                      {line.kind === 'addition'
                        ? '+'
                        : line.kind === 'deletion'
                          ? '-'
                          : ' '}
                      {line.content}
                    </span>
                  ))}
                </pre>
              ))}
            </article>
          ))
        : null}

      {!loading && !error && !diff ? (
        <p className={styles.commitDiffMeta}>{t('history.diff.idle')}</p>
      ) : null}
    </section>
  );
}
