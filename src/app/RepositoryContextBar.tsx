import { useCallback, useState, type FormEvent } from 'react';
import { useQueryClient } from '@tanstack/react-query';

import { useI18n } from '../i18n';
import { queryKeys } from '../hooks/queryKeys';
import { getRepositoryState } from '../services/ipc/changesService';
import { useAppStore } from '../stores/appStore';
import { normalizeAppError, type AppError } from '../types/ipc';
import { localizeChangesError } from '../features/changes/changesModel';
import styles from './AppShell.module.css';

export function RepositoryContextBar() {
  const { t } = useI18n();
  const queryClient = useQueryClient();
  const activeRepositoryPath = useAppStore(
    (state) => state.activeRepositoryPath,
  );
  const setActiveRepositoryPath = useAppStore(
    (state) => state.setActiveRepositoryPath,
  );
  const [draft, setDraft] = useState(activeRepositoryPath);
  const [validating, setValidating] = useState(false);
  const [error, setError] = useState<AppError | null>(null);

  const handleSubmit = useCallback(
    async (event: FormEvent<HTMLFormElement>) => {
      event.preventDefault();
      const candidate = draft.trim();
      if (!candidate || validating) {
        return;
      }
      setValidating(true);
      setError(null);
      try {
        await getRepositoryState(candidate);
        setDraft(candidate);
        if (candidate !== activeRepositoryPath) {
          queryClient.removeQueries({ queryKey: queryKeys.changes });
          queryClient.removeQueries({ queryKey: queryKeys.history });
        }
        setActiveRepositoryPath(candidate);
      } catch (caught: unknown) {
        setError(normalizeAppError(caught));
      } finally {
        setValidating(false);
      }
    },
    [
      activeRepositoryPath,
      draft,
      queryClient,
      setActiveRepositoryPath,
      validating,
    ],
  );

  return (
    <div className={styles.repositoryBar}>
      <form className={styles.repositoryForm} onSubmit={handleSubmit}>
        <label htmlFor="repository-context-input" className={styles.repositoryLabel}>
          {t('repository.label')}
        </label>
        <div className={styles.repositoryRow}>
          <input
            id="repository-context-input"
            className={styles.repositoryInput}
            type="text"
            value={draft}
            placeholder={t('repository.placeholder')}
            onChange={(event) => {
              setDraft(event.target.value);
              if (error) {
                setError(null);
              }
            }}
            spellCheck={false}
            autoComplete="off"
          />
          <button
            type="submit"
            className="button button--secondary"
            disabled={draft.trim().length === 0 || validating}
          >
            {t('repository.open')}
          </button>
        </div>
      </form>
      {activeRepositoryPath ? (
        <span className={styles.repositoryActive} title={activeRepositoryPath}>
          {t('repository.active', { path: activeRepositoryPath })}
        </span>
      ) : (
        <span className={styles.repositoryActive}>
          {t('repository.none')}
        </span>
      )}
      {error ? (
        <span className={styles.repositoryError} role="alert">
          {localizeChangesError(error, t)}
        </span>
      ) : null}
    </div>
  );
}
