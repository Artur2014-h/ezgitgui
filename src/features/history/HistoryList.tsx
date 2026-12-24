import { useMemo, useState, type ReactNode } from 'react';

import { useI18n } from '../../i18n';
import type { HistoryCommitDto, HistoryRefDto } from '../../types/ipc';
import { CommitGraphCell } from './CommitGraph';
import {
  formatHistoryTimestamp,
  graphWidthForLanes,
  refsForCommit,
  shortOid,
  type HistoryGraphRow,
} from './historyModel';
import styles from './History.module.css';

const ROW_HEIGHT = 48;
const VIRTUALIZE_THRESHOLD = 60;
const OVERSCAN = 6;
const DEFAULT_VIEWPORT_HEIGHT = 480;

export interface HistoryListProps {
  rows: HistoryGraphRow[];
  commits: HistoryCommitDto[];
  refs: HistoryRefDto[];
  headOid: string | null;
  selectedOid: string | null;
  onSelect: (oid: string) => void;
}

export function HistoryList({
  rows,
  commits,
  refs,
  headOid,
  selectedOid,
  onSelect,
}: HistoryListProps) {
  const { t, locale } = useI18n();
  const [scroll, setScroll] = useState({
    top: 0,
    height: DEFAULT_VIEWPORT_HEIGHT,
  });
  const commitsByOid = useMemo(
    () => new Map(commits.map((commit) => [commit.oid, commit])),
    [commits],
  );
  const graphWidth = useMemo(
    () =>
      graphWidthForLanes(
        rows.reduce((max, row) => Math.max(max, row.laneCount), 1),
      ),
    [rows],
  );
  const shouldVirtualize = rows.length > VIRTUALIZE_THRESHOLD;
  const start = shouldVirtualize
    ? Math.min(
        rows.length - 1,
        Math.max(0, Math.floor(scroll.top / ROW_HEIGHT) - OVERSCAN),
      )
    : 0;
  const computedEnd = shouldVirtualize
    ? Math.min(
        rows.length,
        Math.ceil((scroll.top + scroll.height) / ROW_HEIGHT) + OVERSCAN,
      )
    : rows.length;
  const end = Math.max(start, computedEnd);
  const visibleRows = rows.slice(start, end);

  const renderRow = (row: HistoryGraphRow): ReactNode => {
    const commit = commitsByOid.get(row.oid);
    if (!commit) {
      return null;
    }
    const commitRefs = refsForCommit(refs, commit.oid);
    const isSelected = commit.oid === selectedOid;
    const author =
      commit.authorName || commit.authorEmail || shortOid(commit.oid);
    return (
      <button
        key={commit.oid}
        type="button"
        className={`${styles.commitRow} ${
          isSelected ? styles.commitRowSelected : ''
        }`}
        style={{ height: ROW_HEIGHT }}
        onClick={() => onSelect(commit.oid)}
        aria-pressed={isSelected}
        data-testid="history-commit-row"
        data-oid={commit.oid}
      >
        <CommitGraphCell row={row} width={graphWidth} />
        <span className={styles.commitMain}>
          <span className={styles.commitSubject}>
            {commit.subject || shortOid(commit.oid)}
          </span>
          <span className={styles.commitMeta}>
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
                title={ref.fullName}
              >
                {ref.kind === 'branch'
                  ? t('history.refKind.branch')
                  : t('history.refKind.tag')}
                : {ref.shortName}
              </span>
            ))}
            <span className={styles.commitMetaText}>{author}</span>
            <span className={styles.commitMetaText} aria-hidden="true">
              ·
            </span>
            <span className={styles.commitMetaText}>
              {formatHistoryTimestamp(commit.authorTimestamp, locale)}
            </span>
          </span>
        </span>
        <span className={styles.commitOid}>{shortOid(commit.oid)}</span>
      </button>
    );
  };

  return (
    <div
      className={styles.commitViewport}
      role="region"
      aria-label={t('history.listLabel')}
      tabIndex={0}
      data-testid="history-commit-viewport"
      data-total-rows={rows.length}
      data-rendered-rows={visibleRows.length}
      onScroll={(event) => {
        if (!shouldVirtualize) {
          return;
        }
        const target = event.currentTarget;
        setScroll({
          top: target.scrollTop,
          height: target.clientHeight || DEFAULT_VIEWPORT_HEIGHT,
        });
      }}
    >
      {shouldVirtualize ? (
        <div
          className={styles.virtualSpacer}
          style={{ height: rows.length * ROW_HEIGHT }}
        >
          <div
            className={styles.virtualWindow}
            style={{ transform: `translateY(${start * ROW_HEIGHT}px)` }}
          >
            {visibleRows.map(renderRow)}
          </div>
        </div>
      ) : (
        <div className={styles.commitList}>{visibleRows.map(renderRow)}</div>
      )}
    </div>
  );
}
