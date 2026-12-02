//! 强类型标识符。
//!
//! 所有实体 ID 都包成新类型，避免 `i64` / `String` 在服务签名之间互相串用。
//! 数据库层负责 `i64` 与新类型之间的显式转换。

macro_rules! define_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(i64);

        impl $name {
            /// 从数据库或外部输入还原 ID。调用方需保证来源可信。
            pub const fn from_raw(raw: i64) -> Self {
                Self(raw)
            }

            /// 取出底层数值，仅用于持久化与日志。
            pub const fn raw(self) -> i64 {
                self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                std::fmt::Display::fmt(&self.0, f)
            }
        }
    };
}

define_id! {
    /// 曲目主键。
    TrackId
}

define_id! {
    /// 专辑主键。
    AlbumId
}

define_id! {
    /// 艺人主键。
    ArtistId
}

define_id! {
    /// 歌单主键。
    PlaylistId
}
