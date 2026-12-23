//! 应用层：编排领域能力，不写 SQL、不碰 UI。
//!
//! 后台任务只通过事件总线回报结果，绝不直接触达界面。

pub mod library;
pub mod playlist;

use std::sync::Arc;

use crossbeam_channel::Sender;

use crate::base::bus::{EventReceiver, HotkeyCommand, PlayerCommand};

pub use library::{LibraryError, LibraryService, TrackDetails};
pub use playlist::{PlaylistError, PlaylistService};

/// 播放能力状态：只在启动时确定一次，运行期不变。
///
/// 没有可用音频输出（无声卡、被独占、驱动异常）时整个软件仍然可用，
/// 只是播放相关动作会被拒绝并给出提示，而不是让应用启动失败。
#[derive(Debug, Clone)]
pub enum PlaybackAvailability {
    Ready,
    Unavailable { reason: String },
}

impl PlaybackAvailability {
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready)
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Ready => None,
            Self::Unavailable { reason } => Some(reason.as_str()),
        }
    }
}

/// 组合根：一次性装配好的应用依赖。
///
/// UI 只拿这一份，不再逐个传参；新增服务时只改这里和 `main.rs`。
pub struct Services {
    pub library: Arc<LibraryService>,
    /// 歌单服务（SQLite 持久化，按原型数据模型）。
    pub playlists: Arc<PlaylistService>,
    /// UI 侧用来消费后台事件的接收端（P1.3 接入）。
    pub events: EventReceiver,
    /// UI 到播放 Actor 的命令通道；UI 不持有播放引擎资源。
    ///
    /// 播放器不可用时这里是一个「接收端已丢弃」的通道：发送会立即失败且不阻塞，
    /// 因此调用方不需要为两种情况写分支。
    pub player_commands: Sender<PlayerCommand>,
    /// 播放能力：UI 据此置灰播放控件并给出提示。
    pub playback: PlaybackAvailability,
    /// UI 到全局快捷键线程的配置更新通道。
    pub hotkey_updates: Option<Sender<HotkeyCommand>>,
}

impl Services {
    pub fn new(
        library: Arc<LibraryService>,
        playlists: Arc<PlaylistService>,
        events: EventReceiver,
        player_commands: Sender<PlayerCommand>,
        playback: PlaybackAvailability,
        hotkey_updates: Option<Sender<HotkeyCommand>>,
    ) -> Self {
        Self {
            library,
            playlists,
            events,
            player_commands,
            playback,
            hotkey_updates,
        }
    }
}
