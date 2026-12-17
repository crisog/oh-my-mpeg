//! Pure domain types for ohmympeg (images, videos, audio extraction, and frame archives).

use std::num::NonZeroU64;
use std::path::PathBuf;

pub const MAX_QUEUE_ITEMS: usize = 256;
pub const MAX_DIMENSION_PX: u32 = 16_384;
/// Minimum frame extraction rate in hundredths of FPS (`0.10 fps` = 1 frame every 10 seconds).
pub const MIN_FPS_X100: u32 = 10;
/// Maximum frame extraction rate in hundredths of FPS (`60.00 fps`).
pub const MAX_FPS_X100: u32 = 6_000;
/// Hard cap on frames extracted per video so accidental high-FPS extraction on long movies cannot
/// exhaust disk space.
pub const MAX_EXTRACTED_FRAMES: u32 = 1_000;

/// Stable non-zero identifier for a queued media item, preventing index/ID confusion and allowing
/// niche-packed `Option<ItemId>` (`8 B`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct ItemId(NonZeroU64);

impl ItemId {
    pub const fn new(raw: u64) -> Option<Self> {
        match NonZeroU64::new(raw) {
            Some(nz) => Some(Self(nz)),
            None => None,
        }
    }

    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Image,
    Video,
}

impl MediaKind {
    pub const fn is_video(self) -> bool {
        matches!(self, Self::Video)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutputCategory {
    Image,
    Video,
    Audio,
    Frames,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutputFormat {
    // Image outputs
    WebP,
    Avif,
    Jpg,
    Png,
    Gif,
    Tiff,
    Bmp,
    Ico,
    Qoi,
    // Video, audio extraction, and frame archive outputs
    Mp4,
    VideoGif,
    WebM,
    Mp3,
    M4a,
    Wav,
    Flac,
    Frames,
}

impl OutputFormat {
    pub const IMAGE_ALL: [Self; 9] = [
        Self::WebP,
        Self::Avif,
        Self::Jpg,
        Self::Png,
        Self::Gif,
        Self::Tiff,
        Self::Bmp,
        Self::Ico,
        Self::Qoi,
    ];

    pub const VIDEO_ALL: [Self; 8] = [
        Self::Mp4,
        Self::VideoGif,
        Self::Mp3,
        Self::Frames,
        Self::WebM,
        Self::M4a,
        Self::Wav,
        Self::Flac,
    ];

    pub const ALL: [Self; 17] = [
        Self::WebP,
        Self::Avif,
        Self::Jpg,
        Self::Png,
        Self::Gif,
        Self::Tiff,
        Self::Bmp,
        Self::Ico,
        Self::Qoi,
        Self::Mp4,
        Self::VideoGif,
        Self::WebM,
        Self::Mp3,
        Self::M4a,
        Self::Wav,
        Self::Flac,
        Self::Frames,
    ];

    pub const fn category(self) -> OutputCategory {
        match self {
            Self::WebP
            | Self::Avif
            | Self::Jpg
            | Self::Png
            | Self::Gif
            | Self::Tiff
            | Self::Bmp
            | Self::Ico
            | Self::Qoi => OutputCategory::Image,
            Self::Mp4 | Self::VideoGif | Self::WebM => OutputCategory::Video,
            Self::Mp3 | Self::M4a | Self::Wav | Self::Flac => OutputCategory::Audio,
            Self::Frames => OutputCategory::Frames,
        }
    }

    pub const fn source_media_kind(self) -> MediaKind {
        match self.category() {
            OutputCategory::Image => MediaKind::Image,
            OutputCategory::Video | OutputCategory::Audio | OutputCategory::Frames => {
                MediaKind::Video
            }
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::WebP => "WebP",
            Self::Avif => "AVIF",
            Self::Jpg => "JPG",
            Self::Png => "PNG",
            Self::Gif | Self::VideoGif => "GIF",
            Self::Tiff => "TIFF",
            Self::Bmp => "BMP",
            Self::Ico => "ICO",
            Self::Qoi => "QOI",
            Self::Mp4 => "MP4",
            Self::WebM => "WebM",
            Self::Mp3 => "MP3",
            Self::M4a => "M4A",
            Self::Wav => "WAV",
            Self::Flac => "FLAC",
            Self::Frames => "Frames",
        }
    }

    pub const fn extension(self) -> &'static str {
        self.extension_with(ArchiveFormat::Zip)
    }

    pub const fn extension_with(self, archive: ArchiveFormat) -> &'static str {
        match self {
            Self::WebP => "webp",
            Self::Avif => "avif",
            Self::Jpg => "jpg",
            Self::Png => "png",
            Self::Gif | Self::VideoGif => "gif",
            Self::Tiff => "tiff",
            Self::Bmp => "bmp",
            Self::Ico => "ico",
            Self::Qoi => "qoi",
            Self::Mp4 => "mp4",
            Self::WebM => "webm",
            Self::Mp3 => "mp3",
            Self::M4a => "m4a",
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::Frames => archive.extension(),
        }
    }

    /// Unique key slug for UI element keys (distinguishing image `gif` from video `vgif`).
    pub const fn key_slug(self) -> &'static str {
        match self {
            Self::VideoGif => "vgif",
            Self::Frames => "frames",
            _ => self.extension(),
        }
    }

    pub const fn supports_quality(self) -> bool {
        matches!(
            self,
            Self::WebP | Self::Avif | Self::Jpg | Self::Png | Self::Mp4 | Self::WebM
        )
    }

    pub const fn supports_lossless(self) -> bool {
        matches!(self, Self::WebP | Self::Avif)
    }

    pub const fn supports_audio_bitrate(self) -> bool {
        matches!(self, Self::Mp3 | Self::M4a)
    }

    pub const fn supports_visual_transforms(self) -> bool {
        !matches!(self.category(), OutputCategory::Audio)
    }

    /// Formats the GPU UI decodes directly without an `ffmpeg` PNG preview fallback.
    pub const fn native_preview_supported(self) -> bool {
        matches!(
            self,
            Self::WebP
                | Self::Avif
                | Self::Jpg
                | Self::Png
                | Self::Gif
                | Self::VideoGif
                | Self::Bmp
                | Self::Ico
        )
    }

    /// Formats that produce a visual preview frame for Before/After comparison.
    pub const fn produces_visual_preview(self) -> bool {
        matches!(self.category(), OutputCategory::Image | OutputCategory::Video)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AudioChannels {
    Stereo,
    Mono,
}

impl AudioChannels {
    pub const fn count(self) -> u8 {
        match self {
            Self::Stereo => 2,
            Self::Mono => 1,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Stereo => "Stereo",
            Self::Mono => "Mono",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VideoAudioMode {
    Keep,
    Mono,
    Mute,
}

impl VideoAudioMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Keep => "Keep",
            Self::Mono => "Mono",
            Self::Mute => "Mute",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArchiveFormat {
    Zip,
    TarGz,
}

impl ArchiveFormat {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::TarGz => "GZIP",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::TarGz => "GZ",
        }
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::TarGz => "tar.gz",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FrameImageFormat {
    Png,
    Jpg,
}

impl FrameImageFormat {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpg => "JPG",
        }
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpg => "jpg",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResizeMode {
    Original,
    Fit,
    Fill,
    Force,
    ScalePercent,
}

impl ResizeMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::Fit => "Fit",
            Self::Fill => "Fill",
            Self::Force => "Force",
            Self::ScalePercent => "Scale %",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rotation {
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl Rotation {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Deg0 => "0°",
            Self::Deg90 => "90°",
            Self::Deg180 => "180°",
            Self::Deg270 => "270°",
        }
    }

    pub const fn next_cw(self) -> Self {
        match self {
            Self::Deg0 => Self::Deg90,
            Self::Deg90 => Self::Deg180,
            Self::Deg180 => Self::Deg270,
            Self::Deg270 => Self::Deg0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConvertSettings {
    pub format: OutputFormat,
    /// `1..=100` (higher = better quality for lossy codecs, or stronger compression for PNG).
    pub quality: u8,
    pub lossless: bool,
    pub resize_mode: ResizeMode,
    pub target_width: Option<u32>,
    pub target_height: Option<u32>,
    pub scale_percent: u16,
    pub rotation: Rotation,
    pub flip_h: bool,
    pub flip_v: bool,
    pub strip_metadata: bool,
    pub output_dir: Option<PathBuf>,
    // Video / audio / frame-extraction controls
    pub video_audio: VideoAudioMode,
    pub audio_channels: AudioChannels,
    pub audio_bitrate_kbps: u16,
    pub gif_fps: u8,
    /// Frame extraction rate in hundredths of FPS (`10..=6000` => `0.10..=60.00` fps).
    pub frame_fps_x100: u32,
    pub frame_format: FrameImageFormat,
    pub archive_format: ArchiveFormat,
}

impl Default for ConvertSettings {
    fn default() -> Self {
        Self {
            format: OutputFormat::WebP,
            quality: 82,
            lossless: false,
            resize_mode: ResizeMode::Original,
            target_width: None,
            target_height: None,
            scale_percent: 50,
            rotation: Rotation::Deg0,
            flip_h: false,
            flip_v: false,
            strip_metadata: true,
            output_dir: None,
            video_audio: VideoAudioMode::Keep,
            audio_channels: AudioChannels::Stereo,
            audio_bitrate_kbps: 192,
            gif_fps: 12,
            frame_fps_x100: 100,
            frame_format: FrameImageFormat::Png,
            archive_format: ArchiveFormat::Zip,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaProbe {
    pub width: u32,
    pub height: u32,
    pub codec: Box<str>,
    pub pix_fmt: Box<str>,
    pub file_bytes: u64,
    pub duration_ms: Option<u64>,
    /// Video framerate stored in hundredths of FPS (e.g. `2997` = 29.97 fps).
    pub fps_x100: Option<u32>,
    pub has_audio: bool,
    pub audio_channels: Option<u8>,
    pub audio_codec: Option<Box<str>>,
}

pub fn parse_dimension(raw: &str) -> Option<u32> {
    let mut value: u32 = 0;
    let mut saw_digit = false;
    for b in raw.bytes() {
        if b.is_ascii_digit() {
            saw_digit = true;
            value = value.checked_mul(10)?.checked_add(u32::from(b - b'0'))?;
        }
    }
    (saw_digit && value > 0 && value <= MAX_DIMENSION_PX).then_some(value)
}

/// Parses a positive decimal FPS string (e.g. `"0.5"`, `"2"`, `"24.5"`) into hundredths of FPS
/// clamped to `MIN_FPS_X100..=MAX_FPS_X100`, rejecting negatives, zero, and malformed input.
pub fn parse_fps_x100(raw: &str) -> Option<u32> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let mut whole: u32 = 0;
    let mut frac: u32 = 0;
    let mut frac_digits: u32 = 0;
    let mut in_frac = false;
    let mut saw_digit = false;

    for b in s.bytes() {
        match b {
            b'0'..=b'9' => {
                saw_digit = true;
                let d = u32::from(b - b'0');
                if in_frac {
                    if frac_digits < 2 {
                        frac = frac * 10 + d;
                        frac_digits += 1;
                    }
                } else {
                    whole = whole.checked_mul(10)?.checked_add(d)?;
                    if whole > MAX_FPS_X100 {
                        return None;
                    }
                }
            }
            b'.' if !in_frac => in_frac = true,
            _ => return None,
        }
    }
    if !saw_digit {
        return None;
    }
    let scaled_frac = match frac_digits {
        0 => 0,
        1 => frac * 10,
        _ => frac,
    };
    let total = whole.checked_mul(100)?.checked_add(scaled_frac)?;
    (MIN_FPS_X100..=MAX_FPS_X100).contains(&total).then_some(total)
}

pub fn format_fps_x100(fps_x100: u32) -> String {
    let whole = fps_x100 / 100;
    let rem = fps_x100 % 100;
    if rem == 0 {
        format!("{whole}")
    } else if rem.is_multiple_of(10) {
        format!("{whole}.{}", rem / 10)
    } else {
        format!("{whole}.{rem:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bounded_pixel_dimensions_without_allocating() {
        assert_eq!(parse_dimension("1920"), Some(1920));
        assert_eq!(parse_dimension(" 1080px "), Some(1080));
        assert_eq!(parse_dimension(""), None);
        assert_eq!(parse_dimension("0"), None);
        assert_eq!(parse_dimension("99999"), None);
    }

    #[test]
    fn parses_and_formats_bounded_fps_values_and_rejects_invalid_inputs() {
        assert_eq!(parse_fps_x100("0.1"), Some(10));
        assert_eq!(parse_fps_x100("0.25"), Some(25));
        assert_eq!(parse_fps_x100("0.5"), Some(50));
        assert_eq!(parse_fps_x100("2"), Some(200));
        assert_eq!(parse_fps_x100("29.97"), Some(2997));
        assert_eq!(parse_fps_x100("60"), Some(6000));

        assert_eq!(parse_fps_x100(""), None);
        assert_eq!(parse_fps_x100("0"), None);
        assert_eq!(parse_fps_x100("0.05"), None);
        assert_eq!(parse_fps_x100("-2"), None);
        assert_eq!(parse_fps_x100("61"), None);
        assert_eq!(parse_fps_x100("1.2.3"), None);
        assert_eq!(parse_fps_x100("abc"), None);

        assert_eq!(format_fps_x100(100), "1");
        assert_eq!(format_fps_x100(50), "0.5");
        assert_eq!(format_fps_x100(25), "0.25");
        assert_eq!(format_fps_x100(2997), "29.97");
    }
}
