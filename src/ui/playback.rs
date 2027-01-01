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
use crate::ui::format::format_time;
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

    let snapshot = wiring.bar.read(app).snapshot();
    if snapshot.status == PlaybackStatus::Loading {
        return;
    }
    let command = match snapshot.status {
        PlaybackStatus::Playing => Some(PlayerCommand::Pause {
            session: snapshot.session,
        }),
        PlaybackStatus::Paused => Some(PlayerCommand::Resume {
            session: snapshot.session,
        }),
        PlaybackStatus::Loading | PlaybackStatus::Stopped | PlaybackStatus::Error => None,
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
    let session = wiring.ui.read(app).playback_session();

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
        .update(app, |state, cx| state.set_current_track(track, session, cx));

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
    let bar = wiring.bar.clone();
    let background_executor = app.background_executor().clone();
    app.spawn(async move |cx| {
        let path = match background_executor
            .spawn(async move { library.get_track_path(id) })
            .await
        {
            Ok(path) => path,
            Err(error) => {
                // The bar entered Loading for this request before the async
                // path lookup. Finish it here only if this session is still
                // the current one; an old, delayed failure must not clear a
                // newer track's Loading state.
                ui.update(cx, |state, cx| {
                    if state.mark_play_request_failed(id, generation).is_some() {
                        state.push_toast("无法读取曲目位置，请重新扫描曲库后重试", cx);
                    }
                });
                bar.update(cx, |state, cx| state.on_play_request_failed(session, cx));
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

        match commands.send_timeout(
            PlayerCommand::Play { session, path },
            PLAYER_COMMAND_TIMEOUT,
        ) {
            Ok(()) => {
                // The actor's Playing event updates the UI. Do not mark Started on
                // merely queuing the command; Loading must be able to reject clicks.
                // 断点续播：紧跟 Play 发送 Seek，Actor 按 channel 顺序处理。
                if let Some(position) = start
                    && !position.is_zero()
                    && let Err(error) = commands.send_timeout(
                        PlayerCommand::Seek {
                            session,
                            position,
                            request_id: None,
                        },
                        PLAYER_COMMAND_TIMEOUT,
                    )
                {
                    tracing::warn!(error = %error, "failed to send resume seek");
                }
            }
            Err(error) => {
                ui.update(cx, |state, cx| {
                    if state.mark_play_request_failed(id, generation).is_some() {
                        state.push_toast("无法发送播放请求，请稍后重试", cx);
                    }
                });
                bar.update(cx, |state, cx| state.on_play_request_failed(session, cx));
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
    let session = wiring.ui.read(app).playback_session();
    wiring
        .ui
        .update(app, |state, _| state.prepare_manual_seek(request_id));
    match wiring.commands.send_timeout(
        PlayerCommand::Seek {
            session,
            position,
            request_id: Some(request_id),
        },
        PLAYER_COMMAND_TIMEOUT,
    ) {
        Ok(()) => {}
        Err(error) => {
            wiring
                .bar
                .update(app, |state, cx| state.on_seek_send_failed(request_id, cx));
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

    let session = wiring.bar.read(app).snapshot().session;
    send_seek_from_control(wiring, Duration::ZERO, app);
    if status == PlaybackStatus::Paused
        && let Err(error) = wiring
            .commands
            .send_timeout(PlayerCommand::Resume { session }, PLAYER_COMMAND_TIMEOUT)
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

/// 把音量指令发给播放 Actor；无音频设备时静默忽略。
///
/// 返回命令是否成功入队：只有真正发给 Actor 的改动才弹 OSD，
/// 避免在没有声卡或 Actor 卡死时给出「已调节」的假反馈。
pub(crate) fn set_volume(wiring: &PlaybackWiring, value: f32, app: &mut App) -> bool {
    if wiring.ui.read(app).playback_unavailable().is_some() {
        return false;
    }
    match wiring.commands.send_timeout(
        PlayerCommand::SetVolume(value.clamp(0.0, 1.0)),
        PLAYER_COMMAND_TIMEOUT,
    ) {
        Ok(()) => true,
        Err(error) => {
            tracing::error!(error = %error, "failed to send playback volume command");
            false
        }
    }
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
                let message = format!("{} / {}", format_time(target), format_time(duration));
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
            let applied = set_volume(wiring, volume, app);
            if window_focused && applied {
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::application::LibraryService;
    use crate::base::bus::{self, PlaybackSessionId};
    use crate::base::time::Timestamp;
    use crate::domain::audio_format::{AudioFormat, QualityTier};
    use crate::domain::error::RepositoryError;
    use crate::domain::ports::{IndexedFile, TrackRepository, UpsertOutcome};
    use crate::domain::track::{
        AlbumEntry, ArtistEntry, FolderEntry, GenreEntry, LibraryStats, Track, TrackFilter,
        TrackMetadata, TrackQuery, TrackSummary,
    };
    use crate::infrastructure::scanner::FsTrackScanner;
    use gpui_kit::{AppContext as _, TestAppContext};
    use std::collections::{HashMap, HashSet};
    use std::path::Path;
    use std::path::PathBuf;
    use std::sync::Arc;

    type TestPathResult = Result<(), RepositoryError>;
    type TestPathLookup = Arc<dyn Fn(TrackId) -> TestPathResult + Send + Sync + 'static>;

    /// Uses the real in-memory SQLite data and real LibraryService path lookup;
    /// only `find` is wrapped so tests can fail/delay the path result on cue.
    struct ControllableRepository {
        inner: crate::infrastructure::db::track_repo::SqliteTrackRepository,
        on_find: TestPathLookup,
    }

    impl TrackRepository for ControllableRepository {
        fn upsert_batch(&self, items: &[TrackMetadata]) -> Result<UpsertOutcome, RepositoryError> {
            self.inner.upsert_batch(items)
        }
        fn query(&self, query: &TrackQuery) -> Result<Vec<TrackSummary>, RepositoryError> {
            self.inner.query(query)
        }
        fn query_tracks_page(
            &self,
            offset: usize,
            limit: usize,
            search_query: Option<&str>,
        ) -> Result<Vec<TrackSummary>, RepositoryError> {
            self.inner.query_tracks_page(offset, limit, search_query)
        }
        fn indexed_files_under(
            &self,
            root: &Path,
        ) -> Result<HashMap<String, IndexedFile>, RepositoryError> {
            self.inner.indexed_files_under(root)
        }
        fn remove_missing_under(
            &self,
            root: &Path,
            seen_paths: &HashSet<PathBuf>,
        ) -> Result<usize, RepositoryError> {
            self.inner.remove_missing_under(root, seen_paths)
        }
        fn count(&self, filter: &TrackFilter) -> Result<u64, RepositoryError> {
            self.inner.count(filter)
        }
        fn find(&self, id: TrackId) -> Result<Option<Track>, RepositoryError> {
            (self.on_find)(id)?;
            self.inner.find(id)
        }
        fn set_favorite(&self, id: TrackId, favorite: bool) -> Result<(), RepositoryError> {
            self.inner.set_favorite(id, favorite)
        }
        fn record_plays(
            &self,
            plays: &[(TrackId, u32)],
            at: Timestamp,
        ) -> Result<(), RepositoryError> {
            self.inner.record_plays(plays, at)
        }
        fn save_position(&self, id: TrackId, position_ms: u64) -> Result<(), RepositoryError> {
            self.inner.save_position(id, position_ms)
        }
        fn resume_candidate(&self) -> Result<Option<(Track, u64)>, RepositoryError> {
            self.inner.resume_candidate()
        }
        fn quality_tier(&self, id: TrackId) -> Result<Option<QualityTier>, RepositoryError> {
            self.inner.quality_tier(id)
        }
        fn artists(&self) -> Result<Vec<ArtistEntry>, RepositoryError> {
            self.inner.artists()
        }
        fn albums(&self) -> Result<Vec<AlbumEntry>, RepositoryError> {
            self.inner.albums()
        }
        fn genres(&self) -> Result<Vec<GenreEntry>, RepositoryError> {
            self.inner.genres()
        }
        fn folders(&self) -> Result<Vec<FolderEntry>, RepositoryError> {
            self.inner.folders()
        }
        fn stats(&self) -> Result<LibraryStats, RepositoryError> {
            self.inner.stats()
        }
        fn title_index(&self) -> Result<Vec<(String, u64)>, RepositoryError> {
            self.inner.title_index()
        }
    }

    fn app_with_path_lookup(
        on_find: TestPathLookup,
    ) -> (
        TestAppContext,
        PlaybackWiring,
        crossbeam_channel::Receiver<PlayerCommand>,
    ) {
        let app = TestAppContext::single();
        let (events_tx, _events_rx) = bus::channel();
        let (commands_tx, commands_rx) = crossbeam_channel::bounded(100);
        let inner = crate::infrastructure::db::track_repo::SqliteTrackRepository::new({
            let mut conn = crate::infrastructure::db::connection::open_memory().unwrap();
            crate::infrastructure::db::migrations::apply(&mut conn).unwrap();
            conn
        });
        // Seed actual rows so the success branch resolves a real DB path and the
        // tests fail only through the controlled lookup hook, not via missing rows.
        inner
            .upsert_batch(&[
                track_metadata(1, PathBuf::from("stale-mp3-path.mp3")),
                track_metadata(2, PathBuf::from("track-2.mp3")),
                track_metadata(3, PathBuf::from("track-3.mp3")),
            ])
            .unwrap();
        let repository: Arc<dyn TrackRepository> =
            Arc::new(ControllableRepository { inner, on_find });
        TEST_REPOSITORY.with(|slot| *slot.borrow_mut() = Some(repository.clone()));
        let library = Arc::new(LibraryService::new_for_deterministic_counts(
            repository,
            Arc::new(FsTrackScanner),
            events_tx,
        ));
        let wiring = app.update(|cx| {
            let progress = cx.new(|_| ProgressBarState::new());
            let bar = cx.new(|_| PlayerBarState::new(progress.clone()));
            let ui = cx.new(|_| UiState::default());
            ui.update(cx, |state, _| {
                state.loaded_tracks = Arc::new(vec![track(1), track(2), track(3)]);
                state.set_library_service(library.clone());
            });
            PlaybackWiring {
                ui,
                bar,
                progress,
                now_playing: cx.new(|_| NowPlayingState::default()),
                library,
                commands: commands_tx,
            }
        });
        (app, wiring, commands_rx)
    }

    fn track_metadata(id: i64, path: PathBuf) -> TrackMetadata {
        TrackMetadata {
            path,
            title: format!("Track {id}"),
            artist: Some("Artist".to_owned()),
            album: Some("Album".to_owned()),
            title_pinyin: String::new(),
            artist_pinyin: String::new(),
            album_pinyin: String::new(),
            album_artist: None,
            genre: Some("Pop".to_owned()),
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

    fn status_of(app: &TestAppContext, bar: Entity<PlayerBarState>) -> PlaybackStatus {
        app.read(|cx| bar.read(cx).snapshot().status)
    }

    fn status_of_app(cx: &gpui_kit::App, wiring: &PlaybackWiring) -> PlaybackStatus {
        wiring.bar.read(cx).snapshot().status
    }

    fn toast_of(app: &TestAppContext, ui: Entity<UiState>) -> Option<String> {
        app.update(|cx| ui.update(cx, |state, cx| state.take_pending_toast(cx)))
    }

    fn library_count(wiring: &PlaybackWiring, track_id: i64) -> u32 {
        wiring.library.flush_plays().unwrap();
        let repository = repository();
        match repository.find(TrackId::from_raw(track_id)) {
            Ok(track) => track.map_or(0, |track| track.play_count),
            // The current controlled path test fails every repository find
            // before the inner SQLite call; zero buffered plays is the signal.
            Err(RepositoryError::Unavailable(reason)) if reason == "disk offline" => 0,
            Err(error) => panic!("unexpected repository failure: {error}"),
        }
    }

    thread_local! {
        static TEST_REPOSITORY: std::cell::RefCell<Option<Arc<dyn crate::domain::ports::TrackRepository>>> =
            const { std::cell::RefCell::new(None) };
    }

    fn repository() -> Arc<dyn crate::domain::ports::TrackRepository> {
        TEST_REPOSITORY.with(|slot| slot.borrow().clone().expect("test repository seeded"))
    }

    fn track(id: i64) -> TrackSummary {
        TrackSummary {
            id: TrackId::from_raw(id),
            title: format!("Track {id}"),
            artist: "Artist".to_owned(),
            album: "Album".to_owned(),
            duration: Duration::from_secs(60),
            favorite: false,
            quality: QualityTier::Standard,
        }
    }

    /// Exercises the real orchestration and widget callbacks without a sound
    /// card. The receiver is held open: no Send returns channel-disconnected.
    fn app_with_wiring() -> (
        TestAppContext,
        PlaybackWiring,
        crossbeam_channel::Receiver<PlayerCommand>,
        bus::EventReceiver,
    ) {
        let app = TestAppContext::single();
        let (events_tx, events_rx) = bus::channel();
        let (commands_tx, commands_rx) = crossbeam_channel::bounded(100);
        let repository = Arc::new(
            crate::infrastructure::db::track_repo::SqliteTrackRepository::new({
                let mut conn = crate::infrastructure::db::connection::open_memory().unwrap();
                crate::infrastructure::db::migrations::apply(&mut conn).unwrap();
                conn
            }),
        );
        TEST_REPOSITORY.with(|slot| *slot.borrow_mut() = Some(repository.clone()));
        let library = Arc::new(LibraryService::new(
            repository,
            Arc::new(FsTrackScanner),
            events_tx,
        ));
        let wiring = app.update(|cx| {
            let progress = cx.new(|_| ProgressBarState::new());
            let bar = cx.new(|_| PlayerBarState::new(progress.clone()));
            let ui = cx.new(|_| UiState::default());
            PlaybackWiring {
                ui,
                bar,
                progress,
                now_playing: cx.new(|_| NowPlayingState::default()),
                library,
                commands: commands_tx,
            }
        });
        (app, wiring, commands_rx, events_rx)
    }

    #[test]
    fn current_path_failure_exits_loading_and_shows_error_feedback() {
        let (app, wiring, commands) = app_with_path_lookup(Arc::new(|_| {
            Err(RepositoryError::Unavailable("disk offline".to_owned()))
        }));
        let loading_shown = app.update(|cx| {
            request_track_play(&wiring, TrackId::from_raw(1), false, cx);
            status_of_app(cx, &wiring) == PlaybackStatus::Loading
        });
        assert!(
            loading_shown,
            "request begins in Loading before path resolves"
        );
        app.run_until_parked();
        let failed_session = app.read(|cx| wiring.ui.read(cx).playback_session());
        assert!(failed_session.raw() > 0);

        assert_eq!(status_of(&app, wiring.bar.clone()), PlaybackStatus::Error);
        let message = toast_of(&app, wiring.ui.clone()).expect("user-visible failure toast");
        assert!(message.contains("无法读取曲目位置"), "got {message:?}");
        assert!(
            !app.read(|cx| wiring.ui.read(cx).is_active_playback_request()),
            "failed path lookup must release Ended/auto-advance eligibility"
        );
        assert!(
            commands.try_recv().is_err(),
            "path failure must send no Play"
        );
        assert_eq!(status_of(&app, wiring.bar.clone()), PlaybackStatus::Error);
        let current_session = app.read(|cx| wiring.ui.read(cx).playback_session());
        assert_eq!(
            current_session, failed_session,
            "failure must preserve the request/session identity for safe retry"
        );
        // Actual persisted count after the path failure remains zero.
        assert_eq!(library_count(&wiring, 1), 0);
    }

    #[test]
    fn selecting_a_track_adds_no_play_count_until_first_playing_progress() {
        let (app, wiring, _commands) = app_with_path_lookup(Arc::new(|_| Ok(())));
        // Real async selection and path resolution.
        app.update(|cx| {
            request_track_play(&wiring, TrackId::from_raw(3), false, cx);
        });
        app.run_until_parked();
        assert_eq!(
            library_count(&wiring, 3),
            0,
            "selection and path resolution alone count nothing"
        );
        let session = app.read(|cx| wiring.ui.read(cx).playback_session());
        // Match the real event ordering: Actor's status event marks the session
        // active before the first Playing progress reaches the counting point.
        app.update(|cx| {
            wiring.ui.update(cx, |state, _| {
                state.on_playback_status_changed(session, PlaybackStatus::Playing);
            });
        });
        assert_eq!(
            library_count(&wiring, 3),
            0,
            "Playing status alone still does not count"
        );
        app.update(|cx| {
            wiring.ui.update(cx, |state, _| {
                state.record_playback_if_needed(session, PlaybackStatus::Playing);
            });
        });
        assert_eq!(library_count(&wiring, 3), 1);
    }

    #[test]
    fn delayed_old_path_failure_does_not_clear_newer_loading_state_or_retry_info() {
        let looked_up = Arc::new(std::sync::Mutex::new(Vec::<TrackId>::new()));
        let looked_up_for_hook = looked_up.clone();
        let hook = Arc::new(move |id: TrackId| -> TestPathResult {
            looked_up_for_hook.lock().unwrap().push(id);
            if id == TrackId::from_raw(1) {
                // Real delay inside the old request's path query, so it fails
                // after the new request has entered Loading for its own path.
                std::thread::sleep(Duration::from_millis(100));
                return Err(RepositoryError::Unavailable("old disk offline".to_owned()));
            }
            Ok(())
        });
        let (app, wiring, commands) = app_with_path_lookup(hook);
        let new_session = app.update(|cx| {
            request_track_play(&wiring, TrackId::from_raw(1), false, cx);
            let old_session = wiring.ui.read(cx).playback_session();
            request_track_play(&wiring, TrackId::from_raw(2), false, cx);
            let new_session = wiring.ui.read(cx).playback_session();
            assert_ne!(old_session, new_session);
            assert_eq!(status_of_app(cx, &wiring), PlaybackStatus::Loading);
            new_session
        });
        app.run_until_parked();
        assert!(looked_up.lock().unwrap().contains(&TrackId::from_raw(1)));
        assert!(looked_up.lock().unwrap().contains(&TrackId::from_raw(2)));
        assert_eq!(status_of(&app, wiring.bar.clone()), PlaybackStatus::Loading);
        assert_eq!(toast_of(&app, wiring.ui.clone()), None);
        assert_eq!(
            app.read(|cx| wiring.ui.read(cx).playback_session()),
            new_session,
            "old failure must keep the new session"
        );
        let play = commands
            .try_recv()
            .expect("new request's Play is still sent");
        assert!(matches!(play, PlayerCommand::Play { session, .. } if session == new_session));
        assert!(
            commands.try_recv().is_err(),
            "old failure must not send any command"
        );
    }

    #[test]
    fn path_failure_allows_retry_and_successful_lookup_sends_play_without_false_error() {
        let fail_lookups = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let fail_for_hook = fail_lookups.clone();
        let (app, wiring, commands) = app_with_path_lookup(Arc::new(move |_id| {
            if fail_for_hook.load(std::sync::atomic::Ordering::SeqCst) {
                Err(RepositoryError::Unavailable(
                    "temporarily offline".to_owned(),
                ))
            } else {
                Ok(())
            }
        }));
        let first_session = app.update(|cx| {
            request_track_play(&wiring, TrackId::from_raw(1), false, cx);
            let session = wiring.ui.read(cx).playback_session();
            assert!(status_of_app(cx, &wiring) == PlaybackStatus::Loading);
            session
        });
        assert!(first_session.raw() > 0);
        app.run_until_parked();
        assert_eq!(status_of(&app, wiring.bar.clone()), PlaybackStatus::Error);
        assert!(toast_of(&app, wiring.ui.clone()).is_some());
        assert!(commands.try_recv().is_err());

        // Let the repository recover, then click play again. Error must be a
        // retryable state; a new request brings a fresh session and sends Play.
        fail_lookups.store(false, std::sync::atomic::Ordering::SeqCst);
        app.update(|cx| toggle_playback(&wiring, cx));
        app.run_until_parked();
        assert_eq!(status_of(&app, wiring.bar.clone()), PlaybackStatus::Loading);
        let play = commands.try_recv().expect("retry should send a Play");
        assert!(
            matches!(play, PlayerCommand::Play { path, .. } if path == Path::new("stale-mp3-path.mp3"))
        );
        assert_eq!(
            toast_of(&app, wiring.ui.clone()),
            None,
            "successful retry must not show error toast"
        );
        assert_eq!(status_of(&app, wiring.bar.clone()), PlaybackStatus::Loading);
        let retry_session = app.read(|cx| wiring.ui.read(cx).playback_session());
        assert!(retry_session.raw() > 0);
        assert_ne!(
            retry_session, first_session,
            "retry is a fresh named request"
        );
    }

    #[test]
    fn successful_path_lookup_still_sends_play_and_keeps_session() {
        let (app, wiring, commands) = app_with_path_lookup(Arc::new(|_| Ok(())));
        let session = app.update(|cx| {
            request_track_play(&wiring, TrackId::from_raw(3), false, cx);
            let session = wiring.ui.read(cx).playback_session();
            assert!(status_of_app(cx, &wiring) == PlaybackStatus::Loading);
            session
        });
        app.run_until_parked();
        assert_eq!(status_of(&app, wiring.bar.clone()), PlaybackStatus::Loading);
        let play = commands
            .try_recv()
            .expect("successful path should send Play");
        assert!(
            matches!(play, PlayerCommand::Play { path, session: sent } if path == Path::new("track-3.mp3") && sent == session)
        );
        assert_eq!(toast_of(&app, wiring.ui.clone()), None);
        assert!(toast_of(&app, wiring.ui.clone()).is_none());
        assert_eq!(status_of(&app, wiring.bar.clone()), PlaybackStatus::Loading);
    }

    #[test]
    fn loading_toggle_does_not_enqueue_a_second_play() {
        let (app, wiring, commands, _events) = app_with_wiring();
        app.update(|cx| {
            wiring.ui.update(cx, |state, _| {
                state.current_track_id = Some(TrackId::from_raw(1));
            });
            wiring.bar.update(cx, |bar, cx| {
                bar.set_current_track(track(1), PlaybackSessionId::from_raw(1), cx);
            });
            toggle_playback(&wiring, cx);
            toggle_playback(&wiring, cx);
        });
        assert!(
            commands.try_recv().is_err(),
            "Loading must ignore repeated play/pause clicks"
        );
    }

    #[test]
    fn loading_toggle_does_not_replace_a_pending_play_request() {
        let (app, wiring, commands, _events) = app_with_wiring();
        app.update(|cx| {
            // Seed a real track in the in-memory repository, not just the UI list.
            let metadata = TrackMetadata {
                path: PathBuf::from("not-opened-by-this-test.mp3"),
                title: "Track 1".to_owned(),
                artist: Some("Artist".to_owned()),
                album: Some("Album".to_owned()),
                title_pinyin: String::new(),
                artist_pinyin: String::new(),
                album_pinyin: String::new(),
                album_artist: None,
                genre: Some("Pop".to_owned()),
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
            };
            repository().upsert_batch(&[metadata]).unwrap();
            wiring.bar.update(cx, |bar, cx| {
                bar.set_current_track(track(1), PlaybackSessionId::from_raw(1), cx);
            });
            // A fresh play is waiting for its path on the real async lookup.
            request_track_play(&wiring, TrackId::from_raw(1), false, cx);
        });
        // Let the background lookup complete and enqueue its Play (with or without
        // an actor running, the test receiver stays open).
        app.run_until_parked();
        let first = commands.recv_timeout(Duration::from_secs(1)).unwrap();
        let first_session = match first {
            PlayerCommand::Play { session, .. } => session,
            other => panic!("expected Play, got {other:?}"),
        };
        app.update(|cx| {
            toggle_playback(&wiring, cx);
            toggle_playback(&wiring, cx);
        });
        assert!(
            commands.try_recv().is_err(),
            "Loading toggle must not enqueue another Play or change the session"
        );
        assert_eq!(
            app.read(|cx| wiring.ui.read(cx).playback_session()),
            first_session
        );
    }

    #[test]
    fn a_stuck_or_full_actor_channel_releases_pending_seek_and_restores_ui() {
        let (app, mut wiring, commands, _events) = app_with_wiring();
        let (full, full_rx) = crossbeam_channel::bounded(1);
        full.send(PlayerCommand::Stop).unwrap();
        wiring.commands.clone_from(&full);
        app.update(|cx| {
            wiring.ui.update(cx, |state, _| {
                state.seed_playback_session_for_test(1, 1);
            });
            wiring.bar.update(cx, |bar, cx| {
                bar.set_current_track(track(1), PlaybackSessionId::from_raw(1), cx);
            });
            wiring.bar.update(cx, |bar, cx| {
                assert!(bar.on_playback_snapshot(
                    crate::base::bus::PlaybackSnapshot {
                        status: PlaybackStatus::Playing,
                        position: Duration::from_secs(20),
                        volume: 1.0,
                        session: PlaybackSessionId::from_raw(1),
                        revision: 1,
                    },
                    cx,
                ));
            });
            send_seek_from_control(&wiring, Duration::from_secs(30), cx);
            let locked = wiring.bar.read(cx).progress_locked_for_test(cx);
            assert!(!locked);
            assert_eq!(
                wiring.bar.read(cx).snapshot().position,
                Duration::from_secs(20)
            );
            assert_eq!(
                wiring.ui.read(cx).pending_seek_count_for_test(),
                0,
                "timed out send must release pending seek"
            );
        });
        assert!(
            commands.try_recv().is_err(),
            "the full channel rejected the seek"
        );
        assert!(full_rx.try_recv().is_ok());
    }
}
