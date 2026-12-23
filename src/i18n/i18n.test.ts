import { describe, expect, it } from 'vitest';

import { translate } from './index';

describe('i18n', () => {
  it('translates keys and interpolates params in English and Russian', () => {
    expect(translate('en', 'settings.title')).toBe('Settings');
    expect(translate('ru', 'settings.title')).toBe('Настройки');
    expect(translate('en', 'status.version', { version: '0.1.0' })).toBe(
      'App v0.1.0',
    );
    expect(translate('ru', 'status.schema', { schema: 1 })).toBe('Схема v1');
  });
});
