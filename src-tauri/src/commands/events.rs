use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::application::operations::OperationUpdate;
use crate::commands::changes::{OperationIdDto, OperationStatusDto};
use crate::commands::settings::SettingsDto;
use crate::errors::AppError;

pub const SETTINGS_UPDATED_EVENT: &str = "settings-updated";
pub const GIT_OPERATION_UPDATED_EVENT: &str = "git-operation-updated";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct SettingsUpdatedEvent {
    pub settings: SettingsDto,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct GitOperationUpdatedEvent {
    pub operation_id: OperationIdDto,
    pub state: OperationStatusDto,
    #[ts(type = "number")]
    pub sequence: u64,
    pub error: Option<AppError>,
}

impl From<&OperationUpdate> for GitOperationUpdatedEvent {
    fn from(value: &OperationUpdate) -> Self {
        Self {
            operation_id: value.operation_id().into(),
            state: value.state().into(),
            sequence: value.sequence(),
            error: value.error().cloned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::settings::{AppMode, AppSettings, Locale, ThemePreference};

    fn is_valid_tauri_event_name(name: &str) -> bool {
        !name.is_empty()
            && name.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '-' | '/' | ':' | '_')
            })
    }

    #[test]
    fn event_names_are_tauri_compatible_and_stable() {
        assert_eq!(SETTINGS_UPDATED_EVENT, "settings-updated");
        assert_eq!(GIT_OPERATION_UPDATED_EVENT, "git-operation-updated");
        assert!(is_valid_tauri_event_name(SETTINGS_UPDATED_EVENT));
        assert!(is_valid_tauri_event_name(GIT_OPERATION_UPDATED_EVENT));
        assert!(!SETTINGS_UPDATED_EVENT.contains('.'));
        assert!(!GIT_OPERATION_UPDATED_EVENT.contains('.'));
    }

    #[test]
    fn event_name_is_stable_and_payload_is_typed() {
        let payload = SettingsUpdatedEvent {
            settings: SettingsDto::from(AppSettings {
                locale: Locale::Ru,
                theme: ThemePreference::Dark,
                mode: AppMode::Advanced,
            }),
        };
        let json = serde_json::to_value(&payload).expect("serialize event");
        assert_eq!(json["settings"]["locale"], "ru");
        assert_eq!(json["settings"]["theme"], "dark");
        assert_eq!(json["settings"]["mode"], "advanced");
    }

    #[test]
    fn git_operation_event_is_typed_and_does_not_contain_result_payload() {
        let event = GitOperationUpdatedEvent {
            operation_id: OperationIdDto("4".to_owned()),
            state: OperationStatusDto::Failed,
            sequence: 7,
            error: Some(
                crate::application::git_ports::ChangesError::new(
                    crate::application::git_ports::ChangesErrorKind::GitCommandFailed {
                        code: Some(2),
                    },
                )
                .to_app_error("git-operation-updated"),
            ),
        };
        let json = serde_json::to_value(&event).expect("serialize event");
        assert_eq!(json["operationId"], "4");
        assert_eq!(json["state"], "failed");
        assert_eq!(json["sequence"], 7);
        assert_eq!(
            json["error"]["code"],
            crate::errors::codes::GIT_EXECUTION_FAILED
        );
        assert!(json.get("status").is_none());
        assert!(json.get("fileDiff").is_none());
        assert!(json.get("result").is_none());
        assert!(!json.to_string().contains("secret"));
    }
}
