//! SQLite 曲目仓储实现。
//!
//! 这是唯一知道 SQL 的地方：领域层的 `TrackQuery` 在这里被翻译成语句，
//! 领域层永远不会看到 `SELECT`。连接用 `Mutex` 串行化，满足 `Send + Sync`，
//! 保证仓储可以被后台线程安全共享。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params, params_from_iter};

use crate::base::id::TrackId;
use crate::base::time::Timestamp;
use crate::domain::audio_format::{AudioFormat, QualityTier};
use crate::domain::error::RepositoryError;
use crate::domain::ports::{IndexedFile, TrackRepository, UpsertOutcome};
use crate::domain::track::{
    AlbumEntry, ArtistEntry, FolderEntry, GenreEntry, LibraryStats, Track, TrackFilter,
    TrackMetadata, TrackQuery, TrackSort, TrackSummary, UNKNOWN_ALBUM, UNKNOWN_ARTIST,
};
use crate::infrastructure::db::connection::map_sqlite_error;

/// 列表读模型用到的列。
///
/// 最后四列（format / bit_depth / sample_rate_hz / bitrate_kbps）只为算出音质
/// 等级：哨兵列在 `map_summary_row` 里调用与播放条同一个
/// `QualityTier::from_properties`，**判定逻辑只有一份**。
const SUMMARY_COLUMNS: &str = "id, title, artist, album, duration_ms, favorite, format, bit_depth, sample_rate_hz, bitrate_kbps";

const UPSERT_SQL: &str = "
INSERT INTO tracks (
    path, title, artist, album, album_artist, genre, year, track_no, disc_no,
    duration_ms, bitrate_kbps, sample_rate_hz, bit_depth, channels, file_size, format,
    modified_at, added_at, title_pinyin, artist_pinyin, album_pinyin
) VALUES (
    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
    ?18, ?19, ?20, ?21
)
ON CONFLICT(path) DO UPDATE SET
    title           = excluded.title,
    artist          = excluded.artist,
    album           = excluded.album,
    album_artist    = excluded.album_artist,
    genre           = excluded.genre,
    year            = excluded.year,
    track_no        = excluded.track_no,
    disc_no         = excluded.disc_no,
    duration_ms     = excluded.duration_ms,
    bitrate_kbps    = excluded.bitrate_kbps,
    sample_rate_hz  = excluded.sample_rate_hz,
    bit_depth       = excluded.bit_depth,
    channels        = excluded.channels,
    file_size       = excluded.file_size,
    format          = excluded.format,
    modified_at     = excluded.modified_at,
    title_pinyin    = excluded.title_pinyin,
    artist_pinyin   = excluded.artist_pinyin,
    album_pinyin    = excluded.album_pinyin
";

const FIND_SQL: &str = "
SELECT id, path, title, artist, album, album_artist, genre, year, track_no, disc_no,
       duration_ms, bitrate_kbps, sample_rate_hz, channels, file_size, format,
       modified_at, added_at, last_played_at, play_count, favorite, rating,
       title_pinyin, artist_pinyin, album_pinyin, last_position_ms, bit_depth
FROM tracks
WHERE id = ?1
";

const FIND_BY_PATH_SQL: &str = "
SELECT id, path, title, artist, album, album_artist, genre, year, track_no, disc_no,
       duration_ms, bitrate_kbps, sample_rate_hz, channels, file_size, format,
       modified_at, added_at, last_played_at, play_count, favorite, rating,
       title_pinyin, artist_pinyin, album_pinyin, last_position_ms, bit_depth
FROM tracks
WHERE path = ?1
";

const TRACKS_PAGE_SQL: &str = "
SELECT id, title, artist, album, duration_ms, favorite, format, bit_depth, sample_rate_hz, bitrate_kbps
FROM tracks
ORDER BY title COLLATE NOCASE ASC, id ASC
LIMIT ?1 OFFSET ?2
";

/// 分页搜索的 SELECT 前缀；WHERE 条件由 `build_track_search_sql` 按关键词数量动态生成。
///
/// 性能兜底：本地曲库在数万首级别用 `LIKE` 全表扫描仍可接受；若未来突破 5 万首
/// 并出现卡顿，应升级为 SQLite trigram 分词器或增加按拼音首字母的索引列，而不是
/// 继续扩大 `LIKE` 条件数量。
const TRACKS_PAGE_SEARCH_SELECT: &str = "SELECT id, title, artist, album, duration_ms, favorite, \
     format, bit_depth, sample_rate_hz, bitrate_kbps FROM tracks WHERE 1=1";

const PATHS_UNDER_ROOT_SQL: &str = "
SELECT id, path
FROM tracks
WHERE substr(path, 1, length(?1)) = ?1
";

/// 取快照用：整行读出来，供增量扫描判断「是否未变化」并直接复用元数据。
///
/// 末尾两列（`last_position_ms` / `bit_depth`）是 v4 / v5 追加的，
/// 必须和 `FIND_SQL` 保持一致——`map_track_row` 按列名读 `bit_depth`，
/// 少一列就会报 "Invalid column name"。
const FIND_UNDER_ROOT_SQL: &str = "
SELECT id, path, title, artist, album, album_artist, genre, year, track_no, disc_no,
       duration_ms, bitrate_kbps, sample_rate_hz, channels, file_size, format,
       modified_at, added_at, last_played_at, play_count, favorite, rating,
       title_pinyin, artist_pinyin, album_pinyin, last_position_ms, bit_depth
FROM tracks
WHERE substr(path, 1, length(?1)) = ?1
";

#[derive(Clone, Copy)]
enum FtsOp {
    Upsert,
    Delete,
}

pub struct SqliteTrackRepository {
    connection: Mutex<Connection>,
}

/// 路径规范化：只做「保证同一文件只有一种写法」的最小处理，不改变大小写。
///
/// - 去掉 Windows 的 `\\?\` verbatim 前缀：`canonicalize` 会带前缀，
///   而遍历目录得到的路径不带，两种写法会让同一个文件被入库两次；
/// - 统一分隔符为 `\`；
/// - 去掉末尾多余的分隔符（保留 `C://` 这类根路径）。
///
/// 有意不做大小写折叠：Windows 上 `Foo` 与 `foo` 可能是不同路径，
/// 强行小写会把不同目录误判成同一个。
pub(crate) fn normalize_path(path: &Path) -> String {
    let text = path.to_string_lossy();

    #[cfg(windows)]
    {
        let stripped = text.strip_prefix(r"\\?\").unwrap_or(text.as_ref());
        let unified = stripped.replace('/', "\\");
        if unified.len() > 3 && unified.ends_with('\\') {
            return unified[..unified.len() - 1].to_string();
        }
        unified
    }
    #[cfg(not(windows))]
    {
        text.into_owned()
    }
}

/// 判断规范化后的路径是否位于某个根目录之下（按分隔符边界，避免 `Music2` 命中 `Music`）。
fn is_under(normalized_path: &str, normalized_root: &str) -> bool {
    normalized_path == normalized_root
        || normalized_path.starts_with(&format!("{normalized_root}{}", std::path::MAIN_SEPARATOR))
}

impl SqliteTrackRepository {
    pub fn new(connection: Connection) -> Self {
        Self {
            connection: Mutex::new(connection),
        }
    }

    fn sync_fts(&self, tx: &Transaction<'_>, track: &Track, op: FtsOp) -> rusqlite::Result<()> {
        tx.execute("DELETE FROM tracks_fts WHERE rowid = ?1", [track.id.raw()])?;

        if matches!(op, FtsOp::Upsert) {
            tx.execute(
                "INSERT INTO tracks_fts (rowid, title, artist, album)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    track.id.raw(),
                    track.metadata.title,
                    track.metadata.artist.as_deref().unwrap_or(""),
                    track.metadata.album.as_deref().unwrap_or(""),
                ],
            )?;
        }

        Ok(())
    }

    pub(crate) fn lock(&self) -> Result<MutexGuard<'_, Connection>, RepositoryError> {
        self.connection
            .lock()
            .map_err(|_| RepositoryError::Unavailable("database mutex poisoned".to_owned()))
    }
}

impl TrackRepository for SqliteTrackRepository {
    fn upsert_batch(&self, items: &[TrackMetadata]) -> Result<UpsertOutcome, RepositoryError> {
        if items.is_empty() {
            return Ok(UpsertOutcome::default());
        }

        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(map_sqlite_error)?;
        let before = count_rows(&transaction)?;
        let added_at = Timestamp::now().as_millis();

        {
            let mut statement = transaction.prepare(UPSERT_SQL).map_err(map_sqlite_error)?;
            for item in items {
                let path = normalize_path(&item.path);
                statement
                    .execute(params![
                        path,
                        item.title,
                        item.artist,
                        item.album,
                        item.album_artist,
                        item.genre,
                        item.year,
                        item.track_no,
                        item.disc_no,
                        i64::from(item.duration_ms),
                        item.bitrate_kbps,
                        item.sample_rate_hz,
                        item.bit_depth,
                        item.channels,
                        i64::try_from(item.file_size).unwrap_or(i64::MAX),
                        item.format.extension(),
                        item.modified_at.as_millis(),
                        added_at,
                        item.title_pinyin,
                        item.artist_pinyin,
                        item.album_pinyin,
                    ])
                    .map_err(map_sqlite_error)?;

                let track = transaction
                    .query_row(FIND_BY_PATH_SQL, [path.as_str()], map_track_row)
                    .map_err(map_sqlite_error)?;
                self.sync_fts(&transaction, &track, FtsOp::Upsert)
                    .map_err(map_sqlite_error)?;
            }
        }

        let after = count_rows(&transaction)?;
        transaction.commit().map_err(map_sqlite_error)?;

        let inserted = after.saturating_sub(before) as usize;
        Ok(UpsertOutcome {
            inserted,
            updated: items.len().saturating_sub(inserted),
        })
    }

    fn query(&self, query: &TrackQuery) -> Result<Vec<TrackSummary>, RepositoryError> {
        let connection = self.lock()?;
        let (clause, mut values) = filter_clause(&query.filter);
        let limit_slot = values.len() + 1;
        let offset_slot = limit_slot + 1;
        values.push(Value::Integer(i64::from(query.limit)));
        values.push(Value::Integer(i64::from(query.offset)));

        let sql = format!(
            "SELECT {SUMMARY_COLUMNS} FROM tracks{clause}{} LIMIT ?{limit_slot} OFFSET ?{offset_slot}",
            order_clause(query.sort)
        );

        let mut statement = connection.prepare(&sql).map_err(map_sqlite_error)?;
        let rows = statement
            .query_map(params_from_iter(values.iter()), map_summary_row)
            .map_err(map_sqlite_error)?;

        let mut summaries = Vec::with_capacity(query.limit as usize);
        for row in rows {
            summaries.push(row.map_err(map_sqlite_error)?);
        }
        Ok(summaries)
    }

    fn query_tracks_page(
        &self,
        offset: usize,
        limit: usize,
        search_query: Option<&str>,
    ) -> Result<Vec<TrackSummary>, RepositoryError> {
        let limit = limit.min(TrackQuery::MAX_LIMIT as usize);
        let limit = i64::try_from(limit)
            .map_err(|_| RepositoryError::Query("page limit exceeds SQLite range".to_owned()))?;
        let offset = i64::try_from(offset)
            .map_err(|_| RepositoryError::Query("page offset exceeds SQLite range".to_owned()))?;

        let search_patterns: Vec<String> = search_query
            .unwrap_or_default()
            .split_whitespace()
            .map(|term| format!("%{}%", escape_like(term)))
            .collect();
        let connection = self.lock()?;
        let (sql, values) = if search_patterns.is_empty() {
            (
                TRACKS_PAGE_SQL.to_owned(),
                vec![Value::Integer(limit), Value::Integer(offset)],
            )
        } else {
            build_track_search_sql(&search_patterns, limit, offset)
        };
        let mut statement = connection.prepare(&sql).map_err(map_sqlite_error)?;
        let rows = statement
            .query_map(params_from_iter(values.iter()), map_summary_row)
            .map_err(map_sqlite_error)?;

        let mut summaries = Vec::with_capacity(limit as usize);
        for row in rows {
            summaries.push(row.map_err(map_sqlite_error)?);
        }
        Ok(summaries)
    }

    fn indexed_files_under(
        &self,
        root: &Path,
    ) -> Result<HashMap<String, IndexedFile>, RepositoryError> {
        let root_text = normalize_path(root);
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(FIND_UNDER_ROOT_SQL)
            .map_err(map_sqlite_error)?;
        let rows = statement
            .query_map([root_text.as_str()], map_track_row)
            .map_err(map_sqlite_error)?;

        let mut snapshot = HashMap::new();
        for row in rows {
            let track = row.map_err(map_sqlite_error)?;
            let key = normalize_path(&track.metadata.path);
            snapshot.insert(
                key,
                IndexedFile {
                    modified_at: track.metadata.modified_at,
                    file_size: track.metadata.file_size,
                    metadata: track.metadata,
                },
            );
        }
        Ok(snapshot)
    }

    fn remove_missing_under(
        &self,
        root: &Path,
        seen_paths: &HashSet<PathBuf>,
    ) -> Result<usize, RepositoryError> {
        let root_text = normalize_path(root);
        // 扫描侧传来的路径可能是 verbatim 形式，统一规范化后再比对，
        // 否则会把已存在的文件误判为「缺失」而删除记录。
        let seen: HashSet<String> = seen_paths.iter().map(|path| normalize_path(path)).collect();
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(map_sqlite_error)?;

        let candidates = {
            let mut statement = transaction
                .prepare(PATHS_UNDER_ROOT_SQL)
                .map_err(map_sqlite_error)?;
            let rows = statement
                .query_map([root_text.as_str()], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                })
                .map_err(map_sqlite_error)?;
            let mut paths = Vec::new();
            for row in rows {
                paths.push(row.map_err(map_sqlite_error)?);
            }
            paths
        };

        let mut removed = 0;
        for (id, stored_path) in candidates {
            let normalized = normalize_path(Path::new(&stored_path));
            if is_under(&normalized, &root_text) && !seen.contains(&normalized) {
                let track = transaction
                    .query_row(FIND_SQL, [id], map_track_row)
                    .map_err(map_sqlite_error)?;
                self.sync_fts(&transaction, &track, FtsOp::Delete)
                    .map_err(map_sqlite_error)?;
                removed += transaction
                    .execute("DELETE FROM tracks WHERE id = ?1", [id])
                    .map_err(map_sqlite_error)?;
            }
        }

        transaction.commit().map_err(map_sqlite_error)?;
        Ok(removed)
    }

    fn count(&self, filter: &TrackFilter) -> Result<u64, RepositoryError> {
        let connection = self.lock()?;
        let (clause, values) = filter_clause(filter);
        let sql = format!("SELECT COUNT(*) FROM tracks{clause}");
        let total: i64 = connection
            .query_row(&sql, params_from_iter(values.iter()), |row| row.get(0))
            .map_err(map_sqlite_error)?;
        Ok(u64::try_from(total).unwrap_or_default())
    }

    fn find(&self, id: TrackId) -> Result<Option<Track>, RepositoryError> {
        let connection = self.lock()?;
        let mut statement = connection.prepare(FIND_SQL).map_err(map_sqlite_error)?;
        let track = statement
            .query_row([id.raw()], map_track_row)
            .optional()
            .map_err(map_sqlite_error)?;
        Ok(track)
    }

    fn set_favorite(&self, id: TrackId, favorite: bool) -> Result<(), RepositoryError> {
        let connection = self.lock()?;
        connection
            .execute(
                "UPDATE tracks SET favorite = ?1 WHERE id = ?2",
                params![i64::from(favorite), id.raw()],
            )
            .map_err(map_sqlite_error)?;
        Ok(())
    }

    fn record_plays(&self, plays: &[(TrackId, u32)], at: Timestamp) -> Result<(), RepositoryError> {
        if plays.is_empty() {
            return Ok(());
        }

        // 单事务 + 单条预编译语句：切歌高峰期几十次计数也只产生一次 fsync。
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(map_sqlite_error)?;
        {
            let mut statement = transaction
                .prepare(
                    "UPDATE tracks \
                     SET play_count = play_count + ?1, last_played_at = ?2 \
                     WHERE id = ?3",
                )
                .map_err(map_sqlite_error)?;
            for (id, count) in plays {
                statement
                    .execute(params![i64::from(*count), at.as_millis(), id.raw()])
                    .map_err(map_sqlite_error)?;
            }
        }
        transaction.commit().map_err(map_sqlite_error)?;
        Ok(())
    }

    fn save_position(&self, id: TrackId, position_ms: u64) -> Result<(), RepositoryError> {
        let connection = self.lock()?;
        // position_ms 转 i64 时钳到上限，避免异常值溢出。
        let stored = i64::try_from(position_ms).unwrap_or(i64::MAX);
        connection
            .execute(
                "UPDATE tracks SET last_position_ms = ?1 WHERE id = ?2",
                params![stored, id.raw()],
            )
            .map_err(map_sqlite_error)?;
        Ok(())
    }

    fn resume_candidate(&self) -> Result<Option<(Track, u64)>, RepositoryError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT * FROM tracks \
                 WHERE last_position_ms > 0 AND last_played_at IS NOT NULL \
                 ORDER BY last_played_at DESC, id DESC LIMIT 1",
            )
            .map_err(map_sqlite_error)?;
        let mut rows = statement.query([]).map_err(map_sqlite_error)?;
        match rows.next().map_err(map_sqlite_error)? {
            Some(row) => {
                let position_ms = row.get::<_, i64>(25).map_err(map_sqlite_error)?;
                let track = map_track_row(row).map_err(map_sqlite_error)?;
                Ok(Some((track, u64::try_from(position_ms).unwrap_or(0))))
            }
            None => Ok(None),
        }
    }

    fn quality_tier(&self, id: TrackId) -> Result<Option<QualityTier>, RepositoryError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT format, bit_depth, sample_rate_hz, bitrate_kbps \
                 FROM tracks WHERE id = ?1",
            )
            .map_err(map_sqlite_error)?;
        let mut rows = statement.query([id.raw()]).map_err(map_sqlite_error)?;
        let Some(row) = rows.next().map_err(map_sqlite_error)? else {
            return Ok(None);
        };

        let format: String = row.get(0).map_err(map_sqlite_error)?;
        // 格式解析失败说明库里存了不认识的扩展名：不给音质标签，而不是瞎猜。
        let Some(format) = AudioFormat::from_extension(&format) else {
            return Ok(None);
        };
        let bit_depth = as_option_u32(row.get(1).map_err(map_sqlite_error)?);
        let sample_rate = as_option_u32(row.get(2).map_err(map_sqlite_error)?);
        let bitrate = as_option_u32(row.get(3).map_err(map_sqlite_error)?);

        Ok(Some(QualityTier::from_properties(
            format,
            bit_depth,
            sample_rate,
            bitrate,
        )))
    }

    fn artists(&self) -> Result<Vec<ArtistEntry>, RepositoryError> {
        let connection = self.lock()?;
        // 按拼音列排序，而不是按原始的 artist 列：SQLite 对中文按 Unicode
        // 码点比较，排出来的顺序和用户的直觉（按读音）完全不同，A-Z 索引条
        // 也会因此变成一堆来回跳的字母。`MIN(artist_pinyin)` 取组内任一拼音
        // （同一歌手的拼音列在同一批扫描里生成，值一致）。
        let mut statement = connection
            .prepare(
                "SELECT artist, COUNT(*), MIN(id) FROM tracks \
                 WHERE artist IS NOT NULL AND artist <> '' \
                 GROUP BY artist \
                 ORDER BY MIN(artist_pinyin) COLLATE NOCASE ASC, artist COLLATE NOCASE ASC",
            )
            .map_err(map_sqlite_error)?;
        let rows = statement
            .query_map([], |row| {
                Ok(ArtistEntry {
                    name: row.get(0)?,
                    track_count: row.get::<_, i64>(1)?.max(0) as u32,
                    // 组内 ID 最小的曲目作为头像来源；SQLite 的 MIN 忽略 NULL，
                    // 组内无曲目时这里拿不到值（理论上不会发生）。
                    cover_track_id: row.get::<_, Option<i64>>(2)?.map(TrackId::from_raw),
                })
            })
            .map_err(map_sqlite_error)?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(map_sqlite_error)
    }

    fn albums(&self) -> Result<Vec<AlbumEntry>, RepositoryError> {
        let connection = self.lock()?;
        // 同 `artists`：按拼音排，否则中文专辑在列表里的顺序与索引条字母对不上。
        //
        // 额外聚合三列供专辑库筛选：
        // - `MAX(added_at)`：最近添加时间
        // - `MIN(bit_depth)`：组内最小位深（有损格式为 NULL，整体判定见下方）
        // - `MAX(last_played_at)`：是否有曲目播过
        let mut statement = connection
            .prepare(
                "SELECT album, COALESCE(MIN(artist), ''), COUNT(*), MIN(id), \
                        COALESCE(MAX(added_at), 0), \
                        SUM(CASE WHEN format IN ('flac','wav','aiff','m4a') THEN 0 ELSE 1 END), \
                        MAX(last_played_at), \
                        MAX(year), \
                        GROUP_CONCAT(DISTINCT UPPER(format)) \
                 FROM tracks \
                 WHERE album IS NOT NULL AND album <> '' \
                 GROUP BY album \
                 ORDER BY MIN(album_pinyin) COLLATE NOCASE ASC, album COLLATE NOCASE ASC",
            )
            .map_err(map_sqlite_error)?;
        let rows = statement
            .query_map([], |row| {
                // 有损格式的曲目数。等于 0 才是整张无损专辑。
                // 注意 m4a 同时涵盖 AAC（有损）与 ALAC（无损），
                // 这里把 m4a 归到「可能无损」一侧，避免把 ALAC 专辑误判成有损。
                let lossy_count = row.get::<_, Option<i64>>(5)?.unwrap_or(0);
                // `GROUP_CONCAT(DISTINCT ...)` 的排序不保证，这里自己排一次。
                let mut formats: Vec<String> = row
                    .get::<_, Option<String>>(8)?
                    .map(|raw| raw.split(',').map(str::to_owned).collect())
                    .unwrap_or_default();
                formats.sort();
                formats.dedup();
                Ok(AlbumEntry {
                    name: row.get(0)?,
                    artist: row.get(1)?,
                    track_count: row.get::<_, i64>(2)?.max(0) as u32,
                    cover_track_id: row.get::<_, Option<i64>>(3)?.map(TrackId::from_raw),
                    added_at_ms: row.get(4)?,
                    lossless: lossy_count == 0,
                    played: row.get::<_, Option<i64>>(6)?.is_some(),
                    year: as_option_u16(row.get(7)?),
                    formats,
                })
            })
            .map_err(map_sqlite_error)?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(map_sqlite_error)
    }

    fn genres(&self) -> Result<Vec<GenreEntry>, RepositoryError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT genre, COUNT(*), \
                        COUNT(DISTINCT CASE WHEN artist IS NOT NULL AND artist <> '' THEN artist END) \
                 FROM tracks \
                 WHERE genre IS NOT NULL AND genre <> '' \
                 GROUP BY genre \
                 ORDER BY COUNT(*) DESC, genre COLLATE NOCASE ASC",
            )
            .map_err(map_sqlite_error)?;
        let rows = statement
            .query_map([], |row| {
                Ok(GenreEntry {
                    name: row.get(0)?,
                    track_count: row.get::<_, i64>(1)?.max(0) as u32,
                    artist_count: row.get::<_, i64>(2)?.max(0) as u32,
                })
            })
            .map_err(map_sqlite_error)?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(map_sqlite_error)
    }

    fn folders(&self) -> Result<Vec<FolderEntry>, RepositoryError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare("SELECT path, file_size FROM tracks")
            .map_err(map_sqlite_error)?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(map_sqlite_error)?;

        let mut grouped: HashMap<String, (u32, u64)> = HashMap::new();
        for row in rows {
            let (path, file_size) = row.map_err(map_sqlite_error)?;
            let parent = Path::new(&path).parent().unwrap_or_else(|| Path::new(""));
            let key = normalize_path(parent);
            let key = if key.is_empty() { ".".to_owned() } else { key };
            let entry = grouped.entry(key).or_insert((0, 0));
            entry.0 = entry.0.saturating_add(1);
            entry.1 = entry
                .1
                .saturating_add(u64::try_from(file_size).unwrap_or(0));
        }

        let mut entries: Vec<FolderEntry> = grouped
            .into_iter()
            .map(|(path, (track_count, total_bytes))| {
                let name = Path::new(&path)
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| path.clone());
                FolderEntry {
                    path,
                    name,
                    track_count,
                    total_bytes,
                }
            })
            .collect();
        entries.sort_by(|left, right| {
            right
                .track_count
                .cmp(&left.track_count)
                .then_with(|| left.path.to_lowercase().cmp(&right.path.to_lowercase()))
        });
        Ok(entries)
    }

    fn stats(&self) -> Result<LibraryStats, RepositoryError> {
        let connection = self.lock()?;
        let (tracks, duration_ms, favorites, played, plays) = connection
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(duration_ms), 0), \
                        COALESCE(SUM(favorite), 0), \
                        COALESCE(SUM(CASE WHEN last_played_at IS NOT NULL THEN 1 ELSE 0 END), 0), \
                        COALESCE(SUM(play_count), 0) \
                 FROM tracks",
                [],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                },
            )
            .map_err(map_sqlite_error)?;
        Ok(LibraryStats {
            tracks: tracks.max(0) as u64,
            favorites: favorites.max(0) as u64,
            played: played.max(0) as u64,
            total_duration: Duration::from_millis(duration_ms.max(0) as u64),
            total_plays: plays.max(0) as u64,
        })
    }

    fn title_index(&self) -> Result<Vec<(String, u64)>, RepositoryError> {
        // 只取排序列，不取整行：几百首歌的标题串很便宜，整行实体不必要。
        // 排序必须与 `order_clause(TitleAsc)` 完全一致，否则算出的 offset
        // 和分页结果对不上，点索引会跳到错误位置。
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT title, title_pinyin FROM tracks \
                 ORDER BY (title_pinyin = ''), title_pinyin COLLATE NOCASE ASC, \
                          title COLLATE NOCASE ASC, id ASC",
            )
            .map_err(map_sqlite_error)?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })
            .map_err(map_sqlite_error)?;

        let mut groups: Vec<(String, u64)> = Vec::new();
        for (offset, row) in rows.enumerate() {
            let (title, pinyin) = row.map_err(map_sqlite_error)?;
            // 首字母取自拼音列（与 SQL 排序同源）；列为空时退回按标题字面判断。
            let group = match pinyin.as_deref().and_then(|value| value.chars().next()) {
                Some(initial) if initial.is_ascii_alphabetic() => {
                    initial.to_ascii_uppercase().to_string()
                }
                _ => fallback_group(&title).to_owned(),
            };
            if groups.last().map(|(name, _)| name.as_str()) != Some(group.as_str()) {
                groups.push((group, offset as u64));
            }
        }
        Ok(groups)
    }
}

/// 拼音列为空时的回退分组：按标题字面判断。
fn fallback_group(title: &str) -> &'static str {
    use pinyin::ToPinyin;

    let Some(first) = title.chars().next() else {
        return "…";
    };
    if first.is_ascii_alphabetic() {
        const LETTERS: [&str; 26] = [
            "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q",
            "R", "S", "T", "U", "V", "W", "X", "Y", "Z",
        ];
        let index = usize::from(first.to_ascii_uppercase() as u8 - b'A');
        return LETTERS.get(index).copied().unwrap_or("…");
    }
    if first.is_ascii_digit() {
        return "#";
    }
    if let Some(pinyin) = first.to_pinyin() {
        let initial = pinyin.first_letter().chars().next().unwrap_or_default();
        if initial.is_ascii_alphabetic() {
            const LETTERS: [&str; 26] = [
                "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P",
                "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z",
            ];
            let index = usize::from(initial.to_ascii_uppercase() as u8 - b'A');
            return LETTERS.get(index).copied().unwrap_or("…");
        }
    }
    "…"
}

fn count_rows(connection: &Connection) -> Result<i64, RepositoryError> {
    connection
        .query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))
        .map_err(map_sqlite_error)
}

pub(crate) fn map_summary_row(row: &Row<'_>) -> rusqlite::Result<TrackSummary> {
    let duration_ms = row.get::<_, i64>(4)?;
    let duration_ms = u64::try_from(duration_ms).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            4,
            rusqlite::types::Type::Integer,
            Box::new(error),
        )
    })?;

    // 音质等级在 Rust 侧判定：格式字符串在这里能精确还原成 AudioFormat
    // （ALAC 与 AAC 都存 "m4a"，只有还原成枚举后才能区分无损/有损），
    // 与播放条共用 `QualityTier::from_properties`，判定逻辑只有一份。
    let format_raw = row.get::<_, String>(6)?;
    let format = AudioFormat::from_extension(&format_raw);
    let quality = match format {
        Some(format) => QualityTier::from_properties(
            format,
            as_option_u32(row.get(7)?),
            as_option_u32(row.get(8)?),
            as_option_u32(row.get(9)?),
        ),
        // 库里存了不认识的扩展名：不猜，按标准音质兜底。
        None => QualityTier::Standard,
    };

    Ok(TrackSummary {
        id: TrackId::from_raw(row.get(0)?),
        title: row.get(1)?,
        favorite: row.get::<_, i64>(5)? != 0,
        artist: row
            .get::<_, Option<String>>(2)?
            .unwrap_or_else(|| UNKNOWN_ARTIST.to_owned()),
        album: row
            .get::<_, Option<String>>(3)?
            .unwrap_or_else(|| UNKNOWN_ALBUM.to_owned()),
        duration: Duration::from_millis(duration_ms),
        quality,
    })
}

fn map_track_row(row: &Row<'_>) -> rusqlite::Result<Track> {
    let format: String = row.get(15)?;
    let format = AudioFormat::from_extension(&format).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            15,
            rusqlite::types::Type::Text,
            format!("unknown audio format: {format}").into(),
        )
    })?;

    let metadata = TrackMetadata {
        path: PathBuf::from(row.get::<_, String>(1)?),
        title: row.get(2)?,
        artist: row.get(3)?,
        album: row.get(4)?,
        title_pinyin: row.get(22)?,
        artist_pinyin: row.get(23)?,
        album_pinyin: row.get(24)?,
        album_artist: row.get(5)?,
        genre: row.get(6)?,
        year: as_option_u16(row.get(7)?),
        track_no: as_option_u16(row.get(8)?),
        disc_no: as_option_u16(row.get(9)?),
        duration_ms: as_u32(row.get(10)?),
        bitrate_kbps: as_option_u32(row.get(11)?),
        sample_rate_hz: as_option_u32(row.get(12)?),
        // 按列名取：v4/v5 之后新列都追加在末尾，用固定下标会随迁移顺序漂移。
        bit_depth: as_option_u32(row.get("bit_depth")?),
        channels: as_option_u8(row.get(13)?),
        file_size: as_u64(row.get(14)?),
        modified_at: Timestamp::from_millis(row.get(16)?),
        format,
    };

    Ok(Track {
        id: TrackId::from_raw(row.get(0)?),
        metadata,
        added_at: Timestamp::from_millis(row.get(17)?),
        last_played_at: row.get::<_, Option<i64>>(18)?.map(Timestamp::from_millis),
        play_count: as_u32(row.get(19)?),
        favorite: row.get(20)?,
        rating: as_u8(row.get(21)?),
    })
}

fn as_u8(value: i64) -> u8 {
    u8::try_from(value).unwrap_or(u8::MAX)
}

fn as_u32(value: i64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn as_u64(value: i64) -> u64 {
    u64::try_from(value).unwrap_or_default()
}

fn as_option_u8(value: Option<i64>) -> Option<u8> {
    value.map(as_u8)
}

fn as_option_u16(value: Option<i64>) -> Option<u16> {
    value.and_then(|raw| u16::try_from(raw).ok())
}

fn as_option_u32(value: Option<i64>) -> Option<u32> {
    value.and_then(|raw| u32::try_from(raw).ok())
}

fn filter_clause(filter: &TrackFilter) -> (String, Vec<Value>) {
    match filter {
        TrackFilter::All => (String::new(), Vec::new()),
        TrackFilter::Keyword(keyword) => {
            // 与 `build_track_search_sql` 保持同一套语义：多关键词 AND，
            // 每个词在「标题 / 艺人 / 专辑」+ 三列拼音里 OR。
            // UI 的 `query()` 走这条路径；漏掉拼音列会让 `zjl → 周杰伦`
            // 这类首字母搜索失效（中文仍能命中字面列，所以不易察觉）。
            let patterns: Vec<String> = keyword
                .split_whitespace()
                .map(|term| format!("%{}%", escape_like(term)))
                .collect();
            if patterns.is_empty() {
                return (String::new(), Vec::new());
            }
            let mut clause = String::from(" WHERE 1=1");
            let mut values = Vec::with_capacity(patterns.len());
            for (index, pattern) in patterns.iter().enumerate() {
                let param = index + 1;
                clause.push_str(&format!(
                    " AND (title LIKE ?{param} ESCAPE '\\' OR artist LIKE ?{param} ESCAPE '\\' OR album LIKE ?{param} ESCAPE '\\' \
                     OR title_pinyin LIKE ?{param} ESCAPE '\\' OR artist_pinyin LIKE ?{param} ESCAPE '\\' OR album_pinyin LIKE ?{param} ESCAPE '\\')"
                ));
                values.push(Value::Text(pattern.clone()));
            }
            (clause, values)
        }
        TrackFilter::Artist(name) => (
            " WHERE artist = ?1".to_owned(),
            vec![Value::Text(name.clone())],
        ),
        TrackFilter::Album(name) => (
            " WHERE album = ?1".to_owned(),
            vec![Value::Text(name.clone())],
        ),
        TrackFilter::Genre(name) => (
            " WHERE genre = ?1".to_owned(),
            vec![Value::Text(name.clone())],
        ),
        TrackFilter::Folder(directory) => {
            let base = directory.trim_end_matches(['\\', '/']);
            let prefix = format!("{base}\\");
            let pattern = format!("{}%", escape_like(&prefix));
            (
                " WHERE path LIKE ?1 ESCAPE '\\'".to_owned(),
                vec![Value::Text(pattern)],
            )
        }
        TrackFilter::FavoriteOnly => (" WHERE favorite = 1".to_owned(), Vec::new()),
        TrackFilter::PlayedOnly => (" WHERE last_played_at IS NOT NULL".to_owned(), Vec::new()),
    }
}

/// 排序子句。
///
/// # 为什么标题 / 艺人 / 专辑按拼音列排
///
/// SQLite 的 `COLLATE NOCASE` 对中文是按 Unicode 码点比较的，排出来的顺序与
/// 读音毫无关系（「周杰伦」的码点远大于「艾热」）。这会让 A-Z 索引条的分组
/// 字母来回跳（Y B C D W W E C…），看起来像随机排列。
///
/// 库里已有入库时生成的 `*_pinyin` 列（全拼 + 连写 + 首字母），用它排序就能
/// 得到用户直觉上的顺序，索引条的分组也自然单调递增。拼音列为空时（旧数据
/// 或纯英文名）回退到原列，保证排序结果仍然稳定。
fn order_clause(sort: TrackSort) -> &'static str {
    match sort {
        // 空拼音排最后，避免旧数据挤在列表最前面。
        TrackSort::TitleAsc => {
            " ORDER BY (title_pinyin = ''), title_pinyin COLLATE NOCASE ASC, \
              title COLLATE NOCASE ASC, id ASC"
        }
        TrackSort::ArtistAsc => {
            " ORDER BY (artist IS NULL), (artist_pinyin = ''), \
              artist_pinyin COLLATE NOCASE ASC, artist COLLATE NOCASE ASC, \
              title COLLATE NOCASE ASC"
        }
        TrackSort::AlbumAsc => {
            " ORDER BY (album IS NULL), (album_pinyin = ''), \
              album_pinyin COLLATE NOCASE ASC, album COLLATE NOCASE ASC, \
              disc_no ASC, track_no ASC"
        }
        TrackSort::AddedDesc => " ORDER BY added_at DESC, id DESC",
        TrackSort::DurationAsc => " ORDER BY duration_ms ASC, id ASC",
        TrackSort::DurationDesc => " ORDER BY duration_ms DESC, id DESC",
        TrackSort::LastPlayedDesc => " ORDER BY last_played_at DESC, id DESC",
    }
}

/// 按关键词数量生成多词 AND 查询；每个词只绑定一次 `?N`，在三列间复用。
fn build_track_search_sql(patterns: &[String], limit: i64, offset: i64) -> (String, Vec<Value>) {
    let mut sql = String::from(TRACKS_PAGE_SEARCH_SELECT);
    let mut values = Vec::with_capacity(patterns.len() + 2);

    for (index, pattern) in patterns.iter().enumerate() {
        let param = index + 1;
        sql.push_str(&format!(
            " AND (title LIKE ?{param} ESCAPE '\\' OR artist LIKE ?{param} ESCAPE '\\' OR album LIKE ?{param} ESCAPE '\\' \
             OR title_pinyin LIKE ?{param} ESCAPE '\\' OR artist_pinyin LIKE ?{param} ESCAPE '\\' OR album_pinyin LIKE ?{param} ESCAPE '\\')"
        ));
        values.push(Value::Text(pattern.clone()));
    }

    let limit_param = patterns.len() + 1;
    let offset_param = limit_param + 1;
    sql.push_str(&format!(
        " ORDER BY title COLLATE NOCASE ASC, id ASC LIMIT ?{limit_param} OFFSET ?{offset_param}"
    ));
    values.push(Value::Integer(limit));
    values.push(Value::Integer(offset));
    (sql, values)
}

fn escape_like(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len());
    for character in input.chars() {
        match character {
            '%' | '_' | '\\' => {
                escaped.push('\\');
                escaped.push(character);
            }
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::HashSet;

    use super::*;
    use crate::infrastructure::db::{connection, migrations};
    use crate::infrastructure::scanner::tag_reader::pinyin_search_text;

    fn repository() -> SqliteTrackRepository {
        let mut conn = connection::open_memory().unwrap();
        migrations::apply(&mut conn).unwrap();
        SqliteTrackRepository::new(conn)
    }

    fn metadata(path: &str, title: &str, artist: &str) -> TrackMetadata {
        let album = "Album";
        TrackMetadata {
            path: PathBuf::from(path),
            title: title.to_owned(),
            artist: Some(artist.to_owned()),
            album: Some(album.to_owned()),
            title_pinyin: pinyin_search_text(title),
            artist_pinyin: pinyin_search_text(artist),
            album_pinyin: pinyin_search_text(album),
            album_artist: None,
            genre: None,
            year: Some(2024),
            track_no: Some(1),
            disc_no: Some(1),
            duration_ms: 210_000,
            bitrate_kbps: Some(320),
            sample_rate_hz: Some(44_100),
            bit_depth: Some(16),
            channels: Some(2),
            file_size: 8_400_000,
            modified_at: Timestamp::from_millis(1_700_000_000_000),
            format: AudioFormat::Mp3,
        }
    }

    fn fts_match_count(repo: &SqliteTrackRepository, term: &str) -> i64 {
        repo.connection
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM tracks_fts WHERE tracks_fts MATCH ?1",
                [term],
                |row| row.get(0),
            )
            .unwrap()
    }

    #[test]
    fn migration_reaches_latest_version() {
        let mut conn = connection::open_memory().unwrap();
        let version = migrations::apply(&mut conn).unwrap();
        assert_eq!(version, migrations::LATEST_VERSION);
        assert_eq!(migrations::apply(&mut conn).unwrap(), version);
    }

    #[test]
    fn save_position_and_resume_candidate_round_trip() {
        let repo = repository();
        repo.upsert_batch(&[
            metadata("C:/music/a.mp3", "A", "Artist A"),
            metadata("C:/music/b.mp3", "B", "Artist B"),
        ])
        .unwrap();

        // 没有进度时没有续播候选。
        assert!(repo.resume_candidate().unwrap().is_none());

        let tracks = repo
            .query(&TrackQuery {
                filter: TrackFilter::All,
                sort: TrackSort::TitleAsc,
                limit: 10,
                offset: 0,
            })
            .unwrap();
        let id_a = tracks.iter().find(|t| t.title == "A").unwrap().id;

        // 写入进度并标记最近播放。
        repo.save_position(id_a, 42_000).unwrap();
        repo.record_plays(&[(id_a, 1)], Timestamp::from_millis(1_700_000_000_000))
            .unwrap();

        let (resumed, position_ms) = repo
            .resume_candidate()
            .unwrap()
            .expect("should have a resume candidate");
        assert_eq!(resumed.id, id_a);
        assert_eq!(resumed.metadata.title, "A");
        assert_eq!(position_ms, 42_000);
    }

    #[test]
    fn quality_tier_reads_back_from_database() {
        let repo = repository();
        // 测试 helper 是 16bit / 44.1kHz 的 MP3：有损 + 320kbps → 高品质。
        repo.upsert_batch(&[metadata("C:/music/q.mp3", "Q", "Artist")])
            .unwrap();
        let tracks = repo
            .query(&TrackQuery {
                filter: TrackFilter::All,
                sort: TrackSort::TitleAsc,
                limit: 10,
                offset: 0,
            })
            .unwrap();
        let id = tracks[0].id;

        assert_eq!(repo.quality_tier(id).unwrap(), Some(QualityTier::High));
        // 不存在的曲目返回 None，不是错误。
        assert_eq!(repo.quality_tier(TrackId::from_raw(9_999)).unwrap(), None);
    }

    #[test]
    fn query_rows_carry_quality_tier() {
        // 列表数据要自带音质等级，否则 UI 只能逐行回查（N+1）。
        let repo = repository();
        repo.upsert_batch(&[
            metadata("C:/music/hq.mp3", "HQ Track", "Artist"),
            metadata("C:/music/hi.flac", "Hi Track", "Artist"),
        ])
        .unwrap();

        // flac 的元数据：改成 24bit / 96kHz，应判为 Hi-Res。
        let mut hi = metadata("C:/music/hi.flac", "Hi Track", "Artist");
        hi.format = AudioFormat::Flac;
        hi.bit_depth = Some(24);
        hi.sample_rate_hz = Some(96_000);
        repo.upsert_batch(&[hi]).unwrap();

        let rows = repo
            .query(&TrackQuery {
                filter: TrackFilter::All,
                sort: TrackSort::TitleAsc,
                limit: 10,
                offset: 0,
            })
            .unwrap();

        let hq = rows.iter().find(|row| row.title == "HQ Track").unwrap();
        assert_eq!(hq.quality, QualityTier::High);
        let hi = rows.iter().find(|row| row.title == "Hi Track").unwrap();
        assert_eq!(hi.quality, QualityTier::HiRes);
    }

    #[test]
    fn upsert_inserts_then_updates_without_duplicating() {
        let repo = repository();
        let first = repo
            .upsert_batch(&[metadata("C:/music/a.mp3", "A", "X")])
            .unwrap();
        assert_eq!(
            first,
            UpsertOutcome {
                inserted: 1,
                updated: 0
            }
        );

        let mut changed = metadata("C:/music/a.mp3", "A2", "X");
        changed.title = "A2".to_owned();
        let second = repo.upsert_batch(&[changed]).unwrap();
        assert_eq!(
            second,
            UpsertOutcome {
                inserted: 0,
                updated: 1
            }
        );
        assert_eq!(repo.count(&TrackFilter::All).unwrap(), 1);

        let rows = repo.query(&TrackQuery::default()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "A2");
    }

    #[test]
    fn keyword_filter_matches_title_and_escapes_wildcards() {
        let repo = repository();
        repo.upsert_batch(&[
            metadata("C:/music/a.mp3", "Midnight City", "M83"),
            metadata("C:/music/b.flac", "Sunset", "The xx"),
        ])
        .unwrap();

        let by_title = repo
            .query(&TrackQuery::new(
                TrackFilter::Keyword("midnight".to_owned()),
                TrackSort::TitleAsc,
            ))
            .unwrap();
        assert_eq!(by_title.len(), 1);

        let wildcard = repo
            .query(&TrackQuery::new(
                TrackFilter::Keyword("%".to_owned()),
                TrackSort::TitleAsc,
            ))
            .unwrap();
        assert!(wildcard.is_empty());
    }

    #[test]
    fn count_respects_filter() {
        let repo = repository();
        repo.upsert_batch(&[metadata("C:/music/a.mp3", "A", "X")])
            .unwrap();
        assert_eq!(repo.count(&TrackFilter::Artist("X".to_owned())).unwrap(), 1);
        assert_eq!(repo.count(&TrackFilter::Artist("Y".to_owned())).unwrap(), 0);
    }

    #[test]
    fn query_tracks_page_returns_ordered_subset() {
        let repo = repository();
        let tracks: Vec<_> = (0..100)
            .map(|index| {
                let path = format!("C:/music/{index:03}.mp3");
                let title = format!("Track {index:03}");
                metadata(&path, &title, "Artist")
            })
            .collect();
        repo.upsert_batch(&tracks).unwrap();

        let page = repo.query_tracks_page(20, 10, None).unwrap();

        assert_eq!(page.len(), 10);
        assert_eq!(page[0].title, "Track 020");
    }

    #[test]
    fn query_by_keyword_matches_pinyin_like_the_ui_does() {
        // 回归：UI 的搜索走 `query()` → `filter_clause()`，而不是
        // `query_tracks_page()`。两条路径必须都能命中拼音，否则会出现
        // 「中文能搜、zjl 搜不到周杰伦」。
        let repo = repository();
        repo.upsert_batch(&[
            metadata("C:/music/a.mp3", "龙卷风", "周杰伦"),
            metadata("C:/music/b.mp3", "晴天", "周杰伦"),
            metadata("C:/music/c.mp3", "卷风", "其他艺人"),
        ])
        .unwrap();

        let by_initials = repo
            .query(&TrackQuery {
                filter: TrackFilter::Keyword("zjl".to_owned()),
                sort: TrackSort::TitleAsc,
                limit: 50,
                offset: 0,
            })
            .unwrap();
        assert_eq!(by_initials.len(), 2);
        assert!(
            by_initials
                .iter()
                .all(|track| track.artist.contains("周杰伦"))
        );

        let by_full = repo
            .query(&TrackQuery {
                filter: TrackFilter::Keyword("zhou jielun".to_owned()),
                sort: TrackSort::TitleAsc,
                limit: 50,
                offset: 0,
            })
            .unwrap();
        assert_eq!(by_full.len(), 2);

        let by_chinese = repo
            .query(&TrackQuery {
                filter: TrackFilter::Keyword("周杰伦".to_owned()),
                sort: TrackSort::TitleAsc,
                limit: 50,
                offset: 0,
            })
            .unwrap();
        assert_eq!(by_chinese.len(), 2);
    }

    #[test]
    fn query_tracks_page_search_matches_substrings() {
        let repo = repository();
        repo.upsert_batch(&[
            metadata("C:/music/a.mp3", "周杰伦 - 龙卷风", "周杰伦"),
            metadata("C:/music/b.mp3", "晴天", "周杰伦"),
            metadata("C:/music/c.mp3", "卷风", "其他艺人"),
        ])
        .unwrap();

        let jay = repo.query_tracks_page(0, 50, Some("杰伦")).unwrap();
        assert_eq!(jay.len(), 2);
        assert!(jay.iter().all(|track| track.artist.contains("周杰伦")));

        let typhoon = repo.query_tracks_page(0, 50, Some("卷风")).unwrap();
        assert_eq!(typhoon.len(), 2);
        assert!(typhoon.iter().all(|track| track.title.contains("卷风")));

        let both = repo
            .query_tracks_page(0, 50, Some("周杰伦 龙卷风"))
            .unwrap();
        assert_eq!(both.len(), 1);
        assert!(both[0].title.contains("周杰伦"));
        assert!(both[0].title.contains("龙卷风"));

        let reversed = repo
            .query_tracks_page(0, 50, Some("龙卷风 周杰伦"))
            .unwrap();
        assert_eq!(reversed.len(), 1);
        assert_eq!(reversed[0].title, both[0].title);

        let pinyin_full = repo.query_tracks_page(0, 50, Some("zhou")).unwrap();
        assert!(!pinyin_full.is_empty());
        assert!(
            pinyin_full
                .iter()
                .all(|track| track.artist.contains("周杰伦"))
        );

        let pinyin_initials = repo.query_tracks_page(0, 50, Some("jl")).unwrap();
        assert!(!pinyin_initials.is_empty());
        assert!(
            pinyin_initials
                .iter()
                .all(|track| track.artist.contains("周杰伦"))
        );

        let pinyin_multi = repo.query_tracks_page(0, 50, Some("zhou jielun")).unwrap();
        assert!(!pinyin_multi.is_empty());
        assert!(
            pinyin_multi
                .iter()
                .all(|track| track.artist.contains("周杰伦"))
        );
    }

    #[test]
    fn remove_missing_under_deletes_unseen_tracks() {
        let repo = repository();
        let root = Path::new("C:/music/root");
        repo.upsert_batch(&[
            metadata("C:/music/root/a.mp3", "A", "Artist"),
            metadata("C:/music/root/b.mp3", "B", "Artist"),
            metadata("C:/music/root/c.mp3", "C", "Artist"),
        ])
        .unwrap();
        let seen_paths = [
            PathBuf::from("C:/music/root/a.mp3"),
            PathBuf::from("C:/music/root/c.mp3"),
        ]
        .into_iter()
        .collect();

        assert_eq!(repo.remove_missing_under(root, &seen_paths).unwrap(), 1);
        assert_eq!(repo.count(&TrackFilter::All).unwrap(), 2);
        assert_eq!(fts_match_count(&repo, "B"), 0);
    }

    #[test]
    fn remove_missing_under_preserves_sibling_root_tracks() {
        let repo = repository();
        repo.upsert_batch(&[
            metadata("C:/music/root/missing.mp3", "Missing", "Artist"),
            metadata("C:/music/root-sibling/keep.mp3", "Keep", "Artist"),
        ])
        .unwrap();

        assert_eq!(
            repo.remove_missing_under(Path::new("C:/music/root"), &HashSet::new())
                .unwrap(),
            1
        );
        assert_eq!(repo.count(&TrackFilter::All).unwrap(), 1);
        assert_eq!(repo.query(&TrackQuery::default()).unwrap()[0].title, "Keep");
    }

    #[test]
    fn fts_index_replaces_old_terms_after_track_update() {
        let repo = repository();
        let path = "C:/music/renamed.mp3";
        repo.upsert_batch(&[metadata(path, "Old Name", "Artist")])
            .unwrap();
        assert_eq!(fts_match_count(&repo, "Old"), 1);

        repo.upsert_batch(&[metadata(path, "New Name", "Artist")])
            .unwrap();

        assert_eq!(fts_match_count(&repo, "Old"), 0);
        assert_eq!(fts_match_count(&repo, "New"), 1);
    }

    #[test]
    fn find_returns_round_tripped_track() {
        let repo = repository();
        repo.upsert_batch(&[metadata("C:/music/a.mp3", "A", "X")])
            .unwrap();
        let summary = repo.query(&TrackQuery::default()).unwrap().remove(0);
        let track = repo.find(summary.id).unwrap().unwrap();
        assert_eq!(track.metadata.title, "A");
        assert_eq!(track.metadata.format, AudioFormat::Mp3);
        assert_eq!(track.play_count, 0);
        assert!(!track.favorite);
    }

    /// 搜索选型的观测入口：用 `cargo test search_query_plan -- --nocapture` 查看。
    ///
    /// 现状是 `LIKE '%kw%'`，前置通配符无法使用 B-tree 索引，因此计划里会出现
    /// `SCAN tracks`。引入 FTS5 trigram 或前缀索引后，这里应变成 `SEARCH ... USING INDEX`。
    /// 该测试只打印计划，不做性能断言，避免在 CI 上因数据规模不同而抖动。
    #[test]
    fn search_query_plan_is_visible_for_tuning() {
        let repo = repository();
        repo.upsert_batch(&[metadata("C:/music/a.mp3", "晴天", "周杰伦")])
            .unwrap();

        let connection = repo.lock().unwrap();
        let plan = connection
            .prepare("EXPLAIN QUERY PLAN SELECT id FROM tracks WHERE title LIKE '%晴天%'")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();

        for line in &plan {
            eprintln!("search query plan: {line}");
        }
        assert!(!plan.is_empty(), "EXPLAIN QUERY PLAN should return rows");
    }

    #[test]
    fn genres_and_folders_aggregate_and_filter() {
        let repo = repository();
        let mut pop_a = metadata(r"C:\Music\Pop\a.mp3", "A", "Artist A");
        pop_a.genre = Some("Pop".to_owned());
        let mut pop_b = metadata(r"C:\Music\Pop\sub\b.mp3", "B", "Artist A");
        pop_b.genre = Some("Pop".to_owned());
        let mut rock = metadata(r"C:\Music\Rock\c.mp3", "C", "Artist C");
        rock.genre = Some("Rock".to_owned());
        repo.upsert_batch(&[pop_a, pop_b, rock]).unwrap();

        let genres = repo.genres().unwrap();
        assert_eq!(genres.len(), 2);
        assert_eq!(genres[0].name, "Pop");
        assert_eq!(genres[0].track_count, 2);
        assert_eq!(genres[0].artist_count, 1);
        assert_eq!(genres[1].name, "Rock");
        assert_eq!(genres[1].track_count, 1);

        let folders = repo.folders().unwrap();
        assert_eq!(folders.len(), 3);

        let pop_tracks = repo
            .query(&TrackQuery::new(
                TrackFilter::Genre("Pop".to_owned()),
                TrackSort::TitleAsc,
            ))
            .unwrap();
        assert_eq!(pop_tracks.len(), 2);

        let folder_tracks = repo
            .query(&TrackQuery::new(
                TrackFilter::Folder(r"C:\Music\Pop".to_owned()),
                TrackSort::TitleAsc,
            ))
            .unwrap();
        assert_eq!(
            folder_tracks.len(),
            2,
            "folder filter must include subfolders"
        );
    }

    #[test]
    fn favorite_filter_only_returns_favorited_tracks() {
        let repo = repository();
        repo.upsert_batch(&[
            metadata("C:/music/a.mp3", "A", "Artist A"),
            metadata("C:/music/b.mp3", "B", "Artist B"),
        ])
        .unwrap();
        let first = repo
            .query(&TrackQuery::new(TrackFilter::All, TrackSort::TitleAsc))
            .unwrap()[0]
            .id;
        repo.set_favorite(first, true).unwrap();

        let favorites = repo
            .query(&TrackQuery::new(
                TrackFilter::FavoriteOnly,
                TrackSort::TitleAsc,
            ))
            .unwrap();
        assert_eq!(favorites.len(), 1);
        assert_eq!(favorites[0].id, first);
        assert!(favorites[0].favorite);
        assert_eq!(repo.count(&TrackFilter::FavoriteOnly).unwrap(), 1);
    }
}
