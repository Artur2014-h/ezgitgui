use std::fmt;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::application::cancellation::CancellationToken;
use crate::domain::changes::{DiffHunk, DiffLine, DiffLineKind, DiffScope, FileDiff, RepoPath};

use super::limits::{MAX_DIFF_LINES, UNTRACKED_FILE_LIMIT};
use super::path::RepositoryRoot;

const READ_CHUNK_SIZE: usize = 8 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntrackedDiffError {
    kind: UntrackedDiffErrorKind,
}

impl UntrackedDiffError {
    pub(crate) fn new(kind: UntrackedDiffErrorKind) -> Self {
        Self { kind }
    }

    pub fn kind(&self) -> &UntrackedDiffErrorKind {
        &self.kind
    }
}

impl fmt::Display for UntrackedDiffError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.kind)
    }
}

impl std::error::Error for UntrackedDiffError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UntrackedDiffErrorKind {
    Cancelled,
    TooLarge { limit: usize },
    TooManyLines { limit: usize },
    FileRead { kind: io::ErrorKind, reason: String },
    FileChanged,
    InvalidPath { reason: String },
    NotRegularFile,
    ReparsePoint,
}

impl fmt::Display for UntrackedDiffErrorKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => formatter.write_str("untracked diff was cancelled"),
            Self::TooLarge { limit } => {
                write!(formatter, "untracked file exceeds limit of {limit} bytes")
            }
            Self::TooManyLines { limit } => {
                write!(formatter, "untracked file exceeds limit of {limit} lines")
            }
            Self::FileRead { kind, reason } => {
                write!(formatter, "untracked file read failed ({kind:?}): {reason}")
            }
            Self::FileChanged => formatter.write_str("untracked file changed during operation"),
            Self::InvalidPath { reason } => {
                write!(formatter, "invalid untracked file path: {reason}")
            }
            Self::NotRegularFile => formatter.write_str("untracked path is not a regular file"),
            Self::ReparsePoint => {
                formatter.write_str("symlink or reparse point is not allowed for untracked diff")
            }
        }
    }
}

/// Builds a synthetic untracked `FileDiff` directly in the Domain model without
/// generating or parsing Unified Diff text and without modifying the file.
pub fn synthetic_untracked_diff(
    repository: &RepositoryRoot,
    path: &RepoPath,
    cancellation: &CancellationToken,
) -> Result<FileDiff, UntrackedDiffError> {
    if cancellation.is_cancelled() {
        return Err(UntrackedDiffError::new(UntrackedDiffErrorKind::Cancelled));
    }

    let (full_path, expected_snapshot) = inspect_untracked_path(repository, path)?;
    if cancellation.is_cancelled() {
        return Err(UntrackedDiffError::new(UntrackedDiffErrorKind::Cancelled));
    }

    let (mut file, opened_snapshot) =
        open_and_verify_untracked_file(&full_path, &expected_snapshot)?;
    let content = read_bounded_untracked_file(&mut file, cancellation)?;
    if cancellation.is_cancelled() {
        return Err(UntrackedDiffError::new(UntrackedDiffErrorKind::Cancelled));
    }

    let after_read = file
        .metadata()
        .map_err(|error| map_io_error("inspect untracked file after read", error))?;
    if is_reparse_or_symlink(&after_read) {
        return Err(UntrackedDiffError::new(
            UntrackedDiffErrorKind::ReparsePoint,
        ));
    }
    if !after_read.file_type().is_file() {
        return Err(UntrackedDiffError::new(
            UntrackedDiffErrorKind::NotRegularFile,
        ));
    }
    let after_read_snapshot = FileSnapshot::from_metadata(&after_read);
    ensure_snapshot_unchanged(&opened_snapshot, &after_read_snapshot)?;
    if after_read_snapshot.length != content.len() as u64 {
        return Err(UntrackedDiffError::new(UntrackedDiffErrorKind::FileChanged));
    }

    let final_path_metadata = match fs::symlink_metadata(&full_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(UntrackedDiffError::new(UntrackedDiffErrorKind::FileChanged));
        }
        Err(error) => return Err(map_io_error("verify untracked path", error)),
    };
    if is_reparse_or_symlink(&final_path_metadata) {
        return Err(UntrackedDiffError::new(
            UntrackedDiffErrorKind::ReparsePoint,
        ));
    }
    if !final_path_metadata.file_type().is_file() {
        return Err(UntrackedDiffError::new(
            UntrackedDiffErrorKind::NotRegularFile,
        ));
    }
    let final_path_snapshot = FileSnapshot::from_metadata(&final_path_metadata);
    ensure_snapshot_unchanged(&opened_snapshot, &final_path_snapshot)?;
    if final_path_snapshot.length != content.len() as u64 {
        return Err(UntrackedDiffError::new(UntrackedDiffErrorKind::FileChanged));
    }

    if cancellation.is_cancelled() {
        return Err(UntrackedDiffError::new(UntrackedDiffErrorKind::Cancelled));
    }

    match classify_content(&content) {
        Some(text) => build_text_untracked_diff(path, text),
        None => FileDiff::binary(path.clone(), None, DiffScope::Untracked)
            .map_err(|error| UntrackedDiffError::new(model_error(error))),
    }
}

fn inspect_untracked_path(
    repository: &RepositoryRoot,
    path: &RepoPath,
) -> Result<(PathBuf, FileSnapshot), UntrackedDiffError> {
    let components: Vec<&str> = path.as_str().split('/').collect();
    if components.is_empty()
        || components
            .iter()
            .any(|component| component.is_empty() || *component == "." || *component == "..")
    {
        return Err(UntrackedDiffError::new(
            UntrackedDiffErrorKind::InvalidPath {
                reason: "path contains an empty, current or parent component".to_owned(),
            },
        ));
    }

    let mut current = repository.as_path().to_path_buf();
    let last_index = components.len() - 1;
    for (index, component) in components.iter().enumerate() {
        current.push(component);
        let metadata = fs::symlink_metadata(&current)
            .map_err(|error| map_io_error("inspect untracked path", error))?;
        if is_reparse_or_symlink(&metadata) {
            return Err(UntrackedDiffError::new(
                UntrackedDiffErrorKind::ReparsePoint,
            ));
        }
        if index == last_index {
            if !metadata.file_type().is_file() {
                return Err(UntrackedDiffError::new(
                    UntrackedDiffErrorKind::NotRegularFile,
                ));
            }
            if metadata.len() > UNTRACKED_FILE_LIMIT as u64 {
                return Err(UntrackedDiffError::new(UntrackedDiffErrorKind::TooLarge {
                    limit: UNTRACKED_FILE_LIMIT,
                }));
            }
        } else if !metadata.file_type().is_dir() {
            return Err(UntrackedDiffError::new(
                UntrackedDiffErrorKind::NotRegularFile,
            ));
        }
    }

    let canonical = fs::canonicalize(&current)
        .map_err(|error| map_io_error("canonicalize untracked path", error))?;
    if !canonical.starts_with(repository.as_path()) {
        return Err(UntrackedDiffError::new(
            UntrackedDiffErrorKind::InvalidPath {
                reason: "path resolves outside repository root".to_owned(),
            },
        ));
    }

    let metadata = fs::symlink_metadata(&current)
        .map_err(|error| map_io_error("inspect untracked path", error))?;
    if is_reparse_or_symlink(&metadata) {
        return Err(UntrackedDiffError::new(
            UntrackedDiffErrorKind::ReparsePoint,
        ));
    }
    if !metadata.file_type().is_file() {
        return Err(UntrackedDiffError::new(
            UntrackedDiffErrorKind::NotRegularFile,
        ));
    }
    if metadata.len() > UNTRACKED_FILE_LIMIT as u64 {
        return Err(UntrackedDiffError::new(UntrackedDiffErrorKind::TooLarge {
            limit: UNTRACKED_FILE_LIMIT,
        }));
    }
    Ok((current, FileSnapshot::from_metadata(&metadata)))
}

fn open_and_verify_untracked_file(
    path: &Path,
    expected_snapshot: &FileSnapshot,
) -> Result<(File, FileSnapshot), UntrackedDiffError> {
    let file = open_no_reparse(path).map_err(|error| map_io_error("open untracked file", error))?;
    let metadata = file
        .metadata()
        .map_err(|error| map_io_error("inspect opened untracked file", error))?;
    if is_reparse_or_symlink(&metadata) {
        return Err(UntrackedDiffError::new(
            UntrackedDiffErrorKind::ReparsePoint,
        ));
    }
    if !metadata.file_type().is_file() {
        return Err(UntrackedDiffError::new(
            UntrackedDiffErrorKind::NotRegularFile,
        ));
    }
    if metadata.len() > UNTRACKED_FILE_LIMIT as u64 {
        return Err(UntrackedDiffError::new(UntrackedDiffErrorKind::TooLarge {
            limit: UNTRACKED_FILE_LIMIT,
        }));
    }
    let opened_snapshot = FileSnapshot::from_metadata(&metadata);
    ensure_snapshot_unchanged(expected_snapshot, &opened_snapshot)?;
    Ok((file, opened_snapshot))
}

fn open_no_reparse(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: open the reparse point itself instead
        // of following it. A normal file is unaffected; symlink/junction is
        // rejected by the metadata check on the opened handle.
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options.open(path)
}

fn read_bounded_untracked_file(
    file: &mut File,
    cancellation: &CancellationToken,
) -> Result<Vec<u8>, UntrackedDiffError> {
    let mut output = Vec::new();
    let mut chunk = [0_u8; READ_CHUNK_SIZE];
    loop {
        if cancellation.is_cancelled() {
            return Err(UntrackedDiffError::new(UntrackedDiffErrorKind::Cancelled));
        }
        let read = match file.read(&mut chunk) {
            Ok(0) => return Ok(output),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(map_io_error("read untracked file", error)),
        };
        if read > UNTRACKED_FILE_LIMIT.saturating_sub(output.len()) {
            return Err(UntrackedDiffError::new(UntrackedDiffErrorKind::TooLarge {
                limit: UNTRACKED_FILE_LIMIT,
            }));
        }
        output.extend_from_slice(&chunk[..read]);
    }
}

fn classify_content(bytes: &[u8]) -> Option<&str> {
    if bytes.contains(&0) {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let has_binary_control = bytes
        .iter()
        .any(|byte| (*byte < 0x20 && !matches!(*byte, b'\n' | b'\r' | b'\t')) || *byte == 0x7f);
    if has_binary_control {
        return None;
    }
    Some(text)
}

fn build_text_untracked_diff(path: &RepoPath, text: &str) -> Result<FileDiff, UntrackedDiffError> {
    if text.is_empty() {
        return FileDiff::empty(path.clone(), None, DiffScope::Untracked)
            .map_err(|error| UntrackedDiffError::new(model_error(error)));
    }

    let ends_with_newline = text.ends_with('\n');
    let body = text.strip_suffix('\n').unwrap_or(text);
    let mut raw_lines: Vec<&str> = Vec::new();
    for line in body.split('\n') {
        if raw_lines.len() >= MAX_DIFF_LINES {
            return Err(UntrackedDiffError::new(
                UntrackedDiffErrorKind::TooManyLines {
                    limit: MAX_DIFF_LINES,
                },
            ));
        }
        raw_lines.push(line.strip_suffix('\r').unwrap_or(line));
    }

    let total = raw_lines.len();
    let new_line_count = u32::try_from(total).map_err(|_| {
        UntrackedDiffError::new(UntrackedDiffErrorKind::TooManyLines {
            limit: MAX_DIFF_LINES,
        })
    })?;
    let mut lines = Vec::with_capacity(total);
    for (index, content) in raw_lines.into_iter().enumerate() {
        let line_number = u32::try_from(index + 1).map_err(|_| {
            UntrackedDiffError::new(UntrackedDiffErrorKind::TooManyLines {
                limit: MAX_DIFF_LINES,
            })
        })?;
        let no_newline = index + 1 == total && !ends_with_newline;
        let line = DiffLine::new(
            DiffLineKind::Addition,
            None,
            Some(line_number),
            content.to_owned(),
            no_newline,
        )
        .map_err(|error| UntrackedDiffError::new(model_error(error)))?;
        lines.push(line);
    }

    let hunk = DiffHunk::new(0, 0, 1, new_line_count, "", lines)
        .map_err(|error| UntrackedDiffError::new(model_error(error)))?;
    FileDiff::new(
        path.clone(),
        None,
        DiffScope::Untracked,
        false,
        false,
        vec![hunk],
    )
    .map_err(|error| UntrackedDiffError::new(model_error(error)))
}

fn is_reparse_or_symlink(metadata: &Metadata) -> bool {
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

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileSnapshot {
    length: u64,
    modified: Option<SystemTime>,
}

impl FileSnapshot {
    fn from_metadata(metadata: &Metadata) -> Self {
        Self {
            length: metadata.len(),
            modified: metadata.modified().ok(),
        }
    }
}

fn ensure_snapshot_unchanged(
    expected: &FileSnapshot,
    actual: &FileSnapshot,
) -> Result<(), UntrackedDiffError> {
    if expected == actual {
        Ok(())
    } else {
        Err(UntrackedDiffError::new(UntrackedDiffErrorKind::FileChanged))
    }
}

fn map_io_error(operation: &str, error: io::Error) -> UntrackedDiffError {
    UntrackedDiffError::new(UntrackedDiffErrorKind::FileRead {
        kind: error.kind(),
        reason: format!("{operation}: {error}"),
    })
}

fn model_error(error: crate::domain::changes::DiffModelError) -> UntrackedDiffErrorKind {
    UntrackedDiffErrorKind::InvalidPath {
        reason: format!("synthetic diff model error: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::changes::{DiffLineKind, DiffStats};
    use std::fs;

    fn repository() -> (tempfile::TempDir, RepositoryRoot) {
        let root = tempfile::tempdir().expect("tempdir");
        fs::create_dir(root.path().join(".git")).expect("create .git marker");
        let repository = RepositoryRoot::new(root.path()).expect("repository root");
        (root, repository)
    }

    fn path(value: &str) -> RepoPath {
        RepoPath::parse(value).expect("path")
    }

    fn write_file(root: &tempfile::TempDir, relative: &str, bytes: &[u8]) {
        let full = root.path().join(relative);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(full, bytes).expect("write test file");
    }

    fn synthetic(
        repository: &RepositoryRoot,
        relative: &str,
    ) -> Result<FileDiff, UntrackedDiffError> {
        synthetic_untracked_diff(repository, &path(relative), &CancellationToken::new())
    }

    #[test]
    fn creates_text_diff_with_additions_and_no_newline_marker() {
        let (root, repository) = repository();
        write_file(&root, "notes.txt", "first line\nsecond line".as_bytes());
        let diff = synthetic(&repository, "notes.txt").expect("synthetic diff");

        assert_eq!(diff.path().as_str(), "notes.txt");
        assert_eq!(diff.old_path(), None);
        assert_eq!(diff.scope(), DiffScope::Untracked);
        assert!(!diff.is_binary());
        assert!(!diff.mode_changed());
        assert_eq!(diff.hunks().len(), 1);
        assert_eq!(diff.stats(), DiffStats::new(2, 0));
        let hunk = &diff.hunks()[0];
        assert_eq!(hunk.old_start(), 0);
        assert_eq!(hunk.old_lines(), 0);
        assert_eq!(hunk.new_start(), 1);
        assert_eq!(hunk.new_lines(), 2);
        assert_eq!(hunk.lines().len(), 2);
        assert_eq!(hunk.lines()[0].kind(), DiffLineKind::Addition);
        assert_eq!(hunk.lines()[0].content(), "first line");
        assert!(!hunk.lines()[0].no_newline());
        assert_eq!(hunk.lines()[1].new_line(), Some(2));
        assert_eq!(hunk.lines()[1].content(), "second line");
        assert!(hunk.lines()[1].no_newline());
    }

    #[test]
    fn creates_utf8_diff_and_preserves_final_newline_semantics() {
        let (root, repository) = repository();
        write_file(&root, "utf8.txt", "привет\nмир\n".as_bytes());
        let diff = synthetic(&repository, "utf8.txt").expect("utf8 diff");
        let lines = diff.hunks()[0].lines();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].content(), "привет");
        assert!(!lines[0].no_newline());
        assert_eq!(lines[1].content(), "мир");
        assert!(!lines[1].no_newline());
        assert_eq!(diff.stats(), DiffStats::new(2, 0));
    }

    #[test]
    fn creates_empty_diff_for_empty_file() {
        let (root, repository) = repository();
        write_file(&root, "empty.txt", b"");
        let diff = synthetic(&repository, "empty.txt").expect("empty diff");
        assert!(diff.is_empty());
        assert_eq!(diff.stats(), DiffStats::new(0, 0));
        assert!(diff.hunks().is_empty());
        assert_eq!(diff.scope(), DiffScope::Untracked);
    }

    #[test]
    fn creates_binary_diff_for_nul_invalid_utf8_and_control_bytes() {
        let (root, repository) = repository();
        for (name, bytes) in [
            ("nul_bytes.bin", b"abc\0def".as_slice()),
            ("invalid.bin", &[0x66, 0xff, 0xfe, 0x0a]),
            ("control.bin", b"abc\x01def"),
        ] {
            write_file(&root, name, bytes);
            let diff = synthetic(&repository, name).expect("binary diff");
            assert!(diff.is_binary(), "name {name}");
            assert!(diff.hunks().is_empty());
            assert_eq!(diff.stats(), DiffStats::new(0, 0));
            assert_eq!(diff.scope(), DiffScope::Untracked);
        }
    }

    #[test]
    fn accepts_file_exactly_one_mebibyte_and_rejects_larger() {
        let (root, repository) = repository();
        let exact = vec![b'a'; UNTRACKED_FILE_LIMIT];
        write_file(&root, "exact.txt", &exact);
        let diff = synthetic(&repository, "exact.txt").expect("exact limit accepted");
        assert!(!diff.is_binary());
        assert_eq!(diff.stats().additions, 1);

        let larger = vec![b'a'; UNTRACKED_FILE_LIMIT + 1];
        write_file(&root, "larger.txt", &larger);
        let error = synthetic(&repository, "larger.txt").expect_err("over limit rejected");
        assert_eq!(
            error.kind(),
            &UntrackedDiffErrorKind::TooLarge {
                limit: UNTRACKED_FILE_LIMIT
            }
        );
    }

    #[test]
    fn rejects_too_many_lines() {
        let (root, repository) = repository();
        let content = "\n".repeat(MAX_DIFF_LINES + 1);
        write_file(&root, "many.txt", content.as_bytes());
        let error = synthetic(&repository, "many.txt").expect_err("line limit rejected");
        assert_eq!(
            error.kind(),
            &UntrackedDiffErrorKind::TooManyLines {
                limit: MAX_DIFF_LINES
            }
        );
    }

    #[test]
    fn reports_missing_file_and_directory_as_typed_errors() {
        let (root, repository) = repository();
        let missing = synthetic(&repository, "missing.txt").expect_err("missing file");
        assert!(matches!(
            missing.kind(),
            UntrackedDiffErrorKind::FileRead {
                kind: io::ErrorKind::NotFound,
                ..
            }
        ));

        fs::create_dir(root.path().join("dir")).expect("create dir");
        let directory = synthetic(&repository, "dir").expect_err("directory is not regular");
        assert_eq!(directory.kind(), &UntrackedDiffErrorKind::NotRegularFile);
    }

    #[test]
    fn rejects_path_traversal_before_file_access() {
        assert!(RepoPath::parse("../outside.txt").is_err());
        assert!(RepoPath::parse("dir/../../outside.txt").is_err());
        assert!(RepoPath::parse("/absolute").is_err());
    }

    #[test]
    fn detects_removal_or_change_between_validation_and_open() {
        let (root, repository) = repository();
        write_file(&root, "race.txt", b"before");
        let repo_path = path("race.txt");
        let (full_path, snapshot) =
            inspect_untracked_path(&repository, &repo_path).expect("initial inspect");

        fs::remove_file(&full_path).expect("remove file");
        let missing_error =
            open_and_verify_untracked_file(&full_path, &snapshot).expect_err("removed file");
        assert!(matches!(
            missing_error.kind(),
            UntrackedDiffErrorKind::FileRead {
                kind: io::ErrorKind::NotFound,
                ..
            }
        ));

        write_file(&root, "race.txt", b"before and after");
        let (full_path, snapshot) =
            inspect_untracked_path(&repository, &repo_path).expect("re-inspect");
        fs::write(&full_path, b"modified after inspect").expect("modify after inspect");
        let modified_error =
            open_and_verify_untracked_file(&full_path, &snapshot).expect_err("changed file");
        assert_eq!(modified_error.kind(), &UntrackedDiffErrorKind::FileChanged);
    }

    #[test]
    fn detects_metadata_change_through_snapshot_check() {
        let (root, _repository) = repository();
        write_file(&root, "snapshot.txt", b"one");
        let full = root.path().join("snapshot.txt");
        let before = FileSnapshot::from_metadata(&fs::symlink_metadata(&full).expect("metadata"));
        fs::write(&full, b"one two").expect("modify file");
        let after = FileSnapshot::from_metadata(&fs::symlink_metadata(&full).expect("metadata"));
        let error = ensure_snapshot_unchanged(&before, &after).expect_err("changed metadata");
        assert_eq!(error.kind(), &UntrackedDiffErrorKind::FileChanged);
    }

    #[test]
    fn pre_cancelled_token_stops_before_reading() {
        let (root, repository) = repository();
        write_file(&root, "file.txt", b"data");
        let token = CancellationToken::new();
        token.cancel();
        let error = synthetic_untracked_diff(&repository, &path("file.txt"), &token)
            .expect_err("cancelled");
        assert_eq!(error.kind(), &UntrackedDiffErrorKind::Cancelled);
    }

    #[cfg(windows)]
    #[test]
    fn rejects_symlink_when_platform_permits_creation() {
        let (root, repository) = repository();
        let outside = tempfile::tempdir().expect("outside tempdir");
        let secret = outside.path().join("secret.txt");
        fs::write(&secret, b"secret").expect("write outside");
        let link = root.path().join("link.txt");
        if let Err(error) = std::os::windows::fs::symlink_file(&secret, &link) {
            eprintln!("skipping symlink untracked test: symlink creation unavailable: {error}");
            return;
        }
        let error = synthetic(&repository, "link.txt").expect_err("symlink rejected");
        assert_eq!(error.kind(), &UntrackedDiffErrorKind::ReparsePoint);
    }

    #[cfg(windows)]
    #[test]
    fn rejects_junction_when_platform_permits_creation() {
        let (root, repository) = repository();
        let outside = tempfile::tempdir().expect("outside tempdir");
        fs::write(outside.path().join("secret.txt"), b"secret").expect("write outside");
        let link = root.path().join("junction");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &link.to_string_lossy(),
                &outside.path().to_string_lossy(),
            ])
            .status();
        let Ok(status) = status else {
            eprintln!("skipping junction untracked test: cannot launch cmd for mklink /J");
            return;
        };
        if !status.success() {
            eprintln!("skipping junction untracked test: mklink /J is unavailable");
            return;
        }
        let error =
            synthetic(&repository, "junction/secret.txt").expect_err("junction path is rejected");
        assert_eq!(error.kind(), &UntrackedDiffErrorKind::ReparsePoint);
    }

    #[test]
    fn symlink_detection_accepts_regular_file() {
        let (root, _repository) = repository();
        write_file(&root, "regular.txt", b"content");
        let metadata = fs::symlink_metadata(root.path().join("regular.txt")).expect("metadata");
        assert!(!is_reparse_or_symlink(&metadata));
    }
}
