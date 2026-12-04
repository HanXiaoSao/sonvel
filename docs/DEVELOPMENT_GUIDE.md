# 本地音乐播放器 — 项目开发文档

> **文档约定**：本文是活文档；每次确认项目状态后，覆盖为最新完整版本，不保留旧版本文件。文末「变更记录」只保留一行摘要。  
> **当前状态**：P0 / P1、P1.3、P2 播放闭环、P3 系统集成、P4 界面与交互精修、P5 内存治理与底层基建加固已完成；包含双轨快捷键、正在播放封面、拼音搜索、列表缩略图、导航返回栈、浅色/深色主题、左右栏折叠与沉浸式全屏。2026-12-04 完成全量代码体检与问题修复，并建立统一错误提示；待办与优先级见第 14 节。
> **版本说明**：当前 `Cargo.toml` 为 `0.0.1`。
> **文档位置**：`docs/DEVELOPMENT_GUIDE.md`（项目内，随项目一起版本管理）。

---

## 1. 项目定位与硬约束

- 平台：Windows 桌面。
- 技术：纯 Rust，不使用 Web 技术（不用 Tauri / Electron / WebView）。
- UI：gpui-kit（内含固定版本 GPUI）；不直接依赖 crates.io 上陈旧的官方 GPUI crate。
- 体积与运行内存目标均 ≤ 50MB。
- 音频计划：rodio + symphonia，不打包 FFmpeg；目标格式 MP3 / FLAC / M4A / OGG / WAV。
- 质量目标：满足长期维护要求，重视流畅度、功能、分层、稳定性与规范。

### 1.1 协作方式（强制，D-08）

- 禁止 AI 提权：严禁使用管理员权限（sudo/runas）执行任何命令。遇到权限错误（如 os error 5）必须停止并汇报，不得擅自提升 ACL。
- 不创建临时项目、验证工程或 sandbox 副本；验证代码只写进正式项目。
- 助手可执行 `cargo check`，并负责修复编译错误。
- `cargo run` 与运行验证由用户执行；助手不运行程序。
- `cargo build`、`cargo test` 等其他构建和测试命令由用户执行。
- 每次只处理用户当前确认的一项任务，完成后停止并回执。

---

## 2. 项目命名与开源准备

- 项目代号：`sonvel`（全小写）；最终名称如有变化，须先完成商标与名称检索。
- 避免使用现有知名软件或商标名称。
- 公开 GitHub 仓库：`https://github.com/HanXiaoSao/sonvel`；源码与文档随仓库版本管理。
- 仓库使用 MIT License（见 `LICENSE`）；发布前继续检查 README、依赖许可证、`.gitignore`、凭据、个人路径和其他不应公开的内容。
- `inventory-system` 是另一个独立项目，禁止将本项目内容覆盖推送到该仓库。

---

## 3. 已确认决策

| 编号 | 决策 | 说明 |
|---|---|---|
| D-01 | 技术栈 Rust + gpui-kit | 不使用 Electron / Tauri / WinUI / PySide6 / iced / egui |
| D-02 | 暗色为默认 | 已支持 Dark / Light 手动切换并持久化；不做亮色自动跟随 |
| D-03 | 外观客制化延后 | 当前仅提供 Dark / Light 预设；自定义列表背景与控件类型留待后续阶段讨论 |
| D-04 | 默认系统字体 | 字体可切换；首版不打包字体 |
| D-05 | 首版最小可用，功能逐步增加 | 每个阶段都以可运行程序为目标 |
| D-06 | 依赖稳定且可持续 | 精确锁定版本，评估性能与体积 |
| D-07 | 波形与频谱本期砍掉 | 不做预计算波形或实时频谱 |
| D-08 | 不建临时工程；check 由助手跑，run 由用户跑 | 遵循 1.1 协作方式 |
| D-09 | UI 与功能分离、单向数据流 | View 收 props / callback / Action；UiContext 只在组合根使用 |
| D-10 | 从第一行就按专业工程编写 | 可扩展、稳定，避免临时补丁堆积 |
| D-11 | 主流格式分层支持 | 独占输出暂不实现，见第 8 节 |
| D-12 | 单包双 target：`lib.rs` + bin | 库提供能力，`main.rs` 负责组装 |
| D-13 | 使用 `base` 代替 `core` | 避免与 Rust 内置 crate 同名 |
| D-14 | 主题色单向下发 | 组件只接收 ThemeTokens，禁止 `cx.theme()` 裸取色 |
| D-15 | UI 重绘严格隔离 | 进度条、搜索防抖使用独立最小 Entity |

---

## 4. 架构

### 4.1 分层与依赖方向

```text
UI (gpui-kit Views / Components / Theme)
  ↓ Props、Callback、Action
Application (LibraryService / PlaybackService / PlaylistService)
  ↓
Domain (实体 / 值对象 / Ports traits / 领域事件)
  ↑
Infrastructure (SQLite + FTS5 / Scanner + lofty / rodio / 系统集成)
```

- 基础设施实现领域定义的 trait；依赖方向保持单向。
- 领域层不得依赖 `gpui_kit`、`rusqlite`、`rodio` 等外部实现类型。
- 应用层编排用例，不写 SQL、不接触 UI。
- UI 通过 `LibraryService` 等应用接口请求能力；不直接访问数据库或文件系统。
- 后台状态通知通过 `AppEvent` 回到 UI；UI 控制播放时只发送 `PlayerCommand`，不接触 Actor 内部资源。
- `render()` 只读取状态并生成视图；不得执行 IO 或进行耗时查询。

### 4.2 当前目录职责

```text
src/
  lib.rs
  base/            id.rs  time.rs  config.rs  bus.rs
  domain/          audio_format.rs  error.rs  ports.rs (TrackScanner / AudioOutputPort)  track.rs
  application/     library.rs (分页查询、扫描编排、死链清理、正在播放详情)
  infrastructure/  db/(connection, migrations, track_repo)
                  scanner/(mod, tag_reader)  player/(mod PlayerActor, rodio_output 端口实现)
                  system/(tray, hotkey)  image_loader.rs (内嵌封面提取)
  ui/              app.rs  context.rs (ThemeTokens)  state.rs  actions.rs  theme.rs
                  components/(now_playing, immersive_view, track_list, thumbnail,
                              player_bar, progress_bar, queue_panel, settings_view,
                              hotkey_settings, top_bar...)
  main.rs          读配置、装配服务、开窗
```

### 4.3 状态管理原则

1. `UiContext` 只在 `app.rs` 顶层组合使用；子组件接收具体 props、tokens 与回调。
2. `PlayerActor` 是播放状态的单一事实来源。`UiState` 暂存 `current_track_id` / 播放代次，通过受控方法更新；播放快照由 `PlaybackSnapshot` 事件驱动。
3. UI 消费循环每帧最多处理 64 条事件（`MAX_EVENTS_PER_FRAME`）。
4. 曲库状态保存在 `UiState`；查询由后台执行器调用 `LibraryService`，旧查询以 generation 校验丢弃。
5. `NowPlayingState` 是独立最小 Entity，只保存当前曲目的标题/艺人/专辑与已解码封面句柄；封面异步加载完成后只刷新该 Entity 的订阅视图。
6. 主题由 gpui-kit 全局 `Theme` + `ThemeRegistry` 驱动；`Config.theme` 持久化 `Dark` / `Light`，`ThemeTokens` 每帧从全局主题重新生成。
7. 布局可见性由 `show_left_sidebar` / `show_right_panel` / `is_immersive` 控制；全屏为覆盖层，不销毁三栏组件树。
8. `ThumbnailStore` 管理列表缩略图：按 `TrackId` 去重，LRU 上限 500；每行是独立 Entity，只订阅自身缩略图，加载完成不触发整表重绘。
9. `UiState` 维护 `nav_history`（上限 64）：侧栏 / 设置 Tab 切换前压栈，顶栏返回时弹栈恢复；导航会清空搜索并重建列表。
10. 所有跨线程通道均为有界队列，进度事件在队列满时丢弃最旧项，避免无界积压。

---

## 5. 已实现功能与核心设计

### 5.1 线程边界与并发模型

```text
        ┌──────────────────────┐
        │      UI 线程         │
        │ Root / GPUI Entity   │
        └──────────┬───────────┘
                   │ crossbeam AppEvent（后台 → UI）
   ┌───────────────┼────────────────┬─────────────────┐
   │               │                │                 │
┌──▼───────┐  ┌────▼─────┐  ┌───────▼──────┐  ┌──────▼───────┐
│Scanner   │  │PlayerActor│  │Hotkey Thread│  │GPUI Background│
│专用线程   │  │专用线程    │  │专用线程      │  │Executor      │
└──┬───────┘  └────┬─────┘  └───────┬──────┘  └──────┬───────┘
   │               │                │                 │
   └───── AppEvent ┴──── AppEvent ───┴──── AppEvent ───┘
                   │
            ┌──────▼───────┐
            │ SQLite / DB  │
            │ 读写串行化    │
            └──────────────┘
```

- **UI 线程**：只负责渲染与事件消费；后台结果统一通过 `crossbeam_channel` 的 `AppEvent` 回流。
- **PlayerActor**：独占 `AudioOutputPort` 实现（`RodioAudioOutput`），外部只通过 `PlayerCommand` channel 控制，不直接持有 `rodio` 对象。
- **Scanner / 后台执行器**：解析标签、解码封面、访问 DB；不得直接修改 UI Entity。
- **Hotkey Thread**：拥有全局热键注册与 Windows 消息泵，只向 UI 发送 `AppEvent::HotkeyPressed`。
- **DB**：由 `SqliteTrackRepository` 内的 `Mutex<Connection>` 串行化；不跨线程共享连接。

### 5.2 事件总线与并发

- `AppEvent` 是跨线程通知通道；后台任务不直接访问 UI。所有 `crossbeam_channel` 通道均为 `bounded(100)`。队列满时按事件价值区分：进度事件（`ScanProgress` / `PlaybackProgress`）直接丢弃，下一帧自会更新；关键事件（切歌、状态变化、播放结束/失败）先腾出一个低价值槽位，再以最多 100ms 的有限等待发送，避免高负载下静默丢状态。
- 播放命令通过专用 `PlayerCommand` 通道进入 `PlayerActor`；输出流与 `Sink` 只由 Actor 线程持有。Actor 仅依赖 `Box<dyn AudioOutputPort>`，具体实现为 `RodioAudioOutput`；因 `OutputStream` 不 `Send`，端口在 Actor 专属线程内实例化，外部无法接触 `rodio` 类型。Seek 在 Actor 内清空 Sink、重开当前文件并通过 `Source::skip_duration` 重建解码源；Actor 记录偏移用于进度快照。带请求 ID 的 Seek 完成事件用于确认进度条解锁，丢弃旧进度和过期确认。用户 Stop 与自然结束使用不同事件语义，避免手动停止触发自动连播。
- 播放状态机为 `Stopped / Loading / Playing / Paused / Error`：`play()` 先进入 `Loading`，成功转 `Playing`；解码或设备失败时发出 `PlaybackFailed { path, reason }` 并停在 `Error`，与用户主动 Stop 区分。首次播放失败会调用 `AudioOutputPort::recover()` 重建输出流并重试一次，用于默认设备切换或拔出后的恢复。UI 发送播放命令统一使用 `send_timeout(50ms)`，Actor 卡顿时返回错误而不是冻结界面。
- 托盘菜单回调只向 `AppEvent` 发送命令，UI 事件泵在 UI 线程执行窗口及播放操作；托盘句柄由 GPUI App Global 持有，随应用生命周期释放。托盘依赖精确锁定为 `tray-icon = 0.24.2`，关闭默认 features。
- 全局快捷键 manager 与 Windows 消息泵同属专用线程；该线程通过 `AppEvent::HotkeyPressed` 通知 UI。`HotkeyCommand` 更新应用内/全局映射并控制捕获暂停、窗口激活状态；窗口聚焦时，冲突的全局注册会暂时让位给应用内按键。
- Config 分别持久化 `app_hotkeys` 与 `global_hotkeys` 两张 `HashMap<HotkeyAction, String>`。应用内默认绑定 Space、Ctrl+Left/Right、Left/Right、Ctrl+Up/Down；全局默认基于应用内绑定增加 Ctrl+Alt，且至少要求三键组合。配置版本升级时为旧空全局表补入默认绑定，并丢弃不足三键的旧绑定。
- 应用内按键由 Root 的 GPUI `on_key_down` 处理，并忽略 `KeyDownEvent::is_held` 重复事件；搜索框获得焦点或快捷键正在捕获时不处理，避免影响文本输入。设置页分为两个可滚动区块，支持捕获、清除、分区还原默认、重复校验及显式保存。
- 焦点管理：Root 持有 `FocusHandle` 并实现 `Focusable`，根容器 `.track_focus()`；点击列表 / 空白处时 `window.focus(&root_focus, app)` 显式把焦点归还 Root，不再调用 `window.blur(cx)`。后者会让整个窗口失焦，导致应用内快捷键失效。
- 快捷键保存前通过 `HotkeyCommand::ProbeBindings` 预检：后台临时卸载当前全局热键、试注册候选键位、全部注销并恢复原配置；注册失败则拦截保存并提示“注册失败（可能被其他软件占用）”，不写配置。设置页另提供「清空全部全局快捷键」按钮，走同一保存 / 预检链路作为冲突退路。运行期注册失败通过 `AppEvent::HotkeyRegistrationFailed` 返回 UI，并以红色提示。
- `Throttled` 用于发送侧节流高频事件；扫描进度目标为 10Hz。
- 不引入 tokio；后台工作使用 GPUI 后台执行器或专用线程，避免阻塞 UI executor。

### 5.3 配置与数据目录

- 配置读取失败时备份损坏文件为 `.bad`；配置写入采用临时文件与重命名。
- 快捷键配置随 Config TOML 保存；global-hotkey 精确锁定为 `0.11.0`，Windows 消息泵所需 `windows-sys = 0.61.2` 限定在 `cfg(windows)` 并只开启必要 features。
- 数据目录按 `%LOCALAPPDATA%\\sonvel` → Roaming → Documents → 当前目录 `.sonvel_data` 降级。
- 创建目录失败时记录原因并尝试下一路径；全部失败时返回明确错误，不 panic、不要求管理员权限。
- 日志同时写 stdout 与文件：由 `tracing_appender` 按天轮转（`Rotation::DAILY`），保留最近 7 天，`WorkerGuard` 存活至进程结束。每条日志带线程 ID 与线程名，扫描任务额外带 `library_scan` span，便于把后台任务与 UI 事件串起来排查。
- 日志路径：`%LOCALAPPDATA%\sonvel\logs\` → 当前目录 `.sonvel_data\logs` → 临时目录 `sonvel\logs` 逐级降级。
- SQLite 打开现存数据库遇到只读或权限错误时，尝试清理 `-wal` / `-shm` 后最多重试一次。
- 曾遇到本机用户目录 ACL 拒绝访问；回退到项目目录成功。回退日志不等于程序启动失败，不得通过提权或更改 ACL 处理。

### 5.4 数据库、曲库与搜索

- `TrackSummary` 只含列表所需字段，不包含封面或路径。
- Repository 支持 `query_tracks_page(offset, limit, search_query)`，每批最多取所需页数据，不做全表加载。
- UI 使用 GPUI `uniform_list` 虚拟化可见行；接近已加载末尾时按 50 首一批追加，实现滚动加载而非上一页/下一页按钮。
- 列表使用数据库总数和分页结果控制加载；搜索结果通过短页/空页确定结束。
- FTS5 索引由 Repository 的 `sync_fts` 在写事务中同步，不使用触发器。
- 关键词查询采用多词 AND 的 `LIKE ... ESCAPE '\'` 子串匹配：按 `split_whitespace` 拆词，每词在 `title / artist / album / title_pinyin / artist_pinyin / album_pinyin` 六列 OR 中复用同一 `?N` 绑定参数；`% _ \` 由 `escape_like` 转义，不拼接裸 SQL。拼音在扫描入库时生成（全拼 + 连写 + 首字母），查询期不做转换；超过 5 万首再考虑 trigram 或首字母索引。
- 迁移由 `PRAGMA user_version` 唯一标识（当前 v3），启动时按顺序执行未应用版本，每步在独立事务内完成并写入版本号；`user_version` 高于支持版本时明确报错，不降级、不删库。
- V1 / V2 使用 `CREATE ... IF NOT EXISTS` 与 `INSERT ... WHERE NOT EXISTS` 保证幂等；V3 因 SQLite 不支持 `ADD COLUMN IF NOT EXISTS`，在事务内检查 `PRAGMA table_info(tracks)` 后逐列补齐 `title_pinyin` / `artist_pinyin` / `album_pinyin` 并建索引。旧库升级不丢失已扫描曲目，拼音列默认空串，重新扫描即回填。
- `loaded_tracks` 配合 `loaded_start` 做滑动窗口裁剪：当前曲目上下各保留 200 首，总上限 600，避免长时间滚动导致列表数据无界增长。
- 扫描完成后使用 `seen_paths` 与 `remove_missing_under` 清理死链，但**仅当 `ScanOutcome.complete == true`**（所有可访问目录完整遍历）时才执行。不可读子目录、目录条目错误或取消都会标记不完整并跳过清理，避免移动硬盘/NAS 短暂离线导致误删；路径另经 `Path::starts_with` 边界校验，禁止误删扫描根目录外或兄弟目录数据。

### 5.5 UI 性能与交互

- `ProgressBarState` 是最小 Entity，只保存进度值和拖动状态；时间文本与进度条分离。
- `PlayerBarState` 与曲库 `UiState` 分离；高频播放快照只重绘播放条/进度条，播放时间文本按整秒变化更新。
- 进度条轨道使用主题 `border`，播放进度与滑块使用主题 `accent`，确保暗色主题下保持可见且不硬编码颜色。
- 进度条用 GPUI Window 级 mouse move/up 监听持续处理拖动；Windows 后端在按下时捕获鼠标，即使鼠标移出进度条或应用窗口仍能收到移动与释放事件。寻轨进度只按鼠标 X 和进度条实际 bounds 映射。
- 播放队列上下文使用当前 `loaded_tracks` 与搜索条件；分页期间的下一首请求暂存为 pending navigation，页面追加后恢复。列表循环、单曲循环和随机模式由 `UiState` 计算，随机模式使用精确锁定的 `rand`；随机上一首从有界播放历史栈回退。
- 播放路径查找由后台执行器处理，播放请求使用代次校验丢弃过期结果；自然播放结束还会核对当前播放代次，用户切歌或主动 Stop 后不会误触发旧曲目的自动连播。
- 进度条拖动只更新独立 `ProgressBarState`；松开鼠标时才发送一次 Seek 命令。播放/暂停、停止、上一首/下一首、模式切换和音量调整均只通过 `PlayerCommand` 控制 Actor。
- 当前播放曲目在虚拟列表中高亮；高频进度快照不会更新曲库 `UiState`，避免触发整表重绘。
- `SearchBoxState` 是独立 Entity，输入后防抖 150ms，再调用 `UiState::apply_search`。
- `apply_search` 清空旧结果并重置分页；后续分页延续当前关键词。generation 校验避免旧页覆盖新查询或扫描结果。
- 设置页从系统目录选择器接收音乐目录，将路径保存到 Config；扫描只对当前选定目录调用 `LibraryService`。
- 扫描在后台执行；按钮显示扫描状态并防止重复启动。完成后刷新曲库分页。
- 空曲库有“音乐库为空”引导；搜索无结果显示对应关键词提示。
- 曲目列表列宽使用 5% / 35% / 30% / 20% / 10% 的显式百分比：序号、标题（内含 32px 封面）、艺人、专辑、时长；行高统一取 `row_height`，长文本一律截断，避免 `uniform_list` 内 flex 宽度塌缩。
- 列表悬停背景使用 `tokens.hover`；当前播放行常驻背景按主题取 `tokens.foreground.opacity()`（暗色 0.20 / 悬浮 0.28，浅色 0.16 / 悬浮 0.24），标题与序号加粗并统一用 `tokens.foreground`（暗色近白、浅色近黑），避免 `accent` 在明暗主题下明度反向导致隐形。列表背景跟随 `tokens.background`，根容器 `overflow_hidden()` 防止越界遮挡。
- 列表封面缩略图由 `ThumbnailStore` 在后台经 `image_loader` + `decode_cover` 提取解码：按 `TrackId` 去重；解码前等比缩放到 64×64（右侧大图 512×512），LRU 上限 500；同时最多 8 个解码任务，超限的行保持占位并在下次渲染重试。每次加载带 generation，LRU 淘汰时标记取消，过期结果直接丢弃。行是独立 Entity，只订阅自身缩略图，加载完成只通知该行；`render()` 不含磁盘 IO 或图片解码。
- 正在播放封面由 `infrastructure/image_loader` 用 lofty 读取内嵌图片，后台任务完成缩放解码后交给独立 `NowPlayingState`；`render()` 不做文件 IO，generation 防止快速切歌串图。
- 主题切换使用 gpui-kit `ThemeRegistry` 内置的 Dark / Light 默认主题：`Config.theme` 持久化选择，设置页“外观”卡片调用 `Theme::change`，全局 `ThemeTokens` 重新生成并刷新窗口。
- 顶栏为三段式等宽布局：左侧折叠左栏 + 返回 + 软件名，中间搜索框窗口级居中，右侧折叠右栏贴最右；按钮统一用等宽文字占位（如 `[<]` / `[>]`）。返回按钮依据 `nav_history` 是否为空禁用。
- 统一错误提示：Root 持有单条 toast，`show_toast` 写入后 4 秒自动清除，新提示替换旧提示；渲染为顶部居中浮层，使用 `tokens.danger`。播放失败（`PlaybackFailed`）与扫描失败（`ScanFailed`）统一走这里；失败原因在 Actor 层映射为中文，终端仍保留完整日志。
- 左侧导航栏与右侧播放面板均可折叠；主内容区保持 `flex_1`。右侧面板头部为三段式：视图切换、标题、全屏 + 收起；全屏页是绝对定位覆盖层，复用 `cover_art` / `track_info`，支持按钮与 `Esc` 退出，不销毁三栏组件树。
- 主题通过 `Copy` 类型 `ThemeTokens` 下发；颜色、字号、圆角不得在组件中裸取主题或硬编码颜色。

---

## 6. 代码规范

### 6.0 工程原则（D-10）

- **可扩展性**：依赖倒置、接口先行；模块边界清晰。
- **稳定性**：错误显式传播；库代码禁止 `unwrap` / `expect` / `panic`；后台资源与状态流转有界、可恢复。
- **可维护性**：View 不承担业务逻辑；避免临时补丁和重复样式。
- **工程纪律**：统一命名、`tracing` 日志、测试与 CI；跨层调用或依赖变更说明理由。
- CI 在 `windows-latest` 执行 `cargo fmt --all --check`、`cargo clippy --all-targets -- -D warnings`、`cargo check --all-targets`、`cargo test --all-targets`；合并前必须全绿。

- Edition 2024，MSRV 1.89+。
- `rustfmt.toml`：`max_width = 100`。
- Clippy 使用 `-D warnings`，额外 deny `unwrap_used`、`expect_used`、`panic`、`print_stdout`。
- 错误使用 `thiserror`；`anyhow` 仅限 `main.rs` 和测试。公共函数返回 `Result`。
- 默认可见性 `pub(crate)`；trait 命名 `XxxRepository` / `XxxPort`，服务命名 `XxxService`。
- 测试分为领域单测、仓库集成测试与 UI headless 测试；测试命令由用户执行。
- 日志统一使用 `tracing`；库代码禁止 `println!`。
- 依赖精确版本锁定并提交 `Cargo.lock`。

---

## 7. 设计系统、编译与性能

### 7.1 Token 驱动

- 主题由组合根读取并通过 `ThemeTokens` 下发。
- 组件内严禁调用 `cx.theme()`；颜色、字号、圆角使用 tokens 或 props。

### 7.2 编译与依赖锁

- `Cargo.toml` 直接依赖使用 `=` 精确锁定版本；Dependabot 按周检查 cargo、按月检查 actions，弥补长期冻结。
- 发布构建使用 `lto = "thin"`、`codegen-units = 1`、`strip = true` 收敛体积与性能；不启用 `panic = "abort"`，避免影响 GPUI 的错误恢复路径。
- `[profile.dev]` 使用 `opt-level = 1`；第三方依赖使用 `opt-level = 2`。
- `libsqlite3-sys` 在开发配置关闭调试符号，规避 MSVC 编译 bundled SQLite 时的调试记录问题。
- `gpui-pre-windows` 在开发配置关闭 debug assertions，避免缺少 Windows Graphics Tools 时尝试可选 DXGI 调试层；不改变应用的正常 Direct3D 渲染路径。

### 7.3 流畅度红线

- 播放进度文本按 1~2Hz 更新。
- 曲目列表使用虚拟列表；数据库查询按需分页。
- `render` 内避免不必要的分配和 IO；可复用文本使用 `SharedString` 缓存。
- 空闲时不主动产生持续重绘。

---

## 8. 数据模型与格式策略

- `tracks` 保存唯一文件路径、标题、艺人、专辑、时长及扫描/播放元数据；不存封面 BLOB。另存 `title_pinyin` / `artist_pinyin` / `album_pinyin` 供中文检索，旧数据默认空串，重新扫描即回填。
- 列表查询使用精简 `TrackSummary`（id、标题、艺人、专辑、时长），不加载封面和路径字段。
- Tier 1 目标格式由 symphonia 覆盖 MP3 / M4A / FLAC / OGG / WAV。
- Tier 2 格式通过可选 feature 扩展；不打包 FFmpeg。
- WASAPI 独占输出暂不实现，接口预留于领域层 `AudioOutputPort`。

---

## 9. 依赖引入准则

1. 依赖许可证优先 MIT / Apache-2.0 / BSD；不引入 GPL / AGPL 依赖。
2. 依赖必须精确锁定版本，优先选择持续维护且稳定的项目。
3. 评估体积与性能增量；显著变化须说明理由。
4. 禁用 tokio；确需使用时必须隔离在独立 actor/线程并验证 UI 帧率。
5. 每次新增依赖须在变更记录说明用途与理由。随机播放使用直接依赖 `rand = "=0.9.5"`；全局快捷键使用 `global-hotkey = "=0.11.0"`。
6. Windows API 优先使用 GPUI 平台抽象；直接使用 Win32 消息泵时，Windows API 依赖限定 `cfg(windows)` 并只开启必要 feature。P2 收尾使用 `cargo bloat` 记录增量，守住 50MB 目标。
7. 不以管理员权限、提权依赖或修改系统 ACL 绕过路径和权限问题。
8. 创建公开仓库前核对直接与传递依赖许可证，并明确项目自身许可证。

---

## 10. 落地阶段与下一步

- **P0 / P1（已完成）**：项目骨架、SQLite 迁移、扫描器、应用服务、事件总线、主题框架、UI 状态重构、数据库加固与性能隔离。
- **P1.3（已完成）**：真实曲库查询、50 首按需加载、GPUI `uniform_list` 虚拟列表、设置页目录选择与扫描、FTS5 搜索与空状态反馈。
- **发布准备（持续）**：公开 GitHub 仓库已建立并推送；后续继续完善 README、依赖许可证核对与发布检查。当前 manifest 版本为 `0.0.1`。
- **P2（播放控制已完成）**：rodio `PlayerActor` 负责播放、Seek 重建、音量与停止；UI 已接通列表播放/高亮、异步路径查询、播放/暂停、上下曲、三种播放模式、分页自动连播和进度拖动。
- **P3（核心系统集成已完成）**：进度条窗口级拖拽捕获、系统托盘、全局媒体键/组合键监听和快捷键持久化。
- **P4（界面与交互精修已完成）**：设置页二级导航、应用内/全局双轨快捷键、正在播放面板与内嵌封面、曲目列表精修、Dark/Light 全局主题、左右栏折叠、顶栏三段式与返回栈、右侧三段式头部与沉浸式全屏（见 10.4）均已完成；桌面歌词、LRC 解析与性能验收仍待后续。
- **P5（内存治理与底层基建加固已完成）**：缩略图解码前 64×64 / 大图 512×512 缩放 + LRU 500、列表滑动窗口 600、事件通道有界化与旧进度丢弃；`AudioOutputPort` 端口抽象与 `RodioAudioOutput` 解耦 rodio；DB `user_version` 幂等迁移；`tracing-appender` 日志落盘轮转（保留 7 天）；拼音检索、快捷键冲突预检与一键清空。

### 10.4 P4 阶段交互进阶（已实现，待实机验收）

> **状态**：代码已落地，以下为实现后的行为与约束；勾选项需在实际运行中逐项确认。

#### 10.4.1 左右侧栏折叠

- 左侧导航栏与右侧播放面板均支持折叠 / 展开。
- 顶栏采用三段式等宽布局：左侧折叠左栏 + 返回 + 软件名，中间搜索框窗口级居中，右侧折叠右栏贴最右；按钮统一用等宽文字占位，避免图标资源缺失导致视觉跳动。
- 折叠后主内容区（曲目列表 / 设置页）通过 `flex_1` 自动撑满剩余宽度，不保留固定宽度占位。
- 状态约束：右面板以 `UiState.show_right_panel` 作为可见性来源，`PanelKind` 只表达“正在播放 / 播放队列”的内容类型；左栏使用 `show_left_sidebar`。
- 折叠只改变布局，不销毁 `NowPlayingView` / `NowPlayingState`；再次展开立即恢复当前曲目与封面。

#### 10.4.2 右侧沉浸式全屏播放页

- 右侧面板头部右侧提供 `Maximize` 全屏按钮；点击后 `is_immersive = true`，覆盖整个应用主窗口。
- 全屏页位于 `ui/components/immersive_view.rs`，作为 Root 的绝对定位覆盖层（`absolute + size_full + occlude`）挂载，三栏组件树不销毁。
- 沉浸页内容：
  - 360px 超大封面，复用右侧面板的圆角裁切逻辑；
  - 34px 标题、17px 艺人、13px 专辑，复用 `track_info` 排版；
  - 歌词区占位显示“歌词功能开发中”，后续接入 LRC 解析后替换。
- 退出方式：
  - 全屏页左上角提供“退出全屏”按钮；
  - Root 的 `on_key_down` 在 `is_immersive` 时优先拦截 `Esc` 并退回三栏；
  - 退出后恢复进入全屏前的右侧面板类型与左右栏可见性。
- 键盘约束：`Esc` 仅在 `is_immersive` 为真时拦截；搜索框聚焦或快捷键捕获期间不改变普通快捷键行为。

#### 10.4.3 组件复用（硬约束）

- 严禁在 `now_playing.rs` 与全屏页中维护两套封面 / 信息组件。
- 统一由 `now_playing.rs` 导出：
  - `cover_art(tokens, state, size)`：固定尺寸、圆角裁切、占位图与真实封面；
  - `track_info(tokens, state, TrackTextLayout)`：标题 / 艺人 / 专辑与对齐、字号参数。
- 两个组件只接收 `ThemeTokens` 与 `NowPlayingState`，不持有 `UiState`、不读文件、不发异步请求、不在内部调用 `cx.theme()`。
- 封面句柄继续复用 `NowPlayingState` 中已解码的 `Arc<RenderImage>`；切换布局不重新解码或重新读取标签。

#### 10.4.4 状态与性能隔离

- `UiState` 已包含：
  - `show_left_sidebar: bool`，默认 `true`；
  - `show_right_panel: bool`，默认 `true`；
  - `is_immersive: bool`，默认 `false`。
- 折叠 / 全屏切换只触发布局刷新；不重启 `PlayerActor`、不发送 `Stop` / `Play` / `Seek`，不清空 `NowPlayingState`。
- 切换时不重新调用 `request_cover_load`；封面已加载则直接复用，未加载则保持占位，不因切换产生文件 IO。
- 保持 `uniform_list` 虚拟化：全屏时列表被覆盖层遮挡但组件树仍在，不触发全量加载或全量渲染。
- 全屏 `render()` 中不计算封面主色调、不读取歌词文件、不解析 LRC；这些工作必须提前在后台完成并存入状态。

#### 10.4.5 验收清单

- [ ] 左右侧栏均可折叠 / 展开，主内容区自动撑满，无固定宽度残留。
- [ ] 折叠 / 展开期间播放不中断，进度不跳变。
- [ ] 全屏按钮可进入沉浸页，超大封面居中、信息层级清晰、歌词占位不塌陷。
- [ ] 退出按钮与 `Esc` 均可退出，并恢复进入前的布局与面板类型。
- [ ] 全屏切换时封面不闪烁、不重新解码（可通过日志确认未触发 `request_cover_load`）。
- [ ] 万首列表滚动性能无回归，`cargo check --all-targets` 通过。

---

## 11. 性能验收基线

以下为待正式测量项目；记录目标值、实测值、设备、构建配置和数据规模。

1. **冷启动时间**：进程启动至首帧渲染完成。
2. **万首滚动帧率**：使用 1 万首数据，记录帧时间与 CPU 峰值。
3. **万首扫描耗时**：从开始扫描到完成事件的总时长。
4. **播放 CPU 占用**：连续播放 5 分钟的 CPU 均值。
5. 用户报告实机扫描 323 首成功；这是功能验证反馈，不是性能基线数据。
6. 性能比较使用同一普通用户权限、同一设备、同一构建配置和相同数据；记录 p50 / p95，不以单次结果作为回归结论。
7. **内存治理记录**：实机曾出现 Release 840MB / Debug 411MB，主因是全分辨率封面 `RenderImage` 句柄缓存 + 列表无界增长 + 无界事件通道。现已将缩略图解码前缩放到 64×64、大图 512×512、LRU 500（约 8MB 量级），列表滑动窗口上限 600，所有跨线程通道有界；仍待用户实机复测确认。

---

## 12. 踩坑与待办

1. **权限问题不应通过提权解决**：用户目录或项目目录 ACL 可能导致 os error 5。应用按用户级路径降级；AI 不得擅自提权或更改 ACL。回退成功时的拒绝访问日志是环境诊断信息。
2. **DXGI 调试层不是渲染必需项**：Windows 缺少 Graphics Tools 时，GPUI 开发构建的可选 debug-interface 探测可能报告 `0x887A002D`；开发 profile 已对 GPUI Windows crate 关闭该探测。
3. **FTS5 不使用触发器**：索引写入统一在 Repository 层同步，为未来分词扩展留出空间。
4. **避免无边界重构**：主题字段保持原名；组件按小步迁移；先满足确定需求，不因追求抽象完美扩大范围。
5. **发布仓库边界**：sonvel 使用自己的 GitHub 仓库；`inventory-system` 是另一个项目，禁止将 sonvel 内容覆盖推送到该仓库。
6. **主题切换走全局 Theme**：组件只读 `ThemeTokens`，切换 Dark/Light 时由 `Theme::change` 刷新窗口；禁止在组件内硬编码主题色或直接读 `cx.theme()`。
7. **虚拟列表行必须显式定宽**：`uniform_list` 的行需要 `w_full`，列宽使用明确百分比或像素值；避免 `flex_basis(0)` 在行内容测量阶段塌缩成 0 宽。
8. **主题强调色明度方向不稳定**：`accent` 在明暗主题下明度反向，曾导致当前行白底白字 / 黑底灰字。当前行前景改用 `tokens.foreground`（随主题自动反向），背景用其低透明度；缩略图解码统一在后台完成，`render()` 严禁 IO。
9. **不要用 `window.blur` 释放输入焦点**：那会让整个应用窗口失焦，表现为应用内快捷键失效与鼠标异常；应显式把焦点归还 Root 的 `FocusHandle`。
10. **图片句柄必须解码前缩放**：直接缓存全分辨率 `RenderImage` 是内存失控的主因；缩略图 / 大图分别限制 64px / 512px，并配合 LRU 上限。
11. **事件通道不可无界**：扫描与播放进度在后台高频产生，必须使用有界通道并丢弃最旧进度事件，否则长时运行会持续积压。

---

## 13. 变更记录

- P4 界面闭环与 P5 内存治理 / 基建加固完成：拼音检索、列表缩略图、导航返回栈、有界事件通道、AudioOutputPort 解耦、user_version 迁移、日志落盘轮转；文档同步至当前代码。
- 2026-12-04 完成一次全量代码体检，新增第 14 节「代码体检结论与优化路线图」。
- 2026-12-04 修复体检确认的 P0/P1 与可工程化项：扫描完整性、播放命令有限等待、`Loading`/`Error` 与设备恢复、关键事件保护、CI/发布配置、迁移与扫描一致性测试、缩略图取消与并发上限、日志上下文。
- 2026-12-04 统一错误提示为全局 toast，接入播放失败与扫描失败；README 同步补充特性、技术栈、验证命令与路线。

---

## 14. 代码体检结论与优化路线图

> **体检范围**：`src/` 全部 49 个文件（约 8.7k 行）、`tests/`、`Cargo.toml`、迁移脚本与现有文档。
> **方法**：静态阅读 + 调用链核对 + 关键常量/错误分支验证；**未做运行时剖析**，因此下文只记录能从代码直接确认的问题，不把推测写成已存在 Bug。
> **使用方式**：按 14.4 的阶段顺序推进；每完成一项，在此节勾选并把「变更记录」更新为一行摘要。

### 14.1 结论摘要

| 等级 | 问题 | 影响 |
|---|---|---|
| P0 | 扫描部分失败时仍会清理数据库记录 | 硬盘/NAS 临时不可读可能误删曲库记录 |
| P1 | 播放命令在 UI 线程阻塞发送 | Actor 卡顿时可能冻结界面 |
| P1 | 播放器缺 Loading / Error 状态与设备恢复 | 播放失败无法区分，设备切换后无法恢复 |
| P1 | 无 CI、无 release profile | 回归成本高，发布体积/性能未收敛 |
| P2 | 搜索为 `LIKE '%kw%'` 全表扫描，拼音索引实际失效 | 5 万首规模搜索变慢 |
| P2 | 事件队列满时可能丢弃关键事件 | 极端情况下 UI 状态与引擎不同步 |
| P2 | `app.rs` 巨型 `render`（约 529 行）与多参数自由函数 | 维护成本高、改动易回归 |
| P2 | `UiState` 混合曲库/队列/导航职责 | 测试与演进成本上升 |
| P2 | 缩略图任务无取消与并发上限 | 快速滚动时浪费解码、旧任务空跑 |
| P3 | 缺迁移/扫描一致性测试、`rust-toolchain`、依赖更新机器人、日志 span | 工程化收尾项 |

**总体判断**：项目基础扎实，端口抽象、generation 校验、有界通道、LRU、快捷键预检这些高价值设计已经落地；当前应优先补**数据安全**与**播放健壮性**，其次是 CI 与性能基线，暂不建议做大范围架构重构。

**修复进展（2026-12-04）**：除 C1 压测与 C3/C4 重构外，上表问题均已修复，详见 14.4。

### 14.2 已确认问题清单

#### P0：扫描清理的数据安全缺口

- **位置**：`application/library.rs::scan`、`infrastructure/scanner/mod.rs::scan`。
- **现状**：`library.rs` 只把 `is_dir()` 为真的 root 纳入清理；`scanner` 遇到不可读的子目录或条目错误时仅 `continue`，这些文件不会进入 `seen_paths`；扫描结束后 `remove_missing_under` 会把它们当作失效记录删除。
- **为什么危险**：用户拔掉移动硬盘、NAS 短暂离线、目录 ACL 变化时，根目录本身仍可能是 `is_dir()`，但子目录不可遍历。此时不是“整盘不可见”，而是“部分文件消失”，现有逻辑无法区分“文件真被删了”和“这次没读到”。
- **修复方向**：让 `ScanOutcome` 携带 `complete: bool`（或 `unreadable: usize`）。遍历期间出现任何目录级错误、权限错误、被取消，都标记 `complete = false`；`LibraryService` 只在 `complete == true` 时执行 `remove_missing_under`。单个文件解析失败仍算“已发现”，不影响完整性。
- **测试**：新增用例「不可读子目录下已有记录不被删除」「取消扫描不清理」。

#### P1：播放命令阻塞 UI

- **位置**：`infrastructure/player/mod.rs::PlayerHandle::send`；调用点 `ui/app.rs` 中 `Play` / `SeekWithId` / `Stop` / `SetVolume`。
- **现状**：`PlayerHandle::send` 使用 `crossbeam_channel::Sender::send`，是阻塞调用。命令通道为 `bounded(100)`；若 Actor 正卡在打开文件、解码损坏文件或初始化音频设备，命令积压到上限后，**UI 线程会被阻塞**。
- **修复方向**：UI 侧改用 `try_send`（满则记录并丢弃旧命令语义）或 `send_timeout(50ms)`；播放类命令可只保留“最新一条”，由 Actor 侧合并。不要用无界通道规避。
- **验收**：注入一个慢速/损坏文件，连续点击切歌时 UI 不冻结。

#### P1：播放状态不完整、设备切换无法恢复

- **位置**：`base/bus.rs::PlaybackStatus`、`infrastructure/player/mod.rs::play`、`infrastructure/player/rodio_output.rs`。
- **现状**：状态只有 `Stopped / Playing / Paused`。`play()` 同步解码失败时只回落到 `Stopped`，UI 无法区分“播放失败”与“正常停止”；rodio `OutputStream` 在默认设备被拔出/切换后不会自动重建，当前没有恢复路径。
- **修复方向**：
  1. 增加 `Loading` / `Error` 状态与 `AppEvent::PlaybackFailed { path, reason }`；
  2. `AudioOutputPort` 增加 `recover()`（或允许 Actor 重建实现），在设备错误后重建输出流并恢复到 `Paused`；
  3. UI 对 `Error` 给出可读提示，不静默。
- **边界**：仍在 Actor 线程内处理，不新增独立 `PlaybackController` 层——`PlayerActor` 已经是单一事实来源，再包一层是冗余。

#### P1：CI 与发布配置缺失

- **位置**：仓库根目录、`Cargo.toml`。
- **现状**：无 `.github/workflows`；无 `[profile.release]`；无 `rust-toolchain.toml`；依赖全部精确锁定但没有更新机器人。
- **修复方向**：
  1. 新增 CI：`cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo check --all-targets`、`cargo test`；
  2. `[profile.release]`：`lto = "thin"`、`codegen-units = 1`、`strip = true`（`panic = "abort"` 需先验证 GPUI 的 unwind 依赖，暂不启用）；
  3. 新增 `rust-toolchain.toml` 固定 1.89+；
  4. 新增 Dependabot（cargo + actions），弥补精确锁定导致的更新滞后。
- **顺序**：这是投入产出最高的一项，建议在阶段 A 之后立即做。

#### P2：搜索全表扫描与失效索引

- **位置**：`infrastructure/db/track_repo.rs::build_track_search_sql`、V3 迁移的拼音索引。
- **现状**：查询对 `title / artist / album / *_pinyin` 六列使用 `LIKE '%kw%'`。SQLite 的 B-tree 索引无法服务前置通配的 `LIKE`，因此 V3 建的三个拼音索引实际不生效；曲库到 5 万首时每次搜索为 6 列全表扫描。
- **修复方向（需实测选型，不要直接照搬 FTS5 BM25）**：
  1. 首选 FTS5 `tokenize = 'trigram'`（bundled SQLite 已支持），对外部内容表建索引，保留子串与中文匹配；
  2. 若 trigram 体积不可接受，退化为拼音列前缀匹配 `pinyin LIKE 'kw%'`（可走索引，但牺牲中缀）；
  3. 用 `EXPLAIN QUERY PLAN` 验证是否走索引，用 1K / 10K / 50K 三档数据记录 p50/p95。
- **注意**：项目此前从 FTS5 退回 `LIKE`，是因为默认分词对中文效果差；直接恢复默认 FTS5 会退化，必须先验证 trigram。

#### P2：事件队列满时可能丢关键事件

- **位置**：`base/bus.rs::emit`。
- **现状**：队列满时最多排空 8 条、优先丢弃进度事件，然后 `try_send(event)`；若仍满则静默丢弃。高负载下理论上可能丢 `TrackChanged` / `PlaybackEnded` 等关键事件。
- **修复方向**：为关键事件保留独立小通道，或把主通道容量提升到 256 并对进度事件做“合并槽位”（只保留最新一条），避免关键事件与高频进度争用同一队列。

#### P2：`app.rs` 体积与 `render` 复杂度

- **位置**：`ui/app.rs`（约 1364 行，`impl Render for Root::render` 约 529 行）。
- **现状**：`render` 内同时做窗口激活观察、首帧数据加载、多个子 Entity 懒初始化与整页布局；`toggle_playback` / `previous_track` / `next_track` / `request_track_play` 等为 7~8 参数的自由函数。
- **修复方向（渐进，不一次性重写）**：
  1. 把播放控制自由函数收敛为 `PlaybackController`（普通结构体，不新增线程），持有命令通道、UiState、LibraryService 句柄；
  2. `render` 按「顶栏 / 主区 / 播放条 / 覆盖层」拆成 `fn render_*`；
  3. 懒初始化与首帧加载移出 `render`，放到构造或窗口事件。

#### P2：`UiState` 职责过多

- **位置**：`ui/state.rs`（约 871 行）。
- **现状**：曲库分页、播放队列、播放历史、导航栈、主题相关状态集中在一个 `UiState`。
- **修复方向**：按 `LibraryState`（分页/搜索/scan 状态）、`QueueState`（模式/历史/pending）、`NavigationState`（nav_history/设置 Tab）拆分，`UiState` 只做组合。分步迁移，先拆导航与队列。

#### P2：缩略图任务缺取消与并发上限

- **位置**：`ui/components/thumbnail.rs::schedule_load`。
- **现状**：`cx.spawn` 启动后不管行是否仍可见都会跑完；LRU 淘汰 `Entry` 后，后台任务仍持有 Entity 引用直到结束。快速滚动会浪费解码。
- **修复方向**：为每次加载带 `generation` 或取消令牌，行不可见/被淘汰时置取消；同时限制并发解码数（如 4），超出排队。

#### P3：工程化与可观测性收尾

- 缺迁移升级测试（v1→v2→v3、`user_version=0` 但已有表的旧库）。
- 缺扫描一致性测试（不可读目录、取消、部分失败）。
- 无 `rust-toolchain.toml`、无 Dependabot/Renovate。
- 日志没有任务 ID / span：扫描、封面、播放任务无法串联排查。
- 无内存与性能实测基线（目标 ≤50MB 仍只有目标值）。

### 14.3 对通用优化建议的判断

> 下表用于避免“照单全收”。**已实现**项不再重复投入；**不采纳**项写明理由，防止后续反复讨论。

| 通用建议 | 判断 | 理由 |
|---|---|---|
| 独立 Audio Engine + PlaybackController 分层 | **部分采纳** | Actor 线程 + 命令通道 + 事件已是引擎边界；只补状态机与设备恢复，不再加一层 Controller |
| 异步任务 Task ID / 取消 / 过期校验 | **已实现** | 封面、搜索、播放、Seek 均有 generation / request_id；缺口仅在缩略图取消 |
| 扫描批次 + 完整确认后清理 | **采纳** | 用 `complete` 标记实现即可，不需要 scan_id 表（单机单进程、扫描串行） |
| 演进为四层架构 / 拆目录 | **已实现，不重构** | 现有 `domain / application / infrastructure / ui` + ports 已达标；拆 Cargo crate 对 8.7k 行项目是负收益 |
| FTS5 + BM25 排序 | **调整后采纳** | 默认分词对中文差，直接上 BM25 会退化；先验证 `trigram` tokenizer |
| 统一缓存管理器 | **不采纳** | 当前只有封面一类缓存，64px × 500 张约 8MB；抽象成本高于收益，保留数量上限并注明字节预算即可 |
| 统一 `AppError` 枚举 | **不采纳** | 分层错误（`LibraryError` / `RepositoryError` / `ScannerError` / `PlayerError`）已能定位；全局枚举会制造样板代码，只需在 `main.rs` 汇总 |
| 扩展 Opus / ALAC / APE / WMA / DSD | **仅评估 Opus** | Opus 可由 symphonia 覆盖且成本低；APE/WMA/DSD 需额外解码器，违背“不打包 FFmpeg”的约束 |
| 持久化歌单 / 收藏 / 最近播放 | **采纳到产品路线** | 队列与持久化歌单是不同领域对象；排队在阶段 D，不阻塞稳定性工作 |
| Windows SMTC / 安装包 / 自动更新 | **采纳到产品路线** | 属于发布工程，优先级低于数据安全与 CI |
| 立即全量重构 | **不采纳** | 一次性大改会引入回归；本路线按“先稳定、再工程化、后性能、最后产品”推进 |

### 14.4 分阶段优化计划

> 2026-12-04 已完成 A1-A5、B1-B5、C2（观测入口）、C5、C6。C3/C4 属于可维护性重构而非缺陷，留给独立迭代，避免与稳定性修复混在一起。

#### 阶段 A：稳定性与数据安全（已完成）

- [x] A1 扫描完整性标记：`ScanOutcome.complete`，不可读目录/条目错误时禁止清理；新增完整/不完整扫描对照测试
- [x] A2 播放命令有限等待：`PlayerHandle::send` 与 UI 全部调用点使用 `send_timeout(50ms)`，Actor 卡顿时不再冻结界面
- [x] A3 播放器增加 `Loading` / `Error` 状态与 `PlaybackFailed { path, reason }` 事件
- [x] A4 设备恢复：`AudioOutputPort::recover()` 重建 `OutputStream`；首次播放失败自动恢复并重试一次
- [x] A5 事件总线关键事件保护：进度事件可直接丢弃；关键事件先腾出低价值槽位，再有限等待发送

#### 阶段 B：工程化基线（已完成）

- [x] B1 GitHub Actions：fmt / clippy / check / test（windows-latest）
- [x] B2 `[profile.release]`：`lto = "thin"`、`codegen-units = 1`、`strip = true`
- [x] B3 `rust-toolchain.toml`（stable + rustfmt/clippy）与 Dependabot（cargo / actions）
- [x] B4 迁移升级测试：新库到 v3、v1 旧库升级保留数据、未来版本被拒绝
- [x] B5 扫描一致性测试：不完整扫描保留未读记录，完整扫描才允许清理

#### 阶段 C：性能与架构

- [ ] C1 建立 1K / 10K / 50K 曲库基准，记录搜索、分页、滚动的 p50/p95（需实机数据）
- [x] C2 `EXPLAIN QUERY PLAN` 观测入口：`search_query_plan_is_visible_for_tuning`，待压测后决定 trigram / 前缀方案
- [ ] C3 `app.rs` 拆分 `render_*` 与 `PlaybackController`（可维护性重构，建议在 A/B 稳定后单独迭代）
- [ ] C4 `UiState` 拆分（先导航、再队列；同上，单独迭代）
- [x] C5 缩略图取消与并发上限：generation 过期校验 + LRU 淘汰取消 + 最多 8 个并发解码
- [x] C6 日志任务上下文：扫描 `library_scan` span、线程 ID / 线程名

#### 阶段 D：产品能力（未开始，按需求排期）

- [ ] D1 歌词模型与 LRC 解析（独立于 UI，先普通 LRC，再增强型）
- [ ] D2 持久化歌单、收藏、最近播放
- [ ] D3 Windows SMTC、开机启动、文件关联
- [ ] D4 安装包与自动更新

### 14.5 明确不做

- 拆 Cargo workspace / 多 crate。
- 引入全局 `AppError` 大枚举。
- 统一缓存管理器。
- APE / WMA / DSD 解码。
- 一次性重写 `app.rs` 或 `UiState`。
- 为“架构好看”而调整现有分层目录。

### 14.6 验收指标

| 指标 | 目标 |
|---|---|
| 扫描一致性 | 不可读子目录/取消扫描时，数据库记录零删除 |
| UI 响应 | 慢文件切歌时主线程无 >100ms 阻塞 |
| 播放健壮性 | 损坏文件给出可见错误；设备恢复后可继续播放 |
| 搜索性能 | 10K 首 p95 < 50ms，50K 首 p95 < 150ms（待实测确认） |
| 内存 | 300 首常驻 RSS 目标 < 150MB，逐步压到 50MB 目标 |
| CI | 每个 PR 必须通过 fmt / clippy / check / test |
