import type { Translate } from '../../i18n';
import type { I18nKey } from '../../i18n/en';
import type {
  AppError,
  HistoryCommitDto,
  HistoryFilterDto,
  HistoryFilterKindDto,
  HistoryRefDto,
} from '../../types/ipc';

export const DEFAULT_HISTORY_FILTER: HistoryFilterDto = {
  kind: 'head',
  name: null,
};

export function historyFilterKey(filter: HistoryFilterDto): string {
  return `${filter.kind}:${filter.name ?? ''}`;
}

export function historyFilterValue(filter: HistoryFilterDto): string {
  switch (filter.kind) {
    case 'head':
      return 'head';
    case 'allLocalRefs':
      return 'all';
    case 'branch':
      return `branch:${filter.name ?? ''}`;
    case 'tag':
      return `tag:${filter.name ?? ''}`;
  }
}

export function parseHistoryFilterValue(value: string): HistoryFilterDto | null {
  if (value === 'head') {
    return { kind: 'head', name: null };
  }
  if (value === 'all') {
    return { kind: 'allLocalRefs', name: null };
  }
  if (value.startsWith('branch:') && value.length > 'branch:'.length) {
    return { kind: 'branch', name: value.slice('branch:'.length) };
  }
  if (value.startsWith('tag:') && value.length > 'tag:'.length) {
    return { kind: 'tag', name: value.slice('tag:'.length) };
  }
  return null;
}

export function historyFilterLabel(
  filter: HistoryFilterDto,
  t: Translate,
): string {
  switch (filter.kind) {
    case 'head':
      return t('history.filter.head');
    case 'allLocalRefs':
      return t('history.filter.allLocalRefs');
    case 'branch':
      return filter.name ?? t('history.filter.branches');
    case 'tag':
      return filter.name ?? t('history.filter.tags');
  }
}

export function historyFilterKindLabel(
  kind: HistoryFilterKindDto,
  t: Translate,
): string {
  switch (kind) {
    case 'head':
      return t('history.filter.head');
    case 'allLocalRefs':
      return t('history.filter.allLocalRefs');
    case 'branch':
      return t('history.filter.branches');
    case 'tag':
      return t('history.filter.tags');
  }
}

export function shortOid(oid: string): string {
  return oid.length > 7 ? oid.slice(0, 7) : oid;
}

export function refsForCommit(
  refs: readonly HistoryRefDto[],
  oid: string,
): HistoryRefDto[] {
  return refs.filter((ref) => ref.targetOid === oid);
}

export function formatHistoryTimestamp(
  timestampSeconds: number,
  locale: string,
): string {
  const date = new Date(timestampSeconds * 1000);
  if (Number.isNaN(date.getTime())) {
    return String(timestampSeconds);
  }
  try {
    return new Intl.DateTimeFormat(locale, {
      dateStyle: 'medium',
      timeStyle: 'medium',
    }).format(date);
  } catch {
    return date.toISOString();
  }
}

export const GRAPH_LANE_WIDTH = 16;
export const GRAPH_LANE_PADDING = 4;

export function graphWidthForLanes(laneCount: number): number {
  return GRAPH_LANE_PADDING * 2 + Math.max(1, laneCount) * GRAPH_LANE_WIDTH;
}

export interface HistoryGraphParentEdge {
  oid: string;
  lane: number;
}

export interface HistoryGraphRow {
  oid: string;
  nodeLane: number;
  laneCount: number;
  /** Active lanes entering the row from above (null means a free slot). */
  before: ReadonlyArray<string | null>;
  /** Active lanes leaving the row downward (null means a free slot). */
  after: ReadonlyArray<string | null>;
  parentEdges: HistoryGraphParentEdge[];
}

/**
 * Deterministic stacked lane layout computed only from the loaded commit
 * metadata. Tips without a preceding lane open a new lane; merge parents that
 * already have an expected lane reuse it and otherwise allocate the first free
 * lane. No external graph dependency is used.
 */
export function buildHistoryGraph(
  commits: readonly HistoryCommitDto[],
): HistoryGraphRow[] {
  let lanes: Array<string | null> = [];
  const rows: HistoryGraphRow[] = [];

  for (const commit of commits) {
    const before = [...lanes];
    let nodeLane = before.indexOf(commit.oid);
    if (nodeLane === -1) {
      const free = before.indexOf(null);
      if (free === -1) {
        before.push(commit.oid);
        nodeLane = before.length - 1;
      } else {
        before[free] = commit.oid;
        nodeLane = free;
      }
    }
    lanes = [...before];
    lanes[nodeLane] = null;

    const parentEdges: HistoryGraphParentEdge[] = [];
    for (let index = 0; index < commit.parents.length; index += 1) {
      const parent = commit.parents[index];
      if (parent === undefined) {
        continue;
      }
      let targetLane = lanes.indexOf(parent);
      if (targetLane === -1) {
        if (index === 0) {
          targetLane = nodeLane;
          lanes[nodeLane] = parent;
        } else {
          const free = lanes.indexOf(null);
          if (free === -1) {
            lanes.push(parent);
            targetLane = lanes.length - 1;
          } else {
            lanes[free] = parent;
            targetLane = free;
          }
        }
      }
      parentEdges.push({ oid: parent, lane: targetLane });
    }

    const laneCount = Math.max(before.length, lanes.length, nodeLane + 1);
    const pad = (
      values: ReadonlyArray<string | null>,
    ): Array<string | null> => {
      const padded = values.slice();
      while (padded.length < laneCount) {
        padded.push(null);
      }
      return padded;
    };
    rows.push({
      oid: commit.oid,
      nodeLane,
      laneCount,
      before: pad(before),
      after: pad(lanes),
      parentEdges,
    });
  }

  return rows;
}

const HISTORY_ERROR_KEYS: Record<string, I18nKey> = {
  VALIDATION_ERROR: 'history.errors.VALIDATION_ERROR',
  GIT_REPOSITORY_NOT_FOUND: 'history.errors.GIT_REPOSITORY_NOT_FOUND',
  GIT_REPOSITORY_INVALID: 'history.errors.GIT_REPOSITORY_INVALID',
  GIT_EXECUTABLE_NOT_FOUND: 'history.errors.GIT_EXECUTABLE_NOT_FOUND',
  GIT_EXECUTION_FAILED: 'history.errors.GIT_EXECUTION_FAILED',
  GIT_TIMEOUT: 'history.errors.GIT_TIMEOUT',
  GIT_CANCELLED: 'history.errors.GIT_CANCELLED',
  GIT_OUTPUT_INVALID: 'history.errors.GIT_OUTPUT_INVALID',
  GIT_PATH_INVALID: 'history.errors.GIT_PATH_INVALID',
  GIT_OUTPUT_TOO_LARGE: 'history.errors.GIT_OUTPUT_TOO_LARGE',
  OPERATION_NOT_FOUND: 'history.errors.OPERATION_NOT_FOUND',
  OPERATION_ALREADY_FINISHED: 'history.errors.OPERATION_ALREADY_FINISHED',
  TOO_MANY_OPERATIONS: 'history.errors.TOO_MANY_OPERATIONS',
  INTERNAL_ERROR: 'history.errors.INTERNAL_ERROR',
  HISTORY_REQUEST_INVALID: 'history.errors.HISTORY_REQUEST_INVALID',
  HISTORY_SNAPSHOT_NOT_FOUND: 'history.errors.HISTORY_SNAPSHOT_NOT_FOUND',
  HISTORY_SNAPSHOT_EXPIRED: 'history.errors.HISTORY_SNAPSHOT_EXPIRED',
  HISTORY_CURSOR_INVALID: 'history.errors.HISTORY_CURSOR_INVALID',
  HISTORY_SNAPSHOT_STALE: 'history.errors.HISTORY_SNAPSHOT_STALE',
  HISTORY_REF_NOT_FOUND: 'history.errors.HISTORY_REF_NOT_FOUND',
  HISTORY_TOO_MANY_REFS: 'history.errors.HISTORY_TOO_MANY_REFS',
};

const REFRESH_REQUIRED_HISTORY_ERROR_CODES: ReadonlySet<string> = new Set([
  'HISTORY_SNAPSHOT_NOT_FOUND',
  'HISTORY_SNAPSHOT_EXPIRED',
  'HISTORY_CURSOR_INVALID',
  'HISTORY_SNAPSHOT_STALE',
  'HISTORY_REQUEST_INVALID',
]);

export function historyErrorRequiresRefresh(
  error: AppError | null | undefined,
): boolean {
  return error != null && REFRESH_REQUIRED_HISTORY_ERROR_CODES.has(error.code);
}

export function localizeHistoryError(error: AppError, t: Translate): string {
  const key = HISTORY_ERROR_KEYS[error.code] ?? 'history.errors.default';
  return t(key);
}
