use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GitExecutable(PathBuf);

impl GitExecutable {
    pub(crate) fn as_path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn resolve() -> Result<Self, GitExecutableError> {
        let well_known = well_known_git_candidates();
        let path_env = std::env::var_os("PATH");
        Self::resolve_from_candidates(well_known, path_env.as_deref())
    }

    fn resolve_from_candidates(
        well_known: impl IntoIterator<Item = PathBuf>,
        path_env: Option<&OsStr>,
    ) -> Result<Self, GitExecutableError> {
        for candidate in well_known.into_iter().chain(path_git_candidates(path_env)) {
            if is_valid_git_executable(&candidate) {
                return Ok(Self(candidate));
            }
        }
        Err(GitExecutableError::NotFound)
    }

    #[cfg(test)]
    pub(crate) fn from_path_for_tests(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GitExecutableError {
    NotFound,
}

fn is_valid_git_executable(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    if cfg!(windows) {
        let extension = path.extension().and_then(OsStr::to_str).unwrap_or("");
        if extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat") {
            return false;
        }
        if !extension.eq_ignore_ascii_case("exe") {
            return false;
        }
    }
    std::fs::symlink_metadata(path)
        .map(|metadata| !metadata.file_type().is_symlink() && metadata.is_file())
        .unwrap_or(false)
}

fn well_known_git_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    #[cfg(windows)]
    {
        for key in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(key) {
                push_git_installation_candidates(&mut candidates, PathBuf::from(base));
            }
        }
        if let Some(base) = std::env::var_os("LOCALAPPDATA") {
            let local = PathBuf::from(base);
            if local.is_absolute() {
                push_git_installation_candidates(&mut candidates, local.join("Programs"));
            }
        }
    }
    candidates
}

fn push_git_installation_candidates(candidates: &mut Vec<PathBuf>, base: PathBuf) {
    if !base.is_absolute() {
        return;
    }
    let git = base.join("Git");
    candidates.push(git.join("cmd").join(executable_name()));
    candidates.push(git.join("bin").join(executable_name()));
}

fn executable_name() -> &'static str {
    if cfg!(windows) {
        "git.exe"
    } else {
        "git"
    }
}

fn path_git_candidates(path_env: Option<&OsStr>) -> Vec<PathBuf> {
    let Some(path_env) = path_env else {
        return Vec::new();
    };
    let raw = path_env.to_string_lossy();
    let entries: Vec<String> = if cfg!(windows) {
        raw.split(';').map(str::to_owned).collect()
    } else {
        raw.split(':').map(str::to_owned).collect()
    };

    let mut candidates = Vec::new();
    for entry in entries {
        let trimmed = entry.trim().trim_matches('"').trim();
        if trimmed.is_empty() {
            continue;
        }
        let directory = PathBuf::from(trimmed);
        if !directory.is_absolute() {
            continue;
        }
        candidates.push(directory.join(executable_name()));
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fake_executable(dir: &Path, name: &str) -> PathBuf {
        fs::create_dir_all(dir).expect("create dir");
        let path = dir.join(name);
        fs::write(&path, b"fake executable").expect("write");
        path
    }

    #[test]
    fn well_known_candidate_has_priority_over_path() {
        let root = tempfile::tempdir().expect("tempdir");
        let well_known = fake_executable(&root.path().join("well"), "git.exe");
        let path_dir = root.path().join("path");
        let path_candidate = fake_executable(&path_dir, "git.exe");
        let path_env = path_dir.as_os_str().to_os_string();

        let resolved = GitExecutable::resolve_from_candidates(
            vec![well_known.clone()],
            Some(path_env.as_os_str()),
        )
        .expect("resolve");
        assert_eq!(resolved.as_path(), well_known);
        assert_ne!(resolved.as_path(), path_candidate);
    }

    #[test]
    fn path_candidates_support_spaces_unicode_and_quotes() {
        let root = tempfile::tempdir().expect("tempdir");
        let dir = root.path().join("Папка с пробелами").join("Git");
        let expected = fake_executable(&dir, "git.exe");
        let path_env = format!("\"{}\";;relative\\dir", dir.to_string_lossy());
        let resolved =
            GitExecutable::resolve_from_candidates(Vec::new(), Some(OsStr::new(&path_env)))
                .expect("resolve unicode path");
        assert_eq!(resolved.as_path(), expected);
    }

    #[test]
    fn well_known_installation_order_prefers_cmd_then_bin() {
        let root = tempfile::tempdir().expect("tempdir");
        let mut candidates = Vec::new();
        push_git_installation_candidates(&mut candidates, root.path().to_path_buf());
        assert_eq!(candidates.len(), 2);
        assert_eq!(
            candidates[0],
            root.path().join("Git").join("cmd").join(executable_name())
        );
        assert_eq!(
            candidates[1],
            root.path().join("Git").join("bin").join(executable_name())
        );
        push_git_installation_candidates(&mut candidates, PathBuf::from("relative"));
        assert_eq!(
            candidates.len(),
            2,
            "relative installation roots must be ignored"
        );
    }

    #[test]
    fn rejects_directory_cmd_and_bat_files_and_relative_paths() {
        let root = tempfile::tempdir().expect("tempdir");
        let dir = root.path().join("git-dir");
        fs::create_dir_all(&dir).expect("directory");
        assert!(!is_valid_git_executable(&dir));

        for name in ["git.cmd", "git.bat"] {
            let path = fake_executable(&root.path().join(name), name);
            assert!(!is_valid_git_executable(&path), "{name} must be rejected");
        }
        assert!(!is_valid_git_executable(Path::new("git.exe")));
        assert!(!is_valid_git_executable(Path::new("relative/git.exe")));
    }

    #[test]
    fn missing_and_empty_path_entries_are_ignored() {
        let root = tempfile::tempdir().expect("tempdir");
        let path_env = format!(";;relative;{}", root.path().to_string_lossy());
        let result =
            GitExecutable::resolve_from_candidates(Vec::new(), Some(OsStr::new(&path_env)));
        assert_eq!(result, Err(GitExecutableError::NotFound));
        assert_eq!(
            GitExecutable::resolve_from_candidates(Vec::new(), None),
            Err(GitExecutableError::NotFound)
        );
    }

    #[test]
    fn multiple_path_installations_use_first_valid_candidate() {
        let root = tempfile::tempdir().expect("tempdir");
        let first_dir = root.path().join("first");
        let second_dir = root.path().join("second");
        let first = fake_executable(&first_dir, "git.exe");
        let _second = fake_executable(&second_dir, "git.exe");
        let path_env = format!(
            "{};{}",
            first_dir.to_string_lossy(),
            second_dir.to_string_lossy()
        );
        let resolved =
            GitExecutable::resolve_from_candidates(Vec::new(), Some(OsStr::new(&path_env)))
                .expect("resolve");
        assert_eq!(resolved.as_path(), first);
    }

    #[test]
    fn invalid_first_path_entry_falls_through_to_next_valid_entry() {
        let root = tempfile::tempdir().expect("tempdir");
        let invalid_dir = root.path().join("invalid");
        fs::create_dir_all(invalid_dir.join("git.exe")).expect("directory candidate");
        let valid_dir = root.path().join("valid");
        let valid = fake_executable(&valid_dir, "git.exe");
        let path_env = format!(
            "{};{}",
            invalid_dir.to_string_lossy(),
            valid_dir.to_string_lossy()
        );
        let resolved =
            GitExecutable::resolve_from_candidates(Vec::new(), Some(OsStr::new(&path_env)))
                .expect("resolve");
        assert_eq!(resolved.as_path(), valid);
    }
}
