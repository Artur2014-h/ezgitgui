import { useCallback, useEffect, useRef, useState } from 'react';
import type { UnlistenFn } from '@tauri-apps/api/event';

import { getGitOperation } from '../services/ipc/changesService';
import {
  requestCancelOperation,
  shouldRequestCancellation,
} from '../services/ipc/operationCancellation';
import { reportDiagnostic } from '../services/ipc/diagnosticsService';
import { subscribeGitOperationUpdated } from '../services/events/gitOperationEvents';
import type {
  AppError,
  GetOperationResponse,
  GitOperationUpdatedEvent,
  OperationIdDto,
  OperationStatusDto,
} from '../types/ipc';
import {
  createAppError,
  isTerminalOperationStatus,
  normalizeAppError,
} from '../types/ipc';

const MAX_RECONCILE_ATTEMPTS = 4;

export interface UseGitOperationResult {
  operation: GetOperationResponse | null;
  isLoading: boolean;
  isCancelling: boolean;
  error: AppError | null;
  refresh: () => Promise<void>;
  cancel: () => Promise<void>;
}

interface TrackerState {
  operationId: OperationIdDto | null;
  operation: GetOperationResponse | null;
  loading: boolean;
  cancelling: boolean;
  error: AppError | null;
}

interface InFlightRequest {
  operationId: OperationIdDto;
  generation: number;
  promise: Promise<void>;
}

const INITIAL_STATE: TrackerState = {
  operationId: null,
  operation: null,
  loading: false,
  cancelling: false,
  error: null,
};

function stateFor(operationId: OperationIdDto): TrackerState {
  return {
    operationId,
    operation: null,
    loading: true,
    cancelling: false,
    error: null,
  };
}

function mergeEvent(
  previous: GetOperationResponse | null,
  event: GitOperationUpdatedEvent,
): GetOperationResponse {
  if (previous && previous.operationId === event.operationId) {
    if (event.sequence < previous.sequence) {
      return previous;
    }
    return {
      ...previous,
      state: event.state,
      sequence: event.sequence,
      writeResult: previous.writeResult ?? null,
      historyResult: previous.historyResult ?? null,
      commitDiffResult: previous.commitDiffResult ?? null,
      error: event.error,
    };
  }
  return {
    operationId: event.operationId,
    state: event.state,
    sequence: event.sequence,
    status: null,
    fileDiff: null,
    writeResult: null,
    historyResult: null,
    commitDiffResult: null,
    error: event.error,
  };
}

export function useGitOperation(
  operationId: OperationIdDto | null,
): UseGitOperationResult {
  const [state, setState] = useState<TrackerState>(INITIAL_STATE);

  const generationRef = useRef(0);
  const operationIdRef = useRef<OperationIdDto | null>(operationId);
  const latestSequenceRef = useRef(0);
  const operationStateRef = useRef<OperationStatusDto | null>(null);
  const inFlightRef = useRef<InFlightRequest | null>(null);
  const cancelRequestRef = useRef<{
    operationId: OperationIdDto;
    promise: Promise<void>;
  } | null>(null);

  const loadOperation = useCallback(
    (
      expectedId: OperationIdDto,
      generation: number,
      markLoading: boolean,
    ): Promise<void> => {
      if (
        generation !== generationRef.current ||
        operationIdRef.current !== expectedId
      ) {
        return Promise.resolve();
      }
      const existing = inFlightRef.current;
      if (
        existing &&
        existing.operationId === expectedId &&
        existing.generation === generation
      ) {
        return existing.promise;
      }

      if (markLoading) {
        setState((previous) =>
          previous.operationId === expectedId
            ? { ...previous, loading: true, error: null }
            : stateFor(expectedId),
        );
      }

      const run = async () => {
        let attempts = 0;
        while (attempts < MAX_RECONCILE_ATTEMPTS) {
          if (
            generation !== generationRef.current ||
            operationIdRef.current !== expectedId
          ) {
            return;
          }
          attempts += 1;

          let response: GetOperationResponse;
          try {
            response = await getGitOperation(expectedId);
          } catch (error: unknown) {
            if (
              generation !== generationRef.current ||
              operationIdRef.current !== expectedId
            ) {
              return;
            }
            const appError = normalizeAppError(error);
            if (appError.code === 'OPERATION_NOT_FOUND') {
              operationStateRef.current = null;
              latestSequenceRef.current = 0;
            }
            setState((previous) => {
              const base =
                previous.operationId === expectedId
                  ? previous
                  : stateFor(expectedId);
              return {
                ...base,
                loading: false,
                error: appError,
                operation:
                  appError.code === 'OPERATION_NOT_FOUND'
                    ? null
                    : base.operation,
              };
            });
            return;
          }

          if (
            generation !== generationRef.current ||
            operationIdRef.current !== expectedId
          ) {
            return;
          }

          if (response.sequence < latestSequenceRef.current) {
            if (attempts >= MAX_RECONCILE_ATTEMPTS) {
              setState((previous) => {
                const base =
                  previous.operationId === expectedId
                    ? previous
                    : stateFor(expectedId);
                return {
                  ...base,
                  loading: false,
                  error: createAppError(
                    'Internal',
                    'INTERNAL_ERROR',
                    'The Git operation state could not be reconciled.',
                  ),
                };
              });
              return;
            }
            continue;
          }

          latestSequenceRef.current = response.sequence;
          operationStateRef.current = response.state;
          setState((previous) => {
            const base =
              previous.operationId === expectedId
                ? previous
                : stateFor(expectedId);
            if (
              base.operation &&
              base.operation.operationId === response.operationId &&
              response.sequence < base.operation.sequence
            ) {
              return base;
            }
            return {
              ...base,
              operation: response,
              loading: false,
              error: null,
            };
          });
          return;
        }
      };

      const promise = run();
      inFlightRef.current = {
        operationId: expectedId,
        generation,
        promise,
      };
      void promise.finally(() => {
        if (inFlightRef.current?.promise === promise) {
          inFlightRef.current = null;
        }
      });
      return promise;
    },
    [],
  );

  useEffect(() => {
    operationIdRef.current = operationId;
    generationRef.current += 1;
    const generation = generationRef.current;
    latestSequenceRef.current = 0;
    operationStateRef.current = null;
    let active = true;
    let ready = false;
    let unlisten: UnlistenFn | undefined;

    if (!operationId) {
      return () => {
        active = false;
        generationRef.current += 1;
      };
    }

    const recoverIfNeeded = () => {
      if (!active || !ready) {
        return;
      }
      const currentId = operationIdRef.current;
      const currentState = operationStateRef.current;
      if (
        !currentId ||
        (currentState !== 'running' && currentState !== 'cancelling')
      ) {
        return;
      }
      void loadOperation(currentId, generation, false);
    };

    const handleFocus = () => {
      recoverIfNeeded();
    };
    const handleVisibility = () => {
      if (document.visibilityState === 'visible') {
        recoverIfNeeded();
      }
    };
    window.addEventListener('focus', handleFocus);
    document.addEventListener('visibilitychange', handleVisibility);

    const start = async () => {
      try {
        const cleanup = await subscribeGitOperationUpdated((payload) => {
          if (!active || payload.operationId !== operationIdRef.current) {
            return;
          }
          if (payload.sequence <= latestSequenceRef.current) {
            return;
          }
          latestSequenceRef.current = payload.sequence;
          operationStateRef.current = payload.state;
          const terminal = isTerminalOperationStatus(payload.state);
          setState((previous) => {
            const base =
              previous.operationId === operationId
                ? previous
                : stateFor(operationId);
            const merged = mergeEvent(base.operation, payload);
            return {
              ...base,
              operation: merged,
              loading: terminal ? true : base.loading,
            };
          });
          if (terminal && ready) {
            void loadOperation(operationId, generation, false);
          }
        });
        if (active) {
          unlisten = cleanup;
        } else {
          cleanup();
        }
      } catch (error: unknown) {
        if (active) {
          void reportDiagnostic({
            level: 'warn',
            component: 'events',
            operation: 'git-operation-updated.subscribe',
            message:
              error instanceof Error
                ? error.message
                : 'Failed to subscribe to git-operation-updated',
            errorCode: 'FRONTEND_EVENT_ERROR',
          });
        }
      }
      if (!active || generation !== generationRef.current) {
        return;
      }
      ready = true;
      void loadOperation(operationId, generation, false);
    };

    void start();

    return () => {
      active = false;
      generationRef.current += 1;
      unlisten?.();
      unlisten = undefined;
      window.removeEventListener('focus', handleFocus);
      document.removeEventListener('visibilitychange', handleVisibility);
    };
  }, [operationId, loadOperation]);

  const refresh = useCallback(async () => {
    const current = operationIdRef.current;
    if (!current) {
      return;
    }
    await loadOperation(current, generationRef.current, true);
  }, [loadOperation]);

  const cancel = useCallback((): Promise<void> => {
    const current = operationIdRef.current;
    if (!current) {
      return Promise.resolve();
    }
    const existingCancel = cancelRequestRef.current;
    if (existingCancel && existingCancel.operationId === current) {
      return existingCancel.promise;
    }
    if (!shouldRequestCancellation(operationStateRef.current)) {
      return Promise.resolve();
    }
    const generation = generationRef.current;

    const perform = async () => {
      setState((previous) =>
        previous.operationId === current
          ? { ...previous, cancelling: true }
          : { ...stateFor(current), cancelling: true },
      );
      const outcome = await requestCancelOperation(current);
      if (
        generation !== generationRef.current ||
        operationIdRef.current !== current
      ) {
        return;
      }

      const reconcileAfterCancel = async () => {
        await loadOperation(current, generation, false);
        if (
          generation === generationRef.current &&
          operationIdRef.current === current &&
          operationStateRef.current === 'running'
        ) {
          await loadOperation(current, generation, false);
        }
      };

      if (
        outcome.status === 'accepted' ||
        outcome.status === 'not-accepted'
      ) {
        setState((previous) => {
          const base =
            previous.operationId === current ? previous : stateFor(current);
          if (
            base.operation &&
            isTerminalOperationStatus(base.operation.state)
          ) {
            return { ...base, cancelling: false };
          }
          return {
            ...base,
            cancelling: false,
            error: null,
            operation: base.operation
              ? { ...base.operation, state: outcome.state }
              : base.operation,
          };
        });
        await reconcileAfterCancel();
        return;
      }

      if (outcome.status === 'benign') {
        if (outcome.code === 'OPERATION_NOT_FOUND') {
          operationStateRef.current = null;
          latestSequenceRef.current = 0;
          setState((previous) => {
            const base =
              previous.operationId === current ? previous : stateFor(current);
            return {
              ...base,
              cancelling: false,
              loading: false,
              error: outcome.error,
              operation: null,
            };
          });
          return;
        }
        setState((previous) => {
          const base =
            previous.operationId === current ? previous : stateFor(current);
          return { ...base, cancelling: false };
        });
        await reconcileAfterCancel();
        return;
      }

      setState((previous) => {
        const base =
          previous.operationId === current ? previous : stateFor(current);
        return {
          ...base,
          cancelling: false,
          loading: false,
          error: outcome.error,
        };
      });
    };

    const promise = perform();
    cancelRequestRef.current = { operationId: current, promise };
    void promise.finally(() => {
      if (cancelRequestRef.current?.promise === promise) {
        cancelRequestRef.current = null;
      }
    });
    return promise;
  }, [loadOperation]);

  const current =
    operationId !== null && state.operationId === operationId ? state : null;
  const operation = current?.operation ?? null;
  const isLoading =
    operationId !== null && (current === null || current.loading);
  const isCancelling = current?.cancelling ?? false;
  const requestError = current?.error ?? null;

  return {
    operation,
    isLoading,
    isCancelling,
    error: requestError ?? operation?.error ?? null,
    refresh,
    cancel,
  };
}
