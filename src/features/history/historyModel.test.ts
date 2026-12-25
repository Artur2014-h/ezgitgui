import { describe, expect, it } from 'vitest';

import { en } from '../../i18n/en';
import { translate } from '../../i18n';
import type {
  HistoryCommitDto,
  HistoryFilterDto,
  HistoryRefDto,
} from '../../types/ipc';
import {
  buildHistoryGraph,
  formatHistoryTimestamp,
  historyErrorRequiresRefresh,
  historyFilterKey,
  historyFilterLabel,
  historyFilterValue,
  localizeHistoryError,
  parseHistoryFilterValue,
  refsForCommit,
  shortOid,
} from './historyModel';

const oid = (value: number) => value.toString(16).padStart(40, '0');

function commit(
  value: number,
  parents: number[] = [],
  subject = `Commit ${value}`,
): HistoryCommitDto {
  return {
    oid: oid(value),
    parents: parents.map(oid),
    authorName: 'Alice',
    authorEmail: 'alice@example.com',
    authorTimestamp: 1700000000 + value,
    committerName: 'Bob',
    committerEmail: 'bob@example.com',
    committerTimestamp: 1700001000 + value,
    subject,
    body: '',
  };
}

const ref = (
  kind: HistoryRefDto['kind'],
  shortName: string,
  target: number,
): HistoryRefDto => ({
  fullName: kind === 'branch' ? `refs/heads/${shortName}` : `refs/tags/${shortName}`,
  shortName,
  kind,
  targetOid: oid(target),
});

describe('historyModel', () => {
  it('formats and parses filter keys and values', () => {
    const filters: HistoryFilterDto[] = [
      { kind: 'head', name: null },
      { kind: 'allLocalRefs', name: null },
      { kind: 'branch', name: 'main' },
      { kind: 'tag', name: 'v1' },
    ];
    expect(filters.map(historyFilterKey)).toEqual([
      'head:',
      'allLocalRefs:',
      'branch:main',
      'tag:v1',
    ]);
    for (const filter of filters) {
      expect(parseHistoryFilterValue(historyFilterValue(filter))).toEqual(
        filter,
      );
    }
    expect(parseHistoryFilterValue('branch:')).toBeNull();
    expect(parseHistoryFilterValue('unknown')).toBeNull();
    expect(historyFilterLabel(filters[2]!, translate.bind(null, 'en'))).toBe(
      'main',
    );
  });

  it('shortens OIDs and groups refs by target commit', () => {
    expect(shortOid(oid(1))).toBe('0000000');
    expect(shortOid('abc')).toBe('abc');
    const refs = [ref('branch', 'main', 2), ref('tag', 'v1', 2)];
    expect(refsForCommit(refs, oid(2)).map((entry) => entry.shortName)).toEqual([
      'main',
      'v1',
    ]);
    expect(refsForCommit(refs, oid(1))).toEqual([]);
  });

  it('formats timestamps deterministically with Intl fallback safety', () => {
    expect(formatHistoryTimestamp(1700000000, 'en')).toContain('2023');
    expect(formatHistoryTimestamp(Number.NaN, 'en')).toBe('NaN');
  });

  it('localizes known and unknown history error codes', () => {
    const t = translate.bind(null, 'en');
    expect(
      localizeHistoryError(
        {
          category: 'Unavailable',
          code: 'HISTORY_SNAPSHOT_EXPIRED',
          message: 'expired',
          retryable: true,
        },
        t,
      ),
    ).toBe('The history snapshot expired. Refresh the list to continue.');
    expect(
      localizeHistoryError(
        {
          category: 'Internal',
          code: 'UNKNOWN_CODE',
          message: 'unknown',
          retryable: false,
        },
        t,
      ),
    ).toBe('The history request could not be completed.');
    expect(en['history.errors.HISTORY_SNAPSHOT_STALE']).toBeTruthy();
    expect(
      localizeHistoryError(
        {
          category: 'NotFound',
          code: 'OPERATION_NOT_FOUND',
          message: 'not found',
          retryable: false,
        },
        t,
      ),
    ).toBe('The operation is no longer available.');
    expect(
      localizeHistoryError(
        {
          category: 'Unavailable',
          code: 'GIT_CANCELLED',
          message: 'cancelled',
          retryable: false,
        },
        translate.bind(null, 'ru'),
      ),
    ).toBe('Операция истории Git отменена.');
  });

  it('classifies snapshot errors that require an explicit refresh', () => {
    for (const code of [
      'HISTORY_SNAPSHOT_NOT_FOUND',
      'HISTORY_SNAPSHOT_EXPIRED',
      'HISTORY_CURSOR_INVALID',
      'HISTORY_SNAPSHOT_STALE',
      'HISTORY_REQUEST_INVALID',
    ]) {
      expect(
        historyErrorRequiresRefresh({
          category: 'Conflict',
          code,
          message: 'refresh required',
          retryable: true,
        }),
      ).toBe(true);
    }
    expect(historyErrorRequiresRefresh(null)).toBe(false);
    expect(
      historyErrorRequiresRefresh({
        category: 'Unavailable',
        code: 'GIT_CANCELLED',
        message: 'cancelled',
        retryable: false,
      }),
    ).toBe(false);
  });

  it('builds deterministic stacked lanes for a linear history', () => {
    const rows = buildHistoryGraph([
      commit(3, [2]),
      commit(2, [1]),
      commit(1),
    ]);
    expect(rows.map((row) => row.nodeLane)).toEqual([0, 0, 0]);
    expect(rows.every((row) => row.laneCount === 1)).toBe(true);
    expect(rows[0]!.before).toEqual([oid(3)]);
    expect(rows[0]!.after).toEqual([oid(2)]);
    expect(rows[0]!.parentEdges).toEqual([{ oid: oid(2), lane: 0 }]);
    expect(rows[1]!.before).toEqual([oid(2)]);
    expect(rows[1]!.after).toEqual([oid(1)]);
    expect(rows[2]!.before).toEqual([oid(1)]);
    expect(rows[2]!.after).toEqual([null]);
    expect(rows[2]!.parentEdges).toEqual([]);
  });

  it('opens and reuses lanes for branches and merge parents', () => {
    const rows = buildHistoryGraph([
      commit(5, [4]),
      commit(4, [3, 2]),
      commit(3, [1]),
      commit(2, [1]),
      commit(1),
    ]);
    // First row opens lane 0 for commit 4.
    expect(rows[0]!.nodeLane).toBe(0);
    expect(rows[0]!.after).toEqual([oid(4)]);
    // Merge commit keeps first parent in lane 0 and opens lane 1 for second.
    expect(rows[1]!.nodeLane).toBe(0);
    expect(rows[1]!.after).toEqual([oid(3), oid(2)]);
    expect(rows[1]!.parentEdges).toEqual([
      { oid: oid(3), lane: 0 },
      { oid: oid(2), lane: 1 },
    ]);
    // Commit 3 continues lane 0 to commit 1; commit 2 reuses the existing
    // expected lane 0 for commit 1 instead of opening another lane.
    expect(rows[2]!.nodeLane).toBe(0);
    expect(rows[2]!.after).toEqual([oid(1), oid(2)]);
    expect(rows[3]!.nodeLane).toBe(1);
    expect(rows[3]!.before).toEqual([oid(1), oid(2)]);
    expect(rows[3]!.after).toEqual([oid(1), null]);
    expect(rows[3]!.parentEdges).toEqual([{ oid: oid(1), lane: 0 }]);
    expect(rows[4]!.nodeLane).toBe(0);
    expect(rows[4]!.after).toEqual([null, null]);
    for (const row of rows) {
      expect(row.before).toHaveLength(row.laneCount);
      expect(row.after).toHaveLength(row.laneCount);
    }
  });

  it('handles commit rows without parents and root-only history', () => {
    const rows = buildHistoryGraph([
      commit(20, [19], 'tip'),
      commit(19, [], 'root'),
    ]);
    expect(rows[0]!.nodeLane).toBe(0);
    expect(rows[1]!.nodeLane).toBe(0);
    expect(rows[1]!.parentEdges).toEqual([]);
    expect(rows[1]!.before).toEqual([oid(19)]);
    expect(rows[1]!.after).toEqual([null]);
    expect(buildHistoryGraph([])).toEqual([]);
  });

  it('keeps graph lanes continuous when a paginated page is appended', () => {
    const first = [commit(5, [4]), commit(4, [3, 2])];
    const second = [commit(3, [1]), commit(2, [1]), commit(1)];
    const prefixRows = buildHistoryGraph(first);
    const combinedRows = buildHistoryGraph([...first, ...second]);

    expect(combinedRows.slice(0, prefixRows.length)).toEqual(prefixRows);
    expect(combinedRows[2]!.before).toEqual(combinedRows[1]!.after);
    expect(combinedRows[1]!.after).toEqual([oid(3), oid(2)]);
    expect(combinedRows[2]!.nodeLane).toBe(0);
    expect(combinedRows[3]!.nodeLane).toBe(1);
    expect(combinedRows[4]!.nodeLane).toBe(0);
  });
});
