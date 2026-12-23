use std::time::{SystemTime, UNIX_EPOCH};

/// Current UTC time as Unix milliseconds. Used for persisted timestamps.
pub fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}
