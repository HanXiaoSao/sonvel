//! 进程内事件总线。
//!
//! 后台线程（扫描、播放、文件监听）只通过这里把结果交给 UI 线程，
//! **不允许**后台线程持有 `Entity` / `Window`，也不允许 UI 在 `render` 里阻塞等待。
//!
//! 通道使用有界队列（100 条）：高频进度由生产端节流，队列满时优先丢弃旧进度，
//! 避免事件无上限积压导致内存增长。UI 端按帧限制消费数量。

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use std::sync::atomic::{AtomicU64, Ordering};

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};

use crate::base::config::HotkeyAction;

#[derive(Debug)]
pub enum PlayerCommand {
    Play {
        session: PlaybackSessionId,
        path: PathBuf,
    },
    Pause {
        session: PlaybackSessionId,
    },
    Resume {
        session: PlaybackSessionId,
    },
    Stop,
    SetVolume(f32),
    Seek {
        session: PlaybackSessionId,
        position: Duration,
        request_id: Option<u64>,
    },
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

/// UI 发起的一次播放会话。同一曲目重播也换号；0 表示无会话。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct PlaybackSessionId(u64);

impl PlaybackSessionId {
    pub(crate) const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }
    pub const fn raw(self) -> u64 {
        self.0
    }
    pub const fn is_some(self) -> bool {
        self.0 != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackSnapshot {
    pub status: PlaybackStatus,
    pub position: std::time::Duration,
    pub volume: f32,
    pub session: PlaybackSessionId,
    /// Actor 发布的顺序号；旧帧即使同一会话迟到也不能回滚刚 Seek 的位置。
    pub revision: u64,
}

impl Default for PlaybackSnapshot {
    fn default() -> Self {
        Self {
            status: PlaybackStatus::Stopped,
            position: std::time::Duration::ZERO,
            volume: 1.0,
            session: PlaybackSessionId::default(),
            revision: 0,
        }
    }
}

/// 后台 → UI 的唯一事件枚举。
///
/// 只保留**确有消费端**的事件：曾经有 `ScanStarted` / `ScanProgress` / `ScanFinished` /
/// `TrackChanged` / `TrackRejected`，但 UI 从未消费，属于纯空转，已删除。
/// 扫描进度目前不做界面展示，需要时再加，不要先建通道再找用途。
#[derive(Debug, Clone, PartialEq)]
pub enum AppEvent {
    /// 曲库内容发生变化，UI 据此重新拉取列表。
    LibraryChanged { total: u64 },
    /// 播放进度或状态更新。
    PlaybackProgress(PlaybackSnapshot),
    /// 播放状态发生变化。
    PlaybackStatusChanged {
        session: PlaybackSessionId,
        revision: u64,
        status: PlaybackStatus,
    },
    /// 当前曲目自然播放结束（不包含用户主动停止）。
    PlaybackEnded { session: PlaybackSessionId },
    /// 播放失败：UI 据此给出可读提示，而不是静默回到 Stopped。
    PlaybackFailed {
        session: PlaybackSessionId,
        path: PathBuf,
        reason: String,
    },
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
        session: PlaybackSessionId,
        revision: u64,
        request_id: u64,
        position: Duration,
        succeeded: bool,
    },
    /// 扫描整体失败（目录不可读、数据库错误等）。
    ScanFailed { reason: String },
}

/// 双通道：关键事件无界（不丢、不阻塞），进度事件有界（可丢、可溢出）。
///
/// 分类是**发送时**决定的，接收端不需要再判断优先级——关键事件永远优先被消费。
/// 通道里真正流动的元素：**发送时**打上的全局序号 + 事件本身。
type PostedEvent = (u64, AppEvent);

/// 全局发送序号：两条通道合并后按它恢复真实到达顺序。
static POSTED_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
pub struct EventReceiver {
    critical: Receiver<PostedEvent>,
    progress: Receiver<PostedEvent>,
}

impl EventReceiver {
    /// 按优先级取一批事件：先取关键事件，再补进度事件。
    ///
    /// 关键事件通道无界，`try_iter` 一次就能拿空，不存在"关键事件被进度事件挤住"。
    pub fn drain(&self, max: usize) -> Vec<AppEvent> {
        if max == 0 {
            return Vec::new();
        }

        // 关键事件必取：它无界，但单帧只取 max 条（取不完的留在通道里，下次继续）。
        let mut merged: Vec<PostedEvent> = self.critical.try_iter().take(max).collect();
        let budget = max - merged.len();
        if budget > 0 {
            merged.extend(self.progress.try_iter().take(budget));
        }

        // 两通道分开排队，靠序号归并回真实先后顺序：
        // 否则「先发的进度」会排在「后发的关键事件」之后，UI 可能被旧进度覆盖。
        merged.sort_unstable_by_key(|(seq, _)| *seq);
        merged.into_iter().map(|(_, event)| event).collect()
    }
}

/// 发送端分别持有两条通道。
#[derive(Clone)]
pub struct EventSender {
    critical: Sender<PostedEvent>,
    progress: Sender<PostedEvent>,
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

/// 创建事件总线。
///
/// - 关键事件：无界通道，后台线程永不阻塞，也不会丢；
/// - 进度事件：有界 100 条，满了直接丢——下一帧一定有新值。
pub fn channel() -> (EventSender, EventReceiver) {
    let (critical_tx, critical_rx) = unbounded();
    let (progress_tx, progress_rx) = bounded(100);
    (
        EventSender {
            critical: critical_tx,
            progress: progress_tx,
        },
        EventReceiver {
            critical: critical_rx,
            progress: progress_rx,
        },
    )
}

fn is_low_value(event: &AppEvent) -> bool {
    matches!(event, AppEvent::PlaybackProgress(_))
}

/// 发送事件。**全程不阻塞后台线程。**
///
/// 两类事件走两条通道，边界在发送时划清（并在发送时打上全局序号）：
/// - 进度事件（`PlaybackProgress`）走**有界**通道，满了就丢，
///   因为下一帧必然会有更新值，旧值没有保留价值；
/// - 关键事件（切歌、状态变化、播放结束、失败、Seek 完成等）走**无界**通道，
///   既不阻塞也不会被丢弃，UI 状态永远能对齐。
///
/// 消费端按序号归并两条通道，因此「先后顺序」与单通道时完全一致。
///
/// 为什么不用「有界 + 满载腾挪」：那种做法要么阻塞（死锁风险），要么在极端竞争下
/// 仍然丢关键事件。无界通道消除了权衡——关键事件数量天然很少（每秒个位数），
/// 不构成内存风险；真正的高频数据（进度）仍然被有界队列兜住。
pub fn emit(sender: &EventSender, event: AppEvent) {
    let seq = POSTED_SEQ.fetch_add(1, Ordering::Relaxed);

    if is_low_value(&event) {
        // 满了直接丢：try_send 不阻塞。
        let _ = sender.progress.try_send((seq, event));
        return;
    }

    // 无界 send 不会阻塞；只有接收端已销毁（应用退出）时才会失败，忽略即可。
    if sender.critical.send((seq, event)).is_err() {
        tracing::debug!("event bus closed, dropping critical event during shutdown");
    }
}
