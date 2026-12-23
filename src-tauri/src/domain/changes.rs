use std::fmt;
use std::str::FromStr;

/// Repository-relative path. Validation is purely lexical; symlink and
/// filesystem resolution belong to Infrastructure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoPath(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoPathError {
    Empty,
    InvalidUtf8,
    NulCharacter,
    ControlCharacter,
    Absolute,
    Unc,
    DriveAbsolute,
    DriveRelative,
    BackslashSeparator,
    ReservedCharacter,
    EmptyComponent,
    CurrentDirectory,
    ParentTraversal,
}

impl fmt::Display for RepoPathError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Empty => "repository path is empty",
            Self::InvalidUtf8 => "repository path is not valid UTF-8",
            Self::NulCharacter => "repository path contains a NUL character",
            Self::ControlCharacter => "repository path contains a control character",
            Self::Absolute => "absolute paths are not allowed",
            Self::Unc => "UNC paths are not allowed",
            Self::DriveAbsolute => "drive-absolute paths are not allowed",
            Self::DriveRelative => "drive-relative paths are not allowed",
            Self::BackslashSeparator => "only '/' is allowed as a repository path separator",
            Self::ReservedCharacter => "repository path contains a reserved character",
            Self::EmptyComponent => "repository path contains an empty component",
            Self::CurrentDirectory => "'.' path components are not allowed",
            Self::ParentTraversal => "'..' path components are not allowed",
        })
    }
}

impl std::error::Error for RepoPathError {}

impl RepoPath {
    pub fn parse(value: &str) -> Result<Self, RepoPathError> {
        if value.is_empty() {
            return Err(RepoPathError::Empty);
        }
        if value.starts_with("//") || value.starts_with("\\\\") {
            return Err(RepoPathError::Unc);
        }
        if value.starts_with('/') {
            return Err(RepoPathError::Absolute);
        }
        if value.starts_with('\\') {
            return Err(RepoPathError::BackslashSeparator);
        }

        let bytes = value.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            if bytes.len() >= 3 && matches!(bytes[2], b'\\' | b'/') {
                return Err(RepoPathError::DriveAbsolute);
            }
            return Err(RepoPathError::DriveRelative);
        }

        for character in value.chars() {
            if character == '\0' {
                return Err(RepoPathError::NulCharacter);
            }
            if character.is_control() {
                return Err(RepoPathError::ControlCharacter);
            }
            if character == '\\' {
                return Err(RepoPathError::BackslashSeparator);
            }
            if character == ':' {
                return Err(RepoPathError::ReservedCharacter);
            }
        }

        for component in value.split('/') {
            match component {
                "" => return Err(RepoPathError::EmptyComponent),
                "." => return Err(RepoPathError::CurrentDirectory),
                ".." => return Err(RepoPathError::ParentTraversal),
                _ => {}
            }
        }

        Ok(Self(value.to_owned()))
    }

    /// Strict UTF-8 conversion. Invalid bytes are rejected instead of being
    /// replaced lossily.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, RepoPathError> {
        let value = std::str::from_utf8(bytes).map_err(|_| RepoPathError::InvalidUtf8)?;
        Self::parse(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Display for RepoPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl FromStr for RepoPath {
    type Err = RepoPathError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value)
    }
}

impl TryFrom<&str> for RepoPath {
    type Error = RepoPathError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        Self::parse(value)
    }
}

impl TryFrom<String> for RepoPath {
    type Error = RepoPathError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeStatus {
    None,
    Modified,
    Added,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Unmerged,
    Untracked,
}

/// Independent index/worktree status pair for one repository file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStatus {
    pub index: ChangeStatus,
    pub worktree: ChangeStatus,
}

impl FileStatus {
    pub fn new(index: ChangeStatus, worktree: ChangeStatus) -> Self {
        Self { index, worktree }
    }

    pub fn is_unmodified(self) -> bool {
        self.index == ChangeStatus::None && self.worktree == ChangeStatus::None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    path: RepoPath,
    original_path: Option<RepoPath>,
    index_status: ChangeStatus,
    worktree_status: ChangeStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangedFileError {
    NoChange,
    InvalidUntrackedState,
    MissingOriginalPath,
    UnexpectedOriginalPath,
    OriginalPathMatchesPath,
}

impl fmt::Display for ChangedFileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::NoChange => "changed file has no index or worktree change",
            Self::InvalidUntrackedState => "untracked state must have no index status",
            Self::MissingOriginalPath => "rename or copy requires an original path",
            Self::UnexpectedOriginalPath => "original path is only valid for rename or copy",
            Self::OriginalPathMatchesPath => "original path must differ from the current path",
        })
    }
}

impl std::error::Error for ChangedFileError {}

impl ChangedFile {
    pub fn new(
        path: RepoPath,
        original_path: Option<RepoPath>,
        index_status: ChangeStatus,
        worktree_status: ChangeStatus,
    ) -> Result<Self, ChangedFileError> {
        if index_status == ChangeStatus::None && worktree_status == ChangeStatus::None {
            return Err(ChangedFileError::NoChange);
        }
        if index_status == ChangeStatus::Untracked
            || (worktree_status == ChangeStatus::Untracked && index_status != ChangeStatus::None)
        {
            return Err(ChangedFileError::InvalidUntrackedState);
        }

        let has_original_status =
            matches!(index_status, ChangeStatus::Renamed | ChangeStatus::Copied)
                || matches!(
                    worktree_status,
                    ChangeStatus::Renamed | ChangeStatus::Copied
                );
        match (original_path.as_ref(), has_original_status) {
            (Some(original), true) if original == &path => {
                return Err(ChangedFileError::OriginalPathMatchesPath);
            }
            (Some(_), true) => {}
            (None, true) => return Err(ChangedFileError::MissingOriginalPath),
            (Some(_), false) => return Err(ChangedFileError::UnexpectedOriginalPath),
            (None, false) => {}
        }

        Ok(Self {
            path,
            original_path,
            index_status,
            worktree_status,
        })
    }

    pub fn path(&self) -> &RepoPath {
        &self.path
    }

    pub fn original_path(&self) -> Option<&RepoPath> {
        self.original_path.as_ref()
    }

    pub fn index_status(&self) -> ChangeStatus {
        self.index_status
    }

    pub fn worktree_status(&self) -> ChangeStatus {
        self.worktree_status
    }

    pub fn has_staged_changes(&self) -> bool {
        self.index_status != ChangeStatus::None
    }

    pub fn has_unstaged_changes(&self) -> bool {
        self.worktree_status != ChangeStatus::None
    }

    pub fn file_status(&self) -> FileStatus {
        FileStatus::new(self.index_status, self.worktree_status)
    }

    pub fn is_untracked(&self) -> bool {
        self.worktree_status == ChangeStatus::Untracked
    }

    pub fn is_unmerged(&self) -> bool {
        self.index_status == ChangeStatus::Unmerged
            || self.worktree_status == ChangeStatus::Unmerged
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffScope {
    Staged,
    Unstaged,
    Untracked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    Context,
    Addition,
    Deletion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    kind: DiffLineKind,
    old_line: Option<u32>,
    new_line: Option<u32>,
    content: String,
    /// True when the `\ No newline at end of file` marker applies to this line.
    no_newline: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffModelError {
    InvalidLineNumbers,
    NonPositiveLineNumber,
    HunkLineCountMismatch,
    LineNumberOutOfSequence,
    HunkStartMismatch,
    BinaryDiffCannotContainHunks,
    OldPathMatchesPath,
    UntrackedDiffCannotHaveOldPath,
}

impl fmt::Display for DiffModelError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidLineNumbers => "diff line has invalid old/new line presence",
            Self::NonPositiveLineNumber => "diff line numbers must be positive",
            Self::HunkLineCountMismatch => "hunk line counts do not match its lines",
            Self::LineNumberOutOfSequence => "hunk line numbers are out of sequence",
            Self::HunkStartMismatch => "hunk start does not match its line count",
            Self::BinaryDiffCannotContainHunks => "binary diff cannot contain hunks",
            Self::OldPathMatchesPath => "old path must differ from the current path",
            Self::UntrackedDiffCannotHaveOldPath => "untracked diff cannot have an old path",
        })
    }
}

impl std::error::Error for DiffModelError {}

impl DiffLine {
    pub fn new(
        kind: DiffLineKind,
        old_line: Option<u32>,
        new_line: Option<u32>,
        content: impl Into<String>,
        no_newline: bool,
    ) -> Result<Self, DiffModelError> {
        let valid_numbers = match kind {
            DiffLineKind::Context => old_line.is_some() && new_line.is_some(),
            DiffLineKind::Addition => old_line.is_none() && new_line.is_some(),
            DiffLineKind::Deletion => old_line.is_some() && new_line.is_none(),
        };
        if !valid_numbers {
            return Err(DiffModelError::InvalidLineNumbers);
        }
        if old_line == Some(0) || new_line == Some(0) {
            return Err(DiffModelError::NonPositiveLineNumber);
        }
        Ok(Self {
            kind,
            old_line,
            new_line,
            content: content.into(),
            no_newline,
        })
    }

    pub fn kind(&self) -> DiffLineKind {
        self.kind
    }

    pub fn old_line(&self) -> Option<u32> {
        self.old_line
    }

    pub fn new_line(&self) -> Option<u32> {
        self.new_line
    }

    pub fn content(&self) -> &str {
        &self.content
    }

    pub fn no_newline(&self) -> bool {
        self.no_newline
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffHunk {
    old_start: u32,
    old_lines: u32,
    new_start: u32,
    new_lines: u32,
    header: String,
    lines: Vec<DiffLine>,
}

impl DiffHunk {
    pub fn new(
        old_start: u32,
        old_lines: u32,
        new_start: u32,
        new_lines: u32,
        header: impl Into<String>,
        lines: Vec<DiffLine>,
    ) -> Result<Self, DiffModelError> {
        // Unified diff ranges may have a zero count with a non-zero start
        // (e.g. `-2,0`); only a positive line count starting at line 0 is
        // invalid because source lines are 1-based.
        if (old_lines > 0 && old_start == 0) || (new_lines > 0 && new_start == 0) {
            return Err(DiffModelError::HunkStartMismatch);
        }

        let expected_old_lines = lines
            .iter()
            .filter(|line| line.kind != DiffLineKind::Addition)
            .count() as u32;
        let expected_new_lines = lines
            .iter()
            .filter(|line| line.kind != DiffLineKind::Deletion)
            .count() as u32;
        if expected_old_lines != old_lines || expected_new_lines != new_lines {
            return Err(DiffModelError::HunkLineCountMismatch);
        }

        let mut next_old = old_start;
        let mut next_new = new_start;
        for line in &lines {
            match line.kind {
                DiffLineKind::Context => {
                    if line.old_line != Some(next_old) || line.new_line != Some(next_new) {
                        return Err(DiffModelError::LineNumberOutOfSequence);
                    }
                    next_old = next_old
                        .checked_add(1)
                        .ok_or(DiffModelError::LineNumberOutOfSequence)?;
                    next_new = next_new
                        .checked_add(1)
                        .ok_or(DiffModelError::LineNumberOutOfSequence)?;
                }
                DiffLineKind::Addition => {
                    if line.old_line.is_some() || line.new_line != Some(next_new) {
                        return Err(DiffModelError::LineNumberOutOfSequence);
                    }
                    next_new = next_new
                        .checked_add(1)
                        .ok_or(DiffModelError::LineNumberOutOfSequence)?;
                }
                DiffLineKind::Deletion => {
                    if line.old_line != Some(next_old) || line.new_line.is_some() {
                        return Err(DiffModelError::LineNumberOutOfSequence);
                    }
                    next_old = next_old
                        .checked_add(1)
                        .ok_or(DiffModelError::LineNumberOutOfSequence)?;
                }
            }
        }

        Ok(Self {
            old_start,
            old_lines,
            new_start,
            new_lines,
            header: header.into(),
            lines,
        })
    }

    pub fn old_start(&self) -> u32 {
        self.old_start
    }

    pub fn old_lines(&self) -> u32 {
        self.old_lines
    }

    pub fn new_start(&self) -> u32 {
        self.new_start
    }

    pub fn new_lines(&self) -> u32 {
        self.new_lines
    }

    pub fn header(&self) -> &str {
        &self.header
    }

    pub fn lines(&self) -> &[DiffLine] {
        &self.lines
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DiffStats {
    pub additions: u32,
    pub deletions: u32,
}

impl DiffStats {
    pub fn new(additions: u32, deletions: u32) -> Self {
        Self {
            additions,
            deletions,
        }
    }

    pub fn from_hunks(hunks: &[DiffHunk]) -> Self {
        let mut stats = Self::default();
        for hunk in hunks {
            for line in &hunk.lines {
                match line.kind {
                    DiffLineKind::Addition => {
                        stats.additions = stats.additions.saturating_add(1);
                    }
                    DiffLineKind::Deletion => {
                        stats.deletions = stats.deletions.saturating_add(1);
                    }
                    DiffLineKind::Context => {}
                }
            }
        }
        stats
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiff {
    path: RepoPath,
    old_path: Option<RepoPath>,
    scope: DiffScope,
    is_binary: bool,
    mode_changed: bool,
    hunks: Vec<DiffHunk>,
    stats: DiffStats,
}

impl FileDiff {
    pub fn new(
        path: RepoPath,
        old_path: Option<RepoPath>,
        scope: DiffScope,
        is_binary: bool,
        mode_changed: bool,
        hunks: Vec<DiffHunk>,
    ) -> Result<Self, DiffModelError> {
        if let Some(old) = old_path.as_ref() {
            if old == &path {
                return Err(DiffModelError::OldPathMatchesPath);
            }
            if scope == DiffScope::Untracked {
                return Err(DiffModelError::UntrackedDiffCannotHaveOldPath);
            }
        }
        if is_binary && !hunks.is_empty() {
            return Err(DiffModelError::BinaryDiffCannotContainHunks);
        }
        let stats = DiffStats::from_hunks(&hunks);
        Ok(Self {
            path,
            old_path,
            scope,
            is_binary,
            mode_changed,
            hunks,
            stats,
        })
    }

    pub fn empty(
        path: RepoPath,
        old_path: Option<RepoPath>,
        scope: DiffScope,
    ) -> Result<Self, DiffModelError> {
        Self::new(path, old_path, scope, false, false, Vec::new())
    }

    pub fn binary(
        path: RepoPath,
        old_path: Option<RepoPath>,
        scope: DiffScope,
    ) -> Result<Self, DiffModelError> {
        Self::new(path, old_path, scope, true, false, Vec::new())
    }

    pub fn mode_only(
        path: RepoPath,
        old_path: Option<RepoPath>,
        scope: DiffScope,
    ) -> Result<Self, DiffModelError> {
        Self::new(path, old_path, scope, false, true, Vec::new())
    }

    pub fn path(&self) -> &RepoPath {
        &self.path
    }

    pub fn old_path(&self) -> Option<&RepoPath> {
        self.old_path.as_ref()
    }

    pub fn scope(&self) -> DiffScope {
        self.scope
    }

    pub fn is_binary(&self) -> bool {
        self.is_binary
    }

    pub fn mode_changed(&self) -> bool {
        self.mode_changed
    }

    pub fn hunks(&self) -> &[DiffHunk] {
        &self.hunks
    }

    pub fn stats(&self) -> DiffStats {
        self.stats
    }

    pub fn is_empty(&self) -> bool {
        !self.is_binary && !self.mode_changed && self.hunks.is_empty()
    }

    pub fn is_mode_only(&self) -> bool {
        !self.is_binary && self.mode_changed && self.hunks.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(value: &str) -> RepoPath {
        RepoPath::parse(value).expect("valid test path")
    }

    fn context(old: u32, new: u32, content: &str) -> DiffLine {
        DiffLine::new(DiffLineKind::Context, Some(old), Some(new), content, false)
            .expect("valid context line")
    }

    fn addition(new: u32, content: &str) -> DiffLine {
        DiffLine::new(DiffLineKind::Addition, None, Some(new), content, false)
            .expect("valid addition line")
    }

    fn deletion(old: u32, content: &str) -> DiffLine {
        DiffLine::new(DiffLineKind::Deletion, Some(old), None, content, false)
            .expect("valid deletion line")
    }

    #[test]
    fn accepts_relative_repo_paths() {
        for value in [
            "src/main.rs",
            "folder/sub/file.txt",
            "a b/c-d_e.rs",
            "файл.txt",
            "dir/файл.txt",
        ] {
            let parsed = RepoPath::parse(value).expect("valid path");
            assert_eq!(parsed.as_str(), value);
            assert_eq!(parsed.to_string(), value);
            assert_eq!(value.parse::<RepoPath>().expect("FromStr"), parsed);
        }
        assert_eq!(
            RepoPath::from_bytes(b"src/lib.rs").expect("utf8 bytes"),
            path("src/lib.rs")
        );
    }

    #[test]
    fn rejects_absolute_drive_and_unc_paths() {
        assert_eq!(RepoPath::parse("").unwrap_err(), RepoPathError::Empty);
        assert_eq!(
            RepoPath::parse("/etc/passwd").unwrap_err(),
            RepoPathError::Absolute
        );
        assert_eq!(
            RepoPath::parse("//server/share/file").unwrap_err(),
            RepoPathError::Unc
        );
        assert_eq!(
            RepoPath::parse(r"\\server\share\file").unwrap_err(),
            RepoPathError::Unc
        );
        assert_eq!(
            RepoPath::parse(r"C:\repo\file").unwrap_err(),
            RepoPathError::DriveAbsolute
        );
        assert_eq!(
            RepoPath::parse("C:/repo/file").unwrap_err(),
            RepoPathError::DriveAbsolute
        );
        assert_eq!(
            RepoPath::parse("C:relative").unwrap_err(),
            RepoPathError::DriveRelative
        );
        assert_eq!(
            RepoPath::parse(r"\server\share").unwrap_err(),
            RepoPathError::BackslashSeparator
        );
    }

    #[test]
    fn rejects_traversal_empty_components_invalid_separators_and_controls() {
        for (value, expected) in [
            ("..", RepoPathError::ParentTraversal),
            (".", RepoPathError::CurrentDirectory),
            ("../secret", RepoPathError::ParentTraversal),
            ("a/../b", RepoPathError::ParentTraversal),
            ("a/./b", RepoPathError::CurrentDirectory),
            ("a//b", RepoPathError::EmptyComponent),
            ("a/", RepoPathError::EmptyComponent),
            (r"a\b", RepoPathError::BackslashSeparator),
            ("a\0b", RepoPathError::NulCharacter),
            ("a\nb", RepoPathError::ControlCharacter),
            ("a\tb", RepoPathError::ControlCharacter),
            ("file:stream", RepoPathError::ReservedCharacter),
        ] {
            assert_eq!(
                RepoPath::parse(value).unwrap_err(),
                expected,
                "value {value:?}"
            );
        }
        assert_eq!(
            RepoPath::from_bytes(&[0xff, 0xfe]).unwrap_err(),
            RepoPathError::InvalidUtf8
        );
    }

    #[test]
    fn supports_all_change_statuses_and_independent_staged_unstaged_state() {
        let all_statuses = [
            ChangeStatus::None,
            ChangeStatus::Modified,
            ChangeStatus::Added,
            ChangeStatus::Deleted,
            ChangeStatus::Renamed,
            ChangeStatus::Copied,
            ChangeStatus::TypeChanged,
            ChangeStatus::Unmerged,
            ChangeStatus::Untracked,
        ];
        for status in all_statuses {
            assert_eq!(status, status);
        }

        let staged_changed = ChangedFile::new(
            path("src/lib.rs"),
            None,
            ChangeStatus::Modified,
            ChangeStatus::None,
        )
        .expect("staged modified");
        assert!(staged_changed.has_staged_changes());
        assert!(!staged_changed.has_unstaged_changes());

        let both_changed = ChangedFile::new(
            path("src/lib.rs"),
            None,
            ChangeStatus::Modified,
            ChangeStatus::Modified,
        )
        .expect("staged and unstaged modified");
        assert!(both_changed.has_staged_changes());
        assert!(both_changed.has_unstaged_changes());

        let unstaged_deleted = ChangedFile::new(
            path("src/lib.rs"),
            None,
            ChangeStatus::None,
            ChangeStatus::Deleted,
        )
        .expect("unstaged deleted");
        assert!(!unstaged_deleted.has_staged_changes());
        assert!(unstaged_deleted.has_unstaged_changes());

        let untracked = ChangedFile::new(
            path("new.txt"),
            None,
            ChangeStatus::None,
            ChangeStatus::Untracked,
        )
        .expect("untracked");
        assert!(untracked.is_untracked());
        assert!(!untracked.has_staged_changes());

        let renamed = ChangedFile::new(
            path("src/new.rs"),
            Some(path("src/old.rs")),
            ChangeStatus::Renamed,
            ChangeStatus::None,
        )
        .expect("renamed");
        assert_eq!(renamed.original_path(), Some(&path("src/old.rs")));
    }

    #[test]
    fn changed_file_rejects_invalid_combinations() {
        assert_eq!(
            ChangedFile::new(path("a"), None, ChangeStatus::None, ChangeStatus::None).unwrap_err(),
            ChangedFileError::NoChange
        );
        assert_eq!(
            ChangedFile::new(path("a"), None, ChangeStatus::Untracked, ChangeStatus::None)
                .unwrap_err(),
            ChangedFileError::InvalidUntrackedState
        );
        assert_eq!(
            ChangedFile::new(
                path("a"),
                None,
                ChangeStatus::Modified,
                ChangeStatus::Untracked
            )
            .unwrap_err(),
            ChangedFileError::InvalidUntrackedState
        );
        assert_eq!(
            ChangedFile::new(path("a"), None, ChangeStatus::Renamed, ChangeStatus::None)
                .unwrap_err(),
            ChangedFileError::MissingOriginalPath
        );
        assert_eq!(
            ChangedFile::new(
                path("a"),
                Some(path("b")),
                ChangeStatus::Modified,
                ChangeStatus::None
            )
            .unwrap_err(),
            ChangedFileError::UnexpectedOriginalPath
        );
        assert_eq!(
            ChangedFile::new(
                path("a"),
                Some(path("a")),
                ChangeStatus::Renamed,
                ChangeStatus::None
            )
            .unwrap_err(),
            ChangedFileError::OriginalPathMatchesPath
        );
    }

    #[test]
    fn supports_diff_scopes_line_kinds_stats_and_no_newline_marker() {
        let scopes = [DiffScope::Staged, DiffScope::Unstaged, DiffScope::Untracked];
        assert_eq!(scopes.len(), 3);

        let kinds = [
            DiffLineKind::Context,
            DiffLineKind::Addition,
            DiffLineKind::Deletion,
        ];
        assert_eq!(kinds.len(), 3);

        let addition_without_newline =
            DiffLine::new(DiffLineKind::Addition, None, Some(1), "text", true)
                .expect("addition no newline");
        assert!(addition_without_newline.no_newline());
        assert_eq!(addition_without_newline.content(), "text");

        assert_eq!(DiffStats::default(), DiffStats::new(0, 0));
        assert_eq!(DiffStats::new(2, 1).additions, 2);
        assert_eq!(DiffStats::new(2, 1).deletions, 1);
    }

    #[test]
    fn rejects_invalid_diff_line_numbers() {
        assert_eq!(
            DiffLine::new(DiffLineKind::Context, Some(1), None, "x", false).unwrap_err(),
            DiffModelError::InvalidLineNumbers
        );
        assert_eq!(
            DiffLine::new(DiffLineKind::Addition, Some(1), Some(1), "x", false).unwrap_err(),
            DiffModelError::InvalidLineNumbers
        );
        assert_eq!(
            DiffLine::new(DiffLineKind::Deletion, None, None, "x", false).unwrap_err(),
            DiffModelError::InvalidLineNumbers
        );
        assert_eq!(
            DiffLine::new(DiffLineKind::Addition, None, Some(0), "x", false).unwrap_err(),
            DiffModelError::NonPositiveLineNumber
        );
    }

    #[test]
    fn supports_multi_hunk_diff_with_stats() {
        let hunk1 = DiffHunk::new(
            1,
            2,
            1,
            2,
            "fn a()",
            vec![
                context(1, 1, "fn a() {"),
                deletion(2, "    old();"),
                addition(2, "    new();"),
            ],
        )
        .expect("hunk 1");
        let hunk2 = DiffHunk::new(
            10,
            1,
            10,
            2,
            "fn b()",
            vec![context(10, 10, "fn b() {"), addition(11, "    extra();")],
        )
        .expect("hunk 2");
        let diff = FileDiff::new(
            path("src/lib.rs"),
            None,
            DiffScope::Unstaged,
            false,
            false,
            vec![hunk1, hunk2],
        )
        .expect("multi-hunk diff");
        assert_eq!(diff.hunks().len(), 2);
        assert_eq!(diff.stats(), DiffStats::new(2, 1));
        assert!(!diff.is_empty());
    }

    #[test]
    fn supports_untracked_synthetic_diff() {
        let hunk = DiffHunk::new(
            0,
            0,
            1,
            2,
            "",
            vec![addition(1, "first"), addition(2, "second")],
        )
        .expect("synthetic untracked hunk");
        let diff = FileDiff::new(
            path("notes.txt"),
            None,
            DiffScope::Untracked,
            false,
            false,
            vec![hunk],
        )
        .expect("synthetic untracked diff");
        assert_eq!(diff.scope(), DiffScope::Untracked);
        assert_eq!(diff.stats(), DiffStats::new(2, 0));
        assert_eq!(diff.hunks()[0].old_lines(), 0);
    }

    #[test]
    fn supports_empty_binary_rename_and_mode_only_diffs() {
        let empty =
            FileDiff::empty(path("src/lib.rs"), None, DiffScope::Unstaged).expect("empty diff");
        assert!(empty.is_empty());
        assert_eq!(empty.stats(), DiffStats::new(0, 0));

        let binary = FileDiff::binary(path("assets/logo.png"), None, DiffScope::Staged)
            .expect("binary diff");
        assert!(binary.is_binary());
        assert!(binary.hunks().is_empty());
        assert_eq!(binary.stats(), DiffStats::new(0, 0));
        assert!(FileDiff::new(
            path("assets/logo.png"),
            None,
            DiffScope::Staged,
            true,
            false,
            vec![DiffHunk::new(1, 1, 1, 1, "", vec![context(1, 1, "x")]).expect("hunk")],
        )
        .is_err());

        let renamed = FileDiff::empty(
            path("src/new.rs"),
            Some(path("src/old.rs")),
            DiffScope::Staged,
        )
        .expect("rename diff");
        assert_eq!(renamed.path(), &path("src/new.rs"));
        assert_eq!(renamed.old_path(), Some(&path("src/old.rs")));
        assert!(FileDiff::empty(
            path("src/new.rs"),
            Some(path("src/new.rs")),
            DiffScope::Staged,
        )
        .is_err());

        let mode_only = FileDiff::mode_only(path("scripts/run.sh"), None, DiffScope::Staged)
            .expect("mode-only diff");
        assert!(mode_only.mode_changed());
        assert!(mode_only.is_mode_only());
        assert!(!mode_only.is_empty());
        assert!(mode_only.hunks().is_empty());
    }

    #[test]
    fn rejects_invalid_hunk_counts_sequences_and_starts() {
        assert_eq!(
            DiffHunk::new(1, 2, 1, 2, "", vec![context(1, 1, "x")]).unwrap_err(),
            DiffModelError::HunkLineCountMismatch
        );
        assert_eq!(
            DiffHunk::new(1, 1, 1, 1, "", vec![context(2, 1, "x")]).unwrap_err(),
            DiffModelError::LineNumberOutOfSequence
        );
        assert_eq!(
            DiffHunk::new(0, 1, 1, 1, "", vec![context(1, 1, "x")]).unwrap_err(),
            DiffModelError::HunkStartMismatch
        );
        let insertion_after_line_two = DiffHunk::new(2, 0, 3, 1, "line2", vec![addition(3, "x")])
            .expect("zero-count old range with non-zero start is valid");
        assert_eq!(insertion_after_line_two.old_start(), 2);
        assert_eq!(insertion_after_line_two.old_lines(), 0);
        assert!(FileDiff::new(
            path("a"),
            Some(path("b")),
            DiffScope::Untracked,
            false,
            false,
            Vec::new(),
        )
        .is_err());
    }
}
