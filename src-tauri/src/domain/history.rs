use std::collections::BTreeSet;
use std::fmt;

/// Backend pagination and capture limits frozen by Stage 5.3.0.
pub const DEFAULT_PAGE_SIZE: usize = 100;
pub const MAX_PAGE_SIZE: usize = 200;
pub const MAX_LOADED_COMMITS: usize = 2000;
pub const MAX_LOCAL_REFS: usize = 512;

/// Metadata limits. They apply to the UTF-8 byte length and are fail-closed:
/// values above the limit are rejected instead of being silently truncated.
pub const MAX_COMMIT_PARENTS: usize = 64;
pub const MAX_IDENTITY_BYTES: usize = 512;
pub const MAX_SUBJECT_BYTES: usize = 1024;
pub const MAX_COMMIT_BODY_BYTES: usize = 16 * 1024;
pub const MAX_SEARCH_QUERY_BYTES: usize = 256;
pub const MAX_FULL_REF_BYTES: usize = 512;
pub const MAX_SHORT_REF_BYTES: usize = 256;

/// Opaque snapshot and cursor tokens are 256-bit CSPRNG values rendered as 64
/// lowercase hexadecimal characters.
pub const OPAQUE_TOKEN_HEX_LEN: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryModelError {
    InvalidOid,
    InvalidParentCount { limit: usize },
    InvalidParentOid,
    ParentOidLengthMismatch,
    InvalidIdentityName,
    InvalidIdentityEmail,
    InvalidSubject,
    InvalidCommitBody,
    InvalidSearchQuery,
    InvalidTimestamp,
    InvalidRefName,
    InvalidRefKind,
    InvalidRefTarget,
    TooManyRefs { limit: usize },
    DuplicateRef,
    RefNotFound,
    InvalidFilterName,
    InvalidPageSize { min: usize, max: usize },
    InvalidOpaqueToken,
    InvalidRepositoryKey,
}

impl fmt::Display for HistoryModelError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidOid => formatter.write_str("commit object id is invalid"),
            Self::InvalidParentCount { limit } => {
                write!(formatter, "commit has more than {limit} parents")
            }
            Self::InvalidParentOid => formatter.write_str("parent object id is invalid"),
            Self::ParentOidLengthMismatch => {
                formatter.write_str("parent object id length does not match commit object id")
            }
            Self::InvalidIdentityName => formatter.write_str("commit identity name is invalid"),
            Self::InvalidIdentityEmail => formatter.write_str("commit identity email is invalid"),
            Self::InvalidSubject => formatter.write_str("commit subject is invalid"),
            Self::InvalidCommitBody => formatter.write_str("commit body is invalid"),
            Self::InvalidSearchQuery => formatter.write_str("history search query is invalid"),
            Self::InvalidTimestamp => formatter.write_str("commit timestamp is invalid"),
            Self::InvalidRefName => formatter.write_str("local ref name is invalid"),
            Self::InvalidRefKind => formatter.write_str("local ref kind is invalid"),
            Self::InvalidRefTarget => formatter.write_str("local ref target is invalid"),
            Self::TooManyRefs { limit } => {
                write!(formatter, "repository has more than {limit} local refs")
            }
            Self::DuplicateRef => formatter.write_str("duplicate local ref"),
            Self::RefNotFound => formatter.write_str("selected local ref was not found"),
            Self::InvalidFilterName => formatter.write_str("history filter name is invalid"),
            Self::InvalidPageSize { min, max } => {
                write!(formatter, "page size must be between {min} and {max}")
            }
            Self::InvalidOpaqueToken => formatter.write_str("opaque history token is invalid"),
            Self::InvalidRepositoryKey => formatter.write_str("repository key is invalid"),
        }
    }
}

impl std::error::Error for HistoryModelError {}

/// Validated hexadecimal Git object id (40 hex for SHA-1 or 64 hex for
/// SHA-256 repositories).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CommitOid(String);

impl CommitOid {
    pub fn parse(value: &str) -> Result<Self, HistoryModelError> {
        if !is_valid_oid(value) {
            return Err(HistoryModelError::InvalidOid);
        }
        Ok(Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Display for CommitOid {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

fn is_valid_oid(value: &str) -> bool {
    let valid_length = value.len() == 40 || value.len() == 64;
    valid_length && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Strict decimal timestamp parser used for `%at`/`%ct` log fields.
pub fn parse_history_timestamp(bytes: &[u8]) -> Result<i64, HistoryModelError> {
    if bytes.is_empty() {
        return Err(HistoryModelError::InvalidTimestamp);
    }
    let (negative, digits) = match bytes[0] {
        b'-' => (true, &bytes[1..]),
        b'0'..=b'9' => (false, bytes),
        _ => return Err(HistoryModelError::InvalidTimestamp),
    };
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return Err(HistoryModelError::InvalidTimestamp);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| HistoryModelError::InvalidTimestamp)?;
    let parsed = text
        .parse::<i64>()
        .map_err(|_| HistoryModelError::InvalidTimestamp)?;
    if negative && parsed >= 0 {
        return Err(HistoryModelError::InvalidTimestamp);
    }
    Ok(parsed)
}

/// Controlled invalid-UTF-8 replacement: raw and decoded sizes are validated
/// against the same byte limit; no silent truncation is performed.
pub fn decode_history_text(
    bytes: &[u8],
    max_bytes: usize,
    error: HistoryModelError,
) -> Result<String, HistoryModelError> {
    if bytes.len() > max_bytes {
        return Err(error);
    }
    let decoded = String::from_utf8_lossy(bytes).into_owned();
    if decoded.len() > max_bytes || decoded.contains('\0') {
        return Err(error);
    }
    Ok(decoded)
}

/// Canonical local branch or tag short name. Validation follows Git ref rules
/// and rejects characters that could be confused with options or paths.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalRefName(String);

impl LocalRefName {
    pub fn parse(value: &str) -> Result<Self, HistoryModelError> {
        validate_short_ref_name(value)?;
        Ok(Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for LocalRefName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

fn validate_short_ref_name(value: &str) -> Result<(), HistoryModelError> {
    if value.is_empty()
        || value.len() > MAX_SHORT_REF_BYTES
        || value.starts_with('-')
        || value == "@"
        || value.starts_with('/')
        || value.ends_with('/')
        || value.ends_with('.')
        || value.contains("..")
        || value.contains("@{")
        || value.contains("//")
        || value.contains('\\')
    {
        return Err(HistoryModelError::InvalidRefName);
    }
    for component in value.split('/') {
        if component.is_empty() || component.starts_with('.') || component.ends_with(".lock") {
            return Err(HistoryModelError::InvalidRefName);
        }
    }
    for byte in value.bytes() {
        if byte <= 0x20 || byte == 0x7f {
            return Err(HistoryModelError::InvalidRefName);
        }
        if matches!(byte, b'~' | b'^' | b':' | b'?' | b'*' | b'[') {
            return Err(HistoryModelError::InvalidRefName);
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LocalRefKind {
    Branch,
    Tag,
}

impl LocalRefKind {
    pub fn from_full_name(full_name: &str) -> Result<(Self, &str), HistoryModelError> {
        if let Some(short) = full_name.strip_prefix("refs/heads/") {
            validate_short_ref_name(short)?;
            return Ok((Self::Branch, short));
        }
        if let Some(short) = full_name.strip_prefix("refs/tags/") {
            validate_short_ref_name(short)?;
            return Ok((Self::Tag, short));
        }
        Err(HistoryModelError::InvalidRefName)
    }

    pub fn prefix(self) -> &'static str {
        match self {
            Self::Branch => "refs/heads/",
            Self::Tag => "refs/tags/",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalRef {
    full_name: String,
    short_name: LocalRefName,
    kind: LocalRefKind,
    target_oid: CommitOid,
}

impl LocalRef {
    pub fn new(
        full_name: impl Into<String>,
        kind: LocalRefKind,
        target_oid: CommitOid,
    ) -> Result<Self, HistoryModelError> {
        let full_name = full_name.into();
        if full_name.is_empty() || full_name.len() > MAX_FULL_REF_BYTES || full_name.contains('\0')
        {
            return Err(HistoryModelError::InvalidRefName);
        }
        let (parsed_kind, short) = LocalRefKind::from_full_name(&full_name)?;
        if parsed_kind != kind {
            return Err(HistoryModelError::InvalidRefKind);
        }
        if short.len() > MAX_SHORT_REF_BYTES {
            return Err(HistoryModelError::InvalidRefName);
        }
        let short_name = LocalRefName::parse(short)?;
        Ok(Self {
            full_name,
            short_name,
            kind,
            target_oid,
        })
    }

    pub fn full_name(&self) -> &str {
        &self.full_name
    }

    pub fn short_name(&self) -> &LocalRefName {
        &self.short_name
    }

    pub fn kind(&self) -> LocalRefKind {
        self.kind
    }

    pub fn target_oid(&self) -> &CommitOid {
        &self.target_oid
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryFilter {
    Head,
    AllLocalRefs,
    LocalBranch(LocalRefName),
    LocalTag(LocalRefName),
}

impl HistoryFilter {
    pub fn parse_branch(value: &str) -> Result<Self, HistoryModelError> {
        Ok(Self::LocalBranch(
            LocalRefName::parse(value).map_err(|_| HistoryModelError::InvalidFilterName)?,
        ))
    }

    pub fn parse_tag(value: &str) -> Result<Self, HistoryModelError> {
        Ok(Self::LocalTag(
            LocalRefName::parse(value).map_err(|_| HistoryModelError::InvalidFilterName)?,
        ))
    }

    pub fn kind(&self) -> HistoryFilterKind {
        match self {
            Self::Head => HistoryFilterKind::Head,
            Self::AllLocalRefs => HistoryFilterKind::AllLocalRefs,
            Self::LocalBranch(_) => HistoryFilterKind::Branch,
            Self::LocalTag(_) => HistoryFilterKind::Tag,
        }
    }

    pub fn ref_name(&self) -> Option<&LocalRefName> {
        match self {
            Self::LocalBranch(name) | Self::LocalTag(name) => Some(name),
            Self::Head | Self::AllLocalRefs => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryFilterKind {
    Head,
    AllLocalRefs,
    Branch,
    Tag,
}

/// Fixed local-refs snapshot captured before and after reading history.
/// `refs` is sorted by full ref name so ordering is deterministic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalRefsSnapshot {
    head_oid: Option<CommitOid>,
    head_branch: Option<LocalRefName>,
    refs: Vec<LocalRef>,
}

impl LocalRefsSnapshot {
    pub fn new(
        head_oid: Option<CommitOid>,
        head_branch: Option<LocalRefName>,
        mut refs: Vec<LocalRef>,
    ) -> Result<Self, HistoryModelError> {
        if refs.len() > MAX_LOCAL_REFS {
            return Err(HistoryModelError::TooManyRefs {
                limit: MAX_LOCAL_REFS,
            });
        }
        refs.sort_by(|left, right| left.full_name.cmp(&right.full_name));
        let mut seen = BTreeSet::new();
        for local_ref in &refs {
            if !seen.insert(local_ref.full_name.as_str()) {
                return Err(HistoryModelError::DuplicateRef);
            }
        }
        Ok(Self {
            head_oid,
            head_branch,
            refs,
        })
    }

    pub fn head_oid(&self) -> Option<&CommitOid> {
        self.head_oid.as_ref()
    }

    pub fn head_branch(&self) -> Option<&LocalRefName> {
        self.head_branch.as_ref()
    }

    pub fn refs(&self) -> &[LocalRef] {
        &self.refs
    }

    pub fn find_ref(&self, kind: LocalRefKind, name: &LocalRefName) -> Option<&LocalRef> {
        self.refs
            .iter()
            .find(|local_ref| local_ref.kind == kind && &local_ref.short_name == name)
    }

    /// Maps the public filter to deduplicated OID tips in deterministic order.
    /// Ref names are never passed to Git: only these validated OIDs are used.
    pub fn resolve_tips(
        &self,
        filter: &HistoryFilter,
    ) -> Result<Vec<CommitOid>, HistoryModelError> {
        let mut tips = Vec::new();
        let mut seen = BTreeSet::new();
        let mut push = |oid: &CommitOid| {
            if seen.insert(oid.clone()) {
                tips.push(oid.clone());
            }
        };
        match filter {
            HistoryFilter::Head => {
                if let Some(oid) = &self.head_oid {
                    push(oid);
                }
            }
            HistoryFilter::AllLocalRefs => {
                if let Some(oid) = &self.head_oid {
                    push(oid);
                }
                for local_ref in &self.refs {
                    push(&local_ref.target_oid);
                }
            }
            HistoryFilter::LocalBranch(name) => {
                let local_ref = self
                    .find_ref(LocalRefKind::Branch, name)
                    .ok_or(HistoryModelError::RefNotFound)?;
                push(&local_ref.target_oid);
            }
            HistoryFilter::LocalTag(name) => {
                let local_ref = self
                    .find_ref(LocalRefKind::Tag, name)
                    .ok_or(HistoryModelError::RefNotFound)?;
                push(&local_ref.target_oid);
            }
        }
        Ok(tips)
    }
}

/// Validated, bounded, case-insensitive search query over commit metadata.
/// Matching is performed only in backend memory; the query is never passed to
/// Git as an argument, option, format string or pathspec.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HistorySearchQuery(String);

impl HistorySearchQuery {
    pub fn parse(value: &str) -> Result<Self, HistoryModelError> {
        let trimmed = value.trim();
        if trimmed.is_empty()
            || trimmed.len() > MAX_SEARCH_QUERY_BYTES
            || trimmed.contains('\0')
            || trimmed.chars().any(char::is_control)
        {
            return Err(HistoryModelError::InvalidSearchQuery);
        }
        Ok(Self(trimmed.to_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn matches(&self, commit: &HistoryCommit) -> bool {
        let query = self.0.as_str();
        [
            commit.subject(),
            commit.body(),
            commit.author_name(),
            commit.author_email(),
            commit.committer_name(),
            commit.committer_email(),
        ]
        .iter()
        .any(|field| field.to_lowercase().contains(query))
    }
}

/// Commit metadata exposed to History UI with a bounded body. Diff/patch data
/// is intentionally absent from this model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryCommit {
    oid: CommitOid,
    parents: Vec<CommitOid>,
    author_name: String,
    author_email: String,
    author_timestamp: i64,
    committer_name: String,
    committer_email: String,
    committer_timestamp: i64,
    subject: String,
    body: String,
}

impl HistoryCommit {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        oid: CommitOid,
        parents: Vec<CommitOid>,
        author_name: String,
        author_email: String,
        author_timestamp: i64,
        committer_name: String,
        committer_email: String,
        committer_timestamp: i64,
        subject: String,
    ) -> Result<Self, HistoryModelError> {
        if parents.len() > MAX_COMMIT_PARENTS {
            return Err(HistoryModelError::InvalidParentCount {
                limit: MAX_COMMIT_PARENTS,
            });
        }
        for parent in &parents {
            if parent.len() != oid.len() {
                return Err(HistoryModelError::ParentOidLengthMismatch);
            }
        }
        validate_history_text(
            &author_name,
            MAX_IDENTITY_BYTES,
            HistoryModelError::InvalidIdentityName,
        )?;
        validate_history_text(
            &author_email,
            MAX_IDENTITY_BYTES,
            HistoryModelError::InvalidIdentityEmail,
        )?;
        validate_history_text(
            &committer_name,
            MAX_IDENTITY_BYTES,
            HistoryModelError::InvalidIdentityName,
        )?;
        validate_history_text(
            &committer_email,
            MAX_IDENTITY_BYTES,
            HistoryModelError::InvalidIdentityEmail,
        )?;
        validate_history_text(
            &subject,
            MAX_SUBJECT_BYTES,
            HistoryModelError::InvalidSubject,
        )?;
        Ok(Self {
            oid,
            parents,
            author_name,
            author_email,
            author_timestamp,
            committer_name,
            committer_email,
            committer_timestamp,
            subject,
            body: String::new(),
        })
    }

    pub fn with_body(mut self, body: impl Into<String>) -> Result<Self, HistoryModelError> {
        let body = body.into();
        validate_history_text(
            &body,
            MAX_COMMIT_BODY_BYTES,
            HistoryModelError::InvalidCommitBody,
        )?;
        self.body = body;
        Ok(self)
    }

    pub fn oid(&self) -> &CommitOid {
        &self.oid
    }

    pub fn parents(&self) -> &[CommitOid] {
        &self.parents
    }

    pub fn author_name(&self) -> &str {
        &self.author_name
    }

    pub fn author_email(&self) -> &str {
        &self.author_email
    }

    pub fn author_timestamp(&self) -> i64 {
        self.author_timestamp
    }

    pub fn committer_name(&self) -> &str {
        &self.committer_name
    }

    pub fn committer_email(&self) -> &str {
        &self.committer_email
    }

    pub fn committer_timestamp(&self) -> i64 {
        self.committer_timestamp
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }

    pub fn body(&self) -> &str {
        &self.body
    }
}

fn validate_history_text(
    value: &str,
    max_bytes: usize,
    error: HistoryModelError,
) -> Result<(), HistoryModelError> {
    if value.len() > max_bytes || value.contains('\0') {
        return Err(error);
    }
    Ok(())
}

/// Validated 256-bit opaque token rendered as 64 lowercase hexadecimal chars.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HistorySnapshotId(String);

impl HistorySnapshotId {
    pub fn parse(value: &str) -> Result<Self, HistoryModelError> {
        validate_opaque_token(value)?;
        Ok(Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for HistorySnapshotId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HistoryCursor(String);

impl HistoryCursor {
    pub fn parse(value: &str) -> Result<Self, HistoryModelError> {
        validate_opaque_token(value)?;
        Ok(Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for HistoryCursor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

fn validate_opaque_token(value: &str) -> Result<(), HistoryModelError> {
    if value.len() != OPAQUE_TOKEN_HEX_LEN
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(HistoryModelError::InvalidOpaqueToken);
    }
    Ok(())
}

/// Validates frontend page-size input against the frozen bounds.
pub fn validate_page_size(page_size: Option<usize>) -> Result<usize, HistoryModelError> {
    match page_size {
        None => Ok(DEFAULT_PAGE_SIZE),
        Some(value) if (1..=MAX_PAGE_SIZE).contains(&value) => Ok(value),
        Some(_) => Err(HistoryModelError::InvalidPageSize {
            min: 1,
            max: MAX_PAGE_SIZE,
        }),
    }
}

/// Resolved history page produced by the service and mapped to IPC DTOs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryPage {
    snapshot_id: HistorySnapshotId,
    filter: HistoryFilter,
    refs: LocalRefsSnapshot,
    commits: Vec<HistoryCommit>,
    next_cursor: Option<HistoryCursor>,
    has_more: bool,
    reached_limit: bool,
}

impl HistoryPage {
    pub fn new(
        snapshot_id: HistorySnapshotId,
        filter: HistoryFilter,
        refs: LocalRefsSnapshot,
        commits: Vec<HistoryCommit>,
        next_cursor: Option<HistoryCursor>,
        has_more: bool,
        reached_limit: bool,
    ) -> Self {
        Self {
            snapshot_id,
            filter,
            refs,
            commits,
            next_cursor,
            has_more,
            reached_limit,
        }
    }

    pub fn snapshot_id(&self) -> &HistorySnapshotId {
        &self.snapshot_id
    }

    pub fn filter(&self) -> &HistoryFilter {
        &self.filter
    }

    pub fn refs(&self) -> &LocalRefsSnapshot {
        &self.refs
    }

    pub fn commits(&self) -> &[HistoryCommit] {
        &self.commits
    }

    pub fn next_cursor(&self) -> Option<&HistoryCursor> {
        self.next_cursor.as_ref()
    }

    pub fn has_more(&self) -> bool {
        self.has_more
    }

    pub fn reached_limit(&self) -> bool {
        self.reached_limit
    }

    pub fn estimated_size(&self) -> usize {
        let mut size = std::mem::size_of::<Self>()
            + self.snapshot_id.as_str().len()
            + self.filter.ref_name().map_or(0, |name| name.as_str().len())
            + self
                .next_cursor
                .as_ref()
                .map_or(0, |cursor| cursor.as_str().len());
        size = size.saturating_add(self.refs.estimated_size());
        for commit in &self.commits {
            let parents_size = commit
                .parents
                .iter()
                .map(|parent| std::mem::size_of::<CommitOid>() + parent.as_str().len())
                .fold(0_usize, usize::saturating_add);
            size = size
                .saturating_add(std::mem::size_of::<HistoryCommit>())
                .saturating_add(commit.oid.as_str().len())
                .saturating_add(parents_size)
                .saturating_add(commit.author_name.len())
                .saturating_add(commit.author_email.len())
                .saturating_add(commit.committer_name.len())
                .saturating_add(commit.committer_email.len())
                .saturating_add(commit.subject.len())
                .saturating_add(commit.body.len());
        }
        size
    }
}

impl LocalRefsSnapshot {
    pub fn estimated_size(&self) -> usize {
        let mut size = std::mem::size_of::<Self>()
            + self.head_oid.as_ref().map_or(0, |oid| oid.as_str().len())
            + self
                .head_branch
                .as_ref()
                .map_or(0, |name| name.as_str().len());
        for local_ref in &self.refs {
            size = size
                .saturating_add(std::mem::size_of::<LocalRef>())
                .saturating_add(local_ref.full_name.len())
                .saturating_add(local_ref.short_name.as_str().len())
                .saturating_add(local_ref.target_oid.as_str().len());
        }
        size
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oid(byte: char, len: usize) -> CommitOid {
        let value: String = std::iter::repeat_n(byte, len).collect();
        CommitOid::parse(&value).expect("valid oid")
    }

    fn ref_name(value: &str) -> LocalRefName {
        LocalRefName::parse(value).expect("valid ref name")
    }

    fn local_ref(full_name: &str, kind: LocalRefKind, target: CommitOid) -> LocalRef {
        LocalRef::new(full_name, kind, target).expect("valid ref")
    }

    fn commit(oid_value: CommitOid, parents: Vec<CommitOid>) -> HistoryCommit {
        HistoryCommit::new(
            oid_value,
            parents,
            "Alice".to_owned(),
            "alice@example.com".to_owned(),
            1,
            "Alice".to_owned(),
            "alice@example.com".to_owned(),
            2,
            "Subject".to_owned(),
        )
        .expect("valid commit")
    }

    #[test]
    fn oid_accepts_sha1_and_sha256_hex_only() {
        assert!(CommitOid::parse(&"a".repeat(40)).is_ok());
        assert!(CommitOid::parse(&"0123456789abcdef".repeat(4)).is_ok());
        for invalid in [
            "a".repeat(39),
            "a".repeat(41),
            "g".repeat(40),
            "A".repeat(39) + "g",
            " ".repeat(40),
            String::new(),
        ] {
            assert!(CommitOid::parse(&invalid).is_err());
        }
        assert_eq!(oid('b', 40).as_str(), "b".repeat(40));
    }

    #[test]
    fn timestamps_require_strict_decimal_format() {
        assert_eq!(parse_history_timestamp(b"0").expect("zero"), 0);
        assert_eq!(
            parse_history_timestamp(b"1700000000").expect("ts"),
            1700000000
        );
        assert_eq!(parse_history_timestamp(b"-1").expect("negative"), -1);
        for invalid in [
            b"".as_slice(),
            b"+1",
            b" 1",
            b"1 ",
            b"1a",
            b"--1",
            b"-",
            b"-0",
            b"999999999999999999999999",
        ] {
            assert!(parse_history_timestamp(invalid).is_err());
        }
    }

    #[test]
    fn decode_replaces_invalid_utf8_and_enforces_byte_limit() {
        let decoded =
            decode_history_text(b"ok\xff", 512, HistoryModelError::InvalidSubject).expect("decode");
        assert_eq!(decoded, "ok\u{fffd}");
        assert!(decode_history_text(&[0xff], 2, HistoryModelError::InvalidSubject).is_err());
        assert!(decode_history_text(b"a\0b", 10, HistoryModelError::InvalidSubject).is_err());
        assert!(
            decode_history_text(&vec![b'a'; 513], 512, HistoryModelError::InvalidSubject).is_err()
        );
    }

    #[test]
    fn local_ref_names_and_full_names_are_canonical() {
        for valid in ["main", "feature/x", "release-1.0", "v1.2.3", "tag_1"] {
            assert_eq!(ref_name(valid).as_str(), valid);
        }
        for invalid in [
            "",
            "-option",
            "a..b",
            "a@{b",
            "a b",
            "a~b",
            "a^b",
            "a:b",
            "a?b",
            "a*b",
            "a[b",
            "a\\b",
            ".hidden",
            "a/.hidden",
            "dir/",
            "/dir",
            "a.lock",
            "a/.lock",
            "a//b",
            "@",
            "trail.",
            "a\nb",
        ] {
            assert!(LocalRefName::parse(invalid).is_err(), "{invalid:?}");
        }

        let branch = local_ref("refs/heads/main", LocalRefKind::Branch, oid('a', 40));
        assert_eq!(branch.short_name().as_str(), "main");
        assert!(LocalRef::new("refs/tags/v1", LocalRefKind::Branch, oid('a', 40)).is_err());
        assert!(LocalRef::new(
            "refs/remotes/origin/main",
            LocalRefKind::Branch,
            oid('a', 40)
        )
        .is_err());
        assert!(LocalRef::new("HEAD", LocalRefKind::Branch, oid('a', 40)).is_err());
        assert!(LocalRef::new(
            format!("refs/heads/{}", "a".repeat(257)),
            LocalRefKind::Branch,
            oid('a', 40)
        )
        .is_err());
    }

    #[test]
    fn refs_snapshot_sorts_rejects_duplicates_and_enforces_limit() {
        let branch = local_ref("refs/heads/main", LocalRefKind::Branch, oid('a', 40));
        let tag = local_ref("refs/tags/v1", LocalRefKind::Tag, oid('b', 40));
        let snapshot = LocalRefsSnapshot::new(
            Some(oid('c', 40)),
            Some(ref_name("main")),
            vec![tag.clone(), branch.clone()],
        )
        .expect("snapshot");
        assert_eq!(snapshot.refs()[0].full_name(), "refs/heads/main");
        assert_eq!(snapshot.refs()[1].full_name(), "refs/tags/v1");
        assert_eq!(
            snapshot
                .find_ref(LocalRefKind::Branch, &ref_name("main"))
                .expect("branch")
                .target_oid(),
            branch.target_oid()
        );

        assert_eq!(
            LocalRefsSnapshot::new(None, None, vec![branch.clone(), branch.clone()]).unwrap_err(),
            HistoryModelError::DuplicateRef
        );

        let mut too_many = Vec::new();
        for index in 0..=MAX_LOCAL_REFS {
            too_many.push(local_ref(
                &format!("refs/heads/b{index}"),
                LocalRefKind::Branch,
                oid('a', 40),
            ));
        }
        assert_eq!(
            LocalRefsSnapshot::new(None, None, too_many).unwrap_err(),
            HistoryModelError::TooManyRefs {
                limit: MAX_LOCAL_REFS
            }
        );
    }

    #[test]
    fn filter_maps_to_deduplicated_tips_and_never_resolves_missing_ref() {
        let branch = local_ref("refs/heads/main", LocalRefKind::Branch, oid('a', 40));
        let other = local_ref("refs/heads/dev", LocalRefKind::Branch, oid('a', 40));
        let tag = local_ref("refs/tags/v1", LocalRefKind::Tag, oid('b', 40));
        let head = oid('c', 40);
        let snapshot = LocalRefsSnapshot::new(
            Some(head.clone()),
            Some(ref_name("main")),
            vec![branch, other, tag],
        )
        .expect("snapshot");

        assert_eq!(
            snapshot.resolve_tips(&HistoryFilter::Head).expect("head"),
            vec![head.clone()]
        );
        assert_eq!(
            snapshot
                .resolve_tips(&HistoryFilter::AllLocalRefs)
                .expect("all"),
            vec![head.clone(), oid('a', 40), oid('b', 40)]
        );
        assert_eq!(
            snapshot
                .resolve_tips(&HistoryFilter::LocalBranch(ref_name("main")))
                .expect("branch"),
            vec![oid('a', 40)]
        );
        assert_eq!(
            snapshot
                .resolve_tips(&HistoryFilter::LocalTag(ref_name("v1")))
                .expect("tag"),
            vec![oid('b', 40)]
        );
        assert_eq!(
            snapshot
                .resolve_tips(&HistoryFilter::LocalBranch(ref_name("missing")))
                .unwrap_err(),
            HistoryModelError::RefNotFound
        );
        assert_eq!(
            snapshot
                .resolve_tips(&HistoryFilter::LocalTag(ref_name("main")))
                .unwrap_err(),
            HistoryModelError::RefNotFound
        );

        let unborn =
            LocalRefsSnapshot::new(None, Some(ref_name("main")), Vec::new()).expect("unborn");
        assert!(unborn
            .resolve_tips(&HistoryFilter::Head)
            .expect("head")
            .is_empty());
        assert!(unborn
            .resolve_tips(&HistoryFilter::AllLocalRefs)
            .expect("all")
            .is_empty());
        assert_eq!(
            unborn
                .resolve_tips(&HistoryFilter::LocalBranch(ref_name("main")))
                .unwrap_err(),
            HistoryModelError::RefNotFound
        );
    }

    #[test]
    fn commit_validates_parents_timestamps_and_metadata_limits() {
        let root = commit(oid('a', 40), Vec::new());
        assert_eq!(root.parents().len(), 0);
        assert_eq!(root.author_name(), "Alice");
        assert_eq!(root.committer_timestamp(), 2);

        let merge = commit(oid('a', 40), vec![oid('b', 40), oid('c', 40)]);
        assert_eq!(merge.parents().len(), 2);

        let too_many_parents: Vec<CommitOid> =
            (0..=MAX_COMMIT_PARENTS).map(|_| oid('b', 40)).collect();
        assert!(matches!(
            HistoryCommit::new(
                oid('a', 40),
                too_many_parents,
                "A".to_owned(),
                "a@b".to_owned(),
                0,
                "A".to_owned(),
                "a@b".to_owned(),
                0,
                "s".to_owned(),
            ),
            Err(HistoryModelError::InvalidParentCount { .. })
        ));

        assert!(HistoryCommit::new(
            oid('a', 40),
            vec![oid('b', 64)],
            "A".to_owned(),
            "a@b".to_owned(),
            0,
            "A".to_owned(),
            "a@b".to_owned(),
            0,
            "s".to_owned(),
        )
        .is_err());

        let long_name = "n".repeat(MAX_IDENTITY_BYTES + 1);
        assert!(HistoryCommit::new(
            oid('a', 40),
            Vec::new(),
            long_name.clone(),
            "a@b".to_owned(),
            0,
            "A".to_owned(),
            "a@b".to_owned(),
            0,
            "s".to_owned(),
        )
        .is_err());

        let long_subject = "s".repeat(MAX_SUBJECT_BYTES + 1);
        assert!(HistoryCommit::new(
            oid('a', 40),
            Vec::new(),
            "A".to_owned(),
            "a@b".to_owned(),
            0,
            "A".to_owned(),
            "a@b".to_owned(),
            0,
            long_subject,
        )
        .is_err());

        assert!(HistoryCommit::new(
            oid('a', 40),
            Vec::new(),
            "A\0B".to_owned(),
            "a@b".to_owned(),
            0,
            "A".to_owned(),
            "a@b".to_owned(),
            0,
            "s".to_owned(),
        )
        .is_err());
    }

    #[test]
    fn opaque_tokens_are_64_lowercase_hex_and_page_size_is_bounded() {
        let valid = "0123456789abcdef".repeat(4);
        assert_eq!(
            HistorySnapshotId::parse(&valid).expect("snap").as_str(),
            valid
        );
        assert_eq!(
            HistoryCursor::parse(&valid).expect("cursor").as_str(),
            valid
        );
        for invalid in [
            "a".repeat(63),
            "a".repeat(65),
            "A".repeat(64),
            "g".repeat(64),
            "-".repeat(64),
            String::new(),
        ] {
            assert!(HistorySnapshotId::parse(&invalid).is_err());
            assert!(HistoryCursor::parse(&invalid).is_err());
        }

        assert_eq!(
            validate_page_size(None).expect("default"),
            DEFAULT_PAGE_SIZE
        );
        assert_eq!(validate_page_size(Some(1)).expect("min"), 1);
        assert_eq!(
            validate_page_size(Some(MAX_PAGE_SIZE)).expect("max"),
            MAX_PAGE_SIZE
        );
        assert!(validate_page_size(Some(0)).is_err());
        assert!(validate_page_size(Some(MAX_PAGE_SIZE + 1)).is_err());
    }
}
