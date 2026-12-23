use std::sync::Arc;

use crate::application::app_info::AppInfo;
use crate::application::diagnostics::DiagnosticService;
use crate::application::operations::OperationRegistry;
use crate::application::recovery::RecoveryService;
use crate::application::settings::SettingsService;

/// Tauri-managed application state. Commands receive application services,
/// never the SQLite connection or shutdown ownership.
pub struct AppState {
    pub info: AppInfo,
    pub settings: SettingsService,
    pub diagnostics: DiagnosticService,
    pub operations: Arc<OperationRegistry>,
    pub recovery: Arc<RecoveryService>,
}

impl AppState {
    pub fn new(
        info: AppInfo,
        settings: SettingsService,
        diagnostics: DiagnosticService,
        operations: Arc<OperationRegistry>,
        recovery: Arc<RecoveryService>,
    ) -> Self {
        Self {
            info,
            settings,
            diagnostics,
            operations,
            recovery,
        }
    }
}
