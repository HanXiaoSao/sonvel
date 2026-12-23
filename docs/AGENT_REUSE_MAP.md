# Sonvel Agent 复用地图（已有能力与封装）

> 用途：Agent 开工前先查这里，**优先复用已有实现，不要为同一件事再造第二套**。
> 本文件描述当前实现的复用规则，不新增框架、不改代码；行号/签名以当前源码为准。
> UI 重设计、播放稳定性、统计口径修复都在同一代码库里继续做，不能另起平行实现。
>
> 最近核对：2026-12-23（依据 12-23 代码体检与 A-2 列表样式接入后的源码：`context.rs`/`theme.rs`/`track_list.rs`/`thumbnail.rs`/`detail_header.rs`/`now_playing.rs`/`state.rs`/`config.rs`/`app.rs`）。
> A-1/A-2 已落盘但尚未做真实窗口验收；若验收后继续改这些文件，按源码再复核行号（见第 8 节）。

## 0. 使用规则

1. **先查表，再写新函数/组件。** 能复用现有抽象就改现有实现；确实缺少能力才新增，并顺手更新本文档。
2. **同一职责只留一个入口。** 不要出现第二套播放函数、第二套主题调色板、第二套提示系统、第二套数字/时长格式化，也不要复制组件后各维护一份。
3. **改共享底层，不复制后分支维护。** 例如统一改 `icon_button`，不要复制一个按钮组件到某页面再改样式。
4. **UI 样式只用主题 token。** 新页面/组件不得硬编码颜色、字体、间距；统一从 `ThemeTokens` / `Palette` 取（12-23 已删除无引用的 `list_background/sidebar_foreground/title_bar/title_bar_border`；其余旧语义字段仍由 `Palette` 映射，新代码优先 `tokens.palette.*`）。
5. **业务状态只有一个所有者。** 播放状态、队列、导航、搜索在 `UiState`；播放命令由 `ui/playback.rs` 发；不要从组件直接写 SQLite 或操作 PlayerActor。
6. **保留已有入口的职责。** 主题切换、播放、快捷键、托盘、命令面板已有封装；新增入口复用它们，不要另组一套流程。
7. **发现重复或遗漏先记到文末“待合并”**；只在当前任务范围内改，不顺手大重构。
8. **禁止跨层直连。** UI 不读 `AppEvent` 以外的事件、不直接写库、不直接调 rodio；后台不持有 `Entity`/`Window`。
9. **用户偏好：** 默认不主动跑全量测试；不生成测试日志、截图、备份到项目根目录；临时文件用完清理。

## 1. 快速选路：要做 X 应该改哪里

| 我要做 | 首选复用 / 修改位置 | 不要重做 |
|---|---|---|
| 改全局配色、暗/亮主题 | `src/ui/context.rs` 的 `Palette::for_mode`（唯一调色板，L202/L248）；`UiContext::tokens`（L148）负责映射 | 不在各组件写十六进制色，不另建调色板 |
| 改字号/字体/间距尺度 | `ThemeTokens::font_*`（`context.rs` L76–L123，含 `font_page_title/font_page_serif`）、`theme::type_scale`/`type_size`（L208/L235）、`font_scale` | 不直接 `px(14)` 写死或复制字体链 |
| 格式化数量/时长/时长区间 | `src/ui/format.rs` 的 `format_count`（千分位）、`format_time`（`m:ss`）、`format_span`（`N 小时 M 分`） | 不在组件里手写 `format!` 千分位或 `mm:ss` 换算 |
| 改播放条/进度条外观 | `src/ui/components/player_bar.rs`、`progress_bar.rs` 的渲染和现有 state | 不改事件/Seek/Pending 行为，不重写 `PlayerBarState`/`ProgressBarState` |
| 换图标按钮/悬浮态 | `common.rs` 的 `icon_button` + `IconButtonSpec` + `HoverTracker`（L115–L172） | 不自己写悬浮/提示/禁用/渐变逻辑 |
| 换列表外观 | `components/track_list.rs`、`components/thumbnail.rs`（行渲染） | 不改 `UiState` 的排序/分页/队列/搜索逻辑；不在页面里重新排序数据 |
| 换侧栏/顶部栏外观 | `components/sidebar.rs`（216px 暖色侧栏）、`components/top_bar.rs`（68px 顶栏：返回·页面名·品牌 | 搜索 | 主题·设置·窗口钮）；外壳在 `ui/app.rs::render_*` | 不新增导航路由，复用 `UiState::navigate/select_sidebar`；不复活歌单占位/折叠按钮 |
| 加页面级空/加载/错误态 | `components/empty_state.rs`（64px 圆形图标底 + H1 标题 + Small 说明）；Loading/Error 按现有 `PlaybackStatus` 流程 | 不另造状态枚举或 Toast |
| 弹提示 / OSD | `UiState::push_toast`（经 `pending_toast`）或 `UiState::show_osd`；Root 的 `consume_events`/`render` 统一显示 | 不在组件内自建 toast 浮层或直接 `std::println!` |
| 加命令面板项/快捷键 | `components/command_palette.rs::COMMANDS`、`base/config.rs`（`HotkeyAction`/默认绑定）、`ui/playback.rs::transport_action`/`apply_transport` | 不绕开热点/托盘走单独播放函数 |
| 播放/暂停/下一首/Seek/音量 | `ui/playback.rs` 的 `toggle_playback/previous_track/next_track/request_track_play*/send_seek_from_control/set_volume/apply_transport`，操作 `PlaybackWiring` | 不直接 `commands.send(PlayerCommand…)` 或写 Actor 状态 |
| 查询曲库/统计/扫盘 | `LibraryService` 的公共方法（异步时放入现有 `background_executor().spawn`） | 不在 UI 读 SQLite，不重复算 stats/album/artist |
| 播放次数、续播位置 | `UiState::record_playback_if_needed`、`LibraryService::mark_played/save_position/flush_plays` | 不在选歌、UI click、Loading、Ended 再计数 |
| 歌词数据/显示 | `components/lyrics_view.rs`、`components/immersive_view.rs` 的既有接口 | 不复制一整套歌词解析/计时 |
| 新增设置项 | `base/config.rs::Config`（注意 `CONFIG_VERSION` 兼容）+ `settings_view.rs` | 不在渲染函数里存持久状态 |
| 播放模式/队列自动续播 | `UiState` 的 `cycle_play_mode`、`request_next_track`、`request_previous_track`、`resolve_pending_next_track` | 不在新 UI 中自己算下一首 |
| 窗口按钮和拖动 | `components/top_bar.rs` 的 `WindowControlArea` 与现有窗口按钮 | 不新写 Win32 自绘/按钮回调 |
| 队列抽屉（右侧浮层） | `app.rs::render_queue_drawer` + `components/queue_panel.rs`；开关走 `open/close/toggle_queue_drawer` | 不复活已下线的右侧常驻面板 |
| 歌单（存储 / 菜单 / 页面） | `domain/playlist.rs`（`Playlist`、`normalize_playlist_name`、`PLAYLIST_TONES`）；`domain/ports.rs::PlaylistRepository`；`infrastructure/db/playlist_repo.rs`（迁移 v6）；`application/playlist.rs::PlaylistService`；`ui/state.rs`（`open_playlist/enter_playlist/open_playlist_dialog/add_track_to_playlist/remove_track_from_playlist`）；`ui/components/{playlist_view,sidebar}.rs`；`ui/app.rs::{render_playlist_page,render_playlist_menu,render_playlist_dialog}` | 不新增歌单表/第二套 SQL；不在组件里直接写库；名称校验与主题色轮换只在 `PlaylistService`/`domain` |

## 2. 主题与 UI 基础层

### 2.1 `src/ui/context.rs` — 主题唯一出口
- `ThemeTokens`（L20，`Copy`）：一帧使用的全部标量。包含 `font_scale/is_dark/row_height/list_row_height/control_style`、`lyrics_mode/lyrics_display_mode/lyric_active/lyric_inactive`、`palette: Palette`、`font_mono` / `font_serif: Option<&'static str>`；以及兼容字段 `sidebar/sidebar_border/border/muted_foreground/status_bar/status_bar_border/accent/accent_foreground/primary/danger/foreground/list/hover/surface/background/input_background`（由 `tokens()` 从 `Palette` 映射，仍有旧组件在读，不要删；12-23 已删除无引用的 `list_background/sidebar_foreground/title_bar/title_bar_border`）。
- 字号统一通过方法取：`font_display/H1/H2/H3/body/small/caption/micro()/font_badge()`（L76–L133，`font_badge` 8.5 用于音质徽章、菜单分组标题与歌单对话框小字）与 `font_page_title()`（34）/`font_page_serif()`（45），不要绕开。
- `Palette`（L207）字段：`bg, bg_sunken, top, surface, surface_2, surface_3, surface_hover, field, border, line_soft, border_strong, text, text_2, text_3, text_4, accent, accent_fg, accent_soft, accent_line, danger, danger_fg, tone_ink`（`danger_fg` 危险实心按钮文字色；`tone_ink` 歌单浅色主题色块上的图标色）。
- 唯一获取：`UiContext::tokens(&self, cx) -> ThemeTokens`（L153）；样式优先用 `tokens.palette.*`，不要到 `cx.theme()` 自取颜色。
- `Palette::for_mode(is_dark)`（L257）是**全局配色唯一真相**（暖黑/米白底 + 橄榄绿强调，色值以 `AppUI/sonvel-warm.html` 令牌表为准）。要改主题就改这里及必要的 `tokens()` 映射，不要在页面/组件内另包一层颜色。
- 现有颜色辅助：`resolve_lyric_color(Option<&str>, fallback: Hsla)`（L325，pub(crate)；也用于解析歌单主题色）。

### 2.2 `src/ui/theme.rs` — 主题模式、字体与字阶
- `ThemeChoice::{Dark, Light}`（L11）：`parse/as_str/label/description/mode`。
- `ControlStyle::{Rounded, Square, Minimal}`（L59）；`control_radius(style) -> Pixels`（L149）。
- `SkinPreset::{Default, Compact, HighContrast}`（L67）：`next/as_str/parse/apply(&mut AppTheme)`（`Default` row_height 46 / list_row_height 58；`Compact` 38/46；`HighContrast` 46/58）。
- 切换入口：`apply_theme(cx, choice)`（L248），也会同步 kit 主题与窗口外观；`init_kit_theme(cx, choice)`（L185）供启动时初始化。
- `install_app_fonts(cx)`（L277）、`mono_font_family()`（L309）、`serif_font_family()`（L317）；字体候选 `PREFERRED_SANS_FONTS`/`PREFERRED_MONO_FONTS`/`PREFERRED_SERIF_FONTS`（L266–L274）。不要在组件里重新枚举系统字体。
- 字阶基准：`type_scale::{DISPLAY=28,H1=22,H2=17,H3=15,BODY=14,SMALL=13,CAPTION=12,MICRO=11,BADGE=8.5,PAGE_TITLE=34,PAGE_SERIF=45}`（L208），换算 `type_size(base, scale)`（L237）。
- `AppTheme`（L127）是可配置覆盖（`control_style`、`font_scale`、`row_height`、`list_row_height`），不是第二套调色板；原 `list_background/font_ui/font_mono` 已删除（12-23）。
- 动画辅助：`lerp_color(from, to, t)`（L324，按钮悬停渐变在 `common.rs` 使用）、`cubic_bezier(x1,y1,x2,y2)`（L343，pub(crate)，如 `(0.22, 1.0, 0.36, 1.0)`，用于队列抽屉淡入 `app.rs` 与沉浸页）；不要引入第三方缓动。
- 字体名统一从 `ThemeTokens` / 已安装字体取；新标题若要用原型里的衬线，用 `tokens.font_serif` 与 `font_page_serif()`，不能每页写一套字体名。

### 2.3 `src/ui/components/common.rs` — 通用图标按钮与悬停状态
- `IconButtonSpec::new(id, IconName, label)`（L37）/`new_data(id, svg_bytes, label)`（L54）；链式：`.enabled(bool)` `.active(bool)` `.shortcut(&'static str)` `.hit_size(f32)` `.icon_size(f32)`（默认命中 30、图标 16）。
- `HoverState::{Idle, Entering, Leaving}`（L115）；`HoverTracker`（L125，`Clone+Copy+Default+PartialEq+Eq`）：
  - `state_for(&self, id: &'static str) -> HoverState`（L132）：按 current/previous 返回三态；
  - `update(&mut self, id: Option<&'static str>) -> bool`（L146）：输入当前悬停 id，有变化才返回 true（调用方据此 `cx.notify()`）。
- `icon_button(tokens, spec, hover: HoverState, on_hover, on_click)`（L172）：内部用 `theme::lerp_color` 做 100ms 背景渐变，并统一 tooltip/禁用态。
- **旧的 `hover_state_for(hovered_id, previous_id, id)` 已删除**（全仓无此函数）。新按钮一律：持有者 Entity 里放一个 `HoverTracker`（`UiState.hover_tracker` 或 `PlayerBarState`/`ImmersiveView`/`TopBarState` 各自字段）→ 传 `state_for(id)` 给 `icon_button`，悬停回调里 `update(Some(id))` / `update(None)`。
- 改按钮外观优先改这里；禁止另写一套 tooltip/禁用态/悬浮动画。

### 2.4 `src/ui/format.rs` — 共享格式化入口（12-16 新增）
- `format_count(value: u64) -> String`（L9）：千分位，如 `1284 -> "1,284"`、`1_000_000 -> "1,000,000"`。用于侧栏计数（`sidebar.rs` L67）、统计卡片（`statistics_view.rs` L30–L58）。
- `format_time(duration: Duration) -> String`（L23）：`m:ss`，分钟不补零；不足 1 小时也写总分钟数（`75:00`）。用于进度条气泡（`progress_bar.rs` L370）、队列行（`queue_panel.rs` L105）、列表行时长（`thumbnail.rs` L354）、OSD（`playback.rs` L451）。
- `format_span(duration: Duration) -> String`（L29）：`N 小时 M 分` / `M 分` / `N 秒`（统计页总时长等）。
- 三个函数均为 `pub(crate)`；新组件需要计数/时长显示时直接调用，不要复制实现。

### 2.5 `src/ui/icons.rs` — 图标数据
- 现有 `SKIP_FORWARD/SKIP_BACK/REPEAT/REPEAT_ONE/SHUFFLE/VOLUME_*/LYRICS_*/QUEUE/TRANSLATE/PANEL_BOTTOM/CHEVRON_DOWN/ARROW_RIGHT/CHECK/MAXIMIZE/CROSSHAIR/ARROW_UP/SEARCH/LOGO/MUSIC/USER/DISC/CLOCK/CHART/SETTINGS/SUN/MOON/WAVE/GRID/LIST/SORT/FOLDER` 内联 SVG（均为 `pub(crate) const &[u8]`，行号 L11–L118，见文件）。**`PLUS` 已删除**（A-1 后全仓无使用）；新增图标按这里已有的一条 `const` + 注释风格追加。
- 新图标先查此处及 `gpui_kit::assets::IconName`（`IconButtonSpec` 两种来源都支持）；不要重复复制同名 SVG。
- 当前 `LOGO` 是声波线标（L74）；原型是圆形播放键。若 UI 需要换，只在 `icons::LOGO` 或相应组件入口改一次。

### 2.6 `src/ui/window_style.rs`
- `sync(window, cx, is_dark)`（L27）/`sync_all(app)`（L50）：系统窗口外观同步；不要在页面层再调 Win32。
- `install(hwnd)`（L114）、`refresh_frame(hwnd)`（L128）、`apply_appearance(hwnd, is_dark)`（L134）；`refresh_frame` 用自定义消息异步刷新，避免在调用栈内被 `WM_MOVE` 重入。

## 3. UI 状态与渲染所有权

### 3.1 `src/ui/state.rs` — 唯一 UI 状态中心
- `UiState`（L752）拥有：当前曲目/队列/历史/播放模式、导航 `sidebar_selection`/`settings_tab`/`browse_focus`/`nav_history`、搜索 `current_search_query`、队列抽屉开关 `show_right_panel` 与沉浸态 `is_immersive`、加载/扫描状态、上下文菜单 `context_menu`、`hover_tracker`、`pending_toast`/OSD、播放代次/活跃代次/Session 统计；12-23 新增歌单状态：`playlists`/`active_playlist`/`playlist_tracks`/`playlist_filter`/`queue_playlist`/`playlist_dialog`/`playlist_menu`/`playlist_service`（方法：`load_playlists` L1069、`load_playlist_tracks` L1090、`open_playlist` L1121、`enter_playlist` L1130、`install_playlist_queue`/`append_tracks_to_queue`、`open_playlist_menu` L1207、`open_playlist_dialog` L1238、`submit_playlist_dialog` L1307、`add_track_to_playlist`/`remove_track_from_playlist`、`set_playlist_filter`/`clear_playlist_filter`）。歌单页激活时 `source_tracks()` 返回 `playlist_tracks`，队列重建/上下首/随机池都走它。
- **不要拆 UiState，不要复制字段到组件。** 需要新展示数据时，优先在 `UiState` 加只读访问方法或复用现有字段。
- 枚举：`SidebarItem::{LocalMusic, Artists, Albums, Recent, Statistics, Settings}`（L663，`ALL` 5 项为侧栏主列表，Settings 单列在底部）；`SettingsTab::{Library, Appearance, CloseToTray, Hotkeys, About}`（L605，`ALL` 5 项）；`NavState::{Sidebar, Artist, Album, Playlist(PlaylistId), Settings}`（L636）；`BrowseFocus::{Artist, Album}`（L650）；`PlayMode`（L482）；歌单相关结构 `PlaylistContextMenu`/`PlaylistDialogKind`/`PlaylistDialogState`（L728 附近）。12-23 已删除遗留的 `PanelKind` / `right_panel` / `toggle_right_panel_view` / `toggle_right_panel_visible`；`show_right_panel` 保留为队列抽屉开关。（本节其余方法行号以 12-19 为基线，清理后整体前移，以源码搜索方法名为准。）
- 导航：`select_sidebar`（L1416）、`navigate`（L1315）、`navigate_settings_tab`（L1331）、`go_back`（L1335）、`can_go_back`（L1309）、`open_artist`（L1422）、`open_album`（L1427）、`apply_nav`（L1353）、`current_nav`（L1298）。
  - 直接调用会走 `navigate()` 的入栈（`NAV_HISTORY_LIMIT=64`）、搜索重置和数据刷新；不要自己改 `sidebar_selection` 再绕过导航。
  - 组件通过构造时传入的回调或 `UiAction` 触发，不要直接持有并改 UI 状态内部。
- 搜索：`apply_search(query, cx)`（L953）是唯一重置列表和搜索态入口；debounce（150ms）在 `search_box.rs`。
- 分页/列表：`load_next_page`（L1044）、`page_request_is_current`（L1147）、`has_more_tracks`（L1944）、`jump_to_offset`（L1528）、`trim_loaded_tracks`（L974）、`trim_play_queue`（L1001）；常量 `TRACKS_PAGE_SIZE=10_000`、`MAX_LOADED_TRACKS=600`、`LOADED_WINDOW=200`、`MAX_PLAY_QUEUE=1000`。
- 聚合数据：`load_browse_data`（L1435，按侧栏入口懒加载 artists/albums，统计前先 `flush_plays`）、`load_title_index`（L1498）。
- 播放模式：`cycle_play_mode`（L1613）、`play_mode()`（L1628）。
- 曲目切换：`on_track_changed(id, record_history, cx)`（L1570）负责生成新 `play_request_generation`、清 `active_playback_generation`/`play_counted_session`/`pending_seek_playback`/`user_stopped`、维护历史与队列；UI 不要直接设 `current_track_id`。
- 计数与状态事件：`record_playback_if_needed`（L2005）、`on_playback_status_changed`（L1975）、`on_playback_failed`（L2031）、`on_playback_ended`（L2043）、`mark_play_request_failed`（L2055）。不要另加 UI 计数入口。
- 播放请求/意图校验：`is_current_play_request(id, generation)`（L1948）、`playback_session()`（L1964）、`is_current_playback_session(session)`（L1968）、`is_active_playback_request()`（L2092）、`begin_play_intent`（L2070）、`is_current_play_intent`（L2076）、`track_summary(id)`（L2084，先查列表窗口再查播放队列）。
- Seek UI 状态：`prepare_manual_seek`（L2109）、`complete_manual_seek`（L2119）；`pending_seek_playback: Option<(request_id, TrackId, play_request_generation)>`，清理在现有链路，不要在组件里改。
- 队列与切歌：`request_next_track`（L1632）、`request_previous_track`（L1659）、`resolve_pending_next_track`（L1701）、`enqueue_next`（L1739）、`sync_queue_with`（L1540）、`rebuild_queue`（L1549）、`next_shuffle_candidate`（L1828）、`refill_shuffle`（L1840）；翻页后续播由 `pending_next_track`/`pending_page_generation` + `resolve_pending_next_track` 完成，`consume_events` 每轮调用一次。
- 面板：`open_queue_drawer`（L1761）、`close_queue_drawer`（L1773）、`toggle_queue_drawer`（L1781）驱动 `show_right_panel`，渲染在 `app.rs::render_queue_drawer`（右侧 320px overlay 抽屉 + 全屏遮罩；**右侧常驻 NowPlaying 面板已下线**，`render_main_content` 不再产出右侧栏，`render_body` 只排“侧栏 + 主内容”）。遗留的 `PanelKind`/`right_panel`/`toggle_right_panel_*` 已于 12-23 删除；`show_right_panel` 只表示“队列抽屉打开”。
- 沉浸：`toggle_immersive`（L1287）、`set_immersive`（L1291）。
- 提示：`push_toast`（L1822）、`take_pending_toast`（L1253）、`notify_playback_unavailable`（L1247）、`show_osd`（L1267，1.2s 自动清）、`osd()`（L1262）；**Root 的 `apply_event`/`consume_events` 与 `render` 统一消费并显示 `pending_toast`/osd**（toast 在 `Root::show_toast` L768，4s 后淡出），组件不要自建提示层。
- 菜单：`open_track_menu`（L1756，用 `clamp_menu_axis` 夹取坐标）、`close_track_menu`（L1815）；排序菜单状态为 `album_sort_menu: Option<SortMenuAnchor>`（L799，由专辑工具栏 `on_sort(x, y)` 写入、`app.rs::render_sort_menu` 渲染并清空）；`SORT_MENU_WIDTH=132`、`SORT_MENU_ITEM_HEIGHT=32`、`MENU_WIDTH=176`、`MENU_HEIGHT=72`。
- 只读访问：**没有 `snapshot()` 方法**（旧文档有误）。组件通过 `ui.read(cx)` 读公开字段或按需方法取值；新组件尽量接收 `tokens: ThemeTokens` + 现有状态值 + 回调，不要传整块 `UiState` 后修改。
- 测试专用（`#[cfg(test)]`，仅 `state.rs` 单测/`playback.rs` 测试可用，生产代码不得依赖）：`seed_playback_session_for_test(track: i64, session: u64)`（L1953，设 `current_track_id`/`play_request_generation`/`active_playback_generation`）、`pending_seek_count_for_test() -> usize`（L1960）。
- 异步任务：沿用现有 `cx.spawn` / `background_executor().spawn` 模式，不引入新运行时。

### 3.2 `src/ui/actions.rs`
- `UiAction::SelectSidebar(SidebarItem)`（L10）经 `dispatch(action, &ui_entity, cx)`（L14）调用状态方法。
- 仅同类动作需要统一分发时扩展 `UiAction`；不要新增与现有 `UiState` 方法重复的 dispatch 逻辑。

### 3.3 `src/ui/app.rs` — `Root` 组合根
- `Root`（L62）持有所有 `Entity` 句柄、事件泵、窗口焦点、toast/osd、播放条/歌词/缩略图/索引条/命令面板；**组合与事件路由只在这里与 `playback.rs` 完成**。
- 事件唯一入口：`Root::apply_event(event, cx)`（L395）；`start_event_pump(cx)`（L808，`EVENT_POLL_INTERVAL=100ms`、`MAX_EVENTS_PER_FRAME=64`）首屏发起 `load_next_page`/`load_title_index` 后循环 `consume_events`（L871）。
  - `consume_events` 顺序：`events.drain(MAX_EVENTS_PER_FRAME)` → 逐条 `apply_event` → 比对 `current_track_id` 触发 `reload_lyrics` → `take_pending_toast` → `resolve_pending_next_track`（翻页后续播）。不要在其中插入第二份计数或第二份事件消费。
  - 播放进度/状态/失败/Ended/Seek ack 已有 Session/revision 校验；改 UI 时不要绕过这些校验或直接在渲染里推进状态。
  - `PlaybackProgress` 顺序：当前 Session+active 校验 → bar 接受（`PlayerBarState::on_playback_snapshot`）→ `record_playback_if_needed` → 歌词 `set_position` / 续播 `save_position`；不要移出第二份计数。
  - `PlaybackEnded`：`ui.on_playback_ended(session)` 成功才 `request_next_track(true)` → `request_track_play(&wiring, id, true)`；`PlaybackSeekCompleted`：同 session 才 `bar.on_seek_completed` + `ui.complete_manual_seek`。
- 渲染拆分：`render_top_bar`（L960）、`render_body`（L1043）、`render_main_content`（L1117）、`render_settings`（L1276）、`render_track_list`（L1408）、`render_playlist_page`（L1715）、`render_queue_drawer`、`render_sort_menu`、`render_track_menu`（L2147）、`render_playlist_menu`（L2412）、`render_playlist_dialog`（L2541）、`render_hotkey_osd`、`context_menu_item`（L3138）、`sync_playlist_inputs`（L3356）、`render`。改外壳改这些/子组件，不新造一个 app。
  - 歌单相关自由函数（`app.rs`）：`play_playlist`（歌单播放/随机：已加载则 `install_playlist_queue` 后播放首曲；否则后台取曲目 `enter_playlist` 再播放）、`append_playlist_to_queue`、`resolve_playlist_tone`、`menu_separator`、对话框按钮枚举 `DialogButtonStyle`。菜单子项统一走 `context_menu_item(tokens, id, icon, label, danger, on_click)`（danger 用危险色且省略 chevron）。
  - `render_track_menu`：原型 `.ctx-menu`（宽 210/圆角 11/内边距 5）——标题「播放」+ 立即播放（`request_track_play`）/ 下一首播放（`enqueue_next`）/ 添加到歌单…（点击 `toggle_track_submenu` 展开右侧 `.ctx-submenu`，列出歌单或「还没有歌单」，点击 `add_track_to_playlist`）/ 分隔线 / 查看歌手（`open_artist`）/ 查看专辑（`open_album`）/ 歌单来源附加「从此歌单移除」（`remove_track_from_playlist`，danger）。行尾更多按钮与右键共用此菜单。
  - `sync_playlist_inputs`：渲染前把对话框初始值写入并聚焦 `playlist_name_input`（重命名全选），并把 `playlist_filter` 同步到 `playlist_filter_input`；Root::new 里订阅 `InputEvent::Change`（更新 UiState）与 `PressEnter`（提交对话框）。
  - `render_body`：设置页换 `settings_sidebar`，其余 `sidebar`；右侧只排“侧栏 + 主内容”，主内容外层套 `justify_center` + `max_w(px(MAIN_CONTENT_MAX_WIDTH))`（`MAIN_CONTENT_MAX_WIDTH=1240.0`，L49）居中限宽、窄窗口自动铺满。`render_queue_drawer` 是全 `render` 的浮层（L1973 处挂载），不在 body 布局里。
  - `render_track_list`（L1407）：顶层（非搜索、非下钻）传 `page_title: Option<(&'static str, &'static str)>` 给 `track_list`，音乐库 → `("全部歌曲", "all songs")`、最近添加 → `("最近添加", "recently added")`，由 `track_list::page_heading` 渲染中文主标题 34 + 英文衬线斜体 45。
- `Root::new`（L107）初始化各 Entity 并订阅配置；`sync_view_tokens(tokens, cx)`（L936）把主题变化同步给 lyrics/immersive/progress_bar/player_bar（含 `update_play_mode`）/search_box/back_to_top/index_bar。新增持久 View 时若需要响应主题，写 `update_tokens` 并接入这里。
- 窗口按钮和拖动依赖 `WindowControlArea`（`top_bar.rs`）；不要自己重写系统窗口控制。
- `wiring(&self) -> PlaybackWiring`（L915）是**私有**方法，播放编排调用的统一构造入口（`playback.rs` 只接收 `&PlaybackWiring`）；外部不要仿造 `PlaybackWiring`。
- 窗口/托盘/快捷键：`handle_tray_command`（L543）、`handle_hotkey_action`（L587）、`app_hotkey_action`（L596）、`open_command_palette`（L615）、`run_palette_command`（L644）、`notify_hotkey_window_focus`（L1969）。托盘与全局热键都经 `apply_transport`（`playback.rs`）落到播放动作。顶栏的返回/主题/设置/搜索回调同样在 `render_top_bar`（L959–L1040）构造；设置齿轮是开关（设置页再点回音乐库）。

### 3.4 `src/ui/mod.rs` / `components/mod.rs`
- `src/ui/mod.rs`：`actions/app/components/context/state/theme/window_style` 为 `pub`；`format/icons/playback` 为 `pub(crate)`。
- 组件统一经 `components/mod.rs` 导出（`components/` 下现有 21 个组件模块 + `mod.rs` 本身）；新组件加入 `components/mod.rs`，不要在 `app.rs` 里内联复制一个组件管理逻辑。

## 4. 播放编排与总线（UI 必须复用）

### 4.1 `src/base/bus.rs` — 命令与事件类型（双通道事件模型）
- `PlayerCommand`：`Play { session, path }`, `Pause { session }`, `Resume { session }`, `Stop`, `SetVolume(f32)`, `Seek { session, position, request_id: Option<u64> }`（L20–L38）。
- `HotkeyCommand`（L41）：`ReplaceBindings { app_bindings, global_bindings }`、`SetCaptureMode(bool)`、`SetWindowFocused(bool)`、`ProbeBindings { …, response: Sender<Result<(), String>> }`。
- `TrayCommand`（L69）：`ToggleWindow/TogglePlayback/PreviousTrack/NextTrack/Quit`。
- `PlaybackSessionId(u64)`（L79）：`from_raw/raw/is_some`（0 表示无会话）；`PlaybackSnapshot { status, position, volume, session, revision }`（L94，`revision` 用于丢弃迟到旧帧：旧帧即使同会话也不能回滚刚 Seek 的位置）。
- `AppEvent`（L121）：`LibraryChanged { total }`、`PlaybackProgress(PlaybackSnapshot)`、`PlaybackStatusChanged { session, revision, status }`、`PlaybackEnded { session }`、`PlaybackFailed { session, path, reason }`、`TrayCommand(TrayCommand)`、`HotkeyPressed(HotkeyAction)`、`HotkeyRegistrationFailed { action, binding, reason }`、`PlaybackSeekCompleted { session, revision, request_id, position, succeeded }`、`ScanFailed { reason }`。已删除 `ScanStarted/ScanProgress/ScanFinished/TrackChanged/TrackRejected`（只保留确有消费端的事件）。
- **双通道**：`channel() -> (EventSender, EventReceiver)`（L238）建两条通道——关键事件（unbounded，绝不丢）与进度事件（`bounded(100)`，`PlaybackProgress` 为 `is_low_value`（L253）；满了直接丢弃）。`emit(sender, event)`（L270）给每条事件打全局 `POSTED_SEQ` 序号后发送；`EventReceiver::drain(max)`（L181）先取关键事件、再用剩余额度取进度事件，最后按序号 `sort_unstable_by_key` 归并恢复真实顺序。
- `Throttled::new(interval_ms)`/`try_send()`（L207–L220）供进度节流。**不要自建第二个播放事件通道**；需要新增事件就扩 `AppEvent` 并在 `apply_event` 消费。
- `PlaybackStatus::{Stopped, Loading, Playing, Paused, Error}`（L57）是唯一播放状态；UI 不再另建相似枚举。

### 4.2 `src/ui/playback.rs` — UI 播放唯一编排
- `PlaybackWiring { ui, bar, now_playing, library, commands, progress }`（L31，`Clone`）：由 `Root::wiring()` 统一构造，不另拼一份。
- `PLAYER_COMMAND_TIMEOUT = 50ms`（L23）：所有 UI→Actor 命令均走 `commands.send_timeout(..., PLAYER_COMMAND_TIMEOUT)`，不要无超时 `send`（卡死的 Actor 不能让 UI 永久阻塞）。
- `TransportAction::{TogglePlayback, Previous, Next, SeekForward, SeekBackward, VolumeUp, VolumeDown}`（L42）；`transport_action(HotkeyAction) -> TransportAction`（L53，映射 7 个 `HotkeyAction`）。
- `toggle_playback(wiring, app)`（L65）：Loading 时忽略；Playing→Pause、Paused→Resume；否则有 `current_track_id` 则 `request_track_play(..., false)`。
- `previous_track(wiring, app)`（L99）：LoopOne→`replay_current_track`；Shuffle→`request_previous_track`；播放中位置 >3s→`send_seek_from_control(ZERO)`；否则 `request_previous_track` → `request_track_play(..., false)`。
- `next_track(wiring, app)`（L129）：LoopOne→重播；否则 `request_next_track(false)` → `request_track_play(..., true)`。
- `request_track_play(wiring, id, record_history, app)`（L144）→ `request_track_play_from(wiring, id, start: Option<Duration>, record_history, app)`（L154）：登记 `begin_play_intent`；三级查找（列表窗口 → 播放队列 → 数据库 `get_track_summary`）后进 `start_track_play_from`（L209，私有）。
- `start_track_play_from` 的固定顺序：代次校验 → `on_track_changed` 取 `generation`/`session` → `now_playing.begin_track` + `request_cover_load` → `bar.set_current_track` → 异步 quality_tier（`set_quality` 自带 id 校验）→ 异步 `get_track_path`。
  - 路径失败：`mark_play_request_failed` 成功才 `push_toast("无法读取曲目位置，请重新扫描曲库后重试")`；**无论是否当前 session 都调 `bar.on_play_request_failed(session)`** 以退出 Loading（旧延迟失败不得清掉新曲的 Loading）；随后直接 return，不发送 Play。
  - 发送 Play 失败：`mark_play_request_failed` 成功才 `push_toast("无法发送播放请求，请稍后重试")` + `bar.on_play_request_failed(session)`；成功时**不手动置 Playing**，等 Actor 的 Playing 事件。
  - 断点续播：Play 成功后若 `start` 非零，同一异步块紧发 `Seek { request_id: None }`（Actor 按 channel 顺序处理，Seek 必然在 Play 之后）；续播 Seek 发送失败仅 warn。
- `send_seek_command(wiring, position, request_id, app)`（L337）：`prepare_manual_seek` → `Seek { request_id: Some(id) }`；发送失败 → `bar.on_seek_send_failed(request_id)` + `complete_manual_seek(false)`（本地释放 pending）。
- `send_seek_from_control(wiring, position, app)`（L391）：进度条拖动/键盘 Seek 入口；无音频设备直接返回（不产生“发送失败”日志）；`progress.begin_seek(position)` 取 `request_id` → `send_seek_command`。
- `set_volume(wiring, value, app) -> bool`（L407）：无设备返回 false；`value.clamp(0.0, 1.0)` 经 `send_timeout` 发 `SetVolume`；返回是否成功入队（只有 `true` 才弹 OSD/视为已调节）。
- `apply_transport(wiring, window_focused, action, app)`（L427）：**托盘菜单与全局快捷键的唯一执行入口**；Toggle/Previous/Next 直接转；SeekForward/Backward 步进 5s（`duration` 为 0 则忽略），走 `send_seek_from_control`，`window_focused` 时 OSD `format_time(target) / format_time(duration)`；VolumeUp/Down 步进 0.1，`set_volume` 成功且 `window_focused` 才 OSD `音量 N%`（0 时 `静音`）。命令面板的播放/切歌项同样走 `apply_transport` 或 `request_track_play`（`app.rs::run_palette_command` L644）。
- 失败/回退测试在 `playback.rs::tests`（L481 起）；新增播放路径必须保留第 5 节约束并补对应测试。

### 4.3 `src/infrastructure/player/mod.rs` + `rodio_output.rs` — PlayerActor 与 seek offset 语义（UI 不直接调用，改播放行为必读）
- `PlayerActor`（L39）字段：`output: Box<dyn AudioOutputPort>`、`events`、`status`、`volume`、`current_path`、**`position_offset: Duration`**、`session`、`ended: bool`、`revision`。
- `PlayerActor::spawn(events) -> Result<PlayerHandle, PlayerError>`（L63，线程名 `sonvel-player`；启动时创建 `RodioAudioOutput` 并把失败回传）。`PlayerHandle::{command_sender, send, shutdown}`（L396/L404/L413）。
- `revision` 在每次 `set_status`（状态变化时）与 `publish_progress`（L295）自增（`wrapping_add(1).max(1)`）；`publish_progress` 发布 `position = position_offset.saturating_add(output.get_position())`。
- **seek offset 语义（`rodio_output.rs` L58 + `player/mod.rs` L311）**：`RodioAudioOutput::seek` 执行 `sink.clear(); open_decoder(path)?.skip_duration(position); sink.append(decoder); sink.play()`。`skip_duration` 在 Sink 包裹 `track_position` 之前推进解码器，故 `Sink::get_pos()`（L70）只计 seek 之后流逝的时间，从 0 开始。因此 Actor 在 seek 成功后把 `position_offset` 设为目标位置**只记一次**（`position_offset = position`），显示才是 `target + elapsed` 而非 `2 * target`。`rodio_output.rs` 测试（L104/L118）锁死此语义；改输出层不要回退。
- `seek`（L311）：无 active track 或已 `ended` → `complete_seek(..., false)`；`output.seek` 成功后若原状态为 Paused 则重新 pause，`position_offset = position`，恢复状态并 `complete_seek`；失败 → stop/清 current_path/offset/`ended=true`/Error/发 `PlaybackFailed`/`complete_seek(false)`。
- `complete_seek_for`（L362）：仅当 `request_id` 为 `Some` 时发 `PlaybackSeekCompleted`（断点续播的内部 Seek `request_id: None` 不产生 ack）；`accepts(session)`（L187）：session 非 0 且等于当前 session，否则 Seek 直接回 `complete_seek_for(..., false)`，防 UI 永久等 ack。
- `play`（L191）总切新 session、`ended=false`、Loading；`output.play` 失败会 `recover()` 重建输出重试一次，仍失败 → `fail_playback`（L230：Error + `PlaybackFailed`）。`recover`（`rodio_output.rs` L78）先记 volume，重建 stream+sink，**先换 sink 再换 stream** 并恢复 volume。
- `finish_session`（L262）：仅当 `!ended` 时发一次 `PlaybackEnded` 并置 Stopped；`Stop` 命令不算 Ended；`update_progress`（L246）仅在 `Playing|Paused && output.is_finished()` 时调 `finish_session`。`Stop` 还会清 `current_path`/`position_offset` 并置 `ended=true`。
- `handle_command`（L128）：Pause/Resume 需 `accepts(session)` 且状态匹配；已 `is_finished()` 时走 `finish_session`；SetVolume 仅 0..=1 才接受并 `publish_progress`。`play`（L191）总会把 session 换成新值、`ended=false`、`output.stop()`、清 `current_path`/`position_offset` 并置 Loading；`output.play` 失败重建输出重试一次，再失败走 `fail_playback`（L230）。

### 4.4 `src/application/library.rs` — 应用层服务
- `LibraryService::new(repository, scanner, events)`（L271）：生产唯一构造（测试另有 `#[cfg(test)] new_for_deterministic_counts` L291，不要拿到生产用）。
- 读：`total`（L321）、`page`（L325）、`query_tracks_page`（L329）、`count`（L341）、`artists`（L395）、`albums`（L400）、`stats`（L405）、`title_index`（L413）、`get_track_path`（L417）、`get_track_details`（L425）、`get_track_summary`（L442）、`resume_candidate`（L367）、`quality_tier`（L372）。
- 写/统计缓冲：`mark_played`（L356，只进 `PlayBuffer`，**不要 UI 直接写 SQLite**）、`save_position`（L362，按 ms）、`flush_plays`（L380，统计页前/退出落盘复用）、`set_favorite`（L346）。
- 扫描：`scan`（L491）、`scan_with_options`（L504）、`spawn_scan`（L568）；`ScanGuard`（L196）防并发扫描。UI 不要自己实现扫描线程/去重。
- `PlayRecorder`（L175）后台每 `PLAY_FLUSH_INTERVAL=5s`（L167）批量 `repository.record_plays`（每批 `PLAY_FLUSH_BATCH=64`，L169），退出前清空；`PlayBuffer` 为唯一内存计数存储（`BTreeMap<TrackId,u32>`，同曲合并；`flush_play_batch` L247 失败会放回）；位置写入失败会保留等待重试。`TrackDetails`（L39）是详情读模型。
- 错误统一 `LibraryError`（L22）；异步操作用现有 `background_executor().spawn` 或 `Root` 的 spawn 模式，不引入新异步运行时。

### 4.5 领域/仓储接口（新页面取数先查这里）
- `src/domain/track.rs`：`TrackMetadata`, `Track`, `TrackSummary`, `TrackQuery`（`MAX_LIMIT=10_000`）, `TrackFilter`, `TrackSort`, `ArtistEntry`, `AlbumEntry`（含 `added_at_ms`/`played`/`lossless`）, `LibraryStats`, `UNKNOWN_ARTIST`/`UNKNOWN_ALBUM`；列表/网格/统计现有数据都在这些类型里。
- `src/domain/ports.rs`：`TrackRepository`（L42）、`TrackScanner`（L198）、`AudioOutputPort`（L239）、`AudioOutputBackend`（L262）、`UpsertOutcome`、`ScanReport/ScanProgress/ScanOutcome/IndexedFile/ScanControl`、`AudioError`；UI 页面不得直接持有 `SqliteTrackRepository` 做业务查询。
- `src/domain/audio_format.rs`：`AudioFormat`（9 种默认支持；`is_lossless/extension/label/is_default_supported/from_extension`）、`QualityTier`（`label/description/to_code/from_code/from_properties`）；音质标签与筛选复用它们。
- `src/infrastructure/db/track_repo.rs::SqliteTrackRepository`：只由 `main.rs` 装配或测试内存 SQLite 构造；界面重做不要改 schema/migration。`infrastructure/db/migrations.rs`：`LATEST_VERSION=5`（L19）、`MIGRATIONS`（L66）、`apply`（L99）。
- `src/application/mod.rs`：`PlaybackAvailability::{Ready, Unavailable { reason }}`（L20，`is_ready/reason`）；`Services { library, events, player_commands, playback, hotkey_updates }`（L41，`new` L57）——`Root` 通过 `UiContext.services` 取用。
- `src/base/config.rs`：`CONFIG_VERSION=3`、`Config`（L115，含 `theme`/`font_*`/`skin_preset`/`library_paths`/`auto_scan_on_startup`/`minimize_to_tray_on_close`/`launch_on_startup`/`app_hotkeys`/`global_hotkeys`/`lyrics_mode`/`lyric_*_color`/`lyrics_display_mode`）、`DEFAULT_APP_HOTKEYS`（7 项）/`DEFAULT_GLOBAL_HOTKEYS`（3 项）、`app_dir/load/save/ensure_writable`；新增设置项必须考虑旧配置兼容。
- `src/base/time.rs` 的 `Timestamp` 用于时间字段；`src/base/id.rs` 的 `TrackId`。
- `src/infrastructure/system/autostart.rs`：`apply(enabled)`/`is_enabled()`；`infrastructure/system/hotkey.rs`、`tray.rs` 由 `main.rs` 装配，UI 不直接调。

### 4.6 测试辅助（`#[cfg(test)]`，仅测试用）
- `UiState::seed_playback_session_for_test(track: i64, session: u64)`（`state.rs` L1953）：直接铺好 `current_track_id`、`play_request_generation`、`active_playback_generation`。
- `UiState::pending_seek_count_for_test() -> usize`（`state.rs` L1960）：断言 pending seek 是否释放。
- `ProgressBarState::test_begin_seek(position) -> u64`（`progress_bar.rs` L96）、`value_for_test() -> f64`（L101）。
- `PlayerBarState::progress_locked_for_test(cx)`（`player_bar.rs` L269）、`progress_position_for_test(cx)`（L274）。
- 集成测试在 `tests/`（`incremental_scan.rs`、`library_scan.rs`）；播放引擎测试在 `src/infrastructure/player/playback_tests.rs`（与 `mod.rs` 并行模块）及 `mod.rs` 内 `#[test]`；UI 测试在 `state.rs`（`mod tests` L42）、`playback.rs`（L481）、`player_bar.rs`（`mod tests` L974）、`progress_bar.rs`、`app.rs`（`mod tests` L2031）等模块内。新测试沿用现有 `TestApp`/`fixture`/`harness` 风格，不新建测试框架。

## 5. 统计与稳定性不可回退约束（12-16～12-18 修复成果）

- **播放次数**：仅 `UiState::record_playback_if_needed`（`state.rs` L2005）→ `LibraryService::mark_played` → `PlayBuffer` → `PlayRecorder` 批量 `record_plays`。条件：`status == Playing` 且 `is_current_playback_session` 且 `is_active_playback_request` 且 `play_counted_session != Some(session)`；先占位 `play_counted_session = Some(session)` 再 `mark_played`，保证重入也最多一次。选歌/路径失败/解码失败/非 Playing/旧 Session/Pause→Resume/Seek/重复 Playing 都不计数；Ended 不再补计。
- **Session/Revision**：`on_track_changed` 必自增 `play_request_generation` 并清 `active_playback_generation`/`play_counted_session`/`pending_seek_playback`；不能为视觉方便直接改当前曲目字段。`PlayerBarState::on_playback_snapshot` 丢弃 `session != 当前 || revision <= 当前` 的旧帧；`PlaybackSeekCompleted` 只在同 session 且 `revision >= snapshot.revision` 时回写位置。消息身份校验不可绕过。
- **Seek**：消息带 `session/revision/request_id`；`ProgressBarState` 的 `begin_seek/complete_seek/cancel_seek` 维护 pending 锁。UI 拖动发送失败必须本地释放 pending 并恢复确认位置（`on_seek_send_failed` + `complete_manual_seek(false)`）；旧 ack 不解锁新 seek；`send_timeout` 超时同样走失败释放；`pending_seek_count_for_test` 用于断言无泄漏。Actor 侧 seek 的 `position_offset` 只记一次（见 4.3）。
- **自然结束**：Actor 只在 `Playing|Paused` 且 `output.is_finished()`、`!ended` 时 `finish_session` 发一次 `PlaybackEnded` 并置 Stopped；`Stop` 命令不产生 Ended。UI `on_playback_ended` 需 active 且 `session == playback_session()` 才成功，成功后才 `request_next_track(true)` 续播；`Stopped` 状态事件不得清 active（否则 Ended 无法续播）。Pause/Ended 竞态不要重写。
- **路径查询失败**：`start_track_play_from` 必须退出 Loading（`bar.on_play_request_failed(session)`）、清 active（`mark_play_request_failed` 成功时）、提示用户（`push_toast("无法读取曲目位置，请重新扫描曲库后重试")`），且旧延迟失败不得清掉新曲 Loading；不要让 Loading 卡住。
- 这些行为已有源码注释与现有测试覆盖（`playback.rs` 8 个播放稳定性测试、`player_bar.rs` 5 个 seek/Loading 测试、`state.rs` 计数测试、`app.rs` 6 个 root 路由测试、`rodio_output.rs` 2 个 offset 测试）；UI 换皮只改呈现层，不复制或删掉这些分支。

## 6. 现有 UI 组件速查（复用而非复制）

| 文件 | 现有封装 / 入口（签名以源码为准） | 用途 |
|---|---|---|
| `components/sidebar.rs` | `sidebar(_cx, tokens, selected: SidebarItem, active_playlist: Option<PlaylistId>, counts: &[(SidebarItem, usize)], playlists: &[Playlist], on_select, on_open_playlist, on_playlist_more, on_new_playlist)`（L71）；`settings_sidebar(tokens, selected: SettingsTab, on_select, on_back)`；`playlist_entry`（L184）、`new_playlist_entry`（L300）；常量 `SIDEBAR_WIDTH=216`、`NAV_ITEM_HEIGHT=40`、`NAV_ITEM_RADIUS=9` | 导航栏（`SidebarItem::ALL` 固定 5 项 + 底部分组设置入口）+ 歌单分组（色点/名称/数量/更多按钮，可滚动，底部「新建歌单」）；**无歌单占位**；歌单页激活时主入口不高亮，歌单条目高亮 `accent_soft`；计数经 `format_count` |
| `components/playlist_view.rs` | `playlist_hero(tokens, name, tone, on_play, on_shuffle, on_rename, on_delete)`（L24）；`playlist_meta_line(tokens, track_count, minutes, filter_query, filter_input: Entity<InputState>, on_clear_filter)`（L244） | 歌单详情页头部（166px 主题色封面块 + 标题 + 四个操作按钮）与信息行（曲目数/时长 + 「筛选歌单」输入框与清除按钮）；主题色来自歌单数据的 `tone`（`resolve_lyric_color` 解析），图标色用 `palette.tone_ink` |
| `components/top_bar.rs` | `top_bar(tokens, TopBarState { can_back, is_maximized, is_dark, settings_active, page_label, hover_tracker }, TopBarActions { on_back, on_toggle_theme, on_open_settings, on_hover_icon }, search_box: Entity<SearchBoxState>)`（L77）；状态/动作结构 L57/L70 | 顶栏 **68px**（`TOP_BAR_HEIGHT=68.0`，L40）；左段「返回键（常驻第一个）· 页面名 · 品牌 mark」、中段搜索框窗口级居中（max 403px）、右段主题/设置/窗口按钮（`WindowControlArea`）；`palette.top` 底；无侧栏折叠/刷新按钮；歌单页 `page_label` 显示「歌单」 |
| `components/search_box.rs` | `SearchBoxState::new(window, cx, ui_state, tokens, on_open_palette)`（L31）、`update_tokens`（L57）、`clear(window, cx)`（L70）、`is_focused(window, app)`（L77）；`SEARCH_DEBOUNCE=150ms`（L14） | 搜索输入、150ms debounce、`Ctrl K` 键帽提示；不要另造搜索框 |
| `components/track_list.rs` | `track_list(tokens, tracks: Arc<Vec<TrackSummary>>, current_search_query, current_track_id, current_index, is_loading, thumbnails: Entity<ThumbnailStore>, scroll: &UniformListScrollHandle, on_play_track, on_context: Option<ContextCallback>, crumb: Option<ListCrumb>, on_crumb_back, page_title: Option<(&'static str, &'static str)>, chrome: ChromeWiring)`（L158）；`ListCrumb`（L137）、`ChromeWiring`（L150）；列宽/行高常量 L22–L53（`COL_INDEX_W=34`、`COL_ALBUM_W=190`、`COL_DURATION_W=58`、`COL_QUALITY_W=46`、`COL_ACTIONS_W=28`、`COL_GAP=13`）；`row_cover_size(row_height)`（L75）；`page_heading(tokens, title, subtitle)`（L394）；`header_row`（L479，六列 `# / 曲目 / 歌手 / 专辑 / 时长 / 音质 / 更多`） | 曲目表格、行/表头、滚动；行高来自 `tokens.list_row_height`（`AppTheme.list_row_height` 默认 58、Compact 46；`ROW_HEIGHT=58` 仅测试/参考）；行圆角 9 + 行底 `line-soft` 分隔在 `thumbnail.rs::TrackRowView`；顶层页头（中文主标题 34 + 英文衬线斜体 45）经 `page_title` 传入；索引条与回顶经 `ChromeWiring`；空列表走 `library_empty_state`；改列表外观优先这里 |
| `components/thumbnail.rs` | `ThumbnailStore::new/row_for/cover_for`（L123）、`TrackRowView`（L286）、`RowCallbacks`、`ContextCallback`；`quality_badge(tokens, QualityTier)`（L358，`.badge`/`.badge.hires`）；`TrackRowView::render`（L387） | 行封面/专辑封面异步加载与缓存（上限 500 张/8 并发）；行高取 `tokens.list_row_height`、封面按 `row_cover_size`；行内六列（含音质徽章与 28px 更多按钮，更多按钮 `on_mouse_down` 阻止冒泡并用 `icons::MORE` 打开曲目菜单）；`update_props` 同时比较 `row_height/list_row_height/font_scale/font_mono/font_serif`；**不要为新列表另写封面加载器** |
| `components/now_playing.rs` | `track_info(tokens, &NowPlayingState, TrackTextLayout)`（L36）；`cover_art(tokens, &NowPlayingState, size)`（L105）；`request_cover_load(state, library, id, generation, renderer, background, cx)`（L145）；`decode_cover`（L195） | 播放条/沉浸页歌曲信息和封面；新组件复用 `cover_art`/`track_info`，不要复制封面解码 |
| `components/player_bar.rs` | `PlayerBarState::new(progress)`（L52）及 `set_current_track`(L66)/`set_quality`(L95)/`on_playback_snapshot`(L110)/`on_seek_completed`(L132)/`on_playback_status_changed`(L166)/`on_play_request_failed`(L183)/`on_seek_send_failed`(L197)/`snapshot`(L264)/`effective_volume`/`begin_volume_drag`/`update_volume_drag`/`end_volume_drag`/`set_hovered_button` 等；`PlayerBarView::new(..., on_toggle_play, on_previous, on_next, on_cycle_mode, on_set_volume, on_toggle_immersive, on_toggle_queue)`（L320）；`player_bar(...)` 组合函数（L444） | 播放条状态、渲染与进度锁；高度 `PLAYER_BAR_HEIGHT=87.0`（L32，对齐设计稿 `.player`）；改外观别绕开状态方法；`on_playback_snapshot` 的 session/revision 校验不可绕过 |
| `components/progress_bar.rs` | `ProgressBarState::new/set_position/reset_position/begin_seek(position)->u64/complete_seek(request_id, position, succeeded)->bool/cancel_seek/is_interaction_locked/set_hovered/set_hover_fraction/render`（L28–L199）；`ProgressBarView::new/update_tokens`（L263/L275） | 进度条、拖动预览、pending seek；**不要自己再算百分比** |
| `components/queue_panel.rs` | `queue_panel(tokens, QueueData { tracks: Vec<TrackSummary>, current: Option<TrackId>, on_play: QueuePlayCallback })`（L30）；`QueueData`（L24） | 队列抽屉内容渲染（由 `app.rs::render_queue_drawer` 以右侧 320px overlay 承载）；队列行为在 `UiState`；不要新增 `queue_drawer.rs` 平行组件 |
| `components/album_grid.rs` | `album_grid(tokens, albums: Arc<Vec<AlbumEntry>>, covers, visible: Vec<usize>, toolbar: AlbumToolbar, on_open)`（L183）；`artist_grid(tokens, artists, covers, on_open)`（L284）；`AlbumFilter/AlbumViewMode/AlbumSort`（L55/L115/L132）；`filter_matches`（L106）；`AlbumToolbar`（L158） | 专辑/歌手网格与列表、筛选排序工具栏；`AlbumSort::text()` 提供标签 |
| `components/detail_header.rs` | `detail_header(tokens, kind: DetailKind, title, on_play, on_back)`（L61）；`DetailKind`（L38）；`PLAY_FILLED`（L227） | 专辑/歌手详情头图、标题、操作区 |
| `components/search_groups.rs` | `search_groups(tokens, query: &str, albums: &[AlbumEntry], artists: &[ArtistEntry], on_album, on_artist)`（L24，`MAX_MATCHES=4`） | 搜索页专辑/艺人分组；不要另写搜索汇总逻辑 |
| `components/lyrics_view.rs` | `LyricsView::new(tokens, on_seek)`（L52）、`watch_config`、`update_tokens`、`begin_loading`、`set_lyrics(Option<Lyrics>)`、`set_position(Duration)` | 歌词渲染与同步；歌词数据/计时不要复制 |
| `components/immersive_view.rs` | `ImmersiveView::new(state, lyrics, player_bar, config, tokens, on_exit, on_toggle_mode, on_toggle_display)`（L51）、`watch_config`、`update_tokens` | 沉浸播放页；复用现有播放条/歌词/封面能力 |
| `components/command_palette.rs` | `CommandPalette::new(window, cx, tokens, on_execute, on_close)`（L204）、`update_tokens`、`move_selection`、`execute_selected`；`PaletteCommand`（L38，`COMMANDS` 16 项 L71） | 命令面板；新增命令请扩 `COMMANDS` 元数据并映射到已有 `PlaybackWiring`/`UiState` 入口，不复制浮层 |
| `components/empty_state.rs` | `empty_state(tokens, icon: Option<&'static [u8]>, title, description)`（L28）；`library_empty_state(tokens, is_loading, search_query)`（L79，三分支：加载中 `icons::WAVE` / 曲库为空 `icons::MUSIC` / 搜索无结果 `icons::SEARCH`）；`RING_SIZE=64`、`ICON_SIZE=24` | 统一空状态：64px 圆形图标底（`palette.surface` + `line_soft` 描边、`accent` 图标）+ H1 标题 + Small 说明（max 380px）；`album_grid.rs`、`track_list.rs` 已在用；不要每页画不同空状态结构 |
| `components/settings_view.rs` | `settings_view(tokens, library_path: Option<&Path>, is_scanning, selected_tab: SettingsTab, theme_choice, lyric_colors, hotkey_settings, on_theme_change, behavior, on_select_dir, on_scan)`（L53）；`BehaviorSettings`（L24）、`LyricColorSettings`（L35）；`pub use SettingsTab`（L16） | 设置页 5 个分组（曲库/个性化/启动与关闭/快捷键/关于）；新设置项复用表单控件并走 `on_theme_change` 等既有回调 |
| `components/statistics_view.rs` | `statistics_view(tokens, stats: Option<LibraryStats>)`（L20） | 统计页；数据来自 `LibraryService::stats`（`load_browse_data` 进入前已 `flush_plays`）；计数/时长用 `format_count`/`format_span` |
| `components/list_chrome.rs` | `IndexBarState::new(tokens, buckets: Rc<Vec<&'static str>>, on_pick)`（L62）、`update/update_tokens/begin_drag/enter_bucket/end_drag/is_dragging`（L77–L155）；`BackToTopState::new/update_tokens/sync`（L343–L365）；`static_group(label)`（L422） | A-Z 索引条、回顶按钮；列表页复用，不要重写；`BACK_TO_TOP_THRESHOLD=240` |
| `components/hotkey_settings.rs` | `HotkeySettings::new(cx, tokens, app_bindings, global_bindings, on_save, on_probe, on_capture_mode)`（L59）、`update_tokens`、`cancel_capture`、`is_capturing`、`report_registration_failure`（L339）、`app_action_for_keystroke`（L604）、`app_global_binding_conflicts`（L618） | 快捷键录入/冲突预检/注册失败回显；不要新造录制逻辑 |

> 组件内部渲染函数（如 `grid_card`、`page_header`、`nav_item`、`window_button`、`group_label`、`stat_card`、`section_title`）是当前文件私有复用点。如果视觉改动需要在同文件内多处一致，优先抽成该文件内私有小函数（例如共享 `shell_card`、`section_heading`）；**一旦第二个模块也要用，再提升到 `components/common.rs` 或按第 7 节分层，不要复制两份**。
> 组件文件约定：持久 View Entity 提供 `update_tokens(tokens, cx)`（由 `Root::sync_view_tokens` 统一调用）；纯组合函数直接收 `tokens: &ThemeTokens`；回调优先用 `impl Fn(..., &mut App) + 'static` 或 `Arc<dyn Fn(...)>`，不要传 `&mut UiState`。

## 7. 新封装该放哪一层（避免屎山）

- 仅一个组件文件内多处使用：该文件内私有 `fn`/小结构，不提升全局。
- 两个以上 UI 组件使用且只依赖主题/simple props：`src/ui/components/common.rs` 或独立主题小模块；纯格式化函数放 `src/ui/format.rs`；先更新本文件组件表。
- 依赖 `UiState`/导航/播放：放 `UiState` 方法或 `ui/playback.rs` 编排，不放进纯视觉组件。
- 持久化/取数/统计：`LibraryService` 或领域端口；不在 UI 写 SQL、不在组件里偷调 repository。
- 跨层流程：只在 `Root`/`LibraryService`/`PlayerActor` 现有职责边界内组合；不要为一个页面新增平行 app/bus/cache。
- 新主题/组件样式常量：主题放 `context.rs`/`theme.rs`；尺寸常量放使用它的组件顶部；**不要建一套新 design system**。
- 每新增一个可复用函数/组件，更新本文件对应表和“决策记录”，让下一个 Agent 能找到。

## 8. 待合并 / 待办 / 风险记录

| 日期 | 事项 | 处置 | 状态 |
|---|---|---|---|
| 2026-12-18 | 旧地图记录的 `hover_state_for` 已不存在；`queue_panel` 对应的是右侧队列抽屉而非常驻面板；`UiState::snapshot()` 不存在 | 已在本轮核对中改正（`HoverTracker::state_for/update`、`show_right_panel` + `render_queue_drawer`、删除 snapshot 说法） | 已修正 |
| 2026-12-18 | `PanelKind`/`right_panel`/`toggle_right_panel_view`/`toggle_right_panel_visible` 为遗留状态，无渲染消费方（`show_right_panel` 现由队列抽屉占用） | 已于 12-23 删除枚举、字段与两个 toggle 方法；`show_right_panel` 保留为队列抽屉开关 | 已清理 |
| 2026-12-18 | `track_list.rs::ROW_HEIGHT` 仅 `#[cfg(test)]`，运行时行高来自主题（现为 `tokens.list_row_height` / `AppTheme.list_row_height` 默认 58）；`active_sort` 字段无 UI 排序切换（注释称列表固定按标题升序） | 写组件时以字段/签名为准，不要假设 `ROW_HEIGHT` 可用于运行时布局 | 观察中 |
| 2026-12-18 | 原型有导航目录/假封面/假歌单，不应复制到真实 UI（侧栏歌单占位已在 A-1 移除） | 原型只作设计参考，数据以 `LibraryService`/`UiState` 为准 | 观察中 |
| 2026-12-19 | **UI A-1 暖色外壳已全部落盘**：`context.rs`、`sidebar.rs`、`top_bar.rs`、`search_box.rs`、`empty_state.rs`、`player_bar.rs`、`app.rs`、`icons.rs`（19:40–19:46）；地图已按新源码同步行号/签名 | 尚未做真实窗口验收；验收后若再调整这些文件，按源码复核第 2、3.3、6 节对应行号与签名（尤其 `Palette` 字段、侧栏 216px/顶栏 68px/播放条 87px、`MAIN_CONTENT_MAX_WIDTH=1240` 居中限宽、`icons::PLUS` 已删） | 待真实窗口验收 |
| 2026-12-23 | **A-2 列表样式与代码体检收口**：`list_row_height=58` 接入 `track_list.rs`/`thumbnail.rs`；`page_heading` 使用 `font_page_title()/font_page_serif()/font_serif`；行圆角 9 + 行底 `line-soft` 分隔；硬编码字号改走主题字阶（`detail_header.rs`、`now_playing.rs` 比例常量）；清理 `AppTheme`/`Config`/`ThemeTokens` 死字段与 `PanelKind`；`encoding_rs`/`raw-window-handle` 改为 `=` 锁版本；删除根目录快照并同步 README/文档 | A-1/A-2 仍待真实窗口验收；后续修改按源码复核第 2、3、6 节行号 | 待真实窗口验收 |
| 2026-12-23 | **曲目表六列还原（音质 + 更多操作）**：`track_list.rs` 新增 `COL_QUALITY_W=46`、调整 `COL_DURATION_W=58`/`COL_ACTIONS_W=28`/`COL_GAP=13`；`thumbnail.rs` 新增 `quality_badge` 与行尾更多按钮（`on_mouse_down` 阻止冒泡、`icons::MORE`）；`app.rs::render_track_menu` 改为原型 `.ctx-menu`（立即播放 / 下一首播放 / 查看歌手 / 查看专辑），`MENU_WIDTH=210`/`MENU_HEIGHT=168`；`icons.rs` 新增 `MORE`/`PLAY`；`context/theme` 新增 `BADGE 8.5`/`font_badge()` | 真实窗口验收时重点核对：更多按钮不触发行点击、菜单四项行为、音质徽章明暗对比；原型「添加到歌单…」与收藏心形暂不提供 | 待真实窗口验收 |
| 2026-12-23 | **歌单存储与歌单页按原型落地**：迁移 v6 新增 `playlists`/`playlist_tracks`（`domain/playlist.rs`、`domain/ports.rs::PlaylistRepository`、`infrastructure/db/playlist_repo.rs`、`application/playlist.rs::PlaylistService`、`Services.playlists`）；UI：`ui/components/playlist_view.rs`、`sidebar.rs` 歌单分组与新建入口、`ui/state.rs` 歌单状态/菜单/对话框/播放队列（`source_tracks()` 在歌单页切换来源）、`ui/app.rs::render_playlist_page/render_playlist_menu/render_playlist_dialog/play_playlist`；`icons.rs` 新增 `PLUS/EDIT/TRASH/X/INFO`（`MORE/PLAY` 已在上一轮加入）；`Palette` 新增 `danger_fg/tone_ink` | 真实窗口验收重点：新建/重命名校验与同名提示、删除需勾选确认且曲库曲目保留、添加到歌单子菜单与重复提示、歌单页播放/随机/筛选/移除、重启后歌单持久化；心形收藏按用户决定不做 | 待真实窗口验收 |
| 待补充 | 若发现多个页面各自维护同一视觉头部/按钮/空状态，或第二个组件复制了 `format_*`/`HoverTracker` 逻辑 | 按“一个实现，多处复用”合并到对应文件并更新本映射 | 待发现 |

## 9. 相关文档

- UI 重设计待办与阶段范围：[UI_REDESIGN_TODO.md](UI_REDESIGN_TODO.md)
- 更完整的工程背景与约束：[DEVELOPMENT_GUIDE.md](DEVELOPMENT_GUIDE.md)
- 原型（只作视觉参考，不是可直接运行的 Sonvel 组件）：[AppUI/sonvel-warm.html](../AppUI/sonvel-warm.html)
