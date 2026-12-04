//! 进程内事件总线。
//!
//! 后台线程（扫描、播放、文件监听）只通过这里把结果交给 UI 线程，
//! **不允许**后台线程持有 `Entity` / `Window`，也不允许 UI 在 `render` 里阻塞等待。
//!
//! 通道使用有界队列（100 条）：高频进度由生产端节流，队列满时优先丢弃旧进度，
//! 避免事件无上限积压导致内存增长。UI 端按帧限制消费数量。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, SendTimeoutError, Sender, TrySendError, bounded};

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
    /// 后台试注册候选全局热键；结果通过 response 返回，不改动当前生效配置。
    ProbeBindings {
        app_bindings: HashMap<HotkeyAction, String>,
        global_bindings: HashMap<HotkeyAction, String>,
        response: Sender<Result<(), String>>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaybackStatus {
    #[default]
    Stopped,
    /// 已收到播放请求，正在打开/解码音频。
    Loading,
    Playing,
    Paused,
    /// 播放失败（文件损坏、设备不可用等）；与用户主动 Stop 区分。
    Error,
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
    /// 播放失败：UI 据此给出可读提示，而不是静默回到 Stopped。
    PlaybackFailed { path: PathBuf, reason: String },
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
    /// 扫描整体失败（目录不可读、数据库错误等）。
    ScanFailed { reason: String },
    /// 单条曲目无法解析，仅用于诊断面板。
    TrackRejected {
        path: PathBuf,
        reason: String,
        at: Timestamp,
    },
}

pub type EventReceiver = Arc<Receiver<AppEvent>>;

/// 发送端持有接收端的共享引用，便于队列满时丢弃最旧的进度事件。
#[derive(Clone)]
pub struct EventSender {
    sender: Sender<AppEvent>,
    receiver: Arc<Receiver<AppEvent>>,
}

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

/// 创建一条有界总线（最多 100 条待处理事件）。
pub fn channel() -> (EventSender, EventReceiver) {
    let (sender, receiver) = bounded(100);
    let receiver = Arc::new(receiver);
    (
        EventSender {
            sender,
            receiver: receiver.clone(),
        },
        receiver,
    )
}

fn is_low_value(event: &AppEvent) -> bool {
    matches!(
        event,
        AppEvent::ScanProgress { .. } | AppEvent::PlaybackProgress(_)
    )
}

/// 发送事件。
///
/// 队列满时的策略按事件价值区分：
/// - **进度事件**（扫描 / 播放进度）直接丢弃：下一帧会有更新值，旧值无保留价值；
/// - **关键事件**（切歌、状态变化、播放结束、失败等）先尝试腾出一个低价值槽位，
///   再用有限等待发送，避免"高负载下静默丢失状态"导致 UI 与引擎不同步。
pub fn emit(sender: &EventSender, event: AppEvent) {
    match sender.sender.try_send(event) {
        Ok(()) => {}
        Err(TrySendError::Disconnected(_)) => {}
        Err(TrySendError::Full(event)) => {
            if is_low_value(&event) {
                return;
            }
            // 尝试移除并丢弃一条进度事件；若取到的是关键事件则原样放回。
            if let Ok(old) = sender.receiver.try_recv()
                && !is_low_value(&old)
            {
                let _ = sender.sender.send(old);
            }
            // 关键事件最多等待 100ms；正常情况下 UI 每帧都会消费，不会走到超时。
            if let Err(SendTimeoutError::Timeout(event)) = sender
                .sender
                .send_timeout(event, Duration::from_millis(100))
            {
                tracing::warn!(?event, "event bus saturated, dropping critical event");
            }
        }
    }
}
