//! 进程内事件总线。
//!
//! 后台线程（扫描、播放、文件监听）只通过这里把结果交给 UI 线程，
//! **不允许**后台线程持有 `Entity` / `Window`，也不允许 UI 在 `render` 里阻塞等待。
//!
//! 通道用 `crossbeam-channel` 的无界队列；高频进度由生产端节流，
//! UI 端按帧限制消费数量，避免单次更新占满 UI 线程。

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};

use crate::base::config::HotkeyAction;
use crate::base::id::TrackId;
use crate::base::time::Timestamp;

#[derive(Debug)]
pub enum PlayerCommand {
    Play(PathBuf),
    Pause,
    Resume,
    Stop,
    SetVolume(f32),
    Seek(Duration),
    SeekWithId { position: Duration, request_id: u64 },
}

#[derive(Debug)]
pub enum HotkeyCommand {
    ReplaceBindings {
        app_bindings: HashMap<HotkeyAction, String>,
        global_bindings: HashMap<HotkeyAction, String>,
    },
    SetCaptureMode(bool),
    SetWindowFocused(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaybackStatus {
    #[default]
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    ToggleWindow,
    TogglePlayback,
    PreviousTrack,
    NextTrack,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackSnapshot {
    pub status: PlaybackStatus,
    pub position: std::time::Duration,
    pub volume: f32,
}

impl Default for PlaybackSnapshot {
    fn default() -> Self {
        Self {
            status: PlaybackStatus::Stopped,
            position: std::time::Duration::ZERO,
            volume: 1.0,
        }
    }
}

/// 后台 → UI 的唯一事件枚举。
#[derive(Debug, Clone, PartialEq)]
pub enum AppEvent {
    /// 扫描开始。
    ScanStarted { roots: usize },
    /// 扫描进度，按固定间隔节流上报，避免刷屏。
    ScanProgress { discovered: u64, processed: u64 },
    /// 扫描完成。
    ScanFinished {
        discovered: u64,
        indexed: usize,
        skipped: usize,
        failed: usize,
        elapsed_ms: u64,
    },
    /// 曲库内容发生变化，UI 据此重新拉取列表。
    LibraryChanged { total: u64 },
    /// 当前播放曲目发生变化。
    TrackChanged(TrackId),
    /// 播放进度或状态更新。
    PlaybackProgress(PlaybackSnapshot),
    /// 播放状态发生变化。
    PlaybackStatusChanged(PlaybackStatus),
    /// 当前曲目自然播放结束（不包含用户主动停止）。
    PlaybackEnded,
    /// 系统托盘请求，由 UI 线程处理。
    TrayCommand(TrayCommand),
    /// 全局快捷键按下，由 UI 线程处理。
    HotkeyPressed(HotkeyAction),
    /// 全局快捷键无法注册；配置仍保留，由 UI 显示失败原因。
    HotkeyRegistrationFailed {
        action: HotkeyAction,
        binding: String,
        reason: String,
    },
    /// Actor 已处理一次带请求 ID 的 Seek。
    PlaybackSeekCompleted {
        request_id: u64,
        position: Duration,
        succeeded: bool,
    },
    /// 单条曲目无法解析，仅用于诊断面板。
    TrackRejected {
        path: PathBuf,
        reason: String,
        at: Timestamp,
    },
}

pub type EventSender = Sender<AppEvent>;
pub type EventReceiver = Receiver<AppEvent>;

pub(crate) struct Throttled {
    last_sent: Option<Instant>,
    interval: Duration,
}

impl Throttled {
    pub(crate) fn new(interval_ms: u64) -> Self {
        Self {
            last_sent: None,
            interval: Duration::from_millis(interval_ms),
        }
    }

    pub(crate) fn try_send(&mut self) -> bool {
        let now = Instant::now();
        if self
            .last_sent
            .is_some_and(|last_sent| now.saturating_duration_since(last_sent) < self.interval)
        {
            return false;
        }

        self.last_sent = Some(now);
        true
    }
}

/// 创建一条新的总线。
pub fn channel() -> (EventSender, EventReceiver) {
    unbounded()
}

/// 发送事件。接收端已销毁时静默丢弃——应用正在退出，不值得记日志。
pub fn emit(sender: &EventSender, event: AppEvent) {
    let _ = sender.send(event);
}
