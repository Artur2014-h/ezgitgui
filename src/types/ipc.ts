import type { AdmissionStateDto } from './generated/AdmissionStateDto';
import type { AppError } from './generated/AppError';
import type { AppMode } from './generated/AppMode';
import type { CancelOperationRequest } from './generated/CancelOperationRequest';
import type { CancelOperationResponse } from './generated/CancelOperationResponse';
import type { ChangedFileDto } from './generated/ChangedFileDto';
import type { ChangeStatusDto } from './generated/ChangeStatusDto';
import type { CommitDiffDto } from './generated/CommitDiffDto';
import type { CommitDiffFileDto } from './generated/CommitDiffFileDto';
import type { DiagnosticLevel } from './generated/DiagnosticLevel';
import type { DiffHunkDto } from './generated/DiffHunkDto';
import type { DiffLineDto } from './generated/DiffLineDto';
import type { DiffLineKindDto } from './generated/DiffLineKindDto';
import type { DiffScopeDto } from './generated/DiffScopeDto';
import type { DiffStatsDto } from './generated/DiffStatsDto';
import type { ErrorCategory } from './generated/ErrorCategory';
import type { FrontendDiagnosticComponent } from './generated/FrontendDiagnosticComponent';
import type { GetAppInfoResponse } from './generated/GetAppInfoResponse';
import type { GetOperationRequest } from './generated/GetOperationRequest';
import type { GetOperationResponse } from './generated/GetOperationResponse';
import type { GetRepositoryStateRequest } from './generated/GetRepositoryStateRequest';
import type { GetSettingsResponse } from './generated/GetSettingsResponse';
import type { GitFileDiffDto } from './generated/GitFileDiffDto';
import type { GitOperationUpdatedEvent } from './generated/GitOperationUpdatedEvent';
import type { GitStatusDto } from './generated/GitStatusDto';
import type { HistoryCommitDto } from './generated/HistoryCommitDto';
import type { HistoryFilterDto } from './generated/HistoryFilterDto';
import type { HistoryFilterKindDto } from './generated/HistoryFilterKindDto';
import type { HistoryPageDto } from './generated/HistoryPageDto';
import type { HistoryRefDto } from './generated/HistoryRefDto';
import type { HistoryRefKindDto } from './generated/HistoryRefKindDto';
import type { Locale } from './generated/Locale';
import type { ManualRecoveryStatusDto } from './generated/ManualRecoveryStatusDto';
import type { OperationIdDto } from './generated/OperationIdDto';
import type { OperationStatusDto } from './generated/OperationStatusDto';
import type { PreflightWriteRequest } from './generated/PreflightWriteRequest';
import type { PreflightWriteResponse } from './generated/PreflightWriteResponse';
import type { RecoveryIssueDto } from './generated/RecoveryIssueDto';
import type { RecoveryIssueKindDto } from './generated/RecoveryIssueKindDto';
import type { RecoveryReasonCodeDto } from './generated/RecoveryReasonCodeDto';
import type { ReportFrontendDiagnosticRequest } from './generated/ReportFrontendDiagnosticRequest';
import type { ReportFrontendDiagnosticResponse } from './generated/ReportFrontendDiagnosticResponse';
import type { RepositoryStateResponse } from './generated/RepositoryStateResponse';
import type { ResolveManualRecoveryRequest } from './generated/ResolveManualRecoveryRequest';
import type { ResolveManualRecoveryResponse } from './generated/ResolveManualRecoveryResponse';
import type { SettingsDto } from './generated/SettingsDto';
import type { SettingsUpdatedEvent } from './generated/SettingsUpdatedEvent';
import type { StartGitCommitDiffRequest } from './generated/StartGitCommitDiffRequest';
import type { StartGitFileDiffRequest } from './generated/StartGitFileDiffRequest';
import type { StartGitHistoryRequest } from './generated/StartGitHistoryRequest';
import type { StartGitOperationResponse } from './generated/StartGitOperationResponse';
import type { StartGitStatusRequest } from './generated/StartGitStatusRequest';
import type { StartCommitRequest } from './generated/StartCommitRequest';
import type { StartStageRequest } from './generated/StartStageRequest';
import type { StartUnstageRequest } from './generated/StartUnstageRequest';
import type { ThemePreference } from './generated/ThemePreference';
import type { UpdateSettingsRequest } from './generated/UpdateSettingsRequest';
import type { UpdateSettingsResponse } from './generated/UpdateSettingsResponse';
import type { WriteOperationKindDto } from './generated/WriteOperationKindDto';
import type { WriteOperationResultDto } from './generated/WriteOperationResultDto';
import type { WriteOutcomeDto } from './generated/WriteOutcomeDto';

export type {
  AdmissionStateDto,
  AppError,
  AppMode,
  CancelOperationRequest,
  CancelOperationResponse,
  ChangedFileDto,
  ChangeStatusDto,
  CommitDiffDto,
  CommitDiffFileDto,
  DiagnosticLevel,
  DiffHunkDto,
  DiffLineDto,
  DiffLineKindDto,
  DiffScopeDto,
  DiffStatsDto,
  ErrorCategory,
  FrontendDiagnosticComponent,
  GetAppInfoResponse,
  GetOperationRequest,
  GetOperationResponse,
  GetRepositoryStateRequest,
  GetSettingsResponse,
  GitFileDiffDto,
  GitOperationUpdatedEvent,
  GitStatusDto,
  HistoryCommitDto,
  HistoryFilterDto,
  HistoryFilterKindDto,
  HistoryPageDto,
  HistoryRefDto,
  HistoryRefKindDto,
  Locale,
  ManualRecoveryStatusDto,
  OperationIdDto,
  OperationStatusDto,
  PreflightWriteRequest,
  PreflightWriteResponse,
  RecoveryIssueDto,
  RecoveryIssueKindDto,
  RecoveryReasonCodeDto,
  ReportFrontendDiagnosticRequest,
  ReportFrontendDiagnosticResponse,
  RepositoryStateResponse,
  ResolveManualRecoveryRequest,
  ResolveManualRecoveryResponse,
  SettingsDto,
  SettingsUpdatedEvent,
  StartGitCommitDiffRequest,
  StartGitFileDiffRequest,
  StartGitHistoryRequest,
  StartGitOperationResponse,
  StartGitStatusRequest,
  StartCommitRequest,
  StartStageRequest,
  StartUnstageRequest,
  ThemePreference,
  UpdateSettingsRequest,
  UpdateSettingsResponse,
  WriteOperationKindDto,
  WriteOperationResultDto,
  WriteOutcomeDto,
};

export const LOCALES: readonly Locale[] = ['en', 'ru'];
export const THEME_PREFERENCES: readonly ThemePreference[] = [
  'system',
  'light',
  'dark',
];
export const APP_MODES: readonly AppMode[] = ['simple', 'advanced'];
export const DIAGNOSTIC_LEVELS: readonly DiagnosticLevel[] = [
  'error',
  'warn',
  'info',
  'debug',
  'trace',
];
export const FRONTEND_DIAGNOSTIC_COMPONENTS: readonly FrontendDiagnosticComponent[] =
  ['app-bootstrap', 'app-shell', 'settings', 'ipc', 'store', 'events'];
export const ERROR_CATEGORIES: readonly ErrorCategory[] = [
  'Validation',
  'NotFound',
  'Conflict',
  'Database',
  'Permission',
  'Io',
  'Internal',
  'Unavailable',
];
export const OPERATION_STATUSES: readonly OperationStatusDto[] = [
  'running',
  'cancelling',
  'succeeded',
  'failed',
  'cancelled',
];
export const WRITE_OPERATION_KINDS: readonly WriteOperationKindDto[] = [
  'stage',
  'unstage',
  'commit',
];
export const WRITE_OUTCOMES: readonly WriteOutcomeDto[] = [
  'succeeded',
  'partiallySucceeded',
  'failed',
  'cancelled',
  'unconfirmed',
];
export const ADMISSION_STATES: readonly AdmissionStateDto[] = [
  'open',
  'blockedByUnconfirmed',
  'recovering',
  'starting',
  'uncertainAdmission',
  'closing',
];
export const DIFF_SCOPES: readonly DiffScopeDto[] = [
  'staged',
  'unstaged',
  'untracked',
];
export const CHANGE_STATUSES: readonly ChangeStatusDto[] = [
  'none',
  'modified',
  'added',
  'deleted',
  'renamed',
  'copied',
  'typeChanged',
  'unmerged',
  'untracked',
];
export const DIFF_LINE_KINDS: readonly DiffLineKindDto[] = [
  'context',
  'addition',
  'deletion',
];
export const RECOVERY_ISSUE_KINDS: readonly RecoveryIssueKindDto[] = [
  'stage',
  'unstage',
  'discard',
  'commit',
  'fetch',
  'push',
  'pull',
];
export const RECOVERY_REASON_CODES: readonly RecoveryReasonCodeDto[] = [
  'RECOVERY_ENTRY_NOT_FOUND',
  'RECOVERY_ENTRY_INELIGIBLE',
  'RECOVERY_IDENTITY_MISMATCH',
  'RECOVERY_WORKTREE_MISMATCH',
  'RECOVERY_BASELINE_MISMATCH',
  'RECOVERY_EVIDENCE_INSUFFICIENT',
  'RECOVERY_LOCK_ARTIFACTS_PRESENT',
  'RECOVERY_INSPECTION_IN_PROGRESS',
  'RECOVERY_RESOLUTION_UNCERTAIN',
];
export const HISTORY_FILTER_KINDS: readonly HistoryFilterKindDto[] = [
  'head',
  'allLocalRefs',
  'branch',
  'tag',
];
export const HISTORY_REF_KINDS: readonly HistoryRefKindDto[] = [
  'branch',
  'tag',
];
export const MANUAL_RECOVERY_STATUSES: readonly ManualRecoveryStatusDto[] = [
  'resolved',
  'stillBlocked',
  'uncertain',
];

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

function isOneOf<T extends string>(
  value: unknown,
  allowed: readonly T[],
): value is T {
  if (typeof value !== 'string') {
    return false;
  }
  for (const item of allowed) {
    if (item === value) {
      return true;
    }
  }
  return false;
}

export function isLocale(value: unknown): value is Locale {
  return isOneOf(value, LOCALES);
}

export function isThemePreference(value: unknown): value is ThemePreference {
  return isOneOf(value, THEME_PREFERENCES);
}

export function isAppMode(value: unknown): value is AppMode {
  return isOneOf(value, APP_MODES);
}

export function isDiagnosticLevel(value: unknown): value is DiagnosticLevel {
  return isOneOf(value, DIAGNOSTIC_LEVELS);
}

export function isFrontendDiagnosticComponent(
  value: unknown,
): value is FrontendDiagnosticComponent {
  return isOneOf(value, FRONTEND_DIAGNOSTIC_COMPONENTS);
}

export function isSettingsDto(value: unknown): value is SettingsDto {
  return (
    isRecord(value) &&
    isLocale(value.locale) &&
    isThemePreference(value.theme) &&
    isAppMode(value.mode)
  );
}

export function isGetAppInfoResponse(
  value: unknown,
): value is GetAppInfoResponse {
  return (
    isRecord(value) &&
    typeof value.name === 'string' &&
    typeof value.version === 'string' &&
    typeof value.ipcProtocolVersion === 'number' &&
    typeof value.schemaVersion === 'number'
  );
}

export function isGetSettingsResponse(
  value: unknown,
): value is GetSettingsResponse {
  return isRecord(value) && isSettingsDto(value.settings);
}

export function isUpdateSettingsResponse(
  value: unknown,
): value is UpdateSettingsResponse {
  return isRecord(value) && isSettingsDto(value.settings);
}

export function isSettingsUpdatedEvent(
  value: unknown,
): value is SettingsUpdatedEvent {
  return isRecord(value) && isSettingsDto(value.settings);
}

export function isOperationIdDto(value: unknown): value is OperationIdDto {
  return typeof value === 'string' && /^[1-9][0-9]*$/.test(value);
}

export function isOperationStatusDto(
  value: unknown,
): value is OperationStatusDto {
  return isOneOf(value, OPERATION_STATUSES);
}

export function isTerminalOperationStatus(
  status: OperationStatusDto | null | undefined,
): boolean {
  return status === 'succeeded' || status === 'failed' || status === 'cancelled';
}

export function isDiffScopeDto(value: unknown): value is DiffScopeDto {
  return isOneOf(value, DIFF_SCOPES);
}

export function isChangeStatusDto(value: unknown): value is ChangeStatusDto {
  return isOneOf(value, CHANGE_STATUSES);
}

export function isDiffLineKindDto(value: unknown): value is DiffLineKindDto {
  return isOneOf(value, DIFF_LINE_KINDS);
}

export function isChangedFileDto(value: unknown): value is ChangedFileDto {
  return (
    isRecord(value) &&
    typeof value.path === 'string' &&
    (value.originalPath === null || typeof value.originalPath === 'string') &&
    isChangeStatusDto(value.indexStatus) &&
    isChangeStatusDto(value.worktreeStatus)
  );
}

export function isGitStatusDto(value: unknown): value is GitStatusDto {
  return (
    isRecord(value) &&
    Array.isArray(value.files) &&
    value.files.every(isChangedFileDto)
  );
}

function isNullableNumber(value: unknown): value is number | null {
  return value === null || (typeof value === 'number' && Number.isInteger(value));
}

export function isDiffLineDto(value: unknown): value is DiffLineDto {
  return (
    isRecord(value) &&
    isDiffLineKindDto(value.kind) &&
    isNullableNumber(value.oldLine) &&
    isNullableNumber(value.newLine) &&
    typeof value.content === 'string' &&
    typeof value.noNewline === 'boolean'
  );
}

export function isDiffHunkDto(value: unknown): value is DiffHunkDto {
  return (
    isRecord(value) &&
    typeof value.oldStart === 'number' &&
    typeof value.oldLines === 'number' &&
    typeof value.newStart === 'number' &&
    typeof value.newLines === 'number' &&
    typeof value.header === 'string' &&
    Array.isArray(value.lines) &&
    value.lines.every(isDiffLineDto)
  );
}

export function isDiffStatsDto(value: unknown): value is DiffStatsDto {
  return (
    isRecord(value) &&
    typeof value.additions === 'number' &&
    typeof value.deletions === 'number'
  );
}

export function isGitFileDiffDto(value: unknown): value is GitFileDiffDto {
  return (
    isRecord(value) &&
    typeof value.path === 'string' &&
    (value.oldPath === null || typeof value.oldPath === 'string') &&
    isDiffScopeDto(value.scope) &&
    typeof value.isBinary === 'boolean' &&
    typeof value.modeChanged === 'boolean' &&
    Array.isArray(value.hunks) &&
    value.hunks.every(isDiffHunkDto) &&
    isDiffStatsDto(value.stats)
  );
}

export function isStartGitOperationResponse(
  value: unknown,
): value is StartGitOperationResponse {
  return (
    isRecord(value) &&
    isOperationIdDto(value.operationId) &&
    isOperationStatusDto(value.state)
  );
}

export function isHistoryFilterKindDto(
  value: unknown,
): value is HistoryFilterKindDto {
  return isOneOf(value, HISTORY_FILTER_KINDS);
}

export function isHistoryRefKindDto(
  value: unknown,
): value is HistoryRefKindDto {
  return isOneOf(value, HISTORY_REF_KINDS);
}

export function isHistoryFilterDto(
  value: unknown,
): value is HistoryFilterDto {
  return (
    isRecord(value) &&
    isHistoryFilterKindDto(value.kind) &&
    (value.name === null || typeof value.name === 'string')
  );
}

export function isHistoryRefDto(value: unknown): value is HistoryRefDto {
  return (
    isRecord(value) &&
    typeof value.fullName === 'string' &&
    typeof value.shortName === 'string' &&
    isHistoryRefKindDto(value.kind) &&
    typeof value.targetOid === 'string'
  );
}

export function isHistoryCommitDto(
  value: unknown,
): value is HistoryCommitDto {
  return (
    isRecord(value) &&
    typeof value.oid === 'string' &&
    Array.isArray(value.parents) &&
    value.parents.every((parent) => typeof parent === 'string') &&
    typeof value.authorName === 'string' &&
    typeof value.authorEmail === 'string' &&
    typeof value.authorTimestamp === 'number' &&
    typeof value.committerName === 'string' &&
    typeof value.committerEmail === 'string' &&
    typeof value.committerTimestamp === 'number' &&
    typeof value.subject === 'string' &&
    typeof value.body === 'string'
  );
}

export function isCommitDiffFileDto(
  value: unknown,
): value is CommitDiffFileDto {
  return (
    isRecord(value) &&
    typeof value.path === 'string' &&
    (value.oldPath === null || typeof value.oldPath === 'string') &&
    typeof value.isBinary === 'boolean' &&
    typeof value.modeChanged === 'boolean' &&
    Array.isArray(value.hunks) &&
    value.hunks.every(isDiffHunkDto) &&
    isDiffStatsDto(value.stats)
  );
}

export function isCommitDiffDto(value: unknown): value is CommitDiffDto {
  return (
    isRecord(value) &&
    typeof value.snapshotId === 'string' &&
    typeof value.commitOid === 'string' &&
    (value.parentOid === null || typeof value.parentOid === 'string') &&
    Array.isArray(value.files) &&
    value.files.every(isCommitDiffFileDto)
  );
}

export function isHistoryPageDto(value: unknown): value is HistoryPageDto {
  return (
    isRecord(value) &&
    typeof value.snapshotId === 'string' &&
    isHistoryFilterDto(value.filter) &&
    (value.headOid === null || typeof value.headOid === 'string') &&
    (value.headBranch === null || typeof value.headBranch === 'string') &&
    Array.isArray(value.refs) &&
    value.refs.every(isHistoryRefDto) &&
    Array.isArray(value.commits) &&
    value.commits.every(isHistoryCommitDto) &&
    (value.nextCursor === null || typeof value.nextCursor === 'string') &&
    typeof value.hasMore === 'boolean' &&
    typeof value.reachedLimit === 'boolean'
  );
}

export function isWriteOperationResultDto(
  value: unknown,
): value is WriteOperationResultDto {
  return (
    isRecord(value) &&
    isOperationIdDto(value.operationId) &&
    isOneOf(value.kind, WRITE_OPERATION_KINDS) &&
    isOneOf(value.outcome, WRITE_OUTCOMES) &&
    typeof value.recoveryRequired === 'boolean' &&
    Array.isArray(value.changedPaths) &&
    value.changedPaths.every((item) => typeof item === 'string') &&
    Array.isArray(value.unchangedPaths) &&
    value.unchangedPaths.every((item) => typeof item === 'string') &&
    (value.commitOid === null || typeof value.commitOid === 'string') &&
    (value.errorCode === null || typeof value.errorCode === 'string')
  );
}

export function isGetOperationResponse(
  value: unknown,
): value is GetOperationResponse {
  return (
    isRecord(value) &&
    isOperationIdDto(value.operationId) &&
    isOperationStatusDto(value.state) &&
    typeof value.sequence === 'number' &&
    (value.status === null || isGitStatusDto(value.status)) &&
    (value.fileDiff === null || isGitFileDiffDto(value.fileDiff)) &&
    (value.writeResult === null ||
      isWriteOperationResultDto(value.writeResult)) &&
    (value.historyResult === null || isHistoryPageDto(value.historyResult)) &&
    (value.commitDiffResult === null ||
      isCommitDiffDto(value.commitDiffResult)) &&
    (value.error === null || isAppError(value.error))
  );
}

export function isPreflightWriteResponse(
  value: unknown,
): value is PreflightWriteResponse {
  return (
    isRecord(value) &&
    typeof value.snapshotHash === 'string' &&
    Array.isArray(value.paths) &&
    value.paths.every((item) => typeof item === 'string') &&
    isOneOf(value.admissionState, ADMISSION_STATES) &&
    typeof value.commitMessageRequired === 'boolean'
  );
}

export function isRecoveryIssueDto(value: unknown): value is RecoveryIssueDto {
  return (
    isRecord(value) &&
    typeof value.recoveryId === 'string' &&
    isOneOf(value.kind, RECOVERY_ISSUE_KINDS) &&
    isOneOf(value.reasonCode, RECOVERY_REASON_CODES) &&
    typeof value.eligibleForManualResolution === 'boolean'
  );
}

export function isRepositoryStateResponse(
  value: unknown,
): value is RepositoryStateResponse {
  return (
    isRecord(value) &&
    isOneOf(value.admissionState, ADMISSION_STATES) &&
    typeof value.recoveryRequired === 'boolean' &&
    typeof value.writeAllowed === 'boolean' &&
    Array.isArray(value.recoveryIssues) &&
    value.recoveryIssues.every(isRecoveryIssueDto)
  );
}

export function isResolveManualRecoveryResponse(
  value: unknown,
): value is ResolveManualRecoveryResponse {
  return (
    isRecord(value) &&
    typeof value.recoveryId === 'string' &&
    isOneOf(value.status, MANUAL_RECOVERY_STATUSES) &&
    (value.reasonCode === null ||
      isOneOf(value.reasonCode, RECOVERY_REASON_CODES)) &&
    isOneOf(value.admissionState, ADMISSION_STATES) &&
    typeof value.recoveryRequired === 'boolean' &&
    typeof value.writeAllowed === 'boolean' &&
    Array.isArray(value.remainingIssues) &&
    value.remainingIssues.every(isRecoveryIssueDto)
  );
}

export function isCancelOperationResponse(
  value: unknown,
): value is CancelOperationResponse {
  return (
    isRecord(value) &&
    isOperationIdDto(value.operationId) &&
    isOperationStatusDto(value.state) &&
    typeof value.accepted === 'boolean'
  );
}

export function isGitOperationUpdatedEvent(
  value: unknown,
): value is GitOperationUpdatedEvent {
  return (
    isRecord(value) &&
    isOperationIdDto(value.operationId) &&
    isOperationStatusDto(value.state) &&
    typeof value.sequence === 'number' &&
    (value.error === null || isAppError(value.error))
  );
}

export function isReportFrontendDiagnosticResponse(
  value: unknown,
): value is ReportFrontendDiagnosticResponse {
  return isRecord(value) && typeof value.accepted === 'boolean';
}

export function isAppError(value: unknown): value is AppError {
  return (
    isRecord(value) &&
    isOneOf(value.category, ERROR_CATEGORIES) &&
    typeof value.code === 'string' &&
    typeof value.message === 'string' &&
    typeof value.retryable === 'boolean'
  );
}

export function createAppError(
  category: ErrorCategory,
  code: string,
  message: string,
  retryable = false,
): AppError {
  return { category, code, message, retryable };
}

export function normalizeAppError(error: unknown): AppError {
  if (isAppError(error)) {
    return error;
  }
  if (error instanceof Error) {
    return createAppError(
      'Internal',
      'INTERNAL_ERROR',
      'An unexpected error occurred.',
    );
  }
  if (typeof error === 'string' && error.trim().length > 0) {
    return createAppError(
      'Internal',
      'INTERNAL_ERROR',
      'An unexpected error occurred.',
    );
  }
  return createAppError(
    'Internal',
    'INTERNAL_ERROR',
    'An unexpected error occurred.',
  );
}
