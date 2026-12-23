//! SQLite 歌单仓储实现。
//!
//! 与曲目仓储共用同一个 `SqliteTrackRepository` 连接池（同一个 `Mutex<Connection>`），
//! 这样迁移、外键（`PRAGMA foreign_keys=ON`）与事务边界都在一个连接上生效：
//! 歌曲被扫描清理时，成员关系通过 `ON DELETE CASCADE` 自动消失；
//! 删除歌单时，成员关系同样级联删除，曲目本身不动。

use std::collections::HashMap;

use rusqlite::{OptionalExtension, params};

use crate::base::id::{PlaylistId, TrackId};
use crate::base::time::Timestamp;
use crate::domain::error::RepositoryError;
use crate::domain::playlist::{AddTrackOutcome, Playlist};
use crate::domain::ports::PlaylistRepository;
use crate::domain::track::TrackSummary;
use crate::infrastructure::db::connection::map_sqlite_error;
use crate::infrastructure::db::track_repo::{SqliteTrackRepository, map_summary_row};

/// 歌单曲目读模型列序，与 `track_repo::map_summary_row` 的列索引一一对应。
const PLAYLIST_TRACKS_SQL: &str = "
SELECT t.id, t.title, t.artist, t.album, t.duration_ms, t.favorite,
       t.format, t.bit_depth, t.sample_rate_hz, t.bitrate_kbps
FROM playlist_tracks pt
JOIN tracks t ON t.id = pt.track_id
WHERE pt.playlist_id = ?1
ORDER BY pt.position ASC, pt.track_id ASC
";

impl PlaylistRepository for SqliteTrackRepository {
    fn playlists(&self) -> Result<Vec<Playlist>, RepositoryError> {
        let connection = self.lock()?;
        let mut playlists: Vec<Playlist> = {
            let mut statement = connection
                .prepare("SELECT id, name, tone, created_at FROM playlists ORDER BY created_at ASC, id ASC")
                .map_err(map_sqlite_error)?;
            let rows = statement
                .query_map([], |row| {
                    Ok(Playlist {
                        id: PlaylistId::from_raw(row.get(0)?),
                        name: row.get(1)?,
                        tone: row.get(2)?,
                        track_ids: Vec::new(),
                        created_at: Timestamp::from_millis(row.get(3)?),
                    })
                })
                .map_err(map_sqlite_error)?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(map_sqlite_error)?
        };

        // 一次查出全部成员关系再分组，避免按歌单 N+1 查询。
        let mut members: HashMap<i64, Vec<TrackId>> = HashMap::new();
        {
            let mut statement = connection
                .prepare(
                    "SELECT playlist_id, track_id FROM playlist_tracks \
                     ORDER BY playlist_id ASC, position ASC, track_id ASC",
                )
                .map_err(map_sqlite_error)?;
            let rows = statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        TrackId::from_raw(row.get::<_, i64>(1)?),
                    ))
                })
                .map_err(map_sqlite_error)?;
            for row in rows {
                let (playlist_id, track_id) = row.map_err(map_sqlite_error)?;
                members.entry(playlist_id).or_default().push(track_id);
            }
        }
        for playlist in &mut playlists {
            if let Some(ids) = members.remove(&playlist.id.raw()) {
                playlist.track_ids = ids;
            }
        }
        Ok(playlists)
    }

    fn playlist_tracks(&self, id: PlaylistId) -> Result<Vec<TrackSummary>, RepositoryError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(PLAYLIST_TRACKS_SQL)
            .map_err(map_sqlite_error)?;
        let rows = statement
            .query_map([id.raw()], map_summary_row)
            .map_err(map_sqlite_error)?;
        let mut tracks = Vec::new();
        for row in rows {
            tracks.push(row.map_err(map_sqlite_error)?);
        }
        Ok(tracks)
    }

    fn create_playlist(
        &self,
        name: &str,
        tone: &str,
        created_at: Timestamp,
    ) -> Result<Playlist, RepositoryError> {
        let connection = self.lock()?;
        connection
            .execute(
                "INSERT INTO playlists (name, tone, created_at) VALUES (?1, ?2, ?3)",
                params![name, tone, created_at.as_millis()],
            )
            .map_err(map_sqlite_error)?;
        Ok(Playlist {
            id: PlaylistId::from_raw(connection.last_insert_rowid()),
            name: name.to_owned(),
            tone: tone.to_owned(),
            track_ids: Vec::new(),
            created_at,
        })
    }

    fn rename_playlist(&self, id: PlaylistId, name: &str) -> Result<bool, RepositoryError> {
        let connection = self.lock()?;
        let affected = connection
            .execute(
                "UPDATE playlists SET name = ?1 WHERE id = ?2",
                params![name, id.raw()],
            )
            .map_err(map_sqlite_error)?;
        Ok(affected > 0)
    }

    fn delete_playlist(&self, id: PlaylistId) -> Result<bool, RepositoryError> {
        let connection = self.lock()?;
        let affected = connection
            .execute("DELETE FROM playlists WHERE id = ?1", [id.raw()])
            .map_err(map_sqlite_error)?;
        Ok(affected > 0)
    }

    fn add_track(
        &self,
        playlist_id: PlaylistId,
        track_id: TrackId,
    ) -> Result<AddTrackOutcome, RepositoryError> {
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(map_sqlite_error)?;
        let playlist_exists: Option<i64> = transaction
            .query_row(
                "SELECT 1 FROM playlists WHERE id = ?1",
                [playlist_id.raw()],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if playlist_exists.is_none() {
            return Ok(AddTrackOutcome::MissingPlaylist);
        }
        let track_exists: Option<i64> = transaction
            .query_row(
                "SELECT 1 FROM tracks WHERE id = ?1",
                [track_id.raw()],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if track_exists.is_none() {
            return Ok(AddTrackOutcome::MissingTrack);
        }
        let already: Option<i64> = transaction
            .query_row(
                "SELECT 1 FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2",
                params![playlist_id.raw(), track_id.raw()],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if already.is_some() {
            return Ok(AddTrackOutcome::AlreadyExists);
        }
        let next_position: i64 = transaction
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_tracks WHERE playlist_id = ?1",
                [playlist_id.raw()],
                |row| row.get(0),
            )
            .map_err(map_sqlite_error)?;
        transaction
            .execute(
                "INSERT INTO playlist_tracks (playlist_id, track_id, position) \
                 VALUES (?1, ?2, ?3)",
                params![playlist_id.raw(), track_id.raw(), next_position],
            )
            .map_err(map_sqlite_error)?;
        transaction.commit().map_err(map_sqlite_error)?;
        Ok(AddTrackOutcome::Added)
    }

    fn remove_track(
        &self,
        playlist_id: PlaylistId,
        track_id: TrackId,
    ) -> Result<bool, RepositoryError> {
        let connection = self.lock()?;
        let affected = connection
            .execute(
                "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2",
                params![playlist_id.raw(), track_id.raw()],
            )
            .map_err(map_sqlite_error)?;
        Ok(affected > 0)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::domain::audio_format::AudioFormat;
    use crate::domain::ports::TrackRepository;
    use crate::domain::track::TrackMetadata;
    use crate::infrastructure::db::{connection, migrations};

    fn repository() -> SqliteTrackRepository {
        let mut conn = connection::open_memory().unwrap();
        migrations::apply(&mut conn).unwrap();
        SqliteTrackRepository::new(conn)
    }

    fn metadata(id: i64, title: &str) -> TrackMetadata {
        TrackMetadata {
            path: format!("playlist-test-{id}.mp3").into(),
            title: title.to_owned(),
            artist: Some("Artist".to_owned()),
            album: Some("Album".to_owned()),
            title_pinyin: String::new(),
            artist_pinyin: String::new(),
            album_pinyin: String::new(),
            album_artist: None,
            genre: None,
            year: None,
            track_no: None,
            disc_no: None,
            duration_ms: 60_000,
            bitrate_kbps: None,
            sample_rate_hz: None,
            bit_depth: None,
            channels: None,
            file_size: 0,
            modified_at: Timestamp::EPOCH,
            format: AudioFormat::Mp3,
        }
    }

    #[test]
    fn playlist_crud_and_ordered_membership_round_trip() {
        let repository = repository();
        repository
            .upsert_batch(&[metadata(1, "A"), metadata(2, "B"), metadata(3, "C")])
            .unwrap();

        let first = repository
            .create_playlist("深夜驾驶", "#a8cbd7", Timestamp::from_millis(10))
            .unwrap();
        let second = repository
            .create_playlist("雨天散步", "#afc490", Timestamp::from_millis(20))
            .unwrap();

        // 按加入顺序保存，重复加入幂等。
        assert_eq!(
            repository
                .add_track(first.id, TrackId::from_raw(3))
                .unwrap(),
            AddTrackOutcome::Added
        );
        assert_eq!(
            repository
                .add_track(first.id, TrackId::from_raw(1))
                .unwrap(),
            AddTrackOutcome::Added
        );
        assert_eq!(
            repository
                .add_track(first.id, TrackId::from_raw(3))
                .unwrap(),
            AddTrackOutcome::AlreadyExists
        );
        // 不存在的曲目 / 歌单不能写入脏数据。
        assert_eq!(
            repository
                .add_track(first.id, TrackId::from_raw(99))
                .unwrap(),
            AddTrackOutcome::MissingTrack
        );
        assert_eq!(
            repository
                .add_track(PlaylistId::from_raw(99), TrackId::from_raw(1))
                .unwrap(),
            AddTrackOutcome::MissingPlaylist
        );

        let playlists = repository.playlists().unwrap();
        assert_eq!(playlists.len(), 2);
        assert_eq!(playlists[0].id, first.id);
        assert_eq!(
            playlists[0].track_ids,
            vec![TrackId::from_raw(3), TrackId::from_raw(1)]
        );
        assert_eq!(playlists[1].id, second.id);
        assert!(repository.playlist_tracks(second.id).unwrap().is_empty());

        let tracks = repository.playlist_tracks(first.id).unwrap();
        assert_eq!(
            tracks
                .iter()
                .map(|track| track.title.as_str())
                .collect::<Vec<_>>(),
            vec!["C", "A"]
        );

        assert!(repository.rename_playlist(first.id, "改名后").unwrap());
        assert!(
            !repository
                .rename_playlist(PlaylistId::from_raw(99), "x")
                .unwrap()
        );
        assert_eq!(repository.playlists().unwrap()[0].name, "改名后");

        assert!(
            repository
                .remove_track(first.id, TrackId::from_raw(3))
                .unwrap()
        );
        assert!(
            !repository
                .remove_track(first.id, TrackId::from_raw(3))
                .unwrap()
        );
        assert_eq!(
            repository.playlists().unwrap()[0].track_ids,
            vec![TrackId::from_raw(1)]
        );

        // 删除歌单：成员关系级联删除，曲目仍留在曲库。
        assert!(repository.delete_playlist(first.id).unwrap());
        assert!(!repository.delete_playlist(first.id).unwrap());
        assert_eq!(repository.playlists().unwrap().len(), 1);
        assert_eq!(repository.playlist_tracks(first.id).unwrap().len(), 0);
        assert_eq!(
            repository
                .count(&crate::domain::track::TrackFilter::All)
                .unwrap(),
            3
        );
    }
}
