# 本地音乐播放器 — 项目开发文档

> **文档约定**：本文是活文档；每次确认项目状态后，覆盖为最新完整版本，不保留旧版本文件。文末「变更记录」只保留一行摘要。  
> **当前状态**：P0 / P1 与 P1.3 已完成：真实曲库虚拟列表、设置页目录选择与扫描、FTS5 搜索均已接通。下一步：创建公开 GitHub 仓库，目标版本 `0.0.1`，准备全量开源。  
> **版本说明**：当前 `Cargo.toml` 仍为 `0.1.0`；版本号调整到 `0.0.1` 属于下一步发布准备，本次尚未修改。  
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
- 下一步计划创建新的公开 GitHub 仓库，公开全部项目源代码，首个公开版本目标为 `0.0.1`。
- 上传前确认项目许可证并添加 `LICENSE`；同时检查 README、依赖许可证、`.gitignore`、凭据、个人路径和其他不应公开的内容。
- 当前发布许可证及仓库创建尚未执行，不代表已经完成开源发布。

---

## 3. 已确认决策

| 编号 | 决策 | 说明 |
|---|---|---|
| D-01 | 技术栈 Rust + gpui-kit | 不使用 Electron / Tauri / WinUI / PySide6 / iced / egui |
| D-02 | 暗色固定为默认 | 不做亮色自动跟随；预留皮肤框架 |
| D-03 | 皮肤可自定义 | 用户可配置列表背景与控件类型 |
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
- 跨线程通信统一通过 `AppEvent`；UI 在主线程消费事件并通知相关 Entity。
- `render()` 只读取状态并生成视图；不得执行 IO 或进行耗时查询。

### 4.2 当前目录职责

```text
src/
  lib.rs
  base/            id.rs  time.rs  config.rs  bus.rs
  domain/          audio_format.rs  error.rs  ports.rs  track.rs (TrackSummary)
  application/     library.rs (分页查询、扫描编排、死链清理)
  infrastructure/  db/(connection, migrations, track_repo)
                  scanner/(mod, tag_reader)
  ui/              app.rs  context.rs (ThemeTokens)  state.rs  actions.rs
                  components/(search_box, progress_bar, settings_view, sidebar, track_list...)
  main.rs          读配置、装配服务、开窗
```

### 4.3 状态管理原则

1. `UiContext` 只在 `app.rs` 顶层组合使用；子组件接收具体 props、tokens 与回调。
2. 未来 `PlayerActor` 是播放状态的单一事实来源。`UiState` 暂存 `current_track_id` / `playback_snapshot`，通过受控方法更新。
3. UI 消费循环每帧最多处理 64 条事件（`MAX_EVENTS_PER_FRAME`）。
4. 曲库状态保存在 `UiState`；查询由后台执行器调用 `LibraryService`，旧查询以 generation 校验丢弃。

---

## 5. 已实现功能与核心设计

### 5.1 事件总线与并发

- `AppEvent` 是跨线程通知通道；后台任务不直接访问 UI。
- `Throttled` 用于发送侧节流高频事件；扫描进度目标为 10Hz。
- 不引入 tokio；后台工作使用 GPUI 后台执行器或专用线程，避免阻塞 UI executor。

### 5.2 配置与数据目录

- 配置读取失败时备份损坏文件为 `.bad`；配置写入采用临时文件与重命名。
- 数据目录按 `%LOCALAPPDATA%\\sonvel` → Roaming → Documents → 当前目录 `.sonvel_data` 降级。
- 创建目录失败时记录原因并尝试下一路径；全部失败时返回明确错误，不 panic、不要求管理员权限。
- SQLite 打开现存数据库遇到只读或权限错误时，尝试清理 `-wal` / `-shm` 后最多重试一次。
- 曾遇到本机用户目录 ACL 拒绝访问；回退到项目目录成功。回退日志不等于程序启动失败，不得通过提权或更改 ACL 处理。

### 5.3 数据库、曲库与搜索

- `TrackSummary` 只含列表所需字段，不包含封面或路径。
- Repository 支持 `query_tracks_page(offset, limit, search_query)`，每批最多取所需页数据，不做全表加载。
- UI 使用 GPUI `uniform_list` 虚拟化可见行；接近已加载末尾时按 50 首一批追加，实现滚动加载而非上一页/下一页按钮。
- 列表使用数据库总数和分页结果控制加载；搜索结果通过短页/空页确定结束。
- FTS5 索引由 Repository 的 `sync_fts` 在写事务中同步，不使用触发器。
- 关键词查询使用 `tracks_fts MATCH ?` 和参数绑定；用户输入转义为词组，避免 FTS 运算符意外改变查询语义，也不拼接 SQL。
- 扫描完成后使用 `seen_paths` 与 `remove_missing_under` 清理死链；路径须经 `Path::starts_with` 边界校验，禁止误删扫描根目录外或兄弟目录数据。

### 5.4 UI 性能与交互

- `ProgressBarState` 是最小 Entity，只保存进度值和拖动状态；时间文本与进度条分离。
- `SearchBoxState` 是独立 Entity，输入后防抖 150ms，再调用 `UiState::apply_search`。
- `apply_search` 清空旧结果并重置分页；后续分页延续当前关键词。generation 校验避免旧页覆盖新查询或扫描结果。
- 设置页从系统目录选择器接收音乐目录，将路径保存到 Config；扫描只对当前选定目录调用 `LibraryService`。
- 扫描在后台执行；按钮显示扫描状态并防止重复启动。完成后刷新曲库分页。
- 空曲库有“音乐库为空”引导；搜索无结果显示对应关键词提示。
- 主题通过 `Copy` 类型 `ThemeTokens` 下发；颜色、字号、圆角不得在组件中裸取主题或硬编码颜色。

---

## 6. 代码规范

### 6.0 工程原则（D-10）

- **可扩展性**：依赖倒置、接口先行；模块边界清晰。
- **稳定性**：错误显式传播；库代码禁止 `unwrap` / `expect` / `panic`；后台资源与状态流转有界、可恢复。
- **可维护性**：View 不承担业务逻辑；避免临时补丁和重复样式。
- **工程纪律**：统一命名、`tracing` 日志、测试与 CI；跨层调用或依赖变更说明理由。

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

- `Cargo.toml` 直接依赖使用 `=` 精确锁定版本。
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

- `tracks` 保存唯一文件路径、标题、艺人、专辑、时长及扫描/播放元数据；不存封面 BLOB。
- 列表查询使用精简 `TrackSummary`，不加载封面和路径字段。
- Tier 1 目标格式由 symphonia 覆盖 MP3 / M4A / FLAC / OGG / WAV。
- Tier 2 格式通过可选 feature 扩展；不打包 FFmpeg。
- WASAPI 独占输出暂不实现，接口预留于领域层。

---

## 9. 依赖引入准则

1. 依赖许可证优先 MIT / Apache-2.0 / BSD；不引入 GPL / AGPL 依赖。
2. 依赖必须精确锁定版本，优先选择持续维护且稳定的项目。
3. 评估体积与性能增量；显著变化须说明理由。
4. 禁用 tokio；确需使用时必须隔离在独立 actor/线程并验证 UI 帧率。
5. 每次新增依赖须在变更记录说明用途与理由。
6. Windows API 优先使用 GPUI 平台抽象；如引入 `windows` crate，限定 `cfg(windows)` 并只开启必要 feature。P2 收尾使用 `cargo bloat` 记录增量，守住 50MB 目标。
7. 不以管理员权限、提权依赖或修改系统 ACL 绕过路径和权限问题。
8. 创建公开仓库前核对直接与传递依赖许可证，并明确项目自身许可证。

---

## 10. 落地阶段与下一步

- **P0 / P1（已完成）**：项目骨架、SQLite 迁移、扫描器、应用服务、事件总线、主题框架、UI 状态重构、数据库加固与性能隔离。
- **P1.3（已完成）**：真实曲库查询、50 首按需加载、GPUI `uniform_list` 虚拟列表、设置页目录选择与扫描、FTS5 搜索与空状态反馈。
- **下一步（待用户继续）**：新建公开 GitHub 仓库；准备全量开源内容；确认许可证；将应用发布版本设为 `0.0.1`。当前 manifest 仍为 `0.1.0`，尚未调整。
- **P2**：rodio 播放引擎（`PlayerActor`）、播放条真实状态、系统托盘和媒体键。
- **P3**：动态主题色、歌词解析底层（内嵌与 LRC）、统计服务。
- **P4**：桌面歌词独立浮窗、UI 动画、皮肤可视化、性能验收。

---

## 11. 性能验收基线

以下为待正式测量项目；记录目标值、实测值、设备、构建配置和数据规模。

1. **冷启动时间**：进程启动至首帧渲染完成。
2. **万首滚动帧率**：使用 1 万首数据，记录帧时间与 CPU 峰值。
3. **万首扫描耗时**：从开始扫描到完成事件的总时长。
4. **播放 CPU 占用**：连续播放 5 分钟的 CPU 均值。
5. 用户报告实机扫描 323 首成功；这是功能验证反馈，不是性能基线数据。
6. 性能比较使用同一普通用户权限、同一设备、同一构建配置和相同数据；记录 p50 / p95，不以单次结果作为回归结论。

---

## 12. 踩坑与待办

1. **权限问题不应通过提权解决**：用户目录或项目目录 ACL 可能导致 os error 5。应用按用户级路径降级；AI 不得擅自提权或更改 ACL。回退成功时的拒绝访问日志是环境诊断信息。
2. **DXGI 调试层不是渲染必需项**：Windows 缺少 Graphics Tools 时，GPUI 开发构建的可选 debug-interface 探测可能报告 `0x887A002D`；开发 profile 已对 GPUI Windows crate 关闭该探测。
3. **FTS5 不使用触发器**：索引写入统一在 Repository 层同步，为未来分词扩展留出空间。
4. **避免无边界重构**：主题字段保持原名；组件按小步迁移；先满足确定需求，不因追求抽象完美扩大范围。
5. **GitHub 发布尚未执行**：创建前完成许可证确认、仓库内容/敏感信息检查、版本号 `0.0.1` 对齐与 README 准备。

---

## 13. 变更记录

- 2026-12-02：覆盖更新至 P1.3 完成状态，记录真实曲库、目录选择、扫描、FTS5 搜索及下一步公开 GitHub 仓库与 `0.0.1` 发布准备。
