import { useMemo, useState, type ReactNode } from 'react';

import { useI18n } from '../../i18n';
import type { GitFileDiffDto } from '../../types/ipc';
import { BinaryDiffNotice } from './BinaryDiffNotice';
import { DiffHunk } from './DiffHunk';
import { DiffLine } from './DiffLine';
import {
  buildSideBySideRows,
  buildUnifiedRows,
  estimateDiffContentWidth,
  maxDiffContentLength,
  type DiffViewMode,
  type SideBySideCell,
  type SideBySideDiffRow,
  type UnifiedDiffRow,
} from './diffModel';
import styles from './Changes.module.css';

const VIRTUALIZE_THRESHOLD = 200;
const ROW_HEIGHT = 24;
const OVERSCAN = 8;
const DEFAULT_VIEWPORT_HEIGHT = 720;

interface VirtualListProps<Row> {
  rows: Row[];
  width: number;
  mode: DiffViewMode;
  ariaLabel: string;
  renderRow: (row: Row) => ReactNode;
}

function VirtualList<Row>({
  rows,
  width,
  mode,
  ariaLabel,
  renderRow,
}: VirtualListProps<Row>) {
  const [scroll, setScroll] = useState({
    top: 0,
    height: DEFAULT_VIEWPORT_HEIGHT,
  });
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

  return (
    <div
      className={styles.diffViewport}
      role="region"
      aria-label={ariaLabel}
      tabIndex={0}
      data-testid="diff-viewport"
      data-mode={mode}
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
          role="table"
          aria-label={ariaLabel}
          style={{ height: rows.length * ROW_HEIGHT, minWidth: width }}
        >
          <div
            className={styles.virtualWindow}
            role="rowgroup"
            style={{
              transform: `translateY(${start * ROW_HEIGHT}px)`,
              minWidth: width,
            }}
          >
            {visibleRows.map(renderRow)}
          </div>
        </div>
      ) : (
        <div
          className={styles.diffRows}
          role="table"
          aria-label={ariaLabel}
          style={{ minWidth: width }}
        >
          {visibleRows.map(renderRow)}
        </div>
      )}
    </div>
  );
}

function classifyContent(
  content: string,
  noNewline: boolean,
  marker: string,
): ReactNode {
  if (!noNewline) {
    return content;
  }
  return (
    <>
      {content}
      <span className={styles.inlineMarker}>{marker}</span>
    </>
  );
}

export interface DiffViewerProps {
  diff: GitFileDiffDto;
  mode: DiffViewMode;
}

export function DiffViewer({ diff, mode }: DiffViewerProps) {
  const { t } = useI18n();
  const rows = useMemo<UnifiedDiffRow[] | SideBySideDiffRow[]>(() => {
    if (diff.isBinary || diff.hunks.length === 0) {
      return [];
    }
    return mode === 'unified'
      ? buildUnifiedRows(diff)
      : buildSideBySideRows(diff);
  }, [diff, mode]);
  const maxContentLength = useMemo(
    () => maxDiffContentLength(diff),
    [diff],
  );
  const width = estimateDiffContentWidth(mode, maxContentLength);
  const diffKey = `${diff.path}|${diff.oldPath ?? ''}|${diff.scope}|${mode}`;
  const marker = t('changes.diff.noNewline');

  if (diff.isBinary) {
    return <BinaryDiffNotice diff={diff} />;
  }

  if (diff.hunks.length === 0) {
    return (
      <div className={styles.diffNotice} role="status">
        {t(
          diff.modeChanged
            ? 'changes.diff.modeOnly'
            : 'changes.diff.empty',
        )}
      </div>
    );
  }

  if (mode === 'unified') {
    const unifiedRows = rows as UnifiedDiffRow[];
    return (
      <div className={styles.diffViewer}>
        <VirtualList
          key={diffKey}
          rows={unifiedRows}
          width={width}
          mode={mode}
          ariaLabel={t('changes.diff.label', { path: diff.path })}
          renderRow={(row) => {
            if (row.type === 'hunk') {
              return (
                <DiffHunk
                  key={row.key}
                  hunk={row.hunk}
                  hunkIndex={row.hunkIndex}
                  mode={mode}
                />
              );
            }
            if (row.type === 'line') {
              return <DiffLine key={row.key} line={row.line} />;
            }
            return (
              <div
                key={row.key}
                className={`${styles.diffRow} ${styles.markerRow}`}
                role="row"
              >
                <span aria-hidden="true" />
                <span aria-hidden="true" />
                <span aria-hidden="true" />
                <span className={styles.markerText} role="cell">
                  {marker}
                </span>
              </div>
            );
          }}
        />
      </div>
    );
  }

  const sideRows = rows as SideBySideDiffRow[];
  const renderCell = (
    cell: SideBySideCell | null,
    sideName: 'left' | 'right',
    key: string,
  ): ReactNode => {
    if (!cell) {
      return [
        <span
          key={`${key}-num`}
          className={styles.emptyCell}
          role="cell"
          aria-label={t('changes.diff.emptySide')}
        />,
        <span
          key={`${key}-content`}
          className={styles.emptyCell}
          role="cell"
          aria-label={t('changes.diff.emptySide')}
        />,
      ];
    }
    return [
      <span key={`${key}-num`} className={styles.lineNumber} role="cell">
        {cell.lineNumber ?? ''}
      </span>,
      <span
        key={`${key}-content`}
        className={styles.sideContent}
        data-kind={cell.kind}
        data-side={sideName}
        role="cell"
      >
        {classifyContent(cell.content, cell.noNewline, marker)}
      </span>,
    ];
  };

  return (
    <div className={styles.diffViewer}>
      <div className={styles.sideColumnLabels} aria-hidden="true">
        <span>{t('changes.diff.old')}</span>
        <span>{t('changes.diff.new')}</span>
      </div>
      <VirtualList
        key={diffKey}
        rows={sideRows}
        width={width}
        mode={mode}
        ariaLabel={t('changes.diff.label', { path: diff.path })}
        renderRow={(row) => {
          if (row.type === 'hunk') {
            return (
              <DiffHunk
                key={row.key}
                hunk={row.hunk}
                hunkIndex={row.hunkIndex}
                mode={mode}
              />
            );
          }
          return (
            <div
              key={row.key}
              className={`${styles.diffRow} ${styles.sideRow}`}
              role="row"
            >
              {renderCell(row.left, 'left', `${row.key}-left`)}
              {renderCell(row.right, 'right', `${row.key}-right`)}
            </div>
          );
        }}
      />
    </div>
  );
}
