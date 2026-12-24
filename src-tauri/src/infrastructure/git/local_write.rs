use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::application::git_process::{GitExecutionProfile, GitProcessSpec};
use crate::application::local_write::{
    CommitMetadata, IndexEntryRecord, LocalWriteError, LocalWriteGitPort, RepositoryKeys,
    ResolvedRepository, SelectedPathSnapshot, SnapshotData, WorktreeDigest,
};
use crate::domain::changes::{ChangeStatus, RepoPath};
use crate::domain::local_write::LocalWriteKind;
use crate::infrastructure::git::error::{GitError, GitErrorKind};
use crate::infrastructure::git::git_command::GitCommand;
use crate::infrastructure::git::git_executable::GitExecutable as InfraGitExecutable;
use crate::infrastructure::git::limits::{
    LOCAL_WRITE_SNAPSHOT_STDOUT_LIMIT, LOCAL_WRITE_WORKTREE_READ_CHUNK, STATUS_STDOUT_LIMIT,
};
use crate::infrastructure::git::path::RepositoryRoot;
use crate::infrastructure::git::runner::{GitRunner, RunOptions};
use crate::infrastructure::git::status::parse_status;

#[derive(Debug, Clone, Copy, Default)]
pub struct CliLocalWriteAdapter;

impl CliLocalWriteAdapter {
    pub fn new() -> Self {
        Self
    }
}

impl crate::application::local_write::LocalWriteInspectionPort for CliLocalWriteAdapter {
    fn resolve_repository(&self, path: &Path) -> Result<ResolvedRepository, LocalWriteError> {
        <Self as LocalWriteGitPort>::resolve_repository(self, path)
    }

    fn capture_snapshot(
        &self,
        repository: &ResolvedRepository,
        paths: &[String],
    ) -> Result<SnapshotData, LocalWriteError> {
        <Self as LocalWriteGitPort>::capture_snapshot(self, repository, paths)
    }
}

impl LocalWriteGitPort for CliLocalWriteAdapter {
    fn resolve_repository(&self, path: &Path) -> Result<ResolvedRepository, LocalWriteError> {
        let root = RepositoryRoot::new(path)
            .map_err(|error| LocalWriteError::repository_invalid(error.to_string()))?;
        let inside = run_read(
            &GitCommand::local_is_inside_work_tree(&root),
            LOCAL_WRITE_SNAPSHOT_STDOUT_LIMIT,
        )
        .map_err(|error| LocalWriteError::repository_invalid(error.to_string()))?;
        if String::from_utf8_lossy(&inside).trim() != "true" {
            return Err(LocalWriteError::repository_invalid(
                "path is not inside a Git work tree",
            ));
        }
        let top = run_read(
            &GitCommand::local_toplevel(&root),
            LOCAL_WRITE_SNAPSHOT_STDOUT_LIMIT,
        )
        .map_err(|error| LocalWriteError::repository_invalid(error.to_string()))?;
        let top_text = utf8_trim(&top).map_err(LocalWriteError::repository_invalid)?;
        let top_path = fs::canonicalize(PathBuf::from(top_text))
            .map_err(|error| LocalWriteError::repository_invalid(error.to_string()))?;
        if top_path != root.as_path() {
            return Err(LocalWriteError::repository_invalid(
                "repository root does not match Git work tree top-level",
            ));
        }
        let git_dir_raw = run_read(
            &GitCommand::local_absolute_git_dir(&root),
            LOCAL_WRITE_SNAPSHOT_STDOUT_LIMIT,
        )
        .map_err(|error| LocalWriteError::repository_invalid(error.to_string()))?;
        let git_dir_text = utf8_trim(&git_dir_raw).map_err(LocalWriteError::repository_invalid)?;
        let git_dir = fs::canonicalize(PathBuf::from(git_dir_text))
            .map_err(|error| LocalWriteError::repository_invalid(error.to_string()))?;
        let common_raw = run_read(
            &GitCommand::local_git_common_dir(&root),
            LOCAL_WRITE_SNAPSHOT_STDOUT_LIMIT,
        )
        .map_err(|error| LocalWriteError::repository_invalid(error.to_string()))?;
        let common_text = utf8_trim(&common_raw).map_err(LocalWriteError::repository_invalid)?;
        let common_candidate = PathBuf::from(common_text);
        let common_joined = if common_candidate.is_absolute() {
            common_candidate
        } else {
            root.as_path().join(common_candidate)
        };
        let common_dir = fs::canonicalize(common_joined)
            .map_err(|error| LocalWriteError::repository_invalid(error.to_string()))?;
        let repository_key = path_key("repository-common-dir", &common_dir);
        let worktree_key = path_key("worktree-root", root.as_path());
        Ok(ResolvedRepository {
            keys: RepositoryKeys {
                repository_key,
                worktree_key,
            },
            worktree_root: root.as_path().to_path_buf(),
            git_dir,
            common_dir,
        })
    }

    fn capture_snapshot(
        &self,
        repository: &ResolvedRepository,
        paths: &[String],
    ) -> Result<SnapshotData, LocalWriteError> {
        let root = RepositoryRoot::new(&repository.worktree_root)
            .map_err(|error| LocalWriteError::snapshot_unavailable(error.to_string()))?;
        let status_output = run_read_with_limit(&GitCommand::status(&root), STATUS_STDOUT_LIMIT)
            .map_err(|error| LocalWriteError::snapshot_unavailable(error.to_string()))?;
        let parsed_status = parse_status(&status_output)
            .map_err(|error| LocalWriteError::snapshot_unavailable(error.to_string()))?;
        let mut status_map: std::collections::BTreeMap<String, (String, String)> =
            std::collections::BTreeMap::new();
        for entry in parsed_status.entries() {
            let path = entry.try_path().map_err(|_| {
                LocalWriteError::snapshot_unavailable("status path is not valid UTF-8")
            })?;
            let key = path.as_str().to_owned();
            status_map.insert(
                key,
                (
                    status_name(entry.index_status()),
                    status_name(entry.worktree_status()),
                ),
            );
            if let Ok(Some(original)) = entry.try_original_path() {
                status_map
                    .entry(original.as_str().to_owned())
                    .or_insert_with(|| ("none".to_owned(), "none".to_owned()));
            }
        }

        let index_raw = run_read(
            &GitCommand::local_ls_files_stage(&root),
            LOCAL_WRITE_SNAPSHOT_STDOUT_LIMIT,
        )
        .map_err(|error| LocalWriteError::snapshot_unavailable(error.to_string()))?;
        let mut index_entries = parse_ls_files_stage(&index_raw)?;
        index_entries.sort_by(|left, right| {
            left.path
                .cmp(&right.path)
                .then(left.stage.cmp(&right.stage))
                .then(left.mode.cmp(&right.mode))
                .then(left.oid.cmp(&right.oid))
        });

        let head_ref = match run_read(
            &GitCommand::local_symbolic_head(&root),
            LOCAL_WRITE_SNAPSHOT_STDOUT_LIMIT,
        ) {
            Ok(output) => Some(
                utf8_trim(&output)
                    .map_err(LocalWriteError::snapshot_unavailable)?
                    .to_owned(),
            ),
            Err(error) if is_expected_nonzero(&error) => None,
            Err(error) => {
                return Err(LocalWriteError::snapshot_unavailable(error.to_string()));
            }
        };
        let head_oid = match run_read(
            &GitCommand::local_head_oid(&root),
            LOCAL_WRITE_SNAPSHOT_STDOUT_LIMIT,
        ) {
            Ok(output) => Some(
                utf8_trim(&output)
                    .map_err(LocalWriteError::snapshot_unavailable)?
                    .to_owned(),
            ),
            Err(error) if is_expected_nonzero(&error) => None,
            Err(error) => {
                return Err(LocalWriteError::snapshot_unavailable(error.to_string()));
            }
        };
        let mut head_tree_entries = Vec::new();
        let mut head_commit = None;
        if let Some(head) = head_oid.as_deref() {
            let tree_raw = run_read(
                &GitCommand::local_ls_tree(&root, head)
                    .map_err(|error| LocalWriteError::snapshot_unavailable(error.to_string()))?,
                LOCAL_WRITE_SNAPSHOT_STDOUT_LIMIT,
            )
            .map_err(|error| LocalWriteError::snapshot_unavailable(error.to_string()))?;
            head_tree_entries = parse_ls_tree(&tree_raw)?;
            let metadata_raw = run_read(
                &GitCommand::local_commit_metadata(&root, head)
                    .map_err(|error| LocalWriteError::snapshot_unavailable(error.to_string()))?,
                LOCAL_WRITE_SNAPSHOT_STDOUT_LIMIT,
            )
            .map_err(|error| LocalWriteError::snapshot_unavailable(error.to_string()))?;
            head_commit = Some(parse_commit_metadata(&metadata_raw)?);
        }

        let mut selected = Vec::with_capacity(paths.len());
        for path in paths {
            let parsed = RepoPath::parse(path)
                .map_err(|_| LocalWriteError::snapshot_unavailable("selected path is invalid"))?;
            let (index_status, worktree_status) = status_map
                .get(path)
                .cloned()
                .unwrap_or_else(|| ("none".to_owned(), "none".to_owned()));
            let path_index_entries: Vec<IndexEntryRecord> = index_entries
                .iter()
                .filter(|entry| entry.path == *path)
                .cloned()
                .collect();
            let worktree = inspect_worktree_digest(&repository.worktree_root, &parsed)?;
            selected.push(SelectedPathSnapshot {
                path: path.clone(),
                index_entries: path_index_entries,
                index_status,
                worktree_status,
                worktree,
            });
        }
        selected.sort_by(|left, right| left.path.cmp(&right.path));
        let lock_artifacts_present = lock_artifacts_present(repository, head_ref.as_deref());
        Ok(SnapshotData {
            keys: repository.keys.clone(),
            head_oid,
            head_ref,
            index_entries,
            head_tree_entries,
            selected,
            lock_artifacts_present,
            head_commit,
        })
    }

    fn build_process(
        &self,
        kind: LocalWriteKind,
        repository: &ResolvedRepository,
        paths: &[String],
        message: Option<&str>,
    ) -> Result<GitProcessSpec, LocalWriteError> {
        let executable = InfraGitExecutable::resolve()
            .map_err(|_| LocalWriteError::git_unavailable("Git resolver returned not found"))?;
        let app_executable =
            crate::application::git_process::GitExecutable::new(executable.as_path().to_path_buf())
                .map_err(|error| LocalWriteError::git_unavailable(error.to_string()))?;
        let mut args: Vec<OsString> = ["--literal-pathspecs", "-c", "core.fsmonitor=false"]
            .into_iter()
            .map(OsString::from)
            .collect();
        let stdin = match kind {
            LocalWriteKind::Stage => {
                args.push(OsString::from("add"));
                args.push(OsString::from("-A"));
                args.push(OsString::from("--"));
                for path in paths {
                    args.push(OsString::from(path));
                }
                None
            }
            LocalWriteKind::Unstage => {
                args.push(OsString::from("restore"));
                args.push(OsString::from("--staged"));
                args.push(OsString::from("--source=HEAD"));
                args.push(OsString::from("--"));
                for path in paths {
                    args.push(OsString::from(path));
                }
                None
            }
            LocalWriteKind::Commit => {
                let message = message.ok_or_else(|| {
                    LocalWriteError::invalid_request("commit message is required")
                })?;
                args.push(OsString::from("commit"));
                args.push(OsString::from("-F"));
                args.push(OsString::from("-"));
                Some(message.as_bytes().to_vec())
            }
        };
        GitProcessSpec::new(
            app_executable,
            args,
            repository.worktree_root.clone(),
            GitExecutionProfile::LocalWrite,
            stdin,
        )
        .map_err(|error| LocalWriteError::internal(error.to_string()))
    }
}

fn run_read(command: &GitCommand, limit: usize) -> Result<Vec<u8>, GitError> {
    run_read_with_limit(command, limit)
}

fn run_read_with_limit(command: &GitCommand, limit: usize) -> Result<Vec<u8>, GitError> {
    let options = RunOptions::new()
        .with_stdout_limit(limit)
        .with_stderr_limit(crate::application::git_process::GIT_STDERR_LIMIT);
    GitRunner::run(command, &options).map(|output| output.stdout)
}

fn is_expected_nonzero(error: &GitError) -> bool {
    matches!(error.kind(), GitErrorKind::NonZeroExit { .. })
}

fn utf8_trim(bytes: &[u8]) -> Result<&str, String> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| "Git output is not valid UTF-8".to_owned())?;
    Ok(text.trim_matches(|character| character == '\r' || character == '\n'))
}

fn path_key(namespace: &str, path: &Path) -> String {
    let text = path.to_string_lossy();
    let normalized = if cfg!(windows) {
        text.replace('\\', "/").to_ascii_lowercase()
    } else {
        text.replace('\\', "/")
    };
    let mut hasher = Sha256::new();
    hasher.update(namespace.as_bytes());
    hasher.update([0]);
    hasher.update(normalized.as_bytes());
    let digest = hasher.finalize();
    let mut output = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut output, "{byte:02x}");
    }
    output
}

fn status_name(status: ChangeStatus) -> String {
    match status {
        ChangeStatus::None => "none",
        ChangeStatus::Modified => "modified",
        ChangeStatus::Added => "added",
        ChangeStatus::Deleted => "deleted",
        ChangeStatus::Renamed => "renamed",
        ChangeStatus::Copied => "copied",
        ChangeStatus::TypeChanged => "type_changed",
        ChangeStatus::Unmerged => "unmerged",
        ChangeStatus::Untracked => "untracked",
    }
    .to_owned()
}

fn parse_ls_files_stage(input: &[u8]) -> Result<Vec<IndexEntryRecord>, LocalWriteError> {
    let mut entries = Vec::new();
    for record in input.split(|byte| *byte == 0) {
        if record.is_empty() {
            continue;
        }
        let tab = record
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or_else(|| LocalWriteError::snapshot_unavailable("malformed index record"))?;
        let meta = std::str::from_utf8(&record[..tab])
            .map_err(|_| LocalWriteError::snapshot_unavailable("index metadata is not UTF-8"))?;
        let path = std::str::from_utf8(&record[tab + 1..])
            .map_err(|_| LocalWriteError::snapshot_unavailable("index path is not UTF-8"))?;
        if RepoPath::parse(path).is_err() {
            return Err(LocalWriteError::snapshot_unavailable(
                "index contains unsupported path syntax",
            ));
        }
        let mut parts = meta.split_ascii_whitespace();
        let mode = parts
            .next()
            .ok_or_else(|| LocalWriteError::snapshot_unavailable("index mode missing"))?;
        let oid = parts
            .next()
            .ok_or_else(|| LocalWriteError::snapshot_unavailable("index oid missing"))?;
        let stage = parts
            .next()
            .ok_or_else(|| LocalWriteError::snapshot_unavailable("index stage missing"))?;
        if parts.next().is_some()
            || !valid_mode(mode)
            || !valid_oid(oid)
            || !matches!(stage, "0" | "1" | "2" | "3")
        {
            return Err(LocalWriteError::snapshot_unavailable(
                "malformed index record fields",
            ));
        }
        entries.push(IndexEntryRecord {
            mode: mode.to_owned(),
            oid: oid.to_owned(),
            stage: stage
                .parse::<u8>()
                .map_err(|_| LocalWriteError::snapshot_unavailable("invalid index stage"))?,
            path: path.to_owned(),
        });
    }
    Ok(entries)
}

fn parse_ls_tree(input: &[u8]) -> Result<Vec<IndexEntryRecord>, LocalWriteError> {
    let mut entries = Vec::new();
    for record in input.split(|byte| *byte == 0) {
        if record.is_empty() {
            continue;
        }
        let tab = record
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or_else(|| LocalWriteError::snapshot_unavailable("malformed tree record"))?;
        let meta = std::str::from_utf8(&record[..tab])
            .map_err(|_| LocalWriteError::snapshot_unavailable("tree metadata is not UTF-8"))?;
        let path = std::str::from_utf8(&record[tab + 1..])
            .map_err(|_| LocalWriteError::snapshot_unavailable("tree path is not UTF-8"))?;
        let mut parts = meta.split_ascii_whitespace();
        let mode = parts
            .next()
            .ok_or_else(|| LocalWriteError::snapshot_unavailable("tree mode missing"))?;
        let object_type = parts
            .next()
            .ok_or_else(|| LocalWriteError::snapshot_unavailable("tree type missing"))?;
        let oid = parts
            .next()
            .ok_or_else(|| LocalWriteError::snapshot_unavailable("tree oid missing"))?;
        if parts.next().is_some()
            || !valid_mode(mode)
            || !valid_oid(oid)
            || !matches!(object_type, "blob" | "commit")
        {
            return Err(LocalWriteError::snapshot_unavailable(
                "malformed tree record fields",
            ));
        }
        entries.push(IndexEntryRecord {
            mode: mode.to_owned(),
            oid: oid.to_owned(),
            stage: 0,
            path: path.to_owned(),
        });
    }
    entries.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(entries)
}

fn parse_commit_metadata(input: &[u8]) -> Result<CommitMetadata, LocalWriteError> {
    let text = std::str::from_utf8(input)
        .map_err(|_| LocalWriteError::snapshot_unavailable("commit metadata is not UTF-8"))?;
    let text = text.trim_matches(|character| character == '\r' || character == '\n');
    let mut fields = text.split('\0');
    let oid = fields
        .next()
        .ok_or_else(|| LocalWriteError::snapshot_unavailable("commit oid missing"))?;
    let parents_field = fields
        .next()
        .ok_or_else(|| LocalWriteError::snapshot_unavailable("commit parents missing"))?;
    let tree_oid = fields
        .next()
        .ok_or_else(|| LocalWriteError::snapshot_unavailable("commit tree missing"))?;
    if !valid_oid(oid) || !valid_oid(tree_oid) {
        return Err(LocalWriteError::snapshot_unavailable(
            "commit metadata contains invalid oid",
        ));
    }
    let mut parents = Vec::new();
    for parent in parents_field.split_ascii_whitespace() {
        if !valid_oid(parent) {
            return Err(LocalWriteError::snapshot_unavailable(
                "commit parent contains invalid oid",
            ));
        }
        parents.push(parent.to_owned());
    }
    Ok(CommitMetadata {
        oid: oid.to_owned(),
        parents,
        tree_oid: tree_oid.to_owned(),
    })
}

fn valid_mode(mode: &str) -> bool {
    mode.len() == 6 && mode.bytes().all(|byte| matches!(byte, b'0'..=b'7'))
}

fn valid_oid(oid: &str) -> bool {
    (oid.len() == 40 || oid.len() == 64) && oid.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn inspect_worktree_digest(
    root: &Path,
    path: &RepoPath,
) -> Result<WorktreeDigest, LocalWriteError> {
    let components: Vec<&str> = path.as_str().split('/').collect();
    let mut current = root.to_path_buf();
    let last_index = components.len() - 1;
    for (index, component) in components.iter().enumerate() {
        current.push(component);
        let metadata = match fs::symlink_metadata(&current) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(WorktreeDigest::Missing);
            }
            Err(error) => {
                return Err(LocalWriteError::snapshot_unavailable(format!(
                    "cannot inspect worktree path: {error}"
                )));
            }
        };
        if is_reparse_or_symlink(&metadata) {
            return Err(LocalWriteError::snapshot_unavailable(
                "selected path contains a symlink or reparse point",
            ));
        }
        if index == last_index {
            if !metadata.file_type().is_file() {
                return Err(LocalWriteError::snapshot_unavailable(
                    "selected worktree path is not a regular file",
                ));
            }
            return hash_regular_file_no_follow(&current).map(WorktreeDigest::Regular);
        }
        if !metadata.file_type().is_dir() {
            return Err(LocalWriteError::snapshot_unavailable(
                "selected path has a non-directory parent",
            ));
        }
    }
    Ok(WorktreeDigest::Missing)
}

fn hash_regular_file_no_follow(path: &Path) -> Result<String, LocalWriteError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let mut file = options.open(path).map_err(|error| {
        LocalWriteError::snapshot_unavailable(format!("cannot open file: {error}"))
    })?;
    let metadata = file.metadata().map_err(|error| {
        LocalWriteError::snapshot_unavailable(format!("cannot stat opened file: {error}"))
    })?;
    if is_reparse_or_symlink(&metadata) || !metadata.file_type().is_file() {
        return Err(LocalWriteError::snapshot_unavailable(
            "opened worktree path is not a regular non-reparse file",
        ));
    }
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; LOCAL_WRITE_WORKTREE_READ_CHUNK];
    loop {
        let read = file.read(&mut buffer).map_err(|error| {
            LocalWriteError::snapshot_unavailable(format!("cannot read file: {error}"))
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let after = fs::symlink_metadata(path).map_err(|error| {
        LocalWriteError::snapshot_unavailable(format!("cannot recheck file: {error}"))
    })?;
    if is_reparse_or_symlink(&after) || !after.file_type().is_file() {
        return Err(LocalWriteError::snapshot_unavailable(
            "worktree path changed type while hashing",
        ));
    }
    let digest = hasher.finalize();
    let mut output = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut output, "{byte:02x}");
    }
    Ok(output)
}

fn is_reparse_or_symlink(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn lock_artifacts_present(repository: &ResolvedRepository, head_ref: Option<&str>) -> bool {
    let mut candidates = vec![
        repository.git_dir.join("index.lock"),
        repository.git_dir.join("HEAD.lock"),
        repository.common_dir.join("packed-refs.lock"),
    ];
    if let Some(head_ref) = head_ref {
        if head_ref.starts_with("refs/") && !head_ref.contains("..") {
            candidates.push(repository.common_dir.join(format!("{head_ref}.lock")));
        }
    }
    candidates
        .iter()
        .any(|path| fs::symlink_metadata(path).is_ok())
}
