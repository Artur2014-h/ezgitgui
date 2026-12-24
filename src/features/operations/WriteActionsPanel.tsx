import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { useGitOperation } from '../../hooks/useGitOperation';
import { useI18n } from '../../i18n';
import {
  getRepositoryState,
  preflightWrite,
  resolveManualRecovery,
  startGitCommit,
  startGitStage,
  startGitUnstage,
} from '../../services/ipc/changesService';
import type {
  AppError,
  ChangedFileDto,
  OperationIdDto,
  RecoveryIssueKindDto,
  RepositoryStateResponse,
} from '../../types/ipc';
import {
  createAppError,
  isTerminalOperationStatus,
  normalizeAppError,
} from '../../types/ipc';
import {
  admissionMessageKey,
  expandedUnstagePaths,
  isStageableFile,
  isStagedForCommit,
  isUnstageableFile,
} from './operationsModel';
import styles from '../changes/Changes.module.css';

const MAX_COMMIT_MESSAGE_BYTES = 64 * 1024;
const encoder = new TextEncoder();

export interface WriteActionsPanelProps {
  repositoryPath: string;
  files: ChangedFileDto[];
  selectedPaths: ReadonlySet<string>;
  onToggleSelection: (path: string) => void;
  onRefresh: () => void;
}

function errorMessage(error: AppError, t: ReturnType<typeof useI18n>['t']): string {
  if (error.code.startsWith('RECOVERY_')) {
    return t(`operations.recovery.reason.${error.code}` as never);
  }
  const key = `changes.writeErrors.${error.code}`;
  const translated = t(key as never);
  return translated === key ? t('changes.writeErrors.default') : translated;
}

function issueKindKey(kind: RecoveryIssueKindDto): string {
  return `operations.recovery.issueKind.${kind}`;
}

interface ManualRecoveryNotice {
  recoveryId: string;
  status: 'resolved' | 'stillBlocked' | 'uncertain';
  reasonCode: string | null;
}

export function WriteActionsPanel({
  repositoryPath,
  files,
  selectedPaths,
  onToggleSelection,
  onRefresh,
}: WriteActionsPanelProps) {
  const { t } = useI18n();
  const [repositoryState, setRepositoryState] =
    useState<RepositoryStateResponse | null>(null);
  const [operationId, setOperationId] = useState<OperationIdDto | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<AppError | null>(null);
  const [message, setMessage] = useState('');
  const [commitConfirmed, setCommitConfirmed] = useState(false);
  const [manualRecoveryPending, setManualRecoveryPending] = useState<string | null>(
    null,
  );
  const [manualRecoveryNotice, setManualRecoveryNotice] =
    useState<ManualRecoveryNotice | null>(null);
  const [manualRecoveryError, setManualRecoveryError] = useState<AppError | null>(
    null,
  );
  const handledOperationRef = useRef<OperationIdDto | null>(null);
  const operation = useGitOperation(operationId);

  const stagedPaths = useMemo(
    () => files.filter(isStagedForCommit).map((file) => file.path),
    [files],
  );
  const selectedStagePaths = useMemo(
    () =>
      files
        .filter(
          (file) => selectedPaths.has(file.path) && isStageableFile(file),
        )
        .map((file) => file.path),
    [files, selectedPaths],
  );
  const selectedUnstagePaths = useMemo(() => {
    const paths = new Set<string>();
    for (const file of files) {
      if (!selectedPaths.has(file.path) || !isUnstageableFile(file)) {
        continue;
      }
      for (const path of expandedUnstagePaths(file)) {
        paths.add(path);
      }
    }
    return [...paths];
  }, [files, selectedPaths]);
  const messageBytes = useMemo(() => encoder.encode(message).length, [message]);
  const messageValid =
    message.trim().length > 0 &&
    messageBytes <= MAX_COMMIT_MESSAGE_BYTES &&
    !message.includes('\0');
  const writeAllowed = repositoryState?.writeAllowed ?? true;
  const operationState = operation.operation?.state ?? null;
  const operationActive =
    operationState === 'running' || operationState === 'cancelling';
  const writeResult = operation.operation?.writeResult ?? null;

  useEffect(() => {
    if (!repositoryPath) {
      return;
    }
    let active = true;
    void getRepositoryState(repositoryPath)
      .then((state) => {
        if (active) {
          setRepositoryState(state);
        }
      })
      .catch(() => {
        if (active) {
          setRepositoryState(null);
        }
      });
    return () => {
      active = false;
    };
  }, [repositoryPath]);

  useEffect(() => {
    const current = operation.operation;
    if (
      !repositoryPath ||
      !operationId ||
      !current ||
      current.operationId !== operationId ||
      !isTerminalOperationStatus(current.state) ||
      handledOperationRef.current === current.operationId
    ) {
      return;
    }
    handledOperationRef.current = current.operationId;
    onRefresh();
    let active = true;
    void getRepositoryState(repositoryPath)
      .then((state) => {
        if (active) {
          setRepositoryState(state);
        }
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, [onRefresh, operation.operation, operationId, repositoryPath]);

  const runOperation = useCallback(
    async (kind: 'stage' | 'unstage' | 'commit') => {      if (!repositoryPath || busy || operationActive) {
        return;
      }
      setError(null);
      setBusy(true);
      try {
        const paths =
          kind === 'stage'
            ? selectedStagePaths
            : kind === 'unstage'
              ? selectedUnstagePaths
              : [];
        const preflight = await preflightWrite({
          repositoryPath,
          operation: kind,
          paths,
          message: kind === 'commit' ? message : null,
        });
        if (preflight.admissionState !== 'open') {
          setError(
            createAppError(
              'Conflict',
              preflight.admissionState === 'uncertainAdmission'
                ? 'REPOSITORY_ADMISSION_UNCERTAIN'
                : 'REPOSITORY_RECOVERY_BLOCKED',
              'Repository writes are currently blocked.',
            ),
          );
          setRepositoryState((previous) =>
            previous
              ? {
                  ...previous,
                  admissionState: preflight.admissionState,
                  recoveryRequired: true,
                  writeAllowed: false,
                }
              : previous,
          );
          return;
        }
        const started =
          kind === 'stage'
            ? await startGitStage(
                repositoryPath,
                preflight.snapshotHash,
                preflight.paths,
              )
            : kind === 'unstage'
              ? await startGitUnstage(
                  repositoryPath,
                  preflight.snapshotHash,
                  preflight.paths,
                )
              : await startGitCommit(
                  repositoryPath,
                  preflight.snapshotHash,
                  message,
                );
        handledOperationRef.current = null;
        setOperationId(started.operationId);
        if (kind === 'commit') {
          setMessage('');
          setCommitConfirmed(false);
        }
      } catch (caught: unknown) {
        setError(normalizeAppError(caught));
      } finally {
        setBusy(false);
      }
    },
    [
      busy,
      message,
      operationActive,
      repositoryPath,
      selectedStagePaths,
      selectedUnstagePaths,
    ],
  );

  const handleManualRecovery = useCallback(
    async (recoveryId: string) => {
      if (!repositoryPath || manualRecoveryPending) {
        return;
      }
      setManualRecoveryPending(recoveryId);
      setManualRecoveryError(null);
      setManualRecoveryNotice(null);
      try {
        const response = await resolveManualRecovery(
          repositoryPath,
          recoveryId,
        );
        const refreshed = await getRepositoryState(repositoryPath);
        setRepositoryState(refreshed);
        setManualRecoveryNotice({
          recoveryId: response.recoveryId,
          status: response.status,
          reasonCode: response.reasonCode,
        });
        if (response.status === 'resolved') {
          onRefresh();
        }
      } catch (caught: unknown) {
        setManualRecoveryError(normalizeAppError(caught));
      } finally {
        setManualRecoveryPending(null);
      }
    },
    [manualRecoveryPending, onRefresh, repositoryPath],
  );

  if (!repositoryPath) {
    return null;
  }

  return (
    <section className={styles.writePanel} aria-label={t('changes.write.title')}>
      <div className={styles.writeHeader}>
        <h2 className={styles.writeTitle}>{t('changes.write.title')}</h2>
        <span className={styles.writeHint}>
          {t('changes.write.selectedCount', {
            count: String(selectedPaths.size),
          })}
        </span>
      </div>

      {repositoryState &&
      (!repositoryState.writeAllowed ||
        repositoryState.recoveryIssues.length > 0) ? (
        <div className={styles.writeBlocked} role="alert">
          <div>{t(admissionMessageKey(repositoryState.admissionState))}</div>
          {repositoryState.recoveryIssues.length > 0 ? (
            <ul className={styles.recoveryIssues}>
              {repositoryState.recoveryIssues.map((issue) => (
                <li key={issue.recoveryId} className={styles.recoveryIssue}>
                  <span>
                    {t(issueKindKey(issue.kind) as never)}:{' '}
                    {t(
                      `operations.recovery.reason.${issue.reasonCode}` as never,
                    )}
                  </span>
                  {issue.eligibleForManualResolution ? (
                    <button
                      type="button"
                      className="button button--secondary"
                      disabled={manualRecoveryPending !== null}
                      onClick={() => {
                        void handleManualRecovery(issue.recoveryId);
                      }}
                    >
                      {manualRecoveryPending === issue.recoveryId
                        ? t('operations.recovery.action.inspecting')
                        : t('operations.recovery.action.resolveFor', {
                            kind: t(issueKindKey(issue.kind) as never),
                          })}
                    </button>
                  ) : null}
                </li>
              ))}
            </ul>
          ) : null}
        </div>
      ) : null}
      {manualRecoveryNotice ? (
        <div className={styles.recoveryNotice} role="status">
          <div>
            {t(
              `operations.recovery.status.${manualRecoveryNotice.status}` as never,
            )}
          </div>
          {manualRecoveryNotice.reasonCode ? (
            <div>
              {t(
                `operations.recovery.reason.${manualRecoveryNotice.reasonCode}` as never,
              )}
            </div>
          ) : null}
        </div>
      ) : null}
      {manualRecoveryError ? (
        <div className={styles.writeError} role="alert">
          {errorMessage(manualRecoveryError, t)}
        </div>
      ) : null}

      <div className={styles.writeActions}>
        <button
          type="button"
          className="button button--secondary"
          disabled={
            busy ||
            operationActive ||
            !writeAllowed ||
            selectedStagePaths.length === 0
          }
          onClick={() => {
            void runOperation('stage');
          }}
        >
          {t('changes.write.stageSelected')}
        </button>
        <button
          type="button"
          className="button button--secondary"
          disabled={
            busy ||
            operationActive ||
            !writeAllowed ||
            selectedUnstagePaths.length === 0
          }
          onClick={() => {
            void runOperation('unstage');
          }}
        >
          {t('changes.write.unstageSelected')}
        </button>
        {operationActive ? (
          <button
            type="button"
            className="button button--secondary"
            onClick={() => {
              void operation.cancel();
            }}
            disabled={operation.isCancelling}
          >
            {operation.isCancelling
              ? t('changes.operationCancelling')
              : t('changes.operationCancel')}
          </button>
        ) : null}
      </div>

      <div className={styles.commitForm}>
        <label className={styles.commitLabel} htmlFor="commit-message-input">
          {t('changes.write.commitMessage')}
        </label>
        <textarea
          id="commit-message-input"
          className={styles.commitInput}
          value={message}
          onChange={(event) => {
            setMessage(event.target.value);
            setCommitConfirmed(false);
          }}
          rows={3}
          spellCheck={false}
          placeholder={t('changes.write.commitPlaceholder')}
        />
        <div className={styles.commitMeta}>
          <span>
            {t('changes.write.messageBytes', {
              count: String(messageBytes),
            })}
          </span>
          <label className={styles.commitConfirm}>
            <input
              type="checkbox"
              checked={commitConfirmed}
              disabled={!messageValid || stagedPaths.length === 0}
              onChange={(event) => setCommitConfirmed(event.target.checked)}
            />
            {t('changes.write.commitConfirm')}
          </label>
        </div>
        <button
          type="button"
          className="button"
          disabled={
            busy ||
            operationActive ||
            !writeAllowed ||
            stagedPaths.length === 0 ||
            !messageValid ||
            !commitConfirmed
          }
          onClick={() => {
            void runOperation('commit');
          }}
        >
          {t('changes.write.commitStaged', {
            count: String(stagedPaths.length),
          })}
        </button>
      </div>

      {error ? (
        <div className={styles.writeError} role="alert">
          {errorMessage(error, t)}
        </div>
      ) : null}

      {operationState ? (
        <div className={styles.writeStatus} role="status">
          {t('changes.write.operationState', { state: operationState })}
          {operation.error ? ` ${errorMessage(operation.error, t)}` : ''}
        </div>
      ) : null}

      {writeResult ? (
        <div
          className={
            writeResult.outcome === 'succeeded' ||
            writeResult.outcome === 'partiallySucceeded'
              ? styles.writeResult
              : styles.writeError
          }
          role="status"
        >
          <div>
            {t('changes.write.result', {
              outcome: writeResult.outcome,
              changed: String(writeResult.changedPaths.length),
              unchanged: String(writeResult.unchangedPaths.length),
            })}
          </div>
          {writeResult.commitOid ? (
            <code className={styles.commitOid}>{writeResult.commitOid}</code>
          ) : null}
          {writeResult.recoveryRequired ? (
            <div>{t('changes.write.recoveryRequired')}</div>
          ) : null}
        </div>
      ) : null}

      <div className={styles.writeSelectionSummary}>
        {files.length > 0
          ? t('changes.write.selectionHint', {
              staged: String(stagedPaths.length),
            })
          : null}
      </div>
      <div className={styles.writeSelectionList}>
        {selectedPaths.size === 0
          ? t('changes.write.noSelection')
          : files
              .filter((file) => selectedPaths.has(file.path))
              .map((file) => (
                <button
                  key={file.path}
                  type="button"
                  className={styles.writeSelectionChip}
                  onClick={() => onToggleSelection(file.path)}
                  title={t('changes.write.removeSelection', { path: file.path })}
                >
                  {file.path} ×
                </button>
              ))}
      </div>
    </section>
  );
}
