//! sonvel 库根。
//!
//! 分层依赖单向：`ui` → `application` → `domain` ← `infrastructure`。
//! 可执行文件只负责组装，因此所有能力都从这里公开，便于集成测试直接调用。
//!
//! 模块命名说明：`base` 刻意避开 `core`，因为 `core` 是 Rust 内置 crate，
//! 与之同名会让 `core::fmt` 之类的标准路径产生歧义。

pub mod application;
pub mod base;
pub mod domain;
pub mod infrastructure;
pub mod ui;
