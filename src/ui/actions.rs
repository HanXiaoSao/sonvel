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
    state.update(cx, |ui, _| match action {
        UiAction::CycleRightPanel => ui.cycle_right_panel(),
        UiAction::SetRightPanel(panel) => ui.set_right_panel(panel),
        UiAction::SelectSidebar(item) => ui.select_sidebar(item),
        UiAction::SetSearch(query) => ui.search_query = query,
    });
}
