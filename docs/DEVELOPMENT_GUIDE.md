# sonvel 开发指南（开发规范 · 状态索引）

> 本文是 sonvel 的**开发规范与状态入口**：项目定位、强制协作方式、代码红线、决策记录、验证与文档维护。
> 技术规范见 [TECH_SPEC.md](TECH_SPEC.md)，UI 规范见 [UI_SPEC.md](UI_SPEC.md)，落地计划见 [UI_REDESIGN_TODO.md](UI_REDESIGN_TODO.md)，代码复用地图见 [AGENT_REUSE_MAP.md](AGENT_REUSE_MAP.md)。
> 最近更新：**2027-01-01**（AppUI 原型 v1 定稿、全部项目文档重写；`src/` 代码仍为 2026-12-23 收口状态）。

---

## 0. 项目状态

- 版本：`sonvel 0.0.2`；平台：Windows；语言/工具链：Rust Edition 2024，MSRV 1.89，`rust-toolchain.toml` 锁定 1.99.1。
- 代码规模（2026-12-23 收口，2027-01-01 新增 2 个仓储测试）：`src/` 67 个 `.rs` 文件；`tests/` 2 个集成测试文件 386 行；`#[test]` / `#[gpui_kit::test]` 共 **135 个**（1 个 `#[ignore]`：`player::tests::actor_starts_and_accepts_stop`，需要真实音频设备）。
- 已落盘能力：曲库扫描（增量 / 半核并行）、SQLite v6（曲目、拼音、FTS5 建表、续播列、歌单）、播放引擎与 Session/Revision 竞态防护、队列、LRC / 增强 LRC / 内嵌歌词与翻译、基础沉浸页、专辑 / 歌手网格、旧暖色外壳 A-1/A-2、快捷键、托盘、开机自启、配置、日志。
- 原型状态：**UI 原型 v1 已定稿**（`AppUI/`），包含 10 个 HTML 页面（首页、资料库、专辑 / 歌手 / 流派 / 文件夹详情、歌单、沉浸页、设置、设计规范）与 `AppUI/spec.html` 设计规范；本版原型已按最新要求删改：
  - 删除首页问候语，标题改为「发现音乐」；最近播放相关入口移除；
  - **明确不做桌面歌词与铃动窗**（设置分区、快捷键、播放页入口与文档说明全部移除）；
  - 播放栏 / 沉浸页改为**单个模式按钮**（顺序循环 → 单曲循环 → 随机播放）；
  - 沉浸页默认「专辑 + 歌词」两栏对齐，另有「仅显示封面」与新增「仅显示歌词」；顶栏仅保留全屏，歌词样式 / 布局 / 封面旋转 / 队列统一收进右下角队列图标与设置列表；
  - 设置分区由 15 调整为 **13**：常规、外观、界面与导航、播放底栏、切歌卡片、音频输出、均衡器、快捷键、本地音乐库、扫描与归类、工具箱、远程与网络、关于。
- **代码与原型差距**：新 API 原型中的新界面、新功能与性能预算尚未写入 `src/`；按 `UI_REDESIGN_TODO.md` 分阶段落地。文档中标注「目标 / 待实现」的内容不得当作现有能力。

### 0.1 下一步（按顺序）

1. **原型复核**：项目负责人审阅 `AppUI/` 10 个页面与 `spec.html`，确认后冻结为 v1。若有改动先改原型与规范，再动代码。
2. **阶段 A：设计系统与新外壳**：令牌（Ink/Paper + 强调色）、标题栏 52、侧栏 236（可调）、底栏 88、页面容器、按钮 / 输入 / 胶囊 / 徽章 / 浮层 / 弹窗基础组件；替换旧暖色 A-1/A-2 视觉常量。
3. **阶段 B：页面落地**：首页、资料库四视图与专辑 / 歌手 / 流派 / 文件夹详情页、歌单详情 + 导入弹窗、沉浸页（三种布局 + 右下角设置列表 + 单按钮模式）、设置 13 分区骨架。
4. **阶段 C：功能对接**：单按钮模式切换、界面与导航自定义、播放底栏自定义、切歌卡片、均衡器 / 淡化 / 间隔 / ReplayGain / 声道、歌词样式 / 多格式 / 偏移、统计升级与真实收听口径。
5. **阶段 D：曲库与工具**：多目录与扫描选项、艺术家归类、CUE、标签编辑、歌手头像、批量重命名、重复歌曲、文件监控、外部歌单导入同步、收藏 / 流派 / 文件夹页面。
6. **阶段 E：后续可选**：输出设备枚举（`cpal`）、频谱（默认关闭）、WebDAV / 在线歌词 / 更新检查（独立评审，需要新增依赖）。
7. **文档与验收同步**：每完成一个切片，同步 `UI_SPEC.md` / `TECH_SPEC.md` / `UI_REDESIGN_TODO.md` 的勾选与实测数据；性能验收按 Release 构建执行。

---

## 1. 协作方式（强制）

### 1.1 命令边界

| 角色 | 可执行 |
|---|---|
| AI 助手 | `cargo fmt --all --check`、`cargo clippy --all-targets -- -D warnings`、`cargo check --all-targets`；**默认不运行 `cargo test`**；不得启动应用 / 真实窗口；不得创建临时工程或副本 |
| 项目负责人（用户） | `cargo run`、`cargo build` / `--release`、`cargo test --all-targets`、真实窗口验证、`dev.ps1`、性能采样与截图 |

- 原型阶段：允许在 `AppUI/` 内修改 HTML/CSS/JS 与本地静态服务器预览；预览用途的临时服务器在验证后关闭，不提交临时产物。
- **禁止提权**：严禁 `sudo` / `runas` / 管理员权限；遇到权限错误（如 os error 5）立即停止并汇报。
- 不建临时工程、验证工程或 sandbox 副本；验证代码只写进正式项目。
- **一次只做用户确认的一项任务**（或一个明确切片），列出文件范围；完成后停止并回执；不擅自改范围外文件或顺带重构。
- 解决不了的问题如实说明，不报告未运行的测试或未验证的结论。

### 1.2 任务回执四段

1. 修改文件（路径）
2. 核心改动（签名 / 结构体 / 迁移，不贴大段代码）
3. 验证结果（fmt / clippy / check；若用户要求跑过 test 则附结果）
4. 等待确认（下一步建议 / 待决策项）

### 1.3 依赖与版本管理

- 所有依赖保持 `=` 精确锁定；`rust-toolchain.toml` 锁 1.99.1；升级须人工执行 `cargo update` 并单独验证。
- 新增依赖必须经用户确认，并在回执中说明许可证、体积、性能与替代方案；详见 §5。
- 不提交 `target/`、`.sonvel_data/`、`dev.log` 等运行产物；`.gitattributes` 锁 LF。

---

## 2. 硬约束与代码红线

1. **技术栈**：纯 Rust + gpui-kit + rodio + SQLite；禁止 Electron / Tauri / WebView / WebGL shader 注入；不打包 FFmpeg；WASAPI 独占仅保留为默认关闭的进阶项。
2. **明确不做**：桌面歌词（悬浮歌词窗、鼠标穿透、锁定按钮、桌面歌词样式与快捷键）与铃动窗（任务栏停靠播放器、自由悬浮、迷你控制）；任何切片都不得重新引入相关入口、窗口样式、定位逻辑或设置项。
3. **架构边界**：`ui → application → domain ← infrastructure` 单向；UI 不读 SQLite、不直接调 rodio、不读 `AppEvent` 以外的异步结果；后台线程不持有 `Entity` / `Window`；跨线程只走 `base::bus` 与 `PlayerCommand`。
4. **颜色与几何集中**：颜色只来自 `Palette` / `ThemeTokens`（新规范：`Ink / Paper` + 强调色令牌），组件不写死十六进制或裸色；几何常量集中在 `ui/theme.rs` / 布局常量 / 原型规范；绘制与命中共用同一几何函数。
5. **业务状态唯一**：播放、队列、导航、搜索、歌单弹层状态归 `UiState`；播放命令只能通过 `ui/playback.rs` 发送；组件只做渲染与回调。
6. **播放引擎红线**：PlayerActor 独占音频输出；命令 50 ms 超时；Session / Revision 防串话；每个 session 只发一次 `Ended`；旧路径失败不得污染新 Loading；改播放状态机必须补 / 回归 actor 与 UI 播放测试。
7. **内存与性能红线**：图片解码前缩放（缩略图 64 / 卡片 256 / 大图 512），禁止缓存全尺寸封面；缩略图 LRU 500、并发 8；列表虚拟化；搜索防抖 150 ms；事件每帧上限 64；进度通道有界可丢、关键事件无界不错序；最小化 / 失焦 / 遮挡时停止定时动画与重绘；持续动画 30 fps 上限。
8. **数据安全**：迁移只追加并在事务内写 `user_version`；SQL 仅由仓储层拼接并全部参数化；外部输入（歌词、歌单、CUE、标签）用受检运算与编码回退；配置写盘用临时文件 + rename；删除 / 移动 / 写标签等破坏性操作必须二次确认、可撤销或进回收站。
9. **工程安全**：生产代码禁用 `unwrap` / `expect` / `panic` / `print_stdout`（clippy deny；测试模块局部 allow）；错误用 `thiserror`，日志用 `tracing`；不用 `window.blur` 释放焦点；详情见技术规范与复用地图。
10. **文档与美术资产**：不新建第二份平行规范；改动架构 / 数据 / UI 时必须同步对应规范；参考竞品 LyciaMusic（AGPL-3.0）只做行为研究，不复制代码与视觉资产。

---

## 3. 关键决策记录

| 编号 | 决策 | 状态 / 说明 |
|---|---|---|
| D-01 | Rust + gpui-kit 纯原生 | 已有；不用 WebView / Electron / Tauri |
| D-02 | 主题 | 已有 Dark/Light 手动切换并持久化；新原型重命名为深色 `Ink` / 浅色 `Paper`（默认深色），不做自动跟随系统 |
| D-04 | 默认系统字体，不打包字体 | 已有；新原型增加系统字体回退链与自定义歌词字体导入（目标） |
| D-05 | 阶段推进、可运行优先 | 已有；原型落地按 `UI_REDESIGN_TODO.md` 分阶段 |
| D-06 | 依赖精确锁版本 | 已有 |
| D-08 | AI 不运行 run / test，不建临时工程 | 已有；见 §1 |
| D-09 | UI 与功能分离、单向数据流 | 已有 |
| D-10 | 按专业工程标准编写，拒绝补丁堆叠 | 已有 |
| D-11 | 格式分层支持；独占输出默认不做 | 已有；原型设置中保留默认关闭的「进阶」开关，实现后置 |
| D-12 | 单包双 target（lib + bin） | 已有 |
| D-13 | `base` 替代 `core` 命名 | 已有 |
| D-14 | 主题令牌单向下发 | 已有；新原型继续沿用并替换令牌值/字段（见 `UI_SPEC.md`） |
| D-15 | 重绘严格隔离（进度 / 搜索 / 缩略图 / 歌词独立最小状态） | 已有；新原型增加动画暂停与 30 fps 约束 |
| D-16 | 文档体系单一入口、分层维护 | 本次重写：`DEVELOPMENT_GUIDE`（开发规范与状态）、`TECH_SPEC`（技术规范）、`UI_SPEC`（UI 规范）、`UI_REDESIGN_TODO`（落地计划）、`AGENT_REUSE_MAP`（复用地图） |
| D-17 | 状态与下一步只在本文 §0 维护 | 已有 |
| D-18 | 新视觉方向 `Ink / Paper` + 青柠强调色 | 原 AppUI v1 定稿；旧暖色 A-1/A-2 将被替换（见 `UI_SPEC.md`） |
| D-19 | **桌面歌词与铃动窗明确不做** | 本版确定；删除相关功能与文档入口 |
| D-20 | 播放模式收拢为单个循环按钮 | 顺序循环 → 单曲循环 → 随机播放；播放底栏、沉浸页一致 |
| D-21 | 沉浸页默认「专辑 + 歌词」双栏，支持仅封面 / 仅歌词；右下角设置列表 + 队列图标；顶部只保留全屏 | 本版确定；替代旧居中封面 / 顶栏工具按钮布局 |
| D-22 | 删除首页问候语与最近播放入口 | 标题改为「发现音乐」；如后续恢复，必须纳入「设置 › 界面与导航」显隐开关 |
| D-23 | 设置页 13 个分区 | 见 §0 列表；去掉桌面歌词、铃动窗 |
| D-24 | 性能预算纳入验收 | 默认前台 ≤ 100 MB / CPU ≤ 3%；动效全开 ≤ 130 MB / CPU ≤ 8%；托盘 ≤ 90 MB / CPU ≤ 1.5%；扫描峰值 ≤ 200 MB；详见 `UI_SPEC.md` §11 / `TECH_SPEC.md` §9 |
| D-25 | 收藏入口恢复待确认 | 代码曾按旧决定移除收藏 UI，但 `favorite` 列与 `set_favorite` 仍在；新原型包含收藏入口与心形按钮，落地阶段 A/B 时由用户确认是否启用 |
| D-26 | 新原型包含的均衡器 / 频谱 / 背景模式 / 歌词扩展等 | 按阶段 C–E 排期；动态流光与频谱默认关闭；QRC 等加密格式与在线能力单独立项 |

---

## 4. 文档体系与维护规则

| 文档 | 内容 | 何时更新 |
|---|---|---|
| `README.md` | 项目入口、运行命令、原型/文档导航、当前 vs 目标 | 里程碑与依赖变更 |
| `docs/DEVELOPMENT_GUIDE.md` | 本文件：状态、协作、红线、决策、验证 | 阶段状态 / 决策 / 协作规则变化 |
| `docs/TECH_SPEC.md` | 分层、线程、数据库、音频、扫描、歌词、系统集成、性能预算 | 架构 / 迁移 / 模块接口 / 依赖变化 |
| `docs/UI_SPEC.md` | 设计令牌、布局、页面、组件、交互、动效、GPUI 映射、验收 | 原型或组件规范变化（与 `AppUI/spec.html` 同步） |
| `docs/UI_REDESIGN_TODO.md` | 原型落地阶段、文件范围、验收清单 | 每个切片开始 / 完成时勾选 |
| `docs/AGENT_REUSE_MAP.md` | 代码复用地图（改代码前先查） | 新增 / 移动模块或共享封装时 |
| `AppUI/*.html` + `spec.html` | 交互原型与可视化规范 | 原型修改时（先改原型再改代码） |

规则：状态与下一步只改本文 §0；技术细节只写 `TECH_SPEC.md`；视觉/交互只写 `UI_SPEC.md` 与 `AppUI/spec.html`；不在别处复制规范正文。发现文档与源码不一致时，以源码为准并立即修正文档。

---

## 5. 依赖引入准则

1. 许可证兼容（本项目 MIT）；禁止 GPL / AGPL 依赖（LyciaMusic 为 AGPL-3.0，仅参考行为）。
2. 精确 `=` 锁版本；新增前评估维护活跃度、体积、二进制增量与性能。
3. 仍保持纯 GPUI：不引入 tokio / WebView / UI 框架；异步使用 GPUI executor + 标准线程 + crossbeam。
4. 优先使用 gpui-kit / gpui-component 已有能力（slider、chart、color_picker、virtual_list、table、tree、dialog、notification 等），避免重复造轮子；直接 Win32 调用只在 `#[cfg(windows)]` 且只开 `windows-sys` 最小 feature。
5. 破坏性子系统升级（gpui-kit / rodio）须先读变更说明再升级。
6. 新增依赖只在用户确认后添加，并在回执中说明理由与替代方案。
7. 开机自启只写 HKCU；不引入需要提权或改 ACL 的机制。
8. 开源发布前复核全部依赖许可证与 `Cargo.lock`。

允许的后续扩展清单（需单独评审）：`cpal` 或扩展 `windows-sys` 做输出设备；`serde_json` 做统计 / 歌单 JSON；`quick-xml` 做 TTML / WebDAV；`ureq` / `reqwest` 或 WinHTTP 做在线能力；`windows` crate 或手写 COM 做 SMTC / 任务栏按钮；`notify`、`keyring` 为可选替代方案。

---

## 6. 代码规范

- **语言与格式**：Rust 2024；`rustfmt.toml`（`max_width 100`、4 空格、LF）；`cargo fmt --all --check` 必须通过。
- **Lint**：`clippy -D warnings` 必须 0 警告；`[lints.clippy]` 拒绝 `unwrap_used` / `expect_used` / `panic` / `print_stdout`。
- **分层**：新增用例放 `application`，外部适配放 `infrastructure`，纯逻辑 / 值对象放 `domain`；端口变更同步 `domain/ports.rs` 与实现。
- **错误**：`thiserror` 定义领域/基础设施错误；面向用户的中文提示与日志分离；不吞错误，不在库代码里 `println!`。
- **状态与事件**：`UiState` 是业务状态唯一所有者；UI 播放编排只走 `ui/playback.rs`；`AppEvent` 是后台 → UI 的唯一入口；新增事件带 session/revision 或明确幂等语义。
- **测试**：纯逻辑尽量单测；输入边界（歌词时间戳溢出、SQL 注入、编码回退、路径越界、空库、重复操作）必须有测试；播放状态机改动必须回归 `player/playback_tests.rs`、`ui/playback.rs`、`ui/state.rs`。测试模块统一 `#![allow(clippy::unwrap_used, ...)]`。当前 133 个测试基线不得无理由减少。
- **注释**：解释「为什么」与不可违反的约束（如窗口消息安全、解码前缩放、Session 规则），不写复述代码的注释；改共享组件先查 `AGENT_REUSE_MAP.md` 全部调用方。
- **新增依赖 / 新迁移**：同时更新 `TECH_SPEC.md`（表结构 / 模块）与回执说明。
- **UI 改动**：先查 `UI_SPEC.md` 与 `AppUI/spec.html`；颜色走令牌，不硬编码；组件状态八态完整；先改共享组件再评估全部调用方。

---

## 7. 验证与验收

### 7.1 每个切片的验证（AI）

1. `cargo fmt --all --check`
2. `cargo clippy --all-targets -- -D warnings`（必须 0 警告）
3. `cargo check --all-targets`
4. 如用户要求 / 涉及高风险逻辑，由用户执行 `cargo test --all-targets`（项目负责人，非 AI 默认动作）
5. 回执中如实说明结果；未运行的项目写明「未运行」。

### 7.2 真实窗口验收（项目负责人）

- 分辨率：1280×800、1440×900；最小窗口 1120×720 不裁切；窄窗口隐藏 Hero 封面堆叠与次要列。
- 主题：Ink（默认）/ Paper 切换正常、强调色切换正常、持久化；对比度符合 `UI_SPEC.md` §3.4。
- 交互：首页、资料库四视图切换、歌单筛选 / 导入弹窗、沉浸页三种布局、右下角设置列表展开收起、队列抽屉、单按钮模式三态切换、右键菜单、Toast、Esc 关闭浮层、Ctrl K 搜索。
- 行为回归：播放 / 暂停 / 切歌 / 自然结束只推进一次 / Seek / 队列 / 播放计数 / 设备失效恢复 / 歌单增删改与幂等加入 / 重启后配置与歌单保留。
- 性能（Release）：按 `UI_SPEC.md` §11 与 `TECH_SPEC.md` §9 的预算采样；记录曲库规模、DPI、显示器刷新率与是否最小化/后台。Debug 构建不作验收。

### 7.3 当前验证基线（2026-12-23 代码收口，12-23 AI 复核）

- `cargo fmt --all --check` 通过；`cargo clippy --all-targets -- -D warnings` 0 warning；`cargo check --all-targets` 通过。
- 全量测试（2027-01-01 自测，新增 genres / folders / favorite 过滤 2 个测试后）：`cargo test --all-targets` 通过——134 个通过 + 1 个 `#[ignore]`（共 135 个）；修复了 `ui::state::tests::playlist_nav_uses_playlist_source_and_clears_on_sidebar` 的测试夹具顺序（`apply_nav` 会先清旧歌单缓存，测试应在导航后再注入模拟加载结果，与真实异步流程一致）。
- 历史性能参考：Release、323 首曲库：启动约 19.3 MB、播放约 28.3 MB、满列表滚动峰值约 35.4 MB、搜索约 45.9 MB（新原型未复测）。

---

## 8. 问题记录与避坑清单（沿用并补充）

1. 不靠提权解决权限问题；数据目录按可写回退。
2. DXGI 调试层不是渲染必需；dev profile 对 `gpui-pre-windows` 关闭 debug assertions。
3. FTS5 写入在仓储层同步，当前只写不读；切换查询前先跑基准。
4. 主题统一走令牌与 `apply_theme` + 窗口同步，不做局部硬编码。
5. 虚拟列表行必须 `w_full` 并显式列宽，避免 flex 测量塌缩。
6. 明暗主题 `accent` 明度方向相反：不要用 accent 前景叠 accent 底；使用 token 对应色或 accent-soft。
7. 不用 `window.blur` 释放焦点，焦点交还 Root 的 `FocusHandle`。
8. 图片句柄必须解码前缩放并限额；禁止全尺寸封面缓存。
9. 进度类事件通道必须有界可丢；关键事件无界不错序。
10. 旧路径失败不得清除新 Loading；播放计数只由当前活动 session 首次 `Playing` 触发（新口径见 `TECH_SPEC.md` §10，实现前保持旧测试通过）。
11. 窗口消息（`WM_NCCALCSIZE` 等）处理不能在 GPUI 持有 `App` 可变借用时同步派发；用 `window.defer`。
12. 退出时 GPUI `VSyncProvider` 无效句柄日志（`0x80070578`）属上游销毁阶段问题，应用层无对应路径；不阻塞，待上游复现。
13. `UiState` / `app.rs` 体量大：不整文件重写，按切片拆分，先补测试再迁移。
14. 原型与实现不一致时：先记录到 `UI_REDESIGN_TODO.md`「发现的问题」，再决定改原型或改代码。

---

## 9. 已知限制与待办

- 代码 UI 仍是旧 A-1/A-2 暖色外壳；新原型（`AppUI/`）与 `UI_SPEC.md` 是目标，尚未落地。
- 原型中 10 段均衡器、交叉淡化、ReplayGain、输出设备、频谱、多格式歌词、CUE、标签写回、批量重命名、重复歌曲、统计升级、导入导出、文件监控、远程能力均为**目标**，代码未实现。
- 搜索仍为 `LIKE` 全表扫描，FTS5 未启用；大曲库优化待基准。
- 收藏 UI 曾移除，原型已恢复入口；待用户确认（D-25）。
- Windows SMTC、文件关联、单实例、安装包与自动更新未接入（后续可选项）。
- 性能基线为历史数据，新原型需按 Release 复测；详见 `TECH_SPEC.md` §9。
- 真实窗口验收与全量测试由项目负责人执行；AI 回执不得把未运行项写成通过。

---

## 10. 变更记录（压缩）

- **2027-01-01（视觉 1:1 对齐第一刀）**：按 `AppUI/` 原型重画外壳与核心页面——顶栏改为后退/前进双箭头 + 原型搜索占位；侧栏加入真实计数、`22px` 歌单色块、`歌单` 标题 + 加号、底部曲库状态卡（数量 / 进度条 / 扫描 / 沉浸页 / 统计），移除侧栏「统计」「设置」主入口；播放底栏按原型重排为 `上一首 · 播放 · 下一首 · 模式`，左侧增加收藏心形按钮，右侧增加均衡器入口；首页页头改为原型日期眉题 + 描述 + 随机/播放按钮，Hero 加光晕球 / SPARKLES 眉题 / 原型文案 / meta / 收藏按钮与 150px 叠放封面，最近添加加「查看全部」与更大封面，全部歌曲区块加筛选胶囊（全部 / 喜欢 / 最近添加）+ 排序按钮 + 流派占位列；详情页 Hero 移除不在原型内的提示语，增加收藏 / 加入队列 / 关注 / 更多占位按钮；沉浸页整体重写为 `now-playing.html` 结构：渐变光晕背景、62px 顶栏（返回圆钮 / NOW PLAYING / 全屏 / 主题 / 窗口控制）、左列封面光晕 + 标题 + 信息 chips + 进度条 + 控制 + 次操作、右列歌词、底部提示、右下角圆形队列 / 设置停靠按钮，移除沉浸页底部旧播放条。自测：fmt / clippy -D warnings / check 通过；全量测试 134 通过 + 1 ignored；真实窗口截图核对首页与沉浸页。待续：详情页底部附加区块（更多来自歌手 / 歌手专辑 / 代表艺人 / 热门专辑）、歌单页 Hero 细节、设置页逐项对照。
- **2027-01-01（代码第十刀）**：歌词偏移 `lyric_offset_ms`（±5000 ms / 100 ms 步进，沉浸页设置列表 `- / +` 按钮，`LyricsView::set_position` 按偏移后时间查行 / 词，重置归零）；播放底栏设置生效：`cover_art_with_radius` 支持圆形封面（`player_bar_cover_shape != Square` 时 50px 封面取半径 25）、歌曲信息三态（完整 / 仅歌名 / 隐藏）；快捷键三开关生效（应用内快捷键实时检查 `app_hotkeys_enabled`；`main.rs` 启动时按 `global_hotkeys_enabled` / `app_hotkeys_enabled` 决定注册内容）；首页 / 收藏页头新增说明与「播放全部 / 随机播放」操作组（`page_heading` 增 description + actions）；专辑 / 歌手 Hero 新增「随机播放」（`detail_header` 增加 `on_shuffle`，`track_list` 用 `rand::random_range` 随机选曲播放）。自测：fmt / clippy -D warnings / check 通过；`cargo test --all-targets` 134 通过 + 1 ignored 通过。
- **2027-01-01（代码第九刀）**：配置模型升至 v4（`Config` 新增强调色、歌词字号 / 行距 / 对齐 / 封面旋转、侧栏宽度与状态卡、首页模块、背景与材质、播放底栏、切歌卡片、音频输出、均衡器 10 段、扫描与归类、工具与远程字段，全部带默认值，旧配置加载即兼容并自动写回）。`Palette::with_accent` 支持 5 预设 + 自定义色并即时生效；`ThemeTokens` 新增 `lyric_font_size / lyric_line_spacing / lyric_align / lyric_animations / progress / sidebar_width`；`LyricsView` 按配置计算行高 / 字号 / 对齐 / 高亮色；`ProgressBarState` 使用 `tokens.progress`；侧栏宽度读令牌。沉浸页右下角控制簇新增队列图标，设置列表完整化（布局三选一、封面旋转开关、字号 / 行距可拖滑块、对齐 / 内容 / 逐行逐字分段、高亮色预设、重置），`ImmersiveView::new` 改为接收 `on_toggle_queue` 并直接写 Config。设置页重做为 AppUI v1 13 分区（`SettingsTab` 13 项 + 分组图标导航），统一 `EditConfig` 写入口（改字段 → 保存 → 通知观察者），Root 新增配置观察；本地音乐库支持多选追加目录、移除目录（不删文件）与扫描全部目录（`UiState::scan_directories`）；首页 Hero / 最近添加与数量开关生效；新增 20 个设置/界面图标常量，删除未用图标。自测：`cargo fmt --all --check`、`cargo clippy --all-targets -- -D warnings`、`cargo check --all-targets` 通过；`cargo test --all-targets` 134 通过 + 1 ignored 通过；真实窗口（1216×808）截图核对设置页常规 / 外观 / 均衡器、沉浸页双栏 + 设置列表（字号 20 px / 行距 1.4 ×）、队列抽屉叠加正常，深浅主题切换与强调色正常。未完成：封面旋转与逐字动画等真实动效、导航拖拽排序、阶段 C–E 的 DSP / 网络 / 工具执行。
- **2027-01-01（代码第八刀）**：沉浸页新增布局模式 `ImmersiveLayout::{Split, CoverOnly, LyricsOnly}`：默认双栏；仅封面时封面 420 居中 + 居中标题信息；仅歌词时歌词 600 居中；切换入口暂放在既有歌词设置菜单顶部（三选一，菜单宽 210），菜单项仍保留原文/双语/翻译与逐行/逐字。测试 / clippy / check 通过。
- **2027-01-01（代码第七刀）**：`DetailKind` 增加 `Genre { track_count, artist_count }` 与 `Folder { path, track_count }`；流派详情使用深色渐变横幅 Hero（徽章 / 42px 标题 / 大字水印 / 曲目数与艺人数 / 白底播放全部），文件夹详情使用图标块 Hero（路径等宽显示 + 子文件夹说明 + accent 播放全部）；`render_track_list` 从 `genres` / `folders` 缓存取计数传入。clippy / check 通过，全量测试通过（界面截图未单独核对）。
- **2027-01-01（代码第六刀）**：`detail_header` 升级为 AppUI v1 专辑 / 歌手详情 Hero（200/176 真实封面、类型徽章、40/800 标题、副标题、说明、accent 播放全部）；`ListCrumb` 增加真实封面实体（`ThumbnailStore::cover_for`）；侧栏移除数字徽章（与原型一致）。自测：真实窗口点击「专辑 → 第一张专辑」截图核对详情 Hero 与真实封面渲染，clippy / check / 全量测试通过。
- **2027-01-01（代码第五刀）**：首页新增 `home_view::home_leading`：深色渐变编辑精选 Hero（标题 / 说明 / 播放全部·随机播放回调 / 3 张最近专辑真实封面）+ 最近添加 5 张专辑卡片（点击进专辑详情）；`track_list` 增加 `leading: Option<AnyElement>` 插槽；`load_browse_data` 在首页顺带加载 albums 聚合。自测：fmt / clippy -D warnings / check 通过，全量测试 132+1 ignored 通过，`cargo run` 截图核对 Hero、真实封面与最近添加行渲染正常。
- **2027-01-01（代码第四刀）**：`track_list::page_heading` 改为 AppUI v1 页头（accent 眉题 + 32/800 标题，移除旧暖色衬线斜体副标题）；首页页头为「DISCOVER / 发现音乐」，收藏页为「FAVORITES / 我的收藏」。自测：`cargo run` 启动并截图核对浅色主题页头与新导航 / 心形列渲染，clippy 通过。
- **2027-01-01（代码第三刀）**：侧栏新导航（`SidebarItem::{Favorites, Genres, Folders}`，移除 `Recent`；分组「发现 / 资料库」；首页 / 我的收藏 / 专辑 / 歌手 / 流派 / 文件夹 / 统计 / 设置）；行尾收藏心形按钮（`LibraryService::set_favorite` 写库 + `UiState::set_local_favorite` 同步列表 / 队列 + Toast）；`TrackRepository::{genres, folders}` 与 `LibraryService::{genres, folders}`、`TrackFilter::{Genre, Folder}`；`browse_views::{genre_page, folder_page}` 基础浏览页；命令面板「前往 我的收藏」。自测：fmt / clippy / check 通过，全量测试 132+1 ignored 通过，`cargo run` 启动并截图核对新导航、收藏心形列与页面渲染。
- **2027-01-01（自测）**：启动 `cargo run` 成功（DirectX 11 / AMD RX 5700，扫描 323 首曲库，浅色 Paper 主题）；截取真实窗口核对 52 标题栏、236 侧栏、三栏 88 底栏显示正常。全量 `cargo test --all-targets` 132 通过 + 1 ignored 通过（共 133；修复 playlist 导航夹具在 `apply_nav` 之前注入歌单曲目的旧顺序问题）。
- **2027-01-01（代码第二刀）**：播放底栏改为三栏布局（左 30% 封面 50 + 信息；中 1fr 单按钮模式 + 上一首 / accent 圆形播放键 / 下一首 + 内嵌 3px 进度条与时间码；右 30% 沉浸页 / 队列 / 音量）；`ProgressBarState::render` 改为 20px 居中轨道 + accent 填充、悬停或拖动显示 11px 旋钮，交互与测试约束不变。`cargo fmt / clippy -D warnings / check --all-targets` 通过。
- **2027-01-01（代码首刀）**：落地原型 A1/A2 基础切片——`Palette` 切换 Ink / Paper + 语义色（coral / blue / gold / violet）、基础字阶与 Segoe UI 回退链、标题栏 52 高（品牌 236 + 返回 + 居中搜索 460 + 沉浸 / 主题 / 设置 + 44×52 窗口按钮）、侧栏 236 / 行高 34 / accent-soft 激活态、播放底栏 88 高与单按钮模式文案「顺序循环 / 单曲循环 / 随机播放」、主内容最大宽 1340。`cargo fmt --all --check`、`cargo clippy --all-targets -- -D warnings`、`cargo check --all-targets` 通过（真实窗口验收与测试由项目负责人执行）。其余阶段见 `UI_REDESIGN_TODO.md`。
- **2027-01-01**：AppUI 原型 v1 定稿并按最新决策修订（移除问候语 / 最近播放入口 / 桌面歌词 / 铃动窗；单按钮播放模式；沉浸页双栏默认 + 仅封面 / 仅歌词 + 右下角设置列表；设置 13 分区；采纳性能预算）。全部文档重写：`README.md`、`DEVELOPMENT_GUIDE.md`、新增 `TECH_SPEC.md` 与 `UI_SPEC.md`、重写 `UI_REDESIGN_TODO.md` 与 `AGENT_REUSE_MAP.md`。
- **2026-12-23**：代码收口（A-2 列表样式、歌单持久化与歌单页、迁移 v6、清理死字段、精确锁版本）；133 测试。
- **2026-12-19**：旧暖色外壳 A-1（已被新原型 v1 取代为视觉目标）。
- **2026-12-16/17**：播放引擎与事件总线竞态修复、无音频设备降级。
- **2026-12-04～08**：首轮治理与历史体检；基线数值见 `TECH_SPEC.md` §9。
