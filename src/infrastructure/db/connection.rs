//! SQLite 连接建立与 PRAGMA 配置。
//!
//! 连接只在这里创建，确保每个连接都带上相同的 WAL / busy_timeout 设置。

use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::Connection;

use crate::domain::error::RepositoryError;

/// 打开磁盘数据库，父目录不存在时自动创建。
pub fn open_file(path: &Path) -> Result<Connection, RepositoryError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            RepositoryError::Unavailable(format!("create dir {}: {error}", parent.display()))
        })?;
    }

    let connection = open_connection(path).map_err(|error| {
        RepositoryError::Unavailable(format!("open {}: {error}", path.display()))
    })?;
    configure(&connection)?;
    Ok(connection)
}

fn open_connection(path: &Path) -> rusqlite::Result<Connection> {
    match Connection::open(path) {
        Ok(connection) => Ok(connection),
        Err(error) if path.is_file() && is_access_error(&error) => {
            tracing::warn!(
                database = %path.display(),
                sqlite_error = %error,
                "database open was denied; removing SQLite sidecars and retrying once"
            );
            remove_sidecar(path, "-wal");
            remove_sidecar(path, "-shm");
            Connection::open(path).map_err(|retry_error| {
                tracing::warn!(
                    database = %path.display(),
                    first_error = %error,
                    retry_error = %retry_error,
                    "database open retry failed"
                );
                retry_error
            })
        }
        Err(error) => Err(error),
    }
}

fn is_access_error(error: &rusqlite::Error) -> bool {
    match error {
        rusqlite::Error::SqliteFailure(failure, _) => {
            matches!(
                failure.code,
                rusqlite::ErrorCode::PermissionDenied
                    | rusqlite::ErrorCode::ReadOnly
                    | rusqlite::ErrorCode::CannotOpen
            ) || failure.extended_code == rusqlite::ffi::SQLITE_IOERR_ACCESS
        }
        _ => false,
    }
}

fn remove_sidecar(database_path: &Path, suffix: &str) {
    let mut sidecar = OsString::from(database_path.as_os_str());
    sidecar.push(suffix);
    let sidecar_path = PathBuf::from(sidecar);

    match fs::remove_file(&sidecar_path) {
        Ok(()) => tracing::info!(path = %sidecar_path.display(), "removed SQLite sidecar"),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => tracing::warn!(
            path = %sidecar_path.display(),
            error = %error,
            "could not remove SQLite sidecar before retry"
        ),
    }
}

/// 打开内存数据库，仅用于测试与演练。
pub fn open_memory() -> Result<Connection, RepositoryError> {
    let connection = Connection::open_in_memory().map_err(map_sqlite_error)?;
    configure(&connection)?;
    Ok(connection)
}

fn configure(connection: &Connection) -> Result<(), RepositoryError> {
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(map_sqlite_error)?;
    connection
        .pragma_update(None, "synchronous", "NORMAL")
        .map_err(map_sqlite_error)?;
    connection
        .pragma_update(None, "foreign_keys", "ON")
        .map_err(map_sqlite_error)?;

    // 内存库不支持 WAL，会回退为 memory；失败不影响可用性，故忽略结果。
    if let Err(error) = connection.pragma_update(None, "journal_mode", "WAL") {
        tracing::debug!("journal_mode WAL unavailable: {error}");
    }
    Ok(())
}

pub(crate) fn map_sqlite_error(error: rusqlite::Error) -> RepositoryError {
    use rusqlite::Error as SqliteError;

    match error {
        SqliteError::SqliteFailure(failure, message) => {
            let detail = message.unwrap_or_else(|| failure.to_string());
            match failure.code {
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked => {
                    RepositoryError::Locked
                }
                rusqlite::ErrorCode::CannotOpen | rusqlite::ErrorCode::SystemIoFailure => {
                    RepositoryError::Unavailable(detail)
                }
                _ => RepositoryError::Query(detail),
            }
        }
        other => RepositoryError::Query(other.to_string()),
    }
}
