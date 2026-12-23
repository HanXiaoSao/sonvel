# 本地音乐播放器（Sonvel）— 项目开发指南

> 本文是 Sonvel 唯一的**项目状态、工程规范与设计系统**来源（D-16 / D-17）。
> 最近一次按源码核实：**2026-12-23**（含暖色 A-1/A-2 落盘与代码体检修复后的最终读数）。
> 凡是无法从当前源码 / 配置 / 测试核实的说法，文中标注「待核实」；不要再凭旧印象补写。

---

## 0. 项目当前状态（唯一事实来源）

- 版本：`sonvel 0.0.2`；技术栈：Rust（edition 2024，MSRV 1.89，`rust-toolchain.toml` 锁 1.99.1）+ `gpui-kit 0.11.0`；目标平台：Windows 本地音乐播放器。
- 源码规模（12-23 收口后）：`src/` 约 2.72 万行、`tests/` 2 个集成测试文件（386 行），全仓约 2.76 万行；全仓 `#[test]` **133 个**（其中 1 个 `#[ignore]`：`src/infrastructure/player/mod.rs` 的 `actor_starts_and_accepts_stop`，需真实音频设备）。测试分布见 §10.1。
- 构建/验证脚本：`dev.ps1`（fmt → clippy → check → test）、`.github/workflows/ci.yml`（windows-latest + 1.99.1）。2026-12-23 由 AI 复核：`cargo fmt --all --check` 通过、`cargo clippy --all-targets -- -D warnings` 通过（0 warning）、`cargo check --all-targets` 通过；全量 `cargo test --all-targets` 12-23 未运行（按 §1.1 默认不跑），沿用 12-17 基线（115 通过 + 1 ignored）。
- 仓库状态：当前工作目录无 `.git`（`git` 不可用）；旧文中的 `main` 分支 / `baseline-v0.0.1` / `v0.0.2` 标签**待核实**；根目录遗留的 `src_only_snapshot.txt` 已于 12-23 删除。

### 0.1 阶段进度

| 阶段 | 状态 | 依据（可从源码/文档核实） |
|---|---|---|
| P0 骨架、P1 曲库扫描/搜索、P2 播放引擎/播放条、P3 设置/歌词/队列、P4 交互进阶（导航栈、搜索防抖、命令面板、右键菜单、缩略图缓存等） | 已完成 | 模块与常量在源码中；133 测试；旧 §10 已并入本表 |
| 12-16/12-17 播放引擎与事件总线修复（Session/Revision/Seek/Ended 竞态、结束只推进一次、进度/命令超时、路径查询失败退出 Loading） | 已完成（有测试覆盖） | `ui/state.rs` 21 测试、`ui/playback.rs` 8 测试、`infrastructure/player/playback_tests.rs` 12 测试 |
| 12-18 代码去重体检重构（`ui/format.rs` 统一格式化、`common::HoverTracker` 统一悬停、`ui/playback.rs` 播放编排搬移等） | 已完成 | `src/ui/format.rs` 40 行、`src/ui/components/common.rs`（`HoverTracker`）、`src/ui/playback.rs` 1048 行 |
| **UI A-1 暖色外壳与主题**（`context.rs` 暖色 Palette、`sidebar.rs`、`top_bar.rs`、`search_box.rs`、`empty_state.rs`、`player_bar.rs`、`app.rs` 主内容限宽、`icons.rs`） | **源码已落盘（12-19）；12-23 文档与遗留字段收口；尚未真实窗口截图验收** | 见 §7；`docs/UI_REDESIGN_TODO.md` 已同步为进行中 |
| **UI A-2 音乐库列表样式**（12-22 预备 token，12-23 接入：`list_row_height=58`、衬线页头 34/45、行圆角 9、行底 `line-soft` 分隔、音质列 46 + 更多操作列 28 + 曲目菜单） | **源码已落盘（12-23）；尚未真实窗口验收；顶层操作区按钮待确认** | `track_list.rs`/`thumbnail.rs`/`app.rs`/`theme.rs`/`context.rs`/`icons.rs`；见 §7.6–§7.8 |
| **歌单存储与歌单页（12-23，用户决定按原型落地；心形收藏砍掉不做）**：迁移 v6 `playlists` + `playlist_tracks`、`PlaylistService`、侧栏歌单分组、歌单详情页、新建/重命名/删除对话框、添加到歌单子菜单、移除与页内筛选、歌单播放队列 | **源码已落盘（12-23）；尚未真实窗口验收** | `domain/playlist.rs`、`infrastructure/db/playlist_repo.rs`、`application/playlist.rs`、`ui/state.rs`、`ui/app.rs`、`ui/components/{playlist_view,sidebar}.rs`；见 §8、§7.8 |
| UI A-3 播放条对齐 / A-4 验收 | 进行中（A-3 规格已随 A-1 落盘，A-4 待真实窗口验收） | `docs/UI_REDESIGN_TODO.md` 阶段 A |
| 阶段 B（B1 专辑/歌手、B2 搜索与命令面板、B3 队列与沉浸、B4 设置/快捷键/状态页） | 待做 | 同上 阶段 B |
| 阶段 C（自建歌单、本地背景图、歌词工作室、自绘标题栏/窗口控制） | 待单独决策 | 同上 阶段 C |

> 阶段 A 总原则（`docs/UI_REDESIGN_TODO.md`）：采用暖色方向分阶段落地，不走 WebView，用 GPUI 复刻（阴影/模糊/字体允许等价简化）；**保留现有原生窗口控制/自绘标题栏后置到阶段 C**；阶段 C 新功能不纳入换皮；业务逻辑（播放/队列/扫描/DB）不改。

### 0.2 下一步（按顺序，不要跳）

1. **A-1 + A-2 + 歌单功能真实窗口验收**：按 `docs/UI_REDESIGN_TODO.md` 在真实窗口截图核对（1280×800、1440×900、1920×1080；行为一致；底部不裁切；保存截图对照）；重点回归歌单新建/重命名/删除确认、添加到歌单子菜单与重复提示、歌单页播放/随机/筛选/移除、重启后歌单仍在；同步勾选 A4。
2. **确认 A-2 剩余项**：是否补顶层「随机播放 / 播放全部」操作区。
3. **A-3 播放条核对**：对齐暖色规格（不改事件与 Session 规则；1280 宽度不重叠；封面空占位）。
4. **A-4 阶段验收**：三分辨率真实窗口截图存证 + 行为回归。
5. **B1 → B4**：专辑/歌手 → 搜索与命令面板 → 队列与沉浸 → 设置/快捷键/状态页。
6. **C 阶段**：先单独决策，再落地（自建歌单已在 12-23 按用户决定落地；收藏/心形已明确不做）。
7. 非阻塞技术欠账（不挡 UI 主线）：搜索 LIKE 全表扫描基准（C1）、`UiState` 拆分（C4）、性能基线复测（§11）、退出时窗口句柄错误日志上游复现。

执行规则（`UI_REDESIGN_TODO.md`，7 条）：一次只做一个切片并列出文件范围；不新增依赖/WebView；真窗口验收；默认不跑全量测试；不生成根目录额外日志/备份/截图目录；完成后停下汇报。

### 0.3 最近一次体检结论（时间线）

- **2026-12-23 歌单存储与歌单页按原型落地**：迁移 v6（`playlists` / `playlist_tracks`）、`PlaylistRepository` + `SqliteTrackRepository` 实现、`PlaylistService`、`Services.playlists`；UI 侧 `UiState` 新增歌单列表/当前歌单/歌单曲目/对话框/菜单与歌单播放队列，侧栏新增歌单分组，歌单详情页 `playlist_view.rs`，曲目菜单新增「添加到歌单…」子菜单与「从此歌单移除」；心形收藏按用户决定砍掉不做。
- **2026-12-23 代码体检与收口**：接入 12-22 新增的 A-2 token（`list_row_height=58`、衬线页头、`PAGE_TITLE/PAGE_SERIF`）；曲目行圆角 9 + 行分隔；清理死字段（`AppTheme.list_background/font_ui/font_mono`、`Config.font_ui/font_mono`、`ThemeTokens` 4 个旧字段、`UiState::PanelKind/right_panel/toggle_right_panel_*`）；`encoding_rs`/`raw-window-handle` 改为 `=` 精确锁定；移除根目录快照；同步 README 与本文档。见 §14.2、§15。
- **2026-12-18 代码去重体检**：收拢 UI 格式化（`format.rs`：`format_count/format_time/format_span`）、图标悬停（`HoverTracker` / `HoverState`）、播放编排（`ui/playback.rs`）。仍保留的欠账见 §14。
- **2026-12-19 UI A-1 暖色外壳落盘**：见 §7、§15。
- **2026-12-08 历史体检**：修复项（事件丢弃、缩略图取消、Loading/Error 状态、扫描清理缺口、`ScanOutcome` 等）已并入源码与测试；未完成/暂缓项集中在 §14；不再重复堆叠旧记录。

### 0.4 竞品借鉴评估（LyciaMusic）

结论摘要见 §16。已吸收：增量扫描跳过未变文件、扫描半核算力池、音质分级（`QualityTier`）、播放次数 gate 等。未采纳/未做：WebView、`backdrop-blur`、自建歌单、播放历史表聚合等；详见 §16。

---

## 1. 项目定位与硬约束

- Windows 桌面本地音乐播放器；纯 Rust 桌面栈（`gpui-kit` 0.11.0），**不用 Electron / Tauri / WinUI / WebView / egui / iced**（D-01）。
- 目标格式：MP3 / FLAC / M4A / OGG / WAV（`AudioFormat::DEFAULT_SUPPORTED` 共 9 项）；不打包 FFmpeg，不引入 WASAPI 独占输出（`AudioOutputPort` 预留）。
- 默认暗色、支持 Light 手动切换并持久化（D-02）；不做亮色自动跟随。
- 用户反馈优先；每次一项任务、可运行程序为阶段目标（D-05）。

### 1.1 协作方式（强制，D-08）

**命令边界**

| 谁 | 可执行 |
|---|---|
| AI 助手 | `cargo check --all-targets`、`cargo clippy --all-targets -- -D warnings`、`cargo fmt --all --check`；**默认不再运行 `cargo test`**（2026-12 用户明确表示以后不用测试作为默认要求）；不得创建临时工程、不得启动应用 |
| **用户 / lead** | `cargo run`、`cargo build`、真实窗口验证、`dev.ps1` |

- **禁止提权**：严禁 `sudo` / `runas` / 管理员权限；遇到权限错误（如 os error 5）立即停止并汇报，不得擅改 ACL。
- 不建临时工程、验证工程或 sandbox 副本；验证代码只写进正式项目。
- 每次只处理用户当前确认的**一项**任务，完成后立即停止并回执；不擅自改名、不修改任务范围外文件。
- 固定回执四段：①修改文件 ②核心改动（签名/结构体，不贴大段代码）③验证结果（check/clippy/fmt；跑过 test 才贴）④等待确认。
- 版本控制旧约定（基线标签等）因当前无 `.git`，**待核实**；`.gitattributes` 锁 LF、`.gitignore` 含 `/target`、`/.sonvel_data/`、`dev.log`、`/.workbuddy/`、`/sonvel-ui/` 仍在。根目录临时快照 `src_only_snapshot.txt` 已于 2026-12-23 删除，根目录不再保留临时文件。

---

## 2. 项目命名与开源准备

- 代号 `sonvel`；`APP_NAME = "sonvel"`；仓库预期为 `https://github.com/HanXiaoSao/sonvel`（**待核实**，当前无 `.git`）；MIT License（**待核实**）。
- 公开前检查：README 现状（12-23 已按源码更新）、依赖许可证、`.gitignore`、凭据、个人路径；`inventory-system` 是另一个项目，**严禁**将其推送或覆盖。
- `README.md` 已于 2026-12-23 更新：暖色单行顶栏 / 固定侧栏 / 队列抽屉、列表 58px 行高与衬线页头、依赖精确锁定、133 测试等与源码一致；阶段 A 未真实窗口验收的事实已如实标注。

---

## 3. 已确认决策（D-01…D-17）

| 编号 | 决策 | 现状/备注 |
|---|---|---|
| D-01 | Rust + gpui-kit | 不用 Electron/Tauri/WebView |
| D-02 | 暗色默认 | Dark/Light 手动切换并持久化（`Config.theme`，默认 `"Dark"`） |
| D-03 | 外观客制化延后 | 仅 Dark/Light 与预设（`skin_preset`），不做自定义背景/控件类型 |
| D-04 | 默认系统字体 | 不打包字体；`PREFERRED_SANS_FONTS`/`PREFERRED_MONO_FONTS` 回退 |
| D-05 | 首版最小可用，功能逐步增加 | 每个阶段以可运行程序为目标 |
| D-06 | 依赖稳定且可持续 | 精确 `=` 锁版本 |
| D-07 | 波形与频谱本期砍掉 | 不做预计算波形/实时频谱 |
| D-08 | 不建临时工程；run 由用户/lead 跑 | 见 §1.1 |
| D-09 | UI 与功能分离、单向数据流 | View 收 props/callback/Action；`UiContext` 只在组合根 |
| D-10 | 从第一行按专业工程写 | 可扩展、避免临时补丁堆积 |
| D-11 | 主流格式分层支持 | 独占输出暂不实现，见 §8 |
| D-12 | 单包双 target：`lib.rs` + bin | 库公开能力，`main.rs` 只组装 |
| D-13 | 用 `base` 代替 `core` | 避免与内置 crate 同名 |
| D-14 | 主题色单向下发 | 组件只接收 `ThemeTokens`；`context.rs` 仍保留旧字段兼容 |
| D-15 | UI 重绘严格隔离 | 进度条/搜索防抖/缩略图用独立最小状态与节流 |
| D-16 | 单一文档来源 | 原开发规范已并入本文；`docs/` 仅保留 GUIDE、`AGENT_REUSE_MAP.md`、`UI_REDESIGN_TODO.md` |
| D-17 | 状态只在一处维护 | 阶段进度与下一步只写 §0 |

---

## 4. 架构

### 4.1 分层与依赖方向

```
ui  ──►  application  ──►  domain  ◄──  infrastructure
│                                              ▲
└────────────── base（工具/配置/事件/ID/时间）──┘（全层可用）
```

- 单向依赖：`ui` 不直接读 SQLite、不直接调 rodio；后台不持有 `Entity`/`Window`。
- 线程边界：UI 线程跑 GPUI；扫描/解析、播放 actor、数据库写入在后台线程/执行器；跨线程只通过 `base::bus` 事件通道与 `PlayerCommand`/`HotkeyCommand` 通道通信。

### 4.2 当前目录职责（12-23 收口后；行数为 `wc -l` 计数）

| 路径 | 职责（代表项） |
|---|---|
| `src/lib.rs`（13） | 导出 `base/domain/application/infrastructure/ui` |
| `src/main.rs`（309） | 组装：配置/日志/服务/`WindowOptions`（centered 1200×800，`titlebar: Some(... appears_transparent: true)`、`app_owns_titlebar_drag: true`）、托盘/热键保活、音频设备不可用降级、`PlayerActor::spawn`、`Root::new` + 事件泵；同时从同一 `SqliteTrackRepository` 派生 `TrackRepository`/`PlaylistRepository` |
| `src/base/` | `bus.rs`（283，事件与命令）、`config.rs`（615，配置/目录/迁移）、`id.rs`（50）、`time.rs`（33） |
| `src/domain/` | `track.rs`（193，曲目/过滤/排序/统计结构）、`playlist.rs`（100，`Playlist`/名称校验/主题色）、`ports.rs`（307，`TrackRepository`/`PlaylistRepository` 端口 trait）、`audio_format.rs`（212，格式与 `QualityTier`）、`lyrics.rs`（74）、`error.rs`（37） |
| `src/application/` | `mod.rs`（78，`Services`/`PlaybackAvailability`）、`library.rs`（653，`LibraryService`、`PlayBuffer`、`PlayRecorder`）、`playlist.rs`（182，`PlaylistService`/名称校验与主题色轮换） |
| `src/infrastructure/db/` | `mod.rs`（36，`DATABASE_FILE="library.db"`）、`connection.rs`（118）、`migrations.rs`（308，`LATEST_VERSION=6`，v6 歌单表）、`track_repo.rs`（1352，LIKE/拼音查询、播放入库等）、`playlist_repo.rs`（355，歌单 CRUD 与有序成员关系） |
| `src/infrastructure/player/` | `mod.rs`（439，`PlayerActor`/`PlayerHandle`）、`rodio_output.rs`（141）、`playback_tests.rs`（705） |
| `src/infrastructure/scanner/` | `mod.rs`（617，扫描/增量/半核池）、`tag_reader.rs`（133，标签与拼音文本） |
| `src/infrastructure/` 其他 | `lyrics.rs`（580，LRC/内嵌歌词解析）、`image_loader.rs`（40）、`system/{tray.rs(93), hotkey.rs(375), autostart.rs(101)}` |
| `src/ui/` 根 | `app.rs`（3927，`Root`/`App` 渲染与事件分发、歌单页/菜单/对话框）、`state.rs`（2823，`UiState` 状态机与歌单状态）、`playback.rs`（1048，播放编排与超时）、`context.rs`（337，`ThemeTokens`/`Palette`/`UiContext`）、`theme.rs`（403）、`window_style.rs`（320）、`icons.rs`（139，含 `MORE/PLAY/PLUS/EDIT/TRASH/X/INFO`）、`format.rs`（40）、`actions.rs`（18）、`mod.rs`（10） |
| `src/ui/components/`（22 个模块） | `top_bar`（314）、`sidebar`（531，含歌单分组/新建入口）、`playlist_view`（330，歌单头部与信息行）、`search_box`（189）、`player_bar`（1191）、`empty_state`（109）、`track_list`（543）、`album_grid`（790）、`detail_header`（228）、`list_chrome`（457）、`now_playing`（280）、`immersive_view`（474）、`lyrics_view`（324）、`progress_bar`（412）、`queue_panel`（119）、`command_palette`（585）、`search_groups`（194）、`settings_view`（572）、`hotkey_settings`（853）、`statistics_view`（169）、`thumbnail`（648）、`common`（264） |
| `tests/` | `incremental_scan.rs`（186）、`library_scan.rs`（200），各 3 测试 |

### 4.3 状态管理原则（10 条）

1. 业务状态集中在 `UiState`（`ui/state.rs`）；组件只渲染与回调，不直接写 SQLite / 不直接发 `PlayerCommand`。
2. `UiContext`（`ui/context.rs`）持 `services: Arc<Services>`、`config: Entity<Config>`、`theme: Entity<AppTheme>`、`ui: Entity<UiState>`；主题以 Entity 持有，不每帧 clone `AppTheme`。
3. 主题只经 `ThemeTokens`（`Copy`、无堆分配）下发；`Palette::for_mode(is_dark)` 为唯一调色板来源；旧语义字段由 `tokens()` 从 `Palette` 映射保留兼容（12-23 已移除无引用的 `list_background/sidebar_foreground/title_bar/title_bar_border`）。
4. 播放会话身份由 `UiState.playback_session()` = `PlaybackSessionId::from_raw(play_request_generation)` 决定；非当前会话事件一律忽略。
5. `show_right_panel` 仅表示右侧队列抽屉开关（浮层，非常驻面板）；旧「右侧常驻面板」已下线，遗留 `PanelKind/right_panel/toggle_right_panel_*` 已于 12-23 删除。
6. 侧栏固定常显（`SIDEBAR_WIDTH=216`），无折叠状态；设置页切为 `settings_sidebar`，返回入口置底。
7. 沉浸页（`immersive_view`）为覆盖层，保留 `now_playing` 的封面/元信息复用。
8. 导航用 `NavState`（`Sidebar/Artist/Album/Settings`）+ `BrowseFocus` 分离；`NAV_HISTORY_LIMIT=64`。
9. UI 播放编排（请求播放、路径查询失败退出 Loading、重试、Seek、音量、OSD）统一在 `ui/playback.rs`；`app.rs` 只做事件路由与 `render_*`。
10. 主题/外观/快捷键等偏好持久化走 `Config`（`base/config.rs`）；运行时变更由 `Config::save()` 落盘。

---

## 5. 已实现功能与核心设计

### 5.1 线程边界与并发模型

- 启动（`main.rs`）：`init_tracing` → 日志目录 `Config::app_dir()/logs`（失败回退系统临时目录 `sonvel/logs`），`Rotation::DAILY`、`max_log_files(7)`；`Config::load()`；初始化 `UiState::boot(playback_unavailable)`；`WindowOptions` + `Root::new`；`PlayerActor::spawn(events)`（失败则降级 `PlaybackAvailability::Unavailable`，日志 `no usable audio output; starting in playback-unavailable mode`）；托盘与热键运行时存入 `SystemIntegrationsLifetime` 保活；退出时 `player_actor.shutdown()`。
- 播放 actor（`infrastructure/player`）：命令经 `send_timeout`（UI 侧 `PLAYER_COMMAND_TIMEOUT=50ms`；actor 侧 `COMMAND_SEND_TIMEOUT=50ms`）；进度事件间隔 `PROGRESS_INTERVAL=200ms`；播放失败先 `output.recover()` 重试一次（warn `"playback failed, trying to recover audio output"`），仍失败则 error `"playback still failed after recovering audio output"`。
- 扫描（`infrastructure/scanner`）：`PROGRESS_INTERVAL=64`（配合 `Throttled` 100ms 节流）；`MAX_PARSE_WORKERS=8`、`MIN_PARSE_WORKERS=2`、`PARALLEL_THRESHOLD=24`，并行时预留一半 CPU 给 UI；`reuse_if_unchanged` 仅 stat 一次：未强制刷新、库中已有索引键、mtime 与文件大小均一致 → 直接回用元数据快照，不解析标签。隐藏文件跳过。非字节级“流派回填”不触发重解析（流媒体为可选标签）。
- 播放次数写入（`application/library.rs`）：`PlayBuffer`（内存 BTreeMap）批量攒写；`PlayRecorder` 后台线程每 `PLAY_FLUSH_INTERVAL=5s` 或退出时 `flush_plays`，`PLAY_FLUSH_BATCH=64`，调用 `repository.record_plays(&batch, Timestamp::now())`。
- 图片：缩略图 `MAX_THUMBNAILS=500`、并发 `MAX_CONCURRENT_LOADS=8`、解码前缩放 `MAX_THUMB_PIXELS=64` / `MAX_COVER_PIXELS=256`；`now_playing` 封面 `MAX_COVER_SIZE=512`；LRU 取消。

### 5.2 事件总线与并发（`base/bus.rs`，254 行）

- 双通道：**critical 事件无界**（`channel()` 的 critical 列）；**进度事件 `bounded(100)`**，满时丢弃低价值事件（`is_low_value` 仅 `PlaybackProgress`）。
- 全局发送序号 `POSTED_SEQ: AtomicU64`；`EventReceiver::drain(&self, max)` 先取 critical、再补 progress，按 seq 归并为单调顺序，保证关闭/结束等关键事件不会被进度事件淹没或超前。
- 播放命令 `PlayerCommand`：`Play{session, path}`、`Pause{session}`、`Resume{session}`、`Stop`、`SetVolume(f32)`、`Seek{session, position, request_id}`。
- `PlaybackSessionId(u64)`：`0` 表示无会话；`from_raw/raw/is_some`。
- `PlaybackSnapshot{status, position, volume, session, revision}`（`volume` 默认 `1.0`）；`PlaybackStatus::{Stopped, Loading, Playing, Paused, Error}`。
- `AppEvent`：`LibraryChanged{total}`、`PlaybackProgress(PlaybackSnapshot)`、`PlaybackStatusChanged{session, revision, status}`、`PlaybackEnded{session}`、`PlaybackFailed{session, path, reason}`、`PlaybackSeekCompleted{session, revision, request_id, position, succeeded}`、`TrayCommand(TrayCommand)`、`HotkeyPressed(HotkeyAction)`、`HotkeyRegistrationFailed{action, binding, reason}`、`ScanFailed{reason}`。
- 其他命令：`HotkeyCommand`（`ReplaceBindings{app_bindings, global_bindings}`、`SetCaptureMode(bool)`、`SetWindowFocused(bool)`、`ProbeBindings{...}`）；`TrayCommand`（`ToggleWindow/TogglePlayback/PreviousTrack/NextTrack/Quit`）。
- 事件泵（`app.rs`）：`MAX_EVENTS_PER_FRAME=64`、`EVENT_POLL_INTERVAL=100ms`，每帧处理上限避免一次涌入卡死渲染。

### 5.3 配置与数据目录（`base/config.rs`）

- `CONFIG_VERSION = 3`；`Config` 字段：`version, theme_name("Ayu Dark"), theme("Dark"), font_ui("Microsoft YaHei UI"), font_mono("Cascadia Mono"), font_scale(1.0), skin_preset("default"), library_paths, auto_scan_on_startup(true), minimize_to_tray_on_close(false), launch_on_startup(false), app_hotkeys, global_hotkeys, lyrics_mode(Line), lyric_active_color(None), lyric_inactive_color(None), lyrics_display_mode(Original)`。
- 默认应用内快捷键（7）：`PlayPause=Space`、`Prev=Ctrl+Left`、`Next=Ctrl+Right`、`SeekBackward=Left`、`SeekForward=Right`、`VolumeUp=Ctrl+Up`、`VolumeDown=Ctrl+Down`。
- 默认全局快捷键（3）：`PlayPause=Ctrl+Alt+Space`、`Prev=Ctrl+Alt+Left`、`Next=Ctrl+Alt+Right`；**不再从应用内键推导**（旧 `Ctrl+Alt+` 推导会导致重复冲突）。
- 目录解析 `Config::app_dir()`：按顺序探测 `%LOCALAPPDATA%\sonvel` → Roaming `data_dir\sonvel` → Documents\`sonvel` → 当前目录 `.sonvel_data`，首个可创建且可写（`ensure_writable`）者胜出；失败返回 `DataDirectoryUnavailable`。
- 路径：`Config::path()`=`app_dir/config.toml`；`themes_dir()`=`app_dir/themes`；`kit_themes_dir()`=`themes/kit`；数据库 `%LOCALAPPDATA%\sonvel\library.db`（`DATABASE_FILE="library.db"`）；日志 `app_dir/logs`。
- 加载 `Config::load()`：toml 解析失败把原文件备份为 `config.toml.bad` 后走默认；旧版本按 `version` 迁移（v2→v3 清理重复/非法全局绑定并回填默认）。
- 保存 `Config::save()`：写临时文件 `config.toml.{pid}.{seq}.tmp` 后 rename 原子替换。配置 5 个测试。

### 5.4 数据库、曲库与搜索

- 迁移（`migrations.rs`）：`LATEST_VERSION = 5`；每步一个版本独立事务写 `user_version`；`tracks` 主表 + 索引；v2 建 `tracks_fts`（FTS5：title/artist/album）并回填；**v3 拼音列** `title_pinyin/artist_pinyin/album_pinyin` + 三索引；**v4 `last_position_ms`**；**v5 `bit_depth`（可空）**。打开高于 `LATEST_VERSION` 的库报错 `database schema v{current} is newer than supported v{LATEST_VERSION}`。
- FTS5 **只写不读**：写入统一走 Repository（不用触发器，给未来分词留口）；当前搜索不查询 `tracks_fts`。
- 搜索（`track_repo.rs`，15 测试）：`LIKE` 六列 OR（title/artist/album + 三个拼音列），`ESCAPE '\\'`；多词 AND；拼音排序 `ORDER BY (title_pinyin=''), title_pinyin COLLATE NOCASE ...`；歌手/专辑按 MIN(拼音) 排序；`title_index` 分组。`EXPLAIN QUERY PLAN` 已有测试；全表扫描优化（C1）暂缓。
- 连接（`connection.rs`）：`busy_timeout 5s`、`synchronous NORMAL`、`foreign_keys ON`、尝试 WAL；启动时写探测并给出只读/权限诊断日志（保留 sidecar 文件）。
- 曲库服务（`application/library.rs`，3 测试）：`LibraryService` 提供 `total/page/query_tracks_page/count/set_favorite/mark_played/save_position/resume_candidate/quality_tier/flush_plays/artists/albums/stats/title_index/get_track_path/get_track_details/get_track_summary/scan/scan_with_options/spawn_scan`；`new` / `new_for_deterministic_counts`（测试用）。
- 领域模型（`domain/track.rs`）：`TrackMetadata`、`Track{id, metadata, added_at, last_played_at, play_count, favorite, rating}`、`TrackSummary`、`TrackFilter::{All, Keyword, Artist, Album, FavoriteOnly, PlayedOnly}`、`TrackSort::{TitleAsc, ArtistAsc, AlbumAsc, AddedDesc, DurationAsc, DurationDesc, LastPlayedDesc}`、`ArtistEntry`、`AlbumEntry`、`LibraryStats`、`TrackQuery`（`MAX_LIMIT=10_000`，默认 limit 500，`.page()` 夹紧）。`UNKNOWN_ARTIST="未知艺人"`、`UNKNOWN_ALBUM="未知专辑"`。
- 音质（`domain/audio_format.rs`，3 测试）：`AudioFormat::DEFAULT_SUPPORTED`（9 项）；`QualityTier::{HiRes, Lossless, High, Standard}`（label `HR/SQ/HQ/STD`，`to_code` 1–4，`from_properties` 按格式无损 + 位深 + 采样率 + 码率）。

### 5.5 UI 性能与交互

- 列表：`track_list.rs` 用 `uniform_list("library-track-list", …)` 虚拟化 + `gpui_kit::component::scroll::Scrollbar`（`UniformListScrollHandle`）；列宽常量 `COL_INDEX_W=34, COL_ALBUM_W=190, COL_DURATION_W=70, COL_ACTIONS_W=44, COL_GAP=12`；`ROW_PADDING_X=12, ROW_PADDING_RIGHT=28, ROW_COVER=34, HEADER_HEIGHT=30, ROW_RADIUS=6, COL_GAP=12, PAGE_PAD_X=32`；行高取 `tokens.row_height`（默认 46，`SkinPreset` 可改 38/46）；封面尺寸 `row_cover_size(row_height)=min(34, row_height*0.74)`；表头 `#/标题/专辑/时长/空操作列`。
- 分页（`ui/state.rs`，21 测试）：`TRACKS_PAGE_SIZE=10_000`（本地曲库一次取完，列表高度从首帧固定；超过 1 万才分页兜底，滚动不自动追加）；`load_next_page` 双重闸门：`library_generation` + `page_request_is_current(filter_key, sort)`；搜索短页（`page_len < TRACKS_PAGE_SIZE`）直接定尾。关联常量：`PLAY_HISTORY_LIMIT=500`、`MAX_LOADED_TRACKS=600`、`LOADED_WINDOW=200`、`MAX_PLAY_QUEUE=1000`、`SHUFFLE_COOLDOWN=20`、`SHUFFLE_RECENT_LIMIT=64`、`NAV_HISTORY_LIMIT=64`、`MENU_WIDTH=176`、`MENU_HEIGHT=72`、`MENU_MARGIN=8`、`SORT_MENU_WIDTH=132`、`SORT_MENU_ITEM_HEIGHT=32`。
- 搜索防抖：`search_box.rs` `SEARCH_DEBOUNCE=150ms`，generation 校验丢弃过期结果；`schedule_search` 到点才 `ui_state.apply_search(query)`。
- 悬停与图标：`common.rs` `HoverState::{Idle, Entering, Leaving}` + `HoverTracker{current, previous}`（`state_for`/`update`）；`IconButtonSpec::new/new_data` + `.enabled/.active/.shortcut/.hit_size(默认30)/.icon_size(默认16)`；`icon_button` 100ms 悬停渐变；旧 `hover_state_for` 已删除。
- 文本格式化（`ui/format.rs`，36 行，12-18 新增）：`format_count(u64)` 千分位（1284→`1,284`）；`format_time(Duration)` 为 `m:ss`、不足 1 小时写总分钟（`75:00`），不补前导零；`format_span(Duration)` 为「N 小时 M 分 / M 分 / N 秒」。
- 命令面板（`command_palette.rs`，3 测试）：`PANEL_WIDTH=560`、`PANEL_MAX_HEIGHT=420`、`ROW_HEIGHT=36`、`COMMANDS: [CommandSpec; 16]`；`PaletteCommand` 16 项（GoLibrary/GoAlbums/GoArtists/GoRecent/GoStatistics/GoSettings/PlayAll/ShufflePlay/CyclePlayMode/TogglePlayback/PreviousTrack/NextTrack/ThemeLight/ThemeDark/ToggleQueue/ToggleImmersive）。
- 列表装饰（`list_chrome.rs`，2 测试）：`LETTER_HEIGHT=17`、`BAR_WIDTH=18`、`HOVER_ZONE_WIDTH=26`、`HOVER_ZONE_RIGHT=10`、`BUBBLE_SIZE=56`、`BUTTON_SIZE=40`、`BACK_TO_TOP_THRESHOLD=240`、字母索引 28 项；`search_groups.rs` `MAX_MATCHES=4`。
- 网格（`album_grid.rs`）：`COLUMNS=5`、`GAP=24`、`CARD_PADDING=8`、`CARD_RADIUS=14`、`COVER_HEIGHT=170`、`PAGE_PAD=32`、`RECENT_WINDOW_MS=30 天`。
- 详情头（`detail_header.rs`）：`COVER_SIZE=132`、`BTN_LG_HEIGHT=42`。
- 设置页（`settings_view.rs`）：`SettingsTab::{Library 曲库, Appearance 个性化, CloseToTray 启动与关闭, Hotkeys 快捷键, About 关于}`；歌词颜色预设 6 项（跟随主题/白/蓝/绿/粉/橙）；开关 `TRACK_W=36, TRACK_H=20, KNOB=16`；`BehaviorSettings{auto_scan, launch_on_startup, minimize_to_tray}`。
- 统计页（`statistics_view.rs`，2 测试）、队列面板（`queue_panel.rs`，109 行）、搜索分组（`search_groups.rs`）为既有组件；细节规格以源码为准。

### 5.5.1 播放条（`components/player_bar.rs`，1191 行）

- 高度 `PLAYER_BAR_HEIGHT = 87.0`（暖色设计稿 `.player { height: 87px }`）；根容器 `id="player-bar"`、`.relative().h(87).w_full().bg(palette.top).border_t(1).border_color(palette.line_soft)`；内层 `px(25.0)`、`gap(24.0)`。
- 结构：左侧 `now_playing_entry`（id `"enter-immersive"`，点击进沉浸；封面 + 标题 13×scale + 歌手 11×scale + 音质徽章）→ `flex_1` → 队列按钮（命中 30/图标 16）→ 沉浸按钮 → 音量组 → 播放控制；进度层绝对定位 `top_0 left_0 right_0`。左右控制组各宽 76，播放键 38 圆形；音量滑块 96×20、轨 2→3px、滑块 10/14px、气泡「音量 N%」。
- 行为（`ui/playback.rs`，8 测试）：`request_track_play`/`request_track_play_from`/`start_track_play_from` 先 `begin_play_intent` 并校验当前意图；`get_track_path(id)` 后台查询，失败 → `on_playback_failed`/标记失败并**退出 Loading**、提示可重试（旧路径的延迟失败不得清除更新的 Loading 或重试信息）；成功后 `Play` 命令以 `send_timeout(..., 50ms)` 发送，续播再发 `Seek`；actor 通道满/卡住时释放 pending seek 并恢复 UI；`set_volume(wiring, value, app) -> bool`（clamp 0..1，返回是否入队，成功才显示 OSD）；`apply_transport` 仅在窗口聚焦时弹 OSD；Loading 中切换播放不重复入队、不替换 pending 播放请求。
- 播放次数 gate（`ui/state.rs`）：`record_playback_if_needed(session, status)` 仅当 `status==Playing`、`is_current_playback_session`、`is_active_playback_request` 且 `play_counted_session != Some(session)` 时，先把 `play_counted_session` 置为 `Some(session)` 再 `library_service.mark_played(id)`（只入 `PlayBuffer`，5s 后落库）；`on_track_changed` 清 `play_counted_session`。暂停/恢复/Seek/重复进度不计；旧会话进度无法计数；新会话可再次计数。

### 5.7 歌词解析（D1 基础设施，`infrastructure/lyrics.rs`，519 行，12 测试）

- `load_lyrics(audio_path) -> Result<Option<Lyrics>, LyricsError>`：优先同名 `.lrc`，否则读内嵌标签（lofty `ItemKey::Lyrics`，含多 tag 查找）；无歌词返回 `Ok(None)`（正常态），真正 IO 失败才 `Err`。
- `parse_lrc(text)`：支持时间戳 `[mm:ss.xx]`、多时间戳（`MAX_TIMESTAMPS_PER_LINE=16`）、翻译行（同时间戳第二行）；末行无结束时间时用 `TAIL_DURATION=5s`。
- 领域结构（`domain/lyrics.rs`）：`LyricWord`、`LyricLine{start, end, words, translated_content}`、`text()`；`Lyrics::new/is_empty/index_at/word_index_at`。

### 5.7.1 逐字歌词与 LyricsView（`components/lyrics_view.rs`，295 行）

- 模式：`LyricsMode::{Line, Word}`（`Config.lyrics_mode` 持久化）；显示模式 `LyricsDisplayMode::{Original, Bilingual, Translation}`（`Config.lyrics_display_mode`，`next()` 循环）。
- 高亮色：`Config.lyric_active_color` / `lyric_inactive_color`（`Option<String>`，`#RRGGBB` 或 `RRGGBB`）；`None` 跟随主题；`context::resolve_lyric_color` 解析失败回退（active→accent，inactive→`palette.text_3`）。`ThemeTokens` 携带 `lyrics_mode/lyrics_display_mode/lyric_active/lyric_inactive`。
- LyricsView：`LINE_HEIGHT_SINGLE=40`、`LINE_HEIGHT_BILINGUAL=56`、`MANUAL_SCROLL_PAUSE=2s`；`new(tokens, on_seek)`、`watch_config`、`update_tokens`、`begin_loading`、`set_lyrics`、`set_position`；用行顶前缀和计算目标位置，手动滚动后暂停跟随 2s；点击行 seek。
- 沉浸页（`immersive_view.rs`）：`IMMERSIVE_COVER_SIZE=360`、`IMMERSIVE_INFO_WIDTH=520`、`BAR_HEIGHT=72`；`new`/`watch_config`/`update_tokens`，滑入 600ms。

### 5.6 窗口外壳与图标（12-19 A-1 后）

- 没有独立的 `title_bar.rs`（已删除）；顶栏在 `components/top_bar.rs`（314 行）自绘，单行 **68px**。
- `main.rs` 仍保留 `WindowOptions`：`titlebar: Some(TitlebarOptions { title: None, appears_transparent: true, traffic_light_position: None })`、`app_owns_titlebar_drag: true`、窗口居中 1200×800。
- `top_bar.rs`：`TOP_BAR_HEIGHT=68.0`、`WINDOW_BUTTON_WIDTH=46.0`、`WINDOW_BUTTON_ICON_SIZE=14.0`、`PAGE_LABEL_WIDTH=88.0`；根 `.h(68).px(32).gap(18).bg(palette.top).border_b(1 line_soft)`。左段：返回（32/17）→ 页面名（88 宽，`font_h3` BOLD）→ 1px 竖线 → 品牌 mark（20×20、圆角 6、accent 底）。中段：`flex_1().min_w(0).h_full().window_control_area(WindowControlArea::Drag)`，内放 `search_box`（外层 `max_w(403)`，`on_mouse_down` 阻止拖拽）。右段：主题切换、设置（32/17）→ 8px 间隔 → 最小化/最大化还原（内联 `MAXIMIZE`/`RESTORE_ICON`）/关闭三个 `window_button`（宽 46 全高，`WindowControlArea::{Min,Max,Close}` 由系统处理点击；关闭 hover `palette.danger.opacity(0.16)`）。
- `top_bar` 行为（`app.rs`）：`on_back` 先取消热键捕获 → `ui.go_back` → 成功清空搜索框并把焦点还给 Root；齿轮为设置页开关；主题切换写 `config.theme` + `config.save()` + `apply_theme(app, next)`。
- `window_style.rs`（292 行）：处理 `WM_NCCALCSIZE`、`WM_NCHITTEST`（`RESIZE_BAND_DIP=5`，HTLEFT…HTBOTTOMRIGHT 10..17）实现无边框补丁与边缘缩放；`sync`/`sync_all` 用 defer 调度；`apply_appearance` 设 `DWMWA_USE_IMMERSIVE_DARK_MODE`、`DWMWA_BORDER_COLOR`（`DWMWA_COLOR_NONE=0xFFFF_FFFE`）、`DWMWA_WINDOW_CORNER_PREFERENCE=DWMWCP_DEFAULT`；`restore_shadow` 设 `DWMWA_NCRENDERING_POLICY=ENABLED` + `DwmExtendFrameIntoClientArea(1,1,1,1)` 保留 1px 边框与系统阴影。非 Windows 为空实现。
- 托盘（`system/tray.rs`，81 行）：显示/隐藏主窗口、播放/暂停、上一首、下一首、退出；tooltip `"Sonvel"`；左键不直接弹菜单。开机自启（`autostart.rs`，91 行，2 测试）：仅写 `HKCU\...\Run`，`VALUE_NAME="sonvel"`，`apply(enabled)`、`is_enabled()`。热键（`hotkey.rs`，351 行）：`HotkeyRuntime::spawn/update_sender`，`MsgWaitForMultipleObjectsEx(0, null, 50, QS_ALLINPUT, 0)` 消息循环。
- 图标（`icons.rs`，118 行）：内联 Lucide SVG 常量（约 30 个，含 `SKIP_FORWARD/SKIP_BACK/REPEAT/REPEAT_ONE/SHUFFLE/VOLUME_LOW/VOLUME_HIGH/VOLUME_X/LYRICS_LINE/LYRICS_WORD/QUEUE/TRANSLATE/PANEL_BOTTOM/CHEVRON_DOWN/ARROW_RIGHT/CHECK/MAXIMIZE/CROSSHAIR/ARROW_UP/SEARCH/LOGO/MUSIC/USER/DISC/CLOCK/CHART/SETTINGS/SUN/MOON/WAVE/GRID/LIST/SORT/FOLDER`）；12-19 移除未使用的 `PLUS`。无外部图标资源库依赖。

---

## 6. 代码规范

### 6.0 工程原则（D-10）

- 分层单向、端口抽象（`domain/ports.rs`）优先；重复功能先查 `docs/AGENT_REUSE_MAP.md`（12-19 19:12 更新）。
- **AGENT_REUSE_MAP 硬规则**：先查表再写；同一职责唯一入口；改共享底层不复制；只用主题 token；业务状态归 `UiState`（播放状态/队列/导航/搜索）；播放命令由 `ui/playback.rs` 发；组件不直接写 SQLite/PlayerActor；发现重复先记「待合并」；禁止跨层直连（UI 不读 `AppEvent` 以外事件、后台不持 Entity/Window）；默认不跑全量测试、不生成根目录日志/截图/备份。
- 新组件/重绘前先查 `AGENT_REUSE_MAP.md` 快速选路表；共享组件改动必须检查全部调用方。

### 6.1 语言与工具

- `rust-toolchain.toml`: channel `1.99.1`，components rustfmt/clippy；`Cargo.toml` `edition = "2024"`、`rust-version = "1.89"`（MSRV，与工具链验证版本不同）。
- `rustfmt.toml`：`edition 2024`、`max_width 100`、`tab_spaces 4`、`newline_style Unix`、`use_field_init_shorthand true`。
- `[lints.clippy]`：`unwrap_used`、`expect_used`、`panic`、`print_stdout` 均为 `deny`（测试模块用 `#![allow(...)]` 局部豁免）。
- 构建 profile：`release` `lto="thin"`、`codegen-units=1`、`strip=true`；`dev` `opt-level=1`；`dev.package."*"` `opt-level=2`；`libsqlite3-sys` debug=0；`gpui-pre-windows` `debug-assertions=false`（关闭 DXGI 调试探测）。
- 错误统一 `thiserror`（无 `anyhow` 依赖）；日志用 `tracing`（`tracing-appender` 每日轮转，保留 7 个文件）。

### 6.2 红线（违反即回退）

1. 不在 UI 线程做全表扫描、标签解析、图片解码；不引入阻塞音频/数据库 IO。
2. 组件不直接取 `cx.theme()` 裸色或写死颜色（A-1 已全量迁移 `Palette::for_mode`）；新颜色必须先入 `Palette` 与 `ThemeTokens`。
3. 播放/队列/Scan/DB 业务语义在 UI 换皮中不得改动（`UI_REDESIGN_TODO.md` 硬约束）。
4. 幻灯/重叠浮层不得越出窗口边界；floating 菜单用「窗口坐标 + 打开时夹取」。
5. 不新建第二份规范文档；不建临时工程/副本；不擅自提权。
6. 不用 `window.blur` 释放焦点，焦点归还 Root 的 `FocusHandle`。
7. 关键事件通道不可有界，进度事件通道必须有界且可丢（见 §5.2）。

---

## 7. 设计系统（暖色 A-1，进行中）

> **状态说明**：12-19 A-1 源码已按暖色方向落盘，12-23 A-2 列表样式（行高 58、圆角 9、行分隔、衬线页头）已接入并同步勾选 `UI_REDESIGN_TODO.md` 中已落盘的源码项；**真实窗口截图验收仍未做**。本文记录的是「已落盘源码」的最终读数，不是验收结论。A-1 之前为冷黑 + 朱橙（旧调色板仅作「A-1 前」历史注释，不再是当前实现）。

### 7.1 Token 驱动

- `context.rs` `Palette`（22 字段、`Copy`）：`bg, bg_sunken, top, surface, surface_2, surface_3, surface_hover, field, border, line_soft, border_strong, text, text_2, text_3, text_4, accent, accent_fg, accent_soft, accent_line, danger, danger_fg, tone_ink`；由 `Palette::for_mode(is_dark)` 返回（`hex(u32)` 为 `0xRRGGBBAA` 8 位 RGBA；`danger_fg` 用于危险实心按钮文字，`tone_ink` 用于歌单浅色主题色块上的图标）。
- `ThemeTokens`（`context.rs`）：`font_scale, is_dark, row_height, list_row_height, control_style, palette, font_mono, font_serif, lyrics_mode, lyrics_display_mode, lyric_active, lyric_inactive` + 兼容旧字段（`sidebar, sidebar_border, border, muted_foreground, status_bar, status_bar_border, accent, accent_foreground, primary, danger, foreground, list, hover, surface, background, input_background`），`UiContext::tokens(cx)` 从 `Palette` 映射（如 `sidebar=bg_sunken, accent=accent, muted_foreground=text_2, input_background=field`）。旧组件仍用旧字段，**不要删**，新代码直接用 `palette.*`。

### 7.2 编译与依赖锁

- 全部依赖精确 `=`；核心：`gpui-kit 0.11.0`、`rodio 0.21.1`（default-features=false + symphonia 系列 feature）、`rusqlite 0.43.0`（bundled）、`lofty 0.25.5`、`pinyin 0.10.0`、`global-hotkey 0.11.0`、`tray-icon 0.24.2`（default-features=false）、`winreg 0.56.0`、`windows-sys 0.61.2`、`raw-window-handle 0.6`、`image 0.25.9`、`rayon 1.11.0`、`walkdir 2.5.1`、`thiserror 2.0.21`、`toml 0.8.23`、`serde 1.0.229`、`tracing` 系列、`rand 0.9.5`、`crossbeam-channel 0.5.17`、`directories 6.0.0`、`encoding_rs 0.8`、`tracing-appender 0.2.3`。dev：`gpui-kit 0.11.0`（test-support）。完整清单以 `Cargo.toml` 为准。
- 不在本期引入 tokio/WebView/UI 框架级大依赖；新增依赖须说明许可证、体积与性能（§9）。

### 7.3 流畅度红线

- 每帧处理事件上限 64、事件轮询 100ms；列表用 `uniform_list` 虚拟化；搜索防抖 150ms；缩略图解码前缩放（64/256px）+ LRU 500 + 并发 8；进度条/缩略图/歌词播放使用最小化实体，不触发整棵 UI 树重绘。

### 7.4 规范来源与解读规则

- 当前 UI 参考源：`AppUI/sonvel-warm.html`（暖色原型，508,617 B；12-18 22:00 落盘）。旧 `C:\Users\Han\Desktop\KaiFa\sonvel-ui` 套件已不存在；旧 `7.5` 冷黑/朱橙令牌表仅作历史对照。
- 原型中的外框仅用于展示，不进入应用；GPUI 实现不嵌 WebView；阴影/模糊/字体允许等价简化。原型中的「歌单/下载」等无真实数据源入口不做成空壳（`SidebarItem::ALL` 只含 5 项：音乐库、专辑、艺术家、最近添加、统计；设置置底）。
- 数值冲突时以「已落盘源码常量 + 本文件最新读数」为准；发现原型与实现不一致，记入 `UI_REDESIGN_TODO.md` 的「发现的问题」表并在本文件 §15 同步。

### 7.5 设计令牌表（当前：暖色 `Palette::for_mode`）

| Token | Dark | Light |
|---|---|---|
| bg | `#171915` | `#F7F5ED` |
| bg_sunken | `#1C1F1A` | `#EEEDE2` |
| top | `#171915` | `#F7F5ED` |
| surface | `#20241D` | `#FFFEF7` |
| surface_2 | `#272C24` | `#F1EFE3` |
| surface_3 | `#24281F` | `#E8E5D6` |
| surface_hover | `#272C23` | `#EEEDE0` |
| field | `#20241D` | `#F0EFE3` |
| border | `#2E332B` | `#D9D7C7` |
| line_soft | `#252A22` | `#E7E4D7` |
| border_strong | `#373E2E` | `#C9C7B5` |
| text | `#EEEFE3` | `#20251C` |
| text_2 | `#989F91` | `#687060` |
| text_3 | `#778071` | `#878E7D` |
| text_4 | `#8E9783` | `#707865` |
| accent | `#D9F273`（亮黄绿） | `#3F5822`（橄榄绿） |
| accent_fg | `#202B0D` | `#FFFDF0` |
| accent_soft | `#D9F273` @ 0x1B (≈11%) | `#E8EFD1` |
| accent_line | `#D9F273` @ 0x47 (≈28%) | `#B5C889` |
| danger | `#E06C5C` | `#B84432` |
| danger_fg | `#FFFDF0` | `#FFFDF0` |
| tone_ink | `#202B0D` | `#202B0D` |

> A-1 前（冷黑 + 朱橙，已不再使用，仅历史）：暗 `bg #0B0B0D`, `surface #141416`, `border #26262A`, `text #F5F5F7`, `accent #FF6A45`；亮 `bg #FFFFFF`, `accent #E14A1B`。

### 7.6 字阶与字体

- `theme::type_scale`：`DISPLAY 28 / H1 22 / H2 17 / H3 15 / BODY 14 / SMALL 13 / CAPTION 12 / MICRO 11 / BADGE 8.5 / PAGE_TITLE 34 / PAGE_SERIF 45`（像素；`type_size(base, font_scale)` 乘系数）。
- `ThemeTokens`：`font_display()/H1/H2/H3/body/small/caption/micro()/font_badge()`（8.5，音质徽章与菜单分组标题）；`font_page_title()`（34，中文主标题/详情标题）、`font_page_serif()`（45，页头英文衬线副标题）；`font_mono` 经 `theme::mono_font_family()`，`font_serif` 经 `theme::serif_font_family()`（探测不到为 `None`，组件回退默认字体）。
- 字体：`PREFERRED_SANS_FONTS = ["Noto Sans SC", "Microsoft YaHei UI", "Microsoft YaHei"]`；`PREFERRED_MONO_FONTS = ["JetBrains Mono", "Cascadia Mono", "Consolas"]`；`PREFERRED_SERIF_FONTS = ["Georgia", "Times New Roman"]`；不打包字体；`AppTheme` / `Config` 不再保留未使用的 `font_ui/font_mono` 字段（12-23 清理）。
- 主题内字体预设（`theme.rs`）：`ThemeChoice::{Dark, Light}`；`ControlStyle::{Rounded(默认), Square, Minimal}`（`control_radius` 6/0/2）；`SkinPreset::{Default(row_height 46 / list_row_height 58, scale 1.0), Compact(38/46, 0.9), HighContrast(46/58, 1.0)}`。

### 7.7 间距、圆角、图标

- 外壳：顶栏 68（左右内边距 32、段间距 18）、侧栏 216（上下 24/17、左右 14、项高 40、项圆角 9、导航项间距 2）、播放条 87（px 25、gap 24）、主内容最大宽 1240 居中。
- 搜索框：高 36、圆角 10、内边距 11、间距 9、边框 1；键帽高 20、圆角 5。空状态圆环 64、图标 24。
- 曲目表：行高 `tokens.list_row_height`（默认 58，Compact 46；队列等紧凑列表仍用 `tokens.row_height` 46/38）、封面 34、表头 30、六列 `序号 34 / 标题自适应 / 专辑 190 / 时长 58 / 音质 46 / 更多 28`、列距 13、行圆角 9、行底 1px `line_soft` 分隔（悬浮/当前行隐藏）、页面左右留白 32、行内左右 12/28；页头主标题 `font_page_title()` 34 + 英文衬线斜体 `font_page_serif()` 45。
- 音质徽章（`thumbnail.rs::quality_badge`）：高 19、圆角 4、左右内边距 5、`font_badge()` 8.5 等宽字；Hi-Res（`HR`）用 `accent` 文字 + `accent_line` 描边 + `accent_soft` 底，其余 `SQ/HQ/STD` 用 `border` 描边 + `text_2` 文字。
- 更多操作按钮（`thumbnail.rs::TrackRowView`）：28×30、圆角 7、图标 `icons::MORE` 14px、常态透明度 0.55（悬停行/按钮提亮到 1，悬停底色 `surface_2`）；点击与右键共用 `UiState::open_track_menu` → `app.rs::render_track_menu`（宽 210、内边距 5、圆角 11、标题「播放」+ 立即播放 / 下一首播放 / 分隔线 / 查看歌手 / 查看专辑）。
- 圆角：卡片 14（专辑网格）、菜单 10、搜索 10、按钮/徽章 3–6、控制条 9。
- 图标：`icons.rs` 内联 Lucide SVG（24 viewBox、`stroke-width 1.7`、`stroke="currentColor"`）；播放条按钮图标 16、顶栏 17、窗口控制 14；不依赖外部图标库。

### 7.8 组件规格（当前源码常量）

| 组件 | 关键规格 |
|---|---|
| 顶栏 `top_bar.rs` | 高 68；返回 32/17；页面名宽 88（H3 加粗）；品牌 20×20；搜索 max 403；窗口按钮宽 46、图标 14 |
| 侧栏 `sidebar.rs` | 宽 216；分组标题「资料库 / 你的曲库」（10px subtle）；`SidebarItem::ALL` 5 项 + 设置置底；选中溢出底色 accent_soft + 2px 左侧强调条（按源码实现）；徽章只显示真实计数，歌手/专辑聚合未回不编造数字；设置模式 `settings_sidebar`（分组「偏好设置/Settings」+ 底部返回） |
| 搜索框 `search_box.rs` | 高 36、圆角 10；默认 `field` 底 + `border` 描边；悬停 `surface` + `border_strong`；聚焦 `surface` 底 + `accent_line` 描边；右侧 `Ctrl K` 键帽（20 高/圆角 5，点击唤起命令面板）；`aria_label="搜索"`；防抖 150ms |
| 空状态 `empty_state.rs` | 圆环 64（`surface` 底 + `line_soft` 描边 + accent 图标 24）；标题 `font_h1` BOLD；说明 `font_small` `text_2` max 380；三种文案：加载中 / 空库（引导去设置扫描）/ 搜索无结果 |
| 播放条 `player_bar.rs` | 高 87、`palette.top` 底 + 顶边 `line_soft`；左右 px 25、gap 24；详见 §5.5.1 |
| 曲目列表 `track_list.rs` | 虚拟列表 `uniform_list` + 自绘滚动条；行高/列宽见 §7.7；可选页头 `page_heading`（中文主标题 34 + 英文衬线斜体 45，仅音乐库/最近添加顶层显示）；表头六列 `# / 曲目 / 歌手 / 专辑 / 时长 / 音质 / 更多`（`font_micro`、`text_3`、等宽、底部 `palette.border`）；行内音质徽章 + 更多按钮（`thumbnail.rs::TrackRowView`），更多/右键菜单在 `app.rs::render_track_menu`（`icon::MORE/PLAY`） |
| 专辑网格 `album_grid.rs` | 5 列、gap 24、卡片内边距 8、圆角 14、封面高 170、页边距 32 |
| 详情头 `detail_header.rs` | 封面 132；大按钮高 42；`PLAY_FILLED` 图标 |
| 歌词 `lyrics_view.rs` | 行高 40（单语）/56（双语）；手动滚动暂停跟随 2s |
| 沉浸页 `immersive_view.rs` | 封面 360、信息宽 520、底部栏高 72；滑入 600ms |
| 命令面板 `command_palette.rs` | 宽 560、最大高 420、行高 36；16 条命令（见 §5.5） |
| 设置页 `settings_view.rs` | 开关 36×20、滑块 16；歌词颜色预设 6 项；五个 `SettingsTab` |
| 队列面板 `queue_panel.rs` | 右侧抽屉 320 宽（`app.rs`）、头部 44 高、200ms 淡入 `cubic_bezier(0.22,1.0,0.36,1.0)`；遮罩 `black` 0.3 |
| 歌单分组（`sidebar.rs`） | 主分组下方分隔线 + 「歌单 / Playlists」；条目高 30、色点 10×10 圆角 3（`tone.opacity(0.82)`）、名称 `font_micro`、计数 `font_badge` 等宽、更多按钮 22×23（常态 opacity 0.55）；底部「新建歌单」高 29（`ic-plus` 12）；歌单区域 `flex_1` 可滚动，设置置底 |
| 歌单页（`playlist_view.rs`） | 封面块 166（外框 4px 圆角 15 + 主题色块圆角 12 + `ic-music` 55）；标题 `font_display` 28 粗体 + 衬线斜体 `font_h1` 22（"For this moment"）；按钮高 32：主按钮（accent 底/`accent_fg` 文字）、幽灵按钮（`border_strong` 描边）、文字按钮、删除（`danger` 文字）；信息行左「N 首曲目 · 约 M 分钟」右「筛选歌单」输入框（140×26）与清除按钮；空歌单 / 筛选无结果分别走统一 `empty_state` |
| 歌单菜单与对话框（`app.rs`） | 曲目菜单（宽 210、圆角 11、内边距 5、项高 32、图标 14、`font_micro`、非危险项带右侧 `›`）：标题「播放」+ 立即播放 / 下一首播放 / 添加到歌单…（子菜单宽 170，项高 30）/ 分隔线 / 查看歌手 / 查看专辑 / 歌单来源「从此歌单移除」（danger）；歌单菜单：播放歌单 / 随机播放 / 分隔线 / 重命名… / 添加到播放队列 / 分隔线 / 删除歌单…（danger）；对话框宽 436、内边距 25、圆角 17、图标块 35，删除需勾选确认（标题/说明/错误文案与原型一致） |
| 统计页 `statistics_view.rs` | 既有实现（169 行，2 测试）；数值格式走 `format.rs` |

### 7.9 动效

- 曲线：`theme::cubic_bezier(0.22, 1.0, 0.36, 1.0)`（2 测试：`bezier_hits_both_endpoints`、`bezier_is_monotonic_and_front_loaded`）；`lerp_color`。
- 实测：图标悬停 100ms（`common.rs`）；toast 150ms 淡入淡出（`TOAST_DURATION=4s` 显示时长，`app.rs`）；命令面板/队列抽屉 200ms（同曲线）；沉浸页滑入 600ms（同曲线）；OSD 1200ms（`state.rs`）。
- 不做 500ms 级慢过渡、`backdrop-blur`、mica/acrylic 五档、多层长阴影、`animate-pulse` 等（竞品评估不采纳项）。

### 7.10 设计稿 ↔ 本项目对照与偏差

- 顶栏：原型单行 68px → 已按 `top_bar.rs` 实现（旧文「两行 34+52」「折叠左右栏」已废止；模块注释已修正为无折叠按钮）。
- 播放条：原型 `.player` 87px → 已实现 87px（旧文 92px 已过时；`players_bar.rs` 系旧称，实为 `player_bar.rs`）。
- 侧栏：原型 `.side` 216px → 已实现 216px（旧文 236px 已过时）。
- 主内容：`MAIN_CONTENT_MAX_WIDTH=1240` 居中限宽 → 已实现（`app.rs::render_body`）。
- 列表与页头：原型 `.trow` 58px / 圆角 9px / 行底 `line-soft` 分隔与 `.home-title` 34 + `.serif` 45 → 12-23 已接入（`list_row_height=58`、`ROW_RADIUS=9`、`page_heading`）；`detail_header` 原型艺术家 36 / 专辑 34 统一使用 `font_page_title()` 34px；`context.rs` 无引用的 `title_bar/title_bar_border/list_background/sidebar_foreground` 已删除。
- 已知偏差/未实现（截至 12-23）：列表尚未包含原型/清单中的「音质」「更多操作」列与顶层操作区按钮；顶栏搜索框用剩余空间居中（左右段宽度不等，存在几像素偏移）；原型中的主题切换过渡、skeleton、部分图标细节未系统化；歌单/下载入口不做；原型外框不进入应用；A-1/A-2 尚未真窗口截图验收。

---

## 8. 数据模型与格式策略

- SQLite `library.db`：曲目元数据（标题/艺人/专辑/时长/位深/采样率/码率/格式/路径/文件大小/mtime/添加时间/最近播放/播放次数/收藏/评分/拼音列/last_position_ms 等）与 FTS5 索引；不存封面 BLOB（按路径读取缩放）。
- 歌单存储（迁移 v6，对齐原型 `songPlaylists`）：`playlists(id, name, tone, created_at)` + `UNIQUE INDEX idx_playlists_name_nocase(name COLLATE NOCASE)`；`playlist_tracks(playlist_id, track_id, position)`，主键 `(playlist_id, track_id)`、`ON DELETE CASCADE` 外键到 `playlists` 与 `tracks`。删除歌单只删关系不动曲目；曲目被扫描清理时关系自动消失。`PlaylistService` 负责名称规范化（trim + 折叠空格 + ≤32 字符）、忽略大小写同名检查、5 色主题色轮换（`#a8cbd7/#afc490/#dfb391/#c2aecd/#d9c986`，按现有数量取模）与幂等添加。
- 查询只返回 `TrackSummary`（列表用精简模型）；封面/详情走 `get_track_details`/`get_track_summary`。
- 播放位置持久化：`last_position_ms`（v4 起）；续播逻辑（`resume_candidate` / `save_position`）。
- 格式分层：Tier 1 默认支持 MP3/FLAC/M4A/OGG/WAV 等 9 项（`AudioFormat::DEFAULT_SUPPORTED`）；`QualityTier` 按无损格式 + 位深 + 采样率 + 码率计算；Tier 2 可选 feature 不在当前默认；WASAPI 独占不实现（`AudioOutputPort` 预留）。
- 拼音搜索文本：`tag_reader::pinyin_search_text` 生成全拼 + 连写 + 首字母，写入 v3 三列；旧数据为空串时需重新扫描回填。

---

## 9. 依赖引入准则

1. 许可证兼容（项目预期 MIT，待核实）；禁止 GPL/AGPL 传染性依赖（竞品 LyciaMusic 为 AGPL-3.0，仅参考设计，不复制代码）。
2. 精确 `=` 锁版本；新增前核对维护活跃度、体积、性能与许可证。
3. 禁止引入 tokio/WebView/完整 UI 框架；异步继续用 GPUI executor + 标准线程 + crossbeam。
4. 优先 gpui-kit 已有能力，避免重复造轮子；不得不直接调 Win32 时限定 `#[cfg(windows)]` 且只开最小 feature（`windows-sys` 的 Win32_Foundation/Graphics_Dwm/Graphics_Gdi/UI_Controls/UI_HiDpi/UI_WindowsAndMessaging；`tray-icon`/`global-hotkey` 已封装）。
5. 破坏性子系统升级（gpui-kit/rodio）须先读源码变更再升；不擅自升级。
6. 新增依赖只在任务确认后添加，并在回执中说明理由与替代方案评估。
7. 不引入需提权/改 ACL 的机制；开机自启只写 HKCU。
8. 公开仓库前再次核对全部依赖许可证与 `Cargo.lock`。

---

## 10. 阶段定义与验收

### 10.1 各阶段交付物与测试覆盖（当前实测）

| 阶段 | 交付物 | 测试覆盖（`#[test]` 计数，共 133） |
|---|---|---|
| P0 骨架 | 库/可执行、配置、日志、窗口外壳 | `base/config` 5；`ui/theme` 2；`ui/app` 6（部分） |
| P1 曲库 | 扫描、标签、增量、DB/迁移、搜索、音质、歌单 | `application/library` 3；`application/playlist` 2；`domain/playlist` 2；`db/playlist_repo` 1；`scanner` 10；`lyrics`(infra) 12；`migrations` 3；`track_repo` 15；`audio_format` 3；`autostart` 2；`tests/incremental_scan` 3；`tests/library_scan` 3 |
| P2 播放 | 播放 actor、播放条、进度、音量、OSD、次数写入 | `player/playback_tests` 12；`player/rodio_output` 2；`player/mod` 1（ignore）；`ui/playback` 8；`ui/state` 22 |
| P3 设置/歌词/队列 | 设置页、歌词、队列、统计、搜索 | 组件测试：`command_palette` 3、`player_bar` 5、`progress_bar` 1、`sidebar` 1、`statistics_view` 2、`list_chrome` 2、`track_list` 2 |
| P4 交互 | 导航栈、搜索防抖、命令面板、右键菜单、缩略图 | 含在 `ui/app` 6、`ui/state` 22 与组件测试中 |

### 10.2 UI 阶段 A 验收（进行中）

- A1 外壳与主题：暖色 token（保留浅色模式）、左导航、顶部搜索工具区、主内容留白与最大宽度、底部播放条、空库与 Loading 统一；无假入口；不引入原型页眉/目录/提示条。
- A2 音乐库列表：列表/网格等对齐暖色。
- A3 播放条：不改事件与 Session 规则；1280 宽度不重叠；封面空占位。
- A4 验收：真实窗口截图；1280×800 / 1440×900 / 1920×1080；行为一致；底部不裁切；保存截图对照。
- 当前状态：A-1 源码（12-19）、A-2 列表样式与歌单功能源码（12-23）已落盘，**A-1/A-2 真实窗口验收、A-3/A-4 尚未完成**；`docs/UI_REDESIGN_TODO.md` 已同步已落盘项，验收时继续更新。

### 10.3 D1 歌词边界（已完成）

- 范围：同名 `.lrc` 优先 + 内嵌 `ItemKey::Lyrics`；行级/逐字模式（`LyricsMode`）；原文/双语/译文（`LyricsDisplayMode`）；高亮色可配置，默认跟主题；不做在线歌词、不做歌词编辑/时间轴调整、不做桌面歌词悬浮窗（待后续单独决策）。
- 解析失败/无歌词不阻塞播放（`Ok(None)` 正常态）；IO 失败记录日志并回退「无歌词」。

---

## 11. 性能验收基线

> 当前没有 12-19 之后的新实测数据（**待核实/待复测**）；以下为 **2026-12-04 Release、323 首曲库** 的历史参考基线（旧文 §11 数值，仅作回归参照，不代表当前 warm 外壳或当前曲库）。

- 历史参考：启动约 19.3 MB、播放约 28.3 MB、满列表滚动峰值约 35.4 MB（稳定约 34.4 MB）、搜索约 45.9 MB；治理前曾出现 Release 840 MB / Debug 411 MB 级异常（首轮治理已关闭）。
- 已知内存结构：缩略图 LRU 上限 500 × 64px 解码前缩放（约 8 MB 级，不回落属设计行为）；大图 256px/512px 上限；`PlayBuffer`/队列上限（1000）/历史上限（500）/已加载窗口（600）等约束在案。
- 验收指标（沿用）：无持续内存增长；播放/滚动不卡顿；搜索响应在防抖 150ms + 查询耗时可接受范围内；后台扫描不抢占 UI 至明显掉帧。真实回归数值待有实测后补入本节。

---

## 12. 踩坑清单（不要重犯）

1. **权限问题不靠提权**：用户目录/项目目录 ACL 可能导致 os error 5；应用按用户级路径降级，AI 不得提权或改 ACL；回退成功时的拒绝访问日志是环境诊断信息。
2. **DXGI 调试层不是渲染必需**：缺 Graphics Tools 时 debug 探测可能报 `0x887A002D`；dev profile 已对 gpui Windows crate 关闭该探测（`gpui-pre-windows` debug-assertions=false）。
3. **FTS5 不用触发器**：索引写入统一在 Repository 层同步，为未来分词留口子；当前只写不读。
4. **避免无边界重构**：主题字段保持兼容映射；组件小步迁移；不因抽象完美扩大范围。
5. **发布仓库边界**：sonvel 用自己的仓库；`inventory-system` 是另一个项目，禁止覆盖推送。
6. **主题切换走全局 Theme**：组件只读 `ThemeTokens`/`Palette`，切换 Dark/Light 由 `theme::apply_theme` + 窗口同步；不要局部硬编码颜色。
7. **虚拟列表行必须显式定宽**：`uniform_list` 行需 `w_full`，列宽用明确像素/比例；避免 `flex_basis(0)` 在测量阶段塌缩为 0 宽。
8. **强调色明度方向不稳定**：`accent` 在明暗主题下明度方向相反，当前行前景不要直接用 accent 叠 accent；用 `palette` 对应 token 或低透明度底。
9. **不要用 `window.blur` 释放焦点**：会让整窗失焦、快捷键失效；显式把焦点还给 Root 的 `FocusHandle`。
10. **图片句柄必须解码前缩放**：直接缓存全分辨率 `RenderImage` 是内存失控主因；缩略图 64 / 大图 256 / 封面 512 上限 + LRU。
11. **事件通道不可无界（进度类）**：扫描/播放进度高频产生，必须有界且丢弃低价值事件；但结束/失败/关闭等 critical 事件不得丢（见 §5.2）。
12. **Windows 换行假差异**：`.gitattributes` 锁 LF（ps1/bat/cmd 除外）；避免 `core.autocrlf` 制造整文件差异。
13. **竞态：旧路径失败不得清除新 Loading**：路径查询有 generation/意图校验；延迟失败只允许作用于当前请求（`ui/playback.rs` 测试覆盖）。
14. **播放计数只能由当前活动会话的首次 Playing 触发**：暂停/恢复/Seek/重复进度不得重复计数；新会话需重新置位（`UiState::record_playback_if_needed`）。
15. **UI 换皮不要顺手改业务语义**：A-1 只改视觉/外壳与主内容限宽，播放/队列/扫描/DB 行为不动（`UI_REDESIGN_TODO.md`）。

---

## 13. 变更记录（压缩版，不堆叠历史）

- **2026-12-23**：A-2 列表样式接入（`list_row_height=58`、页头中文 34 + 英文衬线斜体 45、行圆角 9、行底 `line-soft` 分隔、六列布局与音质徽章 46 + 更多操作列 28 + 曲目菜单）；清理死字段（`AppTheme`/`Config` 字体与 `list_background`、`ThemeTokens` 4 个旧字段、`UiState::PanelKind/right_panel` 与两个遗留 toggle）；硬编码字号改走主题字阶；`encoding_rs`/`raw-window-handle` 补 `=` 精确锁定；删除根目录 `src_only_snapshot.txt`；更新 README、本文档、`UI_REDESIGN_TODO.md`、`AGENT_REUSE_MAP.md`。A-1/A-2 仍待真实窗口验收。
- **2026-12-19**：UI A-1 暖色外壳落盘：`context.rs`（暖色 Palette，`accent_soft/accent_line` 8 位 RGBA）、`sidebar.rs`（216px 暖色、设置置底、无假入口）、`top_bar.rs`（68px、内边距 32、搜索 max 403 居中）、`search_box.rs`（36px/圆角 10）、`empty_state.rs`（64 圆环/24 图标/H1）、`player_bar.rs`（87px、`palette.top`、`line_soft` 顶边、px25/gap24）、`app.rs`（主内容最大宽 1240）、`icons.rs`（移除未用 `PLUS`）。A-1 待真实窗口验收。
- **2026-12-18**：代码去重体检：新增 `ui/format.rs`；`HoverTracker` 统一图标悬停；播放编排放到 `ui/playback.rs`；`UI_REDESIGN_TODO.md` 建立（warm 分阶段方案）；`AGENT_REUSE_MAP.md` 更新。
- **2026-12-16/17**：播放引擎与事件总线修复：Session/Revision/Seek/Ended 竞态、结束只推进一次、发送超时、路径查询失败退出 Loading 与重试、无音频设备降级；`playback_tests.rs` 12 项与 `ui/state.rs`/`ui/playback.rs` 测试补齐。
- 更早（12-04～12-08）的体检与治理记录已并入 §0.3/§14，不再逐条堆叠。

---

## 14. 代码体检结论与优化路线图（更新到 12-23）

### 14.1 已闭环（有源码/测试佐证）

- 事件丢弃与乱序：critical 无界 + progress 有界 100 + 全局序号合并（`base/bus.rs`）。
- 播放阻塞/竞态：actor 命令超时 50ms、进度 200ms、失败自动恢复一次；Seek/Ended/Pause 竞态由 12 项 actor 测试与 8 项 UI 播放测试覆盖。
- 播放次数重复/漏计：`record_playback_if_needed` gate + `PlayBuffer` 5s 批量写入。
- 路径查询失败卡 Loading：退出 Loading、可重试、延迟失败不污染新请求（`ui/playback.rs` 测试）。
- 扫描并发与增量：半核池（8 上限/2 下限/阈值 24）、`reuse_if_unchanged` 四判据、`Throttled` 100ms。
- 缩略图：解码前缩放 + LRU + 并发上限 + 取消。
- 外观/主题统一：A-1 暖色 `Palette::for_mode` 单一来源；`format.rs` 统一格式化；`HoverTracker` 统一悬停。
- 测试扩充：从旧文 77 到当前 133（1 ignore）。

### 14.2 未做/暂缓（按优先级）

| 编号 | 项 | 状态/建议 |
|---|---|---|
| A-1/TODO | A-1/A-2 + 歌单功能真实窗口验收、A-3 核对、A-4 验收、B、C 阶段 | 当前主线，按 `UI_REDESIGN_TODO.md` 顺序推进 |
| C1 | 搜索 LIKE 六列全表扫描的基准与优化（FTS5 读取/分词） | 暂缓；`EXPLAIN QUERY PLAN` 测试已就绪，改前先量基准 |
| C4 | `UiState` 体积与职责拆分（`ui/state.rs` 2823 行） | 未做；风险高，建议在功能稳定后按子域拆，不一次重写 |
| — | `app.rs`（3927 行）继续瘦身（`render_*` 已拆分，歌单页/菜单/对话框已集中在此，可再外移） | 未做；可继续抽视图状态，但避免无边界重构 |
| — | 性能基线按当前版本复测（§11） | 待做（需真实窗口与 Release 构建） |
| — | `README.md` 更新（旧 UI 与「收藏/最近播放未实现」） | 已完成（12-23） |
| — | `docs/UI_REDESIGN_TODO.md` 状态与「发现的问题」表 | 已同步（12-23） |
| — | 根目录遗留 `src_only_snapshot.txt` 清理 | 已删除（12-23） |
| — | 依赖 `encoding_rs`/`raw-window-handle` 未 `=` 精确锁定 | 已改为 `=0.8.35`/`=0.6.2`（12-23） |
| — | 歌单存储与歌单页（迁移 v6 / `PlaylistService` / 侧栏与详情页 / 菜单与对话框） | 已完成（12-23，按原型；心形收藏砍掉不做）；待真实窗口验收 |
| — | 退出窗口时 GPUI `VSyncProvider` 报无效窗口句柄（`0x80070578`） | 应用层无对应路径；待上游复现，不阻塞 |
| — | 收藏页、SMTC/文件关联/安装包更新、歌单导入导出 | 产品后续（阶段 C 决策），当前不做 |

### 14.3 明确不做（沿用）

- 拆 workspace、统一 `AppError` 重写、统一缓存层、APE/WMA/DSD 等额外格式、一次重写 `app.rs`/`UiState`、为架构而架构的分层调整、第二份规范、WebView、自建音频引擎。

---

## 15. 当前已知问题与不一致

1. **A-1/A-2/歌单功能未真实窗口验收**：暖色外壳（12-19）、列表样式与歌单功能（12-23）已落盘，但尚未在真实窗口截图验证（1280×800 / 1440×900 / 1920×1080、行为一致、底部不裁切；歌单后续还有 6 项交互待实测）。
2. **A-2 剩余差异**：音质列、更多操作列与歌单功能已按原型落地（12-23）；顶层「随机播放 / 播放全部」操作区仍未添加，待确认；心形收藏按用户决定砍掉不做；歌单条目更多按钮常显 `opacity 0.55`（未实现原型「仅悬停显示」）；侧栏歌单区 `overflow_y_scroll` 仅做了可滚动容器，长列表滚动体验待验收。
3. **退出时窗口句柄错误日志**：关闭窗口时 GPUI 的 `VSyncProvider` / 窗口放置日志出现 `0x80070578`、`0x80040102`；应用层没有对应调用路径，属 gpui-kit/GPUI 销毁阶段问题，待上游复现，不阻塞功能。
4. **搜索性能**：LIKE 六列（含拼音）走全表扫描，未启用 FTS5 读取；大曲库下需按 C1 复测。
5. **真实性能基线缺失**：§11 为 12-04 历史数据，当前版本与 warm 外壳无新实测。
6. **旧 `sonvel-ui` 设计套件不存在**：旧文 §7.4 的参考路径已失效；设计来源现为 `AppUI/sonvel-warm.html`；后续文档遇到设计源冲突以源码常量为准并记录。
7. **部分组件细节未逐条核对**：`hotkey_settings.rs`、`statistics_view.rs`、`search_groups.rs`、`album_grid.rs`、`queue_panel.rs`、`now_playing.rs` 的行为细节仅核实签名/常量与测试数，未逐行核完整交互；如涉及这些组件的后续修改，先重读源码。

---

## 16. 竞品借鉴评估（LyciaMusic，AGPL-3.0 Tauri + Vue）

> 12-04 评估；AGPL 代码仅作设计参考，不复制。已采纳项见左，未采纳项保留结论。

### 16.1 后端设计

| 项 | 评估结论 | 当前状态 |
|---|---|---|
| A1 增量扫描（未变文件零解析） | 采纳 | 已实现（`reuse_if_unchanged` 四判据，mtime+size+force_refresh+索引键） |
| A2 扫描并行池预留半核算力 | 采纳 | 已实现（8 上限/2 下限/阈值 24） |
| B1 音质分级 | 采纳 | 已实现（`QualityTier` + `AudioFormat`，`to_code/from_code`） |
| B2 真实收听时长口径（full ≥ max(0.9×len, len−5s)，skip < min(0.5×len, 30s)） | 未实现 | 当前为「首次 Playing 即计一次」的简化 gate（`record_playback_if_needed`）；真实时长过滤待后续 |
| B3 播放事件明细表 + 增量聚合（play_history/song_stats/daily/hourly/global、去重明细、statistics_meta） | 未实现 | 当前以 `tracks.play_count/last_played_at` + 内存统计做展示；表结构改造待后续 |
| 全表计数/重查询 | 不采纳 | 保持按需查询与上限约束（`MAX_LIMIT=10_000`） |

### 16.2 UI 设计与数值

- 已吸收方向：暖色/浅色双主题与 token 化（A-1 `Palette`）、单行顶栏 + 居中搜索（68px）、底部播放条（87px）、216px 侧栏、主内容最大宽 1240 居中、空状态统一、命令面板（560×420/行高 36）、专辑网格 5 列/封面 170、详情封面 132、沉浸页（封面 360/信息 520/底栏 72）、列表行高 46/封面 34/表头 30、播放条高度 87 等（详见 §7）。
- 未做/待做：原型中的自建歌单、下载、右侧常驻面板（我方已下线，改队列抽屉浮层）、侧栏拖拽调宽、双 FAB、吸顶表头、Shift 框选、封面取色（D5）、歌词工作室、本地背景图等；多数归入 A-2～A-4 / B / C 或不做。
- 不采纳：`backdrop-blur`、mica/acrylic 五档材质、多层长阴影、500ms 慢过渡、`animate-pulse`、身份键模糊匹配、Rust 端全表计数。

### 16.3 竞品做得不如我们的地方

- 纯 Rust + gpui-kit 单包双 target，无 WebView/前端构建链；事件总线双通道 + 全局序号合并、播放 actor 超时/恢复、Session/Revision 竞态防护与 133 项测试；A-1 后统一的 `Palette::for_mode` 双主题 token 与 `format.rs`/`HoverTracker` 去重；Windows 原生边缘缩放与阴影保留（`window_style.rs`）。

---

*文档维护：阶段进度与下一步只改 §0；设计数值以 `src/ui/context.rs`/`theme.rs`/各组件的落盘常量为准；每次 UI 切片完成后同步更新 §7/§15 与 `docs/UI_REDESIGN_TODO.md`。*
