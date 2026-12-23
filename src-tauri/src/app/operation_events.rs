use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Emitter};

use crate::application::operations::{OperationEventSink, OperationUpdate};
use crate::commands::events::{GitOperationUpdatedEvent, GIT_OPERATION_UPDATED_EVENT};

/// Tauri-facing implementation of the Application event abstraction. It is
/// attached after the Tauri AppHandle exists; Registry state is the source of
/// truth and emission failures are returned to the registry for logging only.
#[derive(Clone, Default)]
pub struct TauriOperationEventSink {
    app_handle: Arc<Mutex<Option<AppHandle>>>,
}

impl TauriOperationEventSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn attach(&self, handle: AppHandle) {
        match self.app_handle.lock() {
            Ok(mut guard) => {
                *guard = Some(handle);
            }
            Err(poisoned) => {
                *poisoned.into_inner() = Some(handle);
            }
        }
    }
}

impl OperationEventSink for TauriOperationEventSink {
    fn publish(&self, update: &OperationUpdate) -> Result<(), String> {
        let handle = match self.app_handle.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        let Some(handle) = handle else {
            return Ok(());
        };
        let payload = GitOperationUpdatedEvent::from(update);
        handle
            .emit(GIT_OPERATION_UPDATED_EVENT, payload)
            .map_err(|error| error.to_string())
    }
}
