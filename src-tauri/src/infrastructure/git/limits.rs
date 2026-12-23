use std::time::Duration;

/// Approved Stage 4 limits. Keep these centralized; do not duplicate magic
/// numbers in parser/adapter code.
// `MAX_PARALLEL_OPERATIONS` is owned by Application operation admission control.
pub use crate::application::operations::MAX_PARALLEL_OPERATIONS;

pub const GIT_TIMEOUT: Duration = Duration::from_secs(10);
pub const DIFF_STDOUT_LIMIT: usize = 2 * 1024 * 1024;
pub const GIT_STDERR_LIMIT: usize = 64 * 1024;
pub const UNTRACKED_FILE_LIMIT: usize = 1024 * 1024;
pub const MAX_DIFF_LINES: usize = 100_000;

/// Approved Stage 4.3 status stdout limit.
pub const STATUS_STDOUT_LIMIT: usize = 8 * 1024 * 1024;

/// Approved bounded cleanup policy after kill/exit.
pub const PROCESS_CLEANUP_TIMEOUT: Duration = Duration::from_secs(1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approved_limits_match_stage_4_architecture_freeze() {
        assert_eq!(GIT_TIMEOUT, Duration::from_secs(10));
        assert_eq!(DIFF_STDOUT_LIMIT, 2 * 1024 * 1024);
        assert_eq!(GIT_STDERR_LIMIT, 64 * 1024);
        assert_eq!(UNTRACKED_FILE_LIMIT, 1024 * 1024);
        assert_eq!(MAX_DIFF_LINES, 100_000);
        assert_eq!(MAX_PARALLEL_OPERATIONS, 4);
        assert_eq!(STATUS_STDOUT_LIMIT, 8 * 1024 * 1024);
        assert_eq!(PROCESS_CLEANUP_TIMEOUT, Duration::from_secs(1));
    }
}
