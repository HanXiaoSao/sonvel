use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Context, RenderImage};

use crate::application::{LibraryError, LibraryService};
use crate::base::id::TrackId;
use crate::domain::ports::ScanControl;
use crate::domain::track::TrackSummary;

const TRACKS_PAGE_SIZE: usize = 50;
const PLAY_HISTORY_LIMIT: usize = 500;
/// 列表最多保留当前曲目上下各 200 首，避免长曲库无限增长。
const MAX_LOADED_TRACKS: usize = 600;
const LOADED_WINDOW: usize = 200;
const NAV_HISTORY_LIMIT: usize = 64;
/// 播放队列上限。顺序播放翻页时会把新曲目接到队尾，不设上限的话
/// 队列会随播放时长无限增长（内存与队列面板的渲染都顶不住）。
const MAX_PLAY_QUEUE: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKind {
    Hidden,
    NowPlaying,
    Queue,
}

#[cfg(test)]
mod tests {
    use super::{MAX_PLAY_QUEUE, PlayMode, UiState};
    use crate::base::id::TrackId;
    use crate::domain::track::TrackSummary;
    use std::sync::Arc;
    use std::time::Duration;

    fn track(id: i64) -> TrackSummary {
        TrackSummary {
            id: TrackId::from_raw(id),
            title: format!("Track {id}"),
            artist: "Artist".to_owned(),
            album: "Album".to_owned(),
            duration: Duration::from_secs(60),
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
        state.current_track_id = Some(TrackId::from_raw(3));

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
            Self::LoopAll => "列表循环",
            Self::LoopOne => "单曲循环",
            Self::Shuffle => "随机",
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

/// 设置页当前 Tab。放在领域状态层，供导航栈与设置页共用。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Library,
    Appearance,
    Hotkeys,
}

/// 可回退的导航位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavState {
    Sidebar(SidebarItem),
    Settings(SettingsTab),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarItem {
    LocalMusic,
    Artists,
    Albums,
    Playlists,
    Folders,
    Settings,
}

impl SidebarItem {
    pub const ALL: [Self; 5] = [
        Self::LocalMusic,
        Self::Artists,
        Self::Albums,
        Self::Playlists,
        Self::Folders,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::LocalMusic => "本地音乐",
            Self::Artists => "歌手",
            Self::Albums => "专辑",
            Self::Playlists => "歌单",
            Self::Folders => "文件夹",
            Self::Settings => "设置",
        }
    }
}

#[derive(Clone)]
pub struct UiState {
    pub right_panel: PanelKind,
    pub show_left_sidebar: bool,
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
    pub(crate) current_search_query: String,
    pub(crate) current_track_id: Option<TrackId>,
    pub(crate) play_mode: PlayMode,
    pub(crate) play_history: Vec<TrackId>,
    /// 真实播放队列：用户主动选歌时按当前模式生成，此后「下一首/上一首」只认它。
    pub(crate) play_queue: Vec<TrackSummary>,
    /// 当前曲目在 `play_queue` 中的下标。
    pub(crate) queue_index: Option<usize>,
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
            .field("right_panel", &self.right_panel)
            .field("show_left_sidebar", &self.show_left_sidebar)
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
            .finish()
    }
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            right_panel: PanelKind::NowPlaying,
            show_left_sidebar: true,
            show_right_panel: true,
            is_immersive: false,
            osd: None,
            osd_seq: 0,
            playback_unavailable: None,
            pending_toast: None,
            sidebar_selection: SidebarItem::LocalMusic,
            settings_tab: SettingsTab::Library,
            nav_history: Vec::new(),
            current_search_query: String::new(),
            current_track_id: None,
            play_mode: PlayMode::LoopAll,
            play_history: Vec::new(),
            play_queue: Vec::new(),
            queue_index: None,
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

    pub(crate) fn apply_search(&mut self, query: String, cx: &mut Context<Self>) {
        if query == self.current_search_query {
            return;
        }

        self.current_search_query = query;
        self.invalidate_pending_page();
        self.play_history.clear();
        self.play_queue.clear();
        self.queue_index = None;
        Arc::make_mut(&mut self.loaded_tracks).clear();
        self.loaded_start = 0;
        self.total_tracks = 0;
        self.current_offset = 0;
        self.is_loading_more = false;
        self.has_total_tracks = false;
        self.library_generation = self.library_generation.wrapping_add(1);
        cx.notify();
        self.load_next_page(cx);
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
        let search_query = self.current_search_query.clone();
        let is_search = !search_query.trim().is_empty();
        let load_total = !self.has_total_tracks && !is_search;
        let background_executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background_executor
                .spawn(async move {
                    let total = if load_total {
                        Some(library_service.total()?)
                    } else {
                        None
                    };
                    let tracks = library_service.query_tracks_page(
                        offset,
                        TRACKS_PAGE_SIZE,
                        Some(&search_query),
                    )?;
                    Ok::<_, LibraryError>((total, tracks))
                })
                .await;

            match result {
                Ok((total, tracks)) => {
                    let page_len = tracks.len();
                    if let Err(error) = this.update(cx, |state, cx| {
                        if state.library_generation != generation {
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
                        if state.library_generation != generation {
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

    pub(crate) fn scan_library(&mut self, cx: &mut Context<Self>) {
        if self.is_scanning {
            return;
        }

        let Some(library_path) = self.library_path.clone() else {
            tracing::warn!("cannot scan library: no music directory has been selected");
            return;
        };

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
                .spawn(async move {
                    library_service.scan(&[library_path], &ScanControl::new())
                })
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

    pub fn toggle_left_sidebar(&mut self, cx: &mut Context<Self>) {
        self.show_left_sidebar = !self.show_left_sidebar;
        cx.notify();
    }

    pub fn toggle_right_panel_visible(&mut self, cx: &mut Context<Self>) {
        self.show_right_panel = !self.show_right_panel;
        cx.notify();
    }

    /// 右侧面板头部的视图切换：正在播放 ↔ 播放队列（不会切到隐藏态）。
    pub fn toggle_right_panel_view(&mut self, cx: &mut Context<Self>) {
        self.right_panel = match self.right_panel {
            PanelKind::Queue => PanelKind::NowPlaying,
            PanelKind::NowPlaying | PanelKind::Hidden => PanelKind::Queue,
        };
        self.show_right_panel = true;
        cx.notify();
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
        if self.sidebar_selection == SidebarItem::Settings {
            NavState::Settings(self.settings_tab)
        } else {
            NavState::Sidebar(self.sidebar_selection)
        }
    }

    pub fn can_go_back(&self) -> bool {
        !self.nav_history.is_empty()
    }

    /// 记录一次导航：先把当前位置压栈，再切换到目标位置并清空搜索列表。
    pub fn navigate(&mut self, target: NavState, cx: &mut Context<Self>) {
        let current = self.current_nav();
        if current == target {
            return;
        }
        if self.nav_history.last() != Some(&current) {
            self.nav_history.push(current);
            if self.nav_history.len() > NAV_HISTORY_LIMIT {
                self.nav_history.remove(0);
            }
        }
        self.apply_nav(target);
        self.reset_list_for_navigation(cx);
    }

    pub fn navigate_settings_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        self.navigate(NavState::Settings(tab), cx);
    }

    pub fn go_back(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(previous) = self.nav_history.pop() else {
            return false;
        };
        self.apply_nav(previous);
        self.reset_list_for_navigation(cx);
        true
    }

    fn apply_nav(&mut self, nav: NavState) {
        match nav {
            NavState::Sidebar(item) => self.sidebar_selection = item,
            NavState::Settings(tab) => {
                self.sidebar_selection = SidebarItem::Settings;
                self.settings_tab = tab;
            }
        }
    }

    fn reset_list_for_navigation(&mut self, cx: &mut Context<Self>) {
        if !self.current_search_query.is_empty() {
            self.apply_search(String::new(), cx);
            return;
        }
        self.clear_page_state();
        cx.notify();
        self.load_next_page(cx);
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
        cx.notify();
        self.load_next_page(cx);
    }

    pub fn select_sidebar(&mut self, item: SidebarItem, cx: &mut Context<Self>) {
        self.navigate(NavState::Sidebar(item), cx);
    }

    /// 让队列跟随当前曲目：已在队列里就只挪下标；不在就按当前模式重建。
    ///
    /// 重建只发生在「用户点了队列外的歌」这一种情况，因此翻页加载不会打断正在播放的队列。
    fn sync_queue_with(&mut self, id: TrackId) {
        if let Some(index) = self.play_queue.iter().position(|track| track.id == id) {
            self.queue_index = Some(index);
            return;
        }
        self.rebuild_queue(id);
    }

    /// 以 `anchor` 为基准重建队列：顺序模式按列表现序，随机模式打乱且 anchor 置顶。
    fn rebuild_queue(&mut self, anchor: TrackId) {
        let mut queue = (*self.loaded_tracks).clone();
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
        self.play_request_generation = self.play_request_generation.wrapping_add(1);
        if record_history
            && self.current_track_id.is_some_and(|current| current != id)
            && let Some(current) = self.current_track_id
        {
            self.play_history.push(current);
            if self.play_history.len() > PLAY_HISTORY_LIMIT {
                self.play_history.remove(0);
            }
        }
        self.current_track_id = Some(id);
        // 用户主动切歌使正在等待的翻页结果立即失效。
        self.queue_generation = self.queue_generation.wrapping_add(1);
        self.sync_queue_with(id);
        cx.notify();
        self.play_request_generation
    }

    pub(crate) fn cycle_play_mode(&mut self, cx: &mut Context<Self>) {
        self.play_mode = self.play_mode.next();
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
        if self.loaded_tracks.is_empty() {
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

        if self.play_mode == PlayMode::Shuffle {
            while let Some(id) = self.play_history.pop() {
                if self.loaded_tracks.iter().any(|track| track.id == id) {
                    return Some(id);
                }
            }
            return None;
        }

        let current_index = self
            .current_track_id
            .and_then(|id| self.loaded_tracks.iter().position(|track| track.id == id));
        match current_index {
            Some(index) if index > 0 => Some(self.loaded_tracks[index - 1].id),
            Some(_) if self.play_mode == PlayMode::LoopAll && !self.has_more_tracks() => {
                self.loaded_tracks.last().map(|track| track.id)
            }
            None => self.loaded_tracks.first().map(|track| track.id),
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

    fn next_track_candidate(&self, automatic: bool) -> Option<TrackId> {
        if self.loaded_tracks.is_empty() {
            return None;
        }

        if automatic && self.play_mode == PlayMode::LoopOne {
            return self.current_track_id;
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

        if self.play_mode == PlayMode::Shuffle {
            return self.random_track_except(self.current_track_id);
        }

        let current_index = self
            .current_track_id
            .and_then(|id| self.loaded_tracks.iter().position(|track| track.id == id));
        match current_index {
            Some(index) if index + 1 < self.loaded_tracks.len() => {
                Some(self.loaded_tracks[index + 1].id)
            }
            Some(_) if self.play_mode == PlayMode::LoopAll && !self.has_more_tracks() => {
                self.loaded_tracks.first().map(|track| track.id)
            }
            Some(_) => None,
            None => self.loaded_tracks.first().map(|track| track.id),
        }
    }

    fn random_track_except(&self, excluded: Option<TrackId>) -> Option<TrackId> {
        let candidates: Vec<_> = self
            .loaded_tracks
            .iter()
            .filter(|track| Some(track.id) != excluded)
            .map(|track| track.id)
            .collect();
        if candidates.is_empty() {
            if excluded.is_some() && self.has_more_tracks() {
                None
            } else {
                self.loaded_tracks.first().map(|track| track.id)
            }
        } else {
            Some(candidates[rand::random_range(0..candidates.len())])
        }
    }

    fn has_more_tracks(&self) -> bool {
        !self.has_total_tracks || self.current_offset < self.total_tracks
    }

    pub(crate) fn is_current_play_request(&self, id: TrackId, generation: u64) -> bool {
        self.current_track_id == Some(id) && self.play_request_generation == generation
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
            .or_else(|| self.play_queue.iter().find(|track| track.id == id))
            .cloned()
    }

    pub(crate) fn mark_playback_started(&mut self, id: TrackId, generation: u64) {
        if self.is_current_play_request(id, generation) {
            self.active_playback_generation = Some(generation);
            self.pending_seek_playback = None;
            self.user_stopped = false;
        }
    }

    pub(crate) fn is_active_playback_request(&self) -> bool {
        self.active_playback_generation == Some(self.play_request_generation)
            && self.current_track_id.is_some()
    }

    pub(crate) fn clear_active_playback(&mut self) {
        self.active_playback_generation = None;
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
        self.active_playback_generation = None;
        self.pending_seek_playback = if self.user_stopped {
            None
        } else {
            self.current_track_id
                .map(|id| (request_id, id, self.play_request_generation))
        };
    }

    pub(crate) fn complete_manual_seek(&mut self, request_id: u64, succeeded: bool) {
        let Some((pending_id, track_id, generation)) = self.pending_seek_playback else {
            return;
        };
        if pending_id == request_id {
            self.pending_seek_playback = None;
            if succeeded {
                self.mark_playback_started(track_id, generation);
            }
        }
    }
}
