use gpui_kit::{App, Entity};

use crate::ui::state::{SidebarItem, UiState};

/// UI 动作。
///
/// 只保留真正被 `dispatch` 调用的变体：右面板切换与搜索都已直接走 `UiState` 的方法，
/// 再包一层枚举只会留下「看起来能用、其实没人调」的死分支。
#[derive(Debug, Clone)]
pub enum UiAction {
    SelectSidebar(SidebarItem),
}

pub fn dispatch(action: UiAction, state: &Entity<UiState>, cx: &mut App) {
    state.update(cx, |ui, cx| match action {
        UiAction::SelectSidebar(item) => ui.select_sidebar(item, cx),
    });
}
