# sonvel

一款使用 Rust 与 gpui-kit 开发的 Windows 桌面音乐播放器，目前处于 P4 界面精修阶段。

## 当前功能

- 扫描用户选择的音乐目录并建立本地曲库
- 使用 SQLite 与 FTS5 管理曲目和搜索索引
- 曲库虚拟列表、滚动加载、搜索与行悬停/当前播放高亮
- 本地播放引擎：播放/暂停、停止、上一首/下一首、进度拖动与音量控制
- 列表循环、单曲循环与随机播放；播放队列查看
- 右侧「正在播放」面板：异步读取内嵌封面、标题/艺人/专辑展示
- 深色 / 浅色全局主题，可在设置页即时切换并持久化
- 左右侧栏折叠；右侧面板支持视图切换与沉浸式全屏（“退出全屏”/Esc）
- 应用内与全局双轨快捷键、系统托盘、配置持久化

歌词解析与沉浸页真实歌词内容仍在开发中。项目当前仅面向 Windows。

## 开发环境

- Rust 1.89 或更新版本（Edition 2024）
- Windows 和 Visual Studio C++ Build Tools（用于构建 GPUI 与 bundled SQLite）

```powershell
cargo check --all-targets
cargo run
```

应用数据保存在用户目录；本机 `.sonvel_data` 等运行数据不会纳入版本控制。

## 开源许可

本项目按 MIT License 发布，详见 [LICENSE](LICENSE)。
