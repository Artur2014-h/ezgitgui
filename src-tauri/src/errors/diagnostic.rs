/// Internal diagnostic context. It is intentionally not serializable and must
/// never cross the IPC boundary.
#[derive(Debug, Clone)]
pub struct DiagnosticContext {
    pub component: &'static str,
    pub operation: &'static str,
    pub request_id: Option<String>,
    pub source: String,
}

impl DiagnosticContext {
    pub fn new(
        component: &'static str,
        operation: &'static str,
        source: impl Into<String>,
    ) -> Self {
        Self {
            component,
            operation,
            request_id: None,
            source: source.into(),
        }
    }

    pub fn log_error(&self, error_code: &str) {
        tracing::error!(
            component = self.component,
            operation = self.operation,
            request_id = self.request_id.as_deref().unwrap_or("-"),
            error_code,
            error = %self.source,
            "operation failed"
        );
    }

    pub fn log_benign(&self, error_code: &str) {
        tracing::debug!(
            component = self.component,
            operation = self.operation,
            request_id = self.request_id.as_deref().unwrap_or("-"),
            error_code,
            error = %self.source,
            "expected operation outcome"
        );
    }
}
