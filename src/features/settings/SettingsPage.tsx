import { ErrorState } from '../../components/ErrorState';
import { LoadingState } from '../../components/LoadingState';
import { useSettings, useUpdateSettings } from '../../hooks/useSettings';
import { useI18n } from '../../i18n';
import { useAppStore } from '../../stores/appStore';
import type { SettingsDto } from '../../types/ipc';
import { SettingsForm } from './SettingsForm';
import { useSettingsForm } from './useSettingsForm';

const DEFAULT_SETTINGS: SettingsDto = {
  locale: 'en',
  theme: 'system',
  mode: 'simple',
};

export function SettingsPage() {
  const { t } = useI18n();
  const settingsQuery = useSettings();
  const updateMutation = useUpdateSettings();
  const notify = useAppStore((state) => state.notify);
  const confirmed = settingsQuery.data?.settings ?? DEFAULT_SETTINGS;

  const form = useSettingsForm({
    confirmed,
    onSave: async (draft) => {
      try {
        const response = await updateMutation.mutateAsync(draft);
        notify('success', 'notifications.saved');
        return response.settings;
      } catch (error: unknown) {
        notify('error', 'notifications.saveFailed');
        throw error;
      }
    },
  });

  if (settingsQuery.isPending) {
    return <LoadingState label={t('states.loading')} />;
  }

  if (settingsQuery.isError) {
    return (
      <ErrorState
        title={t('settings.loadFailed')}
        description={settingsQuery.error.message}
        code={settingsQuery.error.code}
        onRetry={() => {
          void settingsQuery.refetch();
        }}
      />
    );
  }

  return (
    <section className="settings-page">
      <header className="page-header">
        <h1>{t('settings.title')}</h1>
        <p>{t('settings.description')}</p>
      </header>
      <div className="panel">
        <SettingsForm
          draft={form.draft}
          validationErrors={form.validationErrors}
          isDirty={form.isDirty}
          isSaving={form.isSaving}
          submitError={form.submitError}
          saveSuccess={form.saveSuccess}
          onChange={form.setField}
          onSubmit={form.submit}
          onReset={form.reset}
        />
      </div>
    </section>
  );
}
