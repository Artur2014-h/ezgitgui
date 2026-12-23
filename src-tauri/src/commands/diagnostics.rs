use std::time::Instant;

use serde::{Deserialize, Serialize};
use tauri::State;
use ts_rs::TS;

use crate::app::state::AppState;
use crate::application::diagnostics::{
    DiagnosticComponent, DiagnosticInput, DiagnosticLevel as AppDiagnosticLevel,
};
use crate::commands::log_command_result;
use crate::errors::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "lowercase")]
pub enum DiagnosticLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl From<DiagnosticLevel> for AppDiagnosticLevel {
    fn from(value: DiagnosticLevel) -> Self {
        match value {
            DiagnosticLevel::Error => Self::Error,
            DiagnosticLevel::Warn => Self::Warn,
            DiagnosticLevel::Info => Self::Info,
            DiagnosticLevel::Debug => Self::Debug,
            DiagnosticLevel::Trace => Self::Trace,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "kebab-case")]
pub enum FrontendDiagnosticComponent {
    AppBootstrap,
    AppShell,
    Settings,
    Ipc,
    Store,
    Events,
}

impl From<FrontendDiagnosticComponent> for DiagnosticComponent {
    fn from(value: FrontendDiagnosticComponent) -> Self {
        match value {
            FrontendDiagnosticComponent::AppBootstrap => Self::AppBootstrap,
            FrontendDiagnosticComponent::AppShell => Self::AppShell,
            FrontendDiagnosticComponent::Settings => Self::Settings,
            FrontendDiagnosticComponent::Ipc => Self::Ipc,
            FrontendDiagnosticComponent::Store => Self::Store,
            FrontendDiagnosticComponent::Events => Self::Events,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportFrontendDiagnosticRequest {
    pub level: DiagnosticLevel,
    pub component: FrontendDiagnosticComponent,
    pub operation: String,
    pub message: String,
    #[serde(default)]
    #[ts(optional)]
    pub error_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct ReportFrontendDiagnosticResponse {
    pub accepted: bool,
}

impl From<ReportFrontendDiagnosticRequest> for DiagnosticInput {
    fn from(request: ReportFrontendDiagnosticRequest) -> Self {
        Self {
            level: request.level.into(),
            component: request.component.into(),
            operation: request.operation,
            message: request.message,
            error_code: request.error_code,
        }
    }
}

#[tauri::command]
pub fn report_frontend_diagnostic(
    state: State<'_, AppState>,
    request: ReportFrontendDiagnosticRequest,
) -> Result<ReportFrontendDiagnosticResponse, AppError> {
    let request_id = crate::logging::new_request_id();
    let started = Instant::now();
    let result = state
        .diagnostics
        .record(request.into())
        .map(|()| ReportFrontendDiagnosticResponse { accepted: true });
    log_command_result("report_frontend_diagnostic", &request_id, started, &result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_dto_serializes_and_rejects_unknown_fields() {
        let request = ReportFrontendDiagnosticRequest {
            level: DiagnosticLevel::Warn,
            component: FrontendDiagnosticComponent::Settings,
            operation: "settings.save".to_owned(),
            message: "failed to save".to_owned(),
            error_code: Some("DB_ERROR".to_owned()),
        };
        let json = serde_json::to_value(&request).expect("serialize");
        assert_eq!(json["level"], "warn");
        assert_eq!(json["component"], "settings");
        assert_eq!(json["errorCode"], "DB_ERROR");
        let parsed: ReportFrontendDiagnosticRequest =
            serde_json::from_value(json).expect("deserialize");
        assert_eq!(parsed, request);

        let unknown = serde_json::json!({
            "level": "warn",
            "component": "settings",
            "operation": "settings.save",
            "message": "x",
            "extra": "forbidden"
        });
        assert!(serde_json::from_value::<ReportFrontendDiagnosticRequest>(unknown).is_err());
    }

    #[test]
    fn diagnostic_dto_rejects_unknown_component_and_level() {
        let bad_component = serde_json::json!({
            "level": "warn",
            "component": "unknown-component",
            "operation": "settings.save",
            "message": "x"
        });
        assert!(serde_json::from_value::<ReportFrontendDiagnosticRequest>(bad_component).is_err());
        let bad_level = serde_json::json!({
            "level": "fatal",
            "component": "settings",
            "operation": "settings.save",
            "message": "x"
        });
        assert!(serde_json::from_value::<ReportFrontendDiagnosticRequest>(bad_level).is_err());
    }
}
