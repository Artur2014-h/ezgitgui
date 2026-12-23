import { useEffect } from 'react';

import { StatusBar } from '../components/StatusBar';
import { AppInfoPage } from '../features/app-info/AppInfoPage';
import { ChangesPage } from '../features/changes/ChangesPage';
import { SettingsPage } from '../features/settings/SettingsPage';
import { useI18n } from '../i18n';
import { useAppStore, type AppSection } from '../stores/appStore';
import styles from './AppShell.module.css';

export function AppShell() {
  const { t } = useI18n();
  const activeSection = useAppStore((state) => state.activeSection);
  const sidebarCollapsed = useAppStore((state) => state.sidebarCollapsed);
  const settingsDirty = useAppStore((state) => state.settingsDirty);
  const notification = useAppStore((state) => state.notification);
  const setActiveSection = useAppStore((state) => state.setActiveSection);
  const setSettingsDirty = useAppStore((state) => state.setSettingsDirty);
  const toggleSidebar = useAppStore((state) => state.toggleSidebar);
  const clearNotification = useAppStore((state) => state.clearNotification);

  useEffect(() => {
    if (!notification) {
      return;
    }
    const timer = window.setTimeout(clearNotification, 4000);
    return () => window.clearTimeout(timer);
  }, [clearNotification, notification]);

  const navigate = (section: AppSection) => {
    if (section === activeSection) {
      return;
    }
    if (activeSection === 'settings' && settingsDirty) {
      const shouldLeave =
        typeof window.confirm === 'function'
          ? window.confirm(t('settings.unsavedConfirm'))
          : true;
      if (!shouldLeave) {
        return;
      }
      setSettingsDirty(false);
    }
    setActiveSection(section);
  };

  const sectionTitle =
    activeSection === 'settings'
      ? t('nav.settings')
      : activeSection === 'changes'
        ? t('nav.changes')
        : t('nav.appInfo');

  return (
    <div
      className={`${styles.shell} ${sidebarCollapsed ? styles.collapsed : ''}`}
    >
      <aside className={styles.sidebar} aria-label={t('app.title')}>
        <div className={styles.brand}>
          <span className={styles.brandMark} aria-hidden="true">
            EG
          </span>
          {!sidebarCollapsed ? (
            <div>
              <div className={styles.brandTitle}>{t('app.title')}</div>
              <div className={styles.brandTagline}>{t('app.tagline')}</div>
            </div>
          ) : null}
        </div>

        <nav aria-label={t('nav.label')} className={styles.nav}>
          <button
            type="button"
            className={`${styles.navItem} ${
              activeSection === 'app-info' ? styles.navItemActive : ''
            }`}
            onClick={() => navigate('app-info')}
            aria-current={activeSection === 'app-info' ? 'page' : undefined}
            title={sidebarCollapsed ? t('nav.appInfo') : undefined}
          >
            <span className={styles.navIcon} aria-hidden="true">
              i
            </span>
            {!sidebarCollapsed ? <span>{t('nav.appInfo')}</span> : null}
          </button>
          <button
            type="button"
            className={`${styles.navItem} ${
              activeSection === 'settings' ? styles.navItemActive : ''
            }`}
            onClick={() => navigate('settings')}
            aria-current={activeSection === 'settings' ? 'page' : undefined}
            title={sidebarCollapsed ? t('nav.settings') : undefined}
          >
            <span className={styles.navIcon} aria-hidden="true">
              ⚙
            </span>
            {!sidebarCollapsed ? <span>{t('nav.settings')}</span> : null}
          </button>
          <button
            type="button"
            className={`${styles.navItem} ${
              activeSection === 'changes' ? styles.navItemActive : ''
            }`}
            onClick={() => navigate('changes')}
            aria-current={activeSection === 'changes' ? 'page' : undefined}
            title={sidebarCollapsed ? t('nav.changes') : undefined}
          >
            <span className={styles.navIcon} aria-hidden="true">
              ±
            </span>
            {!sidebarCollapsed ? <span>{t('nav.changes')}</span> : null}
          </button>
        </nav>
      </aside>

      <div className={styles.workspace}>
        <header className={styles.topbar}>
          <button
            type="button"
            className={styles.collapseButton}
            onClick={toggleSidebar}
            aria-label={
              sidebarCollapsed ? t('shell.expand') : t('shell.collapse')
            }
            title={sidebarCollapsed ? t('shell.expand') : t('shell.collapse')}
          >
            {sidebarCollapsed ? '»' : '«'}
          </button>
          <span className={styles.topbarTitle}>{sectionTitle}</span>
        </header>

        <main
          className={`${styles.content} ${
            activeSection === 'changes' ? styles.contentChanges : ''
          }`}
          id="main-content"
          aria-label={t('shell.content')}
          tabIndex={-1}
        >
          {activeSection === 'settings' ? (
            <SettingsPage />
          ) : activeSection === 'changes' ? (
            <ChangesPage />
          ) : (
            <AppInfoPage />
          )}
        </main>

        <StatusBar section={activeSection} />
      </div>

      {notification ? (
        <div
          className={`${styles.notification} ${
            notification.kind === 'error'
              ? styles.notificationError
              : styles.notificationSuccess
          }`}
          role="status"
          aria-live="polite"
        >
          <span>{t(notification.messageKey)}</span>
          <button
            type="button"
            className={styles.notificationClose}
            onClick={clearNotification}
            aria-label={t('states.close')}
          >
            ×
          </button>
        </div>
      ) : null}
    </div>
  );
}
