import { useEffect, useState } from 'react';

import { useSettings } from './useSettings';
import type { ThemePreference } from '../types/ipc';

export type ResolvedTheme = 'light' | 'dark';

const DARK_QUERY = '(prefers-color-scheme: dark)';

function systemTheme(): ResolvedTheme {
  if (
    typeof window !== 'undefined' &&
    typeof window.matchMedia === 'function' &&
    window.matchMedia(DARK_QUERY).matches
  ) {
    return 'dark';
  }
  return 'light';
}

export function resolveThemePreference(preference: ThemePreference): ResolvedTheme {
  return preference === 'system' ? systemTheme() : preference;
}

export function useThemeEffect(): ResolvedTheme {
  const settings = useSettings();
  const preference: ThemePreference = settings.data?.settings.theme ?? 'system';
  const [resolved, setResolved] = useState<ResolvedTheme>(() =>
    resolveThemePreference(preference),
  );

  useEffect(() => {
    const apply = (next: ResolvedTheme) => {
      setResolved(next);
      if (typeof document !== 'undefined') {
        document.documentElement.dataset.theme = next;
        document.documentElement.style.colorScheme = next;
      }
    };

    if (preference !== 'system') {
      apply(preference);
      return;
    }

    apply(systemTheme());
    if (
      typeof window === 'undefined' ||
      typeof window.matchMedia !== 'function'
    ) {
      return;
    }
    const media = window.matchMedia(DARK_QUERY);
    const onChange = (event: MediaQueryListEvent) => {
      apply(event.matches ? 'dark' : 'light');
    };
    media.addEventListener('change', onChange);
    return () => media.removeEventListener('change', onChange);
  }, [preference]);

  return resolved;
}
