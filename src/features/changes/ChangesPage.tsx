import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';

import { LoadingState } from '../../components/LoadingState';
import { useGitOperation } from '../../hooks/useGitOperation';
import { queryKeys } from '../../hooks/queryKeys';
import { useI18n } from '../../i18n';
import {
  startGitFileDiff,
  startGitStatus,
} from '../../services/ipc/changesService';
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
  GitStatusDto,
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
import {
  availableScopes,
  defaultScope,
  isOperationActive,
} from './changesModel';
import type { DiffViewMode } from './diffModel';
import styles from './Changes.module.css';

// `useGitOperation` reads operation state from IPC and events. These query
// functions are never enabled; TanStack Query is used as the server-state
// cache populated exclusively from successful operation results.
const manualStatusQuery = () =>
  Promise.reject(new Error('Status cache is populated by operations.'));
const manualDiffQuery = () =>
  Promise.reject(new Error('Diff cache is populated by operations.'));

interface StatusRequest {
  repositoryPath: string;
  operationId: OperationIdDto;
}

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
  const repositoryPath = useAppStore((state) => state.changesRepositoryPath);
  const setChangesRepositoryPath = useAppStore(
    (state) => state.setChangesRepositoryPath,
  );

  const [repositoryDraft, setRepositoryDraft] = useState(repositoryPath);
  const [statusRequest, setStatusRequest] = useState<StatusRequest | null>(
    null,
  );
  const [statusRefreshNonce, setStatusRefreshNonce] = useState(0);
  const [statusStarting, setStatusStarting] = useState(false);
  const [statusStartError, setStatusStartError] = useState<AppError | null>(
    null,
  );
  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  const [selectedScope, setSelectedScope] = useState<DiffScopeDto | null>(
    null,
  );
  const [diffRequest, setDiffRequest] = useState<DiffRequest | null>(null);
  const [diffRetryNonce, setDiffRetryNonce] = useState(0);
  const [diffStartError, setDiffStartError] = useState<AppError | null>(null);
  const [diffMode, setDiffMode] = useState<DiffViewMode>('unified');

  const statusSeqRef = useRef(0);
  const diffSeqRef = useRef(0);
  // Operation state is tracked by operationId, independent of whether the
  // current request still matches. Layout-effect updates run before passive
  // cleanup, so a request replacement must not erase the state of the
  // operation whose cleanup is about to run.
  const statusOperationStatesRef = useRef<
    Map<OperationIdDto, OperationStatusDto>
  >(new Map());
  const diffOperationStatesRef = useRef<
    Map<OperationIdDto, OperationStatusDto>
  >(new Map());

  const statusQuery = useQuery<GitStatusDto>({
    queryKey: queryKeys.changesStatus(repositoryPath),
    queryFn: manualStatusQuery,
    enabled: false,
    staleTime: Infinity,
    gcTime: 5 * 60 * 1000,
  });
  const files = useMemo(
    () => (repositoryPath ? statusQuery.data?.files ?? [] : []),
    [repositoryPath, statusQuery.data],
  );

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
      statusOperation.operation?.operationId !==
        statusRequest.operationId ||
      statusOperation.operation.state !== 'succeeded'
    ) {
      return null;
    }
    return statusOperation.operation.status ?? null;
  }, [statusOperation.operation, statusRequest, statusRequestMatches]);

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

  const statusOperationError = statusRequestMatches
    ? statusOperation.error
    : null;
  const statusError = statusStartError ?? statusOperationError ?? null;
  const statusOperationIsActive = isOperationActive(statusOperationState);
  const statusLoading =
    repositoryPath.length > 0 &&
    !statusError &&
    (statusStarting ||
      !statusRequestMatches ||
      statusOperation.isLoading ||
      statusOperationIsActive);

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
        setStatusStartError(null);
      } catch (error: unknown) {
        if (!active || sequence !== statusSeqRef.current) {
          return;
        }
        setStatusStartError(normalizeAppError(error));
      } finally {
        if (active && sequence === statusSeqRef.current) {
          setStatusStarting(false);
        }
      }
    };

    // Defer the start by one microtask so React StrictMode's throw-away
    // mount effect is cancelled before any IPC request is sent.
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
    setStatusRequest(null);
    setStatusStarting(true);
    setStatusStartError(null);
    setDiffStartError(null);
    setDiffRequest(null);
    setDiffRetryNonce((value) => value + 1);
    setStatusRefreshNonce((value) => value + 1);
  }, [repositoryPath]);

  const handleLoadRepository = useCallback(() => {
    const nextPath = repositoryDraft.trim();
    if (!nextPath) {
      return;
    }
    if (nextPath === repositoryPath) {
      handleRefresh();
      return;
    }
    queryClient.removeQueries({ queryKey: queryKeys.changes });
    setSelectedPath(null);
    setSelectedScope(null);
    setDiffRequest(null);
    setDiffStartError(null);
    setStatusRequest(null);
    setStatusStartError(null);
    setStatusStarting(true);
    setChangesRepositoryPath(nextPath);
  }, [
    handleRefresh,
    queryClient,
    repositoryDraft,
    repositoryPath,
    setChangesRepositoryPath,
  ]);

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
    statusQuery.data && statusRequestMatches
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
    cancelling:
      statusRequestMatches && statusOperation.isCancelling,
    onCancel:
      statusRequestMatches && statusOperation.operation
        ? () => {
            void statusOperation.cancel();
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
    if (statusLoading && !statusQuery.data) {
      return <LoadingState label={t('changes.loadingStatus')} />;
    }
    if (statusQuery.data && files.length === 0) {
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
        repositoryDraft={repositoryDraft}
        onRepositoryDraftChange={setRepositoryDraft}
        onLoadRepository={handleLoadRepository}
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
