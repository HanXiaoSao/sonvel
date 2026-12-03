# sonvel Agent 接手开发规范（项目上下文与架构指南）

> **致接手的 AI 开发助手**：你即将参与一个专业级 Rust 桌面音乐播放器的开发。请仔细阅读以下项目现状、架构地图和踩坑记录，避免重蹈覆辙。

## 一、 当前模块地图与状态
- `src/base/`：底层基础设施。包含 `config.rs`（多级降级配置）、`bus.rs`（AppEvent 事件总线 + 10Hz 节流）、`id.rs`。
- `src/domain/`：领域层。包含 `track.rs`（实体）、`ports.rs`（仓储与扫描接口）。
- `src/application/`：应用服务层。`library.rs` 负责编排扫描入库与分页查询。
- `src/infrastructure/`：
  - `db/`：SQLite 实现。**注意：FTS5 索引已改为纯应用层同步，废弃了触发器**。包含 `query_tracks_page` 分页与 FTS `MATCH` 查询。
  - `scanner/`：`walkdir` + `lofty` 扫描器。包含增量与失效路径清理（`remove_missing_under`）。
- `src/ui/`：
  - `state.rs`：`UiState` 是 UI 的唯一状态源。目前包含 `loaded_tracks`（分页数据）、`current_search_query`、`is_scanning` 等。
  - `app.rs`：顶层组装根。负责连接后台事件、发起扫描、调用分页加载。
  - `components/`：全量组件已剥离 `&UiContext`，只收 `ThemeTokens` 和 `Callback`。列表已使用 `uniform_list`。

## 二、 血泪踩坑记录（绝对不要重犯）
1. **数据库只读与权限降级**：因为 Windows 的 ACL 权限问题，`%LOCALAPPDATA%` 可能会拒绝访问。`config.rs` 中已实现了优雅降级，**当前实际数据目录已降级到项目根目录的 `.sonvel_data`**。千万不要强求提权去写 AppData。
2. **MSVC 编译 C 库报错**：Windows 下编译捆绑的 `libsqlite3-sys` 时，因为 `cc-rs` 与新版 MSVC 兼容问题会报错。**已在 Cargo.toml 中通过 `[profile.dev.package.libsqlite3-sys] debug = 0` 强行关掉调试符号解决**。不要乱动其他依赖配置。
3. **不要在 render 里做副作用**：进度条动画和搜索防抖都是挂载在独立的小 Entity 上，利用 `background_executor` 和 `Generation 校验` 做的。不要试图把 IO 逻辑写回 `render` 函数里。

## 三、 核心任务前置预警（下一步 P2：播放引擎）
明天你将接手 **P2 阶段：引入 `rodio` 播放引擎**。请提前牢记以下架构约束：
1. **`rodio::Sink` 不是 `Send`**：不能跨线程乱传，且 `OutputStream` 必须被持有，否则声音立刻停止。
2. **Actor 模式**：必须把播放器封装成 `PlayerActor`，跑在专用的 `std::thread` 中。
3. **指令与事件分离**：
   - UI 层只能向 Actor 发送 `PlayerCommand`（Play, Pause, Seek）。
   - Actor 通过 `AppEvent` 向外广播 `PlaybackSnapshot`（进度、状态），UI 收到后更新 `UiState`。
   - **绝对禁止 UI 直接操作 Sink，也绝对禁止 UI 自己去计算进度**。

## 四、 协作与交接方式
1. 每次收到任务后，先查阅 `docs/DEVELOPMENT_GUIDE.md` 中对应的架构决策（D-01 到 D-15）。
2. 严格按照用户下发的“单一小步骤”执行。
3. 执行前先说明：“我将要修改的模块是 X，具体的改动是 Y”。
4. 改完后立即停下，跑 `cargo check`，输出回执。

**如果你已掌握以上项目上下文，请回复：“项目架构与避坑指南已加载。已准备好接手 P2 播放引擎开发，等待指令。”**