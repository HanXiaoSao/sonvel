# sonvel

[![CI](https://github.com/HanXiaoSao/sonvel/actions/workflows/ci.yml/badge.svg)](https://github.com/HanXiaoSao/sonvel/actions/workflows/ci.yml)

一款使用 Rust 与 [gpui-kit](https://crates.io/crates/gpui-kit) 开发的 Windows 桌面本地音乐播放器。纯原生渲染，不使用 WebView / Electron / Tauri。

**当前版本 0.0.2**（2026-12-23 更新状态）。已完成 P0–P5 全部阶段、D1 歌词能力与 D2 真实播放队列、歌单持久化与歌单页（按原型），并完成多轮安全复审、技术债清理与 UI 分层重构；暖色 UI 重设计阶段 A 正在进行（A-1 外壳与 A-2 音乐库列表样式已落盘，待真实窗口验收）。

## 特性

### 曲库与搜索

- 扫描用户选择的音乐目录，建立本地曲库
- SQLite 管理曲目，`PRAGMA user_version` 版本化迁移，升级不删库、不丢数据；FTS5 索引已建但查询仍走 LIKE（见已知限制）
- 多关键词搜索，支持中文全拼 / 连写 / 首字母（「周杰伦」→ `zhou` / `jl` / `zjl`）
- 虚拟列表滚动加载，列表封面异步缩略图（64×64、LRU 500、最多 8 并发解码）；专辑 / 歌手卡片封面单独按 256px 解码
- 扫描完整性保护：目录不可读或扫描被取消时，不清理曲库记录，避免移动硬盘/NAS 离线误删
- 扫描互斥：启动扫描与手动扫描不会并发互删记录；扫描完成后列表自动刷新并保留当前搜索词

### 歌单

- 歌单持久化在 SQLite（迁移 v6：`playlists` + `playlist_tracks` 有序成员关系），数据模型对齐原型：名称、5 色主题色、按加入顺序的曲目
- 侧栏「歌单」分组：色点 + 名称 + 数量 + 更多操作（播放歌单 / 随机播放 / 重命名… / 添加到播放队列 / 删除歌单…），底部「新建歌单」
- 歌曲「更多操作」菜单含「添加到歌单…」子菜单：重复加入幂等并提示「已在歌单中」；歌单页曲目菜单含「从此歌单移除」
- 歌单详情页：主题色封面块 + 标题 + 播放 / 随机播放 / 重命名 / 删除、曲目数与总时长、页内「筛选歌单」输入框
- 新建 / 重命名校验：去首尾空白并折叠连续空格、≤32 字符、忽略大小写不允许同名；删除需勾选确认且不会删除曲库里的歌曲

### 播放

- 本地播放引擎：播放 / 暂停、上一首 / 下一首、进度拖动与音量调节
- 列表循环、单曲循环、随机播放；按播放顺序自动连播
- 快捷键调音量 / 进度时在窗口内浮出数值提示（仅在窗口聚焦时显示）
- 播放状态机：`Stopped / Loading / Playing / Paused / Error`
- 音频设备切换或拔出后自动重建输出流并重试一次
- 播放队列上限 1000 首：只截断当前曲目之前的部分，长时播放内存有界；三级查找保证队列越界点击与搜索过滤后重播都能正常播放
- 播放失败、扫描失败通过全局 toast 提示，失败原因中文化，不再只留终端日志

### 界面

- 深色 / 浅色暖色主题（暖黑 / 米白底色 + 橄榄绿 / 亮黄绿强调色，`Palette::for_mode` 单一下发），设置页即时切换并持久化
- **自绘标题栏**：客户区铺满窗口，无系统描边；单行 68px 顶栏（返回、页面名、品牌、窗口级居中搜索框、主题 / 设置 / 最小化 / 最大化 / 关闭）；拖动、双击最大化、Aero Snap 与窗口按钮沿用系统行为，边缘缩放自行接管
- 左侧固定 216px 导航栏：音乐库、专辑、艺术家、最近添加、统计，设置置底；无折叠按钮、无空壳入口
- 全界面矢量图标（Lucide），按钮统一带悬停底色与悬浮提示
- 音乐库页头：34px 粗体中文主标题 + 45px 英文衬线斜体副标题（探测本机 Georgia / Times New Roman，缺失时退回默认字体）
- 曲目列表：58px 行高、34px 小封面、行圆角 9px、1px 行分隔、固定表头；当前播放行 `accent-soft` 底色 + 波形图标，长文字截断
- 右侧「播放队列」抽屉（320px overlay + 遮罩）：显示真实播放队列（顺序 / 随机模式下均与实际播放顺序一致），支持点击切歌；顺序模式播到队尾会自动翻页续播
- 播放条（87px）：左侧封面与曲目信息、居中控制簇、右侧音量滑块；进度条贴顶，常态细线、悬浮变粗并可拖动，悬浮或拖动时浮出「当前 / 总时长」
- 音量滑块支持拖动与滚轮调节，悬浮时显示当前百分比
- 沉浸页全屏铺底，播放条原样悬浮在底部且可一键显隐；左上箭头退出、右上箭头返回主界面
- 歌词支持逐行 / 逐字切换，以及原文 / 双语 / 翻译三种显示；翻译取自带时间戳的第二行、`原文 / 翻译` 或同句「英文 + 中文」格式；右下角菜单可切换
- 列表当前播放行高亮，适配明暗主题对比度

### 系统与工程

- 应用内与全局双轨快捷键、系统托盘、配置持久化
- 全局快捷键默认只给三个（播放 / 暂停、上一首、下一首），其余留空由用户自行配置
- 全局快捷键保存前冲突预检，支持「清空全部全局快捷键」
- stdout + 按天轮转文件日志（保留 7 天），带线程信息与扫描 span
- GitHub Actions：fmt / clippy / check / test；依赖升级由人工执行 `cargo update`（已移除 Dependabot 配置）
- 工具链由 `rust-toolchain.toml` 锁定为 Rust 1.99.1，CI 使用同一版本；依赖全部用 `=` 精确锁定
- Release 构建启用 thin LTO、单 codegen 单元与符号剥离

## 技术栈

| 层 | 选型 |
|---|---|
| UI | gpui-kit（内含固定版本 GPUI） |
| 音频 | rodio + symphonia |
| 存储 | SQLite（bundled）+ FTS5 |
| 元数据 | lofty |
| 并发 | crossbeam-channel 双通道（关键事件无界保底 + 进度有界）+ 专用线程 Actor |
| 日志 | tracing + tracing-appender |

架构分四层：`domain`（实体与端口 trait）、`application`（用例编排）、`infrastructure`（SQLite / 扫描器 / rodio / 系统集成）、`ui`（GPUI 视图与状态）。依赖方向单向，领域层不依赖具体实现。

## 开发环境

- Rust **1.99.1**（由 `rust-toolchain.toml` 自动切换；`Cargo.toml` 的 MSRV 声明为 1.89，Edition 2024）
- Windows 与 Visual Studio C++ Build Tools（构建 GPUI 与 bundled SQLite）

## 常用命令

```powershell
cargo run                                  # 开发运行
cargo check --all-targets                  # 编译检查
cargo fmt --all --check                    # 格式检查
cargo clippy --all-targets -- -D warnings  # Lint
cargo test --all-targets                   # 测试（133 个，1 个默认 ignore）
cargo build --release                      # 发布构建
```

`player::tests::actor_starts_and_accepts_stop` 需要真实音频设备，默认 `#[ignore]`。

## 数据与日志

- 应用数据：`%LOCALAPPDATA%\sonvel`
- 日志：`%LOCALAPPDATA%\sonvel\logs\`，按天轮转、保留 7 天
- 降级路径：当前目录 `.sonvel_data\logs` → 临时目录 `sonvel\logs`
- 本机 `.sonvel_data` 等运行数据不会纳入版本控制

## 项目结构

```text
src/
  base/            配置、事件总线、ID、时间
  domain/          实体、值对象、端口 trait（TrackRepository / TrackScanner / AudioOutputPort）
  application/     曲库扫描编排、分页查询、正在播放详情
  infrastructure/  SQLite、扫描器、rodio 输出、系统托盘与全局热键、封面提取
  ui/              GPUI 视图、状态、主题、组件（app.rs 只做组合，播放编排在 playback.rs）
tests/             扫描与扫描完整性集成测试（迁移 / 搜索 / 队列测试位于 src 各模块内）
docs/              开发文档与协作规范
```

## 文档

- [开发文档](docs/DEVELOPMENT_GUIDE.md)：项目状态看板与下一步（第 0 节）、架构与线程模型、代码规范与红线、体检结论与优化路线（第 14 节）。**本文是唯一的状态与规范来源。**
- [Agent 复用地图](docs/AGENT_REUSE_MAP.md)：已有能力与封装速查，改代码前先查。
- [UI 重设计待办](docs/UI_REDESIGN_TODO.md)：暖色 UI 分阶段任务与验收清单。

## 已知限制与路线

- UI 暖色重设计阶段 A 进行中（详见 `docs/UI_REDESIGN_TODO.md`）：A-1 外壳、A-2 音乐库列表样式与歌单功能已落盘，真实窗口截图验收与阶段 B 尚未完成
- 歌词翻译（同时间戳第二行 / `原文 / 翻译`）已支持；在线歌词源、逐字动画尚未实现
- 播放条时间文本平时不显示，仅在悬浮进度条或快捷键调节时出现
- 桌面端无障碍标注未补齐（GPUI 提示部分元素缺少 accessibility node）
- 收藏页与心形收藏按决定不做；「最近添加」按播放历史过滤
- Windows SMTC、安装包与自动更新尚未接入
- 搜索当前为 `LIKE` 子串匹配；曲库达到数万首后需按第 14.2 节压测并选型 FTS5 trigram 或前缀索引
- 项目当前仅面向 Windows

## 开源许可

本项目按 MIT License 发布，详见 [LICENSE](LICENSE)。
