import { describe, expect, it } from 'vitest';

import {
  hasValidationErrors,
  validateSettingsDraft,
} from './settingsValidation';
import type { Locale, SettingsDto } from '../../types/ipc';

describe('settingsValidation', () => {
  it('accepts all valid combinations', () => {
    expect(validateSettingsDraft({ locale: 'en', theme: 'light', mode: 'simple' })).toEqual({});
    expect(validateSettingsDraft({ locale: 'ru', theme: 'dark', mode: 'advanced' })).toEqual({});
    expect(validateSettingsDraft({ locale: 'en', theme: 'system', mode: 'simple' })).toEqual({});
  });

  it('reports invalid runtime values', () => {
    const invalid: SettingsDto = {
      locale: 'de' as Locale,
      theme: 'system',
      mode: 'simple',
    };
    const errors = validateSettingsDraft(invalid);
    expect(errors.locale).toBe('settings.validation.locale');
    expect(hasValidationErrors(errors)).toBe(true);
  });
});
