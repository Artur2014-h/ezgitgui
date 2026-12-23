use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::backup::Backup;
use rusqlite::{Connection, TransactionBehavior};
use sha2::{Digest, Sha256};

use super::error::DbError;
use super::verify::{integrity_check, map_sqlite};

#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "init",
        sql: include_str!("../../../migrations/0001_init.sql"),
    },
    Migration {
        version: 2,
        name: "recovery_journal",
        sql: include_str!("../../../migrations/0002_recovery_journal.sql"),
    },
    Migration {
        version: 3,
        name: "recovery_verification",
        sql: include_str!("../../../migrations/0003_recovery_verification.sql"),
    },
];

pub fn latest_version(migrations: &[Migration]) -> u32 {
    migrations
        .iter()
        .map(|migration| migration.version)
        .max()
        .unwrap_or(0)
}

pub fn checksum(sql: &str) -> String {
    let digest = Sha256::digest(sql.as_bytes());
    let mut output = String::with_capacity(digest.len() * 2);
    for byte in digest {
        // Writing to a String cannot fail.
        let _ = write!(&mut output, "{byte:02x}");
    }
    output
}

pub fn user_version(conn: &Connection) -> Result<u32, DbError> {
    let raw: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(map_sqlite)?;
    u32::try_from(raw)
        .map_err(|_| DbError::MigrationStateCorrupt(format!("invalid user_version value: {raw}")))
}

/// A database is fresh when it has no schema version and no user tables.
pub fn is_fresh_database(conn: &Connection) -> Result<bool, DbError> {
    if user_version(conn)? != 0 {
        return Ok(false);
    }
    let table_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
            [],
            |row| row.get(0),
        )
        .map_err(map_sqlite)?;
    Ok(table_count == 0)
}

/// Verifies that an already existing database has a valid, initialized
/// migration state before any connection-level PRAGMA or migration runs.
pub(crate) fn validate_existing_database(
    conn: &Connection,
    migrations: &[Migration],
) -> Result<u32, DbError> {
    let current = user_version(conn)?;
    if current == 0 {
        return Err(DbError::MigrationStateCorrupt(
            "existing database has no initialized schema version".to_owned(),
        ));
    }
    verify_applied(conn, migrations, current)?;
    Ok(current)
}

/// Applies pending migrations. Existing databases are backed up first through
/// the SQLite Online Backup API and the backup is verified before any change.
pub fn run_migrations(
    conn: &mut Connection,
    migrations: &[Migration],
    backups_dir: &Path,
    fresh: bool,
) -> Result<u32, DbError> {
    let latest = latest_version(migrations);
    let current = user_version(conn)?;

    if fresh {
        if current != 0 {
            return Err(DbError::MigrationStateCorrupt(format!(
                "fresh database unexpectedly has user_version {current}"
            )));
        }
    } else {
        verify_applied(conn, migrations, current)?;
    }

    if current > latest {
        return Err(DbError::SchemaTooNew {
            found: current,
            supported: latest,
        });
    }
    if current == latest {
        return Ok(current);
    }

    if !fresh && current > 0 {
        let backup_path = create_backup(conn, backups_dir, current)?;
        tracing::info!(
            path = %backup_path.display(),
            from_version = current,
            "database backup created before migration"
        );
    }

    for migration in migrations
        .iter()
        .filter(|migration| migration.version > current)
    {
        apply_migration(conn, migration)?;
    }

    verify_applied(conn, migrations, latest)?;
    Ok(latest)
}

fn verify_applied(
    conn: &Connection,
    migrations: &[Migration],
    current: u32,
) -> Result<(), DbError> {
    let latest = latest_version(migrations);
    if current > latest {
        return Err(DbError::SchemaTooNew {
            found: current,
            supported: latest,
        });
    }
    if current == 0 {
        let has_tables: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%')",
                [],
                |row| row.get(0),
            )
            .map_err(map_sqlite)?;
        if has_tables {
            return Err(DbError::MigrationStateCorrupt(
                "user_version is 0 but schema tables exist".to_owned(),
            ));
        }
        return Ok(());
    }

    let has_migration_table: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations')",
            [],
            |row| row.get(0),
        )
        .map_err(map_sqlite)?;
    if !has_migration_table {
        return Err(DbError::MigrationStateCorrupt(format!(
            "user_version is {current} but schema_migrations is missing"
        )));
    }

    let mut statement = conn
        .prepare("SELECT version, checksum FROM schema_migrations ORDER BY version")
        .map_err(map_sqlite)?;
    let recorded = statement
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(map_sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(map_sqlite)?;

    if recorded.len() != current as usize {
        return Err(DbError::MigrationStateCorrupt(format!(
            "expected {current} migration records, found {}",
            recorded.len()
        )));
    }

    for (index, (version, recorded_checksum)) in recorded.iter().enumerate() {
        let expected_version = (index + 1) as u32;
        if *version != i64::from(expected_version) {
            return Err(DbError::MigrationStateCorrupt(format!(
                "expected migration version {expected_version}, found {version}"
            )));
        }
        let Some(migration) = migrations
            .iter()
            .find(|migration| migration.version == expected_version)
        else {
            return Err(DbError::MigrationStateCorrupt(format!(
                "migration v{expected_version} is not known to this app"
            )));
        };
        if checksum(migration.sql) != *recorded_checksum {
            return Err(DbError::MigrationStateCorrupt(format!(
                "checksum mismatch for migration v{expected_version}"
            )));
        }
    }

    Ok(())
}

fn apply_migration(conn: &mut Connection, migration: &Migration) -> Result<(), DbError> {
    let map_error = |source: rusqlite::Error| DbError::MigrationFailed {
        version: migration.version,
        source,
    };

    let transaction = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(map_error)?;
    transaction
        .execute_batch(migration.sql)
        .map_err(map_error)?;
    transaction
        .execute(
            "INSERT INTO schema_migrations (version, applied_at, checksum) VALUES (?1, ?2, ?3)",
            rusqlite::params![
                i64::from(migration.version),
                crate::util::now_unix_ms(),
                checksum(migration.sql)
            ],
        )
        .map_err(map_error)?;
    transaction
        .pragma_update(None, "user_version", i64::from(migration.version))
        .map_err(map_error)?;
    transaction.commit().map_err(map_error)?;
    Ok(())
}

fn backup_error(message: impl Into<String>) -> DbError {
    DbError::BackupFailed {
        message: message.into(),
        cleanup_failures: Vec::new(),
    }
}

fn create_backup(
    conn: &Connection,
    backups_dir: &Path,
    from_version: u32,
) -> Result<PathBuf, DbError> {
    fs::create_dir_all(backups_dir)
        .map_err(|error| backup_error(format!("cannot create backup directory: {error}")))?;
    let (final_path, temp_path) = unique_backup_paths(backups_dir, from_version)?;

    let result = (|| -> Result<PathBuf, DbError> {
        let metadata = fs::symlink_metadata(&temp_path).map_err(|error| {
            backup_error(format!("cannot inspect reserved backup temp file: {error}"))
        })?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err(backup_error(
                "reserved backup temp path is not a regular owned file",
            ));
        }

        let mut destination = Connection::open(&temp_path)
            .map_err(|error| backup_error(format!("cannot open exclusive backup file: {error}")))?;
        {
            let backup = Backup::new(conn, &mut destination)
                .map_err(|error| backup_error(format!("cannot start backup: {error}")))?;
            backup
                .run_to_completion(64, Duration::from_millis(0), None)
                .map_err(|error| backup_error(format!("backup copy failed: {error}")))?;
        }

        let copied_version = user_version(&destination)
            .map_err(|error| backup_error(format!("cannot verify backup version: {error}")))?;
        if copied_version != from_version {
            return Err(backup_error(format!(
                "backup schema version mismatch: expected {from_version}, got {copied_version}"
            )));
        }
        integrity_check(&destination)
            .map_err(|error| backup_error(format!("backup integrity check failed: {error}")))?;
        destination
            .close()
            .map_err(|(_, error)| backup_error(format!("cannot close backup file: {error}")))?;

        publish_backup(&temp_path, &final_path)?;
        Ok(final_path.clone())
    })();

    match result {
        Ok(path) => Ok(path),
        Err(mut error) => {
            if let Some(cleanup_message) = cleanup_owned_backup_temp(&temp_path) {
                match &mut error {
                    DbError::BackupFailed {
                        cleanup_failures, ..
                    } => cleanup_failures.push(cleanup_message),
                    _ => {
                        error = DbError::BackupFailed {
                            message: error.to_string(),
                            cleanup_failures: vec![cleanup_message],
                        };
                    }
                }
            }
            Err(error)
        }
    }
}

fn cleanup_owned_backup_temp(temp_path: &Path) -> Option<String> {
    match fs::remove_file(temp_path) {
        Ok(()) => None,
        Err(cleanup) if cleanup.kind() == io::ErrorKind::NotFound => None,
        Err(cleanup) => Some(format!("cannot remove owned backup temp file: {cleanup}")),
    }
}

fn publish_backup(temp_path: &Path, final_path: &Path) -> Result<(), DbError> {
    match fs::symlink_metadata(final_path) {
        Ok(_) => {
            return Err(backup_error(
                "backup destination already exists; refusing to overwrite",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(backup_error(format!(
                "cannot inspect backup destination: {error}"
            )));
        }
    }
    fs::rename(temp_path, final_path)
        .map_err(|error| backup_error(format!("cannot finalize backup file: {error}")))
}

fn unique_backup_paths(dir: &Path, from_version: u32) -> Result<(PathBuf, PathBuf), DbError> {
    unique_backup_paths_for_stamp(dir, from_version, crate::util::now_unix_ms())
}

fn unique_backup_paths_for_stamp(
    dir: &Path,
    from_version: u32,
    stamp: i64,
) -> Result<(PathBuf, PathBuf), DbError> {
    for attempt in 0..1000u32 {
        let suffix = if attempt == 0 {
            format!("v{from_version}-{stamp}")
        } else {
            format!("v{from_version}-{stamp}-{attempt}")
        };
        let final_path = dir.join(format!("easygit.db.bak-{suffix}"));
        let temp_path = dir.join(format!("easygit.db.bak-{suffix}.tmp"));
        match fs::symlink_metadata(&final_path) {
            Ok(_) => continue,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(backup_error(format!(
                    "cannot inspect backup destination: {error}"
                )));
            }
        }
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(file) => {
                drop(file);
                return Ok((final_path, temp_path));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(backup_error(format!(
                    "cannot create exclusive backup temp file: {error}"
                )));
            }
        }
    }
    Err(backup_error("cannot allocate a unique backup file name"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_backup_temp_reservation_avoids_existing_paths() {
        let root = tempfile::tempdir().expect("tempdir");
        let dir = root.path();
        let existing = dir.join("easygit.db.bak-v1-100.tmp");
        fs::write(&existing, b"foreign").expect("write existing");
        let (final_path, temp_path) =
            unique_backup_paths_for_stamp(dir, 1, 100).expect("reserve after collision");
        assert_ne!(temp_path, existing);
        assert_eq!(final_path, dir.join("easygit.db.bak-v1-100-1"));
        assert!(temp_path.is_file());
        assert_eq!(temp_path, dir.join("easygit.db.bak-v1-100-1.tmp"));
        assert_eq!(fs::read(&existing).expect("foreign preserved"), b"foreign");
    }

    #[test]
    fn existing_final_backup_is_never_overwritten() {
        let root = tempfile::tempdir().expect("tempdir");
        let existing_final = root.path().join("easygit.db.bak-v1-200");
        fs::write(&existing_final, b"existing-backup").expect("write existing final");
        let (final_path, temp_path) = unique_backup_paths_for_stamp(root.path(), 1, 200)
            .expect("reserve after final collision");
        assert_eq!(final_path, root.path().join("easygit.db.bak-v1-200-1"));
        assert_eq!(temp_path, root.path().join("easygit.db.bak-v1-200-1.tmp"));
        assert_eq!(
            fs::read(&existing_final).expect("existing final preserved"),
            b"existing-backup"
        );
    }

    #[test]
    fn publish_refuses_to_overwrite_existing_final_and_preserves_both_files() {
        let root = tempfile::tempdir().expect("tempdir");
        let temp = root.path().join("temp.tmp");
        let final_path = root.path().join("final.bak");
        fs::write(&temp, b"new backup").expect("write temp");
        fs::write(&final_path, b"old backup").expect("write final");
        let error = publish_backup(&temp, &final_path).expect_err("must refuse overwrite");
        match error {
            DbError::BackupFailed { message, .. } => {
                assert!(message.contains("already exists"));
            }
            other => panic!("unexpected error: {other:?}"),
        }
        assert_eq!(fs::read(&temp).expect("temp preserved"), b"new backup");
        assert_eq!(
            fs::read(&final_path).expect("final preserved"),
            b"old backup"
        );
    }

    #[test]
    fn cleanup_failure_for_non_owned_path_is_reported() {
        let root = tempfile::tempdir().expect("tempdir");
        // A directory cannot be removed by fs::remove_file. This exercises the
        // exact cleanup error path without simulating a process crash.
        let message = cleanup_owned_backup_temp(root.path()).expect("cleanup error expected");
        assert!(message.contains("cannot remove owned backup temp file"));
        let missing = root.path().join("missing.tmp");
        assert!(cleanup_owned_backup_temp(&missing).is_none());
    }
}
