#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioFormat {
    Mp1,
    Mp2,
    Mp3,
    M4aAac,
    M4aAlac,
    OggVorbis,
    WavPcm,
    AiffPcm,
    Flac,
}

impl AudioFormat {
    pub const DEFAULT_SUPPORTED: [Self; 9] = [
        Self::Mp1,
        Self::Mp2,
        Self::Mp3,
        Self::M4aAac,
        Self::M4aAlac,
        Self::OggVorbis,
        Self::WavPcm,
        Self::AiffPcm,
        Self::Flac,
    ];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp1 => "mp1",
            Self::Mp2 => "mp2",
            Self::Mp3 => "mp3",
            Self::M4aAac | Self::M4aAlac => "m4a",
            Self::OggVorbis => "ogg",
            Self::WavPcm => "wav",
            Self::AiffPcm => "aiff",
            Self::Flac => "flac",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mp1 => "MP1",
            Self::Mp2 => "MP2",
            Self::Mp3 => "MP3",
            Self::M4aAac => "AAC",
            Self::M4aAlac => "ALAC",
            Self::OggVorbis => "OGG Vorbis",
            Self::WavPcm => "WAV PCM",
            Self::AiffPcm => "AIFF PCM",
            Self::Flac => "FLAC",
        }
    }
}

pub fn is_default_supported(extension: &str) -> bool {
    AudioFormat::from_extension(extension).is_some()
}

impl AudioFormat {
    /// 由扩展名（可带点、大小写不限）还原格式。
    /// 未知扩展名返回 `None`，调用方决定兜底策略。
    pub fn from_extension(extension: &str) -> Option<Self> {
        let extension = extension.trim_start_matches('.').to_ascii_lowercase();
        Self::DEFAULT_SUPPORTED
            .into_iter()
            .find(|format| format.extension() == extension)
    }
}
