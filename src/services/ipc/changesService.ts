import type {
  CancelOperationRequest,
  CancelOperationResponse,
  DiffScopeDto,
  GetOperationRequest,
  GetOperationResponse,
  GetRepositoryStateRequest,
  OperationIdDto,
  PreflightWriteRequest,
  PreflightWriteResponse,
  RepositoryStateResponse,
  ResolveManualRecoveryRequest,
  ResolveManualRecoveryResponse,
  StartCommitRequest,
  StartGitFileDiffRequest,
  StartGitOperationResponse,
  StartGitStatusRequest,
  StartStageRequest,
  StartUnstageRequest,
} from '../../types/ipc';
import {
  isCancelOperationResponse,
  isGetOperationResponse,
  isPreflightWriteResponse,
  isRepositoryStateResponse,
  isResolveManualRecoveryResponse,
  isStartGitOperationResponse,
} from '../../types/ipc';
import type { WriteOperationKindDto } from '../../types/ipc';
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

export interface PreflightWriteInput {
  repositoryPath: string;
  operation: WriteOperationKindDto;
  paths: string[];
  message?: string | null;
}

export async function preflightWrite(
  input: PreflightWriteInput,
): Promise<PreflightWriteResponse> {
  const request: PreflightWriteRequest = {
    repositoryPath: input.repositoryPath,
    operation: input.operation,
    paths: input.paths,
    message: input.message ?? null,
  };
  return invokeCommand(
    'git_preflight_write',
    { request },
    isPreflightWriteResponse,
  );
}

export async function getRepositoryState(
  repositoryPath: string,
): Promise<RepositoryStateResponse> {
  const request: GetRepositoryStateRequest = { repositoryPath };
  return invokeCommand(
    'git_get_repository_state',
    { request },
    isRepositoryStateResponse,
  );
}

export async function resolveManualRecovery(
  repositoryPath: string,
  recoveryId: string,
): Promise<ResolveManualRecoveryResponse> {
  const request: ResolveManualRecoveryRequest = {
    repositoryPath,
    recoveryId,
  };
  return invokeCommand(
    'git_resolve_manual_recovery',
    { request },
    isResolveManualRecoveryResponse,
  );
}

export async function startGitStage(
  repositoryPath: string,
  snapshotHash: string,
  paths: string[],
): Promise<StartGitOperationResponse> {
  const request: StartStageRequest = { repositoryPath, snapshotHash, paths };
  return invokeCommand(
    'git_start_stage',
    { request },
    isStartGitOperationResponse,
  );
}

export async function startGitUnstage(
  repositoryPath: string,
  snapshotHash: string,
  paths: string[],
): Promise<StartGitOperationResponse> {
  const request: StartUnstageRequest = {
    repositoryPath,
    snapshotHash,
    paths,
  };
  return invokeCommand(
    'git_start_unstage',
    { request },
    isStartGitOperationResponse,
  );
}

export async function startGitCommit(
  repositoryPath: string,
  snapshotHash: string,
  message: string,
): Promise<StartGitOperationResponse> {
  const request: StartCommitRequest = {
    repositoryPath,
    snapshotHash,
    message,
  };
  return invokeCommand(
    'git_start_commit',
    { request },
    isStartGitOperationResponse,
  );
}
