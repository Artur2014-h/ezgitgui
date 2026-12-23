import { useCallback, useEffect, useMemo, useState } from 'react';

import { useAppStore } from '../../stores/appStore';
import type { AppError, SettingsDto } from '../../types/ipc';
import { normalizeAppError } from '../../types/ipc';
import {
  hasValidationErrors,
  validateSettingsDraft,
  type SettingsValidationErrors,
} from './settingsValidation';

export interface UseSettingsFormOptions {
  confirmed: SettingsDto;
  onSave: (settings: SettingsDto) => Promise<SettingsDto>;
}

function settingsEqual(left: SettingsDto, right: SettingsDto): boolean {
  return (
    left.locale === right.locale &&
    left.theme === right.theme &&
    left.mode === right.mode
  );
}

export function useSettingsForm({
  confirmed,
  onSave,
}: UseSettingsFormOptions) {
  const [baseline, setBaseline] = useState<SettingsDto>(confirmed);
  const [lastConfirmed, setLastConfirmed] = useState<SettingsDto>(confirmed);
  const [draft, setDraft] = useState<SettingsDto>(confirmed);
  const [isSaving, setIsSaving] = useState(false);
  const [submitError, setSubmitError] = useState<AppError | null>(null);
  const [saveSuccess, setSaveSuccess] = useState(false);
  const setSettingsDirty = useAppStore((state) => state.setSettingsDirty);

  const isDirty = !settingsEqual(draft, baseline);
  if (!settingsEqual(confirmed, lastConfirmed)) {
    setLastConfirmed(confirmed);
    if (!isDirty) {
      setBaseline(confirmed);
      setDraft(confirmed);
    }
  }
  const validationErrors = useMemo(
    () => validateSettingsDraft(draft),
    [draft],
  );
  const hasErrors = hasValidationErrors(validationErrors);

  useEffect(() => {
    setSettingsDirty(isDirty);
    return () => setSettingsDirty(false);
  }, [isDirty, setSettingsDirty]);

  useEffect(() => {
    if (!isDirty) {
      return;
    }
    const onBeforeUnload = (event: BeforeUnloadEvent) => {
      event.preventDefault();
      event.returnValue = '';
    };
    window.addEventListener('beforeunload', onBeforeUnload);
    return () => window.removeEventListener('beforeunload', onBeforeUnload);
  }, [isDirty]);

  const setField = useCallback(
    <K extends keyof SettingsDto>(key: K, value: SettingsDto[K]) => {
      setDraft((current) => ({ ...current, [key]: value }));
      setSaveSuccess(false);
      setSubmitError(null);
    },
    [],
  );

  const reset = useCallback(() => {
    setDraft(baseline);
    setSubmitError(null);
    setSaveSuccess(false);
  }, [baseline]);

  const submit = useCallback(async (): Promise<boolean> => {
    if (hasErrors || isSaving) {
      return false;
    }
    setIsSaving(true);
    setSubmitError(null);
    setSaveSuccess(false);
    try {
      const saved = await onSave(draft);
      setBaseline(saved);
      setDraft(saved);
      setSaveSuccess(true);
      return true;
    } catch (error: unknown) {
      setSubmitError(normalizeAppError(error));
      return false;
    } finally {
      setIsSaving(false);
    }
  }, [draft, hasErrors, isSaving, onSave]);

  return {
    draft,
    baseline,
    isDirty,
    validationErrors,
    hasErrors,
    isSaving,
    submitError,
    saveSuccess,
    setField,
    reset,
    submit,
  };
}

export type SettingsFormController = ReturnType<typeof useSettingsForm>;
export type { SettingsValidationErrors };
