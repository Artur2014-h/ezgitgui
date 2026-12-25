import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';

import { useGitOperation } from './useGitOperation';
import { startGitCommitDiff } from '../services/ipc/historyService';
import {
  cancelOperationSilently,
  shouldRequestCancellation,
} from '../services/ipc/operationCancellation';
import type {
  AppError,
  CommitDiffDto,
  OperationIdDto,
  OperationStatusDto,
} from '../types/ipc';
import { createAppError, normalizeAppError } from '../types/ipc';

export interface UseCommitDiffResult {
  diff: CommitDiffDto | null;
  error: AppError | null;
  loading: boolean;
  cancelling: boolean;
  operationPresent: boolean;
  cancel: () => Promise<void>;
}

interface DiffRequest {
  operationId: OperationIdDto;
  key: string;
}

function isOperationActive(
  state: OperationStatusDto | null | undefined,
): boolean {
  return state === 'running' || state === 'cancelling';
}

/**
 * Loads a read-only diff for a commit selected from an immutable backend
 * history snapshot. Only repositoryPath, opaque snapshotId and the selected
 * commit OID already present in that snapshot are sent; no revision syntax or
 * raw Git arguments are constructed by the frontend.
 */
export function useCommitDiff(
  repositoryPath: string,
  snapshotId: string | null,
  commitOid: string | null,
): UseCommitDiffResult {
  const key =
    repositoryPath && snapshotId && commitOid
      ? `${repositoryPath}\u0000${snapshotId}\u0000${commitOid}`
      : null;
  const [diff, setDiff] = useState<CommitDiffDto | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  const [request, setRequest] = useState<DiffRequest | null>(null);
  const [starting, setStarting] = useState(key !== null);

  const [stateKey, setStateKey] = useState(key);
  if (stateKey !== key) {
    setStateKey(key);
    setDiff(null);
    setError(null);
    setRequest(null);
    setStarting(key !== null);
  }

  const seqRef = useRef(0);
  const currentOperationRef = useRef<OperationIdDto | null>(null);
  const operationStatesRef = useRef<Map<OperationIdDto, OperationStatusDto>>(
    new Map(),
  );
  const processedOperationsRef = useRef<Set<OperationIdDto>>(new Set());

  useEffect(() => {
    if (!key || !repositoryPath || !snapshotId || !commitOid) {
      return;
    }
    let active = true;
    const sequence = ++seqRef.current;
    const operationStates = operationStatesRef.current;

    const start = async () => {
      if (!active || sequence !== seqRef.current) {
        return;
      }
      try {
        const started = await startGitCommitDiff({
          repositoryPath,
          snapshotId,
          commitOid,
        });
        if (!active || sequence !== seqRef.current) {
          void cancelOperationSilently(started.operationId);
          return;
        }
        currentOperationRef.current = started.operationId;
        operationStates.set(started.operationId, started.state);
        setRequest({ operationId: started.operationId, key });
      } catch (caught: unknown) {
        if (!active || sequence !== seqRef.current) {
          return;
        }
        setStarting(false);
        setError(normalizeAppError(caught));
      }
    };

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
  }, [commitOid, key, repositoryPath, snapshotId]);

  const operation = useGitOperation(request?.operationId ?? null);
  const requestMatches = request !== null && request.key === key;
  const currentOperation = requestMatches ? operation.operation : null;
  const operationMatches =
    currentOperation !== null &&
    request !== null &&
    currentOperation.operationId === request.operationId;
  const operationState = operationMatches ? currentOperation.state : null;

  useLayoutEffect(() => {
    const current = operation.operation;
    if (current) {
      operationStatesRef.current.set(current.operationId, current.state);
    }
  }, [operation.operation]);

  useEffect(() => {
    if (!request || !key || !requestMatches || operation.isLoading) {
      return;
    }
    const operationId = request.operationId;
    if (processedOperationsRef.current.has(operationId)) {
      return;
    }
    const current = operationMatches ? currentOperation : null;
    const getError = operation.error;
    if (current !== null && isOperationActive(current.state)) {
      return;
    }
    if (current === null && getError === null) {
      return;
    }
    let active = true;
    void Promise.resolve().then(() => {
      if (!active || processedOperationsRef.current.has(operationId)) {
        return;
      }
      processedOperationsRef.current.add(operationId);
      setStarting(false);
      if (current === null) {
        setDiff(null);
        setError(
          getError ??
            createAppError(
              'Internal',
              'INTERNAL_ERROR',
              'The commit diff operation could not be read.',
            ),
        );
        return;
      }
      if (current.state === 'succeeded') {
        if (getError !== null) {
          setDiff(null);
          setError(getError);
          return;
        }
        const result = current.commitDiffResult;
        if (
          !result ||
          result.snapshotId !== snapshotId ||
          result.commitOid !== commitOid
        ) {
          setDiff(null);
          setError(
            createAppError(
              'Internal',
              'INTERNAL_ERROR',
              'The commit diff operation returned an inconsistent result.',
            ),
          );
          return;
        }
        setDiff(result);
        setError(null);
        return;
      }
      setDiff(null);
      setError(
        getError ??
          current.error ??
          createAppError(
            'Internal',
            'INTERNAL_ERROR',
            'The commit diff operation did not complete.',
          ),
      );
    });
    return () => {
      active = false;
    };
  }, [
    commitOid,
    currentOperation,
    key,
    operation.error,
    operation.isLoading,
    operationMatches,
    request,
    requestMatches,
    snapshotId,
  ]);

  const cancel = useCallback(async () => {
    await operation.cancel();
  }, [operation]);

  const loading =
    key !== null &&
    error === null &&
    (starting || (requestMatches && (operation.isLoading || isOperationActive(operationState))));
  const operationPresent = requestMatches && operation.operation !== null;
  const cancelling = requestMatches && operation.isCancelling;

  return useMemo(
    () => ({
      diff,
      error,
      loading,
      cancelling,
      operationPresent,
      cancel,
    }),
    [cancel, cancelling, diff, error, loading, operationPresent],
  );
}
