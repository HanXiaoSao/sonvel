//! 歌单应用服务：名称规范化/唯一性校验、主题色轮换与成员关系编排。
//!
//! 领域层不关心 UI 提示；这里把错误映射成与原型一致的中文文案，
//! UI 只需要展示 `PlaylistError` 的 `Display`。

use std::sync::Arc;

use crate::base::id::{PlaylistId, TrackId};
use crate::base::time::Timestamp;
use crate::domain::error::RepositoryError;
use crate::domain::playlist::{
    AddTrackOutcome, PLAYLIST_TONES, Playlist, PlaylistNameError, normalize_playlist_name,
};
use crate::domain::ports::PlaylistRepository;
use crate::domain::track::TrackSummary;

#[derive(Debug, thiserror::Error)]
pub enum PlaylistError {
    #[error("{0}")]
    Name(#[from] PlaylistNameError),
    #[error("已经有一个同名歌单，换个名称吧")]
    DuplicateName,
    #[error("这个歌单已经不在了")]
    NotFound,
    #[error(transparent)]
    Repository(#[from] RepositoryError),
}

impl PlaylistError {
    /// 给 UI 提示用的简短中文文案；存储错误不直接暴露底层英文。
    pub fn user_message(&self) -> String {
        match self {
            Self::Name(error) => error.to_string(),
            Self::DuplicateName => "已经有一个同名歌单，换个名称吧".to_owned(),
            Self::NotFound => "这个歌单已经不在了".to_owned(),
            Self::Repository(error) => format!("歌单保存失败：{error}"),
        }
    }
}

pub struct PlaylistService {
    repository: Arc<dyn PlaylistRepository>,
}

impl PlaylistService {
    pub fn new(repository: Arc<dyn PlaylistRepository>) -> Self {
        Self { repository }
    }

    /// 全部歌单（按创建顺序）。
    pub fn list(&self) -> Result<Vec<Playlist>, PlaylistError> {
        Ok(self.repository.playlists()?)
    }

    /// 某个歌单的有序曲目读模型。
    pub fn tracks(&self, id: PlaylistId) -> Result<Vec<TrackSummary>, PlaylistError> {
        Ok(self.repository.playlist_tracks(id)?)
    }

    /// 新建歌单：校验名称、同名（忽略大小写）冲突，按当前数量轮换主题色。
    pub fn create(&self, raw_name: &str) -> Result<Playlist, PlaylistError> {
        let name = normalize_playlist_name(raw_name)?;
        let existing = self.repository.playlists()?;
        if has_same_name(&existing, &name, None) {
            return Err(PlaylistError::DuplicateName);
        }
        let tone = PLAYLIST_TONES[existing.len() % PLAYLIST_TONES.len()];
        Ok(self
            .repository
            .create_playlist(&name, tone, Timestamp::now())?)
    }

    /// 重命名：校验名称与冲突（排除自身）。
    pub fn rename(&self, id: PlaylistId, raw_name: &str) -> Result<(), PlaylistError> {
        let name = normalize_playlist_name(raw_name)?;
        let existing = self.repository.playlists()?;
        if has_same_name(&existing, &name, Some(id)) {
            return Err(PlaylistError::DuplicateName);
        }
        if !self.repository.rename_playlist(id, &name)? {
            return Err(PlaylistError::NotFound);
        }
        Ok(())
    }

    /// 删除歌单（只删除关系与歌单元数据，不动曲库）。
    pub fn delete(&self, id: PlaylistId) -> Result<(), PlaylistError> {
        if !self.repository.delete_playlist(id)? {
            return Err(PlaylistError::NotFound);
        }
        Ok(())
    }

    /// 把曲目加入歌单；重复加入返回 `AlreadyExists`（幂等，不报错）。
    pub fn add_track(
        &self,
        playlist_id: PlaylistId,
        track_id: TrackId,
    ) -> Result<AddTrackOutcome, PlaylistError> {
        match self.repository.add_track(playlist_id, track_id)? {
            AddTrackOutcome::MissingPlaylist => Err(PlaylistError::NotFound),
            AddTrackOutcome::MissingTrack => Err(PlaylistError::Repository(
                RepositoryError::Query("曲目已不在曲库".to_owned()),
            )),
            other => Ok(other),
        }
    }

    /// 从歌单移除曲目（成员关系不存在视为成功，幂等）。
    pub fn remove_track(
        &self,
        playlist_id: PlaylistId,
        track_id: TrackId,
    ) -> Result<(), PlaylistError> {
        let _ = self.repository.remove_track(playlist_id, track_id)?;
        Ok(())
    }
}

fn has_same_name(playlists: &[Playlist], name: &str, exclude: Option<PlaylistId>) -> bool {
    let needle = name.to_lowercase();
    playlists
        .iter()
        .any(|playlist| Some(playlist.id) != exclude && playlist.name.to_lowercase() == needle)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::infrastructure::db::connection;
    use crate::infrastructure::db::migrations;
    use crate::infrastructure::db::track_repo::SqliteTrackRepository;

    fn service() -> PlaylistService {
        let mut conn = connection::open_memory().unwrap();
        migrations::apply(&mut conn).unwrap();
        let repository: Arc<dyn PlaylistRepository> = Arc::new(SqliteTrackRepository::new(conn));
        PlaylistService::new(repository)
    }

    #[test]
    fn create_cycles_tones_and_rejects_duplicate_names() {
        let service = service();
        let first = service.create("深夜驾驶").unwrap();
        let second = service.create("  雨天  散步 ").unwrap();
        assert_eq!(first.tone, PLAYLIST_TONES[0]);
        assert_eq!(second.name, "雨天 散步");
        assert_eq!(second.tone, PLAYLIST_TONES[1]);
        assert!(matches!(
            service.create("深夜驾驶"),
            Err(PlaylistError::DuplicateName)
        ));
        assert!(matches!(
            service.create("   "),
            Err(PlaylistError::Name(PlaylistNameError::Empty))
        ));
        // 忽略大小写判重。
        service.create("Road Trip").unwrap();
        assert!(matches!(
            service.create("road trip"),
            Err(PlaylistError::DuplicateName)
        ));
    }

    #[test]
    fn rename_checks_conflict_excluding_self_and_missing_playlist() {
        let service = service();
        let first = service.create("A").unwrap();
        let _second = service.create("B").unwrap();
        assert!(matches!(
            service.rename(first.id, "b"),
            Err(PlaylistError::DuplicateName)
        ));
        service.rename(first.id, "  a  ").unwrap();
        assert!(matches!(
            service.rename(PlaylistId::from_raw(999), "C"),
            Err(PlaylistError::NotFound)
        ));
    }
}
