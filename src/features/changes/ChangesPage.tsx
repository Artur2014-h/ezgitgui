import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';

import { LoadingState } from '../../components/LoadingState';
import { useGitOperation } from '../../hooks/useGitOperation';
import { queryKeys } from '../../hooks/queryKeys';
import { useRepositoryStatus } from '../../hooks/useRepositoryStatus';
import { useI18n } from '../../i18n';
import { startGitFileDiff } from '../../services/ipc/changesService';
import {
  cancelOperationSilently,
  shouldRequestCancellation,
} from '../../services/ipc/operationCancellation';
import { useAppStore } from '../../stores/appStore';
import type {
  AppError,
  ChangedFileDto,
  DiffScopeDto,
  GitFileDiffDto,
  OperationIdDto,
  OperationStatusDto,
} from '../../types/ipc';
import { normalizeAppError } from '../../types/ipc';
import { ChangesEmptyState } from './ChangesEmptyState';
import { ChangesErrorState } from './ChangesErrorState';
import { ChangesFileList } from './ChangesFileList';
import { ChangesToolbar } from './ChangesToolbar';
import { DiffHeader } from './DiffHeader';
import { DiffViewer } from './DiffViewer';
import { availableScopes, defaultScope, isOperationActive } from './changesModel';
import type { DiffViewMode } from './diffModel';
import styles from './Changes.module.css';

// `useGitOperation` reads operation state from IPC and events. TanStack Query
// is used as the server-state cache populated exclusively from successful
// operation results.
const manualDiffQuery = () =>
  Promise.reject(new Error('Diff cache is populated by operations.'));

interface DiffRequest {
  repositoryPath: string;
  path: string;
  oldPath: string | null;
  scope: DiffScopeDto;
  operationId: OperationIdDto;
}

export function ChangesPage() {
  const { t } = useI18n();
  const queryClient = useQueryClient();
  const repositoryPath = useAppStore((state) => state.activeRepositoryPath);
  const {
    files,
    hasData,
    error: statusError,
    loading: statusLoading,
    operationState: statusOperationState,
    operationPresent: statusOperationPresent,
    cancelling: statusOperationCancelling,
    cancel: cancelStatusOperation,
    refresh: refreshStatus,
  } = useRepositoryStatus(repositoryPath);
  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  const [selectedScope, setSelectedScope] = useState<DiffScopeDto | null>(
    null,
  );
  const [diffRequest, setDiffRequest] = useState<DiffRequest | null>(null);
  const [diffRetryNonce, setDiffRetryNonce] = useState(0);
  const [diffStartError, setDiffStartError] = useState<AppError | null>(null);
  const [diffMode, setDiffMode] = useState<DiffViewMode>('unified');
  const diffSeqRef = useRef(0);
  const diffOperationStatesRef = useRef<
    Map<OperationIdDto, OperationStatusDto>
  >(new Map());
  const selectedFile = useMemo(
    () => files.find((file) => file.path === selectedPath) ?? null,
    [files, selectedPath],
  );
  const scopes = useMemo(
    () => (selectedFile ? availableScopes(selectedFile) : []),
    [selectedFile],
  );
  const effectiveScope = useMemo<DiffScopeDto | null>(() => {
    if (!selectedFile) {
      return null;
    }
    if (selectedScope && scopes.includes(selectedScope)) {
      return selectedScope;
    }
    return defaultScope(selectedFile);
  }, [scopes, selectedFile, selectedScope]);

  const diffKey =
    repositoryPath && selectedFile && effectiveScope
      ? queryKeys.changesDiff(
          repositoryPath,
          selectedFile.path,
          selectedFile.originalPath,
          effectiveScope,
        )
      : null;
  const diffQuery = useQuery<GitFileDiffDto>({
    queryKey: diffKey ?? ['git', 'changes', 'diff', '__none__'],
    queryFn: manualDiffQuery,
    enabled: false,
    staleTime: Infinity,
    gcTime: 5 * 60 * 1000,
  });

  const selectedFilePath = selectedFile?.path ?? null;
  const selectedOldPath = selectedFile?.originalPath ?? null;

  useEffect(() => {
    if (!repositoryPath || !selectedFilePath || !effectiveScope) {
      return;
    }
    const operationStates = diffOperationStatesRef.current;
    const sequence = ++diffSeqRef.current;
    let active = true;
    let operationId: OperationIdDto | null = null;

    const start = async () => {
      if (!active || sequence !== diffSeqRef.current) {
        return;
      }
      try {
        const started = await startGitFileDiff({
          repositoryPath,
          path: selectedFilePath,
          oldPath: selectedOldPath,
          scope: effectiveScope,
        });
        if (!active || sequence !== diffSeqRef.current) {
          void cancelOperationSilently(started.operationId);
          return;
        }
        operationId = started.operationId;
        setDiffRequest({
          repositoryPath,
          path: selectedFilePath,
          oldPath: selectedOldPath,
          scope: effectiveScope,
          operationId,
        });
        setDiffStartError(null);
      } catch (error: unknown) {
        if (!active || sequence !== diffSeqRef.current) {
          return;
        }
        setDiffStartError(normalizeAppError(error));
      }
    };

    // Defer the start by one microtask so an immediate StrictMode or
    // replacement cleanup does not send a throw-away IPC request.
    void Promise.resolve().then(() => {
      if (active && sequence === diffSeqRef.current) {
        void start();
      }
    });

    return () => {
      active = false;
      diffSeqRef.current += 1;
      if (operationId) {
        const state = operationStates.get(operationId);
        operationStates.delete(operationId);
        if (shouldRequestCancellation(state)) {
          void cancelOperationSilently(operationId);
        }
      }
    };
  }, [
    repositoryPath,
    selectedFilePath,
    selectedOldPath,
    effectiveScope,
    diffRetryNonce,
  ]);

  const diffOperation = useGitOperation(diffRequest?.operationId ?? null);
  const diffRequestMatches = Boolean(
    diffRequest &&
      repositoryPath &&
      selectedFile &&
      effectiveScope &&
      diffRequest.repositoryPath === repositoryPath &&
      diffRequest.path === selectedFile.path &&
      diffRequest.oldPath === (selectedFile.originalPath ?? null) &&
      diffRequest.scope === effectiveScope,
  );
  useLayoutEffect(() => {
    const operation = diffOperation.operation;
    if (operation) {
      diffOperationStatesRef.current.set(
        operation.operationId,
        operation.state,
      );
    }
  }, [diffOperation.operation]);
  const currentDiffOperation = diffRequestMatches
    ? diffOperation.operation
    : null;
  const diffOperationState =
    diffRequestMatches && currentDiffOperation
      ? currentDiffOperation.state
      : null;
  const diffErrorMessage =
    diffRequestMatches && diffOperation.error
      ? diffOperation.error
      : null;
  const diffError =
    selectedFile && effectiveScope
      ? diffStartError ?? diffErrorMessage
      : null;
  const diffRequestActive =
    diffRequestMatches && diffOperation.operation !== null;
  const diffLoading = Boolean(
    selectedFile &&
      effectiveScope &&
      !diffError &&
      (!diffRequestMatches ||
        diffOperation.isLoading ||
        (isOperationActive(diffOperationState) && diffRequestActive)),
  );
  const validDiffResult = useMemo<GitFileDiffDto | null>(() => {
    if (
      !diffRequestMatches ||
      currentDiffOperation?.state !== 'succeeded'
    ) {
      return null;
    }
    return currentDiffOperation.fileDiff ?? null;
  }, [currentDiffOperation, diffRequestMatches]);

  useEffect(() => {
    if (!validDiffResult || !diffRequest) {
      return;
    }
    queryClient.setQueryData(
      queryKeys.changesDiff(
        diffRequest.repositoryPath,
        diffRequest.path,
        diffRequest.oldPath,
        diffRequest.scope,
      ),
      validDiffResult,
    );
  }, [diffRequest, queryClient, validDiffResult]);

  const currentDiff =
    validDiffResult ?? (diffKey ? diffQuery.data ?? null : null);
  const diffDeleted = Boolean(
    selectedFile &&
      effectiveScope &&
      ((effectiveScope === 'staged' &&
        selectedFile.indexStatus === 'deleted') ||
        (effectiveScope === 'unstaged' &&
          selectedFile.worktreeStatus === 'deleted')),
  );

  const handleRefresh = useCallback(() => {
    if (!repositoryPath) {
      return;
    }
    setDiffStartError(null);
    setDiffRequest(null);
    setDiffRetryNonce((value) => value + 1);
    refreshStatus();
  }, [refreshStatus, repositoryPath]);

  const handleSelectFile = useCallback((file: ChangedFileDto) => {
    setSelectedPath(file.path);
    setSelectedScope(defaultScope(file));
    setDiffRequest(null);
    setDiffStartError(null);
    setDiffRetryNonce((value) => value + 1);
  }, []);

  const handleScopeChange = useCallback((scope: DiffScopeDto) => {
    setSelectedScope(scope);
    setDiffRequest(null);
    setDiffStartError(null);
    setDiffRetryNonce((value) => value + 1);
  }, []);

  const handleRetryDiff = useCallback(() => {
    setDiffStartError(null);
    setDiffRequest(null);
    setDiffRetryNonce((value) => value + 1);
  }, []);

  const statusOperationLabel = t(
    files.length > 0
      ? 'changes.operationRefreshingStatus'
      : 'changes.operationLoadingStatus',
  );
  const statusIndicatorActive =
    repositoryPath.length > 0 &&
    statusLoading &&
    !statusError;
  const diffIndicatorActive = Boolean(
    selectedFile && effectiveScope && diffLoading && !diffError,
  );

  const statusOperationProps = {
    active: statusIndicatorActive,
    label: statusOperationLabel,
    state: statusOperationState,
    cancelling: statusOperationCancelling,
    onCancel: statusOperationPresent
      ? () => {
          void cancelStatusOperation();
        }
      : undefined,
  };
  const diffOperationProps = {
    active: diffIndicatorActive,
    label: t('changes.operationLoadingDiff'),
    state: diffOperationState,
    cancelling: diffRequestMatches && diffOperation.isCancelling,
    onCancel:
      diffRequestMatches && diffOperation.operation
        ? () => {
            void diffOperation.cancel();
          }
        : undefined,
  };

  const renderContent = () => {
    if (repositoryPath.length === 0) {
      return (
        <ChangesEmptyState
          title={t('changes.noRepositoryTitle')}
          description={t('changes.noRepositoryDescription')}
        />
      );
    }
    if (statusError) {
      return (
        <ChangesErrorState
          error={statusError}
          titleKey="changes.errorTitle"
          onRetry={handleRefresh}
        />
      );
    }
    if (statusLoading && !hasData) {
      return <LoadingState label={t('changes.loadingStatus')} />;
    }
    if (hasData && files.length === 0) {
      return (
        <ChangesEmptyState
          title={t('changes.emptyTitle')}
          description={t('changes.emptyDescription')}
        />
      );
    }
    if (files.length === 0) {
      return <LoadingState label={t('changes.loadingStatus')} />;
    }

    return (
      <div className={styles.workspace}>
        <ChangesFileList
          files={files}
          selectedPath={selectedFile?.path ?? null}
          onSelect={handleSelectFile}
        />
        <section
          className={styles.diffPanel}
          aria-label={
            selectedFile
              ? t('changes.diff.label', { path: selectedFile.path })
              : t('changes.diff.panelLabel')
          }
        >
          {selectedFile && effectiveScope ? (
            <>
              <DiffHeader
                path={selectedFile.path}
                oldPath={selectedFile.originalPath}
                diff={currentDiff}
                availableScopes={scopes}
                scope={effectiveScope}
                onScopeChange={handleScopeChange}
                isDeleted={diffDeleted}
              />
              <div className={styles.diffBody}>
                {diffError ? (
                  <ChangesErrorState
                    error={diffError}
                    titleKey="changes.diffErrorTitle"
                    onRetry={handleRetryDiff}
                  />
                ) : currentDiff ? (
                  <DiffViewer diff={currentDiff} mode={diffMode} />
                ) : diffLoading ? (
                  <LoadingState label={t('changes.diff.loading')} />
                ) : (
                  <ChangesEmptyState
                    compact
                    title={t('changes.selectFileTitle')}
                    description={t('changes.selectFileDescription')}
                  />
                )}
              </div>
            </>
          ) : (
            <div className={styles.diffBodyCentered}>
              <ChangesEmptyState
                compact
                title={t('changes.selectFileTitle')}
                description={t('changes.selectFileDescription')}
              />
            </div>
          )}
        </section>
      </div>
    );
  };

  return (
    <div className={styles.changesPage}>
      <ChangesToolbar
        repositoryPath={repositoryPath}
        onRefresh={handleRefresh}
        diffMode={diffMode}
        onDiffModeChange={setDiffMode}
        statusOperation={statusOperationProps}
        diffOperation={diffOperationProps}
      />
      <div className={styles.contentArea}>{renderContent()}</div>
    </div>
  );
}
