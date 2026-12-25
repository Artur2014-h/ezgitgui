import type { ReactNode } from 'react';

import { useI18n } from '../../i18n';
import type { HistoryCommitDto, HistoryRefDto } from '../../types/ipc';
import {
  formatHistoryTimestamp,
  refsForCommit,
  shortOid,
} from './historyModel';
import styles from './History.module.css';

export interface CommitDetailsProps {
  commit: HistoryCommitDto | null;
  refs: HistoryRefDto[];
  headOid: string | null;
  children?: ReactNode;
}

export function CommitDetails({
  commit,
  refs,
  headOid,
  children,
}: CommitDetailsProps) {
  const { t, locale } = useI18n();
  const commitRefs = commit ? refsForCommit(refs, commit.oid) : [];

  return (
    <aside
      className={styles.detailsPanel}
      aria-label={t('history.details.title')}
    >
      <header className={styles.panelHeader}>
        <h2 className={styles.panelTitle}>{t('history.details.title')}</h2>
      </header>
      {!commit ? (
        <div className={styles.detailsEmpty} role="status">
          <h3 className={styles.emptyTitle}>
            {t('history.details.emptyTitle')}
          </h3>
          <p className={styles.emptyDescription}>
            {t('history.details.emptyDescription')}
          </p>
        </div>
      ) : (
        <div className={styles.detailsBody}>
          <div className={styles.detailsSubject}>
            {commit.subject || shortOid(commit.oid)}
          </div>
          <dl className={styles.detailsList}>
            <dt>{t('history.details.oid')}</dt>
            <dd className={styles.mono} data-testid="history-details-oid">
              {commit.oid}
            </dd>
            <dt>{t('history.details.parents')}</dt>
            <dd>
              {commit.parents.length === 0 ? (
                t('history.details.noParents')
              ) : (
                <ul className={styles.parentList}>
                  {commit.parents.map((parent) => (
                    <li key={parent} className={styles.mono}>
                      {parent}
                    </li>
                  ))}
                </ul>
              )}
            </dd>
            <dt>{t('history.details.subject')}</dt>
            <dd>{commit.subject || '—'}</dd>
            {commit.body ? (
              <>
                <dt>{t('history.details.body')}</dt>
                <dd>
                  <pre className={styles.commitBody}>{commit.body}</pre>
                </dd>
              </>
            ) : null}
            <dt>{t('history.details.author')}</dt>
            <dd>
              {commit.authorName || '—'}
              {commit.authorEmail ? ` <${commit.authorEmail}>` : ''}
            </dd>
            <dt>{t('history.details.authorDate')}</dt>
            <dd title={String(commit.authorTimestamp)}>
              {formatHistoryTimestamp(commit.authorTimestamp, locale)}
            </dd>
            <dt>{t('history.details.committer')}</dt>
            <dd>
              {commit.committerName || '—'}
              {commit.committerEmail ? ` <${commit.committerEmail}>` : ''}
            </dd>
            <dt>{t('history.details.committerDate')}</dt>
            <dd title={String(commit.committerTimestamp)}>
              {formatHistoryTimestamp(commit.committerTimestamp, locale)}
            </dd>
            <dt>{t('history.details.refs')}</dt>
            <dd>
              <span className={styles.detailsRefs}>
                {commit.oid === headOid ? (
                  <span className={styles.headBadge}>
                    {t('history.headMarker')}
                  </span>
                ) : null}
                {commitRefs.map((ref) => (
                  <span
                    key={ref.fullName}
                    className={styles.refBadge}
                    data-kind={ref.kind}
                  >
                    {ref.kind === 'branch'
                      ? t('history.refKind.branch')
                      : t('history.refKind.tag')}
                    : {ref.shortName}
                  </span>
                ))}
                {commitRefs.length === 0 ? (
                  <span>{t('history.details.noRefs')}</span>
                ) : null}
              </span>
            </dd>
          </dl>
          <p className={styles.detailsNote}>
            {t('history.details.metadataOnly')}
          </p>
          {children}
        </div>
      )}
    </aside>
  );
}
