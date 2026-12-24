import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';

import { useGitOperation } from './useGitOperation';
import { queryKeys } from './queryKeys';
import { startGitStatus } from '../services/ipc/changesService';
import {
  cancelOperationSilently,
  shouldRequestCancellation,
} from '../services/ipc/operationCancellation';
import type {
  AppError,
  ChangedFileDto,
  GitStatusDto,
  OperationIdDto,
  OperationStatusDto,
} from '../types/ipc';
import { normalizeAppError } from '../types/ipc';

const manualStatusQuery = () =>
  Promise.reject(new Error('Status cache is populated by operations.'));

interface StatusRequest {
  repositoryPath: string;
  operationId: OperationIdDto;
}

export interface RepositoryStatusController {
  files: ChangedFileDto[];
  hasData: boolean;
  error: AppError | null;
  loading: boolean;
  operationState: OperationStatusDto | null;
  operationPresent: boolean;
  cancelling: boolean;
  cancel: () => Promise<void>;
  refresh: () => void;
}

/**
 * Shared read-only repository status loader for Changes and Git Operations.
 * It uses the existing typed operation IPC, query cache and stale-response
 * guards; repository selection itself stays in the application store.
 */
export function useRepositoryStatus(
  repositoryPath: string,
): RepositoryStatusController {
  const queryClient = useQueryClient();
  const [statusRequest, setStatusRequest] = useState<StatusRequest | null>(
    null,
  );
  const [statusRefreshNonce, setStatusRefreshNonce] = useState(0);
  const [startFailure, setStartFailure] = useState<{
    repositoryPath: string;
    error: AppError;
  } | null>(null);

  const statusSeqRef = useRef(0);
  const previousRepositoryRef = useRef(repositoryPath);
  const statusOperationStatesRef = useRef<
    Map<OperationIdDto, OperationStatusDto>
  >(new Map());

  useEffect(() => {
    const previous = previousRepositoryRef.current;
    if (previous === repositoryPath) {
      return;
    }
    previousRepositoryRef.current = repositoryPath;
    if (previous) {
      queryClient.removeQueries({ queryKey: queryKeys.changesStatus(previous) });
      queryClient.removeQueries({ queryKey: queryKeys.changesDiffRoot(previous) });
    }
  }, [queryClient, repositoryPath]);

  const statusQuery = useQuery<GitStatusDto>({
    queryKey: queryKeys.changesStatus(repositoryPath),
    queryFn: manualStatusQuery,
    enabled: false,
    staleTime: Infinity,
    gcTime: 5 * 60 * 1000,
  });

  const statusOperation = useGitOperation(
    statusRequest?.operationId ?? null,
  );
  const statusRequestMatches =
    statusRequest !== null &&
    repositoryPath.length > 0 &&
    statusRequest.repositoryPath === repositoryPath;
  const statusOperationMatchesRequest =
    statusRequest !== null &&
    statusRequestMatches &&
    statusOperation.operation?.operationId === statusRequest.operationId;
  const statusOperationState = statusOperationMatchesRequest
    ? statusOperation.operation?.state ?? null
    : null;

  const validStatusResult = useMemo<GitStatusDto | null>(() => {
    if (
      !statusRequest ||
      !statusRequestMatches ||
      statusOperation.operation?.operationId !== statusRequest.operationId ||
      statusOperation.operation.state !== 'succeeded'
    ) {
      return null;
    }
    return statusOperation.operation.status ?? null;
  }, [statusOperation.operation, statusRequest, statusRequestMatches]);

  const files = useMemo(
    () =>
      repositoryPath
        ? validStatusResult?.files ?? statusQuery.data?.files ?? []
        : [],
    [repositoryPath, statusQuery.data, validStatusResult],
  );
  const hasData =
    validStatusResult !== null || statusQuery.data !== undefined;

  useEffect(() => {
    if (!repositoryPath || !validStatusResult) {
      return;
    }
    queryClient.setQueryData(
      queryKeys.changesStatus(repositoryPath),
      validStatusResult,
    );
    void queryClient.invalidateQueries({
      queryKey: queryKeys.changesDiffRoot(repositoryPath),
    });
  }, [queryClient, repositoryPath, validStatusResult]);

  const statusStartError =
    startFailure?.repositoryPath === repositoryPath
      ? startFailure.error
      : null;
  const statusOperationError = statusRequestMatches
    ? statusOperation.error
    : null;
  const error = statusStartError ?? statusOperationError ?? null;
  const operationActive =
    statusOperationState === 'running' ||
    statusOperationState === 'cancelling';
  const loading =
    repositoryPath.length > 0 &&
    !error &&
    (!statusRequestMatches ||
      statusOperation.isLoading ||
      operationActive);

  useLayoutEffect(() => {
    const operation = statusOperation.operation;
    if (operation) {
      statusOperationStatesRef.current.set(
        operation.operationId,
        operation.state,
      );
    }
  }, [statusOperation.operation]);

  useEffect(() => {
    if (!repositoryPath) {
      return;
    }
    const operationStates = statusOperationStatesRef.current;
    const sequence = ++statusSeqRef.current;
    let active = true;
    let operationId: OperationIdDto | null = null;

    const start = async () => {
      if (!active || sequence !== statusSeqRef.current) {
        return;
      }
      try {
        const started = await startGitStatus(repositoryPath);
        if (!active || sequence !== statusSeqRef.current) {
          void cancelOperationSilently(started.operationId);
          return;
        }
        operationId = started.operationId;
        setStatusRequest({
          repositoryPath,
          operationId,
        });
        setStartFailure((previous) =>
          previous?.repositoryPath === repositoryPath ? null : previous,
        );
      } catch (caught: unknown) {
        if (!active || sequence !== statusSeqRef.current) {
          return;
        }
        setStartFailure({
          repositoryPath,
          error: normalizeAppError(caught),
        });
      }
    };

    // Defer by one microtask so StrictMode throw-away mounts do not send IPC.
    void Promise.resolve().then(() => {
      if (active && sequence === statusSeqRef.current) {
        void start();
      }
    });

    return () => {
      active = false;
      statusSeqRef.current += 1;
      if (operationId) {
        const state = operationStates.get(operationId);
        operationStates.delete(operationId);
        if (shouldRequestCancellation(state)) {
          void cancelOperationSilently(operationId);
        }
      }
    };
  }, [repositoryPath, statusRefreshNonce]);

  const refresh = useCallback(() => {
    if (!repositoryPath) {
      return;
    }
    setStatusRequest(null);
    setStartFailure(null);
    setStatusRefreshNonce((value) => value + 1);
  }, [repositoryPath]);

  const cancel = useCallback(async () => {
    await statusOperation.cancel();
  }, [statusOperation]);

  return {
    files,
    hasData,
    error,
    loading,
    operationState: statusOperationState,
    operationPresent:
      statusRequestMatches && statusOperation.operation !== null,
    cancelling: statusRequestMatches && statusOperation.isCancelling,
    cancel,
    refresh,
  };
}
