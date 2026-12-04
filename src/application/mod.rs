//! 应用层：编排领域能力，不写 SQL、不碰 UI。
//!
//! 后台任务只通过事件总线回报结果，绝不直接触达界面。

pub mod library;

use std::sync::Arc;

use crossbeam_channel::Sender;

use crate::base::bus::{EventReceiver, HotkeyCommand, PlayerCommand};

pub use library::{LibraryError, LibraryService, TrackDetails};

/// 组合根：一次性装配好的应用依赖。
///
/// UI 只拿这一份，不再逐个传参；新增服务时只改这里和 `main.rs`。
pub struct Services {
    pub library: Arc<LibraryService>,
    /// UI 侧用来消费后台事件的接收端（P1.3 接入）。
    pub events: EventReceiver,
    /// UI 到播放 Actor 的命令通道；UI 不持有播放引擎资源。
    pub player_commands: Sender<PlayerCommand>,
    /// UI 到全局快捷键线程的配置更新通道。
    pub hotkey_updates: Option<Sender<HotkeyCommand>>,
}

impl Services {
    pub fn new(
        library: Arc<LibraryService>,
        events: EventReceiver,
        player_commands: Sender<PlayerCommand>,
        hotkey_updates: Option<Sender<HotkeyCommand>>,
    ) -> Self {
        Self {
            library,
            events,
            player_commands,
            hotkey_updates,
        }
    }
}
