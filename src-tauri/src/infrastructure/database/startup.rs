use std::fs::{self, Metadata};
use std::path::Path;

use crate::errors::codes;
use crate::infrastructure::filesystem::paths::AppPaths;

use super::error::DbError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupMode {
    FirstLaunch,
    Existing,
}

/// Inspects the application data directory before any database file is opened.
///
/// Any recovery marker or recovery directory is a fail-closed condition. All
/// recovery data is preserved exactly as found; no file is deleted, moved, or
/// opened while a recovery or layout condition is unresolved.
pub fn inspect(paths: &AppPaths) -> Result<StartupMode, DbError> {
    let root = paths.root();
    let Some(root_metadata) = symlink_metadata_if_present(root)? else {
        return Ok(StartupMode::FirstLaunch);
    };
    if root_metadata.file_type().is_symlink() {
        return Err(blocked(
            codes::DB_UNSUPPORTED_LAYOUT,
            "The EasyGit data path is a symbolic link or reparse point. No files were changed.",
            vec!["%LOCALAPPDATA%\\EasyGit".to_owned()],
        ));
    }
    if !root_metadata.is_dir() {
        return Err(blocked(
            codes::DB_UNSUPPORTED_LAYOUT,
            "The EasyGit data path exists but is not a directory. No files were changed.",
            vec!["%LOCALAPPDATA%\\EasyGit".to_owned()],
        ));
    }

    let mut marker_artifacts = Vec::new();
    if entry_is_present(paths.recovery_marker())? {
        marker_artifacts.push("recovery.json".to_owned());
    }
    if entry_is_present(paths.recovery_marker_tmp())? {
        marker_artifacts.push("recovery.json.tmp".to_owned());
    }
    if !marker_artifacts.is_empty() {
        return Err(recovery_blocked(marker_artifacts));
    }

    let root_entries = read_dir_names(root)?;
    let recovery_artifacts: Vec<String> = root_entries
        .iter()
        .filter(|name| is_recovery_directory(name))
        .cloned()
        .collect();
    if !recovery_artifacts.is_empty() {
        return Err(recovery_blocked(recovery_artifacts));
    }

    if symlink_metadata_if_present(paths.data_dir())?.is_some() {
        return inspect_existing(paths);
    }

    // data\ is absent: creation of a new database is allowed only when every
    // known recovery artifact, backup and unknown root entry is absent.
    let mut evidence = Vec::new();
    if let Some(backups_metadata) = symlink_metadata_if_present(paths.backups_dir())? {
        if !backups_metadata.is_dir() {
            evidence.push("backups (not a directory)".to_owned());
        } else if !read_dir_names(paths.backups_dir())?.is_empty() {
            evidence.push("backups/ (non-empty)".to_owned());
        }
    }
    for name in &root_entries {
        match name.as_str() {
            "logs" => match symlink_metadata_if_present(&root.join("logs"))? {
                Some(metadata) if !metadata.file_type().is_symlink() && metadata.is_dir() => {}
                _ => evidence.push(name.clone()),
            },
            "backups" => {}
            _ => evidence.push(name.clone()),
        }
    }
    evidence.sort();
    evidence.dedup();

    if !evidence.is_empty() {
        return Err(blocked(
            codes::DB_FIRST_RUN_BLOCKED,
            "Previous EasyGit data or recovery artifacts were found, but the active database is missing. A new database will not be created automatically. Inspect the data directory and restore a verified backup if needed.",
            evidence,
        ));
    }

    Ok(StartupMode::FirstLaunch)
}

fn inspect_existing(paths: &AppPaths) -> Result<StartupMode, DbError> {
    let data_dir = paths.data_dir();
    let Some(data_metadata) = symlink_metadata_if_present(data_dir)? else {
        return Err(blocked(
            codes::DB_UNSUPPORTED_LAYOUT,
            "The data path disappeared during startup inspection. No files were changed.",
            vec!["data".to_owned()],
        ));
    };
    if data_metadata.file_type().is_symlink() {
        return Err(blocked(
            codes::DB_UNSUPPORTED_LAYOUT,
            "The data path is a symbolic link or reparse point. No files were changed.",
            vec!["data".to_owned()],
        ));
    }
    if !data_metadata.is_dir() {
        return Err(blocked(
            codes::DB_UNSUPPORTED_LAYOUT,
            "The data path exists but is not a directory. No files were changed.",
            vec!["data".to_owned()],
        ));
    }

    let data_entries = read_dir_names(data_dir)?;
    let unexpected: Vec<String> = data_entries
        .iter()
        .filter(|name| !is_allowed_data_entry(name))
        .map(|name| format!("data/{name}"))
        .collect();
    if !unexpected.is_empty() {
        return Err(blocked(
            codes::DB_UNSUPPORTED_LAYOUT,
            "The data directory contains unexpected entries. EasyGit stopped without changing files.",
            unexpected,
        ));
    }

    let Some(db_metadata) = symlink_metadata_if_present(paths.db_path())? else {
        return Err(blocked(
            codes::DB_FIRST_RUN_BLOCKED,
            "The data directory exists but easygit.db is missing. A new database will not be created automatically.",
            vec!["data/ (without easygit.db)".to_owned()],
        ));
    };
    if db_metadata.file_type().is_symlink() || !db_metadata.is_file() {
        return Err(blocked(
            codes::DB_UNSUPPORTED_LAYOUT,
            "The database path exists but is not a regular file. No files were changed.",
            vec!["data/easygit.db".to_owned()],
        ));
    }
    if db_metadata.len() == 0 {
        return Err(blocked(
            codes::DB_UNSUPPORTED_LAYOUT,
            "An empty database file was found. EasyGit stopped without changing files; the existing file was preserved.",
            vec!["data/easygit.db (0 bytes)".to_owned()],
        ));
    }

    let backups_present = backups_have_entries(paths.backups_dir())?;
    if backups_present {
        tracing::info!(
            "backups directory is not empty; the existing database will be opened normally"
        );
    }

    Ok(StartupMode::Existing)
}

fn symlink_metadata_if_present(path: &Path) -> Result<Option<Metadata>, DbError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(DbError::Io(error)),
    }
}

/// Presence check that does not follow symlinks. A broken symlink or reparse
/// point still counts as an existing entry for recovery markers.
fn entry_is_present(path: &Path) -> Result<bool, DbError> {
    Ok(symlink_metadata_if_present(path)?.is_some())
}

fn read_dir_names(dir: &Path) -> Result<Vec<String>, DbError> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

fn backups_have_entries(dir: &Path) -> Result<bool, DbError> {
    let Some(metadata) = symlink_metadata_if_present(dir)? else {
        return Ok(false);
    };
    if !metadata.is_dir() {
        return Err(blocked(
            codes::DB_UNSUPPORTED_LAYOUT,
            "The backups path exists but is not a directory. No files were changed.",
            vec!["backups".to_owned()],
        ));
    }
    Ok(!read_dir_names(dir)?.is_empty())
}

fn is_recovery_directory(name: &str) -> bool {
    name.starts_with("data.failed-")
        || name.starts_with("data.restore-")
        || name.starts_with("data.corrupt-")
}

fn is_allowed_data_entry(name: &str) -> bool {
    matches!(name, "easygit.db" | "easygit.db-wal" | "easygit.db-shm")
}

fn recovery_blocked(paths: Vec<String>) -> DbError {
    blocked(
        codes::DB_RECOVERY_REQUIRED,
        "A database recovery artifact was detected. EasyGit stopped without opening or changing the database; inspect the data directory and restore a verified backup only after an explicit decision.",
        paths,
    )
}

fn blocked(code: &'static str, message: &'static str, paths: Vec<String>) -> DbError {
    let details = if paths.is_empty() {
        None
    } else {
        Some(serde_json::json!({ "paths": paths }))
    };
    DbError::StartupBlocked {
        code,
        message: message.to_owned(),
        details,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::filesystem::paths::AppPaths;
    use std::path::PathBuf;

    fn setup(root: &Path, db_bytes: Option<&[u8]>) {
        fs::create_dir_all(root).expect("root");
        let data = root.join("data");
        if let Some(bytes) = db_bytes {
            fs::create_dir_all(&data).expect("data");
            fs::write(data.join("easygit.db"), bytes).expect("db");
        }
        fs::create_dir_all(root.join("logs")).expect("logs");
        fs::create_dir_all(root.join("backups")).expect("backups");
    }

    fn assert_blocked(result: Result<StartupMode, DbError>, expected_code: &str) {
        match result {
            Err(DbError::StartupBlocked { code, .. }) => assert_eq!(code, expected_code),
            other => panic!("expected StartupBlocked({expected_code}), got {other:?}"),
        }
    }

    #[test]
    fn missing_root_is_first_launch_and_valid_existing_is_existing() {
        let root = tempfile::tempdir().expect("tempdir");
        let paths = AppPaths::from_root(root.path().join("missing"));
        assert_eq!(
            inspect(&paths).expect("first launch"),
            StartupMode::FirstLaunch
        );

        let root2 = tempfile::tempdir().expect("tempdir");
        setup(root2.path(), Some(b"not empty"));
        let paths2 = AppPaths::from_root(root2.path());
        assert_eq!(inspect(&paths2).expect("existing"), StartupMode::Existing);
    }

    #[test]
    fn each_recovery_directory_blocks_without_modifying_database() {
        for dir_name in ["data.failed-1", "data.restore-1", "data.corrupt-1"] {
            let root = tempfile::tempdir().expect("tempdir");
            setup(root.path(), Some(b"database-bytes"));
            let artifact = root.path().join(dir_name);
            fs::create_dir_all(&artifact).expect("recovery dir");
            fs::write(artifact.join("marker"), b"recovery").expect("marker");
            let db = root.path().join("data").join("easygit.db");
            let before = fs::read(&db).expect("db before");

            let paths = AppPaths::from_root(root.path());
            assert_blocked(inspect(&paths), codes::DB_RECOVERY_REQUIRED);
            assert_eq!(fs::read(&db).expect("db after"), before);
            assert_eq!(
                fs::read(artifact.join("marker")).expect("marker"),
                b"recovery"
            );
            assert!(!root.path().join("data").join("easygit.db-wal").exists());
            assert!(!root.path().join("data").join("easygit.db-shm").exists());
        }
    }

    #[test]
    fn each_recovery_marker_blocks_for_existing_and_missing_data() {
        for marker in ["recovery.json", "recovery.json.tmp"] {
            let root = tempfile::tempdir().expect("tempdir");
            setup(root.path(), Some(b"database-bytes"));
            fs::write(root.path().join(marker), b"recovery").expect("marker");
            let paths = AppPaths::from_root(root.path());
            assert_blocked(inspect(&paths), codes::DB_RECOVERY_REQUIRED);

            let root_missing_data = tempfile::tempdir().expect("tempdir");
            setup(root_missing_data.path(), None);
            fs::write(root_missing_data.path().join(marker), b"recovery").expect("marker");
            let paths2 = AppPaths::from_root(root_missing_data.path());
            assert_blocked(inspect(&paths2), codes::DB_RECOVERY_REQUIRED);
        }
    }

    #[test]
    fn recovery_directory_blocks_when_data_directory_is_missing() {
        let root = tempfile::tempdir().expect("tempdir");
        setup(root.path(), None);
        fs::create_dir_all(root.path().join("data.failed-1")).expect("recovery dir");
        let paths = AppPaths::from_root(root.path());
        assert_blocked(inspect(&paths), codes::DB_RECOVERY_REQUIRED);
    }

    #[cfg(windows)]
    #[test]
    fn broken_symlink_recovery_marker_blocks_when_platform_permits_creation() {
        let root = tempfile::tempdir().expect("tempdir");
        setup(root.path(), Some(b"database-bytes"));
        let link = root.path().join("recovery.json");
        let target = root.path().join("missing-target");
        if let Err(error) = std::os::windows::fs::symlink_file(&target, &link) {
            eprintln!("skipping broken symlink marker test: symlink unavailable: {error}");
            return;
        }
        let paths = AppPaths::from_root(root.path());
        assert_blocked(inspect(&paths), codes::DB_RECOVERY_REQUIRED);
    }

    #[test]
    fn zero_byte_database_blocks_without_modification() {
        let root = tempfile::tempdir().expect("tempdir");
        setup(root.path(), Some(b""));
        let db = root.path().join("data").join("easygit.db");
        let paths = AppPaths::from_root(root.path());
        assert_blocked(inspect(&paths), codes::DB_UNSUPPORTED_LAYOUT);
        assert_eq!(fs::read(&db).expect("db preserved").len(), 0);
        assert!(!root.path().join("data").join("easygit.db-wal").exists());
        assert!(!root.path().join("data").join("easygit.db-shm").exists());
    }

    #[test]
    fn metadata_error_is_fail_closed() {
        let bad_root = PathBuf::from("bad\0root");
        let paths = AppPaths::from_root(bad_root);
        assert!(matches!(inspect(&paths), Err(DbError::Io(_))));
    }

    #[cfg(windows)]
    #[test]
    fn symlink_database_file_blocks_when_platform_permits_creation() {
        let root = tempfile::tempdir().expect("tempdir");
        setup(root.path(), None);
        let data = root.path().join("data");
        fs::create_dir_all(&data).expect("data");
        let target = root.path().join("target.db");
        fs::write(&target, b"database-bytes").expect("target");
        let link = data.join("easygit.db");
        if let Err(error) = std::os::windows::fs::symlink_file(&target, &link) {
            eprintln!("skipping symlink db test: symlink unavailable: {error}");
            return;
        }
        let paths = AppPaths::from_root(root.path());
        assert_blocked(inspect(&paths), codes::DB_UNSUPPORTED_LAYOUT);
        assert_eq!(
            fs::read(&target).expect("target preserved"),
            b"database-bytes"
        );
    }

    #[test]
    fn non_directory_backups_blocks_existing_database() {
        let root = tempfile::tempdir().expect("tempdir");
        setup(root.path(), Some(b"database-bytes"));
        fs::remove_dir(root.path().join("backups")).expect("remove backups dir");
        fs::write(root.path().join("backups"), b"not a dir").expect("file backups");
        let paths = AppPaths::from_root(root.path());
        assert_blocked(inspect(&paths), codes::DB_UNSUPPORTED_LAYOUT);
    }
}
