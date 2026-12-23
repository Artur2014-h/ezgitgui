import type {
  CancelOperationRequest,
  CancelOperationResponse,
  DiffScopeDto,
  GetOperationRequest,
  GetOperationResponse,
  OperationIdDto,
  StartGitFileDiffRequest,
  StartGitOperationResponse,
  StartGitStatusRequest,
} from '../../types/ipc';
import {
  isCancelOperationResponse,
  isGetOperationResponse,
  isStartGitOperationResponse,
} from '../../types/ipc';
import { invokeCommand } from './invoke';

export interface StartFileDiffInput {
  repositoryPath: string;
  path: string;
  oldPath?: string | null;
  scope: DiffScopeDto;
}

export async function startGitStatus(
  repositoryPath: string,
): Promise<StartGitOperationResponse> {
  const request: StartGitStatusRequest = { repositoryPath };
  return invokeCommand(
    'git_start_status',
    { request },
    isStartGitOperationResponse,
  );
}

export async function startGitFileDiff(
  input: StartFileDiffInput,
): Promise<StartGitOperationResponse> {
  const request: StartGitFileDiffRequest = {
    repositoryPath: input.repositoryPath,
    path: input.path,
    oldPath: input.oldPath ?? null,
    scope: input.scope,
  };
  return invokeCommand(
    'git_start_file_diff',
    { request },
    isStartGitOperationResponse,
  );
}

export async function getGitOperation(
  operationId: OperationIdDto,
): Promise<GetOperationResponse> {
  const request: GetOperationRequest = { operationId };
  return invokeCommand('git_get_operation', { request }, isGetOperationResponse);
}

export async function cancelGitOperation(
  operationId: OperationIdDto,
): Promise<CancelOperationResponse> {
  const request: CancelOperationRequest = { operationId };
  return invokeCommand(
    'git_cancel_operation',
    { request },
    isCancelOperationResponse,
  );
}
