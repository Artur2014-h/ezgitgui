import { ErrorState } from '../../components/ErrorState';
import { LoadingState } from '../../components/LoadingState';
import { useAppInfo } from '../../hooks/useAppInfo';
import { useI18n } from '../../i18n';

export function AppInfoPage() {
  const { t } = useI18n();
  const info = useAppInfo();

  if (info.isPending) {
    return <LoadingState />;
  }

  if (info.isError) {
    return (
      <ErrorState
        title={t('states.loadFailed')}
        description={info.error.message}
        code={info.error.code}
        onRetry={() => {
          void info.refetch();
        }}
      />
    );
  }

  return (
    <section className="app-info-page">
      <header className="page-header">
        <h1>{t('appInfo.title')}</h1>
        <p>{t('appInfo.description')}</p>
      </header>
      <div className="panel">
        <dl className="info-grid">
          <div className="info-grid__row">
            <dt>{t('appInfo.name')}</dt>
            <dd>{info.data.name}</dd>
          </div>
          <div className="info-grid__row">
            <dt>{t('appInfo.version')}</dt>
            <dd>{info.data.version}</dd>
          </div>
          <div className="info-grid__row">
            <dt>{t('appInfo.ipc')}</dt>
            <dd>
              {t('appInfo.ipcValue', {
                value: info.data.ipcProtocolVersion,
              })}
            </dd>
          </div>
          <div className="info-grid__row">
            <dt>{t('appInfo.schema')}</dt>
            <dd>{info.data.schemaVersion}</dd>
          </div>
        </dl>
      </div>
    </section>
  );
}
