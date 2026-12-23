use rusqlite::Connection;

use super::error::DbError;

/// Converts a rusqlite error into a domain error, preserving corruption signals.
pub fn map_sqlite(error: rusqlite::Error) -> DbError {
    if let rusqlite::Error::SqliteFailure(inner, _) = &error {
        if matches!(
            inner.code,
            rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase
        ) {
            return DbError::Corrupt(error.to_string());
        }
    }
    DbError::Sqlite(error)
}

/// Runs `PRAGMA quick_check` and requires a single `ok` row.
pub fn quick_check(conn: &Connection) -> Result<(), DbError> {
    let mut statement = conn.prepare("PRAGMA quick_check")?;
    let messages = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if messages.len() == 1 && messages[0] == "ok" {
        Ok(())
    } else {
        Err(DbError::Corrupt(messages.join("; ")))
    }
}

/// Runs `PRAGMA integrity_check` and requires a single `ok` row.
pub fn integrity_check(conn: &Connection) -> Result<(), DbError> {
    let mut statement = conn.prepare("PRAGMA integrity_check").map_err(map_sqlite)?;
    let messages = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(map_sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(map_sqlite)?;

    if messages.len() == 1 && messages[0] == "ok" {
        Ok(())
    } else {
        Err(DbError::Corrupt(messages.join("; ")))
    }
}

/// Runs `PRAGMA foreign_key_check` and fails when any violation is reported.
pub fn foreign_key_check(conn: &Connection) -> Result<(), DbError> {
    let mut statement = conn
        .prepare("PRAGMA foreign_key_check")
        .map_err(map_sqlite)?;
    let mut rows = statement.query([]).map_err(map_sqlite)?;
    if rows.next().map_err(map_sqlite)?.is_some() {
        return Err(DbError::Corrupt(
            "foreign key check reported violations".to_owned(),
        ));
    }
    Ok(())
}
