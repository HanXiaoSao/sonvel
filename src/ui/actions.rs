use gpui_kit::{App, Entity};

use crate::ui::state::{PanelKind, SidebarItem, UiState};

#[derive(Debug, Clone)]
pub enum UiAction {
    CycleRightPanel,
    SetRightPanel(PanelKind),
    SelectSidebar(SidebarItem),
    SetSearch(String),
}

pub fn dispatch(action: UiAction, state: &Entity<UiState>, cx: &mut App) {
    state.update(cx, |ui, cx| match action {
        UiAction::CycleRightPanel => ui.toggle_right_panel_view(cx),
        UiAction::SetRightPanel(panel) => {
            ui.set_right_panel(panel);
            cx.notify();
        }
        UiAction::SelectSidebar(item) => ui.select_sidebar(item, cx),
        UiAction::SetSearch(query) => ui.search_query = query,
    });
}
