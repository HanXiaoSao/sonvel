//! 播放编排。
//!
//! 由 `ui/app.rs` 物理搬迁而来：这里是「决定播什么、怎么播」的全部逻辑，
//! 与布局代码分离。`PlaybackWiring` 把 6 个句柄打成一个 `Clone` 的小结构，
//! 让各调用点不必逐个传参；`Root` 的三个播放方法也放在本文件，
//! 因为它们和这些自由函数属于同一个关注点。

use std::time::Duration;

use gpui_kit::{App, Entity};

use crate::base::bus::{PlaybackStatus, PlayerCommand};
use crate::base::config::HotkeyAction;
use crate::base::id::TrackId;
use crate::domain::track::TrackSummary;
use crate::ui::components::now_playing::request_cover_load;
use crate::ui::components::player_bar::PlayerBarState;
use crate::ui::components::progress_bar::ProgressBarState;
use crate::ui::state::{NowPlayingState, PlayMode, UiState};

/// UI 线程发送播放命令的最长等待时间；Actor 卡顿时宁可报错也不冻结界面。
pub(crate) const PLAYER_COMMAND_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(50);

/// 播放编排需要的全部句柄。
///
/// 之前这 6 个句柄在 9 个自由函数里逐个传递（7~10 个参数），每个调用点都要重复
/// 一遍 `self.context.ui.clone()` 之类的样板；打包成一个 `Clone` 的小结构后，
/// 调用点只需要 `&wiring`，`'static` 闭包也能直接持有它。
#[derive(Clone)]
pub(crate) struct PlaybackWiring {
    pub(crate) ui: Entity<UiState>,
    pub(crate) bar: Entity<PlayerBarState>,
    pub(crate) now_playing: Entity<NowPlayingState>,
    pub(crate) library: std::sync::Arc<crate::application::LibraryService>,
    pub(crate) commands: crossbeam_channel::Sender<PlayerCommand>,
    pub(crate) progress: Entity<ProgressBarState>,
}

/// 传输控制动作：托盘菜单与全局快捷键共用同一套执行逻辑。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TransportAction {
    TogglePlayback,
    Previous,
    Next,
    SeekForward,
    SeekBackward,
    VolumeUp,
    VolumeDown,
}

/// 把全局快捷键的动作映射成统一的传输动作。
pub(crate) fn transport_action(action: HotkeyAction) -> TransportAction {
    match action {
        HotkeyAction::PlayPause => TransportAction::TogglePlayback,
        HotkeyAction::Prev => TransportAction::Previous,
        HotkeyAction::Next => TransportAction::Next,
        HotkeyAction::SeekForward => TransportAction::SeekForward,
        HotkeyAction::SeekBackward => TransportAction::SeekBackward,
        HotkeyAction::VolumeUp => TransportAction::VolumeUp,
        HotkeyAction::VolumeDown => TransportAction::VolumeDown,
    }
}

pub(crate) fn toggle_playback(wiring: &PlaybackWiring, app: &mut App) {
    // 没有音频设备时只提示，不发指令，也不改变界面状态。
    if wiring.ui.read(app).playback_unavailable().is_some() {
        wiring
            .ui
            .update(app, |state, cx| state.notify_playback_unavailable(cx));
        return;
    }

    let command = match wiring.bar.read(app).snapshot().status {
        PlaybackStatus::Playing => Some(PlayerCommand::Pause),
        PlaybackStatus::Paused => Some(PlayerCommand::Resume),
        PlaybackStatus::Loading => None,
        PlaybackStatus::Stopped | PlaybackStatus::Error => None,
    };
    if let Some(command) = command {
        if let Err(error) = wiring
            .commands
            .send_timeout(command, PLAYER_COMMAND_TIMEOUT)
        {
            tracing::error!(error = %error, "failed to send playback toggle command");
        }
    } else if let Some(id) = wiring.ui.read(app).current_track_id {
        request_track_play(wiring, id, false, app);
    }
}

pub(crate) fn previous_track(wiring: &PlaybackWiring, app: &mut App) {
    let play_mode = wiring.ui.read(app).play_mode();
    if play_mode == PlayMode::LoopOne {
        replay_current_track(wiring, app);
        return;
    }

    if play_mode == PlayMode::Shuffle {
        let id = wiring
            .ui
            .update(app, |state, _| state.request_previous_track());
        if let Some(id) = id {
            request_track_play(wiring, id, false, app);
        }
        return;
    }

    // 播放超过 3 秒时，「上一首」先回到本曲开头，符合常见播放器习惯。
    if wiring.bar.read(app).snapshot().position > Duration::from_secs(3) {
        send_seek_from_control(wiring, Duration::ZERO, app);
    } else {
        let id = wiring
            .ui
            .update(app, |state, _| state.request_previous_track());
        if let Some(id) = id {
            request_track_play(wiring, id, false, app);
        }
    }
}

pub(crate) fn next_track(wiring: &PlaybackWiring, app: &mut App) {
    if wiring.ui.read(app).play_mode() == PlayMode::LoopOne {
        replay_current_track(wiring, app);
        return;
    }

    let id = wiring
        .ui
        .update(app, |state, cx| state.request_next_track(false, cx));
    if let Some(id) = id {
        request_track_play(wiring, id, true, app);
    }
}

// 播放请求要同时更新 UI 状态、播放条、正在播放面板与服务，属于组合根函数。
pub(crate) fn request_track_play(
    wiring: &PlaybackWiring,
    id: TrackId,
    record_history: bool,
    app: &mut App,
) {
    request_track_play_from(wiring, id, None, record_history, app);
}

/// 从指定位置开始播放（断点续播）。`start` 为 `None` 时等同 [`request_track_play`]。
pub(crate) fn request_track_play_from(
    wiring: &PlaybackWiring,
    id: TrackId,
    start: Option<Duration>,
    record_history: bool,
    app: &mut App,
) {
    if wiring.ui.read(app).playback_unavailable().is_some() {
        wiring
            .ui
            .update(app, |state, cx| state.notify_playback_unavailable(cx));
        return;
    }

    // 每次请求都登记代次：下面可能要异步补全曲目信息，回来时先确认
    // 用户没有在等待期间又点了别的歌，否则会出现「先点的后播」。
    let intent = wiring.ui.update(app, |state, _| state.begin_play_intent());

    // 三级查找：列表窗口 → 播放队列 → 数据库。
    // 队列里的曲目可能早已滑出 600 条窗口，但队列本身持有完整摘要，
    // 直接取用即可，不需要为了一次点击跑一趟 SQL。
    if let Some(track) = wiring.ui.read(app).track_summary(id) {
        start_track_play_from(wiring, id, track, intent, record_history, start, app);
        return;
    }

    // 内存里确实没有（典型场景：搜索把当前曲目过滤出了列表）。
    // 回数据库取一次读模型再播，绝不静默丢弃用户的播放请求。
    let wiring = wiring.clone();
    let background_executor = app.background_executor().clone();
    app.spawn(async move |cx| {
        let fetch_library = wiring.library.clone();
        let summary = background_executor
            .spawn(async move { fetch_library.get_track_summary(id) })
            .await;
        match summary {
            Ok(track) => cx.update(|app| {
                start_track_play_from(&wiring, id, track, intent, record_history, start, app)
            }),
            Err(error) => {
                tracing::warn!(
                    track_id = id.raw(),
                    error = %error,
                    "cannot resolve track for playback"
                );
            }
        }
    })
    .detach();
}

/// 真正落地一次播放：曲目摘要已经确定，之后只剩「取路径 → 发指令」。
/// 带起始位置的播放：在 `Play` 之后紧跟一条 `Seek`。
/// 两条命令在同一个异步块里顺序发送，Actor 按 channel 顺序处理，
/// 因此 Seek 一定发生在 Play 完成之后——这是断点续播的基础。
fn start_track_play_from(
    wiring: &PlaybackWiring,
    id: TrackId,
    track: TrackSummary,
    intent: u64,
    record_history: bool,
    start: Option<Duration>,
    app: &mut App,
) {
    // 异步补全返回时用户可能已经发起了新的播放意图：代次不一致就整单丢弃。
    if !wiring.ui.read(app).is_current_play_intent(intent) {
        return;
    }

    let generation = wiring.ui.update(app, |state, cx| {
        state.on_track_changed(id, record_history, cx)
    });

    let cover_generation = wiring.now_playing.update(app, |state, cx| {
        state.begin_track(id, track.title.clone(), track.artist.clone(), cx)
    });
    request_cover_load(
        wiring.now_playing.clone(),
        wiring.library.clone(),
        id,
        cover_generation,
        app.svg_renderer(),
        app.background_executor().clone(),
        app,
    );

    wiring
        .bar
        .update(app, |state, cx| state.set_current_track(track, cx));

    // 音质标签只在播放条显示：异步查一次，回来时确认仍是这首（generation），
    // 避免快速切歌把上一首的标签贴到新歌上。
    {
        let bar = wiring.bar.clone();
        let library = wiring.library.clone();
        let executor = app.background_executor().clone();
        app.spawn(async move |cx| {
            let tier = executor
                .spawn(async move { library.quality_tier(id) })
                .await
                .ok()
                .flatten();
            bar.update(cx, |state, cx| state.set_quality(id, tier, cx));
        })
        .detach();
    }

    let ui = wiring.ui.clone();
    let library = wiring.library.clone();
    let commands = wiring.commands.clone();
    let background_executor = app.background_executor().clone();
    app.spawn(async move |cx| {
        let path = match background_executor
            .spawn(async move { library.get_track_path(id) })
            .await
        {
            Ok(path) => path,
            Err(error) => {
                tracing::error!(
                    track_id = id.raw(),
                    error = %error,
                    "failed to resolve track path"
                );
                return;
            }
        };

        if !ui.update(cx, |state, _| state.is_current_play_request(id, generation)) {
            return;
        }

        match commands.send_timeout(PlayerCommand::Play(path), PLAYER_COMMAND_TIMEOUT) {
            Ok(()) => {
                ui.update(cx, |state, _| state.mark_playback_started(id, generation));
                // 断点续播：紧跟 Play 发送 Seek，Actor 按 channel 顺序处理。
                if let Some(position) = start
                    && !position.is_zero()
                    && let Err(error) =
                        commands.send_timeout(PlayerCommand::Seek(position), PLAYER_COMMAND_TIMEOUT)
                {
                    tracing::warn!(error = %error, "failed to send resume seek");
                }
            }
            Err(error) => {
                tracing::error!(
                    track_id = id.raw(),
                    error = %error,
                    "failed to send track to player actor"
                );
            }
        }
    })
    .detach();
}

pub(crate) fn send_seek_command(
    wiring: &PlaybackWiring,
    position: Duration,
    request_id: u64,
    app: &mut App,
) {
    wiring
        .ui
        .update(app, |state, _| state.prepare_manual_seek(request_id));
    match wiring.commands.send_timeout(
        PlayerCommand::SeekWithId {
            position,
            request_id,
        },
        PLAYER_COMMAND_TIMEOUT,
    ) {
        Ok(()) => {}
        Err(error) => {
            wiring
                .progress
                .update(app, |state, cx| state.cancel_seek(request_id, cx));
            wiring.ui.update(app, |state, _| {
                state.complete_manual_seek(request_id, false)
            });
            tracing::error!(error = %error, "failed to send playback seek command");
        }
    }
}

fn replay_current_track(wiring: &PlaybackWiring, app: &mut App) {
    let status = wiring.bar.read(app).snapshot().status;
    if status == PlaybackStatus::Stopped {
        if let Some(id) = wiring.ui.read(app).current_track_id {
            request_track_play(wiring, id, false, app);
        }
        return;
    }

    send_seek_from_control(wiring, Duration::ZERO, app);
    if status == PlaybackStatus::Paused
        && let Err(error) = wiring
            .commands
            .send_timeout(PlayerCommand::Resume, PLAYER_COMMAND_TIMEOUT)
    {
        tracing::error!(
            error = %error,
            "failed to resume playback after single-track restart"
        );
    }
}

pub(crate) fn send_seek_from_control(wiring: &PlaybackWiring, position: Duration, app: &mut App) {
    // 没有音频输出时直接返回：进度条拖动不应产生「发送失败」日志。
    if wiring.ui.read(app).playback_unavailable().is_some() {
        return;
    }

    let request_id = wiring
        .progress
        .update(app, |state, cx| state.begin_seek(position, cx));
    send_seek_command(wiring, position, request_id, app);
}

/// `mm:ss` 时间文本，供快捷键浮层使用。
fn format_clock(duration: Duration) -> String {
    let seconds = duration.as_secs();
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

/// 托盘菜单与全局快捷键的**唯一**执行入口。
///
/// 两个来源只需要 `PlaybackWiring` 与「窗口是否聚焦」（决定是否弹浮层），
/// 不需要整个 `Root`——所以 `Root` 的字段可以保持私有。
pub(crate) fn apply_transport(
    wiring: &PlaybackWiring,
    window_focused: bool,
    action: TransportAction,
    app: &mut App,
) {
    match action {
        TransportAction::TogglePlayback => toggle_playback(wiring, app),
        TransportAction::Previous => previous_track(wiring, app),
        TransportAction::Next => next_track(wiring, app),
        TransportAction::SeekForward | TransportAction::SeekBackward => {
            let snapshot = wiring.bar.read(app).snapshot();
            let duration = wiring.bar.read(app).current_track_duration();
            if duration.is_zero() {
                return;
            }
            let step = Duration::from_secs(5);
            let target = if action == TransportAction::SeekForward {
                snapshot.position.saturating_add(step).min(duration)
            } else {
                snapshot.position.saturating_sub(step)
            };
            send_seek_from_control(wiring, target, app);
            if window_focused {
                let message = format!("{} / {}", format_clock(target), format_clock(duration));
                wiring
                    .ui
                    .update(app, |state, cx| state.show_osd(message, cx));
            }
        }
        TransportAction::VolumeUp | TransportAction::VolumeDown => {
            let volume = wiring.bar.read(app).snapshot().volume;
            let volume = if action == TransportAction::VolumeUp {
                (volume + 0.1).min(1.0)
            } else {
                (volume - 0.1).max(0.0)
            };
            if let Err(error) = wiring
                .commands
                .send_timeout(PlayerCommand::SetVolume(volume), PLAYER_COMMAND_TIMEOUT)
            {
                tracing::error!(error = %error, "failed to send playback volume command");
            }
            if window_focused {
                let percent = (volume * 100.0).round() as i32;
                let message = if percent == 0 {
                    "静音".to_owned()
                } else {
                    format!("音量 {percent}%")
                };
                wiring
                    .ui
                    .update(app, |state, cx| state.show_osd(message, cx));
            }
        }
    }
}
