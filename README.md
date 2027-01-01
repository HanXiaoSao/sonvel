# sonvel

一款使用 Rust 与 [gpui-kit](https://crates.io/crates/gpui-kit) 开发的 Windows 桌面本地音乐播放器。纯原生渲染，不使用 WebView / Electron / Tauri。

> **当前状态（2026-12-23 代码收口，版本 0.0.2）**
> - 代码：P0–P5、D1 歌词、D2 播放队列、SQLite 歌单（v6）与暖色外壳 A-1/A-2 已落盘；`src/` 67 个 `.rs` 文件约 2.72 万行，133 个测试（1 个 `#[ignore]`）。
> - 原型：**UI 原型 v1 已定稿**，位于 `AppUI/`（10 个 HTML 页面 + 设计规范 `AppUI/spec.html`）。本版原型是下一阶段 UI 与技术重写的唯一视觉/交互依据。
> - 本文档与 `docs/` 已按新原型和最新决策重写；**原型中的新界面与新功能正在分阶段写入 `src/`**（首刀 A1/A2 基础切片已落盘：Ink / Paper 令牌、基础字阶、52 高标题栏、236 侧栏、88 高播放底栏与单按钮模式文案），其余见 [UI_REDESIGN_TODO.md](docs/UI_REDESIGN_TODO.md)。

## 原型与规范

- **交互原型**：直接双击 `AppUI/index.html` 查看（离线可用，图标内联在 `AppUI/icons.js`）。
  - `AppUI/index.html` — 首页「发现音乐」
  - `AppUI/library.html` — 资料库（专辑 / 歌手 / 流派 / 文件夹）
  - `AppUI/album.html` — 专辑详情（支持 `?title=&artist=&glyph=&art=&year=` 参数）
  - `AppUI/artist.html` — 歌手详情（支持 `?name=&glyph=&art=&count=`）
  - `AppUI/genre.html` — 流派详情（支持 `?name=&glyph=&art=&count=&artists=`）
  - `AppUI/folder.html` — 文件夹详情（支持 `?name=&path=&count=&size=&scan=`）
  - `AppUI/playlist.html` — 歌单详情 + 导入外部歌单弹窗
  - `AppUI/now-playing.html` — 沉浸播放页
  - `AppUI/settings.html` — 设置（13 个分区）
  - `AppUI/spec.html` — 设计规范（令牌 / 布局 / 组件 / 动效 / GPUI 映射 / 功能覆盖 / 性能预算）
- **文档**：
  - [docs/DEVELOPMENT_GUIDE.md](docs/DEVELOPMENT_GUIDE.md) — 开发规范（状态、红线、协作、验证、路线图）
  - [docs/TECH_SPEC.md](docs/TECH_SPEC.md) — 技术规范（分层、线程、数据库、音频、扫描、歌词、系统集成）
  - [docs/UI_SPEC.md](docs/UI_SPEC.md) — UI 规范（令牌、布局、页面、组件、动效、交互约定）
  - [docs/UI_REDESIGN_TODO.md](docs/UI_REDESIGN_TODO.md) — 原型落地待办与验收清单
  - [docs/AGENT_REUSE_MAP.md](docs/AGENT_REUSE_MAP.md) — 代码复用地图

## 本版原型确定的决策

| 决策 | 说明 |
|---|---|
| 视觉方向 | 深色 `Ink`（默认）与浅色 `Paper` 双主题；青柠主强调 `#D6F26B` / 浅色 `#5F8F0F`；只使用线性渐变、纯色半透明层、圆角、`box_shadow`、2D 变换、透明度与常规动画 |
| 播放模式 | 顺序循环 / 单曲循环 / 随机播放收拢为播放栏与沉浸页的**单个循环按钮**，依次切换，不单独显示随机按钮 |
| 沉浸页 | 默认「专辑 + 歌词」左右两栏对齐；另有「仅显示封面」与「仅显示歌词」；顶栏仅保留全屏；布局切换、封面旋转、歌词样式与队列统一收进右下角图标与设置列表 |
| 设置 | 13 个分区：常规、外观、界面与导航、播放底栏、切歌卡片、音频输出、均衡器、快捷键、本地音乐库、扫描与归类、工具箱、远程与网络、关于 |
| 首页与导航 | 首页标题为「发现音乐」，不使用问候语；最近播放相关入口移除（如后续恢复，纳入「设置 › 界面与导航」显隐开关） |
| 明确不做 | **桌面歌词**（悬浮歌词窗、锁定穿透、相关样式与快捷键）与**铃动窗**（任务栏播放器、停靠与自由悬浮）；设置、快捷键与文档中已全部移除 |
| 性能预算 | Release 构建 8 核 16 线程、1080p–1440p：默认前台播放进程内存 ≤ 100 MB、CPU ≤ 3%；动效全开 ≤ 130 MB、CPU ≤ 8%；最小化托盘 ≤ 90 MB、CPU ≤ 1.5%；持续动画默认 30 fps 并在隐藏/失焦时暂停；详见 `AppUI/spec.html` §12 与 `docs/UI_SPEC.md` |

## 当前代码已具备的能力（0.0.2）

### 曲库与搜索

- 扫描音乐目录建立本地曲库；SQLite `PRAGMA user_version` 版本化迁移（v1–v6），不删库、不丢数据
- 增量扫描：未变文件按 mtime + 大小复用元数据；最多 8 个并行解析线程并预留一半核心给 UI
- 多关键词搜索：标题 / 歌手 / 专辑，支持中文全拼、连写与首字母；FTS5 表已建，当前查询仍走 LIKE
- 虚拟列表加载；缩略图异步解码（64×64、LRU 500、最多 8 并发），专辑 / 歌手封面按 256px 解码；大图封面 512px
- 扫描完整性保护：目录不可读或扫描取消时不清理曲库记录；启动扫描与手动扫描互斥

### 歌单

- SQLite 持久化（v6：`playlists` + `playlist_tracks`）；名称、5 色主题色、按加入顺序的曲目
- 侧栏歌单分组、歌单详情页、新建 / 重命名 / 删除确认、曲目菜单「添加到歌单…」子菜单、歌单内筛选与移除
- 名称校验：去首尾空白并折叠连续空格、≤32 字符、忽略大小写不允许同名

### 播放

- 本地播放：播放 / 暂停、上一首 / 下一首、进度拖动、音量；列表循环、单曲循环、随机播放
- 播放状态机 `Stopped / Loading / Playing / Paused / Error`；Session / Revision 竞态防护；自然结束只推进一次
- 音频设备切换或拔出后自动重建输出流并重试一次；断点续播进度与真实收听口径待按技术规范升级
- 播放队列上限 1000 首，只截断当前曲目之前的部分，长时播放内存有界
- 失败原因中文化并通过全局 Toast 提示

### 歌词与界面

- 歌词：同名 `.lrc` 优先，支持内嵌标签（USLT / SYNCED / VORBIS LYRICS）；解析逐行、增强型逐字、偏移、双语翻译（同时间戳第二行 / `原文 / 翻译` / 拉丁-CJK 拼接）；GBK 回退 GB18030
- 沉浸页：全屏铺底、播放条悬浮可显隐、歌词逐行 / 逐字切换、原文 / 双语 / 翻译三种模式；点击歌词跳转、手动滚动暂停 2.5 秒
- 深色 / 浅色暖色主题（旧 A-1/A-2 外壳）、自绘标题栏、固定 216px 侧栏、右侧播放队列抽屉、命令面板、专辑 / 歌手网格、基础统计页（6 张概览卡）
- 应用内 + 全局快捷键（冲突预检）、系统托盘、开机自启、配置持久化、Toast / OSD

### 系统与工程

- SQLite（bundled）+ FTS5；`lofty` 读取标签与封面；`image` 解码；`rayon` 并行扫描；`crossbeam-channel` + 专用线程 Actor
- stdout + 按天轮转文件日志（保留 7 天）；`dev.ps1` 串联 fmt → clippy → check → test
- 依赖全部 `=` 精确锁定；工具链锁定 Rust 1.99.1（MSRV 声明 1.89，Edition 2024）

## 原型已定义、代码尚未实现的能力

> 以下均为 `AppUI/` 原型与规范中的目标，落地前代码里**没有**这些实现，不要在文档或评审中当作现有能力。

- 新设计系统（`Ink / Paper` 令牌、新字体字阶、新几何、新组件样式、浅色深色切换、强调色选择、背景模式）
- 首页改版、资料库四视图（专辑 / 歌手 / 流派 / 文件夹）、歌单详情 Hero 与导入 / 同步弹窗
- 沉浸页新布局（默认双栏、仅封面、仅歌词）、右下角设置列表（布局 / 旋转 / 歌词样式）与队列图标
- 单按钮播放模式切换、播放底栏自定义、切歌卡片、界面与导航自定义、设置 13 分区完整页面
- 10 段均衡器、输出设备选择、淡入淡出 / 交叉淡化 / 歌曲间隔、ReplayGain、声道平衡、频谱可视化
- 多格式歌词（ESLRC / YRC / QRC / LYS / TTML）、歌词字体导入、歌词偏移 / 编辑 / 来源、高潮点标记
- 多音乐目录、扫描选项、艺术家归类规则、CUE 分轨、标签编辑、歌手头像、批量重命名、重复歌曲清理、文件监控
- 收藏页、流派 / 文件夹页、统计详情与导入导出、外部歌单导入与源文件同步
- 远程 WebDAV、在线歌词、更新检查等后续阶段（默认关闭，原型仅占位）

**明确不做**：桌面歌词、铃动窗（任务栏播放器）、Electron / Tauri / WebView、WASAPI 独占（默认关闭，作为后期可选项）。

## 技术栈

| 层 | 选型 |
|---|---|
| UI | gpui-kit 0.11（内含 GPUI 与 gpui-component；DirectX 渲染，无 WebView） |
| 音频 | rodio 0.21 + symphonia（symphonia 后端；不引入 FFmpeg） |
| 存储 | SQLite（rusqlite bundled）+ FTS5 |
| 元数据 | lofty 0.25 |
| 图像 | image 0.25（解码前缩放） |
| 文本 | encoding_rs（GB18030 回退）、pinyin（搜索索引） |
| 并发 | crossbeam-channel 双通道 + 专用线程 Actor；rayon 并行扫描 |
| 系统 | windows-sys（窗口消息 / DWM / GDI）、tray-icon、global-hotkey、winreg、raw-window-handle |
| 日志 | tracing + tracing-appender |

## 开发环境与命令

Rust 1.99.1（`rust-toolchain.toml` 锁定；Cargo.toml MSRV 1.89，Edition 2024）与 Visual Studio C++ Build Tools。

```powershell
cargo run                                  # 开发运行（由项目负责人执行）
cargo check --all-targets                  # 编译检查
cargo fmt --all --check                    # 格式检查
cargo clippy --all-targets -- -D warnings  # Lint
cargo test --all-targets                   # 测试（133 个，1 个默认 ignore）
cargo build --release                      # 发布构建（性能验收必须用 Release）
```

`player::tests::actor_starts_and_accepts_stop` 需要真实音频设备，默认 `#[ignore]`。按 `docs/DEVELOPMENT_GUIDE.md`：AI 助手只运行 fmt / clippy / check，`cargo run`、真实窗口验收与测试由项目负责人执行。

## 数据与日志

- 应用数据：`%LOCALAPPDATA%\sonvel`
- 日志：`%LOCALAPPDATA%\sonvel\logs\`，按天轮转、保留 7 天
- 降级路径：当前目录 `.sonvel_data\logs` → 临时目录 `sonvel\logs`
- 原型文件：`AppUI/`（不参与编译打包；`icons.svg` 为源文件，`icons.js` 为内联雪碧图）

## 项目结构

```text
src/
  base/            配置、事件总线、ID、时间
  domain/          实体、值对象、端口 trait（TrackRepository / TrackScanner / AudioOutputPort）
  application/     曲库扫描编排、分页查询、歌单、正在播放详情
  infrastructure/  SQLite、扫描器、rodio 输出、系统托盘 / 全局热键 / 自启、封面提取、歌词解析
  ui/              GPUI 视图、状态、主题、组件（app.rs 只做组合，播放编排在 playback.rs）
tests/             扫描与扫描完整性集成测试
docs/              开发规范、技术规范、UI 规范、落地待办、复用地图
AppUI/             HTML 交互原型与设计规范（不参与编译）
```

## 已知限制与下一步

- 代码 UI 处于迁移中：首刀 A1/A2 基础切片（Ink / Paper 令牌、字阶、52 高标题栏、236 侧栏、88 高底栏与单按钮模式文案）已落盘，其余页面与新功能仍待按 `AppUI/` 原型实现；落地顺序见 `docs/UI_REDESIGN_TODO.md`。
- 收藏页与心形按钮在代码中已按旧决定移除；新原型重新包含收藏入口与按钮，是否恢复需按落地清单确认（数据层 `favorite` 列与 `set_favorite` 仍在）。
- 歌词翻译仅支持歌词文件内已有译文；在线歌词源、逐字动画与多格式解析尚未实现。
- Windows SMTC、安装包与自动更新、远程 WebDAV 尚未接入。
- 性能基线（`docs/TECH_SPEC.md` §9）为 12-04 历史数据，新外壳需按性能预算复测。

## 开源许可

本项目按 MIT License 发布，详见 [LICENSE](LICENSE)。
