import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { LoadingState } from '../../components/LoadingState';
import { useRepositoryStatus } from '../../hooks/useRepositoryStatus';
import { useI18n } from '../../i18n';
import { useAppStore } from '../../stores/appStore';
import { ChangesEmptyState } from '../changes/ChangesEmptyState';
import { ChangesErrorState } from '../changes/ChangesErrorState';
import { ChangesFileList } from '../changes/ChangesFileList';
import { OperationIndicator } from '../changes/OperationIndicator';
import { WriteActionsPanel } from './WriteActionsPanel';
import {
  isSelectableForWrite,
} from './operationsModel';
import styles from '../changes/Changes.module.css';

export function OperationsPage() {
  const { t } = useI18n();
  const repositoryPath = useAppStore((state) => state.activeRepositoryPath);
  const {
    files,
    error,
    loading,
    operationState,
    operationPresent,
    cancelling,
    cancel,
    refresh,
  } = useRepositoryStatus(repositoryPath);
  const [selection, setSelection] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const selectAllRef = useRef<HTMLInputElement | null>(null);

  const selectablePaths = useMemo(
    () =>
      files
        .filter(isSelectableForWrite)
        .map((file) => file.path),
    [files],
  );
  const selectablePathSet = useMemo(
    () => new Set(selectablePaths),
    [selectablePaths],
  );
  const disabledPaths = useMemo(
    () =>
      new Set(
        files
          .filter((file) => !isSelectableForWrite(file))
          .map((file) => file.path),
      ),
    [files],
  );

  const visibleSelection = useMemo<ReadonlySet<string>>(() => {
    if (!repositoryPath || selection.size === 0) {
      return new Set();
    }
    const next = new Set<string>();
    for (const path of selection) {
      if (selectablePathSet.has(path)) {
        next.add(path);
      }
    }
    return next;
  }, [repositoryPath, selectablePathSet, selection]);

  const handleToggleSelection = useCallback(
    (path: string) => {
      if (!selectablePathSet.has(path)) {
        return;
      }
      setSelection((previous) => {
        const next = new Set(previous);
        if (next.has(path)) {
          next.delete(path);
        } else {
          next.add(path);
        }
        return next;
      });
    },
    [selectablePathSet],
  );

  const handleSelectionChange = useCallback((paths: string[]) => {
    setSelection(new Set(paths.filter((path) => path.length > 0)));
  }, []);

  const allSelectableSelected =
    selectablePaths.length > 0 &&
    selectablePaths.every((path) => visibleSelection.has(path));
  const someSelectableSelected = selectablePaths.some((path) =>
    visibleSelection.has(path),
  );

  useEffect(() => {
    if (selectAllRef.current) {
      selectAllRef.current.indeterminate =
        someSelectableSelected && !allSelectableSelected;
    }
  }, [allSelectableSelected, someSelectableSelected]);

  if (!repositoryPath) {
    return (
      <section className={styles.changesPage} aria-labelledby="operations-title">
        <ChangesEmptyState
          title={t('operations.noRepositoryTitle')}
          description={t('operations.noRepositoryDescription')}
        />
      </section>
    );
  }

  if (error) {
    return (
      <section className={styles.changesPage} aria-labelledby="operations-title">
        <ChangesErrorState
          error={error}
          titleKey="operations.errorTitle"
          onRetry={refresh}
        />
      </section>
    );
  }

  return (
    <section className={styles.changesPage} aria-labelledby="operations-title">
      <header className={styles.toolbar}>
        <div className={styles.toolbarMain}>
          <div className={styles.headingBlock}>
            <h1 id="operations-title" className={styles.pageTitle}>
              {t('operations.title')}
            </h1>
            <p className={styles.pageDescription}>
              {t('operations.description')}
            </p>
          </div>
          <div className={styles.toolbarControls}>
            <button
              type="button"
              className="button button--secondary"
              onClick={refresh}
            >
              {t('changes.refresh')}
            </button>
          </div>
        </div>
        <div className={styles.operationRow}>
          <OperationIndicator
            label={t('operations.loadingStatus')}
            state={operationState}
            active={loading}
            cancelling={cancelling}
            onCancel={
              operationPresent
                ? () => {
                    void cancel();
                  }
                : undefined
            }
          />
        </div>
      </header>

      {loading && files.length === 0 ? (
        <LoadingState label={t('operations.loadingStatus')} />
      ) : (
        <div className={styles.workspace}>
          <ChangesFileList
            files={files}
            selectedPath={null}
            onSelect={(file) => handleToggleSelection(file.path)}
            checkedPaths={visibleSelection}
            disabledPaths={disabledPaths}
            onToggleCheck={handleToggleSelection}
            headerAction={
              <label className={styles.selectAll}>
                <input
                  ref={selectAllRef}
                  type="checkbox"
                  checked={allSelectableSelected}
                  disabled={selectablePaths.length === 0}
                  onChange={() => {
                    handleSelectionChange(
                      allSelectableSelected ? [] : [...selectablePaths],
                    );
                  }}
                />
                {t('operations.selectAll')}
              </label>
            }
          />
          <div className={styles.operationsPanelArea}>
            <WriteActionsPanel
              repositoryPath={repositoryPath}
              files={files}
              selectedPaths={visibleSelection}
              onToggleSelection={handleToggleSelection}
              onRefresh={refresh}
            />
            {files.length === 0 ? (
              <ChangesEmptyState
                compact
                title={t('operations.emptyTitle')}
                description={t('operations.emptyDescription')}
              />
            ) : null}
          </div>
        </div>
      )}
    </section>
  );
}
