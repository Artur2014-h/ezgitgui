use std::fmt;

use crate::domain::changes::{ChangeStatus, FileStatus, RepoPath, RepoPathError};

/// Which porcelain v2 record produced a status entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    Ordinary,
    Renamed,
    Copied,
    Unmerged,
    Untracked,
    Ignored,
}

/// One parsed porcelain v2 `-z` status entry. Paths are kept as raw bytes so
/// non-UTF-8 filenames are never converted lossily.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    kind: StatusKind,
    status: FileStatus,
    path: Vec<u8>,
    original_path: Option<Vec<u8>>,
    similarity_score: Option<u8>,
}

impl StatusEntry {
    pub fn kind(&self) -> StatusKind {
        self.kind
    }

    pub fn status(&self) -> FileStatus {
        self.status
    }

    pub fn index_status(&self) -> ChangeStatus {
        self.status.index
    }

    pub fn worktree_status(&self) -> ChangeStatus {
        self.status.worktree
    }

    /// Original repository path bytes exactly as emitted by Git.
    pub fn path_bytes(&self) -> &[u8] {
        &self.path
    }

    /// Original rename/copy source path bytes exactly as emitted by Git.
    pub fn original_path_bytes(&self) -> Option<&[u8]> {
        self.original_path.as_deref()
    }

    pub fn similarity_score(&self) -> Option<u8> {
        self.similarity_score
    }

    /// Strict conversion to the domain path type. Invalid UTF-8 is rejected,
    /// never replaced with replacement characters.
    pub fn try_path(&self) -> Result<RepoPath, RepoPathError> {
        RepoPath::from_bytes(&self.path)
    }

    /// Strict conversion of the optional source path to the domain path type.
    pub fn try_original_path(&self) -> Result<Option<RepoPath>, RepoPathError> {
        match self.original_path.as_deref() {
            Some(bytes) => RepoPath::from_bytes(bytes).map(Some),
            None => Ok(None),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedStatus {
    entries: Vec<StatusEntry>,
}

impl ParsedStatus {
    pub fn parse(input: &[u8]) -> Result<Self, StatusParseError> {
        parse_status(input)
    }

    pub fn entries(&self) -> &[StatusEntry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn into_entries(self) -> Vec<StatusEntry> {
        self.entries
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusParseErrorKind {
    MissingNulTerminator,
    EmptyRecord,
    UnknownRecordType,
    MalformedRecord,
    FieldCountMismatch,
    InvalidStatusCharacter,
    InvalidStatusCombination,
    InvalidSubmoduleState,
    InvalidMode,
    InvalidObjectId,
    InvalidRenameScore,
    InvalidPath,
    MissingOriginalPath,
    OriginalPathMatchesPath,
}

impl fmt::Display for StatusParseErrorKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::MissingNulTerminator => "missing NUL terminator",
            Self::EmptyRecord => "empty status record",
            Self::UnknownRecordType => "unknown status record type",
            Self::MalformedRecord => "malformed status record",
            Self::FieldCountMismatch => "unexpected record field count",
            Self::InvalidStatusCharacter => "invalid status character",
            Self::InvalidStatusCombination => "invalid staged/unstaged status combination",
            Self::InvalidSubmoduleState => "invalid submodule state field",
            Self::InvalidMode => "invalid file mode field",
            Self::InvalidObjectId => "invalid object id field",
            Self::InvalidRenameScore => "invalid rename/copy score field",
            Self::InvalidPath => "invalid or empty path",
            Self::MissingOriginalPath => "missing NUL-terminated original path",
            Self::OriginalPathMatchesPath => "original path matches current path",
        })
    }
}

/// Safe parsing error: contains only kind and numeric position, never raw Git
/// output or path bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusParseError {
    kind: StatusParseErrorKind,
    record_index: usize,
    offset: usize,
}

impl StatusParseError {
    fn new(kind: StatusParseErrorKind, record_index: usize, offset: usize) -> Self {
        Self {
            kind,
            record_index,
            offset,
        }
    }

    pub fn kind(&self) -> StatusParseErrorKind {
        self.kind
    }

    /// Zero-based index of the parsed status entry.
    pub fn record_index(&self) -> usize {
        self.record_index
    }

    /// Byte offset in the parser input where the record starts.
    pub fn offset(&self) -> usize {
        self.offset
    }
}

impl fmt::Display for StatusParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "invalid git status output at record {} (byte {}): {}",
            self.record_index, self.offset, self.kind
        )
    }
}

impl std::error::Error for StatusParseError {}

pub fn parse_status(input: &[u8]) -> Result<ParsedStatus, StatusParseError> {
    if input.is_empty() {
        return Ok(ParsedStatus {
            entries: Vec::new(),
        });
    }

    let mut entries = Vec::new();
    let mut position = 0_usize;
    let mut record_index = 0_usize;

    while position < input.len() {
        let relative_end = input[position..]
            .iter()
            .position(|byte| *byte == 0)
            .ok_or_else(|| {
                StatusParseError::new(
                    StatusParseErrorKind::MissingNulTerminator,
                    record_index,
                    position,
                )
            })?;
        let record_end = position + relative_end;
        let record = &input[position..record_end];
        let record_offset = position;
        if record.is_empty() {
            return Err(StatusParseError::new(
                StatusParseErrorKind::EmptyRecord,
                record_index,
                record_offset,
            ));
        }

        let record_type = record[0];
        if record.len() < 2 || record[1] != b' ' {
            return Err(StatusParseError::new(
                StatusParseErrorKind::MalformedRecord,
                record_index,
                record_offset,
            ));
        }
        let body = &record[2..];

        let (entry, next_position) = match record_type {
            b'1' => (
                parse_ordinary(body, record_index, record_offset)?,
                record_end + 1,
            ),
            b'2' => {
                let (original_path, next_position) = read_next_record(
                    input,
                    record_end + 1,
                    record_index + 1,
                    record_end + 1,
                    StatusParseErrorKind::MissingOriginalPath,
                )?;
                (
                    parse_renamed_or_copied(body, original_path, record_index, record_offset)?,
                    next_position,
                )
            }
            b'u' => (
                parse_unmerged(body, record_index, record_offset)?,
                record_end + 1,
            ),
            b'?' => (
                parse_simple(
                    body,
                    StatusKind::Untracked,
                    FileStatus::new(ChangeStatus::None, ChangeStatus::Untracked),
                    record_index,
                    record_offset,
                )?,
                record_end + 1,
            ),
            b'!' => (
                parse_simple(
                    body,
                    StatusKind::Ignored,
                    FileStatus::new(ChangeStatus::None, ChangeStatus::None),
                    record_index,
                    record_offset,
                )?,
                record_end + 1,
            ),
            _ => {
                return Err(StatusParseError::new(
                    StatusParseErrorKind::UnknownRecordType,
                    record_index,
                    record_offset,
                ));
            }
        };

        entries.push(entry);
        position = next_position;
        record_index += 1;
    }

    Ok(ParsedStatus { entries })
}

fn read_next_record(
    input: &[u8],
    start: usize,
    record_index: usize,
    offset: usize,
    missing_kind: StatusParseErrorKind,
) -> Result<(&[u8], usize), StatusParseError> {
    if start >= input.len() {
        return Err(StatusParseError::new(missing_kind, record_index, offset));
    }
    let relative_end = input[start..]
        .iter()
        .position(|byte| *byte == 0)
        .ok_or_else(|| StatusParseError::new(missing_kind, record_index, offset))?;
    let end = start + relative_end;
    Ok((&input[start..end], end + 1))
}

struct FieldCursor<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> FieldCursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn next_token(&mut self) -> Result<&'a [u8], StatusParseErrorKind> {
        if self.position >= self.bytes.len() {
            return Err(StatusParseErrorKind::FieldCountMismatch);
        }
        let start = self.position;
        let relative_end = self.bytes[start..]
            .iter()
            .position(|byte| *byte == b' ')
            .ok_or(StatusParseErrorKind::FieldCountMismatch)?;
        let end = start + relative_end;
        if end == start {
            return Err(StatusParseErrorKind::FieldCountMismatch);
        }
        self.position = end + 1;
        Ok(&self.bytes[start..end])
    }

    fn remaining(&self) -> &'a [u8] {
        &self.bytes[self.position..]
    }
}

fn status_error(
    kind: StatusParseErrorKind,
    record_index: usize,
    offset: usize,
) -> StatusParseError {
    StatusParseError::new(kind, record_index, offset)
}

fn validate_at<T>(
    result: Result<T, StatusParseErrorKind>,
    record_index: usize,
    offset: usize,
) -> Result<T, StatusParseError> {
    result.map_err(|kind| status_error(kind, record_index, offset))
}

fn parse_ordinary(
    body: &[u8],
    record_index: usize,
    offset: usize,
) -> Result<StatusEntry, StatusParseError> {
    let mut cursor = FieldCursor::new(body);
    let xy = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let sub = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let mode_head = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let mode_index = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let mode_worktree = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let oid_head = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let oid_index = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let path = cursor.remaining();
    if path.is_empty() {
        return Err(status_error(
            StatusParseErrorKind::InvalidPath,
            record_index,
            offset,
        ));
    }

    validate_at(validate_submodule(sub), record_index, offset)?;
    validate_at(validate_mode(mode_head), record_index, offset)?;
    validate_at(validate_mode(mode_index), record_index, offset)?;
    validate_at(validate_mode(mode_worktree), record_index, offset)?;
    validate_at(validate_oid_pair(oid_head, oid_index), record_index, offset)?;
    let status = validate_at(parse_xy(xy), record_index, offset)?;
    if matches!(status.index, ChangeStatus::Renamed | ChangeStatus::Copied)
        || matches!(
            status.worktree,
            ChangeStatus::Renamed | ChangeStatus::Copied
        )
        || status.index == ChangeStatus::Unmerged
        || status.worktree == ChangeStatus::Unmerged
        || status.is_unmodified()
    {
        return Err(status_error(
            StatusParseErrorKind::InvalidStatusCombination,
            record_index,
            offset,
        ));
    }

    Ok(StatusEntry {
        kind: StatusKind::Ordinary,
        status,
        path: path.to_vec(),
        original_path: None,
        similarity_score: None,
    })
}

fn parse_renamed_or_copied(
    body: &[u8],
    original_path: &[u8],
    record_index: usize,
    offset: usize,
) -> Result<StatusEntry, StatusParseError> {
    let mut cursor = FieldCursor::new(body);
    let xy = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let sub = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let mode_head = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let mode_index = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let mode_worktree = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let oid_head = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let oid_index = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let score_field = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let path = cursor.remaining();
    if path.is_empty() {
        return Err(status_error(
            StatusParseErrorKind::InvalidPath,
            record_index,
            offset,
        ));
    }
    if original_path.is_empty() {
        return Err(status_error(
            StatusParseErrorKind::MissingOriginalPath,
            record_index,
            offset,
        ));
    }
    if path == original_path {
        return Err(status_error(
            StatusParseErrorKind::OriginalPathMatchesPath,
            record_index,
            offset,
        ));
    }

    validate_at(validate_submodule(sub), record_index, offset)?;
    validate_at(validate_mode(mode_head), record_index, offset)?;
    validate_at(validate_mode(mode_index), record_index, offset)?;
    validate_at(validate_mode(mode_worktree), record_index, offset)?;
    validate_at(validate_oid_pair(oid_head, oid_index), record_index, offset)?;
    let (similarity_kind, score) =
        validate_at(parse_rename_score(score_field), record_index, offset)?;
    let status = validate_at(parse_xy(xy), record_index, offset)?;

    let has_renamed =
        status.index == ChangeStatus::Renamed || status.worktree == ChangeStatus::Renamed;
    let has_copied =
        status.index == ChangeStatus::Copied || status.worktree == ChangeStatus::Copied;
    if has_renamed && has_copied || status.is_unmodified() {
        return Err(status_error(
            StatusParseErrorKind::InvalidStatusCombination,
            record_index,
            offset,
        ));
    }
    let kind = match similarity_kind {
        b'R' if has_renamed && !has_copied => StatusKind::Renamed,
        b'C' if has_copied && !has_renamed => StatusKind::Copied,
        _ => {
            return Err(status_error(
                StatusParseErrorKind::InvalidRenameScore,
                record_index,
                offset,
            ));
        }
    };

    Ok(StatusEntry {
        kind,
        status,
        path: path.to_vec(),
        original_path: Some(original_path.to_vec()),
        similarity_score: Some(score),
    })
}

fn parse_unmerged(
    body: &[u8],
    record_index: usize,
    offset: usize,
) -> Result<StatusEntry, StatusParseError> {
    let mut cursor = FieldCursor::new(body);
    let xy = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let sub = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let mode_1 = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let mode_2 = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let mode_3 = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let mode_worktree = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let oid_1 = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let oid_2 = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let oid_3 = cursor
        .next_token()
        .map_err(|kind| status_error(kind, record_index, offset))?;
    let path = cursor.remaining();
    if path.is_empty() {
        return Err(status_error(
            StatusParseErrorKind::InvalidPath,
            record_index,
            offset,
        ));
    }

    validate_at(validate_submodule(sub), record_index, offset)?;
    validate_at(validate_mode(mode_1), record_index, offset)?;
    validate_at(validate_mode(mode_2), record_index, offset)?;
    validate_at(validate_mode(mode_3), record_index, offset)?;
    validate_at(validate_mode(mode_worktree), record_index, offset)?;
    validate_at(
        validate_oid_triple(oid_1, oid_2, oid_3),
        record_index,
        offset,
    )?;

    if !matches!(xy, b"DD" | b"AU" | b"UD" | b"UA" | b"DU" | b"AA" | b"UU") {
        return Err(status_error(
            StatusParseErrorKind::InvalidStatusCombination,
            record_index,
            offset,
        ));
    }

    Ok(StatusEntry {
        kind: StatusKind::Unmerged,
        status: FileStatus::new(ChangeStatus::Unmerged, ChangeStatus::Unmerged),
        path: path.to_vec(),
        original_path: None,
        similarity_score: None,
    })
}

fn parse_simple(
    body: &[u8],
    kind: StatusKind,
    status: FileStatus,
    record_index: usize,
    offset: usize,
) -> Result<StatusEntry, StatusParseError> {
    if body.is_empty() {
        return Err(status_error(
            StatusParseErrorKind::InvalidPath,
            record_index,
            offset,
        ));
    }
    Ok(StatusEntry {
        kind,
        status,
        path: body.to_vec(),
        original_path: None,
        similarity_score: None,
    })
}

fn parse_xy(xy: &[u8]) -> Result<FileStatus, StatusParseErrorKind> {
    if xy.len() != 2 {
        return Err(StatusParseErrorKind::InvalidStatusCharacter);
    }
    let index = parse_status_character(xy[0])?;
    let worktree = parse_status_character(xy[1])?;
    Ok(FileStatus::new(index, worktree))
}

fn parse_status_character(byte: u8) -> Result<ChangeStatus, StatusParseErrorKind> {
    match byte {
        b'.' => Ok(ChangeStatus::None),
        b'M' => Ok(ChangeStatus::Modified),
        b'A' => Ok(ChangeStatus::Added),
        b'D' => Ok(ChangeStatus::Deleted),
        b'R' => Ok(ChangeStatus::Renamed),
        b'C' => Ok(ChangeStatus::Copied),
        b'T' => Ok(ChangeStatus::TypeChanged),
        b'U' => Ok(ChangeStatus::Unmerged),
        _ => Err(StatusParseErrorKind::InvalidStatusCharacter),
    }
}

fn parse_rename_score(score: &[u8]) -> Result<(u8, u8), StatusParseErrorKind> {
    let (kind, digits) = score
        .split_first()
        .ok_or(StatusParseErrorKind::InvalidRenameScore)?;
    if !matches!(*kind, b'R' | b'C') || digits.is_empty() || digits.len() > 3 {
        return Err(StatusParseErrorKind::InvalidRenameScore);
    }
    let mut value = 0_u16;
    for digit in digits {
        if !digit.is_ascii_digit() {
            return Err(StatusParseErrorKind::InvalidRenameScore);
        }
        value = value * 10 + u16::from(*digit - b'0');
    }
    if value > 100 {
        return Err(StatusParseErrorKind::InvalidRenameScore);
    }
    Ok((*kind, value as u8))
}

fn validate_submodule(sub: &[u8]) -> Result<(), StatusParseErrorKind> {
    if sub.len() != 4 {
        return Err(StatusParseErrorKind::InvalidSubmoduleState);
    }
    if sub[0] == b'N' {
        if &sub[1..] == b"..." {
            return Ok(());
        }
        return Err(StatusParseErrorKind::InvalidSubmoduleState);
    }
    if sub[0] == b'S'
        && sub[1..]
            .iter()
            .all(|byte| matches!(*byte, b'.' | b'M' | b'C' | b'U' | b'?'))
    {
        return Ok(());
    }
    Err(StatusParseErrorKind::InvalidSubmoduleState)
}

fn validate_mode(mode: &[u8]) -> Result<(), StatusParseErrorKind> {
    if mode.len() != 6 || !mode.iter().all(|byte| matches!(*byte, b'0'..=b'7')) {
        return Err(StatusParseErrorKind::InvalidMode);
    }
    Ok(())
}

fn validate_oid_pair(oid_1: &[u8], oid_2: &[u8]) -> Result<(), StatusParseErrorKind> {
    if !is_valid_oid(oid_1) || !is_valid_oid(oid_2) || oid_1.len() != oid_2.len() {
        return Err(StatusParseErrorKind::InvalidObjectId);
    }
    Ok(())
}

fn validate_oid_triple(
    oid_1: &[u8],
    oid_2: &[u8],
    oid_3: &[u8],
) -> Result<(), StatusParseErrorKind> {
    if !is_valid_oid(oid_1)
        || !is_valid_oid(oid_2)
        || !is_valid_oid(oid_3)
        || oid_1.len() != oid_2.len()
        || oid_1.len() != oid_3.len()
    {
        return Err(StatusParseErrorKind::InvalidObjectId);
    }
    Ok(())
}

fn is_valid_oid(oid: &[u8]) -> bool {
    (oid.len() == 40 || oid.len() == 64) && oid.iter().all(u8::is_ascii_hexdigit)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OID_A: &str = "1111111111111111111111111111111111111111";
    const OID_B: &str = "2222222222222222222222222222222222222222";
    const OID_C: &str = "3333333333333333333333333333333333333333";

    fn ordinary(xy: &str, path: &str) -> String {
        format!("1 {xy} N... 100644 100644 100644 {OID_A} {OID_B} {path}\0")
    }

    fn parse_one(input: &str) -> StatusEntry {
        let parsed = parse_status(input.as_bytes()).expect("status parses");
        assert_eq!(parsed.len(), 1);
        parsed.entries()[0].clone()
    }

    #[test]
    fn parses_empty_output_as_empty_status() {
        let parsed = parse_status(b"").expect("empty status");
        assert!(parsed.is_empty());
        assert_eq!(parsed.len(), 0);
        assert!(parsed.entries().is_empty());
    }

    #[test]
    fn parses_ordinary_modified_staged_unstaged_and_both() {
        let staged = parse_one(&ordinary("M.", "src/staged.rs"));
        assert_eq!(staged.kind(), StatusKind::Ordinary);
        assert_eq!(staged.index_status(), ChangeStatus::Modified);
        assert_eq!(staged.worktree_status(), ChangeStatus::None);
        assert_eq!(
            staged.status(),
            FileStatus::new(ChangeStatus::Modified, ChangeStatus::None)
        );
        assert_eq!(staged.path_bytes(), b"src/staged.rs");
        assert_eq!(staged.similarity_score(), None);

        let unstaged = parse_one(&ordinary(".M", "src/unstaged.rs"));
        assert_eq!(unstaged.index_status(), ChangeStatus::None);
        assert_eq!(unstaged.worktree_status(), ChangeStatus::Modified);

        let both = parse_one(&ordinary("MM", "src/both.rs"));
        assert_eq!(both.index_status(), ChangeStatus::Modified);
        assert_eq!(both.worktree_status(), ChangeStatus::Modified);
        assert!(!both.status().is_unmodified());
    }

    #[test]
    fn parses_added_deleted_and_type_changed_statuses() {
        for (xy, index, worktree) in [
            ("A.", ChangeStatus::Added, ChangeStatus::None),
            (".A", ChangeStatus::None, ChangeStatus::Added),
            ("D.", ChangeStatus::Deleted, ChangeStatus::None),
            (".D", ChangeStatus::None, ChangeStatus::Deleted),
            ("T.", ChangeStatus::TypeChanged, ChangeStatus::None),
            (".T", ChangeStatus::None, ChangeStatus::TypeChanged),
        ] {
            let entry = parse_one(&ordinary(xy, "file.txt"));
            assert_eq!(entry.index_status(), index, "XY {xy}");
            assert_eq!(entry.worktree_status(), worktree, "XY {xy}");
        }
    }

    #[test]
    fn parses_untracked_and_ignored_entries() {
        let untracked = parse_one("? new file.txt\0");
        assert_eq!(untracked.kind(), StatusKind::Untracked);
        assert_eq!(untracked.path_bytes(), b"new file.txt");
        assert_eq!(untracked.index_status(), ChangeStatus::None);
        assert_eq!(untracked.worktree_status(), ChangeStatus::Untracked);
        assert_eq!(untracked.original_path_bytes(), None);

        let ignored = parse_one("! cache.tmp\0");
        assert_eq!(ignored.kind(), StatusKind::Ignored);
        assert_eq!(ignored.path_bytes(), b"cache.tmp");
        assert_eq!(ignored.index_status(), ChangeStatus::None);
        assert_eq!(ignored.worktree_status(), ChangeStatus::None);
    }

    #[test]
    fn parses_renamed_and_copied_entries_with_source_path_and_score() {
        let rename_input = format!(
            "2 R. N... 100644 100644 100644 {OID_A} {OID_B} R095 new name.txt\0old name.txt\0"
        );
        let renamed = parse_one(&rename_input);
        assert_eq!(renamed.kind(), StatusKind::Renamed);
        assert_eq!(renamed.index_status(), ChangeStatus::Renamed);
        assert_eq!(renamed.worktree_status(), ChangeStatus::None);
        assert_eq!(renamed.path_bytes(), b"new name.txt");
        assert_eq!(
            renamed.original_path_bytes(),
            Some(b"old name.txt".as_slice())
        );
        assert_eq!(renamed.similarity_score(), Some(95));

        let copy_input = format!(
            "2 C. N... 100644 100644 100644 {OID_A} {OID_B} C085 copy name.txt\0source name.txt\0"
        );
        let copied = parse_one(&copy_input);
        assert_eq!(copied.kind(), StatusKind::Copied);
        assert_eq!(copied.index_status(), ChangeStatus::Copied);
        assert_eq!(
            copied.original_path_bytes(),
            Some(b"source name.txt".as_slice())
        );
        assert_eq!(copied.similarity_score(), Some(85));
    }

    #[test]
    fn parses_unmerged_entry() {
        let input = format!(
            "u UU N... 100644 100644 100644 100644 {OID_A} {OID_B} {OID_C} conflict file.txt\0"
        );
        let entry = parse_one(&input);
        assert_eq!(entry.kind(), StatusKind::Unmerged);
        assert_eq!(entry.index_status(), ChangeStatus::Unmerged);
        assert_eq!(entry.worktree_status(), ChangeStatus::Unmerged);
        assert_eq!(entry.path_bytes(), b"conflict file.txt");
        assert_eq!(entry.original_path_bytes(), None);

        for xy in ["DD", "AU", "UD", "UA", "DU", "AA", "UU"] {
            let input = format!(
                "u {xy} N... 100644 100644 100644 100644 {OID_A} {OID_B} {OID_C} conflict.txt\0"
            );
            assert!(parse_status(input.as_bytes()).is_ok(), "XY {xy}");
        }
    }

    #[test]
    fn preserves_spaces_unicode_and_non_utf8_path_bytes() {
        let spaced = parse_one(&ordinary(".M", "dir/a file with spaces.txt"));
        assert_eq!(spaced.path_bytes(), "dir/a file with spaces.txt".as_bytes());
        assert_eq!(
            spaced.try_path().expect("valid UTF-8 path").as_str(),
            "dir/a file with spaces.txt"
        );

        let unicode = parse_one(&ordinary(".M", "dir/файл.txt"));
        assert_eq!(unicode.path_bytes(), "dir/файл.txt".as_bytes());
        assert_eq!(
            unicode.try_path().expect("valid UTF-8 path").as_str(),
            "dir/файл.txt"
        );

        let mut input = ordinary(".M", "placeholder").into_bytes();
        let marker = b"placeholder";
        let position = input
            .windows(marker.len())
            .position(|window| window == marker)
            .expect("placeholder exists");
        let replacement = b"bad_\xff_name.txt";
        input.splice(
            position..position + marker.len(),
            replacement.iter().copied(),
        );

        let parsed = parse_status(&input).expect("raw non-UTF-8 path bytes are preserved");
        let entry = &parsed.entries()[0];
        assert_eq!(entry.path_bytes(), b"bad_\xff_name.txt");
        assert_eq!(entry.try_path(), Err(RepoPathError::InvalidUtf8));
    }

    #[test]
    fn parses_multiple_records_with_rename_source_path_consumption() {
        let rename =
            format!("2 R. N... 100644 100644 100644 {OID_A} {OID_B} R100 new.txt\0old.txt\0");
        let input = format!("{}{}? untracked.txt\0", ordinary("M.", "first.txt"), rename);
        let parsed = parse_status(input.as_bytes()).expect("multi-record status");
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed.entries()[0].path_bytes(), b"first.txt");
        assert_eq!(parsed.entries()[1].kind(), StatusKind::Renamed);
        assert_eq!(parsed.entries()[1].path_bytes(), b"new.txt");
        assert_eq!(parsed.entries()[2].path_bytes(), b"untracked.txt");
    }

    #[test]
    fn accepts_sha256_object_ids() {
        let oid_a = "a".repeat(64);
        let oid_b = "b".repeat(64);
        let input = format!("1 .M N... 100644 100644 100644 {oid_a} {oid_b} file.txt\0");
        let entry = parse_one(&input);
        assert_eq!(entry.index_status(), ChangeStatus::None);
        assert_eq!(entry.worktree_status(), ChangeStatus::Modified);
    }

    #[test]
    fn rejects_missing_nul_empty_and_unknown_records() {
        let missing_nul = format!("1 .M N... 100644 100644 100644 {OID_A} {OID_B} file.txt");
        assert_eq!(
            parse_status(missing_nul.as_bytes()).unwrap_err().kind(),
            StatusParseErrorKind::MissingNulTerminator
        );
        assert_eq!(
            parse_status(b"\0").unwrap_err().kind(),
            StatusParseErrorKind::EmptyRecord
        );
        assert_eq!(
            parse_status(b"? file.txt\0\0").unwrap_err().kind(),
            StatusParseErrorKind::EmptyRecord
        );
        assert_eq!(
            parse_status(b"X something\0").unwrap_err().kind(),
            StatusParseErrorKind::UnknownRecordType
        );
        assert_eq!(
            parse_status(b"# branch.main\0").unwrap_err().kind(),
            StatusParseErrorKind::UnknownRecordType
        );
    }

    #[test]
    fn rejects_malformed_records_fields_statuses_submodule_and_paths() {
        assert_eq!(
            parse_status(b"1.M N...\0").unwrap_err().kind(),
            StatusParseErrorKind::MalformedRecord
        );
        assert_eq!(
            parse_status(b"?\0").unwrap_err().kind(),
            StatusParseErrorKind::MalformedRecord
        );
        assert_eq!(
            parse_status(b"? \0").unwrap_err().kind(),
            StatusParseErrorKind::InvalidPath
        );
        assert_eq!(
            parse_status(b"! \0").unwrap_err().kind(),
            StatusParseErrorKind::InvalidPath
        );
        assert_eq!(
            parse_status(b"1 .M N... 100644 100644\0")
                .unwrap_err()
                .kind(),
            StatusParseErrorKind::FieldCountMismatch
        );
        assert_eq!(
            parse_status(b"1 Z. N... 100644 100644 100644 1111111111111111111111111111111111111111 2222222222222222222222222222222222222222 f\0")
                .unwrap_err()
                .kind(),
            StatusParseErrorKind::InvalidStatusCharacter
        );
    }

    #[test]
    fn rejects_invalid_status_combinations() {
        for input in [
            ordinary("..", "file.txt"),
            ordinary("R.", "file.txt"),
            ordinary("C.", "file.txt"),
            ordinary("U.", "file.txt"),
            ordinary(".U", "file.txt"),
        ] {
            assert_eq!(
                parse_status(input.as_bytes()).unwrap_err().kind(),
                StatusParseErrorKind::InvalidStatusCombination
            );
        }

        let invalid_unmerged =
            format!("u ZZ N... 100644 100644 100644 100644 {OID_A} {OID_B} {OID_C} conflict.txt\0");
        assert_eq!(
            parse_status(invalid_unmerged.as_bytes())
                .unwrap_err()
                .kind(),
            StatusParseErrorKind::InvalidStatusCombination
        );
    }

    #[test]
    fn rejects_invalid_modes_object_ids_and_submodule_states() {
        let bad_mode = format!("1 .M N... 10064 100644 100644 {OID_A} {OID_B} file.txt\0");
        assert_eq!(
            parse_status(bad_mode.as_bytes()).unwrap_err().kind(),
            StatusParseErrorKind::InvalidMode
        );
        let non_octal_mode = format!("1 .M N... 100648 100644 100644 {OID_A} {OID_B} file.txt\0");
        assert_eq!(
            parse_status(non_octal_mode.as_bytes()).unwrap_err().kind(),
            StatusParseErrorKind::InvalidMode
        );
        let bad_oid = format!(
            "1 .M N... 100644 100644 100644 {} {OID_B} file.txt\0",
            "z".repeat(40)
        );
        assert_eq!(
            parse_status(bad_oid.as_bytes()).unwrap_err().kind(),
            StatusParseErrorKind::InvalidObjectId
        );
        let short_oid = format!("1 .M N... 100644 100644 100644 1234 {OID_B} file.txt\0");
        assert_eq!(
            parse_status(short_oid.as_bytes()).unwrap_err().kind(),
            StatusParseErrorKind::InvalidObjectId
        );
        let mixed_oid_lengths = format!(
            "1 .M N... 100644 100644 100644 {OID_A} {} file.txt\0",
            "b".repeat(64)
        );
        assert_eq!(
            parse_status(mixed_oid_lengths.as_bytes())
                .unwrap_err()
                .kind(),
            StatusParseErrorKind::InvalidObjectId
        );
        let bad_submodule = format!("1 .M N.M. 100644 100644 100644 {OID_A} {OID_B} file.txt\0");
        assert_eq!(
            parse_status(bad_submodule.as_bytes()).unwrap_err().kind(),
            StatusParseErrorKind::InvalidSubmoduleState
        );
        let valid_submodule = format!("1 .M S.M. 100644 100644 100644 {OID_A} {OID_B} sub\0");
        assert!(parse_status(valid_submodule.as_bytes()).is_ok());
    }

    #[test]
    fn rejects_invalid_rename_metadata_and_scores() {
        let missing_original =
            format!("2 R. N... 100644 100644 100644 {OID_A} {OID_B} R100 new.txt\0");
        assert_eq!(
            parse_status(missing_original.as_bytes())
                .unwrap_err()
                .kind(),
            StatusParseErrorKind::MissingOriginalPath
        );
        let empty_original =
            format!("2 R. N... 100644 100644 100644 {OID_A} {OID_B} R100 new.txt\0\0");
        assert_eq!(
            parse_status(empty_original.as_bytes()).unwrap_err().kind(),
            StatusParseErrorKind::MissingOriginalPath
        );
        let same_path =
            format!("2 R. N... 100644 100644 100644 {OID_A} {OID_B} R100 same.txt\0same.txt\0");
        assert_eq!(
            parse_status(same_path.as_bytes()).unwrap_err().kind(),
            StatusParseErrorKind::OriginalPathMatchesPath
        );
        for score in ["R101", "X100", "R", "C-1", "R1000"] {
            let input = format!(
                "2 R. N... 100644 100644 100644 {OID_A} {OID_B} {score} new.txt\0old.txt\0"
            );
            assert!(
                parse_status(input.as_bytes()).is_err(),
                "score {score} must be rejected"
            );
        }
        let mismatched_kind =
            format!("2 R. N... 100644 100644 100644 {OID_A} {OID_B} C100 new.txt\0old.txt\0");
        assert_eq!(
            parse_status(mismatched_kind.as_bytes()).unwrap_err().kind(),
            StatusParseErrorKind::InvalidRenameScore
        );
    }

    #[test]
    fn status_errors_are_safe_and_do_not_include_raw_paths_or_output() {
        let mut input = ordinary(".M", "C:\\secret\\token.txt").into_bytes();
        input.pop();
        let error = parse_status(&input).expect_err("missing NUL");
        let display = error.to_string();
        assert!(!display.contains("secret"));
        assert!(!display.contains("token"));
        assert!(display.contains("record 0"));
        assert_eq!(error.record_index(), 0);
        assert_eq!(error.offset(), 0);
    }

    #[test]
    fn arbitrary_inputs_never_panic() {
        let samples: [&[u8]; 10] = [
            b"",
            b"\0",
            b"1",
            b"1 ",
            b"?",
            b"? ",
            b"2 ",
            b"u ",
            b"!\0",
            b"1 .M N... 100644 100644 100644 1111111111111111111111111111111111111111 2222222222222222222222222222222222222222 f\0",
        ];
        for sample in samples {
            let _ = parse_status(sample);
        }
        let mut state = 0x1234_5678_u32;
        for length in 0..64 {
            let mut bytes = Vec::with_capacity(length);
            for _ in 0..length {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                bytes.push((state >> 16) as u8);
            }
            let _ = parse_status(&bytes);
        }
    }
}
