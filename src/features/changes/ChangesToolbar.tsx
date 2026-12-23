import { useI18n } from '../../i18n';
import type { OperationStatusDto } from '../../types/ipc';
import type { DiffViewMode } from './diffModel';
import { OperationIndicator } from './OperationIndicator';
import styles from './Changes.module.css';

export interface ToolbarOperationState {
  active: boolean;
  label: string;
  state: OperationStatusDto | null;
  cancelling: boolean;
  onCancel?: () => void;
}

export interface ChangesToolbarProps {
  repositoryPath: string;
  repositoryDraft: string;
  onRepositoryDraftChange: (value: string) => void;
  onLoadRepository: () => void;
  onRefresh: () => void;
  diffMode: DiffViewMode;
  onDiffModeChange: (mode: DiffViewMode) => void;
  statusOperation: ToolbarOperationState;
  diffOperation: ToolbarOperationState;
}

export function ChangesToolbar({
  repositoryPath,
  repositoryDraft,
  onRepositoryDraftChange,
  onLoadRepository,
  onRefresh,
  diffMode,
  onDiffModeChange,
  statusOperation,
  diffOperation,
}: ChangesToolbarProps) {
  const { t } = useI18n();

  return (
    <header className={styles.toolbar} aria-labelledby="changes-title">
      <div className={styles.toolbarMain}>
        <div className={styles.headingBlock}>
          <h1 id="changes-title" className={styles.pageTitle}>
            {t('changes.title')}
          </h1>
          <p className={styles.pageDescription}>{t('changes.description')}</p>
        </div>

        <div className={styles.toolbarControls}>
          <form
            className={styles.repositoryForm}
            onSubmit={(event) => {
              event.preventDefault();
              onLoadRepository();
            }}
          >
            <label
              htmlFor="changes-repository-input"
              className={styles.repositoryLabel}
            >
              {t('changes.repositoryLabel')}
            </label>
            <div className={styles.repositoryRow}>
              <input
                id="changes-repository-input"
                className={styles.repositoryInput}
                type="text"
                value={repositoryDraft}
                placeholder={t('changes.repositoryPlaceholder')}
                onChange={(event) =>
                  onRepositoryDraftChange(event.target.value)
                }
                spellCheck={false}
                autoComplete="off"
              />
              <button
                type="submit"
                className="button button--secondary"
                disabled={repositoryDraft.trim().length === 0}
              >
                {t('changes.repositoryLoad')}
              </button>
            </div>
          </form>

          <button
            type="button"
            className="button button--secondary"
            onClick={onRefresh}
            disabled={repositoryPath.length === 0}
          >
            {t('changes.refresh')}
          </button>

          <div
            className={styles.modeToggle}
            role="group"
            aria-label={t('changes.modeLabel')}
          >
            <button
              type="button"
              className={`${styles.modeButton} ${
                diffMode === 'unified' ? styles.modeButtonActive : ''
              }`}
              aria-pressed={diffMode === 'unified'}
              onClick={() => onDiffModeChange('unified')}
            >
              {t('changes.modeUnified')}
            </button>
            <button
              type="button"
              className={`${styles.modeButton} ${
                diffMode === 'side-by-side' ? styles.modeButtonActive : ''
              }`}
              aria-pressed={diffMode === 'side-by-side'}
              onClick={() => onDiffModeChange('side-by-side')}
            >
              {t('changes.modeSideBySide')}
            </button>
          </div>
        </div>
      </div>

      <div className={styles.operationRow}>
        <OperationIndicator
          label={statusOperation.label}
          state={statusOperation.state}
          active={statusOperation.active}
          cancelling={statusOperation.cancelling}
          onCancel={statusOperation.onCancel}
        />
        <OperationIndicator
          label={diffOperation.label}
          state={diffOperation.state}
          active={diffOperation.active}
          cancelling={diffOperation.cancelling}
          onCancel={diffOperation.onCancel}
        />
      </div>
    </header>
  );
}
