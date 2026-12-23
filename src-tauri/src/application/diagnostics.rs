use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::errors::{codes, AppError, ErrorCategory};

const MAX_MESSAGE_LEN: usize = 1024;
const MAX_RAW_MESSAGE_LEN: usize = 4096;
const MAX_OPERATION_LEN: usize = 96;
const DEFAULT_RATE_LIMIT: u32 = 20;
const DEFAULT_RATE_WINDOW: Duration = Duration::from_secs(60);

const ALLOWED_ERROR_CODES: &[&str] = &[
    codes::INTERNAL_ERROR,
    codes::VALIDATION_ERROR,
    codes::DB_CLOSED,
    codes::DB_TIMEOUT,
    codes::DB_INIT_FAILED,
    codes::DB_IO_ERROR,
    codes::DB_ERROR,
    codes::DB_QUEUE_FULL,
    codes::DB_SHUTTING_DOWN,
    codes::DB_SHUTDOWN_FAILED,
    codes::DB_WORKER_UNAVAILABLE,
    codes::DB_SCHEMA_TOO_NEW,
    codes::DB_MIGRATION_STATE_CORRUPT,
    codes::DB_MIGRATION_FAILED,
    codes::DB_CORRUPT,
    codes::DB_BACKUP_FAILED,
    codes::DB_RECOVERY_REQUIRED,
    codes::DB_FIRST_RUN_BLOCKED,
    codes::DB_UNSUPPORTED_LAYOUT,
    codes::DIAGNOSTIC_RATE_LIMITED,
    codes::FRONTEND_RENDER_ERROR,
    codes::FRONTEND_UNHANDLED_ERROR,
    codes::FRONTEND_EVENT_ERROR,
    codes::FRONTEND_UNKNOWN,
    codes::GIT_REPOSITORY_NOT_FOUND,
    codes::GIT_REPOSITORY_INVALID,
    codes::GIT_EXECUTABLE_NOT_FOUND,
    codes::GIT_EXECUTION_FAILED,
    codes::GIT_TIMEOUT,
    codes::GIT_CANCELLED,
    codes::GIT_OUTPUT_INVALID,
    codes::GIT_UNSUPPORTED_ENCODING,
    codes::GIT_PATH_INVALID,
    codes::GIT_DIFF_TOO_LARGE,
    codes::GIT_FILE_TOO_LARGE,
    codes::OPERATION_NOT_FOUND,
    codes::OPERATION_ALREADY_FINISHED,
    codes::TOO_MANY_OPERATIONS,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticComponent {
    AppBootstrap,
    AppShell,
    Settings,
    Ipc,
    Store,
    Events,
}

impl DiagnosticComponent {
    fn as_str(self) -> &'static str {
        match self {
            Self::AppBootstrap => "app-bootstrap",
            Self::AppShell => "app-shell",
            Self::Settings => "settings",
            Self::Ipc => "ipc",
            Self::Store => "store",
            Self::Events => "events",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticInput {
    pub level: DiagnosticLevel,
    pub component: DiagnosticComponent,
    pub operation: String,
    pub message: String,
    pub error_code: Option<String>,
}

struct RateState {
    window_started: Option<Instant>,
    count: u32,
}

#[derive(Clone)]
pub struct DiagnosticService {
    rate_state: Arc<Mutex<RateState>>,
    max_events: u32,
    window: Duration,
}

impl Default for DiagnosticService {
    fn default() -> Self {
        Self::new()
    }
}

impl DiagnosticService {
    pub fn new() -> Self {
        Self::with_limits(DEFAULT_RATE_LIMIT, DEFAULT_RATE_WINDOW)
    }

    pub fn with_limits(max_events: u32, window: Duration) -> Self {
        Self {
            rate_state: Arc::new(Mutex::new(RateState {
                window_started: None,
                count: 0,
            })),
            max_events,
            window,
        }
    }

    pub fn record(&self, input: DiagnosticInput) -> Result<(), AppError> {
        self.record_at(input, Instant::now())
    }

    fn record_at(&self, input: DiagnosticInput, now: Instant) -> Result<(), AppError> {
        let operation = validate_operation(&input.operation)?;
        validate_error_code(input.error_code.as_deref())?;
        if input.message.trim().is_empty() || input.message.len() > MAX_RAW_MESSAGE_LEN {
            return Err(AppError::validation(
                "Diagnostic message has invalid length.",
            ));
        }
        check_rate_limit(&self.rate_state, self.max_events, self.window, now)?;
        let message = sanitize_message(&input.message);
        if message.is_empty() {
            return Err(AppError::validation(
                "Diagnostic message is empty after sanitization.",
            ));
        }
        log_diagnostic(
            input.level,
            input.component,
            &operation,
            &message,
            input.error_code.as_deref(),
        );
        Ok(())
    }
}

fn validate_operation(operation: &str) -> Result<String, AppError> {
    let operation = operation.trim();
    if operation.is_empty()
        || operation.len() > MAX_OPERATION_LEN
        || !operation
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
    {
        return Err(AppError::validation("Invalid diagnostic operation."));
    }
    Ok(operation.to_owned())
}

fn validate_error_code(error_code: Option<&str>) -> Result<(), AppError> {
    if let Some(code) = error_code {
        if !ALLOWED_ERROR_CODES.contains(&code) {
            return Err(AppError::validation("Invalid diagnostic error code."));
        }
    }
    Ok(())
}

fn check_rate_limit(
    state: &Mutex<RateState>,
    max_events: u32,
    window: Duration,
    now: Instant,
) -> Result<(), AppError> {
    let mut state = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let reset = state
        .window_started
        .map(|started| now.saturating_duration_since(started) >= window)
        .unwrap_or(true);
    if reset {
        state.window_started = Some(now);
        state.count = 0;
    }
    if state.count >= max_events {
        return Err(AppError::new(
            ErrorCategory::Unavailable,
            codes::DIAGNOSTIC_RATE_LIMITED,
            "Too many diagnostics reported. Try again later.",
            true,
        ));
    }
    state.count += 1;
    Ok(())
}

fn log_diagnostic(
    level: DiagnosticLevel,
    component: DiagnosticComponent,
    operation: &str,
    message: &str,
    error_code: Option<&str>,
) {
    let frontend_component = component.as_str();
    let error_code = error_code.unwrap_or("-");
    match level {
        DiagnosticLevel::Error => tracing::error!(
            component = "frontend",
            frontend_component,
            operation,
            error_code,
            message,
            "frontend diagnostic"
        ),
        DiagnosticLevel::Warn => tracing::warn!(
            component = "frontend",
            frontend_component,
            operation,
            error_code,
            message,
            "frontend diagnostic"
        ),
        DiagnosticLevel::Info => tracing::info!(
            component = "frontend",
            frontend_component,
            operation,
            error_code,
            message,
            "frontend diagnostic"
        ),
        DiagnosticLevel::Debug => tracing::debug!(
            component = "frontend",
            frontend_component,
            operation,
            error_code,
            message,
            "frontend diagnostic"
        ),
        DiagnosticLevel::Trace => tracing::trace!(
            component = "frontend",
            frontend_component,
            operation,
            error_code,
            message,
            "frontend diagnostic"
        ),
    }
}

pub(crate) fn sanitize_message(raw: &str) -> String {
    let mut lines = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if trimmed.starts_with("at ")
            || trimmed.starts_with("File \"")
            || lower.starts_with("stack trace")
            || lower.starts_with("traceback")
        {
            continue;
        }
        lines.push(sanitize_line(trimmed));
    }
    truncate_chars(&lines.join(" | "), MAX_MESSAGE_LEN)
}

fn sanitize_line(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut output = String::new();
    let mut index = 0;

    while index < chars.len() {
        let ch = chars[index];
        if ch.is_whitespace() {
            index += 1;
            while index < chars.len() && chars[index].is_whitespace() {
                index += 1;
            }
            if !output.is_empty() && index < chars.len() {
                output.push(' ');
            }
            continue;
        }

        if let Some((text, next, redact_rest)) = redact_delimited_path(&chars, index) {
            output.push_str(&text);
            index = next;
            if redact_rest {
                break;
            }
            continue;
        }

        if starts_absolute_path(&chars, index) && is_path_boundary(&chars, index) {
            output.push_str("[path]");
            break;
        }

        if let Some(key_end) = key_end(&chars, index) {
            let key: String = chars[index..key_end].iter().collect();
            let mut separator = key_end;
            while separator < chars.len() && chars[separator] == ' ' {
                separator += 1;
            }
            if separator < chars.len()
                && matches!(chars[separator], '=' | ':')
                && is_sensitive_key(&key)
            {
                output.push_str(&key);
                if is_header_key(&key) {
                    output.push_str(": [REDACTED]");
                    break;
                }
                output.push_str("=[REDACTED]");
                let mut value_start = separator + 1;
                while value_start < chars.len() && chars[value_start].is_whitespace() {
                    value_start += 1;
                }
                index = consume_value(&chars, value_start);
                continue;
            }
        }

        if word_equals_ignore_ascii_case(&chars, index, "bearer") {
            let word_end = index + "bearer".len();
            let boundary_ok = word_end >= chars.len() || !is_key_char(chars[word_end]);
            if boundary_ok {
                output.extend(&chars[index..word_end]);
                let mut value_start = word_end;
                while value_start < chars.len() && chars[value_start].is_whitespace() {
                    value_start += 1;
                }
                if value_start < chars.len() {
                    output.push_str(" [REDACTED]");
                    index = consume_value(&chars, value_start);
                    continue;
                }
                index = word_end;
                continue;
            }
        }

        let at_token_start = index == 0 || chars[index - 1].is_whitespace();
        if at_token_start {
            let token_end = next_whitespace(&chars, index);
            let token: String = chars[index..token_end].iter().collect();
            if contains_supported_token_prefix(&token) {
                output.push_str("[REDACTED]");
                index = token_end;
                continue;
            }
        }

        output.push(ch);
        index += 1;
    }

    output.trim().to_owned()
}

const SENSITIVE_KEY_FRAGMENTS: &[&str] = &[
    "token",
    "password",
    "passwd",
    "secret",
    "api_key",
    "apikey",
    "authorization",
    "cookie",
    "credential",
];
const SENSITIVE_HEADER_KEYS: &[&str] = &[
    "authorization",
    "proxy-authorization",
    "cookie",
    "set-cookie",
];
const GITHUB_TOKEN_PREFIXES: &[&str] = &["ghp_", "github_pat_", "gho_", "ghu_", "ghs_", "ghr_"];

fn is_key_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.')
}

fn key_end(chars: &[char], start: usize) -> Option<usize> {
    if start >= chars.len() || !is_key_char(chars[start]) {
        return None;
    }
    let mut end = start + 1;
    while end < chars.len() && is_key_char(chars[end]) {
        end += 1;
    }
    Some(end)
}

fn is_header_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    SENSITIVE_HEADER_KEYS.contains(&lower.as_str())
}

fn is_sensitive_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    if is_header_key(&lower) {
        return true;
    }
    SENSITIVE_KEY_FRAGMENTS
        .iter()
        .any(|fragment| lower.contains(fragment))
}

fn word_equals_ignore_ascii_case(chars: &[char], start: usize, word: &str) -> bool {
    let word_chars: Vec<char> = word.chars().collect();
    if start + word_chars.len() > chars.len() {
        return false;
    }
    chars[start..start + word_chars.len()]
        .iter()
        .zip(word_chars.iter())
        .all(|(left, right)| left.eq_ignore_ascii_case(right))
}

fn next_whitespace(chars: &[char], start: usize) -> usize {
    let mut index = start;
    while index < chars.len() && !chars[index].is_whitespace() {
        index += 1;
    }
    index
}

fn is_path_boundary(chars: &[char], index: usize) -> bool {
    index == 0
        || chars[index - 1].is_whitespace()
        || matches!(
            chars[index - 1],
            '=' | ':' | ',' | ';' | '(' | '[' | '{' | '"' | '\''
        )
}

fn starts_absolute_path(chars: &[char], index: usize) -> bool {
    if index >= chars.len() {
        return false;
    }
    if chars[index] == '\\' && index + 1 < chars.len() && chars[index + 1] == '\\' {
        return true;
    }
    if chars[index] == '/' && index + 1 < chars.len() && chars[index + 1] == '/' {
        return true;
    }
    if index + 2 < chars.len()
        && chars[index].is_ascii_alphabetic()
        && chars[index + 1] == ':'
        && matches!(chars[index + 2], '\\' | '/')
    {
        return true;
    }
    if chars[index] == '/' && index + 1 < chars.len() {
        let next = chars[index + 1];
        if next != '/' && !next.is_whitespace() {
            return true;
        }
    }
    false
}

/// Redacts a quoted or bracketed absolute path as one unit so spaces inside
/// the path cannot leak the remaining components. An unclosed delimiter is
/// treated as extending to the end of the line.
fn redact_delimited_path(chars: &[char], index: usize) -> Option<(String, usize, bool)> {
    let opener = chars[index];
    let closer = match opener {
        '"' => '"',
        '\'' => '\'',
        '(' => ')',
        '[' => ']',
        '{' => '}',
        _ => return None,
    };
    if index + 1 >= chars.len() || !starts_absolute_path(chars, index + 1) {
        return None;
    }
    let mut cursor = index + 1;
    while cursor < chars.len() {
        if chars[cursor] == closer {
            let mut text = String::new();
            text.push(opener);
            text.push_str("[path]");
            text.push(closer);
            return Some((text, cursor + 1, false));
        }
        cursor += 1;
    }
    let mut text = String::new();
    text.push(opener);
    text.push_str("[path]");
    Some((text, chars.len(), true))
}

fn consume_value(chars: &[char], start: usize) -> usize {
    if start >= chars.len() {
        return start;
    }
    let first = chars[start];
    if first == '"' || first == '\'' {
        let mut cursor = start + 1;
        while cursor < chars.len() {
            if chars[cursor] == first {
                return cursor + 1;
            }
            cursor += 1;
        }
        return chars.len();
    }
    let mut cursor = start;
    while cursor < chars.len()
        && !chars[cursor].is_whitespace()
        && !matches!(chars[cursor], ',' | ';' | ')' | ']' | '}')
    {
        cursor += 1;
    }
    cursor
}

fn contains_supported_token_prefix(token: &str) -> bool {
    GITHUB_TOKEN_PREFIXES
        .iter()
        .any(|prefix| token.contains(prefix))
}

fn truncate_chars(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_owned();
    }
    let mut result: String = value.chars().take(max_chars.saturating_sub(1)).collect();
    result.push('…');
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(message: &str, error_code: Option<&str>) -> DiagnosticInput {
        DiagnosticInput {
            level: DiagnosticLevel::Error,
            component: DiagnosticComponent::Settings,
            operation: "settings.save".to_owned(),
            message: message.to_owned(),
            error_code: error_code.map(str::to_owned),
        }
    }

    #[test]
    fn sanitizes_tokens_paths_and_stack_traces() {
        let raw = "failed Bearer abc123 token=topsecret ghp_abcdef C:\\Users\\Alice\\secret.txt password=hunter2\n    at render (C:\\Users\\Alice\\app.tsx:10:2)\n    at main.js:1:1";
        let sanitized = sanitize_message(raw);
        assert!(!sanitized.contains("abc123"));
        assert!(!sanitized.contains("topsecret"));
        assert!(!sanitized.contains("ghp_"));
        assert!(!sanitized.contains("C:\\Users"));
        assert!(!sanitized.contains("render"));
        assert!(!sanitized.contains("main.js"));
        assert!(sanitized.contains("[REDACTED]"));
        assert!(sanitized.contains("[path]"));
    }

    #[test]
    fn truncates_long_messages() {
        let sanitized = sanitize_message(&"a".repeat(MAX_MESSAGE_LEN * 2));
        assert!(sanitized.chars().count() <= MAX_MESSAGE_LEN);
        assert!(sanitized.ends_with('…'));
    }

    #[test]
    fn redacts_authorization_header_and_assignment_variants() {
        let cases = [
            ("Authorization: Bearer fakeBearer123", "fakeBearer123"),
            ("authorization: basic fakeBasic123", "fakeBasic123"),
            ("AUTHORIZATION = bearer fakeEquals123", "fakeEquals123"),
            ("authorization=bearer fakeLower123", "fakeLower123"),
        ];
        for (raw, secret) in cases {
            let sanitized = sanitize_message(raw);
            assert!(!sanitized.contains(secret), "{raw} -> {sanitized}");
            assert!(sanitized.contains("[REDACTED]"), "{raw} -> {sanitized}");
        }
    }

    #[test]
    fn redacts_cookie_headers_with_multiple_cookies() {
        for raw in [
            "Cookie: session=fakeSessionValue; theme=fakeThemeValue; token=fakeCookieToken",
            "Set-Cookie: session=fakeSetCookieValue; Path=/; HttpOnly",
            "cookie: session=fakeLowerCookieValue",
        ] {
            let sanitized = sanitize_message(raw);
            assert!(
                !sanitized.contains("fakeSessionValue"),
                "{raw} -> {sanitized}"
            );
            assert!(
                !sanitized.contains("fakeSetCookieValue"),
                "{raw} -> {sanitized}"
            );
            assert!(
                !sanitized.contains("fakeThemeValue"),
                "{raw} -> {sanitized}"
            );
            assert!(
                !sanitized.contains("fakeCookieToken"),
                "{raw} -> {sanitized}"
            );
            assert!(
                !sanitized.contains("fakeLowerCookieValue"),
                "{raw} -> {sanitized}"
            );
            assert!(sanitized.contains("[REDACTED]"), "{raw} -> {sanitized}");
        }
    }

    #[test]
    fn redacts_sensitive_keys_with_colon_equals_and_spaces() {
        let cases = [
            ("token: fakeColonToken", "fakeColonToken"),
            ("token = fakeEqualsToken", "fakeEqualsToken"),
            ("api_key: fakeApiKey", "fakeApiKey"),
            ("PASSWORD : fakePassword", "fakePassword"),
            ("secret = fakeSecret", "fakeSecret"),
            ("access_token: fakeAccessToken", "fakeAccessToken"),
            ("refresh_token = fakeRefreshToken", "fakeRefreshToken"),
            ("my_api_key=fakeEmbeddedKey", "fakeEmbeddedKey"),
        ];
        for (raw, secret) in cases {
            let sanitized = sanitize_message(raw);
            assert!(!sanitized.contains(secret), "{raw} -> {sanitized}");
            assert!(sanitized.contains("[REDACTED]"), "{raw} -> {sanitized}");
        }
    }

    #[test]
    fn redacts_known_token_prefixes_and_multiple_secrets_in_mixed_text() {
        let raw = "failed login token: fakeMixedToken ghp_fakeGithubPat github_pat_fakeFinePat password = fakeMixedPassword gho_fakeO ghu_fakeU ghs_fakeS ghr_fakeR";
        let sanitized = sanitize_message(raw);
        for secret in [
            "fakeMixedToken",
            "ghp_fakeGithubPat",
            "github_pat_fakeFinePat",
            "fakeMixedPassword",
            "gho_fakeO",
            "ghu_fakeU",
            "ghs_fakeS",
            "ghr_fakeR",
        ] {
            assert!(!sanitized.contains(secret), "{raw} -> {sanitized}");
        }
        assert!(sanitized.contains("failed login"));
        assert!(sanitized.contains("[REDACTED]"));
    }

    #[test]
    fn redacts_windows_paths_with_spaces_quotes_brackets_and_separators() {
        let quoted = sanitize_message(
            r#"failed opening "C:\Users\Alice\My Documents\My File.txt" while loading"#,
        );
        assert!(!quoted.contains("C:\\Users"));
        assert!(!quoted.contains("My Documents"));
        assert!(!quoted.contains("My File"));
        assert!(quoted.contains("[path]"));
        assert!(quoted.contains("while loading"));

        let bracketed = sanitize_message(
            r#"failed opening (C:\Users\Alice\My Documents\My File.txt) while loading"#,
        );
        assert!(!bracketed.contains("C:\\Users"));
        assert!(!bracketed.contains("My Documents"));
        assert!(bracketed.contains("while loading"));

        let unquoted = sanitize_message(
            r#"failed C:\Users\Alice\My Documents\My File.txt raw tail C:\Users\Alice\Second File.txt"#,
        );
        assert!(!unquoted.contains("C:\\Users"));
        assert!(!unquoted.contains("My Documents"));
        assert!(!unquoted.contains("Second File"));
        assert!(unquoted.contains("[path]"));

        let unc = sanitize_message(r#"failed \\server\share\My Folder\file.txt"#);
        assert!(!unc.contains("server"));
        assert!(!unc.contains("My Folder"));
        assert!(unc.contains("[path]"));
    }

    #[test]
    fn preserves_safe_diagnostic_text() {
        let safe = "settings update completed with 3 warnings";
        assert_eq!(sanitize_message(safe), safe);
        let safe_colon = "render: completed in 25 ms";
        assert_eq!(sanitize_message(safe_colon), safe_colon);
        assert_eq!(
            sanitize_message("tokenizer initialized"),
            "tokenizer initialized"
        );
    }

    #[test]
    fn validates_operation_error_code_and_length() {
        let service = DiagnosticService::new();
        assert!(service.record(input("ok", None)).is_ok());
        assert_eq!(
            service
                .record(input("bad", Some("UNKNOWN_CODE")))
                .expect_err("unknown code")
                .code,
            codes::VALIDATION_ERROR
        );
        let mut bad_operation = input("ok", None);
        bad_operation.operation = "bad operation!".to_owned();
        assert_eq!(
            service.record(bad_operation).expect_err("bad op").code,
            codes::VALIDATION_ERROR
        );
        assert_eq!(
            service
                .record(input("", None))
                .expect_err("empty message")
                .code,
            codes::VALIDATION_ERROR
        );
        assert_eq!(
            service
                .record(input(&"x".repeat(MAX_RAW_MESSAGE_LEN + 1), None))
                .expect_err("too long")
                .code,
            codes::VALIDATION_ERROR
        );
    }

    #[test]
    fn rate_limits_within_window_and_resets_after_window() {
        let service = DiagnosticService::with_limits(2, Duration::from_secs(60));
        let start = Instant::now();
        assert!(service.record_at(input("one", None), start).is_ok());
        assert!(service.record_at(input("two", None), start).is_ok());
        let limited = service
            .record_at(input("three", None), start + Duration::from_secs(1))
            .expect_err("rate limited");
        assert_eq!(limited.code, codes::DIAGNOSTIC_RATE_LIMITED);
        assert_eq!(limited.category, ErrorCategory::Unavailable);
        assert!(service
            .record_at(input("four", None), start + Duration::from_secs(61))
            .is_ok());
    }
}
