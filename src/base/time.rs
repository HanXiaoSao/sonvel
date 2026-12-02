//! 时间戳类型。
//!
//! 领域层与持久化层统一使用 Unix 毫秒，避免毫秒 / 秒混用，也不引入时间库依赖。

use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Timestamp(i64);

impl Timestamp {
    pub const EPOCH: Self = Self(0);

    pub const fn from_millis(millis: i64) -> Self {
        Self(millis)
    }

    pub const fn as_millis(self) -> i64 {
        self.0
    }

    pub fn now() -> Self {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis())
            .unwrap_or_default();
        let clamped = i64::try_from(millis).unwrap_or(i64::MAX);
        Self(clamped)
    }

    pub const fn is_epoch(self) -> bool {
        self.0 == 0
    }
}
