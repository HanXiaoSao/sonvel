# sonvel

一款使用 Rust 与 gpui-kit 开发的 Windows 桌面音乐播放器，目前仍处于早期开发阶段。

## 当前功能

- 扫描用户选择的音乐目录并建立本地曲库
- 使用 SQLite 与 FTS5 管理曲目和搜索索引
- 曲库虚拟列表、滚动加载与搜索
- 暗色主题、设置页和基础扫描状态

播放引擎等功能仍在开发中。项目当前仅面向 Windows。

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
