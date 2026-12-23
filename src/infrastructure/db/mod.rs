//! 数据库装配入口。
//!
//! 外部只从这里拿到仓储实例：连接创建、PRAGMA、迁移、仓储包装都在内部完成，
//! 调用方看不到 `rusqlite`。

pub mod connection;
pub mod migrations;
mod playlist_repo;
pub mod track_repo;

use std::path::Path;

use crate::base::config::Config;
use crate::domain::error::RepositoryError;
use crate::infrastructure::db::track_repo::SqliteTrackRepository;

pub const DATABASE_FILE: &str = "library.db";

/// 在指定路径打开数据库并补齐迁移。
pub fn open_at(path: &Path) -> Result<SqliteTrackRepository, RepositoryError> {
    let mut connection = connection::open_file(path)?;
    let version = migrations::apply(&mut connection)?;
    tracing::debug!(
        path = %path.display(),
        schema = version,
        "library database ready"
    );
    Ok(SqliteTrackRepository::new(connection))
}

/// 在 `%LOCALAPPDATA%\sonvel\library.db` 打开数据库。
pub fn open_default() -> Result<SqliteTrackRepository, RepositoryError> {
    let app_dir = Config::resolve_app_dir()
        .map_err(|error| RepositoryError::Unavailable(error.to_string()))?;
    open_at(&app_dir.join(DATABASE_FILE))
}
