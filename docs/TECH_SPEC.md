# sonvel 技术规范

> 适用范围：`sonvel`（Rust 2024 + gpui-kit 0.11 + rodio 0.21 + lofty 0.25 + SQLite）。
> 本文描述**技术架构与工程约束**；状态与落地顺序见 [DEVELOPMENT_GUIDE.md](DEVELOPMENT_GUIDE.md)，视觉/交互见 [UI_SPEC.md](UI_SPEC.md)。
> 最近核对：2026-12-23 代码收口（0.0.2）。文中标注「目标 / 待实现」的内容尚未进入 `src/`。

---

## 1. 技术栈与依赖原则

| 层 | 选型 | 约束 |
|---|---|---|
| UI | `gpui-kit = 0.11.0`（GPUI + gpui-component，DirectX 渲染） | 不再引入 WebView / Electron / Tauri / egui / iced |
| 音频 | `rodio = 0.21.1`（默认关闭，仅启用 symphonia 的 AAC/FLAC/ISOM4/MP3/OGG/PCM/Vorbis/WAV） | 不打包 FFmpeg；不默认引入 WASAPI 独占 |
| 存储 | `rusqlite = 0.43.0`（bundled，含 FTS5） | 迁移只追加，不删库 |
| 元数据 | `lofty = 0.25.5` | 读标签与封面；写标签为后续阶段 |
| 图片 | `image = 0.25.9` | 解码前缩放，缓存有上限 |
| 文本 | `encoding_rs = 0.8.35`、`pinyin = 0.10.0` | 歌词/歌单文件 UTF-8 → GB18030 回退；扫描期生成拼音索引 |
| 并发 | `crossbeam-channel = 0.5.17`、`rayon = 1.11.0` | 事件双通道 + 专用线程 Actor；扫描并行预留一半核心 |
| 系统 | `windows-sys = 0.61.2`（Foundation / Dwm / Gdi / Controls / HiDpi / WindowsAndMessaging）、`tray-icon`、`global-hotkey`、`winreg`、`raw-window-handle` | Windows 专属；扩展调用优先在现有 crate 内加 feature |
| 配置/日志 | `serde` + `toml`、`tracing` + `tracing-appender`、`directories`、`walkdir`、`rand` | 精确 `=` 锁版本；升级由人工执行 `cargo update` |

原则：

1. **依赖精确锁定**（`Cargo.toml` 全部 `=` 版本），不自动升级；新增依赖需在本文和开发规范中记录原因。
2. **不新增依赖即可完成的范围**：新 UI 样式、均衡器、淡入淡出 / 交叉淡化 / 歌曲间隔、ReplayGain 读取、歌词多格式解析、CUE、标签编辑、批量重命名、重复歌曲、CUE/歌单导入、统计扩展、封面取色 / 预模糊、右键菜单、拖拽、系统托盘与全局热键。
3. **需要新增依赖或专门批准的扩展**（仅规划）：`cpal` 或 WASAPI 枚举输出设备；`serde_json`（统计/歌单 JSON 导入导出）；`quick-xml`（TTML / WebDAV）；HTTP（`ureq` / `reqwest` 或 WinHTTP）用于 WebDAV、在线歌词与更新；`windows`（SMTC / 任务栏 COM，或手写 COM）；`notify`（可选，替代 `ReadDirectoryChangesW`）；`keyring`（可选，替代 DPAPI）。任何一项都要先更新规范与锁定版本。

---

## 2. 架构分层

```text
ui  ──►  application  ──►  domain  ◄── infrastructure
│                                              ▲
└──────────► base（事件 / 配置 / ID / 时间）────┘
```

- **base**：`config.rs`（TOML 配置、原子写入、目录解析、路径回退）、`bus.rs`（事件类型、双通道、命令）、`id.rs`、`time.rs`。
- **domain**：实体与值对象（`track.rs`、`audio_format.rs`、`playlist.rs`、`lyrics.rs`）；端口 trait（`ports.rs`：`TrackRepository`、`TrackScanner`、`AudioOutputPort`、`AudioOutputBackend` 预留独占）；错误（`error.rs`）。**不依赖任何具体实现。**
- **application**：`library.rs`（扫描编排、分页查询、播放计数攒批、位置保存、续播候选、统计、按歌手/专辑聚合、标题索引）、`playlist.rs`（歌单增删改、点到点顺序、名称规范化）。
- **infrastructure**：`db/`（连接、迁移、曲目仓储、歌单仓储）、`scanner/`（候选发现、并行解析、增量复用）、`lyrics.rs`（LRC 解析与读取）、`image_loader.rs`（封面提取与缩放）、`player/`（PlayerActor、rodio 输出）、`system/`（托盘、全局热键、开机自启）。
- **ui**：`app.rs` 只做组合与事件编排；`state.rs`（`UiState`、`NavState`、`SidebarItem`、`SettingsTab`、队列 / 搜索 / 歌单 / 弹层状态）；`playback.rs`（播放命令与 wiring）；`theme.rs`、`context.rs`（调色板与 `ThemeTokens`）、`format.rs`、`icons.rs`、`window_style.rs`、`components/*`。

依赖规则：

- UI 不直接读 SQLite、不直接调 rodio、不读 `AppEvent` 之外的异步结果；后台线程不持有 `Entity` / `Window`。
- 组件只接收 `ThemeTokens`、`Entity<...>` 与回调；状态只由 `UiState` / 对应 Service 修改。
- 绘制与命中共用同一份几何常量；颜色只从令牌下发。

---

## 3. 线程模型与事件总线

| 线程 / 执行体 | 职责 | 约束 |
|---|---|---|
| UI 主线程（GPUI） | 渲染、输入、事件泵（`Root::start_event_pump`）、命令分发 | 不做磁盘 IO / 标签解析 / 大图解码；耗时任务交给 `background_executor` |
| PlayerActor 线程 | 独占 `RodioAudioOutput`，消费 `PlayerCommand`，定时发进度 | `OutputStream` 不跨线程；命令发送 50ms 超时；进度 200ms；Session/Revision 防串话 |
| 扫描线程与 rayon 池 | 枚举候选、并行解析标签、批量 upsert、清理缺失记录 | `MAX_PARSE_WORKERS=8` / `MIN=2` / 阈值 24；进度节流 100ms；支持取消；目录不可读不清理 |
| PlayRecorder 线程 | 播放次数内存攒批落库 | `PLAY_FLUSH_INTERVAL=5s`、`PLAY_FLUSH_BATCH=64`，退出时 flush |
| 托盘 / 全局热键线程 | `tray-icon` 菜单事件、`global-hotkey` 注册与回调 | 通过 `EventSender` 发 `AppEvent`，不碰 UI |
| 歌词 / 图片异步任务 | `load_lyrics`、封面提取与解码 | 结果以 generation 校验丢弃过期任务；缩略图并发上限 8、LRU 500 |

事件通道（`base/bus.rs`）：

- `PlayerCommand`：`Play { session, path }`、`Pause/Resume/Stop`、`SetVolume`、`Seek { session, position, request_id }`；目标实现新增 `SetEqualizer`、`PrepareNext` 等（见 §10）。
- `AppEvent`：`PlaybackStatusChanged`、`PlaybackProgress(PlaybackSnapshot)`、`PlaybackEnded { session }`、`PlaybackFailed { session, path, reason }`、`PlaybackSeekCompleted { session, revision, request_id, position, succeeded }`、`TrayCommand`、`HotkeyPressed`、`HotkeyRegistrationFailed`、扫描进度/完成等。
- 关键事件走无界保底通道，进度类走有界通道；`PlaybackSnapshot` 带 `status/session/revision/position/volume`，UI 丢弃过期 revision。

播放状态机：

```text
Stopped ──Play──► Loading ──成功──► Playing ──Pause──► Paused ──Resume──► Playing
                    │                 │                    │
                    └──失败──► Error  ├──Seek──► Playing/Paused（保持原状态）
                                      └──自然结束或暂停时 sink 已空──► Stopped + Ended（每个 session 一次）
```

- 只有当前 session 的 `Pause/Resume/Seek` 会被接受；`Stop` 不产生 `Ended`。
- Seek 通过重建解码器 `skip_duration(position)` 实现，`position_offset` 只加一次。
- 设备失效 / 拔出：`recover()` 重建 `OutputStream + Sink` 后重试一次；仍失败进入 `Error` 并发失败事件。
- 播放计数：当前实现为「当前活动 session 首次进入 `Playing` 计一次」；目标口径见 §10（真实收听时长）。

---

## 4. 数据与持久化

### 4.1 SQLite

- 连接设置：`foreign_keys=ON`；数据库文件为 `library.db`，位于 `%LOCALAPPDATA%\sonvel`（目录回退规则见 §4.3 与 `base/config.rs`）。
- 迁移：`MIGRATIONS: &[Migration]`，只追加；每个迁移在独立事务内执行并写 `PRAGMA user_version`；`LATEST_VERSION = 6`。
  - v1：`tracks`（`id, path UNIQUE, title, artist, album, album_artist, genre, year, track_no, disc_no, duration_ms, bitrate_kbps, sample_rate_hz, channels, file_size, format, modified_at, added_at, last_played_at, play_count, favorite, rating`）+ 索引（artist/album/added_at/favorite）。
  - v2：`tracks_fts` FTS5 虚表（title/artist/album）并回填；**当前查询仍走 LIKE**，切换前需按大曲库压测。
  - v3：`title_pinyin` / `artist_pinyin` / `album_pinyin` 三列 + 索引（`apply_v3_pinyin_columns`，先查 `PRAGMA table_info`）。
  - v4：`last_position_ms`（断点续播）。
  - v5：`bit_depth`（有损为 `NULL`）。
  - v6：`playlists(id, name, tone, created_at)`、唯一索引 `name COLLATE NOCASE`、`playlist_tracks(playlist_id, track_id, position)` 组合主键 + 顺序索引；外键级联。
- 仓储约束：SQL 只能由 `infrastructure/db/*` 拼接（过滤/排序/分页来自枚举），调用方不能拼 SQL 片段；`TrackQuery` 上限 `MAX_LIMIT=10_000`；默认分页 limit 500。
- 端口：`upsert_batch`、`query`、`query_tracks_page`、`indexed_files_under`、`remove_missing_under`、`count`、`find`、`set_favorite`、`record_plays`、`save_position`、`resume_candidate`、`quality_tier`、`artists`、`albums`、`stats`、`title_index`、歌单 CRUD 与成员维护。
- 后续功能需追加迁移（v7+）：播放历史与统计聚合（`play_history` / 日 / 时段 / 汇总）、高潮点 `highlights`、歌单源与映射、重复忽略项、歌词来源 / 偏移、TTS 或远程缓存等；只追加，不改已发布 SQL。

### 4.2 配置

- `Config` 序列化为 TOML，写盘采用唯一临时文件 → `fs::rename` 原子替换 + 进程内 `SAVE_LOCK`；内容未变化不写盘；解析失败先备份 `config.toml.bad`。
- 现有字段：`version`（`CONFIG_VERSION=3`）、`theme_name`、`theme`、`font_scale`、`skin_preset`、`library_paths`、`auto_scan_on_startup`、`minimize_to_tray_on_close`、`launch_on_startup`、`app_hotkeys`、`global_hotkeys`、`lyrics_mode`、`lyric_active_color`、`lyric_inactive_color`、`lyrics_display_mode`。
- 目标（原型落地后）：新增 `accent`、`background_mode`、`window_material`、`sidebar_layout`、`footer_layout`、`eq`、`audio`、`lyric_*`、`song_card`、`data_dir_pending`、`home_modules` 等；旧字段只做兼容迁移，不直接删除语义。

### 4.3 日志与目录

- 日志目录：`%LOCALAPPDATA%\sonvel\logs\`，按天轮转、保留 7 天；降级 `.sonvel_data\logs` → 临时目录 `sonvel\logs`。
- 启动顺序：解析可写数据目录 → 初始化日志 → 加载 Config → 打开数据库并迁移 → 创建 Service → 托盘 → 热键 → 打开窗口 → 事件泵 →（可选）自动扫描。

---

## 5. 扫描与元数据

- 支持格式：`AudioFormat::DEFAULT_SUPPORTED` 9 项（MP3 / FLAC / M4A / OGG / WAV 等，具体枚举见 `domain/audio_format.rs`）；不打包解码器。
- 扫描流程：遍历根目录（`walkdir`，跳过隐藏文件）→ 生成候选 → 与索引比较（`reuse_if_unchanged`：非强制刷新 + 索引键存在 + mtime 与文件大小一致 → 直接复用）→ rayon 并行 `read_track` → 分批 `upsert_batch` → `remove_missing_under` 清理不可见记录。
- 完整性：根目录缺失 / 子目录不可读 / 取消扫描时只跳过对应范围，**不清理**已有记录，避免移动硬盘或网络共享离线误删。
- 元数据：`lofty` 读取标题（缺失用文件名兜底）、歌手、专辑、专辑歌手、流派、年份、曲目号、碟号、时长、码率、采样率、位深、声道；`pinyin_search_text` 生成「逐字全拼 + 连写 + 首字母」搜索串。
- 质量：`QualityTier` 与 `AudioFormat` 计算无损 / Hi-Res 徽章；位深参与 Hi-Res 判定。
- 搜索：`LIKE` 匹配标题/歌手/专辑与拼音列；多关键词分词；大小写不敏感、转义通配符；FTS5 为后续切换项。
- 目标扩展（尚未实现）：多根目录管理 UI、扫描选项（含子目录/排除短音频/优先文件夹封面/排除目录与格式）、艺术家归类规则、CUE 分轨（GBK/UTF-16 解析、虚拟曲目与播放边界）、文件监听（`ReadDirectoryChangesW` / `notify`）、标签写回（`lofty` + 备份/回滚）、批量重命名与撤销、重复歌曲扫描（歌名+歌手/时长≤3s/哈希/回收站）、外部工具（MusicTag / LDDC）。

---

## 6. 图片、歌词与播放队列

### 6.1 图片与封面

- 封面提取：优先文件夹封面 / 内嵌图（`image_loader.rs`，`lofty` 读 Picture）；缩放后返回 RGBA/RenderImage。
- 缓存上限（硬约束）：缩略图 64px、`MAX_THUMBNAILS=500`、并发 8、LRU；专辑 / 歌手卡片 256px；`now_playing` 封面 512px；**禁止缓存全尺寸封面**。
- 目标：封面取色（降采样后取主/辅色存入 `NowPlayingState`）、静态模糊背景（`image` 预模糊并缓存）、自定义背景图与歌手头像（`%LOCALAPPDATA%\sonvel\artists\`）；GPU 显存另计。

### 6.2 歌词

- 来源优先级：同名 `.lrc` 文件 → 内嵌标签（`ItemKey::Lyrics` / `UnsyncLyrics`）。
- 解码：UTF-8（去 BOM）→ GB18030 回退。
- 解析：`[mm:ss(.xx|.xxx|:xx)]` 多时间戳、`[offset:±ms]`、增强型逐字 `<mm:ss.xx>词`、同时间戳第二行作为翻译、`原文 / 翻译` 或拉丁-CJK 边界拆翻译；未知行忽略；末行补 5 秒尾长。
- 模型：`Lyrics { lines: Vec<LyricLine> }`，`LyricLine { start, end, words, translated_content }`，`LyricWord { start, end, text }`；纯逐行也转成「一个词覆盖整行」。
- 查找：`index_at(position)` / `word_index_at(line, position)` 用 `partition_point`；渲染层逐行/逐字高亮由 `LyricsView` 负责。
- 目标：多格式（ESLRC / YRC / QRC（如加密需解密）/ LYS / TTML）、罗马音、角色 / 对唱、歌词偏移（全局 / 单曲）、歌词样式设置、源码编辑与保存、歌词来源指定、高潮点、在线歌词搜索（后续阶段）。

### 6.3 播放队列

- 真实播放队列维护在 `UiState`：`play_queue`（上限 `MAX_PLAY_QUEUE=1000`），随机模式在入队时确定顺序；只截断当前曲目之前的部分。
- 队列展示顺序即实际播放顺序；顺序模式到队尾通过 `has_more_tracks` / `load_next_page` 续播。
- 目标（原型落地）：队列抽屉（348 宽）在沉浸页右下角保留队列图标入口；队列没有新增后端表。

---

## 7. 系统集成与窗口

- **自绘标题栏（`ui/window_style.rs`）**：接管 `WM_NCCALCSIZE` 让客户区铺满窗口；`WM_NCHITTEST` 自行实现 5 DIP 边缘缩放；响应式地同步 DWM 深色标题栏与主题；窗口按钮/拖动复用 `top_bar.rs::WindowControlArea`。改窗口消息时必须保持 GPUI 事件循环安全（禁止在 GPUI 持有 `App` 可变借用时同步派发 `WM_MOVE/WM_SIZE`，用 `window.defer`）。
- **GPUI 能力基线**（用于新原型）：DirectX GPU 渲染、`WindowBackgroundAppearance::{Opaque, Transparent, Blurred, MicaBackdrop, MicaAltBackdrop}`、`AnimationExt::with_animation`、`box_shadow`、`linear_gradient`、`canvas()`、`on_drag/on_drop`、`on_mouse_move`、`prompt_for_paths` / `prompt_for_new_path`、`TextSystem::add_fonts`、`uniform_list` / `virtual_list`；组件库提供 slider / chart / color_picker / resizable / table / tree / dialog / tooltip / notification / kbd / skeleton / shimmer。
- **托盘**：`tray-icon` 原生菜单：显示/隐藏主窗口、播放/暂停、上一首、下一首、退出；关闭窗口时按配置最小化到托盘（当前实现是 `minimize_window`，目标改为隐藏到托盘并可恢复）。不自绘托盘弹窗（原型未要求）。
- **全局快捷键**：`global-hotkey` 线程；默认仅 3 个：`Ctrl+Alt+Space`、`Ctrl+Alt+←`、`Ctrl+Alt+→`；保存前冲突预检；应用内热键与全局热键独立；系统媒体键作为可选功能。
- **开机自启**：写/删 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`（`winreg`），以注册表状态为准。
- **明确不做**：桌面歌词（悬浮透明窗、鼠标穿透、全屏/暂停隐藏、置顶守卫）、铃动窗（任务栏停靠/自由悬浮播放器）。不再添加相关窗口样式、定位逻辑、设置与快捷键。
- **后续可选**：SMTC / 任务栏缩略图按钮（需要 `windows` crate 或手写 COM）、单实例运行、文件关联、外部文件拖入窗口（Windows 平台层已有 `IDropTarget`，需确认应用层转发方式）。

---

## 8. 错误处理与安全边界

- Lint 禁止 `unwrap_used` / `expect_used` / `panic` / `print_stdout` 出现在生产代码（测试模块统一 `#![allow(...)]`）。错误用 `thiserror` 包装并转成中文用户提示；日志保留技术细节。
- 外部输入均视为不可信：歌词时间戳使用受检运算，防止 u64 溢出 panic；SQL 全部参数化；配置解析失败先备份；写文件使用临时文件 + 原子替换。
- 歌曲文件删除 / 移动、标签写回、批量重命名等破坏性操作必须二次确认、可撤销或进回收站；不得静默覆盖。
- 原型中引用的 LyciaMusic（AGPL-3.0）仅作**行为与功能研究参考**，不复制其代码、样式资产或截图；sonvel 保持 MIT。

---

## 9. 性能预算与基线

### 9.1 历史基线（2026-12-04，Release，323 首曲库，仅供参考）

- 启动约 19.3 MB、播放约 28.3 MB、满列表滚动峰值约 35.4 MB、搜索约 45.9 MB；治理前曾出现 Release 840 MB / Debug 411 MB 级异常，已关闭。
- 当前 warm 外壳与新原型尚未复测；**所有验收必须使用 Release 构建**，Debug 构建不能作为数据。

### 9.2 目标预算（采纳自原型性能建议）

| 场景 | 进程私有内存 | CPU（8C/16T 总占用） | 关键约束 |
|---|---|---|---|
| 冷启动、前台首页、未播放 | ≤ 60 MB | ≤ 1%（启动瞬间可短时 30–60%） | 首帧前铺主题底色，不读未用大图 |
| 前台默认播放（静态封面取色，无流光/频谱/旋转） | ≤ 100 MB | ≤ 3% | FLAC/MP3 解码 + 200 ms 进度 + 按需重绘 |
| 前台动效全开（旋转封面 + 逐字歌词 + 动态流光 + 频谱） | ≤ 130 MB | ≤ 8%（约 0.7–1.3 核） | 持续动画默认 30 fps；动态流光与频谱默认关闭；144 Hz 不得无上限重绘 |
| 最小化到托盘继续播放 | ≤ 90 MB | ≤ 1.5% | 窗口隐藏/失焦/遮挡时暂停所有定时动画与重绘 |
| 首次 / 全量扫描 1 万首（瞬时） | 峰值 ≤ 200 MB | 30–60%，20–60 秒 | 最多 8 线程且预留一半核心给 UI |
| 长时间使用 | 稳态不增长，缓存有上限 | 空闲 ≤ 1% | 禁止全尺寸封面缓存；歌词按需解析；连续播放 2 小时内存不持续增长 |

- GPU 显存另计：主窗口 1080p 约 60–150 MB、1440p 约 100–200 MB；核显共享显存计入系统内存。若做独立透明窗（切歌卡片可选）每窗约 +10–25 MB 显存与少量进程内存。
- 测量方法：Release、固定窗口尺寸与 DPI，任务管理器“内存 / GPU”列或每 200 ms 采样 `WorkingSet64` / `PrivateMemorySize64`；对比冷启动、稳态与峰值；记录测试曲库规模与音频格式。
- 影响成本的关键开关：显示器刷新率（144 Hz 需限帧）、窗口是否最小化/失焦、字体图集增长（长时间大量歌词汉字）、Hi-Res 解码、交叉淡化双解码、封面 / 模糊缓存大小。

---

## 10. 目标功能的技术落点（尚未实现）

| 能力 | 技术方案 | 数据 / 依赖影响 |
|---|---|---|
| 10 段均衡器 + 预设 | rodio `Source` 外挂 Biquad（每声道 10 段，±12 dB），`PlayerCommand::SetEqualizer` 热更新 | Config 存 bands/开关/预设；无新依赖 |
| 淡入淡出 / 交叉淡化 / 歌曲间隔 | Actor 预载下一首（`PrepareNext`）、双源混音 + 增益斜坡、延迟调度 | 改播放状态机，需回归 Session/Ended 测试 |
| ReplayGain / 声道平衡 | 读 `lofty` 标签的 TrackGain/Peak；增益源 + 软限幅；`downmix` 映射 | Config / 可选 DB 缓存；无新依赖 |
| 输出设备选择 / 独占 | `cpal` 枚举并重建输出；独占为高风险可选项（默认关） | 新依赖 `cpal` 或 windows-sys WASAPI；暂不默认实现 |
| 频谱可视化 | 输出链 tap 环形缓冲 + 手写 FFT → 30 fps `canvas()` / 柱条 | 默认关闭；仅可见时运行 |
| 多格式歌词 / TTML | 扩展 `infrastructure/lyrics.rs` 解析器与 `Lyrics` 模型（角色/翻译/罗马音） | 可选 `quick-xml`；QRC 可能需解密实现 |
| 歌词外观 / 偏移 / 编辑 | Config + 单曲覆盖表；弹窗编辑器；`.lrc` 写回或 `lofty` 写标签（带备份） | 新增配置与表；无新依赖 |
| 多目录 / 扫描选项 / 文件监听 | 扫描设置并入 Config；`ReadDirectoryChangesW` 后台线程 | 窗口扩展 FileSystem feature；表结构不破坏 |
| 艺术家归类 / CUE | 新解析器 + 迁移 v7 建 artists / track_artists 或 cue 字段；播放支持起点/终点 | 迁移与回填；无新依赖 |
| 标签编辑 / 歌手头像 / 批量重命名 / 重复歌曲 | `lofty` 写标签；`Command` 调外部工具；SHA-256 / CNG 哈希；`SHFileOperationW` 回收站 | 扩 windows-sys features 或自写哈希；删除双确认 |
| 播放历史 / 统计详情 / 导入导出 | 迁移 v7+：`play_history` + 日/时段/歌曲聚合；真实收听口径（full ≥ max(0.9×len, len−5s)，skip < min(0.5×len, 30s)） | 可选 `serde_json`（或手写 JSON）；`gpui-component chart` |
| 歌单导入 / 导出 / 源文件监听 | 解析 M3U/M3U8/TXT/CSV/JSON；路径或标题+歌手+专辑+时长容差匹配；`encoding_rs` | 迁存储歌单源；可选 `serde_json` / `notify` |
| 远程 WebDAV / 在线歌词 / 更新 | 独立阶段；HTTP + XML + 凭据保护（DPAPI/keyring），默认关闭 | 新依赖，需单独评审与精确锁定 |
| 动态背景 / 封面取色 / 静态模糊 | `image` 降采样取色与预模糊缓存 `RenderImage`；`WindowBackgroundAppearance` 窗口材质；动态流光用 canvas 圆层 30 fps | 无新依赖；默认关闭高耗选项 |

---

## 11. 技术红线速查

1. 不引入 WebView / Electron / Tauri；不默认引入 WASAPI 独占；不打包 FFmpeg。
2. 迁移只追加、事务内执行、写 `user_version`；不改已发布迁移。
3. PlayerActor 独占音频输出；Session / Revision 防串话；结束只推进一次；UI 不直接调 rodio。
4. 封面解码前缩放并限额；禁止全尺寸封面缓存；缩略图并发不超过 8。
5. 外部输入（歌词、歌单、CUE、标签）全程受检运算与编码回退；SQL 参数化。
6. 破坏性文件操作必须确认、可撤销或回收站；写标签 / 改文件要留回滚方案。
7. 最小化 / 失焦 / 遮挡时停止定时动画与重绘；持续动画 30 fps 上限。
8. 新增依赖、功能范围（尤其已明确不做的桌面歌词、铃动窗）变更必须同步文档并得到确认。
