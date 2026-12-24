pub use crate::application::git_process::GitExecutionProfile;
pub use crate::application::git_process::{
    DIFF_STDOUT_LIMIT, GIT_STDERR_LIMIT, GIT_TIMEOUT, LOCAL_WRITE_TIMEOUT, PROCESS_CLEANUP_TIMEOUT,
    REMOTE_WRITE_TIMEOUT,
};
// `MAX_PARALLEL_OPERATIONS` is owned by Application operation admission control.
pub use crate::application::operations::MAX_PARALLEL_OPERATIONS;

pub const UNTRACKED_FILE_LIMIT: usize = 1024 * 1024;
pub const MAX_DIFF_LINES: usize = 100_000;
/// Approved Stage 4.3 status stdout limit.
pub const STATUS_STDOUT_LIMIT: usize = 8 * 1024 * 1024;
pub const LOCAL_WRITE_SNAPSHOT_STDOUT_LIMIT: usize = 16 * 1024 * 1024;
pub const LOCAL_WRITE_WORKTREE_READ_CHUNK: usize = 64 * 1024;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approved_limits_match_stage_4_architecture_freeze() {
        assert_eq!(GIT_TIMEOUT, std::time::Duration::from_secs(10));
        assert_eq!(DIFF_STDOUT_LIMIT, 2 * 1024 * 1024);
        assert_eq!(GIT_STDERR_LIMIT, 64 * 1024);
        assert_eq!(UNTRACKED_FILE_LIMIT, 1024 * 1024);
        assert_eq!(MAX_DIFF_LINES, 100_000);
        assert_eq!(MAX_PARALLEL_OPERATIONS, 4);
        assert_eq!(STATUS_STDOUT_LIMIT, 8 * 1024 * 1024);
        assert_eq!(PROCESS_CLEANUP_TIMEOUT, std::time::Duration::from_secs(1));
        assert_eq!(GitExecutionProfile::ReadOnly.timeout(), GIT_TIMEOUT);
        assert_eq!(
            GitExecutionProfile::LocalWrite.timeout(),
            std::time::Duration::from_secs(60)
        );
        assert_eq!(
            GitExecutionProfile::RemoteWrite.timeout(),
            std::time::Duration::from_secs(120)
        );
    }
}
