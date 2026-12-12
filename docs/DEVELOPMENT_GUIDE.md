# 本地音乐播放器 — 项目开发文档

> **文档约定**：本文是**唯一**的项目状态与规范来源（原 `docs/Agent 接手开发规范.md` 已合并进本文并删除）。本文是活文档，每次确认项目状态后**覆盖为最新完整版本**，不保留旧版本文件。
> **UI 规格来源**：`C:\Users\Han\Desktop\KaiFa\sonvel-ui`（"回声 Echo" UI 套件）。**完整规范见第 7.4–7.11 节**；以 `src/01_head.html` 的 CSS 为准、不以截图为准（`index.html` 是 GBK 构建产物，直接读会乱码）。
> **使用方式**：接手项目先读第 0 节；改代码前读第 1.1 节与第 6 节；**改 UI 前读第 7.4–7.10 节**；查历史用 `git log`，本文不再堆叠变更记录。
> **当前版本**：`Cargo.toml` = `0.0.2`；基线标签 `baseline-v0.0.1`，版本标签 `v0.0.2`。

---

## 0. 项目当前状态（唯一事实来源）

> 推进阶段时**只改本节表格与第 0.2 节的下一步列表**，其余章节按需同步；这样状态不会在多处发散。

### 0.1 阶段进度

| 阶段 | 内容 | 状态 |
|---|---|---|
| P0 / P1 | 骨架、SQLite 迁移、扫描器、应用服务、事件总线、主题框架、UI 状态重构 | ✅ 完成 |
| P1.3 | 真实曲库查询、50 首按需加载、`uniform_list` 虚拟列表、目录选择与扫描、搜索与空状态 | ✅ 完成 |
| P2 | rodio `PlayerActor`：播放/暂停、Seek 重建、音量、上下曲、三种播放模式、进度拖动、自动连播 | ✅ 完成 |
| P3 | 系统集成：窗口级拖拽捕获、系统托盘、全局热键、快捷键持久化与冲突预检 | ✅ 完成 |
| P4 | 界面精修：双轨快捷键、正在播放封面、拼音搜索、列表缩略图、导航返回栈、明暗主题、左右栏折叠、沉浸式全屏 | ✅ 完成（验收清单见 10.2，待逐项实机确认） |
| P5 | 内存治理与基建加固：解码前缩放 + LRU、滑动窗口、有界通道、端口抽象、`user_version` 迁移、日志轮转 | ✅ 完成（实测峰值 45.9MB，见 11 节） |
| 体检修复 | 2026-12-04 全量体检：扫描完整性、播放状态机、设备恢复、统一 toast、CI、迁移与扫描测试 | ✅ 完成 |
| UI 外壳 | 自绘标题栏、客户区铺满、Lucide 图标体系、播放条重做、快捷键浮层、**系统窗口阴影恢复** | ✅ 完成（见 5.5.1 与 5.6） |
| D1 歌词 | LRC / 内嵌解析、翻译、逐行逐字、双语三模式与居中滚动 | ✅ 完成 |
| D2 播放队列 | 真实队列、顺序/随机语义、翻页续播与竞态防护、右侧队列面板 | ✅ 完成 |
| P5 缺陷修复 | 2026-12-07 外部体检：启动刷新、队列越界取曲、队列上限、LRC 溢出、扫描互斥 | ✅ 完成（见 15 节 G8–G12） |
| 清债 | 死代码与空转事件、热键线程忙轮询、列表整份克隆、工具链未锁 | ✅ 完成（见 15 节 G13） |
| C3 四步 | 子视图统一在 `Root::new` 创建；`PlaybackWiring` 收敛；`render` 拆成 8 个方法；播放编排搬到 `ui/playback.rs` | ✅ 完成（2026-12-07） |
| P1 曲库骨架 | 收藏 / 最近播放 / 列头排序 / 行内心形按钮 / 歌手页 / 专辑页 / 统计页 / 右键菜单边界夹取 | ✅ 完成（2026-12-08） |
| P1 隐患修复 | 播放计数攒批写库（5s 合并事务）、右键菜单边界翻转、搜索过滤双闸门代次校验 | ✅ 完成（2026-12-08） |
| **借鉴第 1 批** | A1 增量扫描（未变文件零解析）、A2 半核解析池、D1 播放条 80px、D2 行高 64px/封面 44px、C2 拼音分组、C4 回顶 FAB、滚动条、A-Z 索引条 | ✅ 完成（2026-12-08） |
| **UI 原稿对齐 1** | 侧栏：资料库顺序/标签对齐、静态「我的歌单」分组、底部输出设备卡片与真实曲目统计；顶栏：朱橙声波 mark + 「回声」品牌 + 页面名 | ✅ 完成（2026-12-09） |
| **UI 精简** | 删除顶栏「收起侧边栏」按钮（侧栏改为固定常显）、删除顶栏扫描按钮（扫描功能保留在设置页）；返回上一级按用户要求保留 | ✅ 完成（2026-12-09） |
| **侧栏再精简** | 删除「我的歌单」下方输出设备卡片（含引擎/采样率/库统计），CAST 图标一并移除 | ✅ 完成（2026-12-09） |
| **readonly 根治** | 找到根因：LOCALAPPDATA 目录存在但无写权限，`create_dir_all` 返回 Ok 掩盖了问题。数据目录与日志目录均改为真实写探测，不可写则降级到 `.sonvel_data`；日志与数据库同源 | ✅ 完成（2026-12-09） |
| **拼音搜索修复** | UI 搜索走 `query()` → `filter_clause()`，其 Keyword 分支漏查三列拼音（只有 `query_tracks_page()` 查了）。补齐 6 列 OR + 多词 AND，与后者语义一致；加回归测试 | ✅ 完成（2026-12-09） |
| **列表与索引修复** | 分页改为首屏一次性取完（10000 上限）、移除滚动触发加载，列表高度固定不再跳动；A-Z 索引默认隐藏、悬浮右侧滚动条左侧区域才显示；索引加 occlude 防点击穿透、命中区加宽、气泡容器/字号协调 | ✅ 完成（2026-12-09） |
| **索引点击修复** | 点击失效两处根因：① hover 已设 active 导致 `enter_bucket` 返回 false 吞掉跳转，改为点击无条件跳转；② `jump_to_offset` 仍按 50 首分页对齐/重载，全量加载后失效，改为直接换算行号。悬浮字母字号 10→13px，行高/宽度同步 | ✅ 完成（2026-12-09） |
| **首页 + 断点续播** | v4 迁移加 `last_position_ms`；仓储/应用层读写进度，播放事件泵节流落盘（复用 plays 线程，退出强刷）；`Play + Seek` 顺序发送实现带位置续播 | ✅ 完成（2026-12-09） |
| **首页撤销** | 按用户要求完全移除首页 UI（问候语/最近添加/快速播放/续播卡片），音乐库恢复为以前的纯曲目列表。v4 迁移与进度记录保留（不影响界面） | ✅ 完成（2026-12-09） |
| **B1 音质分级** | v5 迁移加 `bit_depth`（可空，有损格式为 NULL）；`QualityTier` 按「格式是否无损 + 位深 + 采样率 + 码率」判定 HR/SQ/HQ/STD；扫描器读 lofty `bit_depth()`；播放条异步取标签并做曲目代次校验 | ✅ 完成（2026-12-11） |
| **音质标签进列表** | `TrackSummary` 加 `quality`；列表 SQL 多取四列，在 `map_summary_row` 复用同一个 `QualityTier::from_properties`（逻辑只有一份、零 N+1） | ✅ 完成（2026-12-11） |
| **字体统一** | `install_app_fonts` 探测本机可用字体（正文 Noto Sans SC → 雅黑，等宽 JetBrains Mono → Cascadia → Consolas）写入全局 `Theme`；新增 `type_scale` 与 `font_*()` 方法；清除全部 64 处硬编码字号；时长/时间码/百分比改等宽 | ✅ 完成（2026-12-11） |
| **命令面板** | 设计稿 `15-command-palette`：Ctrl+K 唤起、Esc 关闭；17 条命令分「导航/播放/视图」，支持中文/拼音首字母/英文匹配；↑↓ 选择、↵ 执行、遮罩关闭。独立 Entity 隔离重绘 | ✅ 完成（2026-12-11） |
| **界面按稿重做** | 曲目表列宽改固定像素、行高 64→46、封面 44→34、表头 36→30、行加 6px 圆角、序号等宽居中、收藏独立 44px 列；搜索框圆角 999→6、高 32→34、加聚焦反馈与 `Ctrl K` 键帽；修 Ctrl+K 连续按失灵（`app.notify` → `cx.notify`） | ✅ 完成（2026-12-11） |
| **规范对齐** | 图标描边 2→1.7px（31 个）；圆角从 8 档收敛为 6/10/14（保留设计稿写死的 3/5/7）；图标尺寸 13/14/15→16px | ✅ 完成（2026-12-11） |
| **曲目表两行结构** | 删掉独立「艺人」列，改为歌名 14px + 副行艺人 12px；新增 `WAVE` 图标，播放中序号位显示橙色波形；收藏按钮悬浮才显示 | ✅ 完成（2026-12-11） |
| **列距对齐** | 表头与数据行改容器统一 `gap` 12px；列表移除音质徽章列，恢复 4 数据列 + 1 操作列；左右留白拆成页面 32px（`PAGE_PAD_X`）+ 行内 12px | ✅ 完成（2026-12-11） |
| **UI 规范入档** | 通读 `sonvel-ui` 全部 CSS/JS 源码，把完整 UI 规范写进本文 **7.4–7.11 节**：令牌全表（20 色 × 明暗）、字阶 8 级、间距/圆角/图标、组件实测规格、动效曲线、设计稿↔实现对照表、11 项偏差与提升建议（P1/P2/P3 分级） | ✅ 完成（2026-12-11） |
| **打磨三件** | C 命令面板对齐设计稿 560×36；B 新增 `empty_state` 组件（56px 圆形图标 + H2 标题 + Small 说明），统一曲库列表/专辑页/歌手页三处空状态；A 主题 280ms 过渡经评估为 **GPUI 能力限制**（`Theme::change` 原子切换、无过渡钩子），标注为不做 | ✅ 完成（2026-12-11） |
| **补齐详情页与媒体库页** | 新增 detail_header（专辑/艺术家详情头部：封面占位 + 类型徽章 + 标题 + 元信息 + 播放按钮）；新增 search_groups（搜索时在曲目列表上方按「专辑/艺术家」分组展示匹配项，点击走已有下钻）；新增 library_view（媒体库页：四个真实统计卡 + 扫描目录 + 真实扫描按钮 + 更改目录）；侧栏新增「媒体库」入口（SidebarItem::Library）。扫描不做假进度条——扫描器事先不知道总数，只展示真实统计 | ✅ 完成（2026-12-12） |

### 0.2 下一步（按顺序，不要跳）

> 下列四批来自竞品 LyciaMusic 的设计借鉴评估（评估结论见第 16 节）。**只借鉴设计与数值，不复制源码**——该竞品为 AGPL-3.0，sonvel 保持 MIT。

| 批次 | 编号 | 任务 | 成本 | 风险 | 依赖 | 状态 |
|---|---|---|---|---|---|---|
| **第 1 批** | A1 | 增量扫描：未变文件零解析 | S | 低 | 无 | ✅ 完成 |
| **第 1 批** | A2 | 半核算力解析池 | S | 低 | 无 | ✅ 完成 |
| **第 1 批** | D1 | 播放条 72 → 80px，滑块 14px | S | 低 | 无 | ✅ 完成 |
| **第 1 批** | D2 | 列表行高 64px / 封面 44px（Compact 44/31）、字号上调 | S | 低 | 无 | ✅ 完成 |
| **第 1 批** | C2 | 中文拼音首字母分组（周杰伦→Z）+ 歌手/专辑按拼音列排序 | S | 低 | 歌手/专辑页 | ✅ 完成 |
| **第 1 批** | C4 | 回顶 FAB（滚动后才出现） | S | 低 | 无 | ✅ 完成 |
| **第 1 批** | C4b | 竖向滚动条（复用 gpui-kit `Scrollbar`） | S | 低 | 无 | ✅ 完成 |
| **第 1 批** | C1a | A-Z 索引条（右侧竖排 + 悬停气泡 + 点击跳转） | M | 低 | 无 | ✅ 完成 |
| **第 2 批** | B1 | `bit_depth` 列（v4 迁移）+ 音质分级 HR/SQ/HQ/其他 | M | 低 | 无 | ⬜ 待做 |
| **第 2 批** | B2 | 真实收听时长口径（`listened_ms` + 完整播放/跳过判定） | L | 中 | 无（重构攒批写库） | ⬜ 待做 |
| **第 2 批** | B3 | 播放事件表 + 聚合表 | L | 中 | B2 | ⬜ 待做 |
| **第 3 批** | C1 | 字母索引条**按住拖动**连续跟随（当前是逐字母点击） | S | 低 | 无 | ⬜ 待做 |
| **第 3 批** | D3 | 沉浸页封面与歌词自适应字号 | S | 低 | 无 | ⬜ 待做 |
| **第 3 批** | D5 | 封面取色 → 沉浸页背景色板 | M | 低 | 需解码封面主色 | ⬜ 待做 |
| **第 3 批** | B4 | 统计页扩展：环形图 + Top5 + 时段分布 | M | 低 | B1、B3 | ⬜ 待做 |
| **第 4 批** | C3 | Shift 连选 + 拖过框选 | M | 低 | 无 | ⬜ 待做 |
| **第 4 批** | C5 | 侧栏拖拽排序 + 模块显隐 + 持久化 | L | 中 | 无 | ⬜ 待做 |
| **第 4 批** | D4 | `Palette` 语义色扩层 | M | 中 | 无 | ⬜ 待做 |
| **第 4 批** | A3 | 扫描进度上报 + 边扫边显 | M | 中 | A1 | ⬜ 待做 |


**暂缓**：C1 压测与 trigram 搜索选型。当前曲库 323 首，`LIKE` 全表扫描无感知，等上万首再动（见 14.2）。

### 0.3 最近一次体检结论（2026-12-08）

- **验证四件套全过**：`cargo check --all-targets`、`cargo clippy --all-targets -D warnings`、`cargo fmt --all --check` 零警告；`cargo test --all-targets` **77 passed / 3 passed / 1 ignored**（忽略的是需要真实声卡的播放器用例）。
- 规模：`src/` 约 14.8k 行（含各模块内测试）。
- 2026-12-08 完成 P1 曲库骨架（收藏/歌手/专辑/统计）与三项隐患修复：播放计数改内存攒批（5 秒或 64 条合并为一次事务）、右键菜单打开时按窗口尺寸夹取并翻转、分页结果加「代次 + 查询身份」双闸门。
- 2026-12-08 完成竞品借鉴第 1 批：增量扫描（未变化文件零解析）、半核解析池、播放条 80px、列表行高 64px / 封面 44px、中文拼音首字母分组、回顶 FAB、竖向滚动条、A-Z 索引条。
- 仍遗留：G5（FTS5 索引只写不读）、G7（无障碍标注）与 C1（搜索压测与 trigram 选型），见第 15 节与 14.2。

### 0.4 竞品借鉴评估（LyciaMusic）

> 详细评估见第 16 节。**法律约束**：该竞品为 AGPL-3.0（歌词部分另受 AMLL copyleft 约束），sonvel 为 MIT。**只借鉴设计、数值与算法思路，不复制任何源码**。

**采纳（已排入 0.2 四批）**
- 增量扫描「未变文件零解析」：`needs_parse` 四判据，跳过的文件直接复用库内记录，完全不调 lofty。
- 半核算力解析池：刻意只占一半核心，保证扫描期间 UI 与音频不被抢占。
- 真实收听时长：`listened_ms` 上报，完整播放 `≥ max(曲长×0.9, 曲长−5s)`，跳过 `< min(曲长×0.5, 30s)`。
- 播放事件表 + 增量聚合表（`daily` / `hourly` / `song_stats`），而非每次全表扫描。
- 音质分级：无损看扩展名白名单；Hi-Res = `bit_depth ≥ 24 && sample_rate ≥ 48000`。
- UI 数值尺度（播放条 80px、行高 72px、封面 48px）与封面取色降饱和公式。

**不采纳**
- 元素级毛玻璃 `backdrop-blur`：GPUI 无此能力，用不透明色 + 单层阴影替代。
- mica / acrylic 五档窗口材质 UI：移植后大半选项无法实现，会变成假开关。
- 多层长阴影照抄：能做但几何 tessellation 开销与观感不划算，单层小半径即可。
- 全局 500ms 慢过渡：原生窗口里显得拖沓。
- 身份键模糊匹配（跨路径认同一首歌）：与 sonvel「path 唯一键 + 存储层发 ID」冲突。
- 曲库统计拉到 Rust 端全表计数：反面教材，sonvel 的 SQL 聚合更快。

---
## 1. 项目定位与硬约束

- 平台：Windows 桌面，仅面向 Windows。
- 技术：纯 Rust，不使用 Web 技术（不用 Tauri / Electron / WebView）。
- UI：gpui-kit（内含固定版本 GPUI）；不直接依赖 crates.io 上陈旧的官方 GPUI crate。
- **内存与体积：不设硬性数值门槛**。原则是「不影响启动、滚动、播放体验的前提下尽可能低」，出现内存回归以实测对比判断，不做为达标而牺牲体验的优化（当前 Release 实测峰值 45.9MB，见 11 节）。
- 音频：rodio + symphonia，不打包 FFmpeg；目标格式 MP3 / FLAC / M4A / OGG / WAV。
- 质量目标：满足长期维护要求，重视流畅度、功能、分层、稳定性与规范。

### 1.1 协作方式（强制，D-08）

**命令边界**

| 谁 | 可执行 |
|---|---|
| AI 助手 | **验证四件套**：`cargo check --all-targets`、`cargo clippy --all-targets -- -D warnings`、`cargo fmt --all --check`、`cargo test --all-targets` |
| **用户** | `cargo run`（程序层面的实机验证）、`cargo build`、`dev.ps1` |

- **分工固定（2026-12-07 用户确认）**：四件套由助手在每次改动后**自行跑完并回执**，用户不再代跑测试；用户只负责 `cargo run` 实机验证交互、观感与音质。
- 助手**不得**运行 `cargo run` / `cargo build`，也不得创建临时工程或启动程序。
- **禁止提权**：严禁 `sudo` / `runas` / 管理员权限执行任何命令。遇到权限错误（如 os error 5）立即停止并汇报，不得擅自提升 ACL 或更改文件权限。
- 不创建临时项目、验证工程或 sandbox 副本；验证代码只写进正式项目。

**推进节奏**

- 每次只处理用户当前确认的**一项**任务，完成后立即停止并回执，绝不连续推进。
- 拒绝过度设计：允许保留中间状态，优先保证编译通过。
- 不擅自重命名已有变量、不修改任务范围外的文件；发现前置条件缺失就停下来问。

**固定回执格式**

1. **修改文件**：列出被修改 / 新增的文件。
2. **核心改动**：简述改了哪个签名、加了哪个结构体（不贴大段代码）。
3. **验证结果**：贴验证四件套结果（check / clippy / fmt / test），失败项要贴具体报错。
4. **等待确认**：明确说明本步已完成，是否继续下一步。

**版本控制**

- 项目已纳入 Git（`main` 分支），基线标签 `baseline-v0.0.1`（P0–P5 完成、体检通过的状态），版本标签 `v0.0.2`（本次发布）。
- 每次改动前工作区应干净；改坏了用 `git checkout .` 撤销，需要回到基线用 `git reset --hard baseline-v0.0.1`。
- `.gitattributes` 已锁定 LF 换行（`dev.ps1` 除外），避免 Windows 下 `core.autocrlf` 制造整文件假差异。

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
| D-03 | 外观客制化延后 | 当前仅提供 Dark / Light 预设；自定义列表背景与控件类型留待后续讨论 |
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
| D-16 | 单一文档来源 | 原 `Agent 接手开发规范.md` 已并入本文并删除，禁止再拆出第二份规范 |
| D-17 | 状态只在一处维护 | 阶段进度与下一步只写第 0 节，其余章节不重复声明完成状态 |

---

## 4. 架构

### 4.1 分层与依赖方向

```text
UI (gpui-kit Views / Components / Theme)
  ↓ Props、Callback、Action
Application (LibraryService)
  ↓
Domain (实体 / 值对象 / Ports traits / 领域事件)
  ↑
Infrastructure (SQLite / Scanner + lofty / rodio / 系统集成)
```

- 基础设施实现领域定义的 trait；依赖方向保持单向。
- 领域层不得依赖 `gpui_kit`、`rusqlite`、`rodio` 等外部实现类型。
- 应用层编排用例，不写 SQL、不接触 UI。
- UI 通过 `LibraryService` 等应用接口请求能力；不直接访问数据库或文件系统。
- 后台状态通知通过 `AppEvent` 回到 UI；UI 控制播放时只发送 `PlayerCommand`，不接触 Actor 内部资源。
- `render()` 只读取状态并生成视图；不得执行 IO、数据库查询、图片解码、解码封面、计算 debounce 或进行耗时查询。

### 4.2 当前目录职责

```text
src/
  lib.rs
  base/            id.rs  time.rs  config.rs（多级降级）  bus.rs（AppEvent 有界总线 + 节流）
  domain/          audio_format.rs  error.rs  ports.rs（TrackRepository / TrackScanner / AudioOutputPort）  track.rs
  application/     library.rs（分页查询、扫描编排、死链清理、正在播放详情）
  infrastructure/  db/(connection, migrations, track_repo)
                  scanner/(mod, tag_reader)  player/(mod PlayerActor, rodio_output 端口实现)
                  system/(tray, hotkey)  image_loader.rs（内嵌封面提取）
  ui/              app.rs（组合根）  context.rs（ThemeTokens）  state.rs（UiState / NowPlayingState）
                  actions.rs  theme.rs
                  components/(now_playing, immersive_view, track_list, thumbnail,
                              player_bar, progress_bar, queue_panel, settings_view,
                              hotkey_settings, top_bar, right_panel, sidebar, search_box)
  main.rs          读配置、装配服务、开窗、初始化日志
tests/             扫描 / 迁移一致性集成测试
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

- `AppEvent` 是跨线程通知通道；后台任务不直接访问 UI。总线采用**非阻塞双通道**：关键事件（播放状态变化、播放结束/失败、Seek 完成、曲库变更）走**无界通道**，后台线程永不阻塞、事件永不丢弃；进度事件（`PlaybackProgress`）走 `bounded(100)`，满了直接丢弃（下一帧必有新值）。发送时分配全局序号，消费端 `EventReceiver::drain` 按序号归并两通道，**先后顺序与单通道时一致**，不会出现「旧进度覆盖新状态」。
- `AppEvent` 只保留**确有消费端**的变体。2026-12-07 清债删除了 `ScanStarted` / `ScanProgress` / `ScanFinished` / `TrackChanged` / `TrackRejected`：它们要么没有生产端，要么发出去没人接，属于纯空转。新增事件时先确认消费端在哪，不要先建通道再找用途。
- 播放命令通过专用 `PlayerCommand` 通道进入 `PlayerActor`；输出流与 `Sink` 只由 Actor 线程持有。Actor 仅依赖 `Box<dyn AudioOutputPort>`，具体实现为 `RodioAudioOutput`；因 `OutputStream` 不 `Send`，端口在 Actor 专属线程内实例化，外部无法接触 `rodio` 类型。Seek 在 Actor 内清空 Sink、重开当前文件并通过 `Source::skip_duration` 重建解码源；Actor 记录偏移用于进度快照。带请求 ID 的 Seek 完成事件用于确认进度条解锁，丢弃旧进度和过期确认。用户 Stop 与自然结束使用不同事件语义，避免手动停止触发自动连播。
- 播放状态机为 `Stopped / Loading / Playing / Paused / Error`：`play()` 先进入 `Loading`，成功转 `Playing`；解码或设备失败时发出 `PlaybackFailed { path, reason }` 并停在 `Error`，与用户主动 Stop 区分。首次播放失败会调用 `AudioOutputPort::recover()` 重建输出流并重试一次，用于默认设备切换或拔出后的恢复。UI 发送播放命令统一使用 `send_timeout(50ms)`，Actor 卡顿时返回错误而不是冻结界面。
- 托盘菜单回调只向 `AppEvent` 发送命令，UI 事件泵在 UI 线程执行窗口及播放操作；托盘句柄由 GPUI App Global 持有，随应用生命周期释放。托盘依赖精确锁定为 `tray-icon = 0.24.2`，关闭默认 features。
- 全局快捷键 manager 与 Windows 消息泵同属专用线程；该线程通过 `AppEvent::HotkeyPressed` 通知 UI。`HotkeyCommand` 更新应用内/全局映射并控制捕获暂停、窗口激活状态；窗口聚焦时，冲突的全局注册会暂时让位给应用内按键。
- Config 分别持久化 `app_hotkeys` 与 `global_hotkeys` 两张 `HashMap<HotkeyAction, String>`。应用内默认绑定 Space、Ctrl+Left/Right、Left/Right、Ctrl+Up/Down。全局默认**只给三个**：播放/暂停 `Ctrl+Alt+Space`、上一首 `Ctrl+Alt+Left`、下一首 `Ctrl+Alt+Right`，其余动作默认留空、由用户在设置页按需配置；全局键不再从应用内绑定推导（旧推导会让上一首/快退、下一首/快进归一成同一组合键），且至少要求三键组合。配置 v2 → v3 升级时只清理仍等于旧推导值的重复项，用户手改过的绑定保留，主动清空后也不会被回填。
- 应用内按键由 Root 的 GPUI `on_key_down` 处理，并忽略 `KeyDownEvent::is_held` 重复事件；搜索框获得焦点或快捷键正在捕获时不处理，避免影响文本输入。设置页分为两个可滚动区块，支持捕获、清除、分区还原默认、重复校验及显式保存。
- 焦点管理：Root 持有 `FocusHandle` 并实现 `Focusable`，根容器 `.track_focus()`；点击列表 / 空白处时 `window.focus(&root_focus, app)` 显式把焦点归还 Root，不再调用 `window.blur(cx)`。后者会让整个窗口失焦，导致应用内快捷键失效。
- 快捷键保存前通过 `HotkeyCommand::ProbeBindings` 预检：后台临时卸载当前全局热键、试注册候选键位、全部注销并恢复原配置；注册失败则拦截保存并提示「注册失败（可能被其他软件占用）」，不写配置。设置页另提供「清空全部全局快捷键」按钮，走同一保存 / 预检链路作为冲突退路。运行期注册失败通过 `AppEvent::HotkeyRegistrationFailed` 返回 UI，并以红色提示。
- `Throttled` 用于发送侧节流高频事件；扫描器内部仍按 10Hz 节流进度回调，但该回调当前没有消费端（界面未做进度条）。
- 不引入 tokio；后台工作使用 GPUI 后台执行器或专用线程，避免阻塞 UI executor。

### 5.3 配置与数据目录

- 配置读取失败时备份损坏文件为 `.bad`；配置写入采用临时文件与重命名。
- 快捷键配置随 Config TOML 保存；global-hotkey 精确锁定为 `0.11.0`，Windows 消息泵所需 `windows-sys = 0.61.2` 限定在 `cfg(windows)` 并只开启必要 features。
- 数据目录按 `%LOCALAPPDATA%\sonvel` → Roaming → Documents → 当前目录 `.sonvel_data` 降级。
- 创建目录失败时记录原因并尝试下一路径；全部失败时返回明确错误，不 panic、不要求管理员权限。
- 日志同时写 stdout 与文件：由 `tracing_appender` 按天轮转（`Rotation::DAILY`），保留最近 7 天，`WorkerGuard` 存活至进程结束。每条日志带线程 ID 与线程名，扫描任务额外带 `library_scan` span，便于把后台任务与 UI 事件串起来排查。
- 日志路径：`%LOCALAPPDATA%\sonvel\logs\` → 当前目录 `.sonvel_data\logs` → 临时目录 `sonvel\logs` 逐级降级。
- SQLite 打开失败时（含只读、被占用、权限不足）**只记录 `tracing::error!` 并向上抛出**，**绝不自动删除 `-wal` / `-shm`**——这两个文件里可能还有尚未 checkpoint 的已提交事务，删除等于丢用户数据。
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
- **扫描互斥**：`LibraryService` 用 `AtomicBool` + RAII `ScanGuard`（`compare_exchange` 抢闸、`Drop` 释放）保证同一时刻只有一次扫描。两次并发扫描各持一份 `seen_paths`，会把对方刚入库的记录当成「文件已删除」清掉，因此第二个请求直接返回 `LibraryError::ScanAlreadyRunning`：启动扫描静默跳过，设置页扫描提示「曲库正在扫描中，请稍候」。
- **扫描完成刷新**：`LibraryService` 在扫描末尾发 `AppEvent::LibraryChanged`，`Root::apply_event` 消费后调用 `UiState::reload_library()` 重拉第一页。该方法只重置分页（清列表与游标、推进 `library_generation`），**保留当前搜索词与 `play_queue`**——用户正在搜索或播放时，扫描结束不应把搜索结果和队列一起清掉。手动扫描由 `scan_library` 自行收尾，事件侧检测到 `is_scanning` 就跳过，避免两条路径互相推进代次、作废对方的加载结果。

### 5.5 UI 性能与交互

- `ProgressBarState` 是最小 Entity，只保存进度值和拖动状态；时间文本与进度条分离。
- `PlayerBarState` 与曲库 `UiState` 分离；高频播放快照只重绘播放条/进度条，播放时间文本按整秒变化更新。
- 进度条轨道使用主题 `border`，播放进度与滑块使用主题 `accent`，确保暗色主题下保持可见且不硬编码颜色。
- 进度条用 GPUI Window 级 mouse move/up 监听持续处理拖动；Windows 后端在按下时捕获鼠标，即使鼠标移出进度条或应用窗口仍能收到移动与释放事件。寻轨进度只按鼠标 X 和进度条实际 bounds 映射。
- 播放队列是 `UiState.play_queue`（真实播放顺序，随机模式在生成队列时就已打乱，因此面板显示与「下一首」永远一致）；分页期间的下一首请求暂存为 pending navigation，页面追加后恢复。列表循环、单曲循环和随机模式由 `UiState` 计算，随机模式使用精确锁定的 `rand`；随机上一首从有界播放历史栈回退。
- `play_queue` 上限 `MAX_PLAY_QUEUE = 1000`：翻页追加后调用 `trim_play_queue()` 收敛，**只截当前曲目之前**（已播部分）并同步左移 `queue_index`；极端情况（当前曲目就在队头、可删部分不够）改为截尾，绝不把正在播放的曲目挤出队列。
- 播放取曲采用三级查找：`loaded_tracks` → `play_queue` → `LibraryService::get_track_summary`（异步查库兜底）。队列项即使已滑出 600 条列表窗口也能直接播；内存里确实没有时（如搜索把当前曲目过滤出列表）回库取一次读模型，不静默丢弃播放请求。异步兜底期间用 `play_intent_seq` 代次校验，用户连点不会出现「先点的后播」。
- 播放路径查找由后台执行器处理，播放请求使用代次校验丢弃过期结果；自然播放结束还会核对当前播放代次，用户切歌或主动 Stop 后不会误触发旧曲目的自动连播。
- 进度条拖动只更新独立 `ProgressBarState`；松开鼠标时才发送一次 Seek 命令。播放/暂停、上一首/下一首、模式切换和音量调整均只通过 `PlayerCommand` 控制 Actor；`PlayerCommand::Stop` 仍在 Actor 层保留，但界面自 2026-12-04 起不再提供停止按钮。
- 当前播放曲目在虚拟列表中高亮；高频进度快照不会更新曲库 `UiState`，避免触发整表重绘。
- `SearchBoxState` 是独立 Entity，输入后防抖 150ms，再调用 `UiState::apply_search`。
- `apply_search` 清空旧结果并重置分页；后续分页延续当前关键词。generation 校验避免旧页覆盖新查询或扫描结果。
- 设置页从系统目录选择器接收音乐目录，将路径保存到 Config；扫描只对当前选定目录调用 `LibraryService`。
- 扫描在后台执行；按钮显示扫描状态并防止重复启动。完成后刷新曲库分页。
- 空曲库有「音乐库为空」引导；搜索无结果显示对应关键词提示。
- 曲目列表列宽使用 5% / 35% / 30% / 20% / 10% 的显式百分比：序号、标题（内含 32px 封面）、艺人、专辑、时长；行高统一取 `row_height`，长文本一律截断，避免 `uniform_list` 内 flex 宽度塌缩。
- 列表悬停背景使用 `tokens.hover`；当前播放行常驻背景按主题取 `tokens.foreground.opacity()`（暗色 0.20 / 悬浮 0.28，浅色 0.16 / 悬浮 0.24），标题与序号加粗并统一用 `tokens.foreground`（暗色近白、浅色近黑），避免 `accent` 在明暗主题下明度反向导致隐形。列表背景跟随 `tokens.background`，根容器 `overflow_hidden()` 防止越界遮挡。
- 列表封面缩略图由 `ThumbnailStore` 在后台经 `image_loader` + `decode_cover` 提取解码：按 `TrackId` 去重；解码前等比缩放到 64×64（右侧大图 512×512），LRU 上限 500；同时最多 8 个解码任务，超限的行保持占位并在下次渲染重试。每次加载带 generation，LRU 淘汰时标记取消，过期结果直接丢弃。行是独立 Entity，只订阅自身缩略图，加载完成只通知该行；`render()` 不含磁盘 IO 或图片解码。
- 正在播放封面由 `infrastructure/image_loader` 用 lofty 读取内嵌图片，后台任务完成缩放解码后交给独立 `NowPlayingState`；`render()` 不做文件 IO，generation 防止快速切歌串图。
- 主题切换使用 gpui-kit `ThemeRegistry` 内置的 Dark / Light 默认主题：`Config.theme` 持久化选择，设置页「外观」卡片调用 `Theme::change`，全局 `ThemeTokens` 重新生成并刷新窗口。
- 顶栏为三段式等宽布局：左侧折叠左栏 + 返回 + 软件名，中间搜索框窗口级居中，右侧折叠右栏贴最右；按钮统一使用内联 Lucide 矢量图标。返回按钮依据 `nav_history` 是否为空禁用。
- 统一错误提示：Root 持有单条 toast，`show_toast` 写入后 4 秒自动清除，新提示替换旧提示；渲染为顶部居中浮层，使用 `tokens.danger`。播放失败（`PlaybackFailed`）与扫描失败（`ScanFailed`）统一走这里；失败原因在 Actor 层映射为中文，终端仍保留完整日志。
- 左侧导航栏与右侧播放面板均可折叠；主内容区保持 `flex_1`。右侧面板头部为三段式：视图切换、标题、全屏 + 收起；全屏页是绝对定位覆盖层，复用 `cover_art` / `track_info`，支持按钮与 `Esc` 退出，不销毁三栏组件树。
- 主题通过 `Copy` 类型 `ThemeTokens` 下发；颜色、字号、圆角不得在组件中裸取主题或硬编码颜色。

---

### 5.5.1 播放条

- 高度 72px，三段式：左侧封面 + 曲目信息、右侧音量、中间控制簇用**绝对定位居中**——两侧内容宽度变化不会让控制簇偏移。
- 左侧封面直接复用 `now_playing::cover_art`，与右侧「正在播放」面板共用同一张已解码图，不重复解码；这一块同时是**进入沉浸页的唯一入口**（带 hover 底色与手型光标，点击 toggle 进出）。
- 控制簇：播放模式 / 上一首 / 播放-暂停（38px 圆形主按钮）/ 下一首。播放键用前景色底 + 背景色图标，浅色主题下圆形不会隐形；播放三角补 1px 左偏移居中。
- **进度层贴在播放条顶边**，是 14px 高的绝对定位覆盖层（视觉 2px），不占布局高度：悬浮/拖动时变 4px 并显示实心滑块，同时浮出「当前 / 总时长」气泡；气泡左右各留 6% 余量避免贴边被裁。
- **音量**：图标 + 96px 横向滑块，与进度条共用「悬浮变粗 → 拖动」的手感（音量 2→3px，进度 2→4px）；图标按电平切换静音打叉 / 小喇叭 / 大喇叭；悬浮与拖动时浮出「音量 42%」。
- 进度与音量统一使用前景色系（轨道 18%/28%、填充 75%、滑块实心前景色），不依赖主题 `accent`，深浅主题对比一致。
- 鼠标悬停在音量条上滚动滚轮可调音量（上滚 +5%、下滚 −5%；实测向上滚 `delta` 为负，代码里做了取反）。
- 快捷键调音量 / 进度时，`UiState::show_osd` 在窗口底部上方居中浮出 1.2 秒提示（`size_full + items_end + pb(84)`，保证整窗居中）；**仅在窗口聚焦时显示**，全局快捷键在失焦状态下只执行动作。
- 控制簇左右两组固定等宽 76px，中间的播放键才落在窗口中心线上——四个按钮直接排开会让播放键右偏约 21px，导致与快捷键浮层、进度条中点对不齐。

### 5.7 歌词解析（D1 基础设施）

- 数据模型在 `domain/lyrics.rs`：`LyricLine { start, end, words, translated_content }`、`Lyrics { lines }`（按时间升序），并提供 `index_at(position)` 供渲染做二分查找；**不含任何 UI 类型**。
- 解析在 `infrastructure/lyrics.rs`，统一入口：
  ```rust
  pub fn load_lyrics(audio_path: &Path) -> Result<Option<Lyrics>, LyricsError>
  ```
  优先级：同名 `.lrc` 文件 → 音频内嵌标签；两者都没有返回 `Ok(None)`（没有歌词不是错误），只有真正的 IO 失败才返回 `Err`。
- `.lrc` 支持：`[mm:ss]` / `.x` / `.xx` / `.xxx`，也接受 `[mm:ss:xx]`；一行多个时间标签；`[offset:±ms]`（先整体扫一遍再应用，避免 offset 写在文件末尾时前面行没生效）；`[ti:]` 等元数据行与空行跳过。
- **编码**：先按 UTF-8 解码，失败回退 GB18030（GBK 超集）。中文歌词文件大量是 GBK，只按 UTF-8 会整篇乱码。为此引入直接依赖 `encoding_rs`（本就在依赖树中）。
- 内嵌标签：`ItemKey::Lyrics`，回退 `ItemKey::UnsyncLyrics`；标签读取失败只打 `debug` 并返回 `Ok(None)`，不影响曲目本身。
- 已知边界：无时间戳的纯文本内嵌歌词（部分 USLT）解析后为空，当前按「没有歌词」处理；要显示这类歌词需另设计非同步歌词的滚动策略。
- **健壮性**：歌词是外部不可信输入。`parse_timestamp` 全程使用 `checked_mul` / `checked_add`，超长分钟数（如 `[999999999999999:00]`）溢出时返回 `None`，该行按「无法识别的时间戳」跳过——绝不允许溢出 panic（`unwrap_used` / `expect_used` / `panic` 已在 `Cargo.toml` 中 deny）。

### 5.7.1 逐字歌词与 LyricsView

- 模型：`LyricWord { start, end, text }`、`LyricLine { start, end, words }`；纯逐行 LRC 由解析器补成「一个词覆盖整行」，渲染层只处理一种结构。`Lyrics::index_at` / `word_index_at` 都是二分，词判定只看 `start`（已唱但没唱完的词保持高亮，避免抖动闪烁）。
- 解析：增强型 `<mm:ss.xx>词` 按标签拆词；`<` 后不是时间戳时整行按普通文本处理（歌词里出现 `1<2` 不会误拆）。词尾 = 下一个词起点，行尾 = 下一行起点，最后一行补 5 秒。
- 模式：`config::LyricsMode { Line, Word }` 持久化在 Config，经 `ThemeTokens.lyrics_mode` 按帧下发给组件；切换只写 Config + 触发重绘，不重启。
- **高频隔离**：`LyricsView::set_position` 只在 active_line / active_word 变化时 `notify`；进度回调每秒多次但几乎不触发重排。
- **固定行高 + 强制居中**：每行 `40px`、单行 `truncate`，不允许换行撑高。偏移量直接算：
  `offset = -(index * 40 + 20 - viewport / 2)`，再按 `0..=content - viewport` 夹住。瞬移到位，不存在"先估高再修正"的抖动。
- 手动滚动后 2 秒内不抢滚动条（`on_scroll` 记 `manual_scroll_until`），期间只更新高亮。
- 模式切换的重绘隔离在视图自身：`LyricsView::watch_config` 订阅 `Config`，只在 `lyrics_mode` 变化时 `notify`。**Root 不做全局订阅**——那会让几千条虚拟列表跟着重绘。
- **配色**：`Config.lyric_active_color` / `lyric_inactive_color`（`#RRGGBB` 或 `None`）；`ThemeTokens` 在构建时解析并回退到 `accent` / `muted_foreground`，解析失败也回退，**永远有可用颜色**。
- 设置页「外观 → 歌词样式」提供两排预设色块（跟随主题 / 白 / 蓝 / 绿 / 粉 / 橙），点击即写 Config；「跟随主题」即 `None`。
- 切歌到解析完成之间显示「歌词加载中…」，避免闪出「暂无歌词」误导用户。
- **点击跳转**：点击任意歌词行发送 `Seek(line.start)`，同时把 `manual_scroll_until` 推后 2 秒，避免刚点完就被自动居中拉回。无音频设备时 `send_seek_from_control` 直接返回（静默，不报错、不发命令）。
- **翻页竞态防护**：`pending_page_generation` 记录发起翻页时的 `queue_generation`；用户切歌、重建队列时推进代次，`resolve_pending_next_track` 先校验代次，过期就整批丢弃旧翻页结果，不追加到新队列。
- **顺序模式续播**：队列播到队尾且 `has_more_tracks()` 为真时，`next_track_candidate` 返回 `None` 触发 `load_next_page`；翻页完成后 `resolve_pending_next_track` 把新加载且不在队列里的曲目按列表顺序追加到队尾，再继续取下一首。只有确实没有更多曲目才回绕。
- **翻译歌词**：`LyricLine.translated_content: Option<String>`。解析只做翻译、不做对唱：同时间戳的第二行视为翻译；单行 `原文 / 翻译`（或全角 `／`）也可拆分，仅在恰好两段且都非空时生效。
- **三种显示模式**：`LyricsDisplayMode::{Original, Bilingual, Translation}` 持久化在 Config，经 `ThemeTokens` 下发，头部语言图标循环切换。Translation 无翻译时回退原文；Bilingual 主行 15px、副行 13px 且 0.8 透明度。
- **居中高度**：行高按模式固定（单/翻译 40px，双语 56px），`refresh_layout()` 预计算 `line_tops` 前缀和；居中时查表 + `line_height/2 - viewport/2`，渲染中不累加、不测布局。
- **真实播放队列**：`UiState.play_queue: Vec<TrackSummary>` + `queue_index`。用户点了队列外的歌才重建（顺序模式=当前列表切片；随机模式=打乱且用户点的那首置顶），翻页加载不会打断正在播放的队列；切换播放模式也会立即重建，保证「下一首」与面板显示一致。`next_track_candidate` / `request_previous_track` 队列非空时只认队列，队列为空才回退到旧行为（首次播放前）。
- 面板宽度 360px；队列行：序号 / 标题 / 歌手 / 时长，当前曲目 accent 高亮。
- **沉浸页（P4 大修）**：覆盖层铺满全窗口（`bottom_0` + `occlude`），Root 在沉浸态不再生成 mini bar，而是把**同一个 `PlayerBarView` Entity** 挂到沉浸页底部悬浮显示——控件位置与功能不变，只有背景变成全屏。右下角控制簇（内联 SVG）可切换播放条显隐，并打开歌词菜单（内容：原文/双语/翻译；高亮：逐行/逐字）。顶部无分割线，左上 ChevronDown 退出、右上 ArrowRight 暂作返回主界面（为将来右滑收起预留）。行高与歌词模式从 Config 读取，菜单选中态只重绘沉浸页自身。
- **右侧面板视图切换**：头部右侧按钮在 `NowPlaying ↔ Queue` 之间切换（`UiState::toggle_right_panel_view`，不会切到隐藏态）；队列数据取 `UiState.loaded_tracks`，行点击复用 `request_track_play`。

### 5.6 窗口外壳与图标

- 窗口为**自绘标题栏**：`WindowOptions.titlebar = Some(TitlebarOptions { appears_transparent: true, .. })` 配合 `app_owns_titlebar_drag = true`，系统标题栏不再绘制。
- 顶部为**两行结构**：
  - 第一行 `components/title_bar.rs`（34px）：左端折叠左栏按钮、中间拖拽区、右端最小化 / 最大化-还原 / 关闭；
  - 第二行 `components/top_bar.rs`（52px）：返回、品牌、窗口级居中搜索框、折叠右栏。
  - 拆成两行是刻意的：搜索框的窗口级居中与右栏按钮位置都依赖 `top_bar` 的三段式等宽布局，合并成一行需要重做这些定位。
- 交互全部交给系统：给元素标注 `WindowControlArea::{Drag, Min, Max, Close}`，GPUI 在 Windows 上翻译成 `WM_NCHITTEST`（`HTCAPTION` / `HTMINBUTTON` / `HTMAXBUTTON` / `HTCLOSE`），因此拖动、双击最大化、Aero Snap 与三个窗口按钮的点击都**不需要写 Win32**；边缘缩放由 `is_resizable` 保留的 `WS_THICKFRAME` 提供。
- 拖拽区只覆盖按钮之间的空白，按钮不得包进 `Drag` 命中区，否则点按钮会变成拖窗口。
- 图标来自 `gpui-kit-assets`（Lucide）：默认打包 106 个，必须在 `main` 中注册 `with_assets(Assets::new(""))`，否则**所有图标都加载不出来**。`icons/x.svg`（关闭）与「还原」不在默认清单内，用 `Icon::default().data(...)` 内联同一套 Lucide 路径，避免为几个图标把 1800 多个资源塞进二进制。
- 图标颜色继承容器 `text_color`，所以只需 `ThemeTokens`；**所有图标入口统一走 `common::icon_button` + `IconButtonSpec`**（自带悬停反馈与含快捷键徽章的悬浮提示），禁止在别处重复拼装「图标 + tooltip」。
- 还原图标依赖 `window.is_maximized()`；沉浸式全屏是 `absolute + size_full + occlude` 覆盖层，会盖住标题栏，切换全屏不需要额外隐藏标题栏。
- 已知待验：命中区返回 `HTMINBUTTON` 等之后客户端可能收不到鼠标移动，窗口按钮的 hover 高亮可能不生效（纯视觉，不影响点击）。

## 6. 代码规范

### 6.0 工程原则（D-10）

- **可扩展性**：依赖倒置、接口先行；模块边界清晰。
- **稳定性**：错误显式传播；库代码禁止 `unwrap` / `expect` / `panic`；后台资源与状态流转有界、可恢复。
- **可维护性**：View 不承担业务逻辑；避免临时补丁和重复样式。
- **工程纪律**：统一命名、`tracing` 日志、测试与 CI；跨层调用或依赖变更说明理由。
- CI 在 `windows-latest` 执行 `cargo fmt --all --check`、`cargo clippy --all-targets -- -D warnings`、`cargo check --all-targets`、`cargo test --all-targets`；合并前必须全绿。

### 6.1 语言与工具

- Edition 2024，MSRV 1.89+。
- `rustfmt.toml`：`max_width = 100`。
- Clippy 使用 `-D warnings`，额外 deny `unwrap_used`、`expect_used`、`panic`、`print_stdout`。
- 错误使用 `thiserror`；`anyhow` 仅限 `main.rs` 和测试。公共函数返回 `Result`。
- 默认可见性 `pub(crate)`；trait 命名 `XxxRepository` / `XxxPort`，服务命名 `XxxService`。
- 日志统一使用 `tracing`；库代码禁止 `println!`（`main.rs` 启动失败兜底允许 `eprintln!`）。
- 依赖精确版本锁定并提交 `Cargo.lock`。

### 6.2 红线（违反即回退）

1. **render 纯函数**：禁止在 `render()` 内做 IO、读写数据库、判断时间（debounce）或发异步请求。
2. **状态不跨层**：严禁把 `&UiContext` 传给子组件；组件只接收具体 `props` 与 `Callback`。UI 只能发 Action，不能直接改底层业务状态。
3. **主题不外泄**：组件内禁止硬编码颜色，禁止直接调用 `cx.theme()`，只用外部传入的 `ThemeTokens`。
4. **无 tokio**：必须使用 GPUI 自带 `background_executor` 或专用线程。
5. **无 panic 面**：库代码禁止 `unwrap()` / `expect()` / `println!()`。
6. **不提权**：见 1.1。
7. **通道必须有界**：不得用无界通道规避背压。

---

## 7. 设计系统、编译与性能

### 7.1 Token 驱动

- 主题由组合根读取并通过 `ThemeTokens` 下发。
- 组件内严禁调用 `cx.theme()`；颜色、字号、圆角使用 tokens 或 props。

### 7.2 编译与依赖锁

- `Cargo.toml` 直接依赖使用 `=` 精确锁定版本；依赖升级由人工执行 `cargo update`（已移除 Dependabot 配置）。
- **工具链锁定**：`rust-toolchain.toml` 固定为 `1.99.1`（= 最近一次四件套通过的版本），`.github/workflows/ci.yml` 的 `toolchain` 必须同步。依赖全锁、工具链却跟随 stable 的话，新版本新增的 clippy lint 会让 `clippy -D warnings` 在没有任何代码改动时突然失败。升级方式：改这两处 → 重跑四件套 → 单独提交。
- `Cargo.toml` 的 `rust-version = "1.89"` 声明的是**最低支持版本**，与上面锁定的**验证版本**是两件事。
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

## 7.4 UI 规范来源与解读规则

**唯一权威来源**：`C:\Users\Han\Desktop\KaiFa\sonvel-ui`（"回声 Echo" UI 套件）。

| 路径 | 内容 | 可信度 |
|---|---|---|
| `src/01_head.html` | 全部 CSS：令牌、组件、布局 | **权威**，数值取自这里 |
| `src/01b_extra.html` | 补充组件（拼贴封面、排行榜、标签页、迷你窗） | 权威 |
| `src/02_body.html` | 51 个 SVG 图标 symbol 定义 | 权威 |
| `src/03_core.js` / `04_screens.js` | 组件 JS 与 17 屏结构 | 权威（结构） |
| `README.md` | 令牌表、字阶、gpui-kit 映射 | 参考（有简化） |
| `index.html` | **构建产物**（`build.py` 合并，GBK 编码） | 不要直接读，中文会乱码 |
| `png/*.png` | 1:1 截图（1440×900 @2x） | 辅助目测 |

**解读规则**：

1. **以 CSS 源码为准，不以截图为准**。截图会因缩放失真；曾按截图误判"标题列很窄"，实际 CSS 是 `1fr`，1440px 宽下为 730px（占 65%）。
2. 改稿后用 `python3 build.py` 重新合并 `index.html`；`src/` 分片是 UTF-8，合并产物是 GBK。
3. 设计稿的部分数值（`.badge` 5px、`.kbd` 5px、`.brand-mark` 7px、`.pl-dot` 2px）在"圆角五档"之外——**这些是设计稿写死的具体值，优先于通用档位**。

---

## 7.5 设计令牌（完整表）

**颜色**——亮/暗两套，结构相同，只换变量值。

| 令牌 | 亮色 | 暗色 | 用途 |
|---|---|---|---|
| `bg` | `#FFFFFF` | `#0B0B0D` | 页面底色 |
| `bg-sunken` | `#F6F6F7` | `#0E0E10` | 侧栏、下沉区域 |
| `surface` | `#FFFFFF` | `#141416` | 卡片、面板 |
| `surface-2` | `#F4F4F5` | `#1A1A1D` | 次级面板、输入框底 |
| `surface-3` | `#EDEDEF` | `#222226` | 三级面板、轨道 |
| `surface-hover` | `rgba(16,16,18,.045)` | `rgba(255,255,255,.055)` | 悬停叠加 |
| `surface-active` | `rgba(16,16,18,.075)` | `rgba(255,255,255,.09)` | 按下叠加 |
| `border` | `#E7E7EA` | `#26262A` | 常规分隔线 |
| `border-strong` | `#D3D3D9` | `#34343A` | 强调边框、键帽 |
| `text` | `#101012` | `#F5F5F7` | 主文字 |
| `text-2` | `#5F5F68` | `#9E9EA8` | 次级文字 |
| `text-3` | `#8B8B95` | `#6C6C76` | 三级文字 |
| `text-4` | `#B3B3BC` | `#4C4C55` | 禁用 / 歌词未播行 |
| `accent` | `#E14A1B` | `#FF6A45` | 强调色 |
| `accent-hover` | `#C93F13` | `#FF8059` | 强调色悬停 |
| `accent-fg` | `#FFFFFF` | `#17110D` | 强调色上的前景 |
| `accent-soft` | `rgba(225,74,27,.09)` | `rgba(255,106,69,.13)` | 选中底、徽章底 |
| `accent-line` | `rgba(225,74,27,.28)` | `rgba(255,106,69,.32)` | 聚焦边框 |
| `scrim` | `rgba(16,16,18,.34)` | `rgba(0,0,0,.6)` | 遮罩 |
| `chrome` | `rgba(255,255,255,.78)` | `rgba(18,18,20,.76)` | 顶栏 / 播放条底 |

**阴影**：`shadow-1` 微（卡片）、`shadow-2` 中（悬浮、封面）、`shadow-3` 大（浮层、弹窗）。

**强调色语义（硬约束）**：只用于 ①当前播放 ②选中态 ③播放类主操作 ④焦点环。**单屏占比 ≤ 5%**。

---

## 7.6 字阶与字体

| 级别 | 字号 / 行高 / 字重 | 用途 |
|---|---|---|
| Display | 28 / 34 / 700 | 页面标题 |
| H1 | 22 / 28 / 700 | 详情页标题 |
| H2 | 17 / 24 / 700 | 区块标题 |
| H3 | 15 / 20 / 600 | 卡片标题 |
| Body | 14 / 20 / 400 | 正文、列表主文本 |
| Small | 13 / 18 / 400 | 辅助文本、导航项 |
| Caption | 12 / 16 / 400 | 说明、副行 |
| Micro | 11 / 14 / 600 | 分组标签、徽章、序号 |

**字体族（设计稿）**：

- 西文 `Outfit`（300/400/500/600/700）
- 中文 `Noto Sans CJK SC` / `PingFang SC` / `Microsoft YaHei`
- 数字与时间码 `JetBrains Mono`，启用 `font-variant-numeric: tabular-nums`

**本项目实际回退链**（本机没有 Outfit / JetBrains Mono）：

- 正文：`Noto Sans SC` → `Microsoft YaHei UI` → `Microsoft YaHei`
- 等宽：`JetBrains Mono` → `Cascadia Mono` → `Consolas`

字体由 `ui/theme.rs::install_app_fonts()` 用 `text_system().all_font_names()` 探测真实可用的那个，写入全局 `Theme`；**绝不写死不存在的字体名**（会让整窗退化成方框）。

**字号使用规范**：一律走 `ThemeTokens::font_display() / font_h1() / font_h2() / font_h3() / font_body() / font_small() / font_caption() / font_micro()`，禁止手写 `px(N * font_scale)`——手写容易漏乘缩放，导致部分文字不跟设置变。

---

## 7.7 间距、圆角、图标

**间距**：4px 栅格，`sp-1=4 / sp-2=8 / sp-3=12 / sp-4=16 / sp-5=20 / sp-6=24 / sp-7=32 / sp-8=40 / sp-9=48`。

**圆角**：

| 令牌 | 值 | 用途 |
|---|---|---|
| `r-1` | 6px | 控件：按钮、输入、导航项、表格行 |
| `r-2` | 10px | 卡片、封面、菜单、Toast |
| `r-3` | 14px | 面板、弹窗、专辑卡 |
| `r-4` | 20px | 大容器 |
| `r-full` | 999px | 胶囊、圆形 |

**设计稿另有写死的例外值**（不得强行归并到上面五档）：

- `5px`：`.badge` 徽章、`.kbd` 键帽、`.segmented button`
- `7px`：`.brand-mark` 品牌方块
- `2px`：`.pl-dot` 歌单小色块
- `3px`：`.demo` 演示条

**图标**：24×24 网格、`stroke-width: 1.7`、`round` 端点、`fill: none`、颜色继承 `currentColor`。
尺寸四档：`16 / 20 / 24 / 28px`（品牌 mark 例外 15px + 2.1 描边）。

**51 个图标路径**存放于设计稿 `src/02_body.html` 的 `<symbol id="i-xxx">`；本项目对应实现在 `src/ui/icons.rs`（内联 SVG 常量）。

---

## 7.8 组件规格（设计稿实测值）

| 组件 | 关键规格 |
|---|---|
| 按钮 `.btn` | 高 34、`padding 0 16`、`r-1`、字重 600；变体 primary / outline / ghost / icon；`active` 时 `scale(.98)` |
| 图标按钮 `.icon-btn` | 30×30、`r-1`；`active` 时转 accent |
| 输入 `.field` | 高 34、`r-1`、`surface-2` 底、**聚焦时边框转 `accent-line` + 底色转 `surface`** |
| 开关 `.switch` | 40×23、`r-full`；开时 accent 底 + 白滑块右移 17px |
| 分段 `.segmented` | 容器 `padding 3`、`r-1`；按钮高 26、`r 5px`、选中项 `surface` + `shadow-1` |
| 徽章 `.badge` | 高 20、`padding 0 7`、`r 5px`、Micro 字重 600 |
| 键帽 `.kbd` | 高 20、最小宽 20、`r 5px`、`border-strong`、**底边 2px**、等宽字体 |
| 曲目表 `.tr` | 高 **46**、`r-1`、`padding 0 12`；列 `34 / 1fr / 190 / 70 / 44`、`gap 12` |
| 表头 `.tr-head` | 高 **30**、Micro 字、`text-3`、**全大写 + `letter-spacing .06em`** |
| 表格行序号 `.tr-idx` | 等宽字体、13px、**居中** |
| 行内封面 | **34×34**、`r-1`、无阴影 |
| 播放条 `.player` | 高 92、三列 `minmax(220,1fr) / minmax(420,2fr) / minmax(220,1fr)`、`padding 0 20` |
| 播放键 `.tp-play` | 38×38 圆、`text` 底 + `bg` 图标、悬停 `scale(1.06)` |
| 进度条 `.progress` | 高 4、`r-full`、`surface-3` 轨；圆点 11px，**仅悬停显示** |
| 侧栏 `.sidebar` | 宽 **236**、`bg-sunken`、`padding 16 12`、`gap 20` |
| 导航项 `.nav-item` | 高 **34**、`r-1`、`padding 0 12`、Body 字号；选中 `accent-soft` + accent |
| 歌单项 `.pl-item` | 高 **30**、Small 字号、色块 8×8 `r 2px` |
| 命令面板 `.palette` | 宽 **560**、`r-3`、输入行高 48、项高 36、选中 `accent-soft` |
| 右键菜单 `.menu` | 最小宽 **196**、`r-2`、项高 32、`shadow-3` |
| Toast `.toast` | `text` 底 + `bg` 字、`r-2`、最小宽 280 |
| 空状态 `.empty` | 56px 圆形图标 + H2 标题 + Small 说明，`padding 48 24` |

---

## 7.9 动效

| 场景 | 时长 | 缓动 |
|---|---|---|
| 悬停反馈 | **120ms** | `cubic-bezier(.2,.7,.3,1)` |
| 浮层展开 | **180ms** | 同上 |
| 主题切换 | **280ms** | 同上 |

`cubic-bezier(.2,.7,.3,1)` 在 GPUI 里没有内置，由 `ui/theme.rs::cubic_bezier(x1,y1,x2,y2)` 实现（牛顿迭代反解）。

**约束**：只用于状态过渡，不做装饰性动画。列表滚动、波形绘制不做动效（空闲重绘红线）。

---

## 7.10 设计稿 ↔ 本项目 对照表

| 设计元素 | 设计稿 | 本项目实现 | 状态 |
|---|---|---|---|
| 窗口外壳 | `grid-rows: 44 / 1fr / 92` | 顶栏 44 + body flex_1 + 播放条 92 | 一致 |
| 侧栏宽度 | 236 | `SIDEBAR_WIDTH = 236` | 一致 |
| 色板 | 20 个令牌 | `Palette::for_mode` 全部实现 | 一致 |
| 字阶 | 8 级 | `type_scale` + `font_*()` | 一致 |
| 图标描边 | 1.7 | 全部 1.7（品牌 2.1） | 一致 |
| 圆角 | 6/10/14/20/999 | 同 + 设计稿例外值 3/5/7 | 一致 |
| 曲目表列宽 | 34 / 1fr / 190 / 70 / 44 | 同（`COL_*_W` + `COL_GAP`） | 一致 |
| 表格行高 | 46 | `AppTheme.row_height = 46` | 一致 |
| 行内两行结构 | 歌名 14 + 艺人 12 | 同 | 一致 |
| 播放中序号 | 波形图标 | `icons::WAVE` | 一致 |
| 搜索框 | 34 高 / `r 6` / 聚焦边框 | 同 + `Ctrl K` 键帽 | 一致（键帽为 Windows 适配） |
| 顶栏毛玻璃 | `backdrop-filter: blur` | **不透明** | 偏离（GPUI 无此能力） |
| 首页问候区/最近添加/排行 | 有 | **无**（用户要求删除） | 有意偏离 |
| 列表音质徽章 | 无 | 已移除（仅在播放条） | 一致 |
| 列表 A-Z 索引 | 无 | 有（用户要求） | 增强 |
| 命令面板 | 560 宽 / 项高 36 | 500 宽 / 项高 34 | 微差 |
| 主题切换动效 | 280ms | 瞬时切换 | 待做 |

---

## 7.11 已知偏差与提升建议（按优先级）

### P1 · 应修

1. **主题切换无 280ms 过渡（GPUI 能力限制，暂不做）**：设计稿要求颜色渐变，但 `Theme::change` 是原子切换、没有过渡钩子。硬做需要把整棵 UI 树包进动画容器并插值所有颜色属性，改动极大且每帧重绘整棵树违反项目性能红线。**结论：接受瞬时切换**，不再列为待办。
2. **`text-4` 几乎未使用**：设计稿用于歌词未播行、禁用态。当前歌词用 `text_3`，比稿少一档层次。
3. **`index.html` 是 GBK 构建产物**：直接读取会乱码。若做自动化比对，需先转码或只读 `src/` 分片。

### P2 · 可提升

4. **`shadow-1/2/3` 未系统化**：GPUI 无阴影 API，项目用 1px 边框模拟。建议抽成 `ThemeTokens::elevation_1/2/3`，避免各处手写边框色。
5. **`.segmented` 分段控件未实现**：设计稿用在专辑库工具栏（网格/列表切换），当前只有图标按钮。
6. **`.chip` 筛选标签未实现**：设计稿用在专辑库筛选。

### P3 · 记录

7. **图标未按设计稿全量内联**：设计稿 51 个，项目约 30 个。缺失的多为设置/扫描页专用（`sliders`/`drive`/`power`/`tag`/`folder`/`grid`/`filter`/`sort`/`more`/`info`/`sparkle` 等）。做对应界面前补齐即可，不必一次性全塞进二进制。
10. **`--skeleton` 骨架屏渐变**未实现；缩略图未加载时用纯色占位。
9. **字体未打包**：Outfit / JetBrains Mono 只有 woff2（Web 格式），GPUI 需 ttf/otf。要 100% 还原需提供 ttf。

> 说明：`SkinPreset` 的行高（Default 46 / Compact 38 / HighContrast 46）**不是偏差**——Default 与 HighContrast 已对齐设计稿 46px，Compact 是刻意收紧的皮肤变体。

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
5. 每次新增依赖须说明用途与理由。随机播放使用直接依赖 `rand = "=0.9.5"`；全局快捷键使用 `global-hotkey = "=0.11.0"`。
6. Windows API 优先使用 GPUI 平台抽象；直接使用 Win32 消息泵时，Windows API 依赖限定 `cfg(windows)` 并只开启必要 feature。
7. 不以管理员权限、提权依赖或修改系统 ACL 绕过路径和权限问题。
8. 创建公开仓库前核对直接与传递依赖许可证，并明确项目自身许可证。

---

## 10. 阶段定义与验收

### 10.1 各阶段交付物

| 阶段 | 交付物 |
|---|---|
| P0 / P1 | 四层骨架、`PRAGMA user_version` 迁移、`walkdir` + `lofty` 扫描器、`LibraryService`、`AppEvent` 总线、主题框架、`UiState` 重构 |
| P1.3 | 真实曲库分页、`uniform_list` 虚拟列表、设置页目录选择与扫描、搜索与空状态反馈 |
| P2 | `PlayerActor` 播放闭环：播放/暂停/停止、Seek 重建、音量、上下曲、三种模式、进度拖动、分页自动连播 |
| P3 | 窗口级拖拽捕获、系统托盘、全局热键线程、快捷键持久化与冲突预检 |
| P4 | 见 10.2 |
| P5 | 缩略图缩放 + LRU 500、滑动窗口 600、有界通道、`AudioOutputPort` 解耦、幂等迁移、日志轮转、拼音检索 |

### 10.2 P4 交互进阶（已实现，待实机验收）

> **状态**：代码已落地；以下为约束与验收项，勾选需在实际运行中逐项确认。

#### 10.2.1 左右侧栏折叠

- 左侧导航栏与右侧播放面板均支持折叠 / 展开。
- 顶栏采用三段式等宽布局：左侧折叠左栏 + 返回 + 软件名，中间搜索框窗口级居中，右侧折叠右栏贴最右；按钮统一使用内联 Lucide 矢量图标，避免依赖图标字体。
- 折叠后主内容区（曲目列表 / 设置页）通过 `flex_1` 自动撑满剩余宽度，不保留固定宽度占位。
- 状态约束：右面板以 `UiState.show_right_panel` 作为可见性来源，`PanelKind` 只表达「正在播放 / 播放队列」的内容类型；左栏使用 `show_left_sidebar`。
- 折叠只改变布局，不销毁 `NowPlayingView` / `NowPlayingState`；再次展开立即恢复当前曲目与封面。

#### 10.2.2 右侧沉浸式全屏播放页

- 右侧面板头部右侧提供全屏按钮；点击后 `is_immersive = true`，覆盖整个应用主窗口。
- 全屏页位于 `ui/components/immersive_view.rs`，作为 Root 的绝对定位覆盖层（`absolute + size_full + occlude`）挂载，三栏组件树不销毁。
- 沉浸页内容：
  - 360px 超大封面，复用右侧面板的圆角裁切逻辑；
  - 34px 标题、17px 艺人、13px 专辑，复用 `track_info` 排版；
  - 歌词区为 `LyricsView`：逐行 / 逐字 × 原文 / 双语 / 翻译，当前行固定居中（40/56px 行高 + `line_tops` 查表），点击行可 Seek。
- 退出方式：全屏页左上角「退出全屏」按钮；Root 的 `on_key_down` 在 `is_immersive` 时优先拦截 `Esc`；退出后恢复进入全屏前的右侧面板类型与左右栏可见性。
- 键盘约束：`Esc` 仅在 `is_immersive` 为真时拦截；搜索框聚焦或快捷键捕获期间不改变普通快捷键行为。

#### 10.2.3 组件复用（硬约束）

- 严禁在 `now_playing.rs` 与全屏页中维护两套封面 / 信息组件。
- 统一由 `now_playing.rs` 导出：
  - `cover_art(tokens, state, size)`：固定尺寸、圆角裁切、占位图与真实封面；
  - `track_info(tokens, state, TrackTextLayout)`：标题 / 艺人 / 专辑与对齐、字号参数。
- 两个组件只接收 `ThemeTokens` 与 `NowPlayingState`，不持有 `UiState`、不读文件、不发异步请求、不在内部调用 `cx.theme()`。
- 封面句柄继续复用 `NowPlayingState` 中已解码的 `Arc<RenderImage>`；切换布局不重新解码或重新读取标签。

#### 10.2.4 状态与性能隔离

- `UiState` 已包含：`show_left_sidebar`（默认 `true`）、`show_right_panel`（默认 `true`）、`is_immersive`（默认 `false`）。
- 折叠 / 全屏切换只触发布局刷新；不重启 `PlayerActor`、不发送 `Stop` / `Play` / `Seek`，不清空 `NowPlayingState`。
- 切换时不重新调用 `request_cover_load`；封面已加载则直接复用，未加载则保持占位。
- 保持 `uniform_list` 虚拟化：全屏时列表被覆盖层遮挡但组件树仍在，不触发全量加载或全量渲染。
- 全屏 `render()` 中不计算封面主色调、不读取歌词文件、不解析 LRC；这些工作必须提前在后台完成并存入状态。

#### 10.2.5 验收清单（需用户实机执行）

- [ ] 左右侧栏均可折叠 / 展开，主内容区自动撑满，无固定宽度残留。
- [ ] 折叠 / 展开期间播放不中断，进度不跳变。
- [ ] 全屏按钮可进入沉浸页，超大封面居中、信息层级清晰，歌词三种模式不塌陷、不抖动。
- [ ] 退出按钮与 `Esc` 均可退出，并恢复进入前的布局与面板类型。
- [ ] 全屏切换时封面不闪烁、不重新解码（可通过日志确认未触发 `request_cover_load`）。
- [ ] 万首列表滚动性能无回归。

### 10.3 D1 歌词的最终实现边界（已完成）

- 模型：`LyricWord` / `LyricLine{start,end,words,translated_content}` / `Lyrics`；`index_at` 与 `word_index_at` 均为二分，词判定只看 `start`（防抖动闪烁）。
- 解析：同名 `.lrc` 优先，回退 lofty 内嵌标签；UTF-8 失败回退 GB18030；`[mm:ss.xx]`、多时间戳、`[offset:±ms]`、增强型 `<mm:ss.xx>` 逐字标签；**只做翻译不做对唱**（同时间戳第二行或 `原文 / 翻译`）。
- 加载：切歌后台解析，解析前显示「歌词加载中…」，不闪「暂无歌词」。
- 渲染：逐行 / 逐字 × 原文 / 双语 / 翻译；行高固定（40/56px），`line_tops` 预计算，居中查表；仅在索引变化时 notify；手动滚动 2 秒让位；点击行 Seek。
- 明确未做：在线歌词源、歌词编辑、逐字卡拉 OK 动画。

---

## 11. 性能验收基线

以下为待正式测量项目；记录目标值、实测值、设备、构建配置和数据规模。

1. **冷启动时间**：进程启动至首帧渲染完成。
2. **万首滚动帧率**：使用 1 万首数据，记录帧时间与 CPU 峰值。
3. **万首扫描耗时**：从开始扫描到完成事件的总时长。
4. **播放 CPU 占用**：连续播放 5 分钟的 CPU 均值。
5. 用户报告实机扫描 323 首成功；这是功能验证反馈，不是性能基线数据。
6. 性能比较使用同一普通用户权限、同一设备、同一构建配置和相同数据；记录 p50 / p95，不以单次结果作为回归结论。
7. **内存治理记录**：实机曾出现 Release 840MB / Debug 411MB，主因是全分辨率封面 `RenderImage` 句柄缓存 + 列表无界增长 + 无界事件通道。现已将缩略图解码前缩放到 64×64、大图 512×512、LRU 500（约 8MB 量级），列表滑动窗口上限 600，所有跨线程通道有界。
8. **内存实测（2026-12-04，Release，Windows，曲库 323 首）**：P5 治理后建立基线。内存不设硬性目标，此表用于识别回归。

| 场景 | 专用工作集 |
|---|---|
| 启动后稳定 | 19.3MB |
| 播放 + 快速切歌 10 余首 | 28.3MB |
| 鼠标极速滚轮至列表末尾（323 首全过一遍） | 峰值 35.4MB / 稳定 34.4MB |
| 搜索框高强度乱输（反复触发查询与列表重绘） | 峰值 45.9MB，之后不回落 |

- **增长归因**：19.3 → 34.4MB 主要是已解码封面句柄与列表行数据；34.4 → 45.9MB 是缩略图 LRU 被填满（上限 500 张 × 64px RGBA ≈ 8MB）加上查询结果缓冲。
- **「不回落」是设计行为，不是泄漏**：LRU 在有新曲目进入前不会主动淘汰，缓存常驻以换取二次滚动不重解码。曲库扩大后该上限不变，内存不会随曲库线性增长（仍需万首规模复测确认）。
- 与治理前对比：Release 840MB → 45.9MB。

---

## 12. 踩坑清单（不要重犯）

1. **权限问题不应通过提权解决**：用户目录或项目目录 ACL 可能导致 os error 5。应用按用户级路径降级；AI 不得擅自提权或更改 ACL。回退成功时的拒绝访问日志是环境诊断信息。
2. **DXGI 调试层不是渲染必需项**：Windows 缺少 Graphics Tools 时，GPUI 开发构建的可选 debug-interface 探测可能报告 `0x887A002D`；开发 profile 已对 GPUI Windows crate 关闭该探测。
3. **FTS5 不使用触发器**：索引写入统一在 Repository 层同步，为未来分词扩展留出空间。
4. **避免无边界重构**：主题字段保持原名；组件按小步迁移；先满足确定需求，不因追求抽象完美扩大范围。
5. **发布仓库边界**：sonvel 使用自己的 GitHub 仓库；`inventory-system` 是另一个项目，禁止将 sonvel 内容覆盖推送到该仓库。
6. **主题切换走全局 Theme**：组件只读 `ThemeTokens`，切换 Dark/Light 时由 `Theme::change` 刷新窗口。
7. **虚拟列表行必须显式定宽**：`uniform_list` 的行需要 `w_full`，列宽使用明确百分比或像素值；避免 `flex_basis(0)` 在行内容测量阶段塌缩成 0 宽。
8. **主题强调色明度方向不稳定**：`accent` 在明暗主题下明度反向，曾导致当前行白底白字 / 黑底灰字。当前行前景改用 `tokens.foreground`，背景用其低透明度。
9. **不要用 `window.blur` 释放输入焦点**：那会让整个应用窗口失焦，表现为应用内快捷键失效与鼠标异常；应显式把焦点归还 Root 的 `FocusHandle`。
10. **图片句柄必须解码前缩放**：直接缓存全分辨率 `RenderImage` 是内存失控的主因；缩略图 / 大图分别限制 64px / 512px，并配合 LRU 上限。
11. **事件通道不可无界**：扫描与播放进度在后台高频产生，必须使用有界通道并丢弃最旧进度事件，否则长时运行会持续积压。
12. **Windows 换行符会制造假差异**：`core.autocrlf=true` 下若不加 `.gitattributes`，检出后整文件变 CRLF，只改一个字符也会显示全文件被改。仓库已锁定 LF。

---

## 13. 变更记录

> 自 2026-12-04 起项目纳入 Git，历史变更以 `git log` 为准，本节只记一行摘要。

- **2026-12-04**：合并两份互相冲突的规范为唯一文档（删除 `docs/Agent 接手开发规范.md`），新增第 0 节状态看板与第 15 节遗留问题；代码纳入 Git 并打 `baseline-v0.0.1` 标签。
- **2026-12-04**：窗口改为自绘标题栏（两行结构），折叠左栏上移到窗口行；接入 Lucide 图标资源与通用图标按钮；删除右面板重复的「收起」并隐藏占位视图切换。
- **2026-12-04**：取消 50MB 内存硬目标，改为「体验优先、尽量低」并以实测基线判断回归；全局快捷键默认收敛为三个，修复默认值与旧推导冲突（G6）。

---

## 14. 代码体检结论与优化路线图

> **体检范围**：`src/` 全部 49 个文件（约 10.0k 行）、`tests/`、`Cargo.toml`、迁移脚本与文档。
> **方法**：静态阅读 + 调用链核对 + 关键常量/错误分支验证 + `cargo check` / `clippy` / `fmt` 实跑；未做运行时剖析，因此下文只记录能从代码直接确认的问题，不把推测写成已存在 Bug。
> **使用方式**：按 14.4 的阶段顺序推进；每完成一项，在此节勾选并把第 0 节状态同步更新。

### 14.1 结论摘要

| 等级 | 问题 | 影响 | 状态 |
|---|---|---|---|
| P0 | 扫描部分失败时仍会清理数据库记录 | 硬盘/NAS 临时不可读可能误删曲库记录 | ✅ 已修 |
| P1 | 播放命令在 UI 线程阻塞发送 | Actor 卡顿时可能冻结界面 | ✅ 已修 |
| P1 | 播放器缺 Loading / Error 状态与设备恢复 | 播放失败无法区分，设备切换后无法恢复 | ✅ 已修 |
| P1 | 无 CI、无 release profile | 回归成本高，发布体积/性能未收敛 | ✅ 已修 |
| P2 | 搜索为 `LIKE '%kw%'` 全表扫描，拼音索引实际失效 | 5 万首规模搜索变慢 | ⏸ 暂缓（曲库规模未到） |
| P2 | 事件队列满时可能丢弃关键事件 | 极端情况下 UI 状态与引擎不同步 | ✅ 已修 |
| P2 | `app.rs` 巨型 `render` 与多参数自由函数 | 维护成本高、改动易回归 | ✅ 已修（C3 四步，见 14.2） |
| P2 | `UiState` 混合曲库/队列/导航职责 | 测试与演进成本上升 | ⬜ 未做（C4） |
| P2 | 缩略图任务无取消与并发上限 | 快速滚动时浪费解码、旧任务空跑 | ✅ 已修 |
| P3 | 缺迁移/扫描一致性测试、`rust-toolchain`、依赖更新机器人、日志 span | 工程化收尾项 | ✅ 已修 |

**总体判断**：项目基础扎实，端口抽象、generation 校验、有界通道、LRU、快捷键预检这些高价值设计已经落地；当前应优先补**产品能力**，暂不建议做大范围架构重构。

### 14.2 关键问题的修复记录

#### 扫描清理的数据安全缺口（已修）

- **位置**：`application/library.rs::scan`、`infrastructure/scanner/mod.rs::scan`。
- **曾有的风险**：`library.rs` 只把 `is_dir()` 为真的 root 纳入清理；`scanner` 遇到不可读的子目录或条目错误时仅 `continue`，这些文件不会进入 `seen_paths`；扫描结束后 `remove_missing_under` 会把它们当作失效记录删除。用户拔掉移动硬盘、NAS 短暂离线、目录 ACL 变化时，会出现「部分文件消失」而被误判为已删除。
- **现行实现**：`ScanOutcome` 携带 `complete: bool`；遍历期间出现任何目录级错误、权限错误、被取消，都标记 `complete = false`；`LibraryService` 只在 `complete == true` 时执行 `remove_missing_under`。单个文件解析失败仍算「已发现」，不影响完整性。
- **测试**：已有「不完整扫描保留未读记录」「完整扫描才允许清理」对照用例。

#### 搜索全表扫描与失效索引（暂缓，C1）

- **位置**：`infrastructure/db/track_repo.rs::build_track_search_sql`、V3 迁移的拼音索引。
- **现状**：查询对 `title / artist / album / *_pinyin` 六列使用 `LIKE '%kw%'`。SQLite 的 B-tree 索引无法服务前置通配的 `LIKE`，因此 V3 建的三个拼音索引实际不生效；曲库到 5 万首时每次搜索为 6 列全表扫描。
- **为什么暂缓**：当前实测曲库 323 首，全表扫描耗时可忽略；提前改造会让搜索路径变复杂且无收益。
- **启动条件**：曲库超过 1 万首，或用户报告搜索卡顿。届时按以下顺序实测选型：
  1. 首选 FTS5 `tokenize = 'trigram'`（bundled SQLite 已支持），保留子串与中文匹配；
  2. 若 trigram 体积不可接受，退化为拼音列前缀匹配 `pinyin LIKE 'kw%'`（可走索引，但牺牲中缀）；
  3. 用 `EXPLAIN QUERY PLAN` 验证是否走索引，用 1K / 10K / 50K 三档数据记录 p50/p95。
- **注意**：项目此前从 FTS5 退回 `LIKE`，是因为默认分词对中文效果差；直接恢复默认 FTS5 会退化，必须先验证 trigram。

#### `app.rs` 体积与 `render` 复杂度（三步已做完，C3）

- **位置**：`ui/app.rs`（1072 行）+ `ui/playback.rs`（406 行）。
- **第一步（2026-12-07）**：`render` 不再创建任何 Entity。所有子视图统一在 `Root::new` 建好，字段从 `Option<Entity<_>>` 收敛为 `Entity<_>`；窗口激活观察与首屏加载分别移到 `Root::new` 与 `start_event_pump`。**G2 随之关闭**。
- **第二步（2026-12-07）**：引入 `PlaybackWiring`（`Clone`，6 个句柄），8 个播放编排函数收敛为 `&PlaybackWiring` + 少量业务参数；托盘菜单与全局快捷键合并到 `Root::apply_transport(TransportAction, &mut App)`。
- **第三步（2026-12-07）**：`render` 拆出 `sync_view_tokens` / `render_title_bar` / `render_app_bar` / `render_body` / `render_main_content` / `render_settings` / `render_track_list` / `queue_data`，以及两个纯元素函数 `render_hotkey_osd` / `render_toast`。`render` 本体 **62 行**，只剩 Flex 组合与浮层叠加。
- **第四步（2026-12-07）**：物理搬迁。`PlaybackWiring` / `TransportAction` / 8 个播放自由函数 / `format_clock` 搬到 `ui/playback.rs`；只保留薄薄一层 `use`，渲染函数一个没搬。`app.rs` 从 1441 行降到 1102 行，达成 <1100 的量级目标（实际 1102，未为凑整删减有效代码）。
- **封装修复（2026-12-07）**：搬迁时曾为跨模块 inherent impl 把 `Root` 的 5 个字段改成 `pub(crate)`，这是破窗。现在 `playback.rs` 里**没有 `impl Root`**：`apply_transport` 改为纯函数 `(&PlaybackWiring, window_focused, TransportAction, &mut App)`，`wiring()` 留在 app.rs 内部读取私有字段并打包。`Root` 的字段**全部恢复私有**；`PlaybackWiring` 作为纯粹的数据载体仍是 `pub(crate)` 字段。

#### 全局快捷键默认值冲突（已修，G6）

- **位置**：`base/config.rs`。
- **成因**：旧实现用 `with_global_modifiers` 把应用内绑定升级为全局绑定，规则是「前置 Ctrl+Alt 并去重重复修饰键」。于是 `"Ctrl+Left"`（上一首）与 `"Left"`（快退）都归一成 `"Ctrl+Alt+Left"`；`"Ctrl+Right"`（下一首）与 `"Right"`（快进）都归一成 `"Ctrl+Alt+Right"`。
- **后果**：`HotkeyAction::ALL` 顺序为 `PlayPause / Prev / Next / SeekBackward / SeekForward / ...`，`Prev` 先占住 `Ctrl+Alt+Left`，轮到 `SeekBackward` 时被判 `duplicate global shortcut` 直接跳过——**快退与快进的全局键从默认配置起就没生效过**。冲突常驻，因此每次窗口焦点变化重注册都会刷两条 ERROR 弹一次红提示；设置页保存前的 `ProbeBindings` 也会因重复拦截，用户改任何快捷键都可能存不进去。
- **现行实现**：
  1. 默认全局键改为显式列举三个，不再从应用内绑定推导：`PlayPause = Ctrl+Alt+Space`、`Prev = Ctrl+Alt+Left`、`Next = Ctrl+Alt+Right`；其余四个动作默认留空。应用内默认键保持不变。
  2. `CONFIG_VERSION` 升到 3；`migrate_global_hotkeys` 只清理「当前值恰好等于旧推导值、且新默认值已不存在」的条目，用户手改过的绑定一律保留。
  3. 旧逻辑「配置为空就回填默认全局键」收窄为仅在 `previous_version == 0` 时生效，避免用户点了「清空全部全局快捷键」后被重新填回来。
  4. 退出码级保障：新增 5 条单测，覆盖「默认全局键唯一且至少三键」「默认应用内键唯一」「旧推导确实会归一（缺陷记录）」「迁移清重复但保留自定义」「当前版本迁移为 no-op」。
- **留给用户的注意**：`Ctrl+Alt+方向键` 在部分带有 Intel 核显驱动的机器上被「屏幕旋转」占用，若注册失败会在设置页提示被占用，改用其他组合即可。

#### `UiState` 职责过多（未做，C4）

- **位置**：`ui/state.rs`（约 0.9k 行）。
- **现状**：曲库分页、播放队列、播放历史、导航栈、主题相关状态集中在一个 `UiState`。
- **修复方向**：按 `LibraryState`（分页/搜索/scan 状态）、`QueueState`（模式/历史/pending）、`NavigationState`（nav_history/设置 Tab）拆分，`UiState` 只做组合。分步迁移，先拆导航与队列。

### 14.3 对通用优化建议的判断

> 下表用于避免「照单全收」。**已实现**项不再重复投入；**不采纳**项写明理由，防止后续反复讨论。

| 通用建议 | 判断 | 理由 |
|---|---|---|
| 独立 Audio Engine + PlaybackController 分层 | **部分采纳** | Actor 线程 + 命令通道 + 事件已是引擎边界；只补状态机与设备恢复，不再加一层 Controller |
| 异步任务 Task ID / 取消 / 过期校验 | **已实现** | 封面、搜索、播放、Seek 均有 generation / request_id；缩略图取消已补 |
| 扫描批次 + 完整确认后清理 | **采纳** | 用 `complete` 标记实现即可，不需要 scan_id 表（单机单进程、扫描串行） |
| 演进为四层架构 / 拆目录 | **已实现，不重构** | 现有 `domain / application / infrastructure / ui` + ports 已达标；拆 Cargo crate 对 1 万行项目是负收益 |
| FTS5 + BM25 排序 | **调整后采纳** | 默认分词对中文差，直接上 BM25 会退化；先验证 `trigram` tokenizer |
| 统一缓存管理器 | **不采纳** | 当前只有封面一类缓存，64px × 500 张约 8MB；抽象成本高于收益 |
| 统一 `AppError` 枚举 | **不采纳** | 分层错误（`LibraryError` / `RepositoryError` / `ScannerError` / `PlayerError`）已能定位；全局枚举会制造样板代码 |
| 扩展 Opus / ALAC / APE / WMA / DSD | **仅评估 Opus** | Opus 可由 symphonia 覆盖且成本低；APE/WMA/DSD 需额外解码器，违背「不打包 FFmpeg」的约束 |
| 持久化歌单 / 收藏 / 最近播放 | **采纳到产品路线** | 队列与持久化歌单是不同领域对象；排队在 D2 |
| Windows SMTC / 安装包 / 自动更新 | **采纳到产品路线** | 属于发布工程，优先级低于产品能力 |
| 立即全量重构 | **不采纳** | 一次性大改会引入回归；本路线按「先稳定、再工程化、后性能、最后产品」推进 |

### 14.4 分阶段优化计划

> 2026-12-04 已完成 A1-A5、B1-B5、C2（观测入口）、C5、C6。C3/C4 属于可维护性重构而非缺陷，留给独立迭代，避免与稳定性修复混在一起。

#### 阶段 A：稳定性与数据安全（已完成）

- [x] A1 扫描完整性标记：`ScanOutcome.complete`，不可读目录/条目错误时禁止清理；新增完整/不完整扫描对照测试
- [x] A2 播放命令有限等待：`PlayerHandle::send` 与 UI 全部调用点使用 `send_timeout(50ms)`
- [x] A3 播放器增加 `Loading` / `Error` 状态与 `PlaybackFailed { path, reason }` 事件
- [x] A4 设备恢复：`AudioOutputPort::recover()` 重建 `OutputStream`；首次播放失败自动恢复并重试一次
- [x] A5 事件总线关键事件保护：关键事件走无界通道（不丢、不阻塞），进度事件有界可丢；消费端按发送序号归并，顺序不变

#### 阶段 B：工程化基线（已完成）

- [x] B1 GitHub Actions：fmt / clippy / check / test（windows-latest）
- [x] B2 `[profile.release]`：`lto = "thin"`、`codegen-units = 1`、`strip = true`
- [x] B3 `rust-toolchain.toml`（stable + rustfmt/clippy）与 Dependabot（cargo / actions）
- [x] B4 迁移升级测试：新库到 v3、v1 旧库升级保留数据、未来版本被拒绝
- [x] B5 扫描一致性测试：不完整扫描保留未读记录，完整扫描才允许清理

#### 阶段 C：性能与架构

- [ ] C1 建立 1K / 10K / 50K 曲库基准，记录搜索、分页、滚动的 p50/p95（需实机数据；曲库 <1 万首前不做）
- [x] C2 `EXPLAIN QUERY PLAN` 观测入口：`search_query_plan_is_visible_for_tuning`
- [ ] C3 `app.rs` 拆分 `render_*` 与 `PlaybackController`
- [ ] C4 `UiState` 拆分（先导航、再队列）
- [x] C5 缩略图取消与并发上限：generation 过期校验 + LRU 淘汰取消 + 最多 8 个并发解码
- [x] C6 日志任务上下文：扫描 `library_scan` span、线程 ID / 线程名

#### 阶段 D：产品能力

- [x] D1 歌词模型与 LRC 解析（含翻译 / 逐字 / 三模式）— 边界见 10.3
- [x] D2 真实播放队列（顺序 / 随机 / 翻页续播 / 竞态防护）
- [ ] D2b 持久化歌单、收藏、最近播放
- [ ] D3 Windows SMTC、开机启动、文件关联
- [ ] D4 安装包与自动更新

### 14.5 明确不做

- 拆 Cargo workspace / 多 crate。
- 引入全局 `AppError` 大枚举。
- 统一缓存管理器。
- APE / WMA / DSD 解码。
- 一次性重写 `app.rs` 或 `UiState`。
- 为「架构好看」而调整现有分层目录。
- 维护第二份开发规范文档。

### 14.6 验收指标

| 指标 | 目标 |
|---|---|
| 扫描一致性 | 不可读子目录/取消扫描时，数据库记录零删除 |
| UI 响应 | 慢文件切歌时主线程无 >100ms 阻塞 |
| 播放健壮性 | 损坏文件给出可见错误；设备恢复后可继续播放 |
| 搜索性能 | 10K 首 p95 < 50ms，50K 首 p95 < 150ms（待实测确认） |
| 内存 | 不设硬指标；与 11 节基线对比判断回归（323 首基准：启动 19.3 / 播放 28.3 / 满列表滚动 34.4 / 搜索后 45.9MB），明显高于基线需在变更记录说明原因 |
| CI | 每个 PR 必须通过 fmt / clippy / check / test |

---

## 15. 当前已知问题与不一致

> 2026-12-04 二次体检 + 2026-12-07 三次体检（外部架构师复审）确认。修完一项就把状态改为 ✅ 并从第 0.2 节移除对应行。

| 编号 | 问题 | 位置 | 处理方式 | 状态 |
|---|---|---|---|---|
| G1 | README 宣称「播放队列查看」，实际右面板队列页是占位文字 | `README.md` / `ui/components/queue_panel.rs` | 先改为「按播放顺序自动连播」，D2 已实装真实队列并接入面板 | ✅ 已修 |
| G2 | `render()` 首帧有副作用（注册窗口激活观察、触发首次分页加载、懒创建子 Entity） | `ui/app.rs` | 子视图统一在 `Root::new` 创建（字段 `Option<Entity>` → `Entity`），窗口激活观察移到 `new`、首屏加载移到 `start_event_pump`；`render` 只剩布局 | ✅ 已修（2026-12-07） |
| G3 | 内存无实测基线 | 第 11 节 | 已实测并建立回归基线；50MB 硬目标取消，改为「体验优先、尽量低」 | ✅ 已修 |
| G4 | 本地仓库已建立但未推送远端 | Git | `main` 已推送至 `https://github.com/HanXiaoSao/sonvel`，版本标签 `v0.0.2` | ✅ 已闭环 |
| G5 | FTS5 索引只写不读：每次 upsert 都 DELETE + INSERT，生产查询却全走 `LIKE` | `infrastructure/db/track_repo.rs::sync_fts` / `build_track_search_sql` | 跟随 C1 一起处理：要么切 trigram 让索引有用，要么删掉写入省 IO。323 首无感，不提前优化 | ⬜ 暂缓 |
| G6 | 默认全局快捷键两两冲突：`Prev` 与 `SeekBackward` 都是 `Ctrl+Alt+Left`，`Next` 与 `SeekForward` 都是 `Ctrl+Alt+Right` | `base/config.rs` | 默认全局键改为只提供播放/暂停与上下首三个，其余留空；v2→v3 迁移清理旧重复项；补 5 条单测 | ✅ 已修 |
| G7 | GPUI 提示根元素与图标按钮缺 accessibility node（`FocusId(1)` has no element id and no role） | `ui/app.rs` 根容器、`components/common.rs` 图标按钮 | 图标按钮已有 tooltip 文案，可复用为 a11y label；INFO 级不影响功能，低优先级 | ⬜ 低优先 |
| G8 | 启动自动扫描完成后列表不刷新：`LibraryChanged` 有生产端、无消费端，首帧读到空库后 `has_total_tracks` 已置 true，不再重试 | `ui/app.rs::apply_event`、`ui/state.rs` | 新增 `LibraryChanged` 分支 → `reload_library()`：只重置分页并重拉第一页，**保留搜索词与播放队列**；手动扫描由 `scan_library` 收尾，事件侧跳过以免互相作废代次 | ✅ 已修（2026-12-07） |
| G9 | 队列越界点击 / 自动续播静默失败：`request_track_play` 只在 600 条 `loaded_tracks` 窗口里找曲目，找不到直接 return | `ui/app.rs` | 三级查找 `loaded_tracks` → `play_queue` → `LibraryService::get_track_summary` 异步兜底；新增 `play_intent_seq` 代次校验防连点乱序 | ✅ 已修（2026-12-07） |
| G10 | `play_queue` 只增不减：每翻一页都往队尾 push，长时间播放内存与队列面板渲染都会顶不住 | `ui/state.rs` | 上限 `MAX_PLAY_QUEUE = 1000`；只截当前曲目之前并同步 `queue_index`，极端情况（当前在队头）截尾保住当前与后续 | ✅ 已修（2026-12-07） |
| G11 | LRC 超长分钟数 `minutes * 60_000` 在 debug 下溢出 panic（歌词是不可信输入，违反无 panic 红线） | `infrastructure/lyrics.rs::parse_timestamp` | 全程 `checked_mul` / `checked_add`，溢出返回 `None`，该行按「无法识别的时间戳」跳过 | ✅ 已修（2026-12-07） |
| G12 | 启动扫描与手动扫描可并发：两次扫描各持一份 `seen_paths`，`remove_missing_under` 会互删对方刚入库的记录 | `application/library.rs` | `AtomicBool` + RAII `ScanGuard` 互斥；新增 `LibraryError::ScanAlreadyRunning`，启动扫描静默跳过，设置页扫描给 toast | ✅ 已修（2026-12-07） |
| G13 | 死代码与空转事件：`Scan*` / `TrackChanged` / `TrackRejected` 事件无消费端，`UiAction` 三个变体、`search_query`、`common.rs` 六个组件函数、`V3_PINYIN_COLUMNS` 均无人调用；热键线程 8ms 忙轮询；`track_list` 每次渲染整份克隆列表；工具链跟随 stable | 多处 | 删除死代码并同步 `tests/library_scan.rs` 断言；`sleep(8ms)` → `MsgWaitForMultipleObjectsEx(0, null, 50, QS_ALLINPUT, 0)`（保持 WM_HOTKEY 消息泵活着）；`loaded_tracks` 改 `Arc<Vec<TrackSummary>>`；工具链与 CI 同锁 `1.99.1` | ✅ 已修（2026-12-07） |

---

## 16. 竞品借鉴评估（LyciaMusic）

> **评估对象**：Lycia Player（Tauri v2 + Vue 3 + Rust，AGPL-3.0）。
> **评估方式**：阅读截图与后端源码，逐项判断「设计是否值得借鉴」而非「代码是否可复制」。
> **法律前提**：该竞品为 **AGPL-3.0**，其歌词部分另受 AMLL 的 copyleft 约束。sonvel 保持 **MIT**，因此**禁止复制其源码**；下文所有条目均需自己实现。

### 16.1 后端设计

#### 16.1.1 增量扫描「未变文件零解析」（采纳，A1）

- **竞品做法**：扫描时先按文件夹取数据库快照，磁盘候选逐个比对。仅当满足以下任一条件才重新解析标签：`force_metadata_refresh`、CUE 来源变化、`file_modified_at` 变化、`file_size` 变化、歌曲身份缺失、元数据不完整（含 `genre IS NULL`）。未变化的文件**直接复用库内记录，完全不调用 lofty**。
- **sonvel 现状**：`TrackMetadata` 已存 `modified_at`，但扫描路径从未拿它做比较，每次都是全量 upsert 并重建 FTS 索引。曲库变大后这是主要的时间浪费点。
- **移植方案**：在 `LibraryService::scan` 内按 root 批量取 `(path, modified_at, file_size, genre, ...)` 快照，与磁盘候选做集合差；只把「新增 / 变化 / 元数据缺失」的项交给 `upsert_batch`。未变项直接跳过，不产生 FTS 写。
- **注意**：mtime 是秒级精度，同一秒内修改标签会漏判。这是竞品自认的已知缺陷，需提供一个「强制刷新元数据」入口兜底（A4，暂未排期）。

#### 16.1.2 半核算力解析池（采纳，A2）

- **竞品做法**：`rayon::ThreadPoolBuilder` 自建池，线程数 = `min(任务数, clamp(可用核/2, 2, 8), 可用核)`。刻意只占一半核心，保证扫描期间 UI 与音频播放不被抢占。
- **sonvel 现状**：`TrackScanner::scan` 是同步单线程遍历 + 解析。
- **移植方案**：在 `infrastructure/scanner/mod.rs` 的实现内建 rayon 池。**不引入 tokio**（红线），rayon 属纯 CPU 并行，不冲突。扫描完成后池随之丢弃。需注意 `library_scan` span 的上下文不会自动跨线程传播，日志字段可能丢失。

#### 16.1.3 真实收听时长口径（采纳，B2）

- **竞品做法**：播放结束（或切歌）时上报 `listened_ms`，据此派生两个布尔量：
  - 完整播放：`listened_ms >= max(曲长 × 0.9, 曲长 − 5000ms)`
  - 跳过：`!完整播放 && listened_ms < min(曲长 × 0.5, 30000ms)`
- **sonvel 现状**：`on_track_changed` 一进入就 `play_count + 1`，**秒切一首与完整听完一遍在数据上完全等价**。"最近播放"与"统计"的语义因此不准确。
- **移植方案**：播放侧记录每次播放的进入时刻与曲目时长，在切歌 / 停止 / 自然结束时上报 `(track_id, listened_ms)`。`mark_played` 改为 `record_play(track_id, listened_ms, at)`。**这会改动刚完成的攒批写库逻辑**，需一并重构。

#### 16.1.4 播放事件表 + 增量聚合表（采纳，B3）

- **竞品表设计**（值得照搬的结构要点，非源码）：
  - `play_history`：逐事件一行，`played_at` 索引，用于回溯任意时间范围。
  - `song_stats`：按曲目聚合，含 `play_count` / `play_time_ms` / `full_play_count` / `skip_count` / `first_played_at` / `last_played_at`。
  - `daily_stats`：`date` 为主键，含 `play_count` / `play_time_ms` / `unique_songs` / `unique_artists`。
  - `hourly_stats`：`hour`（0–23）为主键，**全期累加**，不是按天切分。
  - `global_stats`：单行（`CHECK (id = 1)`）累计总量。
  - 去重明细表：`(date, key)` 组合，用于计算「当日去重的歌曲/歌手数」。
- **关键设计**：每次播放**增量 upsert**（O(1)），不在查询时全表扫描。竞品还留了 `statistics_meta` 版本位，用于历史回填的幂等判断。
- **sonvel 现状**：只有 `tracks.play_count` 与 `last_played_at` 两个字段，无时间维度，且事件已丢失、无法事后回溯。
- **移植方案**：新增上述表；写入在单事务内完成。注意 sonvel 已有的攒批机制（5 秒 / 64 条）需要与 `listened_ms` 口径一起重新设计——攒批的粒度从「次数」变成「多条带时长的记录」。

#### 16.1.5 音质分级（采纳，B1）

- **竞品规则**：无损判定看 codec（为空则回退 format）是否属于 `{aif, aiff, alac, ape, dsd, flac, pcm, wav, wv}`；**Hi-Res = 无损 && `bit_depth >= 24` && `sample_rate >= 48000`**；SQ = 其余无损；HQ = 非无损 && `bitrate >= 256`；其余归「其他」。
- **sonvel 缺口**：`tracks` 表已有 `bitrate_kbps` / `sample_rate_hz` / `channels`，**独缺 `bit_depth`**，而 Hi-Res 判定恰好依赖它。需加列 + v4 迁移。
- **注意**：竞品白名单里的 `ape` / `dsd` 不在其扫描支持格式内，该分支实际是死代码。sonvel 不应盲目照抄白名单，应按自己支持的格式集合裁剪。

### 16.2 UI 设计与数值

> **结论**：竞品观感约 70% 来自「尺度 + 留白 + 取色色板」，20% 来自悬停/位移微交互，仅 10% 是毛玻璃与长阴影这类 GPUI 拿不到的效果。因此**搬运数值与色板公式比复刻组件更划算**。

#### 16.2.1 可直接采用的数值（D1 / D2 / D3）

| 项 | 竞品数值 | sonvel 原值 | 采纳 |
|---|---|---|---|
| 播放条高度 | 80px | 72px | D1 |
| 进度轨 / 滑块 | 2px / 14px | 2px / 12px 左右 | D1 |
| 列表行高 | 72px | 52px | D2 |
| 行封面 | 48×48，圆角 8px | 30×30，圆角 6px | D2 |
| 标题 / 副行字号 | 15px semibold / 12px | 12px / 11px | D2 |
| 沉浸页封面 | `clamp(220px, 45vh, 580px)` | 固定 360px | D3 |
| 歌词字号 | `clamp(22px, 3.6vh, 40px)` | 固定值 | D3 |
| 右键菜单 | 最小宽 220、圆角 18 | 176 / 圆角 8 | 后续 |
| 侧栏宽度 | 192–360，默认 192 | 固定 224 | 后续 |

#### 16.2.2 交互设计（C1 / C2 / C3 / C4 / C5）

- **字母索引条**（C1）：右侧竖排字母，仅在指针靠近时浮现，拖动时显示全屏大字气泡。竞品参数：行高 72px、邻近 72px 触发、500ms 自动隐藏、气泡圆角 28px / 字号 48px。纯数值计算，GPUI 直接在 `uniform_list` 上叠层即可。
- **分组吸顶**（C2）：公式 `offset = min(0, nextHeaderTop - scrollTop - headerHeight)`，纯计算，无需测量布局。这是 GPUI 里最该用的写法。
- **Shift 连选 / 拖过框选**（C3）：纯区间运算，与虚拟列表无冲突。
- **双 FAB**（C4）：回顶 + 定位当前曲，36×36 圆形，右下角。sonvel 已有定位按钮，补一个即可。
- **侧栏拖拽排序**（C5）：竞品用 CSS transform 做「滑出空槽」动画。GPUI 无 CSS transform，**建议先做「拖动时直接重排 Vec」的简化版**，精致动画后补。

#### 16.2.3 封面取色色板（D5）

- **竞品公式**：从封面提取主色后，把亮度夹到暗色主题 16–30、浅色主题 64–82（HSL 的 L 分量），饱和度按权重缩放，得到一组可直接用作背景的色板。
- **sonvel 现状**：只解码缩略图（64px）与大图（512px），**没有提取主色**。
- **移植方案**：新增一个后台任务，从已解码的 `RenderImage` 采样像素做聚类/加权平均，产出主色，再按上述公式生成色板。注意必须在后台完成，`render()` 内不得做像素运算（红线）。

#### 16.2.4 明确不采纳

- **元素级毛玻璃 `backdrop-blur`**：GPUI 无此能力。用不透明色 + 单层阴影替代，观感损失很小。
- **mica / acrylic 五档窗口材质 UI**：竞品暴露 5 档 + 4 个滑杆。GPUI 做不到元素级材质，移植后大半选项会变成假开关。窗口级材质 sonvel 已通过 DWM 实现（见 5.6）。
- **多层长阴影照抄**：`BoxShadow::blur_radius` 技术可行，但 GPUI 的模糊是几何 tessellation，大半径多层开销与观感都不划算。用单层小半径。
- **全局 500ms 慢过渡**：原生窗口里显得拖沓，sonvel 统一用 100–200ms。
- **`animate-pulse` 大面积套在封面图上**：逐帧重绘图片区域，GPU 侧浪费。

### 16.3 竞品做得不如我们的地方（不要学）

- **曲库统计拉到 Rust 端全表计数**：竞品部分统计查询把整表拉回内存再计数，sonvel 用 SQL 聚合更优。
- **`statistics.rs` 与 Tauri 深度耦合**：`State<DbState>` + `#[tauri::command]` 直接混在统计逻辑里，无法整文件移植。sonvel 应保持 `application/` 层只依赖 repository trait。
- **身份键模糊匹配**：竞品用「宽松身份键」跨路径认同一首歌，与 sonvel「path 唯一键 + 存储层发 ID」的约定冲突，且会引入难以推理的边界。
- **聚合口径不一致**：竞品的「带时间范围」分支直接拼 SQL 扫 `play_history`，与聚合表分支口径不同，同一指标可能给出两个数。sonvel 实现 B3 时必须统一口径。

---
