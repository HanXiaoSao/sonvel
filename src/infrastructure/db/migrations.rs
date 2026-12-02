//! 版本化迁移。
//!
//! 规则：
//! - 迁移**只追加**，已发布的 SQL 永远不改；
//! - 每个迁移在自己的事务里执行，并把版本号写进 `PRAGMA user_version`；
//! - 启动时自动补齐到最新版本，无需手工干预。

use rusqlite::Connection;

use crate::domain::error::RepositoryError;
use crate::infrastructure::db::connection::map_sqlite_error;

pub struct Migration {
    pub version: i64,
    pub sql: &'static str,
}

/// 当前 schema 版本，与 `MIGRATIONS` 最后一项一致。
pub const LATEST_VERSION: i64 = 2;

const V1_INITIAL_SCHEMA: &str = r#"
CREATE TABLE tracks (
    id              INTEGER PRIMARY KEY,
    path            TEXT    NOT NULL UNIQUE,
    title           TEXT    NOT NULL,
    artist          TEXT,
    album           TEXT,
    album_artist    TEXT,
    genre           TEXT,
    year            INTEGER,
    track_no        INTEGER,
    disc_no         INTEGER,
    duration_ms     INTEGER NOT NULL DEFAULT 0,
    bitrate_kbps    INTEGER,
    sample_rate_hz  INTEGER,
    channels        INTEGER,
    file_size       INTEGER NOT NULL DEFAULT 0,
    format          TEXT    NOT NULL,
    modified_at     INTEGER NOT NULL,
    added_at        INTEGER NOT NULL,
    last_played_at  INTEGER,
    play_count      INTEGER NOT NULL DEFAULT 0,
    favorite        INTEGER NOT NULL DEFAULT 0,
    rating          INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX idx_tracks_artist   ON tracks (artist);
CREATE INDEX idx_tracks_album    ON tracks (album);
CREATE INDEX idx_tracks_added_at ON tracks (added_at DESC);
CREATE INDEX idx_tracks_favorite ON tracks (favorite) WHERE favorite = 1;
"#;

const V2_FTS5_INDEX: &str = r#"
CREATE VIRTUAL TABLE IF NOT EXISTS tracks_fts USING fts5 (
    title,
    artist,
    album
);

INSERT INTO tracks_fts (rowid, title, artist, album)
SELECT id, title, COALESCE(artist, ''), COALESCE(album, '')
FROM tracks;
"#;

pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: V1_INITIAL_SCHEMA,
    },
    Migration {
        version: 2,
        sql: V2_FTS5_INDEX,
    },
];

/// 补齐所有未执行的迁移，返回迁移后的版本号。
pub fn apply(connection: &mut Connection) -> Result<i64, RepositoryError> {
    let current = schema_version(connection)?;
    if current > LATEST_VERSION {
        return Err(RepositoryError::Unavailable(format!(
            "database schema v{current} is newer than supported v{LATEST_VERSION}"
        )));
    }

    for migration in MIGRATIONS.iter().filter(|it| it.version > current) {
        let transaction = connection.transaction().map_err(map_sqlite_error)?;
        transaction
            .execute_batch(migration.sql)
            .map_err(map_sqlite_error)?;
        transaction
            .pragma_update(None, "user_version", migration.version)
            .map_err(map_sqlite_error)?;
        transaction.commit().map_err(map_sqlite_error)?;
        tracing::debug!(version = migration.version, "database migration applied");
    }

    schema_version(connection)
}

pub fn schema_version(connection: &Connection) -> Result<i64, RepositoryError> {
    connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(map_sqlite_error)
}
