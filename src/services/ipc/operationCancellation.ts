import { cancelGitOperation } from './changesService';
import type {
  AppError,
  OperationIdDto,
  OperationStatusDto,
} from '../../types/ipc';
import {
  isTerminalOperationStatus,
  normalizeAppError,
} from '../../types/ipc';

export type CancelOperationOutcome =
  | { status: 'accepted'; state: OperationStatusDto }
  | { status: 'not-accepted'; state: OperationStatusDto }
  | {
      status: 'benign';
      code: 'OPERATION_ALREADY_FINISHED' | 'OPERATION_NOT_FOUND';
      error: AppError;
    }
  | { status: 'error'; error: AppError };

/**
 * Requests cancellation through the existing IPC command and classifies the
 * answer. Only a confirmed `accepted === true` response counts as accepted;
 * terminal/expired operations are returned as benign outcomes for recovery.
 */
export async function requestCancelOperation(
  operationId: OperationIdDto,
): Promise<CancelOperationOutcome> {
  try {
    const response = await cancelGitOperation(operationId);
    if (response.accepted) {
      return { status: 'accepted', state: response.state };
    }
    return { status: 'not-accepted', state: response.state };
  } catch (error: unknown) {
    const appError = normalizeAppError(error);
    if (
      appError.code === 'OPERATION_ALREADY_FINISHED' ||
      appError.code === 'OPERATION_NOT_FOUND'
    ) {
      return { status: 'benign', code: appError.code, error: appError };
    }
    return { status: 'error', error: appError };
  }
}

/**
 * Only operations that are still observed as `running` (or whose state is not
 * known yet) need a cancellation request. Terminal and already-cancelling
 * operations do not need another request.
 */
export function shouldRequestCancellation(
  state: OperationStatusDto | null | undefined,
): boolean {
  return state !== 'cancelling' && !isTerminalOperationStatus(state);
}

/**
 * Best-effort cancellation for operations whose result is no longer needed
 * (replaced request or unmounted component). Never updates UI and never claims
 * success unless the backend confirmed the request.
 */
export async function cancelOperationSilently(
  operationId: OperationIdDto,
): Promise<boolean> {
  const outcome = await requestCancelOperation(operationId);
  return outcome.status === 'accepted';
}
