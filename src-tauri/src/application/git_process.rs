#![allow(dead_code)]

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const GIT_TIMEOUT: Duration = Duration::from_secs(10);
pub const DIFF_STDOUT_LIMIT: usize = 2 * 1024 * 1024;
pub const GIT_STDERR_LIMIT: usize = 64 * 1024;
pub const LOCAL_WRITE_TIMEOUT: Duration = Duration::from_secs(60);
pub const REMOTE_WRITE_TIMEOUT: Duration = Duration::from_secs(120);
pub const PROCESS_CLEANUP_TIMEOUT: Duration = Duration::from_secs(1);
pub const GIT_STDIN_LIMIT: usize = 64 * 1024;

/// Non-Git parent environment variables that Git for Windows may need. All
/// other variables (especially GIT_* overrides and secrets) are excluded.
pub(crate) const SAFE_PARENT_ENV_KEYS: &[&str] = &[
    "PATH",
    "SystemRoot",
    "SystemDrive",
    "WINDIR",
    "TEMP",
    "TMP",
    "TMPDIR",
    "HOME",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
];

pub(crate) const REQUIRED_GIT_ENV: &[(&str, &str)] = &[
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_PAGER", "cat"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitExecutionProfile {
    ReadOnly,
    LocalWrite,
    RemoteWrite,
}

impl GitExecutionProfile {
    pub fn timeout(self) -> Duration {
        match self {
            Self::ReadOnly => GIT_TIMEOUT,
            Self::LocalWrite => LOCAL_WRITE_TIMEOUT,
            Self::RemoteWrite => REMOTE_WRITE_TIMEOUT,
        }
    }

    pub fn stdout_limit(self) -> usize {
        DIFF_STDOUT_LIMIT
    }

    pub fn stderr_limit(self) -> usize {
        GIT_STDERR_LIMIT
    }

    pub fn cleanup_timeout(self) -> Duration {
        PROCESS_CLEANUP_TIMEOUT
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GitProcessSpecError {
    RelativeExecutable,
    InvalidExecutable,
    InvalidArgument,
    InvalidWorkingDirectory,
    StdinTooLarge,
}

impl fmt::Display for GitProcessSpecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::RelativeExecutable => "Git executable path must be absolute",
            Self::InvalidExecutable => {
                "Git executable is missing, not a regular file, or unsupported"
            }
            Self::InvalidArgument => "Git process argument is invalid",
            Self::InvalidWorkingDirectory => "Git working directory is invalid",
            Self::StdinTooLarge => "Git stdin payload exceeds the allowed limit",
        })
    }
}

impl std::error::Error for GitProcessSpecError {}

/// Validated absolute Git executable path. Relative paths, script shims
/// (`.cmd`/`.bat`), directories, symlinks and non-files are rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GitExecutable(PathBuf);

impl GitExecutable {
    pub(crate) fn new(path: PathBuf) -> Result<Self, GitProcessSpecError> {
        validate_git_executable_path(&path)?;
        Ok(Self(path))
    }

    pub(crate) fn as_path(&self) -> &Path {
        &self.0
    }
}

/// Opaque, validated specification for one Git process. Fields are private and
/// environment is always constructed from the controlled allowlist; callers
/// cannot inject credentials or arbitrary environment variables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GitProcessSpec {
    executable: GitExecutable,
    args: Vec<OsString>,
    current_dir: PathBuf,
    profile: GitExecutionProfile,
    env: Vec<(OsString, OsString)>,
    stdin: Option<Vec<u8>>,
}

impl GitProcessSpec {
    pub(crate) fn new(
        executable: GitExecutable,
        args: Vec<OsString>,
        current_dir: PathBuf,
        profile: GitExecutionProfile,
        stdin: Option<Vec<u8>>,
    ) -> Result<Self, GitProcessSpecError> {
        for arg in &args {
            if arg.encode_wide().any(|unit| unit == 0) {
                return Err(GitProcessSpecError::InvalidArgument);
            }
        }
        if current_dir.as_os_str().is_empty() || !current_dir.is_absolute() {
            return Err(GitProcessSpecError::InvalidWorkingDirectory);
        }
        if let Some(payload) = &stdin {
            if payload.len() > GIT_STDIN_LIMIT {
                return Err(GitProcessSpecError::StdinTooLarge);
            }
        }
        let env = build_controlled_environment(|key| std::env::var_os(key));
        Ok(Self {
            executable,
            args,
            current_dir,
            profile,
            env,
            stdin,
        })
    }

    pub(crate) fn executable(&self) -> &Path {
        self.executable.as_path()
    }

    pub(crate) fn args(&self) -> &[OsString] {
        &self.args
    }

    pub(crate) fn current_dir(&self) -> &Path {
        &self.current_dir
    }

    pub(crate) fn profile(&self) -> GitExecutionProfile {
        self.profile
    }

    pub(crate) fn env(&self) -> &[(OsString, OsString)] {
        &self.env
    }

    pub(crate) fn stdin(&self) -> Option<&[u8]> {
        self.stdin.as_deref()
    }

    pub(crate) fn take_stdin(&mut self) -> Option<Vec<u8>> {
        self.stdin.take()
    }
}

fn validate_git_executable_path(path: &Path) -> Result<(), GitProcessSpecError> {
    if !path.is_absolute() {
        return Err(GitProcessSpecError::RelativeExecutable);
    }
    if cfg!(windows) {
        let extension = path.extension().and_then(OsStr::to_str).unwrap_or("");
        if extension.eq_ignore_ascii_case("cmd")
            || extension.eq_ignore_ascii_case("bat")
            || !extension.eq_ignore_ascii_case("exe")
        {
            return Err(GitProcessSpecError::InvalidExecutable);
        }
    }
    let metadata =
        std::fs::symlink_metadata(path).map_err(|_| GitProcessSpecError::InvalidExecutable)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(GitProcessSpecError::InvalidExecutable);
    }
    Ok(())
}

pub(crate) fn build_controlled_environment(
    parent: impl Fn(&str) -> Option<OsString>,
) -> Vec<(OsString, OsString)> {
    let mut environment = Vec::new();
    for key in SAFE_PARENT_ENV_KEYS {
        if let Some(value) = parent(key) {
            environment.push((OsString::from(key), value));
        }
    }
    for (key, value) in REQUIRED_GIT_ENV {
        environment.push((OsString::from(key), OsString::from(value)));
    }
    environment
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_exe(name: &str) -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().expect("tempdir");
        let path = root.path().join(name);
        std::fs::write(&path, b"fake").expect("write");
        (root, path)
    }

    #[test]
    fn rejects_relative_cmd_bat_directory_and_missing_executable() {
        assert_eq!(
            GitExecutable::new(PathBuf::from("git.exe")).expect_err("relative"),
            GitProcessSpecError::RelativeExecutable
        );
        for name in ["git.cmd", "git.bat"] {
            let (_root, path) = temp_exe(name);
            assert_eq!(
                GitExecutable::new(path).expect_err("script"),
                GitProcessSpecError::InvalidExecutable
            );
        }
        let root = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            GitExecutable::new(root.path().to_path_buf()).expect_err("directory"),
            GitProcessSpecError::InvalidExecutable
        );
        let missing = root.path().join("missing.exe");
        assert_eq!(
            GitExecutable::new(missing).expect_err("missing"),
            GitProcessSpecError::InvalidExecutable
        );
    }

    #[test]
    fn accepts_regular_absolute_exe_and_builds_controlled_environment() {
        let (_root, path) = temp_exe("git.exe");
        let spec = GitProcessSpec::new(
            GitExecutable::new(path.clone()).expect("executable"),
            vec![OsString::from("--version")],
            std::env::temp_dir(),
            GitExecutionProfile::LocalWrite,
            Some(b"input".to_vec()),
        )
        .expect("spec");
        assert_eq!(spec.executable(), path);
        assert_eq!(spec.profile().timeout(), Duration::from_secs(60));
        assert_eq!(spec.stdin(), Some(b"input".as_slice()));
        let environment = build_controlled_environment(|key| match key {
            "PATH" => Some(OsString::from("C:\\Windows")),
            "GIT_DIR" => Some(OsString::from("C:\\evil")),
            "SECRET_TOKEN" => Some(OsString::from("secret")),
            "OPENAI_API_KEY" => Some(OsString::from("secret")),
            _ => None,
        });
        let keys: Vec<String> = environment
            .iter()
            .map(|(key, _)| key.to_string_lossy().into_owned())
            .collect();
        assert!(keys.iter().any(|key| key == "PATH"));
        assert!(!keys.iter().any(|key| key == "GIT_DIR"));
        assert!(!keys.iter().any(|key| key == "SECRET_TOKEN"));
        assert!(!keys.iter().any(|key| key == "OPENAI_API_KEY"));
        assert!(environment
            .iter()
            .any(|(key, value)| { key == "GIT_OPTIONAL_LOCKS" && value == "0" }));
        assert!(environment
            .iter()
            .any(|(key, value)| key == "GIT_TERMINAL_PROMPT" && value == "0"));
        assert!(environment
            .iter()
            .any(|(key, value)| key == "GIT_PAGER" && value == "cat"));
    }

    #[test]
    fn rejects_nul_argument_and_oversized_stdin() {
        let (_root, path) = temp_exe("git.exe");
        let executable = GitExecutable::new(path).expect("executable");
        let nul = OsString::from("bad\0arg");
        assert_eq!(
            GitProcessSpec::new(
                executable.clone(),
                vec![nul],
                std::env::temp_dir(),
                GitExecutionProfile::ReadOnly,
                None,
            )
            .expect_err("nul"),
            GitProcessSpecError::InvalidArgument
        );
        assert_eq!(
            GitProcessSpec::new(
                executable,
                Vec::new(),
                std::env::temp_dir(),
                GitExecutionProfile::ReadOnly,
                Some(vec![0; GIT_STDIN_LIMIT + 1]),
            )
            .expect_err("stdin"),
            GitProcessSpecError::StdinTooLarge
        );
    }
}
