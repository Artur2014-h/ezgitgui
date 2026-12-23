use std::time::Instant;

use serde::{Deserialize, Serialize};
use tauri::{Emitter, State};
use ts_rs::TS;

use crate::app::state::AppState;
use crate::application::settings::SettingsService;
use crate::commands::events::{SettingsUpdatedEvent, SETTINGS_UPDATED_EVENT};
use crate::commands::log_command_result;
use crate::domain::settings::{
    AppMode as DomainAppMode, AppSettings, Locale as DomainLocale,
    ThemePreference as DomainThemePreference,
};
use crate::errors::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "lowercase")]
pub enum Locale {
    En,
    Ru,
}

impl From<DomainLocale> for Locale {
    fn from(value: DomainLocale) -> Self {
        match value {
            DomainLocale::En => Self::En,
            DomainLocale::Ru => Self::Ru,
        }
    }
}

impl From<Locale> for DomainLocale {
    fn from(value: Locale) -> Self {
        match value {
            Locale::En => Self::En,
            Locale::Ru => Self::Ru,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    Light,
    Dark,
    System,
}

impl From<DomainThemePreference> for ThemePreference {
    fn from(value: DomainThemePreference) -> Self {
        match value {
            DomainThemePreference::Light => Self::Light,
            DomainThemePreference::Dark => Self::Dark,
            DomainThemePreference::System => Self::System,
        }
    }
}

impl From<ThemePreference> for DomainThemePreference {
    fn from(value: ThemePreference) -> Self {
        match value {
            ThemePreference::Light => Self::Light,
            ThemePreference::Dark => Self::Dark,
            ThemePreference::System => Self::System,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "lowercase")]
pub enum AppMode {
    Simple,
    Advanced,
}

impl From<DomainAppMode> for AppMode {
    fn from(value: DomainAppMode) -> Self {
        match value {
            DomainAppMode::Simple => Self::Simple,
            DomainAppMode::Advanced => Self::Advanced,
        }
    }
}

impl From<AppMode> for DomainAppMode {
    fn from(value: AppMode) -> Self {
        match value {
            AppMode::Simple => Self::Simple,
            AppMode::Advanced => Self::Advanced,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsDto {
    pub locale: Locale,
    pub theme: ThemePreference,
    pub mode: AppMode,
}

impl From<AppSettings> for SettingsDto {
    fn from(value: AppSettings) -> Self {
        Self {
            locale: value.locale.into(),
            theme: value.theme.into(),
            mode: value.mode.into(),
        }
    }
}

impl From<SettingsDto> for AppSettings {
    fn from(value: SettingsDto) -> Self {
        Self {
            locale: value.locale.into(),
            theme: value.theme.into(),
            mode: value.mode.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateSettingsRequest {
    pub settings: SettingsDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct GetSettingsResponse {
    pub settings: SettingsDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct UpdateSettingsResponse {
    pub settings: SettingsDto,
}

#[tauri::command]
pub async fn settings_get(state: State<'_, AppState>) -> Result<GetSettingsResponse, AppError> {
    let request_id = crate::logging::new_request_id();
    let started = Instant::now();
    let result = state
        .settings
        .get()
        .await
        .map(|settings| GetSettingsResponse {
            settings: settings.into(),
        });
    log_command_result("settings_get", &request_id, started, &result);
    result
}

#[tauri::command]
pub async fn settings_update(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    request: UpdateSettingsRequest,
) -> Result<UpdateSettingsResponse, AppError> {
    let request_id = crate::logging::new_request_id();
    let started = Instant::now();
    let operation_id = request_id.clone();
    let result = update_settings_and_notify(&state.settings, request, move |settings| {
        app.emit(
            SETTINGS_UPDATED_EVENT,
            SettingsUpdatedEvent {
                settings: settings.clone(),
            },
        )
        .map_err(|error| {
            tracing::warn!(
                component = "ipc",
                operation = "settings_update",
                request_id = %operation_id,
                error_code = "EVENT_EMIT_FAILED",
                error = %error,
                "failed to emit settings-updated event"
            );
            error.to_string()
        })
    })
    .await;
    log_command_result("settings_update", &request_id, started, &result);
    result
}

pub(crate) async fn update_settings_and_notify<E>(
    settings: &SettingsService,
    request: UpdateSettingsRequest,
    emit: E,
) -> Result<UpdateSettingsResponse, AppError>
where
    E: FnOnce(&SettingsDto) -> Result<(), String>,
{
    let domain: AppSettings = request.settings.into();
    let saved = settings.update(domain).await?;
    let dto: SettingsDto = saved.into();
    if let Err(error) = emit(&dto) {
        tracing::warn!(
            component = "ipc",
            operation = "settings_update",
            error_code = "EVENT_EMIT_FAILED",
            error = %error,
            "failed to emit settings-updated event"
        );
    }
    Ok(UpdateSettingsResponse { settings: dto })
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::application::ports::{BoxFuture, RepositoryError, SettingRow, SettingsRepository};

    #[derive(Default)]
    struct RecordingRepository {
        rows: Mutex<Vec<SettingRow>>,
        upserts: Mutex<usize>,
    }

    impl SettingsRepository for RecordingRepository {
        fn load_settings<'a>(&'a self) -> BoxFuture<'a, Result<Vec<SettingRow>, RepositoryError>> {
            Box::pin(async move {
                self.rows
                    .lock()
                    .map(|rows| rows.clone())
                    .map_err(|_| RepositoryError::Unavailable)
            })
        }

        fn upsert_settings<'a>(
            &'a self,
            entries: Vec<(String, String)>,
        ) -> BoxFuture<'a, Result<(), RepositoryError>> {
            Box::pin(async move {
                *self
                    .upserts
                    .lock()
                    .map_err(|_| RepositoryError::Unavailable)? += 1;
                let mut rows = self.rows.lock().map_err(|_| RepositoryError::Unavailable)?;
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

    fn request() -> UpdateSettingsRequest {
        UpdateSettingsRequest {
            settings: SettingsDto {
                locale: Locale::Ru,
                theme: ThemePreference::Dark,
                mode: AppMode::Advanced,
            },
        }
    }

    #[test]
    fn settings_dto_roundtrip_and_rejects_unknown_fields() {
        let json = serde_json::to_value(request()).expect("serialize");
        assert_eq!(json["settings"]["locale"], "ru");
        let parsed: UpdateSettingsRequest = serde_json::from_value(json).expect("deserialize");
        assert_eq!(parsed, request());

        let unknown = serde_json::json!({
            "settings": {
                "locale": "en",
                "theme": "system",
                "mode": "simple",
                "extra": true
            }
        });
        assert!(serde_json::from_value::<UpdateSettingsRequest>(unknown).is_err());
    }

    #[tokio::test]
    async fn successful_update_emits_after_saving_dto() {
        let repository = Arc::new(RecordingRepository::default());
        let service = SettingsService::new(repository.clone());
        let emitted = Arc::new(Mutex::new(Vec::new()));
        let emitted_clone = Arc::clone(&emitted);
        let response = update_settings_and_notify(&service, request(), move |dto| {
            emitted_clone.lock().expect("lock").push(dto.clone());
            Ok(())
        })
        .await
        .expect("update succeeds");
        assert_eq!(response.settings.locale, Locale::Ru);
        assert_eq!(*repository.upserts.lock().expect("lock"), 1);
        assert_eq!(
            emitted.lock().expect("lock").as_slice(),
            &[response.settings]
        );
    }

    #[tokio::test]
    async fn emit_failure_does_not_cancel_confirmed_save() {
        let repository = Arc::new(RecordingRepository::default());
        let service = SettingsService::new(repository.clone());
        let response = update_settings_and_notify(&service, request(), |_| {
            Err("event transport unavailable".to_owned())
        })
        .await
        .expect("save remains successful");
        assert_eq!(response.settings.theme, ThemePreference::Dark);
        assert_eq!(*repository.upserts.lock().expect("lock"), 1);
        let loaded = service.get().await.expect("get saved settings");
        assert_eq!(loaded.theme, DomainThemePreference::Dark);
    }
}
