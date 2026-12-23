use std::path::{Path, PathBuf};

use crate::domain::changes::RepoPath;

use super::error::{GitError, GitErrorKind};

/// Canonicalized existing repository root directory. This validates the
/// filesystem root only; Git-specific worktree validation belongs to Stage 4.3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryRoot(PathBuf);

impl RepositoryRoot {
    pub fn new(path: &Path) -> Result<Self, GitError> {
        let metadata = std::fs::metadata(path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                GitError::simple(GitErrorKind::RepositoryNotFound)
            } else {
                GitError::simple(GitErrorKind::InvalidRepository(format!(
                    "cannot access repository root: {error}"
                )))
            }
        })?;
        if !metadata.is_dir() {
            return Err(GitError::simple(GitErrorKind::InvalidRepository(
                "repository root is not a directory".to_owned(),
            )));
        }
        let canonical = std::fs::canonicalize(path).map_err(|error| {
            GitError::simple(GitErrorKind::InvalidRepository(format!(
                "cannot canonicalize repository root: {error}"
            )))
        })?;
        // The marker is validated by existence only: both a `.git` directory
        // and a worktree/submodule `.git` file are accepted. Its entry type
        // (including symlink/reparse forms) is intentionally not classified
        // here and its contents are never read; this is not a security boundary.
        // Containment remains enforced by canonicalization and
        // `resolve_existing_within_repository`, while Git CLI validates the repo.
        if !canonical.join(".git").exists() {
            return Err(GitError::simple(GitErrorKind::InvalidRepository(
                "repository root has no .git entry".to_owned(),
            )));
        }
        Ok(Self(canonical))
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }

    /// Lexical join of a validated relative path. No filesystem I/O and no
    /// symlink resolution; Infrastructure callers that read a file must still
    /// canonicalize/check containment for existing paths.
    pub fn resolve_relative_path(&self, path: &RepoPath) -> PathBuf {
        let mut resolved = self.0.clone();
        for component in path.as_str().split('/') {
            resolved.push(component);
        }
        resolved
    }

    /// Resolves an existing path and verifies that its canonical location
    /// stays inside the canonical repository root. This rejects symlink and
    /// junction escapes before any untracked-file read.
    pub fn resolve_existing_within_repository(&self, path: &RepoPath) -> Result<PathBuf, GitError> {
        let lexical = self.resolve_relative_path(path);
        let canonical = std::fs::canonicalize(&lexical).map_err(|error| {
            GitError::simple(GitErrorKind::PathInvalid(format!(
                "cannot resolve repository-relative path: {error}"
            )))
        })?;
        if !canonical.starts_with(&self.0) {
            return Err(GitError::simple(GitErrorKind::PathInvalid(
                "path resolves outside the repository root".to_owned(),
            )));
        }
        Ok(canonical)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_existing_repository_root_and_joins_relative_paths() {
        let root = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(root.path().join(".git")).expect("create .git marker");
        let repository = RepositoryRoot::new(root.path()).expect("valid repository root");
        assert!(repository.as_path().is_absolute());
        assert_eq!(
            repository.resolve_relative_path(&RepoPath::parse("src/lib.rs").expect("path")),
            repository.as_path().join("src").join("lib.rs")
        );
    }

    #[test]
    fn accepts_git_file_marker_for_worktree_or_submodule() {
        let root = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            root.path().join(".git"),
            b"gitdir: ../main/.git/worktrees/linked\n",
        )
        .expect("create .git file marker");
        let repository = RepositoryRoot::new(root.path()).expect("valid worktree root");
        assert!(repository.as_path().is_absolute());
    }

    #[test]
    fn resolves_existing_path_within_repository_and_rejects_missing_paths() {
        let root = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(root.path().join(".git")).expect("create .git marker");
        let repository = RepositoryRoot::new(root.path()).expect("valid repository root");
        let file = root.path().join("src").join("lib.rs");
        std::fs::create_dir(root.path().join("src")).expect("create src");
        std::fs::write(&file, b"fn main() {}").expect("write file");

        let resolved = repository
            .resolve_existing_within_repository(&RepoPath::parse("src/lib.rs").expect("path"))
            .expect("existing path resolves");
        assert_eq!(
            resolved,
            std::fs::canonicalize(&file).expect("canonical file")
        );

        let missing = repository
            .resolve_existing_within_repository(&RepoPath::parse("src/missing.rs").expect("path"))
            .expect_err("missing path must fail");
        assert!(matches!(missing.kind(), GitErrorKind::PathInvalid(_)));
    }

    #[cfg(windows)]
    #[test]
    fn rejects_symlink_escape_when_platform_permits_symlink_creation() {
        let root = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(root.path().join(".git")).expect("create .git marker");
        let outside = tempfile::tempdir().expect("outside tempdir");
        let secret = outside.path().join("secret.txt");
        std::fs::write(&secret, b"secret").expect("write outside file");
        let link = root.path().join("link.txt");
        if let Err(error) = std::os::windows::fs::symlink_file(&secret, &link) {
            eprintln!(
                "skipping symlink escape test: symlink creation is unavailable on this host: {error}"
            );
            return;
        }
        let repository = RepositoryRoot::new(root.path()).expect("valid repository root");
        let result = repository
            .resolve_existing_within_repository(&RepoPath::parse("link.txt").expect("path"))
            .expect_err("symlink escape must be rejected");
        assert!(matches!(result.kind(), GitErrorKind::PathInvalid(_)));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape() {
        let root = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(root.path().join(".git")).expect("create .git marker");
        let outside = tempfile::tempdir().expect("outside tempdir");
        let secret = outside.path().join("secret.txt");
        std::fs::write(&secret, b"secret").expect("write outside file");
        std::os::unix::fs::symlink(&secret, root.path().join("link.txt")).expect("create symlink");
        let repository = RepositoryRoot::new(root.path()).expect("valid repository root");
        let result = repository
            .resolve_existing_within_repository(&RepoPath::parse("link.txt").expect("path"))
            .expect_err("symlink escape must be rejected");
        assert!(matches!(result.kind(), GitErrorKind::PathInvalid(_)));
    }

    #[test]
    fn rejects_missing_non_directory_and_non_repository_paths() {
        let root = tempfile::tempdir().expect("tempdir");
        let missing = root.path().join("missing");
        assert!(matches!(
            RepositoryRoot::new(&missing).expect_err("missing").kind(),
            GitErrorKind::RepositoryNotFound
        ));

        let file = root.path().join("file");
        std::fs::write(&file, b"x").expect("write file");
        assert!(matches!(
            RepositoryRoot::new(&file).expect_err("file").kind(),
            GitErrorKind::InvalidRepository(_)
        ));

        let plain_dir = root.path().join("plain");
        std::fs::create_dir(&plain_dir).expect("plain dir");
        assert!(matches!(
            RepositoryRoot::new(&plain_dir)
                .expect_err("plain dir")
                .kind(),
            GitErrorKind::InvalidRepository(_)
        ));
    }
}
