use std::time::Instant;

use serde::{Deserialize, Serialize};
use tauri::State;
use ts_rs::TS;

use crate::app::state::AppState;
use crate::application::app_info::AppInfo;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
#[serde(rename_all = "camelCase")]
pub struct GetAppInfoResponse {
    pub name: String,
    pub version: String,
    pub ipc_protocol_version: u32,
    pub schema_version: u32,
}

impl From<&AppInfo> for GetAppInfoResponse {
    fn from(info: &AppInfo) -> Self {
        Self {
            name: info.name.clone(),
            version: info.version.clone(),
            ipc_protocol_version: info.ipc_protocol_version,
            schema_version: info.schema_version,
        }
    }
}

#[tauri::command]
pub fn app_get_info(state: State<'_, AppState>) -> GetAppInfoResponse {
    let request_id = crate::logging::new_request_id();
    let started = Instant::now();
    let response = GetAppInfoResponse::from(&state.info);
    tracing::info!(
        component = "ipc",
        operation = "app_get_info",
        request_id = %request_id,
        duration_ms = started.elapsed().as_millis() as u64,
        "request completed"
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_without_internal_data_dir() {
        let response = GetAppInfoResponse {
            name: "EasyGit".to_owned(),
            version: "0.1.0".to_owned(),
            ipc_protocol_version: 1,
            schema_version: 1,
        };
        let json = serde_json::to_value(&response).expect("serialize");
        assert_eq!(json["ipcProtocolVersion"], 1);
        assert_eq!(json["schemaVersion"], 1);
        assert!(json.get("dataDir").is_none());
        assert!(json.get("data_dir").is_none());
    }
}
