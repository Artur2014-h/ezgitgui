pub mod adapter;
pub mod cancellation;
pub mod diff;
pub mod error;
mod git_command;
mod git_executable;
pub mod limits;
mod path;
mod runner;
pub mod status;
pub mod untracked;

pub use adapter::CliGitChangesAdapter;
pub use cancellation::CancellationToken;
pub use diff::{parse_diff, DiffParseError, DiffParseErrorKind, ParsedDiff};
pub use error::{CleanupError, GitError, GitErrorKind, OutputStream};
pub use git_command::GitCommand;
pub use path::RepositoryRoot;
pub use runner::{GitOutput, GitRunner, RunOptions};
pub use status::{
    parse_status, ParsedStatus, StatusEntry, StatusKind, StatusParseError, StatusParseErrorKind,
};
pub use untracked::{synthetic_untracked_diff, UntrackedDiffError, UntrackedDiffErrorKind};
