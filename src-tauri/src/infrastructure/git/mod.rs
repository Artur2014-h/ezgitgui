pub mod adapter;
pub mod cancellation;
pub mod diff;
pub mod error;
pub mod git_command;
mod git_executable;
pub mod history;
#[cfg(windows)]
mod job_process;
pub mod limits;
pub mod local_write;
#[cfg(windows)]
use job_process::recover_named_job;
#[cfg(windows)]
#[allow(unused_imports)]
pub(crate) use job_process::{new_windows_job_launcher, ExpectedJobIdentity};

#[cfg(windows)]
pub(crate) struct WindowsLocalJobInspector;

#[cfg(windows)]
impl crate::application::recovery::LocalJobInspector for WindowsLocalJobInspector {
    fn inspect_owned_job(
        &self,
        target: &crate::application::recovery::LocalInspectionTarget,
        timeout: std::time::Duration,
    ) -> Result<crate::domain::recovery::ProcessConfirmation, String> {
        recover_named_job(
            ExpectedJobIdentity {
                job_name: &target.job_name,
                pid: target.pid,
                created_at: &target.created_at,
                session_id: target.session_id,
            },
            timeout,
            false,
        )
        .map_err(|error| error.to_string())
    }
}
mod path;
mod runner;
pub mod status;
pub mod untracked;

pub use adapter::CliGitChangesAdapter;
pub use cancellation::CancellationToken;
pub use diff::{parse_diff, DiffParseError, DiffParseErrorKind, ParsedDiff};
pub use error::{CleanupError, GitError, GitErrorKind, OutputStream};
pub use git_command::GitCommand;
pub use history::{
    parse_head_oid_output, parse_head_symbolic_output, parse_history_log_output,
    parse_local_refs_output, CliGitHistoryAdapter, HistoryParseError,
};
pub use local_write::CliLocalWriteAdapter;
pub use path::RepositoryRoot;
pub use runner::{GitOutput, GitRunner, RunOptions};
pub use status::{
    parse_status, ParsedStatus, StatusEntry, StatusKind, StatusParseError, StatusParseErrorKind,
};
pub use untracked::{synthetic_untracked_diff, UntrackedDiffError, UntrackedDiffErrorKind};
