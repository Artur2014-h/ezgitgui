import {
  createContext,
  createElement,
  useContext,
  useMemo,
  type ReactNode,
} from 'react';

import type { Locale } from '../types/ipc';
import { en, type I18nKey } from './en';
import { ru } from './ru';

const dictionaries: Record<Locale, Record<I18nKey, string>> = { en, ru };

export type Translate = (
  key: I18nKey,
  params?: Record<string, string | number>,
) => string;

export function translate(
  locale: Locale,
  key: I18nKey,
  params?: Record<string, string | number>,
): string {
  const dictionary = dictionaries[locale] ?? dictionaries.en;
  let message = dictionary[key] ?? dictionaries.en[key] ?? key;
  if (params) {
    for (const [name, value] of Object.entries(params)) {
      message = message.replaceAll(`{${name}}`, String(value));
    }
  }
  return message;
}

interface I18nContextValue {
  locale: Locale;
  t: Translate;
}

const I18nContext = createContext<I18nContextValue>({
  locale: 'en',
  t: (key, params) => translate('en', key, params),
});

export function I18nProvider({
  locale,
  children,
}: {
  locale: Locale;
  children: ReactNode;
}) {
  const value = useMemo<I18nContextValue>(
    () => ({
      locale,
      t: (key, params) => translate(locale, key, params),
    }),
    [locale],
  );
  return createElement(I18nContext.Provider, { value }, children);
}

export function useI18n(): I18nContextValue {
  return useContext(I18nContext);
}
