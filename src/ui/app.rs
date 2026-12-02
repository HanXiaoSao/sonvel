use gpui_kit::{
    App, AppContext, Context, Entity, IntoElement, ParentElement, PathPromptOptions, Render, Styled,
    Window, div, px,
};

use crate::base::bus::AppEvent;
use crate::base::config::Config;
use crate::ui::actions::{UiAction, dispatch};
use crate::ui::components::player_bar::player_bar;
use crate::ui::components::progress_bar::{ProgressBarState, ProgressBarView};
use crate::ui::components::right_panel::right_panel;
use crate::ui::components::search_box::SearchBoxState;
use crate::ui::components::settings_view::settings_view;
use crate::ui::components::sidebar::sidebar;
use crate::ui::components::top_bar::top_bar;
use crate::ui::components::track_list::track_list;
use crate::ui::context::UiContext;
use crate::ui::state::{PanelKind, SidebarItem, UiState};
use crate::ui::theme::SkinPreset;

// Bound UI-thread work so event bursts cannot starve frame rendering.
const MAX_EVENTS_PER_FRAME: usize = 64;

pub struct Root {
    context: UiContext,
    progress_bar: Option<gpui_kit::Entity<ProgressBarState>>,
    progress_bar_view: Option<gpui_kit::Entity<ProgressBarView>>,
    search_box: Option<gpui_kit::Entity<SearchBoxState>>,
    initial_library_load_requested: bool,
}

impl Root {
    pub fn new(context: UiContext) -> Self {
        Self {
            context,
            progress_bar: None,
            progress_bar_view: None,
            search_box: None,
            initial_library_load_requested: false,
        }
    }

    pub fn apply_event(&mut self, event: AppEvent, cx: &mut App) -> Option<AppEvent> {
        let ui_state = self.context.ui.clone();
        match event {
            AppEvent::TrackChanged(id) => {
                ui_state.update(cx, |state, _| state.on_track_changed(id));
                None
            }
            AppEvent::PlaybackProgress(snapshot) => {
                ui_state.update(cx, |state, _| state.on_playback_snapshot(snapshot));
                None
            }
            unhandled => Some(unhandled),
        }
    }

    /// Consume at most one frame's events; remaining receiver items stay queued.
    pub fn consume_events(&mut self, cx: &mut App) -> Vec<AppEvent> {
        let receiver = self.context.services.events.clone();
        let mut unhandled = Vec::new();

        for event in receiver.try_iter().take(MAX_EVENTS_PER_FRAME) {
            if let Some(event) = self.apply_event(event, cx) {
                unhandled.push(event);
            }
        }

        unhandled
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let context = &self.context;
        let tokens = context.tokens(cx);
        if !self.initial_library_load_requested {
            let library_service = context.services.library.clone();
            let library_path = context.config.read(cx).library_paths.first().cloned();
            context.ui.update(cx, |state, cx| {
                state.set_library_service(library_service);
                state.set_library_path(library_path, cx);
                state.load_next_page(cx);
            });
            self.initial_library_load_requested = true;
        }
        let progress_bar = match &self.progress_bar {
            Some(progress_bar) => progress_bar.clone(),
            None => {
                let progress_bar = cx.new(|_| ProgressBarState::new());
                self.progress_bar = Some(progress_bar.clone());
                progress_bar
            }
        };
        let progress_bar_view = match &self.progress_bar_view {
            Some(progress_bar_view) => progress_bar_view.clone(),
            None => {
                let progress_bar_view =
                    cx.new(|_| ProgressBarView::new(progress_bar.clone(), tokens));
                self.progress_bar_view = Some(progress_bar_view.clone());
                progress_bar_view
            }
        };
        let search_box = match &self.search_box {
            Some(search_box) => search_box.clone(),
            None => {
                let ui_state = context.ui.clone();
                let search_box = cx.new(|cx| SearchBoxState::new(window, cx, ui_state, tokens));
                self.search_box = Some(search_box.clone());
                search_box
            }
        };
        search_box.update(cx, |state, cx| state.update_tokens(tokens, cx));
        let back_state = context.ui.clone();
        let toggle_state = context.ui.clone();
        let panel_state = context.ui.clone();
        let panel_kind = context.ui.read(cx).right_panel;
        let selected_sidebar = context.ui.read(cx).sidebar_selection;
        let is_scanning = context.ui.read(cx).is_scanning;
        let is_loading_tracks = context.ui.read(cx).is_loading_more;
        let current_search_query = context.ui.read(cx).current_search_query.clone();
        let skin_config = context.config.clone();
        let skin_theme = context.theme.clone();
        let track_state = context.ui.clone();

        let back_search_box = search_box.clone();
        let on_back = move |window: &mut Window, app: &mut App| {
            dispatch(UiAction::SetSearch(String::new()), &back_state, app);
            back_search_box.update(app, |state, cx| state.clear(window, cx));
        };
        let on_skin = move |app: &mut App| {
            let preset = SkinPreset::parse(&skin_config.read(app).skin_preset).next();
            let label = preset.as_str().to_owned();
            skin_config.update(app, |config, _| {
                config.skin_preset = label;
                let _ = config.save();
            });
            skin_theme.update(app, |theme, _| preset.apply(theme));
        };
        let on_toggle_panel = move |app: &mut App| {
            dispatch(UiAction::CycleRightPanel, &toggle_state, app);
        };
        let on_hide_panel = move |app: &mut App| {
            dispatch(UiAction::SetRightPanel(PanelKind::Hidden), &panel_state, app);
        };
        let main_content = match selected_sidebar {
            SidebarItem::Settings => {
                let library_path = context.ui.read(cx).library_path.clone();
                let config = context.config.clone();
                let ui_state = context.ui.clone();
                let on_select_dir = move |app: &mut App| {
                    prompt_for_library_path(config.clone(), ui_state.clone(), app);
                };
                let scan_state = context.ui.clone();
                let on_scan = move |app: &mut App| {
                    scan_state.update(app, |state, cx| state.scan_library(cx));
                };
                settings_view(
                    &tokens,
                    library_path.as_deref(),
                    is_scanning,
                    on_select_dir,
                    on_scan,
                )
                .into_any_element()
            }
            _ => {
                let on_load_more = move |app: &mut App| {
                    track_state.update(app, |state, cx| state.load_next_page(cx));
                };
                let state = context.ui.read(cx);
                track_list(
                    &tokens,
                    &state.loaded_tracks,
                    &current_search_query,
                    is_loading_tracks,
                    on_load_more,
                )
                .into_any_element()
            }
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(tokens.background)
            .child(top_bar(
                cx,
                &tokens,
                on_back,
                on_skin,
                on_toggle_panel,
                search_box,
            ))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(sidebar(
                        cx,
                        &tokens,
                        context.ui.read(cx).sidebar_selection,
                        {
                            let state = context.ui.clone();
                            move |item, app: &mut App| {
                                dispatch(UiAction::SelectSidebar(item), &state, app);
                            }
                        },
                    ))
                    .child(main_content)
                    .child(right_panel(cx, &tokens, panel_kind, on_hide_panel)),
            )
            .child(player_bar(cx, &tokens, progress_bar, progress_bar_view))
    }
}

fn prompt_for_library_path(config: Entity<Config>, ui_state: Entity<UiState>, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("选择音乐目录".into()),
    });
    cx.spawn(async move |cx| {
        let path = match paths.await {
            Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                Some(path) => path,
                None => {
                    tracing::warn!("folder picker returned no selected path");
                    return;
                }
            },
            Ok(Ok(None)) => return,
            Ok(Err(error)) => {
                tracing::error!(error = %error, "failed to open music directory picker");
                return;
            }
            Err(error) => {
                tracing::warn!(error = %error, "music directory picker response was dropped");
                return;
            }
        };

        let config_snapshot = config.update(cx, |config, _| {
            config.library_paths = vec![path.clone()];
            config.clone()
        });
        ui_state.update(cx, |state, cx| state.set_library_path(Some(path.clone()), cx));

        let background_executor = cx.background_executor().clone();
        background_executor
            .spawn(async move {
                if let Err(error) = config_snapshot.save() {
                    tracing::error!(error = %error, "failed to save selected music directory");
                }
            })
            .detach();
    })
    .detach();
}
