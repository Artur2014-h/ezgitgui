use std::fmt;
use std::path::Path;

use crate::application::cancellation::CancellationToken;
use crate::application::git_ports::{
    ChangesError, ChangesErrorKind, CleanupFailure, CleanupFailureKind, GitHistoryPort,
};
use crate::application::ports::BoxFuture;
use crate::domain::changes::{DiffScope, RepoPath};
use crate::domain::history::{
    decode_history_text, parse_history_timestamp, CommitOid, HistoryCommit, HistoryModelError,
    LocalRef, LocalRefKind, LocalRefsSnapshot, MAX_COMMIT_BODY_BYTES, MAX_FULL_REF_BYTES,
    MAX_IDENTITY_BYTES, MAX_SUBJECT_BYTES,
};

use super::error::{CleanupError, GitError, GitErrorKind};
use super::git_command::GitCommand;
use super::limits::DIFF_STDOUT_LIMIT;
use super::path::RepositoryRoot;
use super::runner::{GitRunner, RunOptions};

/// Number of NUL-separated fields emitted by the fixed history log format.
const LOG_FIELD_COUNT: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryParseError {
    record_index: usize,
    reason: String,
}

impl HistoryParseError {
    fn new(record_index: usize, reason: impl Into<String>) -> Self {
        Self {
            record_index,
            reason: reason.into(),
        }
    }

    pub fn record_index(&self) -> usize {
        self.record_index
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl fmt::Display for HistoryParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "history record {} is invalid: {}",
            self.record_index, self.reason
        )
    }
}

impl std::error::Error for HistoryParseError {}

/// Parses `git for-each-ref` output for `refs/heads` and `refs/tags` only.
/// Only refs that peel to commits become history tips; tags pointing to
/// non-commit objects are omitted. Any malformed record fails the whole read.
pub fn parse_local_refs_output(output: &[u8]) -> Result<Vec<LocalRef>, HistoryParseError> {
    if output.is_empty() {
        return Ok(Vec::new());
    }
    if !output.ends_with(b"\n") {
        return Err(HistoryParseError::new(
            0,
            "ref output must terminate with a newline",
        ));
    }
    let body = &output[..output.len() - 1];
    let mut refs = Vec::new();
    for (record_index, line) in body.split(|byte| *byte == b'\n').enumerate() {
        if line.is_empty() {
            return Err(HistoryParseError::new(record_index, "empty ref record"));
        }
        let fields: Vec<&[u8]> = line.split(|byte| *byte == 0).collect();
        if fields.len() != 5 {
            return Err(HistoryParseError::new(
                record_index,
                "ref record must contain exactly five NUL-separated fields",
            ));
        }
        let full_name = decode_history_text(
            fields[0],
            MAX_FULL_REF_BYTES,
            HistoryModelError::InvalidRefName,
        )
        .map_err(|error| HistoryParseError::new(record_index, error.to_string()))?;
        let (kind, _) = LocalRefKind::from_full_name(&full_name)
            .map_err(|error| HistoryParseError::new(record_index, error.to_string()))?;
        let object_name = decode_single_line(fields[1])
            .and_then(|value| {
                CommitOid::parse(value)
                    .map_err(|error| HistoryParseError::new(record_index, error.to_string()))
            })
            .map_err(|error| HistoryParseError::new(record_index, error.reason))?;
        let object_type = fields[2];
        let peeled_name = fields[3];
        let peeled_type = fields[4];

        let target = match kind {
            LocalRefKind::Branch => {
                if object_type != b"commit" || !peeled_name.is_empty() || !peeled_type.is_empty() {
                    return Err(HistoryParseError::new(
                        record_index,
                        "local branch ref must point directly to a commit",
                    ));
                }
                object_name
            }
            LocalRefKind::Tag => match object_type {
                b"commit" => {
                    if !peeled_name.is_empty() || !peeled_type.is_empty() {
                        return Err(HistoryParseError::new(
                            record_index,
                            "lightweight tag must not report peeled target fields",
                        ));
                    }
                    object_name
                }
                b"tag" => {
                    if peeled_type != b"commit" {
                        // Tags to trees/blobs or unpeeled non-commit targets are
                        // valid Git refs but cannot be history tips.
                        continue;
                    }
                    let peeled = decode_single_line(peeled_name)
                        .map_err(|error| HistoryParseError::new(record_index, error.reason))?;
                    CommitOid::parse(peeled)
                        .map_err(|error| HistoryParseError::new(record_index, error.to_string()))?
                }
                b"blob" | b"tree" => continue,
                _ => {
                    return Err(HistoryParseError::new(
                        record_index,
                        "unknown local ref object type",
                    ));
                }
            },
        };
        let local_ref = LocalRef::new(full_name, kind, target)
            .map_err(|error| HistoryParseError::new(record_index, error.to_string()))?;
        refs.push(local_ref);
    }
    Ok(refs)
}

fn decode_single_line(bytes: &[u8]) -> Result<&str, HistoryParseError> {
    let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
    let value = std::str::from_utf8(bytes)
        .map_err(|_| HistoryParseError::new(0, "expected UTF-8 single-line value"))?;
    if value.contains('\n') || value.contains('\r') {
        return Err(HistoryParseError::new(0, "expected a single-line value"));
    }
    Ok(value)
}

pub fn parse_head_symbolic_output(output: &[u8]) -> Result<Option<String>, HistoryParseError> {
    if output.is_empty() {
        return Ok(None);
    }
    let body = output
        .strip_suffix(b"\n")
        .ok_or_else(|| HistoryParseError::new(0, "symbolic HEAD output missing newline"))?;
    let text = decode_single_line(body)?;
    if text.is_empty() {
        return Err(HistoryParseError::new(0, "symbolic HEAD output is empty"));
    }
    Ok(Some(text.to_owned()))
}

pub fn parse_head_oid_output(output: &[u8]) -> Result<Option<CommitOid>, HistoryParseError> {
    if output.is_empty() {
        return Ok(None);
    }
    let body = output
        .strip_suffix(b"\n")
        .ok_or_else(|| HistoryParseError::new(0, "HEAD object id output missing newline"))?;
    let text = decode_single_line(body)?;
    CommitOid::parse(text)
        .map(Some)
        .map_err(|error| HistoryParseError::new(0, error.to_string()))
}

/// Strictly parses the fixed `git log -z` history output. Every record must
/// have the exact ten fields (including the bounded commit body); malformed
/// output fails the whole page with no partial result.
pub fn parse_history_log_output(output: &[u8]) -> Result<Vec<HistoryCommit>, HistoryParseError> {
    if output.is_empty() {
        return Ok(Vec::new());
    }
    if !output.ends_with(&[0]) {
        return Err(HistoryParseError::new(
            0,
            "history log output must terminate with NUL",
        ));
    }
    let body = &output[..output.len() - 1];
    let fields: Vec<&[u8]> = body.split(|byte| *byte == 0).collect();
    if !fields.len().is_multiple_of(LOG_FIELD_COUNT) {
        return Err(HistoryParseError::new(
            fields.len() / LOG_FIELD_COUNT,
            "history record field count is not aligned",
        ));
    }

    let (records, _) = fields.as_chunks::<LOG_FIELD_COUNT>();
    let mut commits = Vec::with_capacity(records.len());
    for (record_index, record) in records.iter().enumerate() {
        let oid = parse_oid_field(record[0], record_index, "commit object id")?;
        let parents = parse_parents_field(record[1], &oid, record_index)?;
        let author_name =
            decode_text_field(record[2], MAX_IDENTITY_BYTES, record_index, "author name")?;
        let author_email =
            decode_text_field(record[3], MAX_IDENTITY_BYTES, record_index, "author email")?;
        let author_timestamp = parse_history_timestamp(record[4])
            .map_err(|error| HistoryParseError::new(record_index, error.to_string()))?;
        let committer_name = decode_text_field(
            record[5],
            MAX_IDENTITY_BYTES,
            record_index,
            "committer name",
        )?;
        let committer_email = decode_text_field(
            record[6],
            MAX_IDENTITY_BYTES,
            record_index,
            "committer email",
        )?;
        let committer_timestamp = parse_history_timestamp(record[7])
            .map_err(|error| HistoryParseError::new(record_index, error.to_string()))?;
        let subject =
            decode_text_field(record[8], MAX_SUBJECT_BYTES, record_index, "commit subject")?;
        let body = decode_text_field(
            record[9],
            MAX_COMMIT_BODY_BYTES,
            record_index,
            "commit body",
        )?;

        let commit = HistoryCommit::new(
            oid,
            parents,
            author_name,
            author_email,
            author_timestamp,
            committer_name,
            committer_email,
            committer_timestamp,
            subject,
        )
        .and_then(|commit| commit.with_body(body))
        .map_err(|error| HistoryParseError::new(record_index, error.to_string()))?;
        commits.push(commit);
    }
    Ok(commits)
}

fn parse_oid_field(
    bytes: &[u8],
    record_index: usize,
    label: &str,
) -> Result<CommitOid, HistoryParseError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| HistoryParseError::new(record_index, format!("{label} is not UTF-8")))?;
    CommitOid::parse(text)
        .map_err(|_| HistoryParseError::new(record_index, format!("{label} is invalid")))
}

fn parse_parents_field(
    bytes: &[u8],
    oid: &CommitOid,
    record_index: usize,
) -> Result<Vec<CommitOid>, HistoryParseError> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let mut parents = Vec::new();
    for token in bytes.split(|byte| *byte == b' ') {
        if token.is_empty() {
            return Err(HistoryParseError::new(
                record_index,
                "parent list contains an empty token",
            ));
        }
        let parent = parse_oid_field(token, record_index, "parent object id")?;
        if parent.len() != oid.len() {
            return Err(HistoryParseError::new(
                record_index,
                "parent object id length differs from commit object id",
            ));
        }
        parents.push(parent);
    }
    Ok(parents)
}

fn decode_text_field(
    bytes: &[u8],
    limit: usize,
    record_index: usize,
    label: &str,
) -> Result<String, HistoryParseError> {
    decode_history_text(bytes, limit, HistoryModelError::InvalidSubject).map_err(|_| {
        HistoryParseError::new(record_index, format!("{label} is invalid or too large"))
    })
}

/// Read-only local history adapter built on the typed `GitCommand` and
/// `GitRunner` pipeline. Admission control stays in Application's
/// `OperationRegistry`; this adapter has no second limiter.
#[derive(Debug, Default, Clone)]
pub struct CliGitHistoryAdapter;

impl CliGitHistoryAdapter {
    pub fn new() -> Self {
        Self
    }
}

impl GitHistoryPort for CliGitHistoryAdapter {
    fn read_refs<'a>(
        &'a self,
        repository_path: &'a Path,
        cancellation: CancellationToken,
    ) -> BoxFuture<'a, Result<LocalRefsSnapshot, ChangesError>> {
        let repository_path = repository_path.to_path_buf();
        Box::pin(async move {
            if cancellation.is_cancelled() {
                return Err(ChangesError::cancelled());
            }
            let run_token = cancellation.clone();
            let result = tokio::task::spawn_blocking(move || {
                read_refs_blocking(&repository_path, &run_token)
            })
            .await;
            finish_async_result(result, &cancellation)
        })
    }

    fn read_commits<'a>(
        &'a self,
        repository_path: &'a Path,
        tips: &'a [CommitOid],
        max_count: usize,
        path: Option<&'a RepoPath>,
        cancellation: CancellationToken,
    ) -> BoxFuture<'a, Result<Vec<HistoryCommit>, ChangesError>> {
        let repository_path = repository_path.to_path_buf();
        let tips = tips.to_vec();
        let path = path.cloned();
        Box::pin(async move {
            if cancellation.is_cancelled() {
                return Err(ChangesError::cancelled());
            }
            let run_token = cancellation.clone();
            let result = tokio::task::spawn_blocking(move || {
                read_commits_blocking(
                    &repository_path,
                    &tips,
                    max_count,
                    path.as_ref(),
                    &run_token,
                )
            })
            .await;
            finish_async_result(result, &cancellation)
        })
    }

    fn read_commit_diff<'a>(
        &'a self,
        repository_path: &'a Path,
        parent: Option<&'a CommitOid>,
        commit: &'a CommitOid,
        cancellation: CancellationToken,
    ) -> BoxFuture<'a, Result<Vec<crate::domain::changes::FileDiff>, ChangesError>> {
        let repository_path = repository_path.to_path_buf();
        let parent = parent.cloned();
        let commit = commit.clone();
        Box::pin(async move {
            if cancellation.is_cancelled() {
                return Err(ChangesError::cancelled());
            }
            let run_token = cancellation.clone();
            let result = tokio::task::spawn_blocking(move || {
                read_commit_diff_blocking(&repository_path, parent.as_ref(), &commit, &run_token)
            })
            .await;
            finish_async_result(result, &cancellation)
        })
    }
}

fn finish_async_result<T>(
    result: Result<Result<T, ChangesError>, tokio::task::JoinError>,
    cancellation: &CancellationToken,
) -> Result<T, ChangesError> {
    match result {
        Ok(Ok(_)) if cancellation.is_cancelled() => Err(ChangesError::cancelled()),
        Ok(inner) => inner,
        Err(error) => {
            let reason = if error.is_panic() {
                "git history task panicked"
            } else {
                "git history task was cancelled by runtime"
            };
            Err(ChangesError::new(ChangesErrorKind::Internal {
                reason: reason.to_owned(),
            }))
        }
    }
}

fn read_refs_blocking(
    repository_path: &Path,
    cancellation: &CancellationToken,
) -> Result<LocalRefsSnapshot, ChangesError> {
    if cancellation.is_cancelled() {
        return Err(ChangesError::cancelled());
    }
    let repository = RepositoryRoot::new(repository_path).map_err(map_history_git_error)?;
    let options = RunOptions::new()
        .with_stdout_limit(DIFF_STDOUT_LIMIT)
        .with_cancellation(cancellation.clone());

    let head_branch = match GitRunner::run(&GitCommand::local_symbolic_head(&repository), &options)
    {
        Ok(output) => {
            let parsed = parse_head_symbolic_output(&output.stdout).map_err(map_parse_error)?;
            match parsed {
                Some(full_name) => match full_name.strip_prefix("refs/heads/") {
                    Some(short) => Some(
                        crate::domain::history::LocalRefName::parse(short).map_err(|error| {
                            ChangesError::new(ChangesErrorKind::HistoryParse {
                                record_index: 0,
                                reason: error.to_string(),
                            })
                        })?,
                    ),
                    None => {
                        return Err(ChangesError::new(ChangesErrorKind::HistoryParse {
                            record_index: 0,
                            reason: "symbolic HEAD is not a local branch".to_owned(),
                        }));
                    }
                },
                None => None,
            }
        }
        Err(error) if is_expected_nonzero(&error) => None,
        Err(error) => return Err(map_history_git_error(error)),
    };

    let head_oid = match GitRunner::run(&GitCommand::local_head_oid(&repository), &options) {
        Ok(output) => parse_head_oid_output(&output.stdout).map_err(map_parse_error)?,
        Err(error) if is_expected_nonzero(&error) => None,
        Err(error) => return Err(map_history_git_error(error)),
    };

    let refs_output = GitRunner::run(&GitCommand::local_local_refs(&repository), &options)
        .map_err(map_history_git_error)?;
    let refs = parse_local_refs_output(&refs_output.stdout).map_err(map_parse_error)?;
    if cancellation.is_cancelled() {
        return Err(ChangesError::cancelled());
    }
    LocalRefsSnapshot::new(head_oid, head_branch, refs).map_err(|error| match error {
        HistoryModelError::TooManyRefs { limit } => {
            ChangesError::new(ChangesErrorKind::HistoryTooManyRefs { limit })
        }
        other => ChangesError::new(ChangesErrorKind::HistoryParse {
            record_index: 0,
            reason: other.to_string(),
        }),
    })
}

fn read_commits_blocking(
    repository_path: &Path,
    tips: &[CommitOid],
    max_count: usize,
    path: Option<&RepoPath>,
    cancellation: &CancellationToken,
) -> Result<Vec<HistoryCommit>, ChangesError> {
    if cancellation.is_cancelled() {
        return Err(ChangesError::cancelled());
    }
    if tips.is_empty() {
        return Err(ChangesError::history_request_invalid(
            "history log requires at least one tip",
        ));
    }
    let repository = RepositoryRoot::new(repository_path).map_err(map_history_git_error)?;
    let command = GitCommand::local_history_log(&repository, tips, max_count, path)
        .map_err(map_history_git_error)?;
    let options = RunOptions::new()
        .with_stdout_limit(DIFF_STDOUT_LIMIT)
        .with_cancellation(cancellation.clone());
    let output = GitRunner::run(&command, &options).map_err(map_history_git_error)?;
    let commits = parse_history_log_output(&output.stdout).map_err(map_parse_error)?;
    if cancellation.is_cancelled() {
        return Err(ChangesError::cancelled());
    }
    Ok(commits)
}

fn read_commit_diff_blocking(
    repository_path: &Path,
    parent: Option<&CommitOid>,
    commit: &CommitOid,
    cancellation: &CancellationToken,
) -> Result<Vec<crate::domain::changes::FileDiff>, ChangesError> {
    if cancellation.is_cancelled() {
        return Err(ChangesError::cancelled());
    }
    let repository = RepositoryRoot::new(repository_path).map_err(map_history_git_error)?;
    let command = GitCommand::local_commit_diff(&repository, parent, commit)
        .map_err(map_history_git_error)?;
    let options = RunOptions::new()
        .with_stdout_limit(DIFF_STDOUT_LIMIT)
        .with_cancellation(cancellation.clone());
    let output = GitRunner::run(&command, &options).map_err(map_history_git_error)?;
    let parsed = super::diff::parse_diff(&output.stdout, DiffScope::Unstaged)
        .map_err(map_commit_diff_parse_error)?;
    if cancellation.is_cancelled() {
        return Err(ChangesError::cancelled());
    }
    Ok(parsed.into_files())
}

fn map_commit_diff_parse_error(error: super::diff::DiffParseError) -> ChangesError {
    ChangesError::new(ChangesErrorKind::DiffParse {
        line: error.line(),
        file_index: error.file_index(),
        reason: error.kind().to_string(),
    })
}

fn is_expected_nonzero(error: &GitError) -> bool {
    matches!(error.kind(), GitErrorKind::NonZeroExit { .. })
}

fn map_parse_error(error: HistoryParseError) -> ChangesError {
    ChangesError::new(ChangesErrorKind::HistoryParse {
        record_index: error.record_index(),
        reason: error.reason().to_owned(),
    })
}

fn map_history_git_error(error: GitError) -> ChangesError {
    let cleanup_failures = error
        .cleanup_errors()
        .iter()
        .map(|cleanup| {
            let kind = match cleanup {
                CleanupError::KillFailed(_) => CleanupFailureKind::KillFailed,
                CleanupError::WaitFailed(_) => CleanupFailureKind::WaitFailed,
                CleanupError::WaitTimedOut(_) => CleanupFailureKind::WaitTimedOut,
                CleanupError::ReaderJoinFailed { .. } => CleanupFailureKind::ReaderJoinFailed,
                CleanupError::ReaderJoinTimedOut { .. } => CleanupFailureKind::ReaderJoinTimedOut,
                CleanupError::ReaderFailed { .. } => CleanupFailureKind::ReaderFailed,
            };
            CleanupFailure::new(kind, cleanup.to_string())
        })
        .collect();
    let kind = match error.kind() {
        GitErrorKind::CommandConfiguration(message) => ChangesErrorKind::HistoryRequestInvalid {
            reason: message.clone(),
        },
        GitErrorKind::RepositoryNotFound => ChangesErrorKind::RepositoryNotFound,
        GitErrorKind::InvalidRepository(message) => ChangesErrorKind::InvalidRepository {
            reason: message.clone(),
        },
        GitErrorKind::PathInvalid(message) => ChangesErrorKind::InvalidPath {
            reason: message.clone(),
        },
        GitErrorKind::ExecutableNotFound => ChangesErrorKind::GitExecutableNotFound,
        GitErrorKind::SpawnFailed(message) => ChangesErrorKind::GitExecutionFailed {
            reason: message.clone(),
        },
        GitErrorKind::NonZeroExit { code, .. } => {
            ChangesErrorKind::GitCommandFailed { code: *code }
        }
        GitErrorKind::Timeout { timeout } => ChangesErrorKind::GitTimeout { timeout: *timeout },
        GitErrorKind::Cancelled => ChangesErrorKind::Cancelled,
        GitErrorKind::StdoutLimitExceeded { limit } => {
            ChangesErrorKind::HistoryOutputTooLarge { limit: *limit }
        }
        GitErrorKind::StderrLimitExceeded { limit } => {
            ChangesErrorKind::GitOutputLimitExceeded { limit: *limit }
        }
        GitErrorKind::StreamReadFailed { stream, message } => {
            ChangesErrorKind::GitExecutionFailed {
                reason: format!("{stream} read failed: {message}"),
            }
        }
        GitErrorKind::ProcessKillFailed(message) => ChangesErrorKind::GitExecutionFailed {
            reason: format!("process kill failed: {message}"),
        },
        GitErrorKind::ProcessWaitFailed(message) => ChangesErrorKind::GitExecutionFailed {
            reason: format!("process wait failed: {message}"),
        },
    };
    ChangesError::new(kind).with_cleanup(cleanup_failures)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::history::MAX_SUBJECT_BYTES;

    fn oid(ch: char, len: usize) -> String {
        std::iter::repeat_n(ch, len).collect()
    }

    fn record(fields: &[&str]) -> Vec<u8> {
        let mut output = Vec::new();
        for (index, field) in fields.iter().enumerate() {
            if index > 0 {
                output.push(0);
            }
            output.extend_from_slice(field.as_bytes());
        }
        output.push(0);
        output
    }

    #[test]
    fn parses_lightweight_branch_and_annotated_tag_refs() {
        let target = oid('a', 40);
        let tag_object = oid('b', 40);
        let output = format!(
            "refs/heads/main\0{target}\0commit\0\0\nrefs/tags/light\0{target}\0commit\0\0\nrefs/tags/v1\0{tag_object}\0tag\0{target}\0commit\n"
        );
        let refs = parse_local_refs_output(output.as_bytes()).expect("refs");
        assert_eq!(refs.len(), 3);
        assert_eq!(refs[0].full_name(), "refs/heads/main");
        assert_eq!(refs[0].kind(), LocalRefKind::Branch);
        assert_eq!(refs[1].short_name().as_str(), "light");
        assert_eq!(refs[2].short_name().as_str(), "v1");
        assert_eq!(refs[2].target_oid().as_str(), target);
        assert_eq!(refs[2].kind(), LocalRefKind::Tag);
    }

    #[test]
    fn skips_non_commit_tags_and_rejects_malformed_ref_records() {
        let target = oid('a', 40);
        let blob = oid('c', 40);
        let output = format!(
            "refs/tags/blob-tag\0{blob}\0blob\0\0\nrefs/tags/tree-tag\0{blob}\0tag\0{blob}\0tree\n"
        );
        assert!(parse_local_refs_output(output.as_bytes())
            .expect("non-commit tags skipped")
            .is_empty());

        for invalid in [
            format!("refs/heads/main\0{target}\0commit\0\0"),
            format!("refs/heads/main\0{target}\0tag\0target\0commit\n"),
            format!("refs/remotes/origin/main\0{target}\0commit\0\0\n"),
            format!("refs/heads/main\0{nope}\0commit\0\0\n", nope = oid('z', 40)),
            format!("refs/heads/main\0{target}\0commit\0{target}\0commit\n"),
            format!("refs/heads/main\0{target}\0commit\0\0\n\n"),
        ] {
            assert!(
                parse_local_refs_output(invalid.as_bytes()).is_err(),
                "{invalid:?}"
            );
        }

        let duplicate = format!(
            "refs/heads/main\0{target}\0commit\0\0\nrefs/heads/main\0{target}\0commit\0\0\n"
        );
        let refs = parse_local_refs_output(duplicate.as_bytes()).expect("duplicate parse");
        assert_eq!(
            refs.len(),
            2,
            "duplicate ref names are rejected at snapshot level"
        );
    }

    #[test]
    fn parses_head_outputs_strictly() {
        assert_eq!(
            parse_head_symbolic_output(b"refs/heads/main\n").expect("symbolic"),
            Some("refs/heads/main".to_owned())
        );
        assert_eq!(parse_head_symbolic_output(b"").expect("detached"), None);
        assert!(parse_head_symbolic_output(b"refs/heads/main").is_err());
        assert!(parse_head_symbolic_output(b"refs/heads/main\n\n").is_err());
        assert_eq!(
            parse_head_oid_output(format!("{}\n", oid('a', 40)).as_bytes())
                .expect("oid")
                .expect("some")
                .as_str(),
            oid('a', 40)
        );
        assert_eq!(parse_head_oid_output(b"").expect("unborn"), None);
        assert!(parse_head_oid_output(b"short\n").is_err());
    }

    #[test]
    fn parses_log_records_with_optional_parents_and_empty_fields() {
        let c1 = oid('a', 40);
        let c2 = oid('b', 40);
        let c3 = oid('c', 40);
        let mut output = Vec::new();
        output.extend(record(&[
            &c2,
            &c1,
            "Alice",
            "alice@example.com",
            "1700000000",
            "Alice",
            "alice@example.com",
            "1700000001",
            "second subject",
            "second body\n\ndetails",
        ]));
        output.extend(record(&[
            &c1,
            "",
            "",
            "",
            "0",
            "Bob",
            "bob@example.com",
            "1700000002",
            "first",
            "",
        ]));
        output.extend(record(&[
            &c3,
            &format!("{c1} {c2}"),
            "Alice",
            "alice@example.com",
            "-5",
            "Alice",
            "alice@example.com",
            "5",
            "",
            "",
        ]));
        let commits = parse_history_log_output(&output).expect("log");
        assert_eq!(commits.len(), 3);
        assert_eq!(commits[0].oid().as_str(), c2);
        assert_eq!(commits[0].parents().len(), 1);
        assert_eq!(commits[0].body(), "second body\n\ndetails");
        assert_eq!(commits[1].parents().len(), 0);
        assert_eq!(commits[1].author_name(), "");
        assert_eq!(commits[1].body(), "");
        assert_eq!(commits[2].parents().len(), 2);
        assert_eq!(commits[2].author_timestamp(), -5);
        assert_eq!(commits[2].subject(), "");
    }

    #[test]
    fn replaces_invalid_utf8_and_rejects_truncation_and_bad_alignment() {
        let c = oid('a', 40);
        let mut output = Vec::new();
        output.extend_from_slice(c.as_bytes());
        output.push(0);
        output.push(0);
        output.extend_from_slice(b"Al\xffce");
        output.push(0);
        output.extend_from_slice(b"a@b");
        output.push(0);
        output.extend_from_slice(b"1");
        output.push(0);
        output.extend_from_slice(b"A");
        output.push(0);
        output.extend_from_slice(b"a@b");
        output.push(0);
        output.extend_from_slice(b"2");
        output.push(0);
        output.extend_from_slice(b"sub");
        output.push(0);
        output.extend_from_slice(b"bo\xffdy");
        output.push(0);
        let commits = parse_history_log_output(&output).expect("lossy decode");
        assert_eq!(commits[0].author_name(), "Al\u{fffd}ce");
        assert_eq!(commits[0].body(), "bo\u{fffd}dy");

        let over_subject = format!(
            "{c}\0\0A\0a@b\01\0A\0a@b\02\0{}\0\0",
            "s".repeat(MAX_SUBJECT_BYTES + 1)
        );
        assert!(parse_history_log_output(over_subject.as_bytes()).is_err());
        let over_body = format!(
            "{c}\0\0A\0a@b\01\0A\0a@b\02\0subject\0{}\0",
            "b".repeat(MAX_COMMIT_BODY_BYTES + 1)
        );
        assert!(parse_history_log_output(over_body.as_bytes()).is_err());

        let missing_nul = format!("{c}\0\0A\0a@b\01\0A\0a@b\02\0subject\0body");
        assert!(parse_history_log_output(missing_nul.as_bytes()).is_err());
        assert!(parse_history_log_output(b"\0").is_err());
        let extra_fields = format!("{c}\0\0A\0a@b\01\0A\0a@b\02\0subject\0body\0extra\0");
        assert!(parse_history_log_output(extra_fields.as_bytes()).is_err());

        let bad_parent = format!(
            "{c}\0{a}\0A\0a@b\01\0A\0a@b\02\0subject\0\0",
            a = oid('b', 64)
        );
        assert!(parse_history_log_output(bad_parent.as_bytes()).is_err());
        let double_space = format!(
            "{c}\0{a} 0\0A\0a@b\01\0A\0a@b\02\0subject\0\0",
            a = oid('b', 40)
        );
        assert!(parse_history_log_output(double_space.as_bytes()).is_err());
        let bad_timestamp = format!("{c}\0\0A\0a@b\0+1\0A\0a@b\02\0subject\0\0");
        assert!(parse_history_log_output(bad_timestamp.as_bytes()).is_err());
    }

    #[test]
    fn pre_cancelled_request_returns_cancelled_without_git() {
        let token = CancellationToken::new();
        token.cancel();
        let error = read_refs_blocking(Path::new("missing"), &token).expect_err("cancelled");
        assert!(error.is_cancelled());
        let error = read_commits_blocking(Path::new("missing"), &[], 10, None, &token)
            .expect_err("cancelled");
        assert!(error.is_cancelled());
    }
}
