import { create } from 'zustand';

import type { I18nKey } from '../i18n/en';

export type AppSection = 'app-info' | 'changes' | 'settings';

export interface AppNotification {
  id: number;
  kind: 'success' | 'error';
  messageKey: I18nKey;
}

interface AppUiState {
  activeSection: AppSection;
  sidebarCollapsed: boolean;
  settingsDirty: boolean;
  changesRepositoryPath: string;
  notification: AppNotification | null;
  setActiveSection: (section: AppSection) => void;
  toggleSidebar: () => void;
  setSettingsDirty: (dirty: boolean) => void;
  setChangesRepositoryPath: (path: string) => void;
  notify: (kind: AppNotification['kind'], messageKey: I18nKey) => void;
  clearNotification: () => void;
}

let nextNotificationId = 1;

export const useAppStore = create<AppUiState>()((set) => ({
  activeSection: 'app-info',
  sidebarCollapsed: false,
  settingsDirty: false,
  changesRepositoryPath: '',
  notification: null,
  setActiveSection: (activeSection) => set({ activeSection }),
  toggleSidebar: () =>
    set((state) => ({ sidebarCollapsed: !state.sidebarCollapsed })),
  setSettingsDirty: (settingsDirty) => set({ settingsDirty }),
  setChangesRepositoryPath: (changesRepositoryPath) =>
    set({ changesRepositoryPath }),
  notify: (kind, messageKey) =>
    set({
      notification: {
        id: nextNotificationId++,
        kind,
        messageKey,
      },
    }),
  clearNotification: () => set({ notification: null }),
}));
