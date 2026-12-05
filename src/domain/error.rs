//! 领域错误。
//!
//! 领域层不依赖任何存储实现，因此这里只描述"失败的性质"，
//! 具体实现（SQLite、文件系统）负责把自己的错误映射进来。

#[derive(Debug, thiserror::Error)]
pub enum RepositoryError {
    /// 存储介质不可用：文件打不开、磁盘满、目录无权限。
    #[error("storage unavailable: {0}")]
    Unavailable(String),
    /// 语句执行失败：约束冲突、SQL 语法、迁移失败。
    #[error("storage query failed: {0}")]
    Query(String),
    /// 并发访问冲突，调用方可重试。
    #[error("storage locked")]
    Locked,
}

/// 扫描过程错误。
#[derive(Debug, thiserror::Error)]
pub enum ScannerError {
    /// 根目录无法遍历（不存在、无权限、路径非法）。
    #[error("cannot traverse {path}: {reason}")]
    Traverse { path: String, reason: String },
    /// 用户主动取消。
    #[error("scan cancelled")]
    Cancelled,
}

/// 歌词读取失败。
///
/// 只有真正的 IO 失败才会产生这个错误；「没有歌词」用 `Ok(None)` 表达。
#[derive(Debug, thiserror::Error)]
pub enum LyricsError {
    #[error("lyrics io error: {0}")]
    Io(#[from] std::io::Error),
}
