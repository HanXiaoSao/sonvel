# sonvel Agent 复用地图

> 用途：改代码前先查这里，**优先复用已有实现，不为同一件事再造第二套**。
> 适用状态：2026-12-23 代码收口（0.0.2）；UI 目标以 `AppUI/` 原型 v1 与 [UI_SPEC.md](UI_SPEC.md) 为准，代码尚未迁移到新外壳。行号会随修改漂移，**以源码内符号搜索为准**。
> 配套文档：[DEVELOPMENT_GUIDE.md](DEVELOPMENT_GUIDE.md)（开发规范）、[TECH_SPEC.md](TECH_SPEC.md)（技术规范）、[UI_SPEC.md](UI_SPEC.md)（UI 规范）、[UI_REDESIGN_TODO.md](UI_REDESIGN_TODO.md)（落地待办）。

## 0. 使用规则

1. **先查表，再写函数 / 组件**；缺少能力才新增，并顺手更新本文件。
2. **同一职责唯一入口**：播放编排、主题令牌、格式化、提示、悬浮、列表、封面加载、歌单逻辑都不允许第二套。
3. **改共享底层**（按钮、列表、主题、播放）先查全部调用方，不复制组件分支维护。
4. **样式只用令牌**：颜色、字阶、间距从 `ThemeTokens` / `Palette` 取；新原型实现时按 `UI_SPEC.md` 扩充令牌，不在组件写死颜色或尺寸。
5. **业务状态唯一所有者**：播放 / 队列 / 导航 / 搜索 / 歌单状态在 `UiState`；播放命令只经 `ui/playback.rs`；组件不直接访问 SQLite 或 PlayerActor。
6. **禁止跨层直连**：UI 只消费 `AppEvent`；后台不持有 `Entity` / `Window`。
7. **默认不跑全量测试**；不生成临时日志 / 截图 / 备份目录；不新建平行 app / bus / cache。

## 1. 快速选路

| 要做的事 | 首选位置 | 不要做 |
|---|---|---|
| 全局配色、深 / 浅主题、强调色、背景令牌 | `src/ui/context.rs`（`Palette::for_mode`、`UiContext::tokens`）与 `src/ui/theme.rs`（`ThemeChoice`、`apply_theme`、`SkinPreset`、字体候选、`type_scale`） | 不在组件写十六进制 / 裸色 / 新调色板 |
| 新原型样式迁移 | `AppUI/proto.css` + `docs/UI_SPEC.md` → 扩展 `Palette` / `ThemeTokens` / 组件常量；逐切片替换 | 不直接复制 HTML/CSS 进代码；不保留旧暖色主题为长期选项 |
| 字阶 / 字体 | `ThemeTokens` 的 `font_*` 方法、`theme::type_size`、`install_app_fonts`、`mono_font_family`、`serif_font_family` | 不写死 `px(14)` 或另建字体链 |
| 数量 / 时长格式化 | `src/ui/format.rs`：`format_count`、`format_time`、`format_span` | 不手写千分位 / `mm:ss` |
| 主题按钮 / 图标按钮 / 悬浮态 | `components/common.rs`：`icon_button`、`IconButtonSpec`、`HoverTracker`（`state_for` / `update`） | 不新写 tooltip / 禁用态 / 悬浮渐变 |
| 切换模式 / 播放底栏 / 进度条 | `components/player_bar.rs`（`PlayerBarState`、`PlayerBarView`）、`components/progress_bar.rs`（`ProgressBarState`） | 不动 `on_playback_snapshot` 的 session/revision 校验；不重写进度 lock |
| 列表 / 行 / 封面加载 | `components/track_list.rs`（`track_list`、`page_heading`）、`components/thumbnail.rs`（`ThumbnailStore`、`TrackRowView`、`quality_badge`） | 不另写虚拟列表 / 封面加载器；不在页面重新排序数据 |
| 侧栏 / 顶栏 / 设置侧栏 | `components/sidebar.rs`、`components/top_bar.rs`、`settings_sidebar`；外壳组合在 `ui/app.rs::render_body` 等 | 不新增平行路由；不复活折叠 / 空壳入口 |
| 空 / 加载 / 错误态 | `components/empty_state.rs`：`empty_state`、`library_empty_state`；播放状态沿用 `PlaybackStatus` | 不每页自画不同空态 |
| Toast / OSD | `UiState::push_toast`（`pending_toast`）、`show_osd`；`Root` 的事件泵与渲染统一消费 | 不在组件内自建 toast 或 `println!` |
| 命令面板 / 快捷键 | `components/command_palette.rs::COMMANDS`、`base/config.rs`（`HotkeyAction`）、`ui/playback.rs::transport_action` / `apply_transport` | 不绕开现有播放入口 |
| 播放 / 暂停 / 下一首 / Seek / 音量 | `ui/playback.rs`（见 §4） | 不直接 `commands.send(...)` 或改组 Actor 状态 |
| 查曲库 / 统计 / 扫描 | `application/library.rs::LibraryService`；`application/playlist.rs::PlaylistService` | 不在 UI 读 SQLite；不重复聚合 |
| 播放次数 / 续播进度 | `UiState::record_playback_if_needed`、`LibraryService::mark_played` / `save_position` / `flush_plays` | 不在选歌 / 点击 / Loading / Ended 重复计数 |
| 歌词数据 / 显示 | `infrastructure/lyrics.rs`、`domain/lyrics.rs`、`components/lyrics_view.rs`、`components/immersive_view.rs` | 不复制解析器 / 计时；新页面复用接口 |
| 新增设置项 | `base/config.rs::Config`（`CONFIG_VERSION` 兼容迁移）+ 设置视图；新原型 13 分区按 `UI_SPEC.md` 重构 | 不在渲染函数里保存持久状态 |
| 播放模式 / 队列续播 | `UiState::cycle_play_mode`、`request_next_track`、`request_previous_track`、`resolve_pending_next_track`、`enqueue_next` | 不在新 UI 自己算下一首。新原型：单个模式按钮三态循环（顺序→单曲→随机），可新增 `PlayMode` 顺序枚举方法但复用现有模式状态 |
| 窗口按钮 / 拖动 / 边框 | `components/top_bar.rs` 的 `WindowControlArea`、`ui/window_style.rs`（`sync` / `sync_all`） | 不在页面层调 Win32；新标题栏 52 高沿用此机制 |
| 队列抽屉 | `app.rs::render_queue_drawer` + `components/queue_panel.rs`；`UiState::open/close/toggle_queue_drawer` | 不复活右侧常驻面板；新原型沉浸页右下角队列图标仍打开同一抽屉 |
| 歌单（存储 / 页面 / 菜单） | `domain/playlist.rs`、`domain/ports.rs::PlaylistRepository`、`infrastructure/db/playlist_repo.rs`、`application/playlist.rs`、`ui/state.rs` 歌单方法、`components/playlist_view.rs`、`app.rs::render_playlist_*` | 不新增第二套歌单表 / SQL；名称校验与主题色轮换只在 `PlaylistService` / `domain` |
| 图片 / 封面 | `infrastructure/image_loader.rs`、`components/thumbnail.rs`、`components/now_playing.rs` | 禁止缓存全尺寸封面；缩略图 64 / 卡片 256 / 大图 512，LRU 500、并发 8 |
| 新依赖 / 新迁移 | 先更新 `TECH_SPEC.md` 并获得确认 | 不擅自加依赖、不改已发布迁移 |

## 2. 目录与核心模块（当前源码）

```text
src/
  base/          bus.rs（事件/命令双通道）、config.rs（Config、目录回退、原子写）、id.rs、time.rs
  domain/        track.rs、audio_format.rs、playlist.rs、lyrics.rs、ports.rs、error.rs
  application/   library.rs（LibraryService、PlayBuffer、PlayRecorder）、playlist.rs（PlaylistService）、mod.rs（Services）
  infrastructure/db/{connection,migrations,playlist_repo,track_repo}.rs
                scanner/{mod,tag_reader}.rs、lyrics.rs、image_loader.rs
                player/{mod,rodio_output,playback_tests}.rs
                system/{tray,hotkey,autostart}.rs
  ui/            app.rs（Root 组合与事件路由）、state.rs（UiState / 导航 / 歌单状态）
                playback.rs（UI 播放编排）、context.rs、theme.rs、format.rs、icons.rs、window_style.rs、actions.rs
                components/：top_bar、sidebar、playlist_view、search_box、track_list、thumbnail、player_bar、
                progress_bar、queue_panel、now_playing、immersive_view、lyrics_view、album_grid、detail_header、
                search_groups、command_palette、empty_state、settings_view、hotkey_settings、statistics_view、
                list_chrome、common
tests/           incremental_scan.rs、library_scan.rs
AppUI/           HTML 原型与规范（不参与编译）
docs/            DEVELOPMENT_GUIDE / TECH_SPEC / UI_SPEC / UI_REDESIGN_TODO / AGENT_REUSE_MAP
```

## 3. UI 状态与渲染所有权

### 3.1 `ui/state.rs`
- `UiState` 持有：当前曲目与播放队列/历史、播放模式、导航（`sidebar_selection`、`browse_focus`、`nav_history`、`settings_tab`）、搜索词、`show_right_panel`（= 队列抽屉开关）、`is_immersive`、扫描/加载状态、菜单/对话框、`hover_tracker`、Toast / OSD、播放代次与 `PlaybackSession`、歌单状态（`playlists` / `active_playlist` / `playlist_tracks` / `playlist_filter` / `queue_playlist` / `playlist_dialog` / `playlist_menu`）。
- 关键方法（以源码符号为准）：`navigate` / `select_sidebar` / `go_back` / `open_artist` / `open_album`、`apply_search`、`load_next_page`、`load_browse_data`、`title_index`、`cycle_play_mode`、`on_track_changed`、`request_next_track` / `request_previous_track` / `resolve_pending_next_track` / `enqueue_next`、`record_playback_if_needed`、`on_playback_status_changed` / `on_playback_failed` / `on_playback_ended`、`open_queue_drawer` / `close_queue_drawer` / `toggle_queue_drawer`、`toggle_immersive`、`push_toast` / `show_osd`。
- 歌单方法：`load_playlists`、`load_playlist_tracks`、`open_playlist`、`enter_playlist`、`install_playlist_queue`、`append_tracks_to_queue`、`open_playlist_menu`、`open_playlist_dialog`、`submit_playlist_dialog`、`add_track_to_playlist`、`remove_track_from_playlist`、`set_playlist_filter`、`clear_playlist_filter`。
- 新原型落地时需要调整的枚举 / 状态（按切片，不整文件重写）：
  - `SidebarItem`：移除 `Recent`（最近播放入口在本版原型移除），新增 `Genres` / `Folders` / `Favorites`（按 `UI_SPEC.md`），默认显示与顺序可配置。
  - `SettingsTab`：由 5 项重构为 13 分区（见 `UI_SPEC.md` §7.5）。
  - `PlayMode`：保持 `LoopAll / LoopOne / Shuffle`；文案「列表循环」改「顺序循环」，UI 只用一个循环按钮。
  - 沉浸页布局：`enum ImmersiveLayout { Split, CoverOnly, LyricsOnly }`（或等价状态）；默认 `Split`。
  - `NavState`：`Playlist(PlaylistId)` 已存在；新页面按需追加，但不要另建一套导航栈。
- `UiState` 已有约束：`TRACKS_PAGE_SIZE=10_000`、`MAX_LOADED_TRACKS=600`、`MAX_PLAY_QUEUE=1000`、`NAV_HISTORY_LIMIT=64`、`MAX_LIMIT=10_000`；分页请求用 `library_generation` + `page_request_is_current` 双层校验；`record_playback_if_needed` 只在当前活动 Session 首次 `Playing` 时计数（目标改为真实收听时长口径前，保持现有测试通过）。

### 3.2 `ui/app.rs`（`Root`）
- `Root` 持有所有 `Entity`、事件泵、toast / osd、窗口焦点、子视图；`apply_event` 是唯一事件入口；`consume_events` 每帧处理上限 `MAX_EVENTS_PER_FRAME=64`、轮询间隔 `100ms`；顺序：事件分发 → 检测 `current_track_id` 变化重载歌词 → 显示 toast → `resolve_pending_next_track`。
- 渲染拆分：`render_top_bar`、`render_body`、`render_main_content`、`render_track_list`、`render_playlist_page`、`render_queue_drawer`、`render_settings`、`render_track_menu`、`render_playlist_menu`、`render_playlist_dialog`、`render_sort_menu`、`render`。新 UI 外壳 / 页面都在这些入口与子组件上改，不另起 `Root2`。
- `Root::new` 创建各 Entity 与订阅 Config；`sync_view_tokens` 把主题变化同步给需要重绘的持久 Entity；新增持久 View 时接入此链路。
- 窗口按钮 / 拖动用 `top_bar.rs` 的 `WindowControlArea`；不要自写系统窗口控制。

### 3.3 `ui/playback.rs`
- `PlaybackWiring` 由 `Root::wiring()` 私有构造；命令发送统一 `send_timeout(..., PLAYER_COMMAND_TIMEOUT=50ms)`。
- 入口：`toggle_playback`、`previous_track`、`next_track`、`request_track_play` / `request_track_play_from`、`send_seek_command` / `send_seek_from_control`、`set_volume`、`apply_transport`（托盘 / 全局热键统一入口）、`transport_action`。
- 不变量：路径查询失败必须退出 Loading 并 Toast；Play 成功后不手置 `Playing`，等 Actor 事件；断点续播在同一异步块里 `Seek`；UI 拖动 seek 发送失败要释放 pending；旧 Session / 旧 revision 事件不能影响新状态。

### 3.4 主题与外壳（当前旧实现 → 新原型迁移点）

- `ui/context.rs`：`ThemeTokens`（一帧标量：字号尺度、`is_dark`、行高、歌词模式、`Palette`、字体族、旧语义字段兼容映射）、`Palette::for_mode`、`UiContext::tokens`、`resolve_lyric_color`。迁移：先扩字段 / 替换值，再逐组件切到 `tokens.palette.*`；旧语义字段在调用方迁移完成后删除。
- `ui/theme.rs`：`ThemeChoice::{Dark, Light}`、`apply_theme`、`init_kit_theme`、`ControlStyle`、`SkinPreset`、`type_scale` / `type_size`、`install_app_fonts`、`PREFERRED_*_FONTS`、`lerp_color`、`cubic_bezier`。迁移：原型字号体系（`UI_SPEC.md` §4）、强调色变体、背景模式等先在此定义，不在组件内散落。
- `ui/window_style.rs`：`sync(window, cx, is_dark)` / `sync_all(app)`，`WM_NCCALCSIZE` / `WM_NCHITTEST`（5 DIP 边缘缩放）、DWM 外观同步。新标题栏继续复用，不在页面层调 Win32。
- `ui/icons.rs`：内联 Lucide SVG 常量。新原型需要的新图标（如 monitor-play、more、folder、filter 等）先复用已有或按同一格式追加；**`AppUI/icons.js` 只是原型雪碧图，不直接打包**。
- 现有旧暖色常量（如 216 侧栏、68 顶栏、87 播放条、1240 主内容宽、58 行高）在阶段 A/B 中按 `UI_SPEC.md` 替换；旧文档中的行号不再可靠。

## 4. 播放引擎、服务与数据库

### 4.1 `infrastructure/player`（UI 不直接调用，改行为必读）
- `PlayerActor` 独占 `RodioAudioOutput`；`PlayerCommand::{Play, Pause, Resume, Stop, SetVolume, Seek}` 全部带 `session`（`Stop/SetVolume` 除外）；`PROGRESS_INTERVAL=200ms`、`COMMAND_SEND_TIMEOUT=50ms`。
- `session` / `revision` 防串话；`Ended` 每个 session 只发一次；`Stop` 不算 Ended；`seek` 失败进 Error 并发 `PlaybackFailed`；`recover()` 重建输出并保留音量。
- **seek offset 语义**：`rodio_output::seek` 重建 `skip_duration(position).track_position()` 源，`Sink::get_pos()` 只计 seek 之后的时间；Actor 的 `position_offset = position` **只记一次**。`rodio_output.rs` 两个测试锁死此语义，禁止回退。

### 4.2 `application/library.rs`
- `LibraryService::{total, page, query_tracks_page, count, artists, albums, stats, title_index, get_track_path, get_track_details, get_track_summary, resume_candidate, quality_tier, set_favorite, mark_played, save_position, flush_plays, scan, scan_with_options, spawn_scan}`。
- `PlayBuffer` + `PlayRecorder` 攒批写播放次数（5s / 64 条）；`resume_candidate` 读 `last_position_ms`；`stats()` 供统计页；扫描有 `ScanGuard` 互斥。
- 目标（阶段 C/D）：真实收听时长统计、历史与聚合查询、标签写回、CUE、导入等新服务接口放在 `application/`，不放进 UI 或仓储之外。

### 4.3 数据库与领域
- `infrastructure/db/migrations.rs`：`LATEST_VERSION=6`，迁移只追加（v1 曲目、v2 FTS5、v3 拼音列、v4 `last_position_ms`、v5 `bit_depth`、v6 歌单）；新增表 / 列从 v7 起，用 `PRAGMA table_info` 检查后再 `ALTER`，事务内写 `user_version`。
- `domain/ports.rs`：`TrackRepository`、`PlaylistRepository`、`TrackScanner`、`AudioOutputPort`（`OutputBackendKind::Exclusive` 仅预留）；SQL 只在 `infrastructure/db/*`。
- `domain/track.rs`：`TrackMetadata`、`Track`、`TrackSummary`、`TrackFilter`、`TrackSort`、`ArtistEntry`、`AlbumEntry`、`LibraryStats`、`TrackQuery`；`domain/audio_format.rs`：`AudioFormat`、`QualityTier`。
- `base/config.rs`：`Config`（`CONFIG_VERSION=3`）、`load` / `save`（原子写）、`app_dir` 回退、热键默认值与迁移。新原型配置字段在此扩展并写迁移，旧值兼容。
- `base/bus.rs`：`PlayerCommand`、`AppEvent`、`HotkeyCommand`、`TrayCommand`、`PlaybackSnapshot`、`PlaybackSessionId`；关键事件无界 + 进度事件有界 100 + 全局序号合并；不要新增第二套事件通道。

### 4.4 扫描、歌词、图片
- `infrastructure/scanner`：`FsTrackScanner`、`tag_reader::read_track`、`pinyin_search_text`；并行上限 8 / 下限 2 / 阈值 24；增量复用 `reuse_if_unchanged`；不可读目录不清理记录。目标扩展：多目录选项、排除规则、CUE、艺术家归类、文件夹封面优先级。
- `infrastructure/lyrics.rs`：`load_lyrics`（`.lrc` 优先 → 内嵌标签）、`parse_lrc`（时间戳、多时间戳、offset、增强逐字、翻译合并、GB18030 回退）；`domain/lyrics.rs`：`Lyrics::{index_at, word_index_at}`。目标：多格式解析、角色 / 罗马音、编辑与来源。
- `infrastructure/image_loader.rs` + `components/thumbnail.rs`：解码前缩放、LRU 500、并发 8、封面 512；目标：封面取色、预模糊缓存、歌手头像）。

## 5. 测试与验证资产

- 单元 / 集成测试（共 133，1 ignored）：`base/config`、`ui/theme`、`ui/format`、`domain/playlist`、`domain/audio_format`、`application/library`、`application/playlist`、`infrastructure/db/{migrations,track_repo,playlist_repo}`、`infrastructure/scanner`、`infrastructure/lyrics`、`infrastructure/player/{mod,rodio_output,playback_tests}`、`infrastructure/system/autostart`、`ui/state`、`ui/playback`、`ui/app`、`ui/components/{player_bar,progress_bar,command_palette,statistics_view,list_chrome,track_list,sidebar,thumbnail}`、`tests/{incremental_scan,library_scan}`。
- 测试专用辅助：`UiState::seed_playback_session_for_test`、`pending_seek_count_for_test`、`ProgressBarState::test_begin_seek`、`PlayerBarState::progress_locked_for_test` 等，仅测试模块可用。
- 新切片验证：AI 只跑 `cargo fmt --all --check` / `cargo clippy --all-targets -- -D warnings` / `cargo check --all-targets`；涉及播放状态机、迁移、扫描、UI 列表与设置兼容的改动需补测试，并由项目负责人运行 `cargo test --all-targets`。
- 不可回退的播放约束：Session / Revision 校验、Ended 只推进一次、Seek 失败释放 pending、路径失败退出 Loading、播放计数 gate、seek offset 只记一次（详见 `TECH_SPEC.md` §3 与 `DEVELOPMENT_GUIDE.md` §2）。

## 6. 新封装放哪一层

- 仅一个组件文件内多处使用 → 该文件私有 `fn` / 小结构。
- 两个以上组件复用且只依赖 token / props → `components/common.rs`（或按新原型拆出的共享组件模块），并更新本表。
- 依赖 `UiState` / 导航 / 播放 → `UiState` 方法或 `ui/playback.rs`；不放进纯视觉组件。
- 持久化 / 取数 / 统计 → `LibraryService` / `PlaylistService` / 新应用服务 + 端口；UI 不写 SQL。
- 新令牌 / 新组件样式常量 → `theme.rs` / `context.rs` / 组件顶部常量，按 `UI_SPEC.md`；不另建 design system。
- 新增可复用函数 / 组件 → 同步更新本文件。

## 7. 已知陷阱（必须遵守）

1. 旧地图的 `hover_state_for`、`UiState::snapshot()` 已不存在；当前是 `HoverTracker::state_for/update` 与直接 `read` 字段 / 访问方法。
2. 虚拟列表行必须 `w_full` 并有明确列宽，避免测量塌缩；运行时行高取 `tokens.list_row_height`（列表）/ `tokens.row_height`（紧凑列表）。
3. 强调色在明暗主题的方向相反：不要在 accent 底上用 accent 字；用对应 token。
4. 不用 `window.blur` 释放焦点；焦点交还 Root 的 `FocusHandle`。
5. 图片必须解码前缩放；全尺寸封面缓存是内存失控主因。
6. 进度类事件通道必须有界可丢；关键事件无界不错序。
7. 旧路径失败不得清除新 Loading；旧 Session / revision 的 seek ack 不得解锁新 seek。
8. 配置写盘用临时文件 + rename；解析失败备份 `config.toml.bad`；SQLite 迁移只追加。
9. 播放模式按钮新原型为单按钮三态循环，不新增独立随机按钮；`PlayMode` 现有三值直接复用。
10. **桌面歌词、铃动窗明确不做**：不要新增相关窗口、样式、快捷键或设置分区；`AppUI/` 原型是唯一新 UI 依据（旧 `sonvel-warm.html` 已删除）。
11. 旧暖色 A-1/A-2 常量（216 侧栏 / 68 顶栏 / 87 底栏 / 1240 主内容宽 / 暖色色板）在阶段 A/B 替换为 `UI_SPEC.md` 数值，不要在新代码中继续引用旧数值。

## 8. 相关文档

- 开发规范与状态：[DEVELOPMENT_GUIDE.md](DEVELOPMENT_GUIDE.md)
- 技术规范：[TECH_SPEC.md](TECH_SPEC.md)
- UI 规范：[UI_SPEC.md](UI_SPEC.md)
- 落地计划：[UI_REDESIGN_TODO.md](UI_REDESIGN_TODO.md)
- 原型与可视化规范：[AppUI/spec.html](../AppUI/spec.html)
