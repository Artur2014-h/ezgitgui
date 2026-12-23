import type { FormEvent } from 'react';

import { useI18n } from '../../i18n';
import type { AppError, SettingsDto } from '../../types/ipc';
import { isAppMode, isLocale, isThemePreference } from '../../types/ipc';
import type {
  SettingsFormController,
  SettingsValidationErrors,
} from './useSettingsForm';

interface SettingsFormProps {
  draft: SettingsDto;
  validationErrors: SettingsValidationErrors;
  isDirty: boolean;
  isSaving: boolean;
  submitError: AppError | null;
  saveSuccess: boolean;
  onChange: SettingsFormController['setField'];
  onSubmit: () => Promise<boolean>;
  onReset: () => void;
}

export function SettingsForm({
  draft,
  validationErrors,
  isDirty,
  isSaving,
  submitError,
  saveSuccess,
  onChange,
  onSubmit,
  onReset,
}: SettingsFormProps) {
  const { t } = useI18n();

  const handleSubmit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    void onSubmit();
  };

  const handleLocale = (value: string) => {
    if (isLocale(value)) {
      onChange('locale', value);
    }
  };
  const handleTheme = (value: string) => {
    if (isThemePreference(value)) {
      onChange('theme', value);
    }
  };
  const handleMode = (value: string) => {
    if (isAppMode(value)) {
      onChange('mode', value);
    }
  };

  return (
    <form className="settings-form" onSubmit={handleSubmit} noValidate>
      <div className="form-field">
        <label htmlFor="settings-locale">{t('settings.locale.label')}</label>
        <select
          id="settings-locale"
          value={draft.locale}
          onChange={(event) => handleLocale(event.target.value)}
          aria-invalid={validationErrors.locale !== undefined}
          aria-describedby={
            validationErrors.locale ? 'settings-locale-error' : undefined
          }
        >
          <option value="en">{t('settings.locale.en')}</option>
          <option value="ru">{t('settings.locale.ru')}</option>
        </select>
        {validationErrors.locale ? (
          <p id="settings-locale-error" className="form-field__error" role="alert">
            {t(validationErrors.locale)}
          </p>
        ) : null}
      </div>

      <div className="form-field">
        <label htmlFor="settings-theme">{t('settings.theme.label')}</label>
        <select
          id="settings-theme"
          value={draft.theme}
          onChange={(event) => handleTheme(event.target.value)}
          aria-invalid={validationErrors.theme !== undefined}
          aria-describedby={
            validationErrors.theme ? 'settings-theme-error' : undefined
          }
        >
          <option value="system">{t('settings.theme.system')}</option>
          <option value="light">{t('settings.theme.light')}</option>
          <option value="dark">{t('settings.theme.dark')}</option>
        </select>
        {validationErrors.theme ? (
          <p id="settings-theme-error" className="form-field__error" role="alert">
            {t(validationErrors.theme)}
          </p>
        ) : null}
      </div>

      <div className="form-field">
        <label htmlFor="settings-mode">{t('settings.mode.label')}</label>
        <select
          id="settings-mode"
          value={draft.mode}
          onChange={(event) => handleMode(event.target.value)}
          aria-invalid={validationErrors.mode !== undefined}
          aria-describedby={
            validationErrors.mode ? 'settings-mode-error' : undefined
          }
        >
          <option value="simple">{t('settings.mode.simple')}</option>
          <option value="advanced">{t('settings.mode.advanced')}</option>
        </select>
        {validationErrors.mode ? (
          <p id="settings-mode-error" className="form-field__error" role="alert">
            {t(validationErrors.mode)}
          </p>
        ) : null}
      </div>

      <div className="settings-form__status" aria-live="polite">
        {isDirty ? (
          <p className="settings-form__dirty">{t('settings.unsaved')}</p>
        ) : null}
        {saveSuccess ? (
          <p className="settings-form__success" role="status">
            {t('settings.saved')}
          </p>
        ) : null}
        {submitError ? (
          <div className="settings-form__error" role="alert">
            <p>{t('notifications.saveFailed')}</p>
            <p className="settings-form__error-detail">
              {submitError.message} ({submitError.code})
            </p>
          </div>
        ) : null}
      </div>

      <div className="settings-form__actions">
        <button
          type="submit"
          className="button button--primary"
          disabled={!isDirty || isSaving}
        >
          {isSaving ? t('settings.saving') : t('settings.save')}
        </button>
        <button
          type="button"
          className="button button--secondary"
          onClick={onReset}
          disabled={!isDirty || isSaving}
        >
          {t('settings.reset')}
        </button>
      </div>
    </form>
  );
}
