//! Pure domain types for ohmympeg.

use std::num::NonZeroU64;
use std::path::PathBuf;

pub const MAX_QUEUE_ITEMS: usize = 256;
pub const MAX_DIMENSION_PX: u32 = 16_384;

/// Stable non-zero identifier for a queued image, preventing index/ID confusion and allowing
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
pub enum OutputFormat {
    WebP,
    Avif,
    Jpg,
    Png,
    Gif,
    Tiff,
    Bmp,
    Ico,
    Qoi,
}

impl OutputFormat {
    pub const ALL: [Self; 9] = [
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

    pub const fn label(self) -> &'static str {
        match self {
            Self::WebP => "WebP",
            Self::Avif => "AVIF",
            Self::Jpg => "JPG",
            Self::Png => "PNG",
            Self::Gif => "GIF",
            Self::Tiff => "TIFF",
            Self::Bmp => "BMP",
            Self::Ico => "ICO",
            Self::Qoi => "QOI",
        }
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::WebP => "webp",
            Self::Avif => "avif",
            Self::Jpg => "jpg",
            Self::Png => "png",
            Self::Gif => "gif",
            Self::Tiff => "tiff",
            Self::Bmp => "bmp",
            Self::Ico => "ico",
            Self::Qoi => "qoi",
        }
    }

    pub const fn supports_quality(self) -> bool {
        matches!(self, Self::WebP | Self::Avif | Self::Jpg | Self::Png)
    }

    pub const fn supports_lossless(self) -> bool {
        matches!(self, Self::WebP | Self::Avif)
    }

    /// Formats the GPU UI decodes natively without an `ffmpeg` PNG preview fallback.
    pub const fn native_preview_supported(self) -> bool {
        matches!(
            self,
            Self::WebP | Self::Avif | Self::Jpg | Self::Png | Self::Gif | Self::Bmp | Self::Ico
        )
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
}
