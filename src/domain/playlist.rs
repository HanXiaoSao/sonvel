//! 歌单领域模型。
//!
//! 数据形态对齐原型 `AppUI/sonvel-warm.html` 的 `songPlaylists`：
//! - 歌单有序排列（侧栏按创建顺序），每个歌单有名称与主题色 `tone`；
//! - 歌单内曲目**按加入顺序**保存；同一首歌重复加入是幂等的（不产生重复条目）；
//! - 主题色来自固定的 5 色列表，新建时按当前歌单数取模轮换。

use crate::base::id::{PlaylistId, TrackId};
use crate::base::time::Timestamp;

/// 歌单名称最大字符数（按 Unicode 字符计数，原型 `maxlength="32"`）。
pub const PLAYLIST_NAME_MAX_CHARS: usize = 32;

/// 歌单主题色（原型 `playlistToneList()`）。
pub const PLAYLIST_TONES: [&str; 5] = ["#a8cbd7", "#afc490", "#dfb391", "#c2aecd", "#d9c986"];

/// 一个歌单：元数据 + 有序曲目 ID 列表。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    pub id: PlaylistId,
    pub name: String,
    /// 主题色 `#RRGGBB`，用于侧栏色点与歌单封面。
    pub tone: String,
    /// 按加入顺序排列的曲目；同一曲目不会重复出现。
    pub track_ids: Vec<TrackId>,
    pub created_at: Timestamp,
}

impl Playlist {
    pub fn track_count(&self) -> usize {
        self.track_ids.len()
    }
}

/// 把曲目加入歌单的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddTrackOutcome {
    /// 已加入（追加到末尾）。
    Added,
    /// 该曲目已经在这个歌单里，幂等忽略。
    AlreadyExists,
    /// 歌单不存在（可能刚被删除）。
    MissingPlaylist,
    /// 曲目不存在（已被扫描清理）。
    MissingTrack,
}

/// 歌单名称校验错误。文案与原型对话框一致。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlaylistNameError {
    #[error("请输入歌单名称")]
    Empty,
    #[error("歌单名称请控制在 32 个字符内")]
    TooLong,
}

/// 规范化并校验歌单名称：去首尾空白、连续空白折叠为单个空格、≤32 字符。
///
/// 与原型提交逻辑一致：`trim().replace(/\s+/g, ' ')` 后再按字符数校验。
pub fn normalize_playlist_name(raw: &str) -> Result<String, PlaylistNameError> {
    let normalized = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        return Err(PlaylistNameError::Empty);
    }
    if normalized.chars().count() > PLAYLIST_NAME_MAX_CHARS {
        return Err(PlaylistNameError::TooLong);
    }
    Ok(normalized)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{PlaylistNameError, normalize_playlist_name};

    #[test]
    fn playlist_name_trims_and_collapses_whitespace() {
        assert_eq!(
            normalize_playlist_name("  深夜\t驾驶  ").unwrap(),
            "深夜 驾驶"
        );
        assert_eq!(normalize_playlist_name("a  b   c").unwrap(), "a b c");
    }

    #[test]
    fn playlist_name_rejects_empty_and_over_limit() {
        assert_eq!(
            normalize_playlist_name("   "),
            Err(PlaylistNameError::Empty)
        );
        let thirty_three = "歌".repeat(33);
        assert_eq!(
            normalize_playlist_name(&thirty_three),
            Err(PlaylistNameError::TooLong)
        );
        let thirty_two = "歌".repeat(32);
        assert!(normalize_playlist_name(&thirty_two).is_ok());
    }
}
