# sonvel Agent 接手开发规范（项目上下文与架构指南）

> **致接手的 AI 开发助手**：你即将参与一个专业级 Rust 桌面音乐播放器的开发。请先读本文，再读 `docs/DEVELOPMENT_GUIDE.md`（架构决策与体检路线）。

## 一、当前状态

- P0 / P1、P1.3、P2 播放闭环、P3 系统集成、P4 界面精修、P5 内存治理与基建加固均已完成。
- 2026-12-04 完成一轮全量代码体检与修复：扫描完整性、播放状态机、设备恢复、统一错误提示、CI、迁移与扫描测试、缩略图并发控制。
- 待办与优先级见 `DEVELOPMENT_GUIDE.md` 第 14 节，不要凭印象新增抽象。

## 二、模块地图

- `src/base/`：`config.rs`（多级降级配置）、`bus.rs`（`AppEvent` 有界事件总线 + 节流）、`id.rs`、`time.rs`。
- `src/domain/`：`track.rs`（实体与读模型）、`ports.rs`（`TrackRepository` / `TrackScanner` / `AudioOutputPort`）、`error.rs`。
- `src/application/`：`library.rs` 编排扫描入库、死链清理、分页查询与正在播放详情。
- `src/infrastructure/`：
  - `db/`：SQLite 实现，`migrations.rs` 用 `PRAGMA user_version` 版本化迁移；FTS 索引由 Repository 在写事务内同步，不使用触发器。
  - `scanner/`：`walkdir` + `lofty`；返回 `ScanOutcome.complete` 标记本次是否完整遍历。
  - `player/`：`PlayerActor` 专用线程 + `rodio_output.rs`（`AudioOutputPort` 实现）。
  - `system/`：系统托盘与全局热键；`image_loader.rs` 提取内嵌封面。
- `src/ui/`：
  - `state.rs`：`UiState` 含分页、播放队列、导航栈、扫描状态；`NowPlayingState` 独立管理当前曲目与封面。
  - `app.rs`：组合根，处理事件、渲染三栏、持有全局 toast。
  - `components/`：组件只接收 `ThemeTokens` 与回调；列表用 `uniform_list`，缩略图由 `ThumbnailStore` 管理。

## 三、架构约束（必须遵守）

1. **依赖方向单向**：`ui → application → domain ← infrastructure`；领域层不得依赖 `gpui_kit`、`rusqlite`、`rodio`。
2. **UI 不碰底层资源**：播放只发 `PlayerCommand`，状态只收 `AppEvent`；禁止直接操作 `Sink` 或自行计算进度。
3. **render 无副作用**：禁止在 `render()` 中读文件、查数据库、解码图片或启动耗时任务。
4. **跨线程只走有界通道**：`crossbeam_channel` 全部 `bounded`；进度事件可丢弃，关键事件不可静默丢失。
5. **异步结果要校验身份**：封面、搜索、播放、缩略图均用 generation / `request_id` 丢弃过期结果。
6. **主题只走 `ThemeTokens`**：组件内禁止 `cx.theme()` 或硬编码颜色。

## 四、踩坑记录（不要重犯）

1. **ACL 与路径降级**：`%LOCALAPPDATA%` 可能因 ACL 拒绝访问，配置层已按 `LOCALAPPDATA → Roaming → Documents → 当前目录 .sonvel_data` 降级。不要提权、不要改 ACL，实际路径看日志。
2. **MSVC 编译 bundled SQLite**：`[profile.dev.package.libsqlite3-sys] debug = 0` 用于规避调试符号问题，不要随意移除。
3. **DXGI 调试层不是必需**：开发 profile 已对 GPUI Windows crate 关闭 debug assertions，避免缺 Graphics Tools 时报 `0x887A002D`。
4. **不要用 `window.blur` 释放焦点**：会让整个窗口失焦，导致应用内快捷键失效；应把焦点归还 Root 的 `FocusHandle`。
5. **`accent` 明暗方向不稳定**：当前播放行前景统一用 `tokens.foreground`，不要再用 `accent` 直接当文字色。
6. **虚拟列表行必须显式定宽**：行要 `w_full`，列宽用明确百分比，避免 `flex_basis(0)` 塌缩。
7. **扫描清理要看 `complete`**：只有完整扫描才允许 `remove_missing_under`，否则移动硬盘/NAS 离线会误删记录。
8. **图片必须解码前缩放**：缩略图 64×64、大图 512×512，配合 LRU 500 与 8 并发，避免内存失控。

## 五、协作方式

1. 动手前先说明「要改哪个模块、具体改什么」。
2. 严格按用户下发的单一小步骤执行，不擅自扩大范围。
3. 助手可执行 `cargo check` / `cargo clippy` / `cargo fmt`；`cargo run`、`cargo test` 与实机验证由用户执行（用户明确要求时除外）。
4. 改完立即停下并回执：改了什么、为什么、验证结果、遗留风险。
5. 每次改动后同步更新 `docs/DEVELOPMENT_GUIDE.md` 的相关章节与变更记录。

**如果你已掌握以上上下文，请回复：「项目架构与避坑指南已加载，等待指令。」**
