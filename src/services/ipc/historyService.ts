import type {
  HistoryFilterDto,
  StartGitHistoryRequest,
  StartGitOperationResponse,
} from '../../types/ipc';
import { isStartGitOperationResponse } from '../../types/ipc';
import { invokeCommand } from './invoke';

export interface StartGitHistoryInput {
  repositoryPath: string;
  filter?: HistoryFilterDto | null;
  pageSize?: number | null;
  snapshotId?: string | null;
  cursor?: string | null;
}

/**
 * Requests either a new immutable read-only history snapshot or the next page
 * of an existing snapshot. The frontend never supplies commit OIDs, revisions
 * or numeric offsets; only the opaque backend snapshot id and cursor are
 * echoed back for continuation.
 */
export async function startGitHistory(
  input: StartGitHistoryInput,
): Promise<StartGitOperationResponse> {
  const request: StartGitHistoryRequest = {
    repositoryPath: input.repositoryPath,
    filter: input.filter ?? null,
    pageSize: input.pageSize ?? null,
    snapshotId: input.snapshotId ?? null,
    cursor: input.cursor ?? null,
  };
  return invokeCommand(
    'git_start_history',
    { request },
    isStartGitOperationResponse,
  );
}
