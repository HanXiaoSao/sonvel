use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Context, RenderImage};

use crate::application::{LibraryError, LibraryService, PlaylistService};
use crate::base::id::{PlaylistId, TrackId};
use crate::domain::playlist::{AddTrackOutcome, Playlist, normalize_playlist_name};
use crate::domain::ports::ScanControl;
use crate::domain::track::{
    AlbumEntry, ArtistEntry, LibraryStats, TrackFilter, TrackQuery, TrackSort, TrackSummary,
};
use crate::ui::components::common::HoverTracker;

/// 一次加载的曲目数。
///
/// 本地曲库通常几百到几千首，一次性取完可以让列表高度从第一帧就固定，
/// 不再出现「滚到 3/4 又冒出一页」的跳动。`MAX_LIMIT` 上限 10000，
/// 超过这个量的曲库仍由分页兜底，但滚动时不再自动追加——
/// 用户明确要求列表高度稳定，而不是边滚边长。
const TRACKS_PAGE_SIZE: usize = 10_000;
const PLAY_HISTORY_LIMIT: usize = 500;
/// 列表最多保留当前曲目上下各 200 首，避免长曲库无限增长。
const MAX_LOADED_TRACKS: usize = 600;
const LOADED_WINDOW: usize = 200;
const NAV_HISTORY_LIMIT: usize = 64;
/// 播放队列上限。顺序播放翻页时会把新曲目接到队尾，不设上限的话
/// 队列会随播放时长无限增长（内存与队列面板的渲染都顶不住）。
const MAX_PLAY_QUEUE: usize = 1000;
/// 随机池重洗时，最近这么多首会被排到后面（避免刚听过又出现）。
const SHUFFLE_COOLDOWN: usize = 20;
/// 随机已播记录的上限。
const SHUFFLE_RECENT_LIMIT: usize = 64;

#[cfg(test)]
mod tests {
    use super::{
        MAX_PLAY_QUEUE, MENU_HEIGHT, MENU_WIDTH, NavState, PlayMode, SidebarItem, UiState,
        clamp_menu_axis,
    };
    use crate::base::id::TrackId;
    use crate::domain::track::{TrackFilter, TrackSummary};
    use std::sync::Arc;
    use std::time::Duration;

    fn track(id: i64) -> TrackSummary {
        TrackSummary {
            id: TrackId::from_raw(id),
            title: format!("Track {id}"),
            artist: "Artist".to_owned(),
            album: "Album".to_owned(),
            duration: Duration::from_secs(60),
            favorite: false,
            quality: crate::domain::audio_format::QualityTier::Standard,
        }
    }

    fn state_with_tracks() -> UiState {
        let mut state = UiState::default();
        state.loaded_tracks = Arc::new(vec![track(1), track(2), track(3)]);
        state.current_track_id = Some(TrackId::from_raw(3));
        state.current_offset = state.loaded_tracks.len();
        state.total_tracks = state.loaded_tracks.len();
        state.has_total_tracks = true;
        state
    }

    #[test]
    fn loop_modes_choose_the_expected_automatic_track() {
        let mut state = state_with_tracks();
        state.play_mode = PlayMode::LoopAll;
        assert_eq!(state.next_track_candidate(true), Some(TrackId::from_raw(1)));

        state.play_mode = PlayMode::LoopOne;
        assert_eq!(state.next_track_candidate(true), Some(TrackId::from_raw(3)));
    }

    #[test]
    fn stale_pending_page_is_discarded_after_user_action() {
        let mut state = state_with_tracks();
        state.play_queue = (*state.loaded_tracks).clone();
        state.pending_next_track = Some(true);
        state.pending_page_generation = Some(state.queue_generation);
        assert!(!state.pending_page_is_stale());

        // 用户切歌 / 重建队列：代次推进，本次翻页结果成为旧上下文。
        state.queue_generation = state.queue_generation.wrapping_add(1);
        assert!(state.pending_page_is_stale());

        state.invalidate_pending_page();
        assert!(state.pending_next_track.is_none());
        assert!(state.pending_page_generation.is_none());
    }

    #[test]
    fn queue_drives_next_and_previous() {
        let mut state = state_with_tracks();
        state.play_mode = PlayMode::LoopAll;
        state.loaded_tracks = Arc::new(vec![track(1), track(2), track(3)]);
        state.current_track_id = Some(TrackId::from_raw(2));
        // 队列为空时按历史行为回退；这里手动建立真实队列。
        state.play_queue = (*state.loaded_tracks).clone();
        state.queue_index = Some(1);

        assert_eq!(
            state.next_track_candidate(false),
            Some(TrackId::from_raw(3))
        );
        assert_eq!(state.request_previous_track(), Some(TrackId::from_raw(1)));
    }

    #[test]
    fn queue_wraps_at_the_end() {
        let mut state = state_with_tracks();
        state.loaded_tracks = Arc::new(vec![track(1), track(2), track(3)]);
        state.play_queue = (*state.loaded_tracks).clone();
        state.queue_index = Some(2);
        state.current_track_id = Some(TrackId::from_raw(1));

        assert_eq!(state.next_track_candidate(true), Some(TrackId::from_raw(1)));
    }

    #[test]
    fn shuffle_queue_keeps_anchor_first() {
        let mut state = state_with_tracks();
        state.play_mode = PlayMode::Shuffle;
        state.loaded_tracks = Arc::new(vec![track(1), track(2), track(3), track(4)]);
        state.current_track_id = Some(TrackId::from_raw(3));
        state.rebuild_queue(TrackId::from_raw(3));

        assert_eq!(state.play_queue.len(), 4);
        assert_eq!(state.play_queue[0].id, TrackId::from_raw(3));
        assert_eq!(state.queue_index, Some(0));
    }

    #[test]
    fn shuffle_previous_pops_play_history() {
        let mut state = state_with_tracks();
        state.play_mode = PlayMode::Shuffle;
        state.play_history = vec![TrackId::from_raw(1), TrackId::from_raw(2)];
        assert_eq!(state.request_previous_track(), Some(TrackId::from_raw(2)));
        assert_eq!(state.play_history, vec![TrackId::from_raw(1)]);
    }

    #[test]
    fn shuffle_round_covers_every_track_without_repeats() {
        let mut state = state_with_tracks();
        state.play_mode = PlayMode::Shuffle;
        state.refill_shuffle(state.current_track_id);

        // 列表 3 首，排除当前曲目后一轮只剩 2 首，取两次应当互不相同。
        let picks: Vec<_> = (0..2)
            .filter_map(|_| state.next_shuffle_candidate())
            .collect();
        assert_eq!(picks.len(), 2);
        let unique: std::collections::HashSet<_> = picks.iter().collect();
        assert_eq!(unique.len(), 2);
        // 当前曲目不会被排进这一轮。
        assert!(!picks.contains(&TrackId::from_raw(3)));
    }

    #[test]
    fn shuffle_refills_after_pool_is_exhausted() {
        let mut state = state_with_tracks();
        state.play_mode = PlayMode::Shuffle;
        state.refill_shuffle(state.current_track_id);
        for _ in 0..2 {
            let _ = state.next_shuffle_candidate();
        }
        assert!(state.shuffle_remaining.is_empty());

        // 池子取空后再取，应自动重洗而不是返回 None。
        assert!(state.next_shuffle_candidate().is_some());
    }

    #[test]
    fn shuffle_does_not_immediately_repeat_the_current_track() {
        let mut state = state_with_tracks();
        state.play_mode = PlayMode::Shuffle;
        assert_ne!(state.next_track_candidate(true), state.current_track_id);
    }

    #[test]
    fn stale_playback_end_cannot_advance_a_new_selection() {
        let mut state = state_with_tracks();
        state.play_request_generation = 2;
        state.active_playback_generation = Some(1);
        assert!(!state.is_active_playback_request());

        state.active_playback_generation = Some(2);
        assert!(state.is_active_playback_request());
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn playback_count_gate_requires_current_active_playing_session_and_counts_once() {
        use crate::base::bus::{PlaybackSessionId, PlaybackStatus};
        use crate::domain::audio_format::AudioFormat;
        use crate::domain::ports::TrackRepository;
        use crate::domain::track::TrackMetadata;

        let mut state = state_with_tracks();
        state.play_request_generation = 2;
        state.active_playback_generation = Some(2);
        // Passing only Playing alone is insufficient before the Actor has
        // accepted/activated the current session.
        state.active_playback_generation = None;
        state.record_playback_if_needed(PlaybackSessionId::from_raw(2), PlaybackStatus::Playing);
        assert_eq!(
            state.play_counted_session, None,
            "inactive session cannot count"
        );

        state.active_playback_generation = Some(2);
        // Non-Playing states and stale sessions are ignored even when active.
        for status in [
            PlaybackStatus::Loading,
            PlaybackStatus::Paused,
            PlaybackStatus::Stopped,
            PlaybackStatus::Error,
        ] {
            state.record_playback_if_needed(PlaybackSessionId::from_raw(2), status);
        }
        state.record_playback_if_needed(PlaybackSessionId::from_raw(1), PlaybackStatus::Playing);
        assert_eq!(state.play_counted_session, None);

        // No library service is configured here, so the gate cannot record a
        // session that was never actually buffered.
        state.record_playback_if_needed(PlaybackSessionId::from_raw(2), PlaybackStatus::Playing);
        assert_eq!(state.play_counted_session, None);

        // With the real buffering service, the first Playing counts exactly one.
        let repository = Arc::new(
            crate::infrastructure::db::track_repo::SqliteTrackRepository::new({
                let mut conn = crate::infrastructure::db::connection::open_memory().unwrap();
                crate::infrastructure::db::migrations::apply(&mut conn).unwrap();
                conn
            }),
        );
        let metadata = TrackMetadata {
            path: "state-count.mp3".into(),
            title: "Count".to_owned(),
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
            modified_at: crate::base::time::Timestamp::EPOCH,
            format: AudioFormat::Mp3,
        };
        repository.upsert_batch(&[metadata]).unwrap();
        let (events, _) = crate::base::bus::channel();
        state.library_service = Some(Arc::new(
            crate::application::LibraryService::new_for_deterministic_counts(
                repository.clone(),
                Arc::new(crate::infrastructure::scanner::FsTrackScanner),
                events,
            ),
        ));
        state.current_track_id = Some(TrackId::from_raw(1));
        let two = PlaybackSessionId::from_raw(2);
        state.record_playback_if_needed(two, PlaybackStatus::Playing);
        assert_eq!(state.play_counted_session, Some(two));
        state.record_playback_if_needed(two, PlaybackStatus::Playing);
        state.record_playback_if_needed(two, PlaybackStatus::Paused);
        state.record_playback_if_needed(two, PlaybackStatus::Playing);
        let library = state.library_service.clone().unwrap();
        assert_eq!(
            library.stats().unwrap().total_plays,
            0,
            "still only buffered"
        );
        assert_eq!(library.flush_plays().unwrap(), 1);
        assert_eq!(library.stats().unwrap().total_plays, 1);
        assert_eq!(
            repository
                .find(TrackId::from_raw(1))
                .unwrap()
                .unwrap()
                .play_count,
            1
        );
    }

    #[test]
    fn named_ended_advances_once_and_foreign_or_failed_events_cannot_start_a_newer_playback() {
        use crate::base::bus::PlaybackSessionId;

        let mut state = UiState::default();
        let one = PlaybackSessionId::from_raw(1);
        let two = PlaybackSessionId::from_raw(2);
        state.play_request_generation = 2;
        state.current_track_id = Some(TrackId::from_raw(42));
        state.active_playback_generation = Some(2);
        assert!(!state.on_playback_ended(one));
        assert!(state.is_active_playback_request());
        assert!(state.on_playback_ended(two));
        assert!(!state.is_active_playback_request());
        // A duplicate delivery of the same session cannot advance again.
        state.active_playback_generation = Some(2);
        assert!(!state.on_playback_ended(one));
    }

    #[test]
    fn foreign_playback_failure_cannot_clear_the_current_request() {
        use crate::base::bus::PlaybackSessionId;

        let mut state = UiState {
            play_request_generation: 2,
            current_track_id: Some(TrackId::from_raw(42)),
            active_playback_generation: Some(2),
            ..UiState::default()
        };
        assert!(!state.on_playback_failed(PlaybackSessionId::from_raw(1)));
        assert_eq!(state.active_playback_generation, Some(2));
        assert!(state.on_playback_failed(PlaybackSessionId::from_raw(2)));
        assert!(!state.is_active_playback_request());
    }

    #[test]
    fn stale_status_cannot_revive_or_clear_the_current_playback() {
        use crate::base::bus::{PlaybackSessionId, PlaybackStatus};

        let mut state = UiState {
            play_request_generation: 2,
            current_track_id: Some(TrackId::from_raw(42)),
            ..UiState::default()
        };
        state.on_playback_status_changed(PlaybackSessionId::from_raw(2), PlaybackStatus::Loading);
        assert!(
            !state.is_active_playback_request(),
            "Loading must not enable the Ended gate"
        );
        state.on_playback_status_changed(PlaybackSessionId::from_raw(2), PlaybackStatus::Playing);
        assert_eq!(state.active_playback_generation, Some(2));
        state.on_playback_status_changed(PlaybackSessionId::from_raw(1), PlaybackStatus::Error);
        assert_eq!(
            state.active_playback_generation,
            Some(2),
            "old session's failure must not stop the new song"
        );
        state.on_playback_status_changed(PlaybackSessionId::from_raw(2), PlaybackStatus::Stopped);
        assert!(
            state.on_playback_ended(PlaybackSessionId::from_raw(2)),
            "Stopped just before Ended must preserve the automatic advance"
        );
        assert!(!state.is_active_playback_request());
    }

    #[test]
    fn seeking_does_not_revoke_a_future_natural_end_of_the_same_request() {
        let mut state = state_with_tracks();
        state.play_request_generation = 2;
        state.active_playback_generation = Some(2);
        state.prepare_manual_seek(11);
        assert!(state.is_active_playback_request());
        state.complete_manual_seek(11, false);
        assert!(state.pending_seek_playback.is_none());
        assert!(state.is_active_playback_request());
    }

    #[test]
    fn play_queue_trim_keeps_current_and_future_tracks() {
        // 当前曲目在队尾附近：只截掉已播过的队头，下标同步左移。
        let mut state = UiState {
            play_queue: (1..=1005).map(track).collect(),
            queue_index: Some(1000),
            current_track_id: Some(TrackId::from_raw(1001)),
            ..UiState::default()
        };

        state.trim_play_queue();

        assert_eq!(state.play_queue.len(), MAX_PLAY_QUEUE);
        assert_eq!(state.queue_index, Some(995));
        assert_eq!(state.play_queue[995].id, TrackId::from_raw(1001));
        assert_eq!(
            state.play_queue.last().map(|item| item.id),
            Some(TrackId::from_raw(1005)),
            "截头不能动到当前曲目之后的顺序"
        );

        // 极端情况：当前曲目就在队头，前面无可删，只能截尾，绝不能删当前曲目。
        let mut head = UiState {
            play_queue: (1..=1005).map(track).collect(),
            queue_index: Some(0),
            current_track_id: Some(TrackId::from_raw(1)),
            ..UiState::default()
        };

        head.trim_play_queue();

        assert_eq!(head.play_queue.len(), MAX_PLAY_QUEUE);
        assert_eq!(head.queue_index, Some(0));
        assert_eq!(head.play_queue[0].id, TrackId::from_raw(1));
    }

    #[test]
    fn context_menu_flips_up_and_left_near_the_window_edges() {
        let viewport = 800.0;

        // 中间：贴在鼠标位置。
        assert_eq!(clamp_menu_axis(300.0, viewport, MENU_WIDTH), 300.0);

        // 贴右边：向左翻转，右边缘不越过窗口。
        let x = clamp_menu_axis(780.0, viewport, MENU_WIDTH);
        assert!(
            x + MENU_WIDTH <= viewport,
            "menu must not overflow the right edge"
        );
        assert!(x < 780.0, "menu should flip to the left of the pointer");

        // 贴底部：向上翻转，整块菜单仍在窗口内。
        let y = clamp_menu_axis(790.0, viewport, MENU_HEIGHT);
        assert!(y >= 0.0 && y + MENU_HEIGHT <= viewport);
        assert!(y < 790.0, "menu should flip above the pointer");
    }

    #[test]
    fn context_menu_stays_visible_in_a_window_smaller_than_itself() {
        // 窗口比菜单还小：不能出现负坐标，至少保证左上角可见。
        assert_eq!(clamp_menu_axis(50.0, 100.0, MENU_WIDTH), 8.0);
    }

    #[test]
    fn browse_focus_drives_the_filter_and_clears_on_sidebar_navigation() {
        let mut state = UiState::default();

        // 下钻到歌手：过滤条件跟着变成该歌手，侧栏仍停在「歌手」入口。
        state.apply_nav(&NavState::Artist("周杰伦".to_owned()));
        assert_eq!(state.sidebar_selection, SidebarItem::Artists);
        assert_eq!(
            state.active_filter(),
            TrackFilter::Artist("周杰伦".to_owned())
        );

        // 点侧栏其它入口：下钻层必须清掉，否则列表会被旧的歌手条件过滤住。
        state.apply_nav(&NavState::Sidebar(SidebarItem::LocalMusic));
        assert!(state.browse_focus.is_none());
        assert_eq!(state.active_filter(), TrackFilter::All);
    }

    #[test]
    fn search_overrides_browse_focus_but_keeps_it_for_later() {
        let mut state = UiState::default();
        state.apply_nav(&NavState::Album("Abbey Road".to_owned()));
        state.current_search_query = "rain".to_owned();

        // 搜索优先：在专辑里搜就是在该专辑里搜。
        assert_eq!(
            state.active_filter(),
            TrackFilter::Keyword("rain".to_owned())
        );

        // 清空搜索后回到专辑视图，而不是掉回全部曲目。
        state.current_search_query.clear();
        assert_eq!(
            state.active_filter(),
            TrackFilter::Album("Abbey Road".to_owned())
        );
    }

    #[test]
    fn playlist_nav_uses_playlist_source_and_clears_on_sidebar() {
        let mut state = state_with_tracks();
        // 模拟尚未加载完第一页的曲库状态：歌单页不应触发分页续播。
        state.current_offset = 0;
        state.has_total_tracks = false;
        let playlist_id = crate::base::id::PlaylistId::from_raw(9);
        state.apply_nav(&NavState::Playlist(playlist_id));
        // 模拟异步加载完成后的歌单曲目（apply_nav 会先清掉旧歌单的缓存）。
        state.playlist_tracks = Arc::new(vec![track(3), track(1)]);

        assert_eq!(state.current_nav(), NavState::Playlist(playlist_id));
        assert_eq!(state.source_tracks().len(), 2);
        assert!(!state.has_more_tracks());
        assert_eq!(
            state.track_summary(TrackId::from_raw(1)).map(|t| t.title),
            Some("Track 1".to_owned())
        );

        // 歌单页内切歌：队列按歌单顺序重建；上一首 / 下一首沿用它。
        state.play_mode = PlayMode::LoopAll;
        state.current_track_id = Some(TrackId::from_raw(1));
        state.queue_playlist = Some(playlist_id);
        state.rebuild_queue(TrackId::from_raw(1));
        assert_eq!(
            state
                .play_queue
                .iter()
                .map(|track| track.id)
                .collect::<Vec<_>>(),
            vec![TrackId::from_raw(3), TrackId::from_raw(1)]
        );
        assert_eq!(state.request_previous_track(), Some(TrackId::from_raw(3)));
        assert_eq!(
            state.next_track_candidate(false),
            Some(TrackId::from_raw(3))
        );

        // 切回侧栏入口：解除歌单视图，曲目来源回到曲库列表。
        state.apply_nav(&NavState::Sidebar(SidebarItem::LocalMusic));
        assert!(state.active_playlist.is_none());
        assert_eq!(
            state.current_nav(),
            NavState::Sidebar(SidebarItem::LocalMusic)
        );
        assert_eq!(state.source_tracks().len(), 3);
    }

    #[test]
    fn current_nav_round_trips_through_browse_focus() {
        let mut state = UiState::default();
        state.apply_nav(&NavState::Artist("A".to_owned()));
        assert_eq!(state.current_nav(), NavState::Artist("A".to_owned()));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayMode {
    #[default]
    LoopAll,
    LoopOne,
    Shuffle,
}

impl PlayMode {
    pub fn next(self) -> Self {
        match self {
            Self::LoopAll => Self::LoopOne,
            Self::LoopOne => Self::Shuffle,
            Self::Shuffle => Self::LoopAll,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::LoopAll => "顺序循环",
            Self::LoopOne => "单曲循环",
            Self::Shuffle => "随机播放",
        }
    }
}

/// 右侧「正在播放」面板的独立状态。
///
/// 只保存当前曲目的展示字段与已解码封面句柄。封面字节在后台任务里提取、
/// 解码后以 `Arc<RenderImage>` 交回，**不进入 [`UiState`]**，因此换封面只
/// 刷新本 Entity，不会触发整页重绘。
#[derive(Default)]
pub struct NowPlayingState {
    track_id: Option<TrackId>,
    title: String,
    artist: String,
    album: String,
    cover: Option<Arc<RenderImage>>,
    generation: u64,
}

impl NowPlayingState {
    pub fn track_id(&self) -> Option<TrackId> {
        self.track_id
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn artist(&self) -> &str {
        &self.artist
    }

    pub fn album(&self) -> &str {
        &self.album
    }

    pub fn cover(&self) -> Option<Arc<RenderImage>> {
        self.cover.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.track_id.is_none()
    }

    /// 切歌时先落文字信息并清空旧封面，返回本次加载的 generation。
    pub(crate) fn begin_track(
        &mut self,
        id: TrackId,
        title: String,
        artist: String,
        cx: &mut Context<Self>,
    ) -> u64 {
        let same_track = self.track_id == Some(id);
        self.track_id = Some(id);
        self.title = title;
        self.artist = artist;
        if !same_track {
            self.album.clear();
            self.cover = None;
        }
        self.generation = self.generation.wrapping_add(1);
        cx.notify();
        self.generation
    }

    /// 异步详情/封面返回。generation 不匹配说明用户已切歌，直接丢弃。
    pub(crate) fn apply_details(
        &mut self,
        generation: u64,
        artist: String,
        album: String,
        cover: Option<Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.generation {
            return;
        }

        let mut changed = false;
        if self.artist != artist {
            self.artist = artist;
            changed = true;
        }
        if self.album != album {
            self.album = album;
            changed = true;
        }
        if let Some(cover) = cover
            && self.cover.is_none()
        {
            self.cover = Some(cover);
            changed = true;
        }

        if changed {
            cx.notify();
        }
    }
}

/// 设置页当前分组（AppUI v1：13 分区）。
///
/// 明确不包含桌面歌词与铃动窗分区（D-19 决策：功能不做）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    General,
    Appearance,
    Interface,
    PlayerBar,
    SongCard,
    Audio,
    Equalizer,
    Hotkeys,
    Library,
    Scan,
    Tools,
    Remote,
    About,
}

impl SettingsTab {
    pub const ALL: [Self; 13] = [
        Self::General,
        Self::Appearance,
        Self::Interface,
        Self::PlayerBar,
        Self::SongCard,
        Self::Audio,
        Self::Equalizer,
        Self::Hotkeys,
        Self::Library,
        Self::Scan,
        Self::Tools,
        Self::Remote,
        Self::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::General => "常规",
            Self::Appearance => "外观",
            Self::Interface => "界面与导航",
            Self::PlayerBar => "播放底栏",
            Self::SongCard => "切歌卡片",
            Self::Audio => "音频输出",
            Self::Equalizer => "均衡器",
            Self::Hotkeys => "快捷键",
            Self::Library => "本地音乐库",
            Self::Scan => "扫描与归类",
            Self::Tools => "工具箱",
            Self::Remote => "远程与网络",
            Self::About => "关于",
        }
    }

    /// 侧栏分组标题（基础 / 界面 / 声音 / 曲库）。
    pub fn group(self) -> &'static str {
        match self {
            Self::General | Self::Appearance => "基础",
            Self::Interface | Self::PlayerBar | Self::SongCard => "界面",
            Self::Audio | Self::Equalizer | Self::Hotkeys => "声音",
            Self::Library | Self::Scan | Self::Tools | Self::Remote | Self::About => "曲库",
        }
    }

    /// 侧栏导航图标。
    pub fn icon(self) -> &'static [u8] {
        match self {
            Self::General => crate::ui::icons::SETTINGS,
            Self::Appearance => crate::ui::icons::PALETTE,
            Self::Interface => crate::ui::icons::LAYOUT,
            Self::PlayerBar => crate::ui::icons::MONITOR,
            Self::SongCard => crate::ui::icons::BELL,
            Self::Audio => crate::ui::icons::HEADPHONES,
            Self::Equalizer => crate::ui::icons::SLIDERS,
            Self::Hotkeys => crate::ui::icons::KEYBOARD,
            Self::Library => crate::ui::icons::DATABASE,
            Self::Scan => crate::ui::icons::FILTER,
            Self::Tools => crate::ui::icons::WRENCH,
            Self::Remote => crate::ui::icons::GLOBE,
            Self::About => crate::ui::icons::INFO,
        }
    }
}

/// 可回退的导航位置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavState {
    Sidebar(SidebarItem),
    /// 某个歌手的曲目列表（歌手页的下钻层）。
    Artist(String),
    /// 某张专辑的曲目列表（专辑页的下钻层）。
    Album(String),
    /// 某个流派的曲目列表（流派页的下钻层）。
    Genre(String),
    /// 某个文件夹的曲目列表（文件夹页的下钻层）。
    Folder(String),
    /// 某个歌单的详情页。
    Playlist(PlaylistId),
    Settings(SettingsTab),
}

/// 浏览页当前下钻到的维度。
///
/// 与 [`NavState`] 分开：导航栈需要 `Clone + Eq` 且要能表达「回到列表」，
/// 这里只表达「列表当前被谁过滤」，渲染分支读它。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowseFocus {
    Artist(String),
    Album(String),
    Genre(String),
    Folder(String),
}

/// 聚合查询结果。各类页面共用一个异步任务形状，避免写多份几乎一样的 spawn。
enum BrowseData {
    Artists(Vec<ArtistEntry>),
    Albums(Vec<AlbumEntry>),
    Genres(Vec<crate::domain::track::GenreEntry>),
    Folders(Vec<crate::domain::track::FolderEntry>),
    Stats(LibraryStats),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarItem {
    LocalMusic,
    Favorites,
    Albums,
    Artists,
    Genres,
    Folders,
    Statistics,
    Settings,
}

impl SidebarItem {
    /// 侧栏主入口顺序（AppUI v1）：发现（首页 / 我的收藏）→ 资料库（专辑 / 歌手 / 流派 / 文件夹 / 统计）；
    /// 设置固定在底部。
    pub const ALL: [Self; 7] = [
        Self::LocalMusic,
        Self::Favorites,
        Self::Albums,
        Self::Artists,
        Self::Genres,
        Self::Folders,
        Self::Statistics,
    ];

    /// 属于「发现」分组的入口，其余主入口归入「资料库」分组。
    pub fn is_discover(self) -> bool {
        matches!(self, Self::LocalMusic | Self::Favorites)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::LocalMusic => "首页",
            Self::Favorites => "我的收藏",
            Self::Artists => "歌手",
            Self::Albums => "专辑",
            Self::Genres => "流派",
            Self::Folders => "文件夹",
            Self::Statistics => "统计",
            Self::Settings => "设置",
        }
    }

    /// 侧栏图标（内联 Lucide 路径）。
    pub fn icon(self) -> &'static [u8] {
        use crate::ui::icons;
        match self {
            Self::LocalMusic => icons::HOME,
            Self::Favorites => icons::HEART,
            Self::Artists => icons::USER,
            Self::Albums => icons::DISC,
            Self::Genres => icons::GENRE,
            Self::Folders => icons::FOLDER,
            Self::Statistics => icons::CHART,
            Self::Settings => icons::SETTINGS,
        }
    }
}

/// 排序下拉的锚点：按下按钮时记录按钮在窗口中的左下角位置。
///
/// 与右键菜单用同一套「窗口绝对坐标 + 打开时夹取」的做法，避免浮层跑出窗口。
#[derive(Debug, Clone, Copy)]
pub struct SortMenuAnchor {
    /// 下拉左边缘 = 按钮左边缘。
    pub x: f32,
    /// 下拉上边缘 = 按钮下边缘 + 4px 间距。
    pub y: f32,
}

/// 排序下拉的尺寸。
pub(crate) const SORT_MENU_WIDTH: f32 = 132.0;
/// 每项高度。
pub(crate) const SORT_MENU_ITEM_HEIGHT: f32 = 32.0;

/// 曲目行的更多操作菜单：位置是窗口坐标（像素），已在打开时夹到可见范围内。
#[derive(Debug, Clone, Copy)]
pub struct TrackContextMenu {
    pub track_id: TrackId,
    pub x: f32,
    pub y: f32,
    /// 从歌单详情页打开时记录来源歌单，菜单末尾追加「从此歌单移除」。
    pub playlist_origin: Option<PlaylistId>,
    /// 「添加到歌单…」子菜单是否展开（点击切换）。
    pub submenu_open: bool,
    /// 打开菜单时的窗口尺寸，用于把右侧子菜单夹在可见范围内。
    pub viewport_width: f32,
    pub viewport_height: f32,
}

/// 歌单条目上的「更多操作」菜单（侧栏更多按钮 / 右键）。
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlaylistContextMenu {
    pub playlist_id: PlaylistId,
    pub x: f32,
    pub y: f32,
}

/// 歌单对话框类型（原型：新建 / 重命名 / 删除）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlaylistDialogKind {
    Create,
    Rename(PlaylistId),
    Delete(PlaylistId),
}

/// 歌单对话框状态：名称输入、删除确认勾选与错误提示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlaylistDialogState {
    pub kind: PlaylistDialogKind,
    pub value: String,
    pub confirmed: bool,
    pub error: Option<String>,
    /// 首次渲染时把值写进 InputState 并聚焦；写入后由根视图清掉。
    pub needs_focus: bool,
}

/// 曲目菜单尺寸与贴边留白。渲染与「打开时夹取」必须用同一组常量，
/// 否则菜单会算出窗口内、实际却溢出几个像素。
///
/// 宽度对齐原型 `.ctx-menu`（min-width 210px）；高度按最坏情况估算：
/// 上下留白 10 + 分组标题约 20 + 5 个 32px 项 + 两条分隔线 18 + 歌单来源附加项 41。
pub(crate) const MENU_WIDTH: f32 = 210.0;
pub(crate) const MENU_HEIGHT: f32 = 240.0;
/// 歌单条目「更多操作」菜单尺寸（5 项 + 2 条分隔线）。
pub(crate) const PLAYLIST_MENU_WIDTH: f32 = 210.0;
pub(crate) const PLAYLIST_MENU_HEIGHT: f32 = 190.0;
/// 「添加到歌单」子菜单宽度（原型 `.ctx-submenu { min-width:170px }`）。
pub(crate) const PLAYLIST_SUBMENU_WIDTH: f32 = 170.0;
const MENU_MARGIN: f32 = 8.0;

/// 歌单页筛选胶囊。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PlaylistChip {
    #[default]
    All,
    Unmatched,
    Recent,
}

impl PlaylistChip {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Unmatched => "未匹配",
            Self::Recent => "最近添加",
        }
    }
}

/// 首页 / 我的收藏歌曲表的筛选胶囊。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum HomeFilter {
    #[default]
    All,
    Liked,
    Recent,
}

impl HomeFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Liked => "喜欢",
            Self::Recent => "最近添加",
        }
    }
}

/// 首页 / 我的收藏歌曲表的排序键（按钮点击循环切换）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum HomeSort {
    #[default]
    Title,
    Artist,
    Album,
    Duration,
    Recent,
}

impl HomeSort {
    pub fn next(self) -> Self {
        match self {
            Self::Title => Self::Artist,
            Self::Artist => Self::Album,
            Self::Album => Self::Duration,
            Self::Duration => Self::Recent,
            Self::Recent => Self::Title,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Title => "标题",
            Self::Artist => "歌手",
            Self::Album => "专辑",
            Self::Duration => "时长",
            Self::Recent => "添加时间",
        }
    }
}

pub struct UiState {
    pub show_right_panel: bool,
    pub is_immersive: bool,
    /// 快捷键触发的一次性浮层文案。
    osd: Option<String>,
    osd_seq: u64,
    /// 播放器不可用原因（启动时确定）；`None` 表示播放功能正常。
    playback_unavailable: Option<String>,
    /// 待展示的一次性提示，由 Root 的事件泵取走并转成 toast。
    pending_toast: Option<String>,
    pub sidebar_selection: SidebarItem,
    pub settings_tab: SettingsTab,
    pub nav_history: Vec<NavState>,
    /// 歌手 / 专辑页当前下钻到的具体项；`None` 表示停在列表层。
    pub(crate) browse_focus: Option<BrowseFocus>,
    /// 全部歌单（按创建顺序），侧栏列表、曲目菜单与歌单页共用。
    pub(crate) playlists: Arc<Vec<Playlist>>,
    /// 当前打开的歌单详情页；`Some` 时主内容区渲染歌单页。
    pub(crate) active_playlist: Option<PlaylistId>,
    /// 当前歌单详情页的有序曲目（从数据库按加入顺序读取）。
    pub(crate) playlist_tracks: Arc<Vec<TrackSummary>>,
    /// 歌单页的页内筛选词（原型「筛选这个歌单」）。
    pub(crate) playlist_filter: String,
    /// 歌单页筛选胶囊（全部 / 未匹配 / 最近添加）。
    pub(crate) playlist_chip: PlaylistChip,
    /// 歌单页批量管理开关。
    pub(crate) playlist_batch: bool,
    /// 导入 / 同步外部歌单弹窗是否打开。
    pub(crate) playlist_import_open: bool,
    /// 批量管理模式下已勾选的曲目。
    pub(crate) playlist_selected: std::collections::HashSet<TrackId>,
    /// 当前播放队列是否由某个歌单生成；用于切歌时继续沿用该歌单顺序。
    queue_playlist: Option<PlaylistId>,
    playlist_generation: u64,
    /// 歌单新建 / 重命名 / 删除对话框。
    pub(crate) playlist_dialog: Option<PlaylistDialogState>,
    /// 歌单条目的更多操作菜单。
    pub(crate) playlist_menu: Option<PlaylistContextMenu>,
    playlist_service: Option<Arc<PlaylistService>>,
    /// 歌手聚合结果。为空且未加载过时由 [`Self::load_browse_entries`] 填充。
    pub(crate) artists: Arc<Vec<ArtistEntry>>,
    pub(crate) albums: Arc<Vec<AlbumEntry>>,
    pub(crate) genres: Arc<Vec<crate::domain::track::GenreEntry>>,
    pub(crate) folders: Arc<Vec<crate::domain::track::FolderEntry>>,
    /// 聚合数据的加载状态：避免每次切回入口都重跑聚合查询。
    browse_loaded_for: Option<SidebarItem>,
    /// 统计页数据；`None` 表示还没加载。
    pub(crate) stats: Option<LibraryStats>,
    /// 全库字母索引：`(字母, 该组第一首在全库排序中的偏移)`。
    ///
    /// 与 `loaded_tracks` 分开：分页一次只加载 50 首，索引条若按已加载窗口算，
    /// 用户会在滚到底之前只看到 A/B/C。这里持有的是全库聚合结果，
    /// 点字母时用它换算成全局 offset 再拉取对应页。
    pub(crate) title_index: Arc<Vec<(String, u64)>>,
    /// 全库总曲目数，索引跳转时要靠它判断目标页。
    pub(crate) title_index_total: usize,
    pub(crate) current_search_query: String,
    pub(crate) current_track_id: Option<TrackId>,
    pub(crate) play_mode: PlayMode,
    /// 当前列表排序；列头点击会改它。
    pub(crate) active_sort: TrackSort,
    /// 首页歌曲表筛选：全部 / 喜欢 / 最近添加。
    pub(crate) home_filter: HomeFilter,
    /// 首页歌曲表排序键。
    pub(crate) home_sort: HomeSort,
    /// 专辑库的筛选条件（设计稿 02 屏的 chip）。
    pub(crate) album_filter: crate::ui::components::album_grid::AlbumFilter,
    /// 专辑库的视图模式（网格 / 列表）。
    pub(crate) album_view: crate::ui::components::album_grid::AlbumViewMode,
    /// 专辑库排序方式。
    pub(crate) album_sort: crate::ui::components::album_grid::AlbumSort,
    /// 排序下拉是否展开。展开时浮层由 Root 顶层渲染（与右键菜单同一层）。
    pub(crate) album_sort_menu: Option<crate::ui::state::SortMenuAnchor>,
    /// 专辑库的页内搜索词（不参与全局搜索）。
    pub(crate) album_query: String,
    pub(crate) play_history: Vec<TrackId>,
    /// 真实播放队列：用户主动选歌时按当前模式生成，此后「下一首/上一首」只认它。
    pub(crate) play_queue: Vec<TrackSummary>,
    /// 当前曲目在 `play_queue` 中的下标。
    pub(crate) queue_index: Option<usize>,
    /// 随机模式的剩余池：一轮取完才重洗，保证一轮内不重复。
    pub(crate) shuffle_remaining: Vec<TrackId>,
    /// 随机模式的已播记录，重洗时用来做「最近别重复」的冷却。
    pub(crate) shuffle_recent: Vec<TrackId>,
    /// 「下一首播放」的临时队列：插播的歌播完即删，不污染主队列。
    pub(crate) temp_queue: Vec<TrackSummary>,
    /// 正在播放的临时曲目；用来避免插播把主队列重建掉。
    temp_playing: Option<TrackId>,
    /// 曲目右键菜单；`None` 表示未打开。
    pub(crate) context_menu: Option<TrackContextMenu>,
    /// 顶栏图标按钮的悬停跟踪器：供按钮悬停渐变使用。
    pub(crate) hover_tracker: HoverTracker,
    /// 当前列表窗口。用 `Arc<Vec<_>>` 而不是裸 `Vec`：列表每帧都要把数据交给
    /// `uniform_list` 的 `'static` 闭包，裸 `Vec` 只能整份克隆，Arc 只加引用计数。
    pub(crate) loaded_tracks: Arc<Vec<TrackSummary>>,
    /// `loaded_tracks[0]` 在完整查询结果中的下标；裁剪窗口后用于保持分页语义。
    pub(crate) loaded_start: usize,
    pub(crate) total_tracks: usize,
    pub(crate) current_offset: usize,
    pub(crate) is_loading_more: bool,
    pub(crate) is_scanning: bool,
    pub(crate) library_path: Option<PathBuf>,
    library_service: Option<Arc<LibraryService>>,
    has_total_tracks: bool,
    library_generation: u64,
    play_request_generation: u64,
    /// 每次发起播放意图时自增。异步补全曲目信息期间用户若又点了别的歌，
    /// 回来时代次已经变化，旧请求直接丢弃，避免「先点的后播」。
    play_intent_seq: u64,
    active_playback_generation: Option<u64>,
    /// 已计入播放次数的 Session。只有当前有效会话第一次进入 Playing 时才写入；
    /// Pause/Resume、Seek、重复进度及旧会话都不会再次计数。
    play_counted_session: Option<crate::base::bus::PlaybackSessionId>,
    pending_next_track: Option<bool>,
    /// 发起翻页时的队列代次；用户切歌 / 重建队列会推进代次，使旧的等待结果作废。
    pending_page_generation: Option<u64>,
    queue_generation: u64,
    pending_seek_playback: Option<(u64, TrackId, u64)>,
    user_stopped: bool,
}

impl std::fmt::Debug for UiState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UiState")
            .field("show_right_panel", &self.show_right_panel)
            .field("is_immersive", &self.is_immersive)
            .field("sidebar_selection", &self.sidebar_selection)
            .field("settings_tab", &self.settings_tab)
            .field("nav_history_len", &self.nav_history.len())
            .field("current_search_query", &self.current_search_query)
            .field("current_track_id", &self.current_track_id)
            .field("play_mode", &self.play_mode)
            .field("play_history", &self.play_history)
            .field("loaded_tracks", &self.loaded_tracks)
            .field("loaded_start", &self.loaded_start)
            .field("total_tracks", &self.total_tracks)
            .field("current_offset", &self.current_offset)
            .field("is_loading_more", &self.is_loading_more)
            .field("is_scanning", &self.is_scanning)
            .field("library_path", &self.library_path)
            .field("playlists", &self.playlists.len())
            .field("active_playlist", &self.active_playlist)
            .finish()
    }
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            show_right_panel: false,
            is_immersive: false,
            osd: None,
            osd_seq: 0,
            playback_unavailable: None,
            pending_toast: None,
            sidebar_selection: SidebarItem::LocalMusic,
            settings_tab: SettingsTab::General,
            nav_history: Vec::new(),
            browse_focus: None,
            playlists: Arc::new(Vec::new()),
            active_playlist: None,
            playlist_tracks: Arc::new(Vec::new()),
            playlist_filter: String::new(),
            playlist_chip: PlaylistChip::All,
            playlist_batch: false,
            playlist_import_open: false,
            playlist_selected: std::collections::HashSet::new(),
            queue_playlist: None,
            playlist_generation: 0,
            playlist_dialog: None,
            playlist_menu: None,
            playlist_service: None,
            artists: Arc::new(Vec::new()),
            albums: Arc::new(Vec::new()),
            genres: Arc::new(Vec::new()),
            folders: Arc::new(Vec::new()),
            browse_loaded_for: None,
            stats: None,
            title_index: Arc::new(Vec::new()),
            title_index_total: 0,
            current_search_query: String::new(),
            current_track_id: None,
            play_mode: PlayMode::LoopAll,
            active_sort: TrackSort::TitleAsc,
            home_filter: HomeFilter::All,
            home_sort: HomeSort::Title,
            // 两个默认值都取「不过滤 + 网格」，即设计稿的初始状态。
            album_filter: crate::ui::components::album_grid::AlbumFilter::All,
            album_view: crate::ui::components::album_grid::AlbumViewMode::Grid,
            album_sort: crate::ui::components::album_grid::AlbumSort::Name,
            album_sort_menu: None,
            album_query: String::new(),
            play_history: Vec::new(),
            play_queue: Vec::new(),
            queue_index: None,
            shuffle_remaining: Vec::new(),
            shuffle_recent: Vec::new(),
            temp_queue: Vec::new(),
            temp_playing: None,
            context_menu: None,
            hover_tracker: HoverTracker::default(),
            loaded_tracks: Arc::new(Vec::new()),
            loaded_start: 0,
            total_tracks: 0,
            current_offset: 0,
            is_loading_more: false,
            is_scanning: false,
            library_path: None,
            library_service: None,
            has_total_tracks: false,
            library_generation: 0,
            play_request_generation: 0,
            play_intent_seq: 0,
            active_playback_generation: None,
            play_counted_session: None,
            pending_next_track: None,
            pending_page_generation: None,
            queue_generation: 0,
            pending_seek_playback: None,
            user_stopped: false,
        }
    }
}

impl UiState {
    pub(crate) fn set_library_path(
        &mut self,
        library_path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if self.library_path != library_path {
            self.library_path = library_path;
            cx.notify();
        }
    }

    pub(crate) fn set_library_service(&mut self, library_service: Arc<LibraryService>) {
        if self.library_service.is_none() {
            self.library_service = Some(library_service);
        }
    }

    pub(crate) fn set_playlist_service(&mut self, playlist_service: Arc<PlaylistService>) {
        if self.playlist_service.is_none() {
            self.playlist_service = Some(playlist_service);
        }
    }

    /// 从数据库重新加载歌单列表（启动、增删改后调用）。
    pub(crate) fn load_playlists(&mut self, cx: &mut Context<Self>) {
        let Some(service) = self.playlist_service.clone() else {
            return;
        };
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = executor.spawn(async move { service.list() }).await;
            let _ = this.update(cx, |state, cx| {
                match result {
                    Ok(playlists) => state.playlists = Arc::new(playlists),
                    Err(error) => {
                        tracing::warn!(error = %error, "failed to load playlists");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 加载某个歌单的有序曲目。代次校验保证快速切换歌单时旧结果不会覆盖新页。
    pub(crate) fn load_playlist_tracks(&mut self, playlist_id: PlaylistId, cx: &mut Context<Self>) {
        let Some(service) = self.playlist_service.clone() else {
            return;
        };
        self.playlist_generation = self.playlist_generation.wrapping_add(1);
        let generation = self.playlist_generation;
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = executor
                .spawn(async move { service.tracks(playlist_id) })
                .await;
            let _ = this.update(cx, |state, cx| {
                if state.active_playlist != Some(playlist_id)
                    || state.playlist_generation != generation
                {
                    return;
                }
                match result {
                    Ok(tracks) => state.playlist_tracks = Arc::new(dedup_tracks(&tracks)),
                    Err(error) => {
                        tracing::warn!(error = %error, "failed to load playlist tracks");
                        state.playlist_tracks = Arc::new(Vec::new());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 打开歌单详情页（侧栏点击）。
    pub(crate) fn open_playlist(&mut self, id: PlaylistId, cx: &mut Context<Self>) {
        self.navigate(NavState::Playlist(id), cx);
        self.close_menus_for_navigation(cx);
    }

    /// 直接进入歌单页并安装播放队列（从侧栏菜单「播放歌单 / 随机播放」用）。
    ///
    /// 曲目已由调用方按歌单顺序取回：这里同步切换页面与数据，不再二次查询。
    /// 返回第一首曲目 ID；歌单为空时返回 `None`。
    pub(crate) fn enter_playlist(
        &mut self,
        playlist_id: PlaylistId,
        tracks: Vec<TrackSummary>,
        shuffle: bool,
        cx: &mut Context<Self>,
    ) -> Option<TrackId> {
        let current = self.current_nav();
        if current != NavState::Playlist(playlist_id) && self.nav_history.last() != Some(&current) {
            self.nav_history.push(current);
            if self.nav_history.len() > NAV_HISTORY_LIMIT {
                self.nav_history.remove(0);
            }
        }
        self.apply_nav(&NavState::Playlist(playlist_id));
        self.current_search_query.clear();
        self.playlist_filter.clear();
        self.clear_page_state();
        self.invalidate_pending_page();
        self.playlist_generation = self.playlist_generation.wrapping_add(1);
        let deduped = dedup_tracks(&tracks);
        let first = self.install_playlist_queue(&deduped, shuffle, cx);
        self.playlist_tracks = Arc::new(deduped);
        cx.notify();
        first
    }

    /// 用给定曲目顺序安装播放队列（歌单页的播放 / 随机播放）。
    ///
    /// 歌单内去重后按顺序入队；随机播放只在安装时打乱一次，随后沿用该顺序。
    pub(crate) fn install_playlist_queue(
        &mut self,
        tracks: &[TrackSummary],
        shuffle: bool,
        cx: &mut Context<Self>,
    ) -> Option<TrackId> {
        let mut queue = dedup_tracks(tracks);
        if queue.is_empty() {
            return None;
        }
        if shuffle {
            use rand::seq::SliceRandom as _;
            queue.shuffle(&mut rand::rng());
        }
        let first = queue[0].id;
        self.play_queue = queue;
        self.queue_index = Some(0);
        self.queue_playlist = self.active_playlist;
        self.pending_next_track = None;
        self.queue_generation = self.queue_generation.wrapping_add(1);
        cx.notify();
        Some(first)
    }

    /// 把一批曲目追加到播放队列末尾（去重、幂等），返回实际追加数量。
    pub(crate) fn append_tracks_to_queue(
        &mut self,
        tracks: Vec<TrackSummary>,
        cx: &mut Context<Self>,
    ) -> usize {
        let mut added = 0;
        for track in dedup_tracks(&tracks) {
            if self.play_queue.iter().any(|item| item.id == track.id) {
                continue;
            }
            self.play_queue.push(track);
            added += 1;
        }
        if added > 0 {
            self.trim_play_queue();
            self.queue_generation = self.queue_generation.wrapping_add(1);
            cx.notify();
        }
        added
    }

    /// 打开歌单条目的更多操作菜单。
    pub(crate) fn open_playlist_menu(
        &mut self,
        playlist_id: PlaylistId,
        position: gpui_kit::Point<gpui_kit::Pixels>,
        viewport: gpui_kit::Size<gpui_kit::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        self.playlist_menu = Some(PlaylistContextMenu {
            playlist_id,
            x: clamp_menu_axis(
                f32::from(position.x),
                f32::from(viewport.width),
                PLAYLIST_MENU_WIDTH,
            ),
            y: clamp_menu_axis(
                f32::from(position.y),
                f32::from(viewport.height),
                PLAYLIST_MENU_HEIGHT,
            ),
        });
        cx.notify();
    }

    pub(crate) fn close_playlist_menu(&mut self, cx: &mut Context<Self>) {
        if self.playlist_menu.take().is_some() {
            cx.notify();
        }
    }

    /// 打开新建 / 重命名 / 删除歌单对话框。
    pub(crate) fn open_playlist_dialog(
        &mut self,
        kind: PlaylistDialogKind,
        cx: &mut Context<Self>,
    ) {
        let value = match kind {
            PlaylistDialogKind::Rename(id) => self
                .playlists
                .iter()
                .find(|playlist| playlist.id == id)
                .map(|playlist| playlist.name.clone())
                .unwrap_or_default(),
            PlaylistDialogKind::Create | PlaylistDialogKind::Delete(_) => String::new(),
        };
        self.playlist_dialog = Some(PlaylistDialogState {
            kind,
            value,
            confirmed: false,
            error: None,
            needs_focus: true,
        });
        self.context_menu = None;
        self.playlist_menu = None;
        self.album_sort_menu = None;
        cx.notify();
    }

    pub(crate) fn close_playlist_dialog(&mut self, cx: &mut Context<Self>) {
        if self.playlist_dialog.take().is_some() {
            cx.notify();
        }
    }

    /// 根视图把输入框初始值写入并聚焦后，清掉一次性标记。
    pub(crate) fn mark_playlist_dialog_synced(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.playlist_dialog.as_mut()
            && dialog.needs_focus
        {
            dialog.needs_focus = false;
            cx.notify();
        }
    }

    pub(crate) fn set_playlist_dialog_value(&mut self, value: String, cx: &mut Context<Self>) {
        if let Some(dialog) = self.playlist_dialog.as_mut()
            && dialog.value != value
        {
            dialog.value = value;
            dialog.error = None;
            cx.notify();
        }
    }

    pub(crate) fn toggle_playlist_dialog_confirm(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.playlist_dialog.as_mut() {
            dialog.confirmed = !dialog.confirmed;
            dialog.error = None;
            cx.notify();
        }
    }

    pub(crate) fn toggle_track_submenu(&mut self, cx: &mut Context<Self>) {
        if let Some(menu) = self.context_menu.as_mut() {
            menu.submenu_open = !menu.submenu_open;
            cx.notify();
        }
    }

    /// 提交歌单对话框：校验在内存中同步完成，落库放到后台执行。
    pub(crate) fn submit_playlist_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.playlist_dialog.clone() else {
            return;
        };
        match dialog.kind {
            PlaylistDialogKind::Create | PlaylistDialogKind::Rename(_) => {
                let rename_id = match dialog.kind {
                    PlaylistDialogKind::Rename(id) => Some(id),
                    _ => None,
                };
                let normalized = match normalize_playlist_name(&dialog.value) {
                    Ok(name) => name,
                    Err(error) => {
                        if let Some(current) = self.playlist_dialog.as_mut() {
                            current.error = Some(error.to_string());
                        }
                        cx.notify();
                        return;
                    }
                };
                let duplicate = self.playlists.iter().any(|playlist| {
                    Some(playlist.id) != rename_id
                        && playlist.name.to_lowercase() == normalized.to_lowercase()
                });
                if duplicate {
                    if let Some(current) = self.playlist_dialog.as_mut() {
                        current.error = Some("已经有一个同名歌单，换个名称吧".to_owned());
                    }
                    cx.notify();
                    return;
                }
                let Some(service) = self.playlist_service.clone() else {
                    if let Some(current) = self.playlist_dialog.as_mut() {
                        current.error = Some("歌单服务尚未就绪".to_owned());
                    }
                    cx.notify();
                    return;
                };
                self.playlist_dialog = None;
                let requested = normalized;
                let executor = cx.background_executor().clone();
                cx.spawn(async move |this, cx| {
                    let result = executor
                        .spawn(async move {
                            match rename_id {
                                Some(id) => service
                                    .rename(id, &requested)
                                    .map(|()| (requested.clone(), false)),
                                None => service
                                    .create(&requested)
                                    .map(|playlist| (playlist.name, true)),
                            }
                        })
                        .await;
                    let _ = this.update(cx, |state, cx| {
                        match result {
                            Ok((name, created)) => {
                                if created {
                                    state.push_toast(
                                        format!("已新建歌单《{name}》 · 右键歌曲即可添加"),
                                        cx,
                                    );
                                } else {
                                    state.push_toast(format!("歌单已重命名为《{name}》"), cx);
                                }
                            }
                            Err(error) => state.push_toast(error.user_message(), cx),
                        }
                        state.load_playlists(cx);
                        if let Some(id) = state.active_playlist {
                            state.load_playlist_tracks(id, cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            PlaylistDialogKind::Delete(id) => {
                if !dialog.confirmed {
                    if let Some(current) = self.playlist_dialog.as_mut() {
                        current.error = Some("请先勾选确认，再删除歌单。".to_owned());
                    }
                    cx.notify();
                    return;
                }
                let name = self
                    .playlists
                    .iter()
                    .find(|playlist| playlist.id == id)
                    .map(|playlist| playlist.name.clone())
                    .unwrap_or_default();
                let Some(service) = self.playlist_service.clone() else {
                    if let Some(current) = self.playlist_dialog.as_mut() {
                        current.error = Some("歌单服务尚未就绪".to_owned());
                    }
                    cx.notify();
                    return;
                };
                self.playlist_dialog = None;
                let executor = cx.background_executor().clone();
                cx.spawn(async move |this, cx| {
                    let result = executor.spawn(async move { service.delete(id) }).await;
                    let _ = this.update(cx, |state, cx| {
                        match result {
                            Ok(()) => {
                                state.push_toast(format!("已删除歌单《{name}》"), cx);
                                if state.active_playlist == Some(id) {
                                    state.active_playlist = None;
                                    state.playlist_tracks = Arc::new(Vec::new());
                                    state.playlist_filter.clear();
                                    if state.queue_playlist == Some(id) {
                                        state.queue_playlist = None;
                                    }
                                    state.clear_page_state();
                                    state.load_next_page(cx);
                                    state.load_title_index(cx);
                                }
                                state.load_playlists(cx);
                            }
                            Err(error) => {
                                state.push_toast(error.user_message(), cx);
                                state.load_playlists(cx);
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    /// 把曲目加入某歌单（菜单子项「添加到歌单…」）。
    ///
    /// 加入前用内存里的歌单与曲目取提示所需的名字；数据库操作在后台完成，
    /// 重复加入按原型给出「已在歌单中」提示，不视为错误。
    pub(crate) fn add_track_to_playlist(
        &mut self,
        playlist_id: PlaylistId,
        track_id: TrackId,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        self.playlist_menu = None;
        let Some(service) = self.playlist_service.clone() else {
            self.push_toast("歌单服务尚未就绪", cx);
            cx.notify();
            return;
        };
        let Some(playlist_name) = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .map(|playlist| playlist.name.clone())
        else {
            self.push_toast("这个歌单已经不在了", cx);
            cx.notify();
            return;
        };
        let Some(track) = self.track_summary(track_id) else {
            self.push_toast("这首歌不在当前列表里", cx);
            cx.notify();
            return;
        };
        let title = track.title;
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = executor
                .spawn(async move { service.add_track(playlist_id, track_id) })
                .await;
            let _ = this.update(cx, |state, cx| {
                match result {
                    Ok(AddTrackOutcome::Added) => {
                        state.push_toast(format!("已把《{title}》加入《{playlist_name}》"), cx)
                    }
                    Ok(AddTrackOutcome::AlreadyExists) => {
                        state.push_toast(format!("《{title}》已在《{playlist_name}》中"), cx)
                    }
                    Ok(AddTrackOutcome::MissingPlaylist) => {
                        state.push_toast("这个歌单已经不在了", cx)
                    }
                    Ok(AddTrackOutcome::MissingTrack) => state.push_toast("这首歌已不在曲库", cx),
                    Err(error) => state.push_toast(error.user_message(), cx),
                }
                state.load_playlists(cx);
                if state.active_playlist == Some(playlist_id) {
                    state.load_playlist_tracks(playlist_id, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 从歌单移除曲目（歌单页曲目菜单的「从此歌单移除」）。
    pub(crate) fn remove_track_from_playlist(
        &mut self,
        playlist_id: PlaylistId,
        track_id: TrackId,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        self.playlist_menu = None;
        let Some(service) = self.playlist_service.clone() else {
            self.push_toast("歌单服务尚未就绪", cx);
            cx.notify();
            return;
        };
        let playlist_name = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .map(|playlist| playlist.name.clone())
            .unwrap_or_default();
        let title = self
            .track_summary(track_id)
            .map(|track| track.title)
            .unwrap_or_default();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = executor
                .spawn(async move { service.remove_track(playlist_id, track_id) })
                .await;
            let _ = this.update(cx, |state, cx| {
                match result {
                    Ok(()) => {
                        state.push_toast(format!("已从《{playlist_name}》移除《{title}》"), cx)
                    }
                    Err(error) => state.push_toast(error.user_message(), cx),
                }
                state.load_playlists(cx);
                if state.active_playlist == Some(playlist_id) {
                    state.load_playlist_tracks(playlist_id, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn set_playlist_filter(&mut self, value: String, cx: &mut Context<Self>) {
        if self.playlist_filter != value {
            self.playlist_filter = value;
            cx.notify();
        }
    }

    pub(crate) fn clear_playlist_filter(&mut self, cx: &mut Context<Self>) {
        if !self.playlist_filter.is_empty() {
            self.playlist_filter.clear();
            cx.notify();
        }
    }

    fn close_menus_for_navigation(&mut self, cx: &mut Context<Self>) {
        let had_menu = self.context_menu.take().is_some() || self.playlist_menu.take().is_some();
        self.album_sort_menu = None;
        if had_menu {
            cx.notify();
        }
    }

    pub(crate) fn apply_search(&mut self, query: String, cx: &mut Context<Self>) {
        if query == self.current_search_query {
            return;
        }

        // 搜索是全局曲库语义：在歌单页输入搜索词时退出歌单页，回到搜索结果。
        if !query.trim().is_empty() && self.active_playlist.take().is_some() {
            self.playlist_tracks = Arc::new(Vec::new());
            self.playlist_filter.clear();
        }
        self.current_search_query = query;
        self.invalidate_pending_page();
        self.play_history.clear();
        self.play_queue.clear();
        self.queue_index = None;
        self.queue_playlist = None;
        Arc::make_mut(&mut self.loaded_tracks).clear();
        self.loaded_start = 0;
        self.total_tracks = 0;
        self.current_offset = 0;
        self.is_loading_more = false;
        self.has_total_tracks = false;
        self.library_generation = self.library_generation.wrapping_add(1);
        cx.notify();
        if let Some(playlist_id) = self.active_playlist {
            self.load_playlist_tracks(playlist_id, cx);
        } else {
            self.load_next_page(cx);
        }
    }

    fn trim_loaded_tracks(&mut self) {
        if self.loaded_tracks.len() <= MAX_LOADED_TRACKS {
            return;
        }

        let center = self
            .loaded_tracks
            .iter()
            .position(|track| Some(track.id) == self.current_track_id)
            .unwrap_or(self.loaded_tracks.len().saturating_sub(1));
        let start = center.saturating_sub(LOADED_WINDOW);
        let end = center
            .saturating_add(LOADED_WINDOW)
            .min(self.loaded_tracks.len() - 1);
        let keep = end.saturating_sub(start) + 1;

        let tracks = Arc::make_mut(&mut self.loaded_tracks);
        tracks.drain(..start);
        tracks.truncate(keep);
        self.loaded_start = self.loaded_start.saturating_add(start);
    }

    /// 把播放队列收敛到 [`MAX_PLAY_QUEUE`] 以内。
    ///
    /// 只从**当前曲目之前**截断：那部分已经播过，删掉不影响「下一首」。
    /// 截断后同步左移 `queue_index`，否则下标会指向错误的歌。
    /// 极端情况（当前曲目就在队头、可删部分不够）改为截尾，保住当前曲目与后续顺序。
    fn trim_play_queue(&mut self) {
        let len = self.play_queue.len();
        if len <= MAX_PLAY_QUEUE {
            return;
        }

        let mut excess = len - MAX_PLAY_QUEUE;
        let removable = self.queue_index.unwrap_or(0).min(excess);
        if removable > 0 {
            self.play_queue.drain(..removable);
            if let Some(index) = self.queue_index.as_mut() {
                *index -= removable;
            }
            excess -= removable;
        }

        if excess > 0 {
            // 当前曲目在队头附近，前面没有可删的；只能丢弃尾部未播部分，
            // 绝不能把正在播放的曲目挤出队列。
            self.play_queue.truncate(MAX_PLAY_QUEUE);
        }
    }

    /// 当前视图对应的过滤条件。
    ///
    /// 优先级：搜索 > 下钻（歌手/专辑）> 侧栏入口。搜索优先是刻意的：
    /// 在「我的收藏」里搜索，语义是「在收藏里搜」。
    fn active_filter(&self) -> TrackFilter {
        let keyword = self.current_search_query.trim();
        if !keyword.is_empty() {
            return TrackFilter::Keyword(keyword.to_owned());
        }
        match &self.browse_focus {
            Some(BrowseFocus::Artist(name)) => return TrackFilter::Artist(name.clone()),
            Some(BrowseFocus::Album(name)) => return TrackFilter::Album(name.clone()),
            Some(BrowseFocus::Genre(name)) => return TrackFilter::Genre(name.clone()),
            Some(BrowseFocus::Folder(path)) => return TrackFilter::Folder(path.clone()),
            None => {}
        }
        match self.sidebar_selection {
            SidebarItem::Favorites => TrackFilter::FavoriteOnly,
            _ => TrackFilter::All,
        }
    }

    pub(crate) fn load_next_page(&mut self, cx: &mut Context<Self>) {
        if self.is_loading_more
            || self.is_scanning
            || (self.has_total_tracks && self.current_offset >= self.total_tracks)
        {
            return;
        }

        let Some(library_service) = self.library_service.clone() else {
            tracing::error!("cannot load library tracks: LibraryService is not configured");
            return;
        };

        self.is_loading_more = true;
        cx.notify();

        let offset = self.current_offset;
        let generation = self.library_generation;
        let filter = self.active_filter();
        // 身份副本：`filter` 会被移进后台任务，回填时还要用原值比对。
        let filter_key = filter.clone();
        let sort = self.active_sort;
        let is_search = matches!(filter, TrackFilter::Keyword(_));
        let load_total = !self.has_total_tracks && !is_search;
        let background_executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background_executor
                .spawn(async move {
                    let total = if load_total {
                        Some(library_service.count(&filter)?)
                    } else {
                        None
                    };
                    let tracks = library_service.page(&TrackQuery {
                        filter,
                        sort,
                        limit: TRACKS_PAGE_SIZE as u32,
                        offset: offset as u32,
                    })?;
                    Ok::<_, LibraryError>((total, tracks))
                })
                .await;

            match result {
                Ok((total, tracks)) => {
                    let page_len = tracks.len();
                    if let Err(error) = this.update(cx, |state, cx| {
                        // 双重闸门：代次拦「同一视图内的过期请求」，
                        // 视图键拦「代次碰巧相同但语义已变」的极端情况
                        // （例如代数回绕，或某条路径漏推进代次）。
                        if state.library_generation != generation
                            || !state.page_request_is_current(&filter_key, sort)
                        {
                            return;
                        }
                        if let Some(total) = total {
                            state.total_tracks = usize::try_from(total).unwrap_or(usize::MAX);
                            state.has_total_tracks = true;
                        }
                        state.current_offset = state.current_offset.saturating_add(page_len);
                        if is_search && page_len < TRACKS_PAGE_SIZE {
                            state.total_tracks = offset.saturating_add(page_len);
                            state.has_total_tracks = true;
                        }
                        Arc::make_mut(&mut state.loaded_tracks).extend(tracks);
                        state.trim_loaded_tracks();
                        state.is_loading_more = false;
                        cx.notify();
                    }) {
                        tracing::debug!(
                            error = %error,
                            "track page completed after the UI state was dropped"
                        );
                    }
                }
                Err(error) => {
                    tracing::error!(error = %error, "failed to load library track page");
                    if let Err(update_error) = this.update(cx, |state, cx| {
                        if state.library_generation != generation
                            || !state.page_request_is_current(&filter_key, sort)
                        {
                            return;
                        }
                        state.is_loading_more = false;
                        state.pending_next_track = None;
                        cx.notify();
                    }) {
                        tracing::debug!(
                            error = %update_error,
                            "track page failure arrived after the UI state was dropped"
                        );
                    }
                }
            }
        })
        .detach();
    }

    /// 在途分页结果是否仍属于当前视图。
    ///
    /// 代次校验能挡住绝大多数乱序返回，但「代次相同」并不等于「同一个查询」：
    /// 任何新增的切换路径只要漏掉推进代次，旧结果就会静默写进新列表。
    /// 这里再比一次过滤 + 排序身份，让这类漏改表现为「丢弃」而不是「串数据」。
    fn page_request_is_current(&self, filter: &TrackFilter, sort: TrackSort) -> bool {
        self.active_sort == sort && &self.active_filter() == filter
    }

    /// 扫描多个音乐目录（AppUI v1 多目录支持）：一次入库全部目录。
    pub(crate) fn scan_directories(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if self.is_scanning {
            return;
        }
        if paths.is_empty() {
            tracing::warn!("cannot scan library: no music directory has been selected");
            return;
        }

        let Some(library_service) = self.library_service.clone() else {
            tracing::error!("cannot scan library: LibraryService is not configured");
            return;
        };

        self.library_generation = self.library_generation.wrapping_add(1);
        self.invalidate_pending_page();
        self.play_history.clear();
        self.play_queue.clear();
        self.queue_index = None;
        self.is_loading_more = false;
        self.is_scanning = true;
        cx.notify();

        let generation = self.library_generation;
        let background_executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background_executor
                .spawn(async move { library_service.scan(&paths, &ScanControl::new()) })
                .await;

            // 已有扫描在跑（启动扫描未结束）：不是故障，提示用户稍候即可。
            let already_running = matches!(&result, Err(LibraryError::ScanAlreadyRunning));
            match &result {
                Ok(_) | Err(LibraryError::ScanAlreadyRunning) => {}
                Err(error) => tracing::error!(error = %error, "library scan failed"),
            }

            if let Err(error) = this.update(cx, |state, cx| {
                // 先无条件复位：即使代次已过期，也不能让界面永远停在「扫描中」。
                state.is_scanning = false;

                if state.library_generation != generation {
                    cx.notify();
                    return;
                }

                if already_running {
                    state.pending_toast = Some("曲库正在扫描中，请稍候".to_owned());
                    cx.notify();
                    return;
                }

                state.invalidate_pending_page();
                state.clear_page_state();
                cx.notify();
                state.load_next_page(cx);
            }) {
                tracing::debug!(error = %error, "library scan completed after the UI state was dropped");
            }
        })
        .detach();
    }

    /// 沉浸页与普通视图之间来回切换。
    /// 启动时带上播放器可用性，避免 UI 在播放器缺失时仍然可点。
    pub fn boot(playback_unavailable: Option<String>) -> Self {
        Self {
            playback_unavailable,
            ..Self::default()
        }
    }

    /// 播放器不可用原因；`None` 表示可用。
    pub fn playback_unavailable(&self) -> Option<&str> {
        self.playback_unavailable.as_deref()
    }

    /// 用户在没有音频设备时点了播放：登记一条提示，由 Root 转成 toast。
    pub fn notify_playback_unavailable(&mut self, cx: &mut Context<Self>) {
        self.pending_toast = Some("当前没有可用的音频输出设备".to_owned());
        cx.notify();
    }

    /// 取走待展示提示；Root 的事件泵每帧调用一次。
    pub fn take_pending_toast(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let toast = self.pending_toast.take();
        if toast.is_some() {
            cx.notify();
        }
        toast
    }

    /// 快捷键浮层文案；`show_osd` 写入后会自动清除。
    pub fn osd(&self) -> Option<&str> {
        self.osd.as_deref()
    }

    /// 展示一次快捷键提示，1.2 秒后自动消失。
    pub fn show_osd(&mut self, message: String, cx: &mut Context<Self>) {
        self.osd_seq = self.osd_seq.wrapping_add(1);
        let id = self.osd_seq;
        self.osd = Some(message);
        cx.notify();

        cx.spawn(async move |state, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1200))
                .await;
            let _ = state.update(cx, |state, cx| {
                if state.osd_seq == id {
                    state.osd = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn toggle_immersive(&mut self, cx: &mut Context<Self>) {
        self.set_immersive(!self.is_immersive, cx);
    }

    pub fn set_immersive(&mut self, immersive: bool, cx: &mut Context<Self>) {
        if self.is_immersive != immersive {
            self.is_immersive = immersive;
            cx.notify();
        }
    }

    pub fn current_nav(&self) -> NavState {
        if let Some(id) = self.active_playlist {
            return NavState::Playlist(id);
        }
        match &self.browse_focus {
            Some(BrowseFocus::Artist(name)) => NavState::Artist(name.clone()),
            Some(BrowseFocus::Album(name)) => NavState::Album(name.clone()),
            Some(BrowseFocus::Genre(name)) => NavState::Genre(name.clone()),
            Some(BrowseFocus::Folder(path)) => NavState::Folder(path.clone()),
            None if self.sidebar_selection == SidebarItem::Settings => {
                NavState::Settings(self.settings_tab)
            }
            None => NavState::Sidebar(self.sidebar_selection),
        }
    }

    pub fn can_go_back(&self) -> bool {
        // 设置页可以直接从齿轮进入，此时没有历史，但返回仍然应该可用。
        !self.nav_history.is_empty() || self.sidebar_selection == SidebarItem::Settings
    }

    /// 记录一次导航：先把当前位置压栈，再切换到目标位置并清空搜索列表。
    pub fn navigate(&mut self, target: NavState, cx: &mut Context<Self>) {
        let current = self.current_nav();
        if current == target {
            return;
        }
        // 同一位置连续压栈会把返回键变成「原地踏步」，先去重再压。
        if self.nav_history.last() != Some(&current) {
            self.nav_history.push(current);
            if self.nav_history.len() > NAV_HISTORY_LIMIT {
                self.nav_history.remove(0);
            }
        }
        self.apply_nav(&target);
        self.reset_list_for_navigation(cx);
    }

    pub fn navigate_settings_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        self.navigate(NavState::Settings(tab), cx);
    }

    pub fn go_back(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(previous) = self.nav_history.pop() else {
            // 从齿轮直接进入设置时导航栈是空的：返回落到音乐库，
            // 而不是让按钮看起来没反应。
            if self.sidebar_selection == SidebarItem::Settings {
                self.apply_nav(&NavState::Sidebar(SidebarItem::LocalMusic));
                self.reset_list_for_navigation(cx);
                return true;
            }
            return false;
        };
        self.apply_nav(&previous);
        self.reset_list_for_navigation(cx);
        // 返回也可能落到歌手 / 专辑 / 统计页，聚合数据同样要补。
        self.load_browse_data(cx);
        true
    }

    fn apply_nav(&mut self, nav: &NavState) {
        match nav {
            NavState::Sidebar(item) => {
                self.sidebar_selection = *item;
                self.browse_focus = None;
                self.active_playlist = None;
            }
            // 下钻到某个歌手 / 专辑 / 流派 / 文件夹：侧栏高亮仍停在入口上，列表按条件过滤。
            NavState::Artist(name) => {
                self.sidebar_selection = SidebarItem::Artists;
                self.browse_focus = Some(BrowseFocus::Artist(name.clone()));
                self.active_playlist = None;
            }
            NavState::Album(name) => {
                self.sidebar_selection = SidebarItem::Albums;
                self.browse_focus = Some(BrowseFocus::Album(name.clone()));
                self.active_playlist = None;
            }
            NavState::Genre(name) => {
                self.sidebar_selection = SidebarItem::Genres;
                self.browse_focus = Some(BrowseFocus::Genre(name.clone()));
                self.active_playlist = None;
            }
            NavState::Folder(path) => {
                self.sidebar_selection = SidebarItem::Folders;
                self.browse_focus = Some(BrowseFocus::Folder(path.clone()));
                self.active_playlist = None;
            }
            // 歌单页：保留侧栏主入口的选择值，但高亮由 active_playlist 接管。
            NavState::Playlist(id) => {
                if self.active_playlist != Some(*id) {
                    self.playlist_tracks = Arc::new(Vec::new());
                }
                self.active_playlist = Some(*id);
                self.browse_focus = None;
            }
            NavState::Settings(tab) => {
                self.sidebar_selection = SidebarItem::Settings;
                self.settings_tab = *tab;
                self.browse_focus = None;
                self.active_playlist = None;
            }
        }
    }

    fn reset_list_for_navigation(&mut self, cx: &mut Context<Self>) {
        self.close_menus_for_navigation(cx);
        if !self.current_search_query.is_empty() {
            self.apply_search(String::new(), cx);
            return;
        }
        self.clear_page_state();
        self.playlist_filter.clear();
        cx.notify();
        if let Some(playlist_id) = self.active_playlist {
            self.playlist_tracks = Arc::new(Vec::new());
            self.load_playlist_tracks(playlist_id, cx);
        } else {
            self.load_next_page(cx);
        }
    }

    /// 清空分页游标并推进代次，让在途的旧页结果失效。
    ///
    /// 只碰「列表分页」相关字段：搜索词、播放队列、当前曲目都保持原样。
    fn clear_page_state(&mut self) {
        Arc::make_mut(&mut self.loaded_tracks).clear();
        self.loaded_start = 0;
        self.total_tracks = 0;
        self.current_offset = 0;
        self.is_loading_more = false;
        self.has_total_tracks = false;
        self.library_generation = self.library_generation.wrapping_add(1);
    }

    /// 曲库内容变化（扫描入库完成）后重新加载第一页。
    ///
    /// 与 [`Self::reset_list_for_navigation`] 的区别：**保留当前搜索词**，
    /// 用户正在搜东西时扫描结束不该把搜索框和结果一起清掉；也**保留播放队列**，
    /// 启动扫描可能在用户正在播放时结束，清队列会把「下一首 / 上一首」弄断。
    pub(crate) fn reload_library(&mut self, cx: &mut Context<Self>) {
        self.invalidate_pending_page();
        self.clear_page_state();
        // 曲库内容变了，歌手 / 专辑聚合与统计都过期了：清标记，下次进入重查。
        self.browse_loaded_for = None;
        self.stats = None;
        self.load_playlists(cx);
        cx.notify();
        if let Some(playlist_id) = self.active_playlist {
            self.load_playlist_tracks(playlist_id, cx);
        } else {
            self.load_next_page(cx);
        }
        self.load_browse_data(cx);
        self.load_title_index(cx);
    }

    pub fn select_sidebar(&mut self, item: SidebarItem, cx: &mut Context<Self>) {
        self.navigate(NavState::Sidebar(item), cx);
        self.load_browse_data(cx);
    }

    /// 进入某个歌手的曲目列表。
    pub(crate) fn open_artist(&mut self, name: String, cx: &mut Context<Self>) {
        self.navigate(NavState::Artist(name), cx);
    }

    /// 进入某张专辑的曲目列表。
    pub(crate) fn open_album(&mut self, name: String, cx: &mut Context<Self>) {
        self.navigate(NavState::Album(name), cx);
    }

    /// 进入某个流派的曲目列表。
    pub(crate) fn open_genre(&mut self, name: String, cx: &mut Context<Self>) {
        self.navigate(NavState::Genre(name), cx);
    }

    /// 进入某个文件夹的曲目列表。
    pub(crate) fn open_folder(&mut self, path: String, cx: &mut Context<Self>) {
        self.navigate(NavState::Folder(path), cx);
    }

    /// 收藏写入成功后同步内存中的列表 / 歌单副本，只重绘受影响的列表。
    pub(crate) fn set_local_favorite(
        &mut self,
        id: TrackId,
        favorite: bool,
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        for track in Arc::make_mut(&mut self.loaded_tracks).iter_mut() {
            if track.id == id && track.favorite != favorite {
                track.favorite = favorite;
                changed = true;
            }
        }
        for track in Arc::make_mut(&mut self.playlist_tracks).iter_mut() {
            if track.id == id && track.favorite != favorite {
                track.favorite = favorite;
                changed = true;
            }
        }
        for track in self.play_queue.iter_mut().chain(self.temp_queue.iter_mut()) {
            if track.id == id && track.favorite != favorite {
                track.favorite = favorite;
                changed = true;
            }
        }
        if changed {
            self.pending_toast = Some(if favorite {
                "已添加到我的收藏".to_owned()
            } else {
                "已取消收藏".to_owned()
            });
            cx.notify();
        }
    }

    /// 按当前侧栏入口预取聚合数据（歌手 / 专辑 / 统计）。
    ///
    /// 只在该入口第一次进入时查一次：分组聚合是整表扫描，切来切去反复跑
    /// 没有意义。曲库变更（扫描完成）会清掉标记，下次进入自动重查。
    pub(crate) fn load_browse_data(&mut self, cx: &mut Context<Self>) {
        let target = self.sidebar_selection;
        let needs_artists = target == SidebarItem::Artists;
        // 首页 Hero 的「最近添加」复用专辑聚合结果，进入首页时一并加载。
        let needs_albums = target == SidebarItem::Albums || target == SidebarItem::LocalMusic;
        let needs_genres = target == SidebarItem::Genres;
        let needs_folders = target == SidebarItem::Folders;
        let needs_stats = target == SidebarItem::Statistics;
        if !needs_artists && !needs_albums && !needs_genres && !needs_folders && !needs_stats {
            return;
        }
        if self.browse_loaded_for == Some(target) {
            return;
        }

        let Some(library_service) = self.library_service.clone() else {
            return;
        };
        self.browse_loaded_for = Some(target);

        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = executor
                .spawn(async move {
                    if needs_artists {
                        return library_service.artists().map(BrowseData::Artists);
                    }
                    if needs_albums {
                        return library_service.albums().map(BrowseData::Albums);
                    }
                    if needs_genres {
                        return library_service.genres().map(BrowseData::Genres);
                    }
                    if needs_folders {
                        return library_service.folders().map(BrowseData::Folders);
                    }
                    // 播放次数是攒批写的（最多晚一个窗口），统计页前先落盘，
                    // 否则用户刚听的那几首不会计入。
                    if let Err(error) = library_service.flush_plays() {
                        tracing::warn!(error = %error, "failed to flush pending play counts");
                    }
                    library_service.stats().map(BrowseData::Stats)
                })
                .await;

            let _ = this.update(cx, |state, cx| {
                match result {
                    Ok(data) => state.apply_browse_data(data),
                    Err(error) => {
                        tracing::warn!(error = %error, "failed to load browse data");
                        // 失败时清掉标记，下次进入重试，而不是永久停在空白页。
                        state.browse_loaded_for = None;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_browse_data(&mut self, data: BrowseData) {
        match data {
            BrowseData::Artists(artists) => self.artists = Arc::new(artists),
            BrowseData::Albums(albums) => self.albums = Arc::new(albums),
            BrowseData::Genres(genres) => self.genres = Arc::new(genres),
            BrowseData::Folders(folders) => self.folders = Arc::new(folders),
            BrowseData::Stats(stats) => self.stats = Some(stats),
        }
    }

    /// 清空播放队列：保留当前正在播放的一首（若有），其余移除并提示。
    pub(crate) fn clear_play_queue(&mut self, cx: &mut Context<Self>) {
        if self.play_queue.is_empty() {
            return;
        }
        let current = self.current_track_id;
        self.play_queue.retain(|track| Some(track.id) == current);
        self.queue_index = if self.play_queue.is_empty() {
            None
        } else {
            Some(0)
        };
        self.temp_queue.clear();
        self.pending_toast = Some("已清空播放队列".to_owned());
        cx.notify();
    }

    /// 从播放队列移除单曲：正在播放的曲目不可移除；当前下标随之前移。
    pub(crate) fn remove_queue_track(&mut self, id: TrackId, cx: &mut Context<Self>) {
        if Some(id) == self.current_track_id {
            self.pending_toast = Some("正在播放的歌曲不能从队列移除".to_owned());
            cx.notify();
            return;
        }
        let Some(position) = self.play_queue.iter().position(|track| track.id == id) else {
            return;
        };
        self.play_queue.remove(position);
        if let Some(index) = self.queue_index.as_mut() {
            if *index > position {
                *index -= 1;
            }
            if *index >= self.play_queue.len() {
                *index = self.play_queue.len().saturating_sub(1);
            }
        }
        cx.notify();
    }

    pub(crate) fn set_playlist_chip(&mut self, chip: PlaylistChip, cx: &mut Context<Self>) {
        if self.playlist_chip != chip {
            self.playlist_chip = chip;
            self.pending_toast = Some(format!("筛选：{}", chip.label()));
            cx.notify();
        }
    }

    pub(crate) fn toggle_playlist_select(&mut self, id: TrackId, cx: &mut Context<Self>) {
        if !self.playlist_selected.remove(&id) {
            self.playlist_selected.insert(id);
        }
        cx.notify();
    }

    pub(crate) fn set_playlist_selection(&mut self, ids: &[TrackId], selected: bool) {
        if selected {
            self.playlist_selected.extend(ids.iter().copied());
        } else {
            for id in ids {
                self.playlist_selected.remove(id);
            }
        }
    }

    pub(crate) fn remove_selected_playlist_tracks(
        &mut self,
        playlist_id: PlaylistId,
        cx: &mut Context<Self>,
    ) {
        let ids: Vec<TrackId> = self.playlist_selected.drain().collect();
        if ids.is_empty() {
            self.pending_toast = Some("请先勾选要移除的歌曲".to_owned());
            cx.notify();
            return;
        }
        let count = ids.len();
        for id in ids {
            self.remove_track_from_playlist(playlist_id, id, cx);
        }
        self.pending_toast = Some(format!("已从歌单移除 {count} 首歌曲"));
        cx.notify();
    }

    pub(crate) fn toggle_playlist_batch(&mut self, cx: &mut Context<Self>) {
        self.playlist_batch = !self.playlist_batch;
        if !self.playlist_batch {
            self.playlist_selected.clear();
        }
        self.pending_toast = Some(if self.playlist_batch {
            "已进入批量管理：对当前筛选结果生效".to_owned()
        } else {
            "已退出批量管理".to_owned()
        });
        cx.notify();
    }

    pub(crate) fn set_playlist_import_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.playlist_import_open = open;
        cx.notify();
    }

    pub(crate) fn set_home_filter(&mut self, filter: HomeFilter, cx: &mut Context<Self>) {
        if self.home_filter != filter {
            self.home_filter = filter;
            self.pending_toast = Some(format!("筛选：{}", filter.label()));
            cx.notify();
        }
    }

    pub(crate) fn cycle_home_sort(&mut self, cx: &mut Context<Self>) {
        self.home_sort = self.home_sort.next();
        self.pending_toast = Some(format!("排序：{}", self.home_sort.label()));
        cx.notify();
    }

    /// 把当前播放队列保存为新歌单（名称冲突时自动追加序号），并刷新歌单列表。
    pub(crate) fn save_queue_as_playlist(&mut self, cx: &mut Context<Self>) {
        let Some(service) = self.playlist_service.clone() else {
            self.pending_toast = Some("歌单服务不可用".to_owned());
            cx.notify();
            return;
        };
        let ids: Vec<TrackId> = self.play_queue.iter().map(|track| track.id).collect();
        if ids.is_empty() {
            self.pending_toast = Some("队列为空，无法保存为歌单".to_owned());
            cx.notify();
            return;
        }
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = executor
                .spawn(async move {
                    let mut attempt = 1;
                    let playlist = loop {
                        let name = format!("播放队列 {attempt}");
                        match service.create(&name) {
                            Ok(playlist) => break Ok(playlist),
                            Err(crate::application::PlaylistError::DuplicateName)
                                if attempt < 99 =>
                            {
                                attempt += 1;
                            }
                            Err(error) => break Err(error),
                        }
                    }?;
                    for id in ids {
                        service.add_track(playlist.id, id)?;
                    }
                    service.list()
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                match result {
                    Ok(playlists) => {
                        state.playlists = Arc::new(playlists);
                        state.pending_toast = Some("已保存为歌单".to_owned());
                    }
                    Err(error) => {
                        state.pending_toast = Some(format!("保存为歌单失败：{error}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 启动时补齐侧栏计数：歌手 / 流派 / 文件夹聚合一次拉齐。
    ///
    /// 首页只加载专辑聚合，但原型侧栏需要显示各入口数量；这里与分页解耦，
    /// 单独在后台查询，不阻塞首屏。
    pub(crate) fn load_sidebar_aggregates(&mut self, cx: &mut Context<Self>) {
        let Some(library_service) = self.library_service.clone() else {
            return;
        };
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = executor
                .spawn(async move {
                    (
                        library_service.artists(),
                        library_service.genres(),
                        library_service.folders(),
                    )
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                if let Ok(artists) = result.0 {
                    state.artists = Arc::new(artists);
                }
                if let Ok(genres) = result.1 {
                    state.genres = Arc::new(genres);
                }
                if let Ok(folders) = result.2 {
                    state.folders = Arc::new(folders);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 加载全库字母索引。
    ///
    /// 与分页解耦：一次拿到「每个字母的第一首在哪」，索引条立刻完整显示，
    /// 不必等用户把 300 多首全部滚一遍。点字母时按 offset 直接拉对应页。
    pub(crate) fn load_title_index(&mut self, cx: &mut Context<Self>) {
        let Some(library_service) = self.library_service.clone() else {
            return;
        };
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = executor
                .spawn(async move { library_service.title_index() })
                .await;
            let _ = this.update(cx, |state, cx| {
                match result {
                    Ok(entries) => {
                        state.title_index_total = entries.len();
                        state.title_index = Arc::new(entries);
                    }
                    Err(error) => {
                        tracing::warn!(error = %error, "failed to load title index");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 按全库 offset 跳转，返回它在当前列表里的行号。
    ///
    /// 现在首屏一次性加载全部曲目，列表不再分页滚动追加。索引条给出的
    /// 全库偏移与列表下标一一对应，直接换算即可——不再需要重置窗口、
    /// 清空列表或重新加载（那会让列表高度跳动，也会让点击跳转失效）。
    pub(crate) fn jump_to_offset(&mut self, offset: usize, _cx: &mut Context<Self>) -> usize {
        if offset < self.loaded_start {
            // 目标已被滑动窗口裁掉的极端情况（曲库 > 600）：夹到窗口起点。
            return 0;
        }
        let row = offset.saturating_sub(self.loaded_start);
        row.min(self.loaded_tracks.len().saturating_sub(1))
    }

    /// 当前视图的曲目来源：歌单页用歌单有序曲目，其余页面用曲库分页窗口。
    fn source_tracks(&self) -> &[TrackSummary] {
        if self.active_playlist.is_some() {
            &self.playlist_tracks
        } else {
            &self.loaded_tracks
        }
    }

    /// 让队列跟随当前曲目：已在队列里就只挪下标；不在就按当前模式重建。
    ///
    /// 重建只发生在「用户点了队列外的歌」这一种情况，因此翻页加载不会打断正在播放的队列。
    /// 在歌单页切歌时队列必须来自该歌单（悬停/切页后仍保持歌单顺序）。
    fn sync_queue_with(&mut self, id: TrackId) {
        if let Some(playlist_id) = self.active_playlist {
            if self.queue_playlist == Some(playlist_id)
                && let Some(index) = self.play_queue.iter().position(|track| track.id == id)
            {
                self.queue_index = Some(index);
                return;
            }
            self.rebuild_queue(id);
            return;
        }
        if let Some(index) = self.play_queue.iter().position(|track| track.id == id) {
            self.queue_index = Some(index);
            return;
        }
        self.rebuild_queue(id);
    }

    /// 以 `anchor` 为基准重建队列：顺序模式按列表现序，随机模式打乱且 anchor 置顶。
    fn rebuild_queue(&mut self, anchor: TrackId) {
        let mut queue = self.source_tracks().to_vec();
        if queue.is_empty() {
            self.play_queue.clear();
            self.queue_index = None;
            return;
        }

        if self.play_mode == PlayMode::Shuffle {
            use rand::seq::SliceRandom as _;
            queue.shuffle(&mut rand::rng());
            if let Some(position) = queue.iter().position(|track| track.id == anchor) {
                queue.swap(0, position);
            }
        }

        self.queue_index = queue.iter().position(|track| track.id == anchor);
        self.play_queue = queue;
        self.queue_playlist = self.active_playlist;
        self.queue_generation = self.queue_generation.wrapping_add(1);
    }

    pub fn on_track_changed(
        &mut self,
        id: TrackId,
        record_history: bool,
        cx: &mut Context<Self>,
    ) -> u64 {
        self.invalidate_pending_page();
        self.pending_seek_playback = None;
        self.play_request_generation = self.play_request_generation.checked_add(1).unwrap_or(1);
        self.active_playback_generation = None;
        self.play_counted_session = None;
        self.user_stopped = false;
        // 插播曲目不属于主队列，标记在案，下面不重建队列。
        let is_temp = self.temp_playing == Some(id);
        if is_temp {
            self.temp_playing = None;
        }
        if record_history
            && self.current_track_id.is_some_and(|current| current != id)
            && let Some(current) = self.current_track_id
        {
            self.play_history.push(current);
            if self.play_history.len() > PLAY_HISTORY_LIMIT {
                self.play_history.remove(0);
            }
            if self.play_mode == PlayMode::Shuffle {
                self.shuffle_recent.push(current);
                if self.shuffle_recent.len() > SHUFFLE_RECENT_LIMIT {
                    self.shuffle_recent.remove(0);
                }
            }
        }
        self.current_track_id = Some(id);
        // 用户主动切歌使正在等待的翻页结果立即失效。
        self.queue_generation = self.queue_generation.wrapping_add(1);
        // 随机模式以洗牌池为准，队列不再代表播放顺序；插播曲目也不属于主队列。
        if !is_temp && self.play_mode != PlayMode::Shuffle {
            self.sync_queue_with(id);
        }
        cx.notify();
        self.play_request_generation
    }

    pub(crate) fn cycle_play_mode(&mut self, cx: &mut Context<Self>) {
        self.play_mode = self.play_mode.next();
        // 进入随机时立刻备好洗牌池；离开时清空，避免下次进来接着用旧池。
        if self.play_mode == PlayMode::Shuffle {
            self.refill_shuffle(self.current_track_id);
        } else {
            self.shuffle_remaining.clear();
        }
        // 队列必须立刻反映新模式的顺序，否则「下一首」会按旧模式走。
        if let Some(current) = self.current_track_id {
            self.rebuild_queue(current);
        }
        cx.notify();
    }

    pub(crate) fn play_mode(&self) -> PlayMode {
        self.play_mode
    }

    pub(crate) fn request_next_track(
        &mut self,
        automatic: bool,
        cx: &mut Context<Self>,
    ) -> Option<TrackId> {
        // 「下一首播放」优先于主队列：插播的歌播完即出队，主队列不受影响。
        if !self.temp_queue.is_empty() {
            let track = self.temp_queue.remove(0);
            self.temp_playing = Some(track.id);
            self.invalidate_pending_page();
            cx.notify();
            return Some(track.id);
        }

        if let Some(id) = self.next_track_candidate(automatic) {
            self.invalidate_pending_page();
            return Some(id);
        }

        if self.has_more_tracks() && !self.is_scanning {
            self.pending_next_track = Some(automatic);
            self.pending_page_generation = Some(self.queue_generation);
            self.load_next_page(cx);
        }
        None
    }

    pub(crate) fn request_previous_track(&mut self) -> Option<TrackId> {
        if self.source_tracks().is_empty() {
            return None;
        }

        // 随机模式的实际播放顺序由洗牌池决定，队列顺序不再代表「上一首」，
        // 只能回退到真实播放历史。
        if self.play_mode == PlayMode::Shuffle {
            while let Some(id) = self.play_history.pop() {
                if self.source_tracks().iter().any(|track| track.id == id) {
                    return Some(id);
                }
            }
            return None;
        }

        if !self.play_queue.is_empty() {
            let index = self.queue_index.or_else(|| {
                self.current_track_id
                    .and_then(|id| self.play_queue.iter().position(|track| track.id == id))
            })?;
            let previous = if index == 0 {
                self.play_queue.len() - 1
            } else {
                index - 1
            };
            return Some(self.play_queue[previous].id);
        }

        let current_index = self
            .current_track_id
            .and_then(|id| self.source_tracks().iter().position(|track| track.id == id));
        match current_index {
            Some(index) if index > 0 => Some(self.source_tracks()[index - 1].id),
            Some(_) if self.play_mode == PlayMode::LoopAll && !self.has_more_tracks() => {
                self.source_tracks().last().map(|track| track.id)
            }
            None => self.source_tracks().first().map(|track| track.id),
            _ => None,
        }
    }

    pub(crate) fn resolve_pending_next_track(&mut self, cx: &mut Context<Self>) -> Option<TrackId> {
        let automatic = self.pending_next_track?;
        if self.pending_page_is_stale() {
            // 用户已切歌 / 重建队列：这次翻页结果属于旧上下文，整批丢弃。
            self.invalidate_pending_page();
            return None;
        }
        if self.is_loading_more || self.is_scanning {
            return None;
        }

        // 新一页加载完成后把曲目接到队列尾部，保证续播顺序与面板显示一致。
        if !self.play_queue.is_empty() {
            for track in self.loaded_tracks.iter() {
                if !self.play_queue.iter().any(|item| item.id == track.id) {
                    self.play_queue.push(track.clone());
                }
            }
            // 追加后立刻收敛长度，队列不会随播放时长无限增长。
            self.trim_play_queue();
        }

        if let Some(id) = self.next_track_candidate(automatic) {
            self.invalidate_pending_page();
            return Some(id);
        }

        if self.has_more_tracks() {
            self.load_next_page(cx);
        } else {
            self.invalidate_pending_page();
        }
        None
    }

    /// 把一首歌插到「下一首播放」。
    ///
    /// 重复点同一首只保留一份；曲目不在当前窗口时返回 false，由调用方提示。
    pub(crate) fn enqueue_next(&mut self, id: TrackId, cx: &mut Context<Self>) -> bool {
        let Some(track) = self.track_summary(id) else {
            return false;
        };
        if self.temp_queue.iter().any(|item| item.id == id) {
            return true;
        }
        self.temp_queue.push(track);
        cx.notify();
        true
    }

    /// 打开曲目右键菜单。
    ///
    /// `viewport` 是窗口可用区域尺寸：菜单在打开时就夹到可见范围内，
    /// 保证点列表最底下那首歌时不会弹到窗口外面。渲染层不再做第二次夹取，
    /// 两边都夹会让菜单在边界处位置漂移。
    pub(crate) fn open_track_menu(
        &mut self,
        track_id: TrackId,
        position: gpui_kit::Point<gpui_kit::Pixels>,
        viewport: gpui_kit::Size<gpui_kit::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = Some(TrackContextMenu {
            track_id,
            x: clamp_menu_axis(f32::from(position.x), f32::from(viewport.width), MENU_WIDTH),
            y: clamp_menu_axis(
                f32::from(position.y),
                f32::from(viewport.height),
                MENU_HEIGHT,
            ),
            playlist_origin: self.active_playlist,
            submenu_open: false,
            viewport_width: f32::from(viewport.width),
            viewport_height: f32::from(viewport.height),
        });
        self.playlist_menu = None;
        cx.notify();
    }

    /// 记录图标按钮的悬停变化。
    ///
    /// 只保存「当前 / 上一个」，按钮本身保持无状态：
    /// 上一个 id 用来播放"离开"方向的渐变。
    pub(crate) fn set_hovered_icon(&mut self, id: Option<&'static str>, cx: &mut Context<Self>) {
        if self.hover_tracker.update(id) {
            cx.notify();
        }
    }

    /// 打开队列抽屉。
    pub(crate) fn open_queue_drawer(&mut self, cx: &mut Context<Self>) {
        if self.show_right_panel {
            return;
        }
        self.show_right_panel = true;
        cx.notify();
    }

    /// 关闭队列抽屉。
    ///
    /// 立即卸载，不做淡出：抽屉带全屏遮罩，一旦淡出状态卡住，遮罩会继续
    /// 吃掉所有点击，界面看起来像卡死。进场淡入保留。
    pub(crate) fn close_queue_drawer(&mut self, cx: &mut Context<Self>) {
        if self.show_right_panel {
            self.show_right_panel = false;
            cx.notify();
        }
    }

    /// 队列按钮：开 / 关。
    pub(crate) fn toggle_queue_drawer(&mut self, cx: &mut Context<Self>) {
        if self.show_right_panel {
            self.close_queue_drawer(cx);
        } else {
            self.open_queue_drawer(cx);
        }
    }

    /// 关闭曲目右键菜单。
    pub(crate) fn close_track_menu(&mut self, cx: &mut Context<Self>) {
        if self.context_menu.take().is_some() {
            cx.notify();
        }
    }

    /// 往界面推一条一次性提示（与播放器不可用的提示走同一条通道）。
    pub(crate) fn push_toast(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.pending_toast = Some(message.into());
        cx.notify();
    }

    /// 从洗牌池取下一首；池空时重洗一轮。
    fn next_shuffle_candidate(&mut self) -> Option<TrackId> {
        if self.shuffle_remaining.is_empty() {
            self.refill_shuffle(self.current_track_id);
        }
        if self.shuffle_remaining.is_empty() {
            // 列表里只剩当前这一首，重洗也会把它排除掉。
            return self.random_track_except(self.current_track_id);
        }
        Some(self.shuffle_remaining.remove(0))
    }

    /// 重洗：排除当前曲目，把最近听过的排到后面，并保证第一首不是上一轮最后一首。
    fn refill_shuffle(&mut self, anchor: Option<TrackId>) {
        use rand::seq::SliceRandom as _;

        let mut pool: Vec<TrackId> = self
            .source_tracks()
            .iter()
            .map(|track| track.id)
            .filter(|id| Some(*id) != anchor)
            .collect();
        if pool.is_empty() {
            self.shuffle_remaining.clear();
            return;
        }
        pool.shuffle(&mut rand::rng());

        let recent: Vec<TrackId> = self
            .shuffle_recent
            .iter()
            .rev()
            .take(SHUFFLE_COOLDOWN)
            .copied()
            .collect();
        if !recent.is_empty() {
            let (fresh, stale): (Vec<TrackId>, Vec<TrackId>) =
                pool.into_iter().partition(|id| !recent.contains(id));
            pool = fresh;
            pool.extend(stale);
        }

        if let Some(last) = self.shuffle_recent.last().copied()
            && pool.first() == Some(&last)
            && let Some(position) = pool.iter().position(|id| *id != last)
        {
            pool.swap(0, position);
        }

        self.shuffle_remaining = pool;
    }

    fn next_track_candidate(&mut self, automatic: bool) -> Option<TrackId> {
        if self.source_tracks().is_empty() {
            return None;
        }

        if automatic && self.play_mode == PlayMode::LoopOne {
            return self.current_track_id;
        }

        // 随机模式不看队列顺序：从剩余池里取，取空才重洗。
        if self.play_mode == PlayMode::Shuffle {
            return self.next_shuffle_candidate();
        }

        // 有真实队列时，顺序只认队列：随机模式在生成队列时就已打乱，
        // 因此「下一首」与「队列面板里显示的下一首」永远一致。
        if !self.play_queue.is_empty() {
            let index = self.queue_index.or_else(|| {
                self.current_track_id
                    .and_then(|id| self.play_queue.iter().position(|track| track.id == id))
            })?;
            if index + 1 < self.play_queue.len() {
                return Some(self.play_queue[index + 1].id);
            }
            // 队尾：顺序类模式且还有未加载的曲目时，先让上层翻页再续播，
            // 不要立刻回绕成"单页循环"。
            if self.play_mode != PlayMode::LoopOne && self.has_more_tracks() {
                return None;
            }
            return Some(self.play_queue[0].id);
        }

        let current_index = self
            .current_track_id
            .and_then(|id| self.source_tracks().iter().position(|track| track.id == id));
        match current_index {
            Some(index) if index + 1 < self.source_tracks().len() => {
                Some(self.source_tracks()[index + 1].id)
            }
            Some(_) if self.play_mode == PlayMode::LoopAll && !self.has_more_tracks() => {
                self.source_tracks().first().map(|track| track.id)
            }
            Some(_) => None,
            None => self.source_tracks().first().map(|track| track.id),
        }
    }

    fn random_track_except(&self, excluded: Option<TrackId>) -> Option<TrackId> {
        let candidates: Vec<_> = self
            .source_tracks()
            .iter()
            .filter(|track| Some(track.id) != excluded)
            .map(|track| track.id)
            .collect();
        if candidates.is_empty() {
            if excluded.is_some() && self.has_more_tracks() {
                None
            } else {
                self.source_tracks().first().map(|track| track.id)
            }
        } else {
            Some(candidates[rand::random_range(0..candidates.len())])
        }
    }

    fn has_more_tracks(&self) -> bool {
        // 歌单页的曲目一次全部取回，没有分页续播。
        if self.active_playlist.is_some() {
            return false;
        }
        !self.has_total_tracks || self.current_offset < self.total_tracks
    }

    pub(crate) fn is_current_play_request(&self, id: TrackId, generation: u64) -> bool {
        self.current_track_id == Some(id) && self.play_request_generation == generation
    }

    #[cfg(test)]
    pub(crate) fn seed_playback_session_for_test(&mut self, track: i64, session: u64) {
        self.current_track_id = Some(TrackId::from_raw(track));
        self.play_request_generation = session;
        self.active_playback_generation = Some(session);
    }

    #[cfg(test)]
    pub(crate) fn pending_seek_count_for_test(&self) -> usize {
        usize::from(self.pending_seek_playback.is_some())
    }

    pub(crate) fn playback_session(&self) -> crate::base::bus::PlaybackSessionId {
        crate::base::bus::PlaybackSessionId::from_raw(self.play_request_generation)
    }

    pub(crate) fn is_current_playback_session(
        &self,
        session: crate::base::bus::PlaybackSessionId,
    ) -> bool {
        session.is_some() && session == self.playback_session()
    }

    pub(crate) fn on_playback_status_changed(
        &mut self,
        session: crate::base::bus::PlaybackSessionId,
        status: crate::base::bus::PlaybackStatus,
    ) {
        if !self.is_current_playback_session(session) {
            return;
        }
        match status {
            crate::base::bus::PlaybackStatus::Playing
            | crate::base::bus::PlaybackStatus::Paused => {
                self.active_playback_generation = Some(session.raw());
            }
            crate::base::bus::PlaybackStatus::Error => {
                self.active_playback_generation = None;
                self.pending_seek_playback = None;
            }
            // A natural end emits Stopped immediately before Ended. Keep the
            // active request until Ended consumes it; Ended clears the marker.
            crate::base::bus::PlaybackStatus::Stopped
            | crate::base::bus::PlaybackStatus::Loading => {}
        }
    }

    /// 只在当前有效会话第一次出现 Playing 进度时调用一次 `mark_played`。
    ///
    /// `active_playback_generation` 证明 Actor 已真正发布过 Playing（选歌、
    /// Loading、路径失败不会设置它）；`play_counted_session` 则保证同一
    /// Session 的 Pause→Resume、Seek、重复 Playing 进度最多计数一次。
    /// 旧 Session 既不等于当前 Session，也过不了 active 校验，因此不会计数。
    pub(crate) fn record_playback_if_needed(
        &mut self,
        session: crate::base::bus::PlaybackSessionId,
        status: crate::base::bus::PlaybackStatus,
    ) {
        if status != crate::base::bus::PlaybackStatus::Playing
            || !self.is_current_playback_session(session)
            || !self.is_active_playback_request()
            || self.play_counted_session == Some(session)
        {
            return;
        }
        let Some(id) = self.current_track_id else {
            return;
        };
        let Some(library_service) = self.library_service.clone() else {
            return;
        };
        // 先占位再调用，保证即使发生重入或重复进度也最多计数一次。
        // mark_played 只进入现有 PlayBuffer，不在此处同步写 SQLite。
        self.play_counted_session = Some(session);
        if let Err(error) = library_service.mark_played(id) {
            tracing::warn!(error = %error, "failed to buffer play count");
        }
    }

    pub(crate) fn on_playback_failed(
        &mut self,
        session: crate::base::bus::PlaybackSessionId,
    ) -> bool {
        if !self.is_current_playback_session(session) {
            return false;
        }
        self.active_playback_generation = None;
        self.pending_seek_playback = None;
        true
    }

    pub(crate) fn on_playback_ended(
        &mut self,
        session: crate::base::bus::PlaybackSessionId,
    ) -> bool {
        if !self.is_active_playback_request() || session != self.playback_session() {
            return false;
        }
        self.active_playback_generation = None;
        true
    }

    /// 只给仍为当前请求的发送失败撤销 active；迟到失败不影响新曲。
    pub(crate) fn mark_play_request_failed(
        &mut self,
        id: TrackId,
        generation: u64,
    ) -> crate::base::bus::PlaybackSessionId {
        if self.is_current_play_request(id, generation) {
            self.active_playback_generation = None;
            self.pending_seek_playback = None;
            self.user_stopped = true;
            return self.playback_session();
        }
        crate::base::bus::PlaybackSessionId::default()
    }

    /// 登记一次播放意图，返回本次代次。
    pub(crate) fn begin_play_intent(&mut self) -> u64 {
        self.play_intent_seq = self.play_intent_seq.wrapping_add(1);
        self.play_intent_seq
    }

    /// 异步补全曲目信息返回后，用它判断用户是否已经发起了新的播放意图。
    pub(crate) fn is_current_play_intent(&self, intent: u64) -> bool {
        self.play_intent_seq == intent
    }

    /// 取播放所需的列表读模型。
    ///
    /// 先查当前列表窗口，再查播放队列：队列里的曲目可能早已滑出 600 条窗口，
    /// 但队列本身就持有完整的 `TrackSummary`，不必再回数据库。
    pub(crate) fn track_summary(&self, id: TrackId) -> Option<TrackSummary> {
        self.loaded_tracks
            .iter()
            .find(|track| track.id == id)
            .or_else(|| self.playlist_tracks.iter().find(|track| track.id == id))
            .or_else(|| self.play_queue.iter().find(|track| track.id == id))
            .cloned()
    }

    pub(crate) fn is_active_playback_request(&self) -> bool {
        self.active_playback_generation == Some(self.play_request_generation)
            && self.current_track_id.is_some()
    }

    /// 作废一次「等待翻页后续播」：连带清掉代次，避免旧结果回填。
    fn invalidate_pending_page(&mut self) {
        self.pending_next_track = None;
        self.pending_page_generation = None;
    }

    /// 等待中的翻页结果是否已过期（用户切歌或重建了队列）。
    fn pending_page_is_stale(&self) -> bool {
        self.pending_page_generation.is_some()
            && self.pending_page_generation != Some(self.queue_generation)
    }

    pub(crate) fn prepare_manual_seek(&mut self, request_id: u64) {
        self.invalidate_pending_page();
        self.pending_seek_playback = if self.user_stopped {
            None
        } else {
            self.current_track_id
                .map(|id| (request_id, id, self.play_request_generation))
        };
    }

    pub(crate) fn complete_manual_seek(&mut self, request_id: u64, _succeeded: bool) {
        if self
            .pending_seek_playback
            .is_some_and(|(pending_id, _, _)| pending_id == request_id)
        {
            self.pending_seek_playback = None;
        }
    }
}

/// 按曲目 ID 去重并保持首次出现的顺序（歌单播放队列用）。
fn dedup_tracks(tracks: &[TrackSummary]) -> Vec<TrackSummary> {
    let mut seen = std::collections::HashSet::new();
    tracks
        .iter()
        .filter(|track| seen.insert(track.id))
        .cloned()
        .collect()
}

/// 把一个坐标轴上的浮层起点夹到窗口内。
///
/// 规则：优先贴在鼠标位置；右侧/下方放不下时向左/上翻转；
/// 翻转仍放不下（窗口比菜单还小）就贴住起始边，至少让菜单左上角可见。
fn clamp_menu_axis(pointer: f32, viewport: f32, size: f32) -> f32 {
    let max_start = viewport - size - MENU_MARGIN;
    if pointer + size + MENU_MARGIN <= viewport {
        // 放得下：贴在鼠标右下，但不能跑到留白外。
        pointer.min(max_start.max(MENU_MARGIN))
    } else {
        // 放不下：翻到鼠标左侧/上方。
        (pointer - size)
            .max(MENU_MARGIN)
            .min(max_start.max(MENU_MARGIN))
    }
}
