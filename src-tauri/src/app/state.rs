use std::sync::Arc;

use crate::application::app_info::AppInfo;
use crate::application::diagnostics::DiagnosticService;
use crate::application::manual_recovery::ManualRecoveryService;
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
    pub manual_recovery: Arc<ManualRecoveryService>,
}

impl AppState {
    pub fn new(
        info: AppInfo,
        settings: SettingsService,
        diagnostics: DiagnosticService,
        operations: Arc<OperationRegistry>,
        recovery: Arc<RecoveryService>,
        manual_recovery: Arc<ManualRecoveryService>,
    ) -> Self {
        Self {
            info,
            settings,
            diagnostics,
            operations,
            recovery,
            manual_recovery,
        }
    }
}
