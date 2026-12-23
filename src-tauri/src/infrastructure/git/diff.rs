use std::fmt;

use crate::domain::changes::{
    DiffHunk, DiffLine, DiffLineKind, DiffModelError, DiffScope, FileDiff, RepoPath, RepoPathError,
};

use super::limits::MAX_DIFF_LINES;

const NO_NEWLINE_MARKER: &[u8] = b"\\ No newline at end of file";

/// Parsed unified diff containing one or more file diffs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedDiff {
    files: Vec<FileDiff>,
}

impl ParsedDiff {
    pub fn parse(input: &[u8], scope: DiffScope) -> Result<Self, DiffParseError> {
        parse_diff(input, scope)
    }

    pub fn files(&self) -> &[FileDiff] {
        &self.files
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn into_files(self) -> Vec<FileDiff> {
        self.files
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffParseErrorKind {
    TooManyLines { limit: usize },
    InvalidFileHeader,
    InvalidHeaderPrefix,
    UnexpectedLine,
    IncompleteFileHeader,
    InvalidHunkHeader,
    InvalidHunkRange,
    HunkCountMismatch,
    InvalidLinePrefix,
    InvalidNoNewlineMarker,
    InvalidPath,
    InvalidPathEncoding,
    InvalidRenameMetadata,
    InvalidModeMetadata,
    InvalidIndexMetadata,
    InvalidBinaryMetadata,
    BinaryWithContent,
    InvalidUtf8Header,
    InvalidUtf8Content,
    DuplicateMetadata,
}

impl fmt::Display for DiffParseErrorKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyLines { limit } => {
                write!(formatter, "diff exceeds limit of {limit} lines")
            }
            Self::InvalidFileHeader => formatter.write_str("invalid file header"),
            Self::InvalidHeaderPrefix => formatter.write_str("invalid path prefix"),
            Self::UnexpectedLine => formatter.write_str("unexpected line"),
            Self::IncompleteFileHeader => formatter.write_str("incomplete file header"),
            Self::InvalidHunkHeader => formatter.write_str("invalid hunk header"),
            Self::InvalidHunkRange => formatter.write_str("invalid hunk range"),
            Self::HunkCountMismatch => formatter.write_str("hunk line counts do not match content"),
            Self::InvalidLinePrefix => formatter.write_str("invalid diff line prefix"),
            Self::InvalidNoNewlineMarker => {
                formatter.write_str("invalid no-newline marker placement")
            }
            Self::InvalidPath => formatter.write_str("invalid path metadata"),
            Self::InvalidPathEncoding => formatter.write_str("path is not valid UTF-8"),
            Self::InvalidRenameMetadata => formatter.write_str("invalid rename/copy metadata"),
            Self::InvalidModeMetadata => formatter.write_str("invalid mode metadata"),
            Self::InvalidIndexMetadata => formatter.write_str("invalid index metadata"),
            Self::InvalidBinaryMetadata => formatter.write_str("invalid binary metadata"),
            Self::BinaryWithContent => {
                formatter.write_str("binary diff cannot contain headers or hunks")
            }
            Self::InvalidUtf8Header => formatter.write_str("diff header is not valid UTF-8"),
            Self::InvalidUtf8Content => formatter.write_str("diff content is not valid UTF-8"),
            Self::DuplicateMetadata => formatter.write_str("duplicate diff metadata"),
        }
    }
}

/// Safe parsing error with 1-based line number and zero-based file index.
/// Raw diff lines, paths and content are never included in Display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffParseError {
    kind: DiffParseErrorKind,
    line: usize,
    file_index: usize,
}

impl DiffParseError {
    fn new(kind: DiffParseErrorKind, line: usize, file_index: usize) -> Self {
        Self {
            kind,
            line,
            file_index,
        }
    }

    pub fn kind(&self) -> &DiffParseErrorKind {
        &self.kind
    }

    pub fn line(&self) -> usize {
        self.line
    }

    pub fn file_index(&self) -> usize {
        self.file_index
    }
}

impl fmt::Display for DiffParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "invalid git diff output at file {} (line {}): {}",
            self.file_index, self.line, self.kind
        )
    }
}

impl std::error::Error for DiffParseError {}

pub fn parse_diff(input: &[u8], scope: DiffScope) -> Result<ParsedDiff, DiffParseError> {
    let lines = split_diff_lines(input)?;
    let mut files = Vec::new();
    let mut index = 0_usize;
    let mut file_index = 0_usize;

    while index < lines.len() {
        let header_line = lines[index];
        if !header_line.starts_with(b"diff --git ") {
            return Err(DiffParseError::new(
                DiffParseErrorKind::InvalidFileHeader,
                index + 1,
                file_index,
            ));
        }
        let (header_old, header_new) = parse_diff_git_header(header_line, index + 1, file_index)?;
        let start_line = index + 1;
        index += 1;

        let mut builder = FileBuilder::new(header_old, header_new);
        while index < lines.len() && !lines[index].starts_with(b"diff --git ") {
            index = builder.consume(&lines, index, file_index)?;
        }
        files.push(builder.finish(scope, file_index, start_line)?);
        file_index += 1;
    }

    Ok(ParsedDiff { files })
}

fn split_diff_lines(input: &[u8]) -> Result<Vec<&[u8]>, DiffParseError> {
    if input.is_empty() {
        return Ok(Vec::new());
    }
    let content = input.strip_suffix(b"\n").unwrap_or(input);
    let mut lines = Vec::new();
    for raw in content.split(|byte| *byte == b'\n') {
        if lines.len() >= MAX_DIFF_LINES {
            return Err(DiffParseError::new(
                DiffParseErrorKind::TooManyLines {
                    limit: MAX_DIFF_LINES,
                },
                MAX_DIFF_LINES + 1,
                0,
            ));
        }
        lines.push(raw.strip_suffix(b"\r").unwrap_or(raw));
    }
    Ok(lines)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FilePhase {
    Metadata,
    ExpectPlus,
    Hunks,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum HeaderPath {
    DevNull,
    Path(Vec<u8>),
}

struct FileBuilder {
    phase: FilePhase,
    header_old: Vec<u8>,
    header_new: Vec<u8>,
    minus_path: Option<HeaderPath>,
    plus_path: Option<HeaderPath>,
    old_mode: Option<u32>,
    new_mode: Option<u32>,
    new_file_mode: Option<u32>,
    deleted_file_mode: Option<u32>,
    index_seen: bool,
    rename_from: Option<Vec<u8>>,
    rename_to: Option<Vec<u8>>,
    copy_from: Option<Vec<u8>>,
    copy_to: Option<Vec<u8>>,
    binary: bool,
    hunks: Vec<DiffHunk>,
}

impl FileBuilder {
    fn new(header_old: Vec<u8>, header_new: Vec<u8>) -> Self {
        Self {
            phase: FilePhase::Metadata,
            header_old,
            header_new,
            minus_path: None,
            plus_path: None,
            old_mode: None,
            new_mode: None,
            new_file_mode: None,
            deleted_file_mode: None,
            index_seen: false,
            rename_from: None,
            rename_to: None,
            copy_from: None,
            copy_to: None,
            binary: false,
            hunks: Vec::new(),
        }
    }

    fn consume(
        &mut self,
        lines: &[&[u8]],
        index: usize,
        file_index: usize,
    ) -> Result<usize, DiffParseError> {
        let line = lines[index];
        let line_number = index + 1;

        match self.phase {
            FilePhase::ExpectPlus => {
                if self.binary {
                    return Err(DiffParseError::new(
                        DiffParseErrorKind::UnexpectedLine,
                        line_number,
                        file_index,
                    ));
                }
                let rest = line.strip_prefix(b"+++ ").ok_or_else(|| {
                    DiffParseError::new(
                        DiffParseErrorKind::IncompleteFileHeader,
                        line_number,
                        file_index,
                    )
                })?;
                self.plus_path = Some(parse_header_path(rest, b"b/", line_number, file_index)?);
                self.phase = FilePhase::Hunks;
                Ok(index + 1)
            }
            FilePhase::Hunks => {
                if line.starts_with(b"@@") {
                    let (hunk, next_index) = parse_hunk(lines, index, file_index)?;
                    self.hunks.push(hunk);
                    Ok(next_index)
                } else if line.starts_with(b"\\") {
                    Err(DiffParseError::new(
                        DiffParseErrorKind::InvalidNoNewlineMarker,
                        line_number,
                        file_index,
                    ))
                } else if matches!(line.first(), Some(b' ' | b'+' | b'-')) {
                    Err(DiffParseError::new(
                        DiffParseErrorKind::HunkCountMismatch,
                        line_number,
                        file_index,
                    ))
                } else {
                    Err(DiffParseError::new(
                        DiffParseErrorKind::UnexpectedLine,
                        line_number,
                        file_index,
                    ))
                }
            }
            FilePhase::Metadata => self.consume_metadata(lines, index, file_index),
        }
    }

    fn consume_metadata(
        &mut self,
        lines: &[&[u8]],
        index: usize,
        file_index: usize,
    ) -> Result<usize, DiffParseError> {
        let line = lines[index];
        let line_number = index + 1;

        if self.binary && (line.starts_with(b"--- ") || line.starts_with(b"@@")) {
            return Err(DiffParseError::new(
                DiffParseErrorKind::BinaryWithContent,
                line_number,
                file_index,
            ));
        }

        if let Some(rest) = line.strip_prefix(b"--- ") {
            if self.binary {
                return Err(DiffParseError::new(
                    DiffParseErrorKind::UnexpectedLine,
                    line_number,
                    file_index,
                ));
            }
            self.minus_path = Some(parse_header_path(rest, b"a/", line_number, file_index)?);
            self.phase = FilePhase::ExpectPlus;
            return Ok(index + 1);
        }

        if let Some(rest) = line.strip_prefix(b"old mode ") {
            if self.old_mode.is_some() {
                return Err(duplicate(line_number, file_index));
            }
            self.old_mode = Some(parse_mode(rest, line_number, file_index)?);
            return Ok(index + 1);
        }
        if let Some(rest) = line.strip_prefix(b"new mode ") {
            if self.new_mode.is_some() {
                return Err(duplicate(line_number, file_index));
            }
            self.new_mode = Some(parse_mode(rest, line_number, file_index)?);
            return Ok(index + 1);
        }
        if let Some(rest) = line.strip_prefix(b"new file mode ") {
            if self.new_file_mode.is_some() {
                return Err(duplicate(line_number, file_index));
            }
            self.new_file_mode = Some(parse_mode(rest, line_number, file_index)?);
            return Ok(index + 1);
        }
        if let Some(rest) = line.strip_prefix(b"deleted file mode ") {
            if self.deleted_file_mode.is_some() {
                return Err(duplicate(line_number, file_index));
            }
            self.deleted_file_mode = Some(parse_mode(rest, line_number, file_index)?);
            return Ok(index + 1);
        }
        if let Some(rest) = line.strip_prefix(b"index ") {
            if self.index_seen {
                return Err(duplicate(line_number, file_index));
            }
            validate_index_line(rest, line_number, file_index)?;
            self.index_seen = true;
            return Ok(index + 1);
        }
        if let Some(rest) = line.strip_prefix(b"similarity index ") {
            validate_percentage(rest, line_number, file_index)?;
            return Ok(index + 1);
        }
        if let Some(rest) = line.strip_prefix(b"dissimilarity index ") {
            validate_percentage(rest, line_number, file_index)?;
            return Ok(index + 1);
        }
        if let Some(rest) = line.strip_prefix(b"rename from ") {
            if self.rename_from.is_some()
                || self.rename_to.is_some()
                || self.copy_from.is_some()
                || self.copy_to.is_some()
            {
                return Err(DiffParseError::new(
                    DiffParseErrorKind::InvalidRenameMetadata,
                    line_number,
                    file_index,
                ));
            }
            self.rename_from = Some(parse_metadata_path(rest, line_number, file_index)?);
            return Ok(index + 1);
        }
        if let Some(rest) = line.strip_prefix(b"rename to ") {
            if self.rename_to.is_some()
                || self.rename_from.is_none()
                || self.copy_from.is_some()
                || self.copy_to.is_some()
            {
                return Err(DiffParseError::new(
                    DiffParseErrorKind::InvalidRenameMetadata,
                    line_number,
                    file_index,
                ));
            }
            self.rename_to = Some(parse_metadata_path(rest, line_number, file_index)?);
            return Ok(index + 1);
        }
        if let Some(rest) = line.strip_prefix(b"copy from ") {
            if self.copy_from.is_some()
                || self.copy_to.is_some()
                || self.rename_from.is_some()
                || self.rename_to.is_some()
            {
                return Err(DiffParseError::new(
                    DiffParseErrorKind::InvalidRenameMetadata,
                    line_number,
                    file_index,
                ));
            }
            self.copy_from = Some(parse_metadata_path(rest, line_number, file_index)?);
            return Ok(index + 1);
        }
        if let Some(rest) = line.strip_prefix(b"copy to ") {
            if self.copy_to.is_some()
                || self.copy_from.is_none()
                || self.rename_from.is_some()
                || self.rename_to.is_some()
            {
                return Err(DiffParseError::new(
                    DiffParseErrorKind::InvalidRenameMetadata,
                    line_number,
                    file_index,
                ));
            }
            self.copy_to = Some(parse_metadata_path(rest, line_number, file_index)?);
            return Ok(index + 1);
        }
        if let Some(rest) = line.strip_prefix(b"Binary files ") {
            if self.binary {
                return Err(duplicate(line_number, file_index));
            }
            validate_binary_line(rest, line_number, file_index)?;
            self.binary = true;
            return Ok(index + 1);
        }

        Err(DiffParseError::new(
            DiffParseErrorKind::UnexpectedLine,
            line_number,
            file_index,
        ))
    }

    fn finish(
        self,
        scope: DiffScope,
        file_index: usize,
        start_line: usize,
    ) -> Result<FileDiff, DiffParseError> {
        if self.phase == FilePhase::ExpectPlus {
            return Err(DiffParseError::new(
                DiffParseErrorKind::IncompleteFileHeader,
                start_line,
                file_index,
            ));
        }

        if self.old_mode.is_some() != self.new_mode.is_some() {
            return Err(DiffParseError::new(
                DiffParseErrorKind::InvalidModeMetadata,
                start_line,
                file_index,
            ));
        }
        if self.new_file_mode.is_some() && self.deleted_file_mode.is_some()
            || self.new_file_mode.is_some() && (self.old_mode.is_some() || self.new_mode.is_some())
            || self.deleted_file_mode.is_some()
                && (self.old_mode.is_some() || self.new_mode.is_some())
        {
            return Err(DiffParseError::new(
                DiffParseErrorKind::InvalidModeMetadata,
                start_line,
                file_index,
            ));
        }
        if (self.new_file_mode.is_some() || self.deleted_file_mode.is_some())
            && (self.rename_from.is_some()
                || self.rename_to.is_some()
                || self.copy_from.is_some()
                || self.copy_to.is_some())
        {
            return Err(DiffParseError::new(
                DiffParseErrorKind::InvalidRenameMetadata,
                start_line,
                file_index,
            ));
        }

        let rename_any = self.rename_from.is_some() || self.rename_to.is_some();
        let copy_any = self.copy_from.is_some() || self.copy_to.is_some();
        if rename_any && copy_any {
            return Err(DiffParseError::new(
                DiffParseErrorKind::InvalidRenameMetadata,
                start_line,
                file_index,
            ));
        }
        let rename_metadata = if rename_any {
            match (self.rename_from.as_deref(), self.rename_to.as_deref()) {
                (Some(from), Some(to)) => Some((from, to)),
                _ => {
                    return Err(DiffParseError::new(
                        DiffParseErrorKind::InvalidRenameMetadata,
                        start_line,
                        file_index,
                    ));
                }
            }
        } else if copy_any {
            match (self.copy_from.as_deref(), self.copy_to.as_deref()) {
                (Some(from), Some(to)) => Some((from, to)),
                _ => {
                    return Err(DiffParseError::new(
                        DiffParseErrorKind::InvalidRenameMetadata,
                        start_line,
                        file_index,
                    ));
                }
            }
        } else {
            None
        };

        let minus_path = self.minus_path.as_ref().and_then(|path| match path {
            HeaderPath::DevNull => None,
            HeaderPath::Path(bytes) => Some(bytes.as_slice()),
        });
        let plus_path = self.plus_path.as_ref().and_then(|path| match path {
            HeaderPath::DevNull => None,
            HeaderPath::Path(bytes) => Some(bytes.as_slice()),
        });

        if let Some((meta_old, meta_new)) = rename_metadata {
            if let Some(minus) = minus_path {
                if minus != meta_old {
                    return Err(DiffParseError::new(
                        DiffParseErrorKind::InvalidRenameMetadata,
                        start_line,
                        file_index,
                    ));
                }
            }
            if let Some(plus) = plus_path {
                if plus != meta_new {
                    return Err(DiffParseError::new(
                        DiffParseErrorKind::InvalidRenameMetadata,
                        start_line,
                        file_index,
                    ));
                }
            }
            if meta_old == meta_new {
                return Err(DiffParseError::new(
                    DiffParseErrorKind::InvalidRenameMetadata,
                    start_line,
                    file_index,
                ));
            }
        }

        let (old_path_bytes, new_path_bytes): (Option<&[u8]>, Option<&[u8]>) =
            if let Some((meta_old, meta_new)) = rename_metadata {
                (Some(meta_old), Some(meta_new))
            } else if self.minus_path.is_some() || self.plus_path.is_some() {
                (minus_path, plus_path)
            } else {
                (
                    Some(self.header_old.as_slice()),
                    Some(self.header_new.as_slice()),
                )
            };

        if self.binary
            && (self.minus_path.is_some() || self.plus_path.is_some() || !self.hunks.is_empty())
        {
            return Err(DiffParseError::new(
                DiffParseErrorKind::BinaryWithContent,
                start_line,
                file_index,
            ));
        }

        let current_path_bytes = new_path_bytes.or(old_path_bytes).ok_or_else(|| {
            DiffParseError::new(DiffParseErrorKind::InvalidPath, start_line, file_index)
        })?;
        let path = convert_path(current_path_bytes, start_line, file_index)?;
        let old_path = if rename_metadata.is_some() {
            let old_bytes = old_path_bytes.ok_or_else(|| {
                DiffParseError::new(DiffParseErrorKind::InvalidPath, start_line, file_index)
            })?;
            Some(convert_path(old_bytes, start_line, file_index)?)
        } else if let (Some(old), Some(new)) = (old_path_bytes, new_path_bytes) {
            if old != new {
                Some(convert_path(old, start_line, file_index)?)
            } else {
                None
            }
        } else {
            None
        };

        let mode_changed =
            matches!((self.old_mode, self.new_mode), (Some(old), Some(new)) if old != new);
        let hunks = if self.binary { Vec::new() } else { self.hunks };
        FileDiff::new(path, old_path, scope, self.binary, mode_changed, hunks).map_err(|error| {
            match error {
                DiffModelError::OldPathMatchesPath
                | DiffModelError::UntrackedDiffCannotHaveOldPath => DiffParseError::new(
                    DiffParseErrorKind::InvalidRenameMetadata,
                    start_line,
                    file_index,
                ),
                DiffModelError::BinaryDiffCannotContainHunks => DiffParseError::new(
                    DiffParseErrorKind::BinaryWithContent,
                    start_line,
                    file_index,
                ),
                _ => DiffParseError::new(DiffParseErrorKind::InvalidPath, start_line, file_index),
            }
        })
    }
}

fn duplicate(line: usize, file_index: usize) -> DiffParseError {
    DiffParseError::new(DiffParseErrorKind::DuplicateMetadata, line, file_index)
}

fn parse_diff_git_header(
    line: &[u8],
    line_number: usize,
    file_index: usize,
) -> Result<(Vec<u8>, Vec<u8>), DiffParseError> {
    let rest = line.strip_prefix(b"diff --git ").ok_or_else(|| {
        DiffParseError::new(
            DiffParseErrorKind::InvalidFileHeader,
            line_number,
            file_index,
        )
    })?;
    if rest.is_empty() {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidFileHeader,
            line_number,
            file_index,
        ));
    }

    let (first, second) = if rest.starts_with(b"\"") {
        let (first, remainder) = parse_quoted_path(rest, line_number, file_index)?;
        let remainder = remainder.strip_prefix(b" ").ok_or_else(|| {
            DiffParseError::new(
                DiffParseErrorKind::InvalidFileHeader,
                line_number,
                file_index,
            )
        })?;
        if remainder.starts_with(b"\"") {
            let (second, tail) = parse_quoted_path(remainder, line_number, file_index)?;
            if !tail.is_empty() {
                return Err(DiffParseError::new(
                    DiffParseErrorKind::InvalidFileHeader,
                    line_number,
                    file_index,
                ));
            }
            (first, second)
        } else {
            if remainder.is_empty() {
                return Err(DiffParseError::new(
                    DiffParseErrorKind::InvalidFileHeader,
                    line_number,
                    file_index,
                ));
            }
            (first, remainder.to_vec())
        }
    } else {
        let split = split_unquoted_diff_git_paths(rest).ok_or_else(|| {
            DiffParseError::new(
                DiffParseErrorKind::InvalidFileHeader,
                line_number,
                file_index,
            )
        })?;
        (rest[..split].to_vec(), rest[split + 1..].to_vec())
    };

    let first = strip_header_prefix(&first, b"a/", line_number, file_index)?;
    let second = strip_header_prefix(&second, b"b/", line_number, file_index)?;
    Ok((first, second))
}

fn split_unquoted_diff_git_paths(rest: &[u8]) -> Option<usize> {
    let mut fallback = None;
    for index in 0..rest.len() {
        if rest[index] == b' ' && rest.get(index + 1..index + 3) == Some(b"b/") {
            let left = &rest[..index];
            let right = &rest[index + 1..];
            if left.starts_with(b"a/") {
                if fallback.is_none() {
                    fallback = Some(index);
                }
                if left.get(2..) == right.get(2..) {
                    return Some(index);
                }
            }
        }
    }
    fallback
}

fn strip_header_prefix(
    path: &[u8],
    prefix: &[u8],
    line_number: usize,
    file_index: usize,
) -> Result<Vec<u8>, DiffParseError> {
    let stripped = path.strip_prefix(prefix).ok_or_else(|| {
        DiffParseError::new(
            DiffParseErrorKind::InvalidHeaderPrefix,
            line_number,
            file_index,
        )
    })?;
    if stripped.is_empty() {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidPath,
            line_number,
            file_index,
        ));
    }
    Ok(stripped.to_vec())
}

fn parse_header_path(
    rest: &[u8],
    expected_prefix: &[u8],
    line_number: usize,
    file_index: usize,
) -> Result<HeaderPath, DiffParseError> {
    let (path, remainder) = if rest.starts_with(b"\"") {
        let (path, remainder) = parse_quoted_path(rest, line_number, file_index)?;
        if !remainder.is_empty() && !remainder.starts_with(b"\t") {
            return Err(DiffParseError::new(
                DiffParseErrorKind::InvalidPath,
                line_number,
                file_index,
            ));
        }
        (path, remainder)
    } else {
        let end = rest
            .iter()
            .position(|byte| *byte == b'\t')
            .unwrap_or(rest.len());
        (rest[..end].to_vec(), &rest[end..])
    };
    let _ = remainder;

    if path == b"/dev/null" {
        return Ok(HeaderPath::DevNull);
    }
    let stripped = strip_header_prefix(&path, expected_prefix, line_number, file_index)?;
    Ok(HeaderPath::Path(stripped))
}

fn parse_metadata_path(
    rest: &[u8],
    line_number: usize,
    file_index: usize,
) -> Result<Vec<u8>, DiffParseError> {
    if rest.is_empty() {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidPath,
            line_number,
            file_index,
        ));
    }
    if rest.starts_with(b"\"") {
        let (path, remainder) = parse_quoted_path(rest, line_number, file_index)?;
        if !remainder.is_empty() {
            return Err(DiffParseError::new(
                DiffParseErrorKind::InvalidPath,
                line_number,
                file_index,
            ));
        }
        if path.is_empty() {
            return Err(DiffParseError::new(
                DiffParseErrorKind::InvalidPath,
                line_number,
                file_index,
            ));
        }
        return Ok(path);
    }
    Ok(rest.to_vec())
}

fn parse_quoted_path(
    input: &[u8],
    line_number: usize,
    file_index: usize,
) -> Result<(Vec<u8>, &[u8]), DiffParseError> {
    if input.first() != Some(&b'"') {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidPath,
            line_number,
            file_index,
        ));
    }
    let mut decoded = Vec::new();
    let mut index = 1_usize;
    while index < input.len() {
        match input[index] {
            b'"' => return Ok((decoded, &input[index + 1..])),
            b'\\' => {
                index += 1;
                let escaped = *input.get(index).ok_or_else(|| {
                    DiffParseError::new(DiffParseErrorKind::InvalidPath, line_number, file_index)
                })?;
                match escaped {
                    b'\\' => decoded.push(b'\\'),
                    b'"' => decoded.push(b'"'),
                    b'n' => decoded.push(b'\n'),
                    b't' => decoded.push(b'\t'),
                    b'r' => decoded.push(b'\r'),
                    b'b' => decoded.push(8),
                    b'f' => decoded.push(12),
                    b'v' => decoded.push(11),
                    b'a' => decoded.push(7),
                    b'0'..=b'7' => {
                        if index + 2 >= input.len() {
                            return Err(DiffParseError::new(
                                DiffParseErrorKind::InvalidPath,
                                line_number,
                                file_index,
                            ));
                        }
                        let digits = &input[index..=index + 2];
                        if !digits.iter().all(|digit| matches!(digit, b'0'..=b'7')) {
                            return Err(DiffParseError::new(
                                DiffParseErrorKind::InvalidPath,
                                line_number,
                                file_index,
                            ));
                        }
                        let value = (digits[0] - b'0') as u16 * 64
                            + (digits[1] - b'0') as u16 * 8
                            + (digits[2] - b'0') as u16;
                        if value > 255 {
                            return Err(DiffParseError::new(
                                DiffParseErrorKind::InvalidPath,
                                line_number,
                                file_index,
                            ));
                        }
                        decoded.push(value as u8);
                        index += 2;
                    }
                    _ => {
                        return Err(DiffParseError::new(
                            DiffParseErrorKind::InvalidPath,
                            line_number,
                            file_index,
                        ));
                    }
                }
            }
            byte => decoded.push(byte),
        }
        index += 1;
    }
    Err(DiffParseError::new(
        DiffParseErrorKind::InvalidPath,
        line_number,
        file_index,
    ))
}

fn parse_mode(bytes: &[u8], line_number: usize, file_index: usize) -> Result<u32, DiffParseError> {
    if bytes.len() != 6 {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidModeMetadata,
            line_number,
            file_index,
        ));
    }
    let mut value = 0_u32;
    for byte in bytes {
        if !matches!(*byte, b'0'..=b'7') {
            return Err(DiffParseError::new(
                DiffParseErrorKind::InvalidModeMetadata,
                line_number,
                file_index,
            ));
        }
        value = (value << 3) | u32::from(*byte - b'0');
    }
    Ok(value)
}

fn validate_index_line(
    rest: &[u8],
    line_number: usize,
    file_index: usize,
) -> Result<(), DiffParseError> {
    let parts: Vec<&[u8]> = rest.split(|byte| *byte == b' ').collect();
    if parts.is_empty() || parts.len() > 2 || parts.iter().any(|part| part.is_empty()) {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidIndexMetadata,
            line_number,
            file_index,
        ));
    }
    validate_index_oids(parts[0], line_number, file_index)?;
    if let Some(mode) = parts.get(1) {
        parse_mode(mode, line_number, file_index)?;
    }
    Ok(())
}

fn validate_index_oids(
    pair: &[u8],
    line_number: usize,
    file_index: usize,
) -> Result<(), DiffParseError> {
    let Some(separator) = pair.windows(2).position(|window| window == b"..") else {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidIndexMetadata,
            line_number,
            file_index,
        ));
    };
    let old_oid = &pair[..separator];
    let new_oid = &pair[separator + 2..];
    if !is_valid_abbreviated_oid(old_oid) || !is_valid_abbreviated_oid(new_oid) {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidIndexMetadata,
            line_number,
            file_index,
        ));
    }
    Ok(())
}

fn is_valid_abbreviated_oid(oid: &[u8]) -> bool {
    (4..=64).contains(&oid.len()) && oid.iter().all(u8::is_ascii_hexdigit)
}

fn validate_percentage(
    rest: &[u8],
    line_number: usize,
    file_index: usize,
) -> Result<(), DiffParseError> {
    let Some(value) = rest.strip_suffix(b"%") else {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidRenameMetadata,
            line_number,
            file_index,
        ));
    };
    if value.is_empty() || value.len() > 3 || !value.iter().all(u8::is_ascii_digit) {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidRenameMetadata,
            line_number,
            file_index,
        ));
    }
    let parsed = value
        .iter()
        .fold(0_u16, |acc, digit| acc * 10 + u16::from(digit - b'0'));
    if parsed > 100 {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidRenameMetadata,
            line_number,
            file_index,
        ));
    }
    Ok(())
}

fn validate_binary_line(
    rest: &[u8],
    line_number: usize,
    file_index: usize,
) -> Result<(), DiffParseError> {
    let Some(body) = rest.strip_suffix(b" differ") else {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidBinaryMetadata,
            line_number,
            file_index,
        ));
    };
    if body.is_empty() || !body.windows(5).any(|window| window == b" and ") {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidBinaryMetadata,
            line_number,
            file_index,
        ));
    }
    Ok(())
}

fn parse_hunk(
    lines: &[&[u8]],
    header_index: usize,
    file_index: usize,
) -> Result<(DiffHunk, usize), DiffParseError> {
    let header_line_number = header_index + 1;
    let (old_start, old_lines, new_start, new_lines, section_header) =
        parse_hunk_header(lines[header_index], header_line_number, file_index)?;

    let mut index = header_index + 1;
    let mut old_used = 0_u32;
    let mut new_used = 0_u32;
    let mut raw_lines: Vec<RawHunkLine<'_>> = Vec::new();

    while old_used < old_lines || new_used < new_lines {
        if index >= lines.len() {
            return Err(DiffParseError::new(
                DiffParseErrorKind::HunkCountMismatch,
                lines.len().max(header_line_number),
                file_index,
            ));
        }
        let line = lines[index];
        let line_number = index + 1;
        if line == NO_NEWLINE_MARKER {
            let Some(last) = raw_lines.last_mut() else {
                return Err(DiffParseError::new(
                    DiffParseErrorKind::InvalidNoNewlineMarker,
                    line_number,
                    file_index,
                ));
            };
            if last.no_newline {
                return Err(DiffParseError::new(
                    DiffParseErrorKind::InvalidNoNewlineMarker,
                    line_number,
                    file_index,
                ));
            }
            last.no_newline = true;
            index += 1;
            continue;
        }
        if line.starts_with(b"diff --git ") || line.starts_with(b"@@") {
            return Err(DiffParseError::new(
                DiffParseErrorKind::HunkCountMismatch,
                line_number,
                file_index,
            ));
        }
        let Some(prefix) = line.first() else {
            return Err(DiffParseError::new(
                DiffParseErrorKind::InvalidLinePrefix,
                line_number,
                file_index,
            ));
        };
        match prefix {
            b' ' => {
                if old_used >= old_lines || new_used >= new_lines {
                    return Err(DiffParseError::new(
                        DiffParseErrorKind::HunkCountMismatch,
                        line_number,
                        file_index,
                    ));
                }
                let old_line = checked_line(old_start, old_used, line_number, file_index)?;
                let new_line = checked_line(new_start, new_used, line_number, file_index)?;
                raw_lines.push(RawHunkLine {
                    kind: DiffLineKind::Context,
                    old_line: Some(old_line),
                    new_line: Some(new_line),
                    content: &line[1..],
                    no_newline: false,
                    source_line: line_number,
                });
                old_used += 1;
                new_used += 1;
            }
            b'+' => {
                if new_used >= new_lines {
                    return Err(DiffParseError::new(
                        DiffParseErrorKind::HunkCountMismatch,
                        line_number,
                        file_index,
                    ));
                }
                let new_line = checked_line(new_start, new_used, line_number, file_index)?;
                raw_lines.push(RawHunkLine {
                    kind: DiffLineKind::Addition,
                    old_line: None,
                    new_line: Some(new_line),
                    content: &line[1..],
                    no_newline: false,
                    source_line: line_number,
                });
                new_used += 1;
            }
            b'-' => {
                if old_used >= old_lines {
                    return Err(DiffParseError::new(
                        DiffParseErrorKind::HunkCountMismatch,
                        line_number,
                        file_index,
                    ));
                }
                let old_line = checked_line(old_start, old_used, line_number, file_index)?;
                raw_lines.push(RawHunkLine {
                    kind: DiffLineKind::Deletion,
                    old_line: Some(old_line),
                    new_line: None,
                    content: &line[1..],
                    no_newline: false,
                    source_line: line_number,
                });
                old_used += 1;
            }
            b'\\' => {
                return Err(DiffParseError::new(
                    DiffParseErrorKind::InvalidNoNewlineMarker,
                    line_number,
                    file_index,
                ));
            }
            _ => {
                return Err(DiffParseError::new(
                    DiffParseErrorKind::InvalidLinePrefix,
                    line_number,
                    file_index,
                ));
            }
        }
        index += 1;
    }

    if index < lines.len() && lines[index] == NO_NEWLINE_MARKER {
        let Some(last) = raw_lines.last_mut() else {
            return Err(DiffParseError::new(
                DiffParseErrorKind::InvalidNoNewlineMarker,
                index + 1,
                file_index,
            ));
        };
        if last.no_newline {
            return Err(DiffParseError::new(
                DiffParseErrorKind::InvalidNoNewlineMarker,
                index + 1,
                file_index,
            ));
        }
        last.no_newline = true;
        index += 1;
    }

    let header = std::str::from_utf8(section_header).map_err(|_| {
        DiffParseError::new(
            DiffParseErrorKind::InvalidUtf8Header,
            header_line_number,
            file_index,
        )
    })?;

    let mut diff_lines = Vec::with_capacity(raw_lines.len());
    for raw in raw_lines {
        let content = std::str::from_utf8(raw.content).map_err(|_| {
            DiffParseError::new(
                DiffParseErrorKind::InvalidUtf8Content,
                raw.source_line,
                file_index,
            )
        })?;
        let line = DiffLine::new(
            raw.kind,
            raw.old_line,
            raw.new_line,
            content.to_owned(),
            raw.no_newline,
        )
        .map_err(|_| {
            DiffParseError::new(
                DiffParseErrorKind::HunkCountMismatch,
                raw.source_line,
                file_index,
            )
        })?;
        diff_lines.push(line);
    }

    let hunk = DiffHunk::new(
        old_start,
        old_lines,
        new_start,
        new_lines,
        header.to_owned(),
        diff_lines,
    )
    .map_err(|error| match error {
        DiffModelError::HunkStartMismatch => DiffParseError::new(
            DiffParseErrorKind::InvalidHunkRange,
            header_line_number,
            file_index,
        ),
        DiffModelError::HunkLineCountMismatch | DiffModelError::LineNumberOutOfSequence => {
            DiffParseError::new(
                DiffParseErrorKind::HunkCountMismatch,
                header_line_number,
                file_index,
            )
        }
        _ => DiffParseError::new(
            DiffParseErrorKind::InvalidHunkHeader,
            header_line_number,
            file_index,
        ),
    })?;

    Ok((hunk, index))
}

struct RawHunkLine<'a> {
    kind: DiffLineKind,
    old_line: Option<u32>,
    new_line: Option<u32>,
    content: &'a [u8],
    no_newline: bool,
    source_line: usize,
}

fn checked_line(
    start: u32,
    used: u32,
    line_number: usize,
    file_index: usize,
) -> Result<u32, DiffParseError> {
    let line = start.checked_add(used).ok_or_else(|| {
        DiffParseError::new(
            DiffParseErrorKind::InvalidHunkRange,
            line_number,
            file_index,
        )
    })?;
    if line == 0 {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidHunkRange,
            line_number,
            file_index,
        ));
    }
    Ok(line)
}

fn parse_hunk_header(
    line: &[u8],
    line_number: usize,
    file_index: usize,
) -> Result<(u32, u32, u32, u32, &[u8]), DiffParseError> {
    let rest = line.strip_prefix(b"@@ ").ok_or_else(|| {
        DiffParseError::new(
            DiffParseErrorKind::InvalidHunkHeader,
            line_number,
            file_index,
        )
    })?;
    let (old_range, rest) = split_once_space(rest).ok_or_else(|| {
        DiffParseError::new(
            DiffParseErrorKind::InvalidHunkHeader,
            line_number,
            file_index,
        )
    })?;
    let (new_range, rest) = split_once_space(rest).ok_or_else(|| {
        DiffParseError::new(
            DiffParseErrorKind::InvalidHunkHeader,
            line_number,
            file_index,
        )
    })?;
    let rest = rest.strip_prefix(b"@@").ok_or_else(|| {
        DiffParseError::new(
            DiffParseErrorKind::InvalidHunkHeader,
            line_number,
            file_index,
        )
    })?;
    let section_header = if rest.is_empty() {
        rest
    } else if let Some(after_space) = rest.strip_prefix(b" ") {
        after_space
    } else {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidHunkHeader,
            line_number,
            file_index,
        ));
    };

    let (old_start, old_lines) = parse_hunk_range(old_range, b'-', line_number, file_index)?;
    let (new_start, new_lines) = parse_hunk_range(new_range, b'+', line_number, file_index)?;

    if (old_lines > 0 && old_start == 0)
        || (new_lines > 0 && new_start == 0)
        || old_lines as usize > MAX_DIFF_LINES
        || new_lines as usize > MAX_DIFF_LINES
    {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidHunkRange,
            line_number,
            file_index,
        ));
    }

    Ok((old_start, old_lines, new_start, new_lines, section_header))
}

fn split_once_space(input: &[u8]) -> Option<(&[u8], &[u8])> {
    let position = input.iter().position(|byte| *byte == b' ')?;
    Some((&input[..position], &input[position + 1..]))
}

fn parse_hunk_range(
    range: &[u8],
    expected_sign: u8,
    line_number: usize,
    file_index: usize,
) -> Result<(u32, u32), DiffParseError> {
    if range.first() != Some(&expected_sign) {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidHunkHeader,
            line_number,
            file_index,
        ));
    }
    let digits = &range[1..];
    let (start_bytes, count_bytes) = match digits.iter().position(|byte| *byte == b',') {
        Some(position) => (&digits[..position], Some(&digits[position + 1..])),
        None => (digits, None),
    };
    let start = parse_decimal_u32(start_bytes, line_number, file_index)?;
    let count = match count_bytes {
        Some(bytes) => parse_decimal_u32(bytes, line_number, file_index)?,
        None => 1,
    };
    Ok((start, count))
}

fn parse_decimal_u32(
    bytes: &[u8],
    line_number: usize,
    file_index: usize,
) -> Result<u32, DiffParseError> {
    if bytes.is_empty() {
        return Err(DiffParseError::new(
            DiffParseErrorKind::InvalidHunkRange,
            line_number,
            file_index,
        ));
    }
    let mut value = 0_u32;
    for byte in bytes {
        if !byte.is_ascii_digit() {
            return Err(DiffParseError::new(
                DiffParseErrorKind::InvalidHunkRange,
                line_number,
                file_index,
            ));
        }
        value = value
            .checked_mul(10)
            .and_then(|value| value.checked_add(u32::from(*byte - b'0')))
            .ok_or_else(|| {
                DiffParseError::new(
                    DiffParseErrorKind::InvalidHunkRange,
                    line_number,
                    file_index,
                )
            })?;
    }
    Ok(value)
}

fn convert_path(
    bytes: &[u8],
    line_number: usize,
    file_index: usize,
) -> Result<RepoPath, DiffParseError> {
    RepoPath::from_bytes(bytes).map_err(|error| match error {
        RepoPathError::InvalidUtf8 => DiffParseError::new(
            DiffParseErrorKind::InvalidPathEncoding,
            line_number,
            file_index,
        ),
        _ => DiffParseError::new(DiffParseErrorKind::InvalidPath, line_number, file_index),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> ParsedDiff {
        parse_diff(input.as_bytes(), DiffScope::Unstaged).expect("diff parses")
    }

    fn parse_err(input: &str) -> DiffParseError {
        parse_diff(input.as_bytes(), DiffScope::Unstaged).expect_err("diff must fail")
    }

    const SIMPLE_DIFF: &str = "\
diff --git a/src/lib.rs b/src/lib.rs
index 1234567..89abcde 100644
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1,2 +1,2 @@ fn main()
 line1
-old
+new
";

    #[test]
    fn parses_empty_diff() {
        let parsed = parse("");
        assert!(parsed.is_empty());
        assert_eq!(parsed.len(), 0);
        assert!(parsed.files().is_empty());
    }

    #[test]
    fn parses_ordinary_diff_with_context_addition_deletion_and_stats() {
        let parsed = parse(SIMPLE_DIFF);
        assert_eq!(parsed.len(), 1);
        let file = &parsed.files()[0];
        assert_eq!(file.path().as_str(), "src/lib.rs");
        assert_eq!(file.old_path(), None);
        assert_eq!(file.scope(), DiffScope::Unstaged);
        assert!(!file.is_binary());
        assert!(!file.mode_changed());
        assert_eq!(file.stats(), crate::domain::changes::DiffStats::new(1, 1));
        assert_eq!(file.hunks().len(), 1);
        let hunk = &file.hunks()[0];
        assert_eq!(hunk.old_start(), 1);
        assert_eq!(hunk.old_lines(), 2);
        assert_eq!(hunk.new_start(), 1);
        assert_eq!(hunk.new_lines(), 2);
        assert_eq!(hunk.header(), "fn main()");
        assert_eq!(hunk.lines().len(), 3);
        assert_eq!(hunk.lines()[0].kind(), DiffLineKind::Context);
        assert_eq!(hunk.lines()[0].content(), "line1");
        assert_eq!(hunk.lines()[1].kind(), DiffLineKind::Deletion);
        assert_eq!(hunk.lines()[1].old_line(), Some(2));
        assert_eq!(hunk.lines()[1].new_line(), None);
        assert_eq!(hunk.lines()[2].kind(), DiffLineKind::Addition);
        assert_eq!(hunk.lines()[2].old_line(), None);
        assert_eq!(hunk.lines()[2].new_line(), Some(2));
    }

    #[test]
    fn applies_requested_scope_to_parsed_files() {
        let parsed = parse_diff(SIMPLE_DIFF.as_bytes(), DiffScope::Staged).expect("staged diff");
        assert_eq!(parsed.files()[0].scope(), DiffScope::Staged);
    }

    #[test]
    fn parses_multiple_files_in_one_diff() {
        let input = format!(
            "{SIMPLE_DIFF}diff --git a/new.txt b/new.txt\nnew file mode 100644\nindex 0000000..ce01362\n--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1 @@\n+hello\n"
        );
        let parsed = parse(&input);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed.files()[0].path().as_str(), "src/lib.rs");
        let added = &parsed.files()[1];
        assert_eq!(added.path().as_str(), "new.txt");
        assert_eq!(added.old_path(), None);
        assert_eq!(added.stats().additions, 1);
        assert_eq!(added.hunks()[0].old_start(), 0);
        assert_eq!(added.hunks()[0].old_lines(), 0);
        assert_eq!(added.hunks()[0].new_start(), 1);
        assert_eq!(added.hunks()[0].new_lines(), 1);
    }

    #[test]
    fn parses_deleted_file_and_empty_and_mode_only_diffs() {
        let deleted = "\
diff --git a/old.txt b/old.txt
deleted file mode 100644
index ce01362..0000000
--- a/old.txt
+++ /dev/null
@@ -1 +0,0 @@
-hello
";
        let parsed = parse(deleted);
        let file = &parsed.files()[0];
        assert_eq!(file.path().as_str(), "old.txt");
        assert_eq!(file.old_path(), None);
        assert_eq!(file.stats().deletions, 1);
        assert_eq!(file.hunks()[0].new_lines(), 0);
        assert_eq!(file.hunks()[0].new_start(), 0);

        let empty_file = "\
diff --git a/empty.txt b/empty.txt
new file mode 100644
index 0000000..e69de29
";
        let parsed = parse(empty_file);
        let file = &parsed.files()[0];
        assert_eq!(file.path().as_str(), "empty.txt");
        assert!(file.hunks().is_empty());
        assert!(file.is_empty());

        let mode_only = "\
diff --git a/script.sh b/script.sh
old mode 100644
new mode 100755
";
        let parsed = parse(mode_only);
        let file = &parsed.files()[0];
        assert_eq!(file.path().as_str(), "script.sh");
        assert!(file.mode_changed());
        assert!(file.is_mode_only());
        assert!(file.hunks().is_empty());
    }

    #[test]
    fn parses_rename_and_copy_metadata_with_and_without_content() {
        let pure_rename = "\
diff --git a/old name.txt b/new name.txt
similarity index 100%
rename from old name.txt
rename to new name.txt
";
        let parsed = parse(pure_rename);
        let file = &parsed.files()[0];
        assert_eq!(file.path().as_str(), "new name.txt");
        assert_eq!(
            file.old_path().expect("rename source").as_str(),
            "old name.txt"
        );
        assert!(file.hunks().is_empty());

        let modified_rename = "\
diff --git a/old.txt b/new.txt
similarity index 80%
rename from old.txt
rename to new.txt
index 1111111..2222222 100644
--- a/old.txt
+++ b/new.txt
@@ -1 +1 @@
-old
+new
";
        let parsed = parse(modified_rename);
        let file = &parsed.files()[0];
        assert_eq!(file.path().as_str(), "new.txt");
        assert_eq!(file.old_path().expect("rename source").as_str(), "old.txt");
        assert_eq!(file.stats().additions, 1);
        assert_eq!(file.stats().deletions, 1);

        let copy_metadata = "\
diff --git a/source.txt b/copy.txt
similarity index 100%
copy from source.txt
copy to copy.txt
";
        let parsed = parse(copy_metadata);
        let file = &parsed.files()[0];
        assert_eq!(file.path().as_str(), "copy.txt");
        assert_eq!(file.old_path().expect("copy source").as_str(), "source.txt");
    }

    #[test]
    fn parses_binary_diff_metadata_with_spaces_in_path() {
        let input = "\
diff --git a/bin file.bin b/bin file.bin
index 0df5c99..ce631a8 100644
Binary files a/bin file.bin and b/bin file.bin differ
";
        let parsed = parse(input);
        let file = &parsed.files()[0];
        assert_eq!(file.path().as_str(), "bin file.bin");
        assert!(file.is_binary());
        assert!(file.hunks().is_empty());
        assert_eq!(file.stats().additions, 0);
    }

    #[test]
    fn parses_paths_with_spaces_tabs_and_quoted_escapes() {
        let spaced = "\
diff --git a/dir/a b.txt b/dir/a b.txt
index 1234567..89abcde 100644
--- a/dir/a b.txt	
+++ b/dir/a b.txt	
@@ -1 +1 @@
-old
+new
";
        let parsed = parse(spaced);
        assert_eq!(parsed.files()[0].path().as_str(), "dir/a b.txt");

        let quoted = "\
diff --git \"a/\\303\\251.txt\" \"b/\\303\\251.txt\"
index 1234567..89abcde 100644
--- \"a/\\303\\251.txt\"
+++ \"b/\\303\\251.txt\"
@@ -1 +1 @@
-old
+new
";
        let parsed = parse(quoted);
        assert_eq!(parsed.files()[0].path().as_str(), "é.txt");
    }

    #[test]
    fn parses_no_newline_markers_on_preceding_lines() {
        let input = "\
diff --git a/a.txt b/a.txt
index 1111111..2222222 100644
--- a/a.txt
+++ b/a.txt
@@ -1 +1 @@
-old
\\ No newline at end of file
+new
\\ No newline at end of file
";
        let parsed = parse(input);
        let lines = parsed.files()[0].hunks()[0].lines();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].kind(), DiffLineKind::Deletion);
        assert!(lines[0].no_newline());
        assert_eq!(lines[1].kind(), DiffLineKind::Addition);
        assert!(lines[1].no_newline());
    }

    #[test]
    fn parses_multiple_hunks_and_zero_count_insertion_range() {
        let input = "\
diff --git a/a.txt b/a.txt
index 1111111..2222222 100644
--- a/a.txt
+++ b/a.txt
@@ -2,0 +3 @@ line2
+inserted
@@ -4,2 +5,2 @@ tail
<context>
-old
+new
";
        let input = input.replace("<context>", " tail");
        let parsed = parse(&input);
        let hunks = parsed.files()[0].hunks();
        assert_eq!(hunks.len(), 2);
        assert_eq!(hunks[0].old_start(), 2);
        assert_eq!(hunks[0].old_lines(), 0);
        assert_eq!(hunks[0].new_start(), 3);
        assert_eq!(hunks[0].lines()[0].new_line(), Some(3));
        assert_eq!(hunks[1].old_start(), 4);
        assert_eq!(hunks[1].new_start(), 5);
    }

    #[test]
    fn rejects_invalid_hunk_headers_and_ranges() {
        let base = "\
diff --git a/a.txt b/a.txt
--- a/a.txt
+++ b/a.txt
";
        for header in [
            "@@ -a +1 @@",
            "@@ -1 +1",
            "@@ -0,1 +1 @@",
            "@@ -1 +1 @@trailing",
            "@@ -1,2,3 +1,2 @@",
            "@@ -999999999999 +1 @@",
            "@@ -1,100001 +1,1 @@",
        ] {
            let input = format!("{base}{header}\n");
            let error = parse_err(&input);
            assert!(
                matches!(
                    error.kind(),
                    DiffParseErrorKind::InvalidHunkHeader | DiffParseErrorKind::InvalidHunkRange
                ),
                "header {header}: {error:?}"
            );
        }
    }

    #[test]
    fn rejects_hunk_counter_mismatches_and_damaged_hunks() {
        let base = "\
diff --git a/a.txt b/a.txt
--- a/a.txt
+++ b/a.txt
";
        let too_few = format!("{base}@@ -1,2 +1,2 @@\n line1\n");
        assert_eq!(
            parse_err(&too_few).kind(),
            &DiffParseErrorKind::HunkCountMismatch
        );

        let too_many = format!("{base}@@ -1 +1 @@\n line1\n+extra\n");
        assert_eq!(
            parse_err(&too_many).kind(),
            &DiffParseErrorKind::HunkCountMismatch
        );

        let exhausted_addition = format!("{base}@@ -1 +1 @@\n+a\n+b\n");
        assert_eq!(
            parse_err(&exhausted_addition).kind(),
            &DiffParseErrorKind::HunkCountMismatch
        );

        let bad_prefix = format!("{base}@@ -1 +1 @@\n?bad\n");
        assert_eq!(
            parse_err(&bad_prefix).kind(),
            &DiffParseErrorKind::InvalidLinePrefix
        );

        let empty_body_line = format!("{base}@@ -1 +1 @@\n\n");
        assert_eq!(
            parse_err(&empty_body_line).kind(),
            &DiffParseErrorKind::InvalidLinePrefix
        );

        let truncated_by_next_file =
            format!("{base}@@ -1,2 +1,2 @@\n line1\ndiff --git a/b.txt b/b.txt\n");
        assert_eq!(
            parse_err(&truncated_by_next_file).kind(),
            &DiffParseErrorKind::HunkCountMismatch
        );
    }

    #[test]
    fn rejects_invalid_no_newline_marker_placement() {
        let base = "\
diff --git a/a.txt b/a.txt
--- a/a.txt
+++ b/a.txt
";
        let marker_first = format!("{base}@@ -1 +1 @@\n\\ No newline at end of file\n-old\n+new\n");
        assert_eq!(
            parse_err(&marker_first).kind(),
            &DiffParseErrorKind::InvalidNoNewlineMarker
        );

        let duplicate = format!(
            "{base}@@ -1 +1 @@\n-old\n\\ No newline at end of file\n\\ No newline at end of file\n+new\n"
        );
        assert_eq!(
            parse_err(&duplicate).kind(),
            &DiffParseErrorKind::InvalidNoNewlineMarker
        );

        let malformed = format!("{base}@@ -1 +1 @@\n-old\n\\ No newline at end\n+new\n");
        assert_eq!(
            parse_err(&malformed).kind(),
            &DiffParseErrorKind::InvalidNoNewlineMarker
        );
    }

    #[test]
    fn rejects_damaged_and_incomplete_sections() {
        assert_eq!(
            parse_err("not a diff\n").kind(),
            &DiffParseErrorKind::InvalidFileHeader
        );
        assert_eq!(
            parse_err("diff --git \n").kind(),
            &DiffParseErrorKind::InvalidFileHeader
        );
        assert_eq!(
            parse_err("diff --git a/a.txt\n").kind(),
            &DiffParseErrorKind::InvalidFileHeader
        );
        assert_eq!(
            parse_err("diff --git a/a.txt b/a.txt\n--- a/a.txt\n").kind(),
            &DiffParseErrorKind::IncompleteFileHeader
        );
        assert_eq!(
            parse_err("diff --git a/a.txt b/a.txt\n+++ b/a.txt\n").kind(),
            &DiffParseErrorKind::UnexpectedLine
        );
        assert_eq!(
            parse_err("diff --git a/a.txt b/a.txt\n@@ -1 +1 @@\n a\n").kind(),
            &DiffParseErrorKind::UnexpectedLine
        );
        assert_eq!(
            parse_err("diff --git a/a.txt b/a.txt\nold mode 644\nnew mode 100755\n").kind(),
            &DiffParseErrorKind::InvalidModeMetadata
        );
        assert_eq!(
            parse_err("diff --git a/a.txt b/a.txt\nold mode 100644\n").kind(),
            &DiffParseErrorKind::InvalidModeMetadata
        );
        assert_eq!(
            parse_err("diff --git a/a.txt b/a.txt\nindex xyz..abc 100644\n").kind(),
            &DiffParseErrorKind::InvalidIndexMetadata
        );
        assert_eq!(
            parse_err("diff --git a/a.txt b/a.txt\nrename from a.txt\n").kind(),
            &DiffParseErrorKind::InvalidRenameMetadata
        );
        assert_eq!(
            parse_err(
                "diff --git a/a.txt b/a.txt\nrename from a.txt\nrename to b.txt\ncopy from c.txt\ncopy to d.txt\n"
            )
            .kind(),
            &DiffParseErrorKind::InvalidRenameMetadata
        );
        assert_eq!(
            parse_err("diff --git a/a.txt b/a.txt\nBinary files only one\n").kind(),
            &DiffParseErrorKind::InvalidBinaryMetadata
        );
        let binary_with_hunk = "\
diff --git a/a.bin b/a.bin
Binary files a/a.bin and b/a.bin differ
@@ -1 +1 @@
-a
+b
";
        assert_eq!(
            parse_err(binary_with_hunk).kind(),
            &DiffParseErrorKind::BinaryWithContent
        );
    }

    #[test]
    fn rejects_invalid_utf8_paths_and_content() {
        let mut input = b"diff --git a/bad_\xff.txt b/bad_\xff.txt\n".to_vec();
        input.extend_from_slice(b"--- a/bad_\xff.txt\n+++ b/bad_\xff.txt\n");
        let error = parse_diff(&input, DiffScope::Unstaged).expect_err("invalid UTF-8 path");
        assert_eq!(error.kind(), &DiffParseErrorKind::InvalidPathEncoding);

        let invalid_content =
            b"diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-a\n+\xff\n";
        let error = parse_diff(invalid_content, DiffScope::Unstaged).expect_err("invalid content");
        assert_eq!(error.kind(), &DiffParseErrorKind::InvalidUtf8Content);
    }

    #[test]
    fn rejects_diff_exceeding_max_lines_limit() {
        let mut input = String::from("diff --git a/a.txt b/a.txt\n@@ -1,100001 +1,100001 @@\n");
        for _ in 0..MAX_DIFF_LINES + 1 {
            input.push_str(" line\n");
        }
        let error = parse_err(&input);
        assert_eq!(
            error.kind(),
            &DiffParseErrorKind::TooManyLines {
                limit: MAX_DIFF_LINES
            }
        );
        assert_eq!(error.line(), MAX_DIFF_LINES + 1);
    }

    #[test]
    fn arbitrary_and_truncated_inputs_never_panic() {
        let fixtures: [&[u8]; 4] = [
            SIMPLE_DIFF.as_bytes(),
            b"",
            b"diff --git a/a b/a\n@@ -1 +1 @@\n-a\n+b\n",
            b"\xff\xfe\x00 diff\n",
        ];
        for fixture in fixtures {
            for end in 0..=fixture.len() {
                let _ = parse_diff(&fixture[..end], DiffScope::Unstaged);
            }
        }
        let mut state = 0x9abc_def0_u32;
        for length in 0..128 {
            let mut bytes = Vec::with_capacity(length);
            for _ in 0..length {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                bytes.push((state >> 16) as u8);
            }
            let _ = parse_diff(&bytes, DiffScope::Staged);
        }
    }
}
