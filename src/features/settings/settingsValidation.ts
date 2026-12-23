import type { I18nKey } from '../../i18n/en';
import type { SettingsDto } from '../../types/ipc';
import {
  isAppMode,
  isLocale,
  isThemePreference,
} from '../../types/ipc';

export type SettingsField = keyof SettingsDto;
export type SettingsValidationErrors = Partial<Record<SettingsField, I18nKey>>;

export function validateSettingsDraft(
  draft: SettingsDto,
): SettingsValidationErrors {
  const errors: SettingsValidationErrors = {};
  if (!isLocale(draft.locale)) {
    errors.locale = 'settings.validation.locale';
  }
  if (!isThemePreference(draft.theme)) {
    errors.theme = 'settings.validation.theme';
  }
  if (!isAppMode(draft.mode)) {
    errors.mode = 'settings.validation.mode';
  }
  return errors;
}

export function hasValidationErrors(errors: SettingsValidationErrors): boolean {
  return Object.keys(errors).length > 0;
}
