use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::Context;

use crate::application::{LibraryError, LibraryService};
use crate::base::id::TrackId;
use crate::domain::ports::ScanControl;
use crate::domain::track::TrackSummary;

pub use crate::base::bus::{PlaybackSnapshot, PlaybackStatus};

const TRACKS_PAGE_SIZE: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKind {
    Hidden,
    NowPlaying,
    Queue,
}

impl PanelKind {
    pub fn next(self) -> Self {
        match self {
            Self::Hidden => Self::NowPlaying,
            Self::NowPlaying => Self::Queue,
            Self::Queue => Self::Hidden,
        }
    }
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
    pub sidebar_selection: SidebarItem,
    pub search_query: String,
    pub(crate) current_search_query: String,
    pub(crate) current_track_id: Option<TrackId>,
    pub(crate) playback_snapshot: PlaybackSnapshot,
    pub(crate) loaded_tracks: Vec<TrackSummary>,
    pub(crate) total_tracks: usize,
    pub(crate) current_offset: usize,
    pub(crate) is_loading_more: bool,
    pub(crate) is_scanning: bool,
    pub(crate) library_path: Option<PathBuf>,
    library_service: Option<Arc<LibraryService>>,
    has_total_tracks: bool,
    library_generation: u64,
}

impl std::fmt::Debug for UiState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UiState")
            .field("right_panel", &self.right_panel)
            .field("sidebar_selection", &self.sidebar_selection)
            .field("search_query", &self.search_query)
            .field("current_search_query", &self.current_search_query)
            .field("current_track_id", &self.current_track_id)
            .field("playback_snapshot", &self.playback_snapshot)
            .field("loaded_tracks", &self.loaded_tracks)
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
            sidebar_selection: SidebarItem::LocalMusic,
            search_query: String::new(),
            current_search_query: String::new(),
            current_track_id: None,
            playback_snapshot: PlaybackSnapshot::default(),
            loaded_tracks: Vec::new(),
            total_tracks: 0,
            current_offset: 0,
            is_loading_more: false,
            is_scanning: false,
            library_path: None,
            library_service: None,
            has_total_tracks: false,
            library_generation: 0,
        }
    }
}

impl UiState {
    pub(crate) fn set_library_path(&mut self, library_path: Option<PathBuf>, cx: &mut Context<Self>) {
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

        self.search_query.clone_from(&query);
        self.current_search_query = query;
        self.loaded_tracks.clear();
        self.total_tracks = 0;
        self.current_offset = 0;
        self.is_loading_more = false;
        self.has_total_tracks = false;
        self.library_generation = self.library_generation.wrapping_add(1);
        cx.notify();
        self.load_next_page(cx);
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
                        state.loaded_tracks.extend(tracks);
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

            if let Err(error) = &result {
                tracing::error!(error = %error, "library scan failed");
            }

            if let Err(error) = this.update(cx, |state, cx| {
                if state.library_generation != generation {
                    return;
                }

                state.library_generation = state.library_generation.wrapping_add(1);
                state.is_scanning = false;
                state.loaded_tracks.clear();
                state.total_tracks = 0;
                state.current_offset = 0;
                state.is_loading_more = false;
                state.has_total_tracks = false;
                state.load_next_page(cx);
            }) {
                tracing::debug!(error = %error, "library scan completed after the UI state was dropped");
            }
        })
        .detach();
    }

    pub fn cycle_right_panel(&mut self) {
        self.right_panel = self.right_panel.next();
    }

    pub fn set_right_panel(&mut self, panel: PanelKind) {
        self.right_panel = panel;
    }

    pub fn select_sidebar(&mut self, item: SidebarItem) {
        self.sidebar_selection = item;
    }

    pub fn on_track_changed(&mut self, id: TrackId) {
        self.current_track_id = Some(id);
        self.playback_snapshot.position = Duration::ZERO;
    }

    pub fn on_playback_snapshot(&mut self, snapshot: PlaybackSnapshot) {
        self.playback_snapshot = snapshot;
    }

    pub fn on_stopped(&mut self) {
        self.current_track_id = None;
        self.playback_snapshot.status = PlaybackStatus::Stopped;
        self.playback_snapshot.position = Duration::ZERO;
    }
}
