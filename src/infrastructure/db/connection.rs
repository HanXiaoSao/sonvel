//! SQLite 连接建立与 PRAGMA 配置。
//!
//! 连接只在这里创建，确保每个连接都带上相同的 WAL / busy_timeout 设置。
//!
//! **数据安全约束（不可违反）**：打开数据库失败时**绝不**删除 `-wal` / `-shm`。
//! 这两个文件里可能还有尚未 checkpoint 的已提交事务，删掉等于把用户数据扔掉；
//! 打开失败的原因通常是临时占用或权限，重试或提示才是正确做法。

use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;

use crate::domain::error::RepositoryError;

/// 打开磁盘数据库，父目录不存在时自动创建。
///
/// 失败时只记录诊断日志并向上抛出错误，**不会**触碰任何数据库辅助文件。
pub fn open_file(path: &Path) -> Result<Connection, RepositoryError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            RepositoryError::Unavailable(format!("create dir {}: {error}", parent.display()))
        })?;
    }

    let connection = Connection::open(path).map_err(|error| {
        // 权限/占用类错误的排查提示放在日志里，但绝不做破坏性处理。
        tracing::error!(
            database = %path.display(),
            sqlite_error = %error,
            access_related = is_access_error(&error),
            "failed to open database; SQLite sidecar files (-wal / -shm) are left untouched"
        );
        RepositoryError::Unavailable(format!("open {}: {error}", path.display()))
    })?;
    configure(&connection)?;
    // SQLite 允许以只读方式打开一个可读的数据库，直到第一次写入才报
    // "attempt to write a readonly database"。启动时先探测一次，把问题
    // 提前暴露在日志里；探测失败不阻断启动（启动失败更糟），写入路径的
    // 错误会照常上报，只是文案会更明确（见 map_sqlite_error）。
    if let Err(error) = probe_writable(&connection) {
        tracing::warn!(
            database = %path.display(),
            %error,
            "database write probe failed; library updates may fail until resolved"
        );
    }
    Ok(connection)
}

/// 一次 `BEGIN IMMEDIATE` + `ROLLBACK`：取得写锁但不写任何数据。
fn probe_writable(connection: &Connection) -> Result<(), rusqlite::Error> {
    connection.execute_batch("BEGIN IMMEDIATE; ROLLBACK;")
}

/// 仅用于把「权限 / 被占用」类错误标注到日志里，便于排查。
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
                // 只读 / 权限不足属于「介质不可用」，不是 SQL 语句错误。
                // 归入 Query 会显示成 "storage query failed: attempt to write
                // a readonly database"，用户看不出是权限问题。
                rusqlite::ErrorCode::CannotOpen
                | rusqlite::ErrorCode::SystemIoFailure
                | rusqlite::ErrorCode::ReadOnly
                | rusqlite::ErrorCode::PermissionDenied => RepositoryError::Unavailable(detail),
                _ => RepositoryError::Query(detail),
            }
        }
        other => RepositoryError::Query(other.to_string()),
    }
}
