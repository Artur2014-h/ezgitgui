import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';

import { useGitOperation } from './useGitOperation';
import { queryKeys } from './queryKeys';
import {
  DEFAULT_HISTORY_FILTER,
  historyErrorRequiresRefresh,
  historyFilterKey,
} from '../features/history/historyModel';
import { startGitHistory } from '../services/ipc/historyService';
import {
  cancelOperationSilently,
  shouldRequestCancellation,
} from '../services/ipc/operationCancellation';
import type {
  AppError,
  HistoryCommitDto,
  HistoryFilterDto,
  HistoryPageDto,
  HistoryRefDto,
  OperationIdDto,
  OperationStatusDto,
} from '../types/ipc';
import {
  createAppError,
  normalizeAppError,
} from '../types/ipc';

export interface HistorySnapshotData {
  snapshotId: string;
  filter: HistoryFilterDto;
  headOid: string | null;
  headBranch: string | null;
  commits: HistoryCommitDto[];
  nextCursor: string | null;
  hasMore: boolean;
  reachedLimit: boolean;
}

export interface UseGitHistoryResult {
  filter: HistoryFilterDto;
  setFilter: (filter: HistoryFilterDto) => void;
  search: string;
  setSearch: (search: string) => void;
  path: string;
  setPath: (path: string) => void;
  refs: HistoryRefDto[];
  data: HistorySnapshotData | null;
  initialError: AppError | null;
  moreError: AppError | null;
  loading: boolean;
  loadingMore: boolean;
  operationState: OperationStatusDto | null;
  operationPresent: boolean;
  cancelling: boolean;
  cancel: () => Promise<void>;
  refresh: () => void;
  loadMore: () => void;
}

interface HistoryRequest {
  operationId: OperationIdDto;
  mode: 'initial' | 'more';
  repositoryPath: string;
  filterKey: string;
  searchKey: string;
  pathKey: string;
}

const manualHistoryQuery = () =>
  Promise.reject(new Error('History cache is populated by operations.'));

function isOperationActive(
  state: OperationStatusDto | null | undefined,
): boolean {
  return state === 'running' || state === 'cancelling';
}

/**
 * Loads read-only local commits through the typed history operation IPC.
 * Backend snapshots are immutable; pagination only sends the opaque snapshot id
 * and single-use cursor obtained from the previous page. The hook never
 * constructs OIDs, revisions or numeric offsets.
 */
export function useGitHistory(
  repositoryPath: string,
): UseGitHistoryResult {
  const queryClient = useQueryClient();
  const [filter, setFilterState] = useState<HistoryFilterDto>(
    DEFAULT_HISTORY_FILTER,
  );
  const [search, setSearchState] = useState('');
  const [path, setPathState] = useState('');
  const [refs, setRefs] = useState<HistoryRefDto[]>([]);
  const [data, setData] = useState<HistorySnapshotData | null>(null);
  const [initialError, setInitialError] = useState<AppError | null>(null);
  const [moreError, setMoreError] = useState<AppError | null>(null);
  const [request, setRequest] = useState<HistoryRequest | null>(null);
  const [startingMode, setStartingMode] = useState<
    'idle' | 'initial' | 'more'
  >(repositoryPath.length > 0 ? 'initial' : 'idle');
  const [refreshNonce, setRefreshNonce] = useState(0);

  // Reset the filter and repository-scoped state during render when the
  // active repository changes, before effects schedule the next snapshot.
  const [repositoryForKey, setRepositoryForKey] = useState(repositoryPath);
  if (repositoryForKey !== repositoryPath) {
    setRepositoryForKey(repositoryPath);
    setFilterState(DEFAULT_HISTORY_FILTER);
    setSearchState('');
    setPathState('');
    setRefs([]);
  }

  const filterKey = historyFilterKey(filter);
  const searchKey = search.trim();
  const pathKey = path.trim();
  const requestKey = `${repositoryPath}\u0000${filterKey}\u0000${searchKey}\u0000${pathKey}\u0000${refreshNonce}`;
  const [stateKey, setStateKey] = useState(requestKey);
  if (stateKey !== requestKey) {
    setStateKey(requestKey);
    setData(null);
    setInitialError(null);
    setMoreError(null);
    setRequest(null);
    setStartingMode(repositoryPath.length > 0 ? 'initial' : 'idle');
  }

  // The cache entry is populated only from successful history operations.
  useQuery<HistoryPageDto>({
    queryKey: queryKeys.historyLatest(repositoryPath, filterKey),
    queryFn: manualHistoryQuery,
    enabled: false,
    staleTime: Infinity,
    gcTime: 5 * 60 * 1000,
  });

  const seqRef = useRef(0);
  const currentOperationRef = useRef<OperationIdDto | null>(null);
  const operationStatesRef = useRef<Map<OperationIdDto, OperationStatusDto>>(
    new Map(),
  );
  const processedOperationsRef = useRef<Set<OperationIdDto>>(new Set());

  // Initial snapshot request: runs on repository, filter or explicit refresh.
  useEffect(() => {
    if (!repositoryPath) {
      return;
    }
    const filterSnapshot = filter;
    const requestedFilterKey = historyFilterKey(filterSnapshot);
    const operationStates = operationStatesRef.current;
    let active = true;
    const sequence = ++seqRef.current;

    const start = async () => {
      if (!active || sequence !== seqRef.current) {
        return;
      }
      try {
        const started = await startGitHistory({
          repositoryPath,
          filter: filterSnapshot,
          pageSize: null,
          snapshotId: null,
          cursor: null,
          search: searchKey || null,
          path: pathKey || null,
        });
        if (!active || sequence !== seqRef.current) {
          void cancelOperationSilently(started.operationId);
          return;
        }
        currentOperationRef.current = started.operationId;
        operationStates.set(started.operationId, started.state);
        setRequest({
          operationId: started.operationId,
          mode: 'initial',
          repositoryPath,
          filterKey: requestedFilterKey,
          searchKey,
          pathKey,
        });
      } catch (caught: unknown) {
        if (!active || sequence !== seqRef.current) {
          return;
        }
        setStartingMode('idle');
        setInitialError(normalizeAppError(caught));
      }
    };

    // Defer by one microtask so StrictMode throw-away mounts do not send IPC.
    void Promise.resolve().then(() => {
      if (active && sequence === seqRef.current) {
        void start();
      }
    });

    return () => {
      active = false;
      seqRef.current += 1;
      const tracked = currentOperationRef.current;
      currentOperationRef.current = null;
      if (tracked) {
        const state = operationStates.get(tracked);
        operationStates.delete(tracked);
        if (shouldRequestCancellation(state)) {
          void cancelOperationSilently(tracked);
        }
      }
    };
  }, [filter, filterKey, pathKey, refreshNonce, repositoryPath, searchKey]);

  const historyOperation = useGitOperation(request?.operationId ?? null);
  const requestMatches =
    request !== null &&
    repositoryPath.length > 0 &&
    request.repositoryPath === repositoryPath &&
    request.filterKey === filterKey &&
    request.searchKey === searchKey &&
    request.pathKey === pathKey;
  const currentOperation = requestMatches
    ? historyOperation.operation
    : null;
  const currentOperationMatchesRequest =
    currentOperation !== null &&
    request !== null &&
    currentOperation.operationId === request.operationId;
  const operationState = currentOperationMatchesRequest
    ? currentOperation.state
    : null;

  useLayoutEffect(() => {
    const operation = historyOperation.operation;
    if (operation) {
      operationStatesRef.current.set(
        operation.operationId,
        operation.state,
      );
    }
  }, [historyOperation.operation]);

  // Commit successful pages or record terminal errors exactly once per
  // operation. A terminal event carries no result, so wait until
  // useGitOperation has reconciled the operation via git_get_operation. Nothing
  // is retried or reconstructed automatically.
  useEffect(() => {
    if (!request || !requestMatches || historyOperation.isLoading) {
      return;
    }
    const activeRequest = request;
    const operationId = activeRequest.operationId;
    if (processedOperationsRef.current.has(operationId)) {
      return;
    }
    const operation =
      currentOperationMatchesRequest &&
      currentOperation !== null &&
      currentOperation.operationId === operationId
        ? currentOperation
        : null;
    const getError = historyOperation.error;
    if (operation !== null && isOperationActive(operation.state)) {
      return;
    }
    if (operation === null && getError === null) {
      return;
    }
    let active = true;
    // Apply page/error updates asynchronously so the effect body only
    // subscribes to reconciled operation state.
    void Promise.resolve().then(() => {
      if (!active) {
        return;
      }
      if (processedOperationsRef.current.has(operationId)) {
        return;
      }

      const applyError = (error: AppError) => {
        if (activeRequest.mode === 'more') {
          setMoreError(error);
        } else {
          setInitialError(error);
          setData(null);
        }
        setStartingMode('idle');
      };

      if (operation === null) {
        // git_get_operation failed before any operation snapshot was
        // available (for example OPERATION_NOT_FOUND or an IPC failure).
        processedOperationsRef.current.add(operationId);
        applyError(
          getError ??
            createAppError(
              'Internal',
              'INTERNAL_ERROR',
              'The history operation could not be read.',
            ),
        );
        return;
      }

      if (operation.state === 'succeeded') {
        if (getError !== null) {
          // The terminal event was reconciled, but the reconcile Get failed.
          // Keep its real safe error instead of treating the missing page as
          // a contract violation.
          processedOperationsRef.current.add(operationId);
          applyError(getError);
          return;
        }
        const page = operation.historyResult;
        if (!page) {
          processedOperationsRef.current.add(operationId);
          applyError(
            createAppError(
              'Internal',
              'INTERNAL_ERROR',
              'The history operation did not return a history page.',
            ),
          );
          return;
        }
        if (
          historyFilterKey(page.filter) !== activeRequest.filterKey
        ) {
          processedOperationsRef.current.add(operationId);
          applyError(
            createAppError(
              'Conflict',
              'HISTORY_SNAPSHOT_STALE',
              'The history snapshot filter changed before the page was applied.',
            ),
          );
          return;
        }
        if (activeRequest.mode === 'initial') {
          processedOperationsRef.current.add(operationId);
          setData({
            snapshotId: page.snapshotId,
            filter: page.filter,
            headOid: page.headOid,
            headBranch: page.headBranch,
            commits: page.commits,
            nextCursor: page.nextCursor,
            hasMore: page.hasMore,
            reachedLimit: page.reachedLimit,
          });
          setRefs(page.refs);
          setInitialError(null);
          setMoreError(null);
          queryClient.setQueryData<HistoryPageDto>(
            queryKeys.historyLatest(
              activeRequest.repositoryPath,
              activeRequest.filterKey,
            ),
            page,
          );
        } else if (data && data.snapshotId === page.snapshotId) {
          processedOperationsRef.current.add(operationId);
          const seen = new Set(data.commits.map((commit) => commit.oid));
          const extra: HistoryCommitDto[] = [];
          for (const commit of page.commits) {
            if (seen.has(commit.oid)) {
              continue;
            }
            seen.add(commit.oid);
            extra.push(commit);
          }
          const commits = [...data.commits, ...extra];
          setData({
            ...data,
            headOid: page.headOid,
            headBranch: page.headBranch,
            commits,
            nextCursor: page.nextCursor,
            hasMore: page.hasMore,
            reachedLimit: page.reachedLimit,
          });
          setRefs(page.refs);
          setMoreError(null);
          queryClient.setQueryData<HistoryPageDto>(
            queryKeys.historyLatest(
              activeRequest.repositoryPath,
              activeRequest.filterKey,
            ),
            { ...page, commits },
          );
        } else {
          processedOperationsRef.current.add(operationId);
          setMoreError(
            createAppError(
              'Conflict',
              'HISTORY_SNAPSHOT_STALE',
              'The history snapshot changed before the page was applied.',
            ),
          );
        }
      } else {
        processedOperationsRef.current.add(operationId);
        applyError(
          getError ??
            operation.error ??
            createAppError(
              'Internal',
              'INTERNAL_ERROR',
              'The history operation did not complete.',
            ),
        );
        return;
      }
      setStartingMode('idle');
    });

    return () => {
      active = false;
    };
  }, [
    currentOperation,
    currentOperationMatchesRequest,
    data,
    historyOperation.error,
    historyOperation.isLoading,
    queryClient,
    request,
    requestMatches,
  ]);

  const setFilter = useCallback((next: HistoryFilterDto) => {
    setFilterState((previous) =>
      historyFilterKey(previous) === historyFilterKey(next)
        ? previous
        : next,
    );
  }, []);

  const setSearch = useCallback((next: string) => {
    const trimmed = next.trim();
    setSearchState((previous) => (previous === trimmed ? previous : trimmed));
  }, []);

  const setPath = useCallback((next: string) => {
    const trimmed = next.trim();
    setPathState((previous) => (previous === trimmed ? previous : trimmed));
  }, []);

  const refresh = useCallback(() => {
    if (!repositoryPath) {
      return;
    }
    setRefreshNonce((value) => value + 1);
  }, [repositoryPath]);

  const loadMore = useCallback(() => {
    if (
      !repositoryPath ||
      !data ||
      !data.hasMore ||
      !data.nextCursor ||
      historyErrorRequiresRefresh(moreError) ||
      startingMode !== 'idle' ||
      !requestMatches ||
      historyOperation.isLoading ||
      isOperationActive(operationState)
    ) {
      return;
    }
    const snapshotId = data.snapshotId;
    const cursor = data.nextCursor;
    const filterSnapshot = data.filter;
    const requestedFilterKey = historyFilterKey(filterSnapshot);
    const operationStates = operationStatesRef.current;
    const sequence = ++seqRef.current;
    setMoreError(null);
    setStartingMode('more');

    const start = async () => {
      try {
        const started = await startGitHistory({
          repositoryPath,
          filter: filterSnapshot,
          pageSize: null,
          snapshotId,
          cursor,
          search: searchKey || null,
          path: pathKey || null,
        });
        if (sequence !== seqRef.current) {
          void cancelOperationSilently(started.operationId);
          return;
        }
        currentOperationRef.current = started.operationId;
        operationStates.set(started.operationId, started.state);
        setRequest({
          operationId: started.operationId,
          mode: 'more',
          repositoryPath,
          filterKey: requestedFilterKey,
          searchKey,
          pathKey,
        });
      } catch (caught: unknown) {
        if (sequence !== seqRef.current) {
          return;
        }
        setStartingMode('idle');
        setMoreError(normalizeAppError(caught));
      }
    };
    void start();
  }, [
    data,
    historyOperation.isLoading,
    moreError,
    operationState,
    pathKey,
    repositoryPath,
    requestMatches,
    searchKey,
    startingMode,
  ]);

  const cancel = useCallback(async () => {
    await historyOperation.cancel();
  }, [historyOperation]);

  const loading =
    repositoryPath.length > 0 &&
    initialError === null &&
    startingMode === 'initial';

  const loadingMore = startingMode === 'more';

  const operationPresent =
    requestMatches && historyOperation.operation !== null;
  const cancelling = requestMatches && historyOperation.isCancelling;

  return useMemo(
    () => ({
      filter,
      setFilter,
      search,
      setSearch,
      path,
      setPath,
      refs,
      data,
      initialError,
      moreError,
      loading,
      loadingMore,
      operationState,
      operationPresent,
      cancelling,
      cancel,
      refresh,
      loadMore,
    }),
    [
      cancel,
      cancelling,
      data,
      filter,
      initialError,
      loadMore,
      loading,
      loadingMore,
      moreError,
      operationPresent,
      operationState,
      path,
      refs,
      refresh,
      search,
      setFilter,
      setPath,
      setSearch,
    ],
  );
}
