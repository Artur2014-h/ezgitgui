import { useAppInfo } from '../hooks/useAppInfo';
import { useI18n } from '../i18n';
import type { AppSection } from '../stores/appStore';

export function StatusBar({ section }: { section: AppSection }) {
  const { t } = useI18n();
  const info = useAppInfo();
  const sectionLabel =
    section === 'settings'
      ? t('nav.settings')
      : section === 'operations'
        ? t('nav.operations')
        : section === 'history'
          ? t('nav.history')
          : section === 'changes'
            ? t('nav.changes')
            : t('nav.appInfo');

  return (
    <footer className="status-bar">
      <span className="status-bar__item status-bar__item--ready">
        <span className="status-bar__dot" aria-hidden="true" />
        {t('status.ready')}
      </span>
      <span className="status-bar__item">
        {t('status.section', { section: sectionLabel })}
      </span>
      {info.data ? (
        <>
          <span className="status-bar__item">
            {t('status.version', { version: info.data.version })}
          </span>
          <span className="status-bar__item">
            {t('status.schema', { schema: info.data.schemaVersion })}
          </span>
        </>
      ) : null}
    </footer>
  );
}
