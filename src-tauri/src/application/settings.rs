use std::sync::Arc;

use crate::application::ports::{SettingRow, SettingsRepository};
use crate::domain::settings::{AppMode, AppSettings, Locale, ThemePreference};
use crate::errors::AppError;

pub const KEY_LOCALE: &str = "app.locale";
pub const KEY_THEME: &str = "app.theme";
pub const KEY_MODE: &str = "app.mode";

#[derive(Clone)]
pub struct SettingsService {
    repository: Arc<dyn SettingsRepository>,
}

impl SettingsService {
    pub fn new(repository: Arc<dyn SettingsRepository>) -> Self {
        Self { repository }
    }

    pub async fn get(&self) -> Result<AppSettings, AppError> {
        let rows = self
            .repository
            .load_settings()
            .await
            .map_err(|error| AppError::from_repository_error(error, "settings.get"))?;
        Self::decode_settings(rows)
    }

    pub async fn update(&self, settings: AppSettings) -> Result<AppSettings, AppError> {
        settings
            .validate()
            .map_err(|error| AppError::validation(error.to_string()))?;

        let entries = vec![
            (
                KEY_LOCALE.to_owned(),
                serialize_setting_str(locale_value(settings.locale), KEY_LOCALE)?,
            ),
            (
                KEY_THEME.to_owned(),
                serialize_setting_str(theme_value(settings.theme), KEY_THEME)?,
            ),
            (
                KEY_MODE.to_owned(),
                serialize_setting_str(mode_value(settings.mode), KEY_MODE)?,
            ),
        ];
        self.repository
            .upsert_settings(entries)
            .await
            .map_err(|error| AppError::from_repository_error(error, "settings.update"))?;
        Ok(settings)
    }

    fn decode_settings(rows: Vec<SettingRow>) -> Result<AppSettings, AppError> {
        let mut settings = AppSettings::default();
        for row in rows {
            match row.key.as_str() {
                KEY_LOCALE => {
                    if let Some(value) =
                        decode_json_string(&row.value_json).and_then(|value| match value.as_str() {
                            "en" => Some(Locale::En),
                            "ru" => Some(Locale::Ru),
                            _ => None,
                        })
                    {
                        settings.locale = value;
                    } else {
                        tracing::warn!(
                            component = "application",
                            operation = "settings.get",
                            key = KEY_LOCALE,
                            "stored setting is invalid; using default"
                        );
                    }
                }
                KEY_THEME => {
                    if let Some(value) =
                        decode_json_string(&row.value_json).and_then(|value| match value.as_str() {
                            "light" => Some(ThemePreference::Light),
                            "dark" => Some(ThemePreference::Dark),
                            "system" => Some(ThemePreference::System),
                            _ => None,
                        })
                    {
                        settings.theme = value;
                    } else {
                        tracing::warn!(
                            component = "application",
                            operation = "settings.get",
                            key = KEY_THEME,
                            "stored setting is invalid; using default"
                        );
                    }
                }
                KEY_MODE => {
                    if let Some(value) =
                        decode_json_string(&row.value_json).and_then(|value| match value.as_str() {
                            "simple" => Some(AppMode::Simple),
                            "advanced" => Some(AppMode::Advanced),
                            _ => None,
                        })
                    {
                        settings.mode = value;
                    } else {
                        tracing::warn!(
                            component = "application",
                            operation = "settings.get",
                            key = KEY_MODE,
                            "stored setting is invalid; using default"
                        );
                    }
                }
                _ => {}
            }
        }
        settings
            .validate()
            .map_err(|error| AppError::validation(error.to_string()))?;
        Ok(settings)
    }
}

fn locale_value(value: Locale) -> &'static str {
    match value {
        Locale::En => "en",
        Locale::Ru => "ru",
    }
}

fn theme_value(value: ThemePreference) -> &'static str {
    match value {
        ThemePreference::Light => "light",
        ThemePreference::Dark => "dark",
        ThemePreference::System => "system",
    }
}

fn mode_value(value: AppMode) -> &'static str {
    match value {
        AppMode::Simple => "simple",
        AppMode::Advanced => "advanced",
    }
}

fn decode_json_string(raw: &str) -> Option<String> {
    serde_json::from_str::<String>(raw).ok()
}

fn serialize_setting_str(value: &str, key: &str) -> Result<String, AppError> {
    serde_json::to_string(value).map_err(|error| {
        tracing::error!(
            component = "application",
            operation = "settings.update",
            error_code = "INTERNAL_ERROR",
            error = %error,
            "failed to serialize setting"
        );
        AppError::internal(format!("Cannot serialize setting {key}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::ports::{BoxFuture, RepositoryError};
    use crate::domain::settings::{AppMode, Locale, ThemePreference};
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeSettingsRepository {
        rows: Mutex<Vec<SettingRow>>,
    }

    impl FakeSettingsRepository {
        fn with_rows(rows: Vec<SettingRow>) -> Self {
            Self {
                rows: Mutex::new(rows),
            }
        }
    }

    impl SettingsRepository for FakeSettingsRepository {
        fn load_settings<'a>(&'a self) -> BoxFuture<'a, Result<Vec<SettingRow>, RepositoryError>> {
            Box::pin(async move {
                self.rows
                    .lock()
                    .map(|rows| rows.clone())
                    .map_err(|_| RepositoryError::OperationFailed("poisoned".to_owned()))
            })
        }

        fn upsert_settings<'a>(
            &'a self,
            entries: Vec<(String, String)>,
        ) -> BoxFuture<'a, Result<(), RepositoryError>> {
            Box::pin(async move {
                let mut rows = self
                    .rows
                    .lock()
                    .map_err(|_| RepositoryError::OperationFailed("poisoned".to_owned()))?;
                for (key, value_json) in entries {
                    if let Some(row) = rows.iter_mut().find(|row| row.key == key) {
                        row.value_json = value_json;
                    } else {
                        rows.push(SettingRow {
                            key,
                            value_json,
                            updated_at: 0,
                        });
                    }
                }
                Ok(())
            })
        }
    }

    #[tokio::test]
    async fn update_then_get_uses_repository_port_without_sqlite() {
        let repository = std::sync::Arc::new(FakeSettingsRepository::default());
        let service = SettingsService::new(repository);
        let settings = AppSettings {
            locale: Locale::Ru,
            theme: ThemePreference::Dark,
            mode: AppMode::Advanced,
        };
        service.update(settings.clone()).await.expect("update");
        assert_eq!(service.get().await.expect("get"), settings);
    }

    #[tokio::test]
    async fn invalid_stored_value_falls_back_to_default_without_leaking_error() {
        let repository = std::sync::Arc::new(FakeSettingsRepository::with_rows(vec![SettingRow {
            key: KEY_LOCALE.to_owned(),
            value_json: "not-json".to_owned(),
            updated_at: 0,
        }]));
        let service = SettingsService::new(repository);
        let settings = service.get().await.expect("get");
        assert_eq!(settings.locale, Locale::En);
    }
}
