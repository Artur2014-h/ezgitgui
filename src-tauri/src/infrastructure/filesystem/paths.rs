use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppPaths {
    root: PathBuf,
    data_dir: PathBuf,
    db_path: PathBuf,
    backups_dir: PathBuf,
    logs_dir: PathBuf,
    recovery_marker: PathBuf,
    recovery_marker_tmp: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum PathsError {
    #[error("LOCALAPPDATA environment variable is not set")]
    MissingLocalAppData,
    #[error("failed to create application directories: {0}")]
    CreateDirs(#[from] io::Error),
}

impl AppPaths {
    /// Resolves `%LOCALAPPDATA%\EasyGit\` on Windows.
    pub fn resolve() -> Result<Self, PathsError> {
        let local_app_data = std::env::var_os("LOCALAPPDATA")
            .filter(|value| !value.is_empty())
            .ok_or(PathsError::MissingLocalAppData)?;
        Ok(Self::from_root(
            PathBuf::from(local_app_data).join("EasyGit"),
        ))
    }

    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let data_dir = root.join("data");
        Self {
            db_path: data_dir.join("easygit.db"),
            backups_dir: root.join("backups"),
            logs_dir: root.join("logs"),
            recovery_marker: root.join("recovery.json"),
            recovery_marker_tmp: root.join("recovery.json.tmp"),
            data_dir,
            root,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn backups_dir(&self) -> &Path {
        &self.backups_dir
    }

    pub fn logs_dir(&self) -> &Path {
        &self.logs_dir
    }

    pub fn recovery_marker(&self) -> &Path {
        &self.recovery_marker
    }

    pub fn recovery_marker_tmp(&self) -> &Path {
        &self.recovery_marker_tmp
    }

    /// Creates only the directories that are always safe to create before
    /// startup detection: the root, logs and an empty backups directory.
    /// `data\` is created exclusively by the database worker on first launch.
    pub fn ensure_runtime_dirs(&self) -> Result<(), PathsError> {
        std::fs::create_dir_all(&self.root)?;
        std::fs::create_dir_all(&self.logs_dir)?;
        std::fs::create_dir_all(&self.backups_dir)?;
        Ok(())
    }
}
