import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { resetUiStore } from '../../test/testUtils';
import type { AppError, SettingsDto } from '../../types/ipc';
import { useSettingsForm } from './useSettingsForm';

const confirmed: SettingsDto = {
  locale: 'en',
  theme: 'system',
  mode: 'simple',
};

describe('useSettingsForm', () => {
  beforeEach(() => {
    resetUiStore();
  });

  it('keeps draft across rerender, tracks dirty state and resets', () => {
    const onSave = vi.fn(async (value: SettingsDto) => value);
    const { result, rerender } = renderHook(
      ({ current }) => useSettingsForm({ confirmed: current, onSave }),
      { initialProps: { current: confirmed } },
    );
    act(() => result.current.setField('locale', 'ru'));
    expect(result.current.draft.locale).toBe('ru');
    expect(result.current.isDirty).toBe(true);

    rerender({ current: { ...confirmed } });
    expect(result.current.draft.locale).toBe('ru');
    expect(result.current.isDirty).toBe(true);

    act(() => result.current.reset());
    expect(result.current.draft.locale).toBe('en');
    expect(result.current.isDirty).toBe(false);
  });

  it('submits draft and applies confirmed backend value', async () => {
    const saved: SettingsDto = { locale: 'ru', theme: 'dark', mode: 'advanced' };
    const onSave = vi.fn(async () => saved);
    const { result } = renderHook(() =>
      useSettingsForm({ confirmed, onSave }),
    );
    act(() => {
      result.current.setField('locale', 'ru');
      result.current.setField('theme', 'dark');
      result.current.setField('mode', 'advanced');
    });
    let success = false;
    await act(async () => {
      success = await result.current.submit();
    });
    expect(success).toBe(true);
    expect(onSave).toHaveBeenCalledWith(saved);
    expect(result.current.draft).toEqual(saved);
    expect(result.current.isDirty).toBe(false);
    expect(result.current.saveSuccess).toBe(true);
  });

  it('preserves draft and exposes normalized error when save fails', async () => {
    const failure: AppError = {
      category: 'Unavailable',
      code: 'DB_ERROR',
      message: 'Database unavailable.',
      retryable: true,
    };
    const onSave = vi.fn(async () => {
      throw failure;
    });
    const { result } = renderHook(() =>
      useSettingsForm({ confirmed, onSave }),
    );
    act(() => result.current.setField('theme', 'dark'));
    let success = true;
    await act(async () => {
      success = await result.current.submit();
    });
    expect(success).toBe(false);
    expect(result.current.draft.theme).toBe('dark');
    expect(result.current.isDirty).toBe(true);
    expect(result.current.submitError).toEqual(failure);
    expect(result.current.saveSuccess).toBe(false);
  });
});
