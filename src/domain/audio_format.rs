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

    /// 是否为无损格式。
    ///
    /// 判定只看编码家族，不看位深/码率：FLAC / ALAC / WAV / AIFF 本身不丢信息，
    /// MP3 / AAC / Ogg Vorbis 一定有损。
    pub fn is_lossless(self) -> bool {
        matches!(
            self,
            Self::Flac | Self::M4aAlac | Self::WavPcm | Self::AiffPcm
        )
    }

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

/// 音质等级。
///
/// 由「格式是否无损 + 位深 + 采样率 + 码率」共同判定。只用于播放条展示，
/// 不参与列表排序或筛选——列表行保持精简，不为此多读列。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QualityTier {
    /// Hi-Res：位深 ≥ 24 bit 且采样率 ≥ 48 kHz。
    HiRes,
    /// 无损但未达 Hi-Res。
    Lossless,
    /// 有损且码率 ≥ 256 kbps。
    High,
    /// 有损且码率低于 256 kbps，或信息不足。
    Standard,
}

impl QualityTier {
    /// 短标签，播放条用。
    pub fn label(self) -> &'static str {
        match self {
            Self::HiRes => "HR",
            Self::Lossless => "SQ",
            Self::High => "HQ",
            Self::Standard => "STD",
        }
    }

    /// 悬浮提示用的完整说明。
    pub fn description(self) -> &'static str {
        match self {
            Self::HiRes => "Hi-Res 高解析度音频",
            Self::Lossless => "无损音频",
            Self::High => "高品质（有损）",
            Self::Standard => "标准音质",
        }
    }

    /// 转成整数，供 SQL 里算好的等级列落成数字（比字符串省空间、比较也快）。
    pub fn to_code(self) -> i64 {
        match self {
            Self::Standard => 0,
            Self::High => 1,
            Self::Lossless => 2,
            Self::HiRes => 3,
        }
    }

    /// 从整数还原。越界值一律按 Standard 兜底，不 panic。
    pub fn from_code(code: i64) -> Self {
        match code {
            3 => Self::HiRes,
            2 => Self::Lossless,
            1 => Self::High,
            _ => Self::Standard,
        }
    }

    /// 综合判定音质等级。
    ///
    /// `bit_depth` / `sample_rate_hz` / `bitrate_kbps` 都可能缺失（有损格式没有
    /// 位深，部分容器读不出采样率），缺失时按已知信息降级判定，绝不编造。
    pub fn from_properties(
        format: AudioFormat,
        bit_depth: Option<u32>,
        sample_rate_hz: Option<u32>,
        bitrate_kbps: Option<u32>,
    ) -> Self {
        if format.is_lossless() {
            // Hi-Res 需要位深与采样率同时达标；任一项缺失就无法确认，按无损处理。
            let deep = bit_depth.is_some_and(|depth| depth >= 24);
            let wide = sample_rate_hz.is_some_and(|rate| rate >= 48_000);
            if deep && wide {
                Self::HiRes
            } else {
                Self::Lossless
            }
        } else if bitrate_kbps.is_some_and(|rate| rate >= 256) {
            Self::High
        } else {
            Self::Standard
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AudioFormat, QualityTier};

    #[test]
    fn lossless_formats_are_recognised() {
        assert!(AudioFormat::Flac.is_lossless());
        assert!(AudioFormat::M4aAlac.is_lossless());
        assert!(!AudioFormat::Mp3.is_lossless());
        assert!(!AudioFormat::M4aAac.is_lossless());
        assert!(!AudioFormat::OggVorbis.is_lossless());
    }

    #[test]
    fn hi_res_needs_both_depth_and_sample_rate() {
        let hi = QualityTier::from_properties(AudioFormat::Flac, Some(24), Some(96_000), None);
        assert_eq!(hi, QualityTier::HiRes);

        // 位深够但采样率不够：只能算无损。
        let shallow = QualityTier::from_properties(AudioFormat::Flac, Some(24), Some(44_100), None);
        assert_eq!(shallow, QualityTier::Lossless);

        // 采样率够但位深是 16：老 CD 规格，算无损而非 Hi-Res。
        let cd = QualityTier::from_properties(AudioFormat::Flac, Some(16), Some(96_000), None);
        assert_eq!(cd, QualityTier::Lossless);

        // 属性缺失：不猜，按无损兜底。
        let unknown = QualityTier::from_properties(AudioFormat::Flac, None, None, None);
        assert_eq!(unknown, QualityTier::Lossless);
    }

    #[test]
    fn lossy_tiers_follow_bitrate_threshold() {
        let high = QualityTier::from_properties(AudioFormat::Mp3, None, Some(44_100), Some(320));
        assert_eq!(high, QualityTier::High);

        // 正好 256 也算高品质（含边界）。
        let boundary = QualityTier::from_properties(AudioFormat::Mp3, None, None, Some(256));
        assert_eq!(boundary, QualityTier::High);

        let low = QualityTier::from_properties(AudioFormat::Mp3, None, None, Some(128));
        assert_eq!(low, QualityTier::Standard);

        // 码率未知同样降级为标准，不误报高品质。
        let unknown = QualityTier::from_properties(AudioFormat::OggVorbis, None, None, None);
        assert_eq!(unknown, QualityTier::Standard);
    }
}
