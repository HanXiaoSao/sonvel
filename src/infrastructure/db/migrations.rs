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
pub const LATEST_VERSION: i64 = 6;

const V1_INITIAL_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS tracks (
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

CREATE INDEX IF NOT EXISTS idx_tracks_artist   ON tracks (artist);
CREATE INDEX IF NOT EXISTS idx_tracks_album    ON tracks (album);
CREATE INDEX IF NOT EXISTS idx_tracks_added_at ON tracks (added_at DESC);
CREATE INDEX IF NOT EXISTS idx_tracks_favorite ON tracks (favorite) WHERE favorite = 1;
"#;

const V2_FTS5_INDEX: &str = r#"
CREATE VIRTUAL TABLE IF NOT EXISTS tracks_fts USING fts5 (
    title,
    artist,
    album
);

INSERT INTO tracks_fts (rowid, title, artist, album)
SELECT id, title, COALESCE(artist, ''), COALESCE(album, '')
FROM tracks
WHERE NOT EXISTS (SELECT 1 FROM tracks_fts WHERE tracks_fts.rowid = tracks.id);
"#;

/// v6：歌单存储（对齐原型 `songPlaylists`：名称 + 主题色 + 有序曲目成员关系）。
///
/// - `playlists`：歌单本体；`created_at` 决定侧栏顺序；名称忽略大小写的唯一索引兜底；
/// - `playlist_tracks`：成员关系用 `position` 记录加入顺序，主键保证同一曲目不重复；
/// - 外键级联：删除歌单删关系，曲目被扫描清理时也自动移除成员关系，
///   曲目本身不会因歌单操作被删（`connection.rs` 已开启 `foreign_keys=ON`）。
const V6_PLAYLIST_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS playlists (
    id         INTEGER PRIMARY KEY,
    name       TEXT    NOT NULL,
    tone       TEXT    NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_playlists_name_nocase
    ON playlists (name COLLATE NOCASE);

CREATE TABLE IF NOT EXISTS playlist_tracks (
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    track_id    INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, track_id)
);

CREATE INDEX IF NOT EXISTS idx_playlist_tracks_order
    ON playlist_tracks (playlist_id, position);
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
    // 旧库升级后这三列默认空串；扫描器每次扫描都会重读标签并写入拼音，
    // 因此用户重新扫描一次音乐目录即可完成回填，无需单独的迁移脚本。
    //
    // v3 的 SQL **不在这里**：SQLite 的 `ALTER TABLE ADD COLUMN` 不支持
    // `IF NOT EXISTS`，必须先在事务内查 `PRAGMA table_info` 再逐列补齐，
    // 由 `apply_v3_pinyin_columns` 执行。这条 `sql` 留空，改它不会有任何效果。
    Migration {
        version: 3,
        sql: "",
    },
    // v4 加断点续播进度列。与 v3 同理：SQLite 不支持 ADD COLUMN IF NOT EXISTS，
    // 由 `apply_v4_position_column` 在事务内检查后追加。
    Migration {
        version: 4,
        sql: "",
    },
    // v5 加音质位深列（B1）。沿用同样的「先查 PRAGMA 再 ALTER」模式。
    Migration {
        version: 5,
        sql: "",
    },
    // v6 歌单存储（按原型 songPlaylists：name + tone + 有序曲目成员关系）。
    Migration {
        version: 6,
        sql: V6_PLAYLIST_SCHEMA,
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
        if migration.version == 3 {
            // SQLite 的 ALTER TABLE ADD COLUMN 不支持 IF NOT EXISTS；
            // 对 user_version=0 但已有 tracks 表的旧库逐列检查，绝不删表。
            apply_v3_pinyin_columns(&transaction).map_err(map_sqlite_error)?;
        } else if migration.version == 4 {
            apply_v4_position_column(&transaction).map_err(map_sqlite_error)?;
        } else if migration.version == 5 {
            apply_v5_bit_depth_column(&transaction).map_err(map_sqlite_error)?;
        } else {
            transaction
                .execute_batch(migration.sql)
                .map_err(map_sqlite_error)?;
        }
        transaction
            .pragma_update(None, "user_version", migration.version)
            .map_err(map_sqlite_error)?;
        transaction.commit().map_err(map_sqlite_error)?;
        tracing::debug!(version = migration.version, "database migration applied");
    }

    schema_version(connection)
}

fn apply_v3_pinyin_columns(transaction: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    let mut statement = transaction.prepare("PRAGMA table_info(tracks)")?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(statement);

    for column in ["title_pinyin", "artist_pinyin", "album_pinyin"] {
        if !columns.iter().any(|existing| existing == column) {
            transaction.execute(
                &format!("ALTER TABLE tracks ADD COLUMN {column} TEXT NOT NULL DEFAULT ''"),
                [],
            )?;
        }
    }

    transaction.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_tracks_title_pinyin  ON tracks (title_pinyin);
         CREATE INDEX IF NOT EXISTS idx_tracks_artist_pinyin ON tracks (artist_pinyin);
         CREATE INDEX IF NOT EXISTS idx_tracks_album_pinyin  ON tracks (album_pinyin);",
    )
}

/// v4：追加断点续播进度列。
///
/// 用 `PRAGMA table_info` 检查而非 `ADD COLUMN IF NOT EXISTS`（SQLite 不支持）。
/// 默认 0 表示从未记录进度；只在事务内 ALTER，绝不删表或改已有数据。
fn apply_v4_position_column(transaction: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    let mut statement = transaction.prepare("PRAGMA table_info(tracks)")?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(statement);

    if !columns
        .iter()
        .any(|existing| existing == "last_position_ms")
    {
        transaction.execute(
            "ALTER TABLE tracks ADD COLUMN last_position_ms INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    Ok(())
}

/// v5：追加音质位深列（B1）。
///
/// 可空：有损格式（MP3 / AAC / Ogg）本身没有位深概念，`NULL` 表示「不适用或
/// 未知」，与「0 bit」区分开。旧库升级后该列为空，重新扫描即回填。
fn apply_v5_bit_depth_column(transaction: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    let mut statement = transaction.prepare("PRAGMA table_info(tracks)")?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(statement);

    if !columns.iter().any(|existing| existing == "bit_depth") {
        transaction.execute("ALTER TABLE tracks ADD COLUMN bit_depth INTEGER", [])?;
    }
    Ok(())
}

pub fn schema_version(connection: &Connection) -> Result<i64, RepositoryError> {
    connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(map_sqlite_error)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::infrastructure::db::connection;

    fn columns(connection: &Connection, table: &str) -> Vec<String> {
        let mut statement = connection
            .prepare(&format!("PRAGMA table_info({table})"))
            .unwrap();
        statement
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    }

    #[test]
    fn fresh_database_reaches_latest_version_with_all_columns() {
        let mut conn = connection::open_memory().unwrap();
        assert_eq!(schema_version(&conn).unwrap(), 0);

        assert_eq!(apply(&mut conn).unwrap(), LATEST_VERSION);
        assert_eq!(schema_version(&conn).unwrap(), LATEST_VERSION);

        let columns = columns(&conn, "tracks");
        for expected in [
            "title_pinyin",
            "artist_pinyin",
            "album_pinyin",
            "last_position_ms",
            "bit_depth",
        ] {
            assert!(
                columns.iter().any(|column| column == expected),
                "missing column {expected}"
            );
        }
    }

    #[test]
    fn upgrading_v1_database_preserves_existing_rows() {
        let mut conn = connection::open_memory().unwrap();
        // 模拟已发布过的 v1 旧库：只跑初始 schema，并写入一条曲目。
        conn.execute_batch(V1_INITIAL_SCHEMA).unwrap();
        conn.execute(
            "INSERT INTO tracks (
                 path, title, artist, album, duration_ms, file_size, format, modified_at, added_at
             ) VALUES ('C:/music/old.mp3', 'Old', 'Artist', 'Album', 1000, 10, 'mp3', 1, 1)",
            [],
        )
        .unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();

        assert_eq!(apply(&mut conn).unwrap(), LATEST_VERSION);

        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1, "migration must not drop existing library data");

        let columns = columns(&conn, "tracks");
        assert!(columns.iter().any(|column| column == "title_pinyin"));
    }

    #[test]
    fn newer_schema_than_supported_is_rejected() {
        let mut conn = connection::open_memory().unwrap();
        conn.pragma_update(None, "user_version", LATEST_VERSION + 1)
            .unwrap();

        assert!(apply(&mut conn).is_err());
    }
}
