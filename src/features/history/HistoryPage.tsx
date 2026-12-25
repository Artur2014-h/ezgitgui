import { useMemo, useState } from 'react';

import { ErrorState } from '../../components/ErrorState';
import { LoadingState } from '../../components/LoadingState';
import { useGitHistory } from '../../hooks/useGitHistory';
import { useCommitDiff } from '../../hooks/useCommitDiff';
import { useI18n } from '../../i18n';
import { useAppStore } from '../../stores/appStore';
import { CommitDetails } from './CommitDetails';
import { CommitDiffPanel } from './CommitDiff';
import { HistoryList } from './HistoryList';
import { HistoryToolbar } from './HistoryToolbar';
import {
  buildHistoryGraph,
  historyErrorRequiresRefresh,
  historyFilterKey,
  localizeHistoryError,
} from './historyModel';
import styles from './History.module.css';

export function HistoryPage() {
  const { t } = useI18n();
  const repositoryPath = useAppStore((state) => state.activeRepositoryPath);
  const history = useGitHistory(repositoryPath);
  const [selectedOid, setSelectedOid] = useState<string | null>(null);
  const selectionKey = `${repositoryPath}\u0000${historyFilterKey(
    history.filter,
  )}\u0000${history.search}\u0000${history.path}\u0000${history.data?.snapshotId ?? ''}`;
  const [selectionForKey, setSelectionForKey] = useState(selectionKey);
  if (selectionForKey !== selectionKey) {
    setSelectionForKey(selectionKey);
    setSelectedOid(null);
  }

  const data = history.data;
  const commits = useMemo(() => data?.commits ?? [], [data?.commits]);
  const rows = useMemo(() => buildHistoryGraph(commits), [commits]);
  const selectedCommit =
    selectedOid === null
      ? null
      : commits.find((commit) => commit.oid === selectedOid) ?? null;
  const commitDiff = useCommitDiff(
    repositoryPath,
    data?.snapshotId ?? null,
    selectedCommit?.oid ?? null,
  );
  const requiresRefresh = historyErrorRequiresRefresh(history.moreError);

  const showNoRepository = repositoryPath.length === 0;
  const showLoading =
    !showNoRepository &&
    history.loading &&
    history.initialError === null;
  const showInitialError =
    !showNoRepository &&
    !history.loading &&
    history.initialError !== null;
  const showEmpty =
    !showNoRepository &&
    !history.loading &&
    history.initialError === null &&
    data !== null &&
    data.commits.length === 0;
  const showList =
    !showNoRepository &&
    !history.loading &&
    history.initialError === null &&
    data !== null &&
    data.commits.length > 0;

  return (
    <div className={styles.historyPage}>
      <header className={styles.toolbar}>
        <div className={styles.toolbarMain}>
          <div className={styles.headingBlock}>
            <h1 className={styles.pageTitle}>{t('history.title')}</h1>
            <p className={styles.pageDescription}>
              {t('history.description')}
            </p>
          </div>
          <HistoryToolbar
            filter={history.filter}
            search={history.search}
            path={history.path}
            refs={history.refs}
            disabled={showNoRepository}
            loading={history.loading}
            loadingMore={history.loadingMore}
            cancelling={history.cancelling}
            operationPresent={history.operationPresent}
            onFilterChange={history.setFilter}
            onSearchChange={history.setSearch}
            onPathChange={history.setPath}
            onRefresh={history.refresh}
            onCancel={() => {
              void history.cancel();
            }}
          />
        </div>
      </header>

      <div className={styles.contentArea}>
        {showNoRepository ? (
          <div className={styles.emptyState} role="status">
            <div className={styles.emptyMark} aria-hidden="true">
              ⎇
            </div>
            <div>
              <h2 className={styles.emptyTitle}>
                {t('history.noRepositoryTitle')}
              </h2>
              <p className={styles.emptyDescription}>
                {t('history.noRepositoryDescription')}
              </p>
            </div>
          </div>
        ) : null}

        {showLoading ? (
          <LoadingState label={t('history.loadingStatus')} />
        ) : null}

        {showInitialError && history.initialError ? (
          <ErrorState
            title={t('history.errorTitle')}
            description={localizeHistoryError(history.initialError, t)}
            code={history.initialError.code}
            onRetry={history.refresh}
            retryLabel={t('history.retry')}
          />
        ) : null}

        {showEmpty ? (
          <div className={styles.emptyState} role="status">
            <div className={styles.emptyMark} aria-hidden="true">
              ⎇
            </div>
            <div>
              <h2 className={styles.emptyTitle}>
                {t('history.emptyTitle')}
              </h2>
              <p className={styles.emptyDescription}>
                {t('history.emptyDescription')}
              </p>
            </div>
          </div>
        ) : null}

        {showList && data ? (
          <div className={styles.workspace}>
            <section
              className={styles.listPanel}
              aria-label={t('history.listLabel')}
            >
              <header className={styles.panelHeader}>
                <h2 className={styles.panelTitle}>
                  {t('history.listLabel')}
                </h2>
                <span className={styles.countBadge}>
                  {t('history.commitCount', { count: data.commits.length })}
                </span>
              </header>
              <HistoryList
                rows={rows}
                commits={commits}
                refs={history.refs}
                headOid={data.headOid}
                selectedOid={selectedOid}
                onSelect={setSelectedOid}
              />
              <footer className={styles.listFooter}>
                {data.reachedLimit ? (
                  <p className={styles.limitNotice} role="status">
                    {t('history.limitReached')}
                  </p>
                ) : null}
                {history.moreError ? (
                  <div className={styles.inlineError} role="alert">
                    <div>
                      <div className={styles.inlineErrorTitle}>
                        {t('history.loadMoreErrorTitle')}
                      </div>
                      <div>
                        {localizeHistoryError(history.moreError, t)}
                      </div>
                      <div className={styles.inlineErrorCode}>
                        {t('errors.code', { code: history.moreError.code })}
                      </div>
                    </div>
                    <button
                      type="button"
                      className="button button--secondary"
                      onClick={history.refresh}
                    >
                      {t('history.refresh')}
                    </button>
                  </div>
                ) : null}
                {data.hasMore && data.nextCursor && !requiresRefresh ? (
                  <div className={styles.loadMoreRow}>
                    <button
                      type="button"
                      className="button button--secondary"
                      onClick={history.loadMore}
                      disabled={
                        history.loading ||
                        history.loadingMore ||
                        history.cancelling
                      }
                    >
                      {history.loadingMore
                        ? t('history.loadingMore')
                        : t('history.loadMore')}
                    </button>
                  </div>
                ) : null}
              </footer>
            </section>
            <CommitDetails
              commit={selectedCommit}
              refs={history.refs}
              headOid={data.headOid}
            >
              {selectedCommit ? (
                <CommitDiffPanel
                  diff={commitDiff.diff}
                  loading={commitDiff.loading}
                  error={commitDiff.error}
                  cancelling={commitDiff.cancelling}
                  operationPresent={commitDiff.operationPresent}
                  onCancel={() => {
                    void commitDiff.cancel();
                  }}
                />
              ) : null}
            </CommitDetails>
          </div>
        ) : null}
      </div>
    </div>
  );
}
