//! 内嵌封面提取。
//!
//! 只负责「音频文件路径 → 封面字节 + MIME」，不做解码、不碰 GPUI。
//! 解码放在 UI 层的后台任务里完成，避免基础设施层反向依赖界面。

use std::path::Path;

use lofty::file::TaggedFileExt;
use lofty::picture::MimeType;

#[derive(Debug, thiserror::Error)]
pub enum CoverError {
    #[error("cannot parse audio tags: {0}")]
    Tag(String),
}

/// 从标签里读出的原始封面数据。
#[derive(Debug, Clone)]
pub struct CoverArt {
    pub bytes: Vec<u8>,
    pub mime_type: Option<MimeType>,
}

/// 读取音频文件的内嵌封面；没有封面时返回 `Ok(None)`。
pub fn load_cover_art(path: &Path) -> Result<Option<CoverArt>, CoverError> {
    let tagged = lofty::read_from_path(path).map_err(|error| CoverError::Tag(error.to_string()))?;
    let Some(picture) = tagged.tags().iter().find_map(|tag| tag.pictures().first()) else {
        return Ok(None);
    };

    let bytes = picture.data();
    if bytes.is_empty() {
        return Ok(None);
    }

    Ok(Some(CoverArt {
        bytes: bytes.to_vec(),
        mime_type: picture.mime_type().cloned(),
    }))
}
