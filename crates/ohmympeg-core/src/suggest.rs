//! Input-aware smart format suggestions and instant pre-conversion size estimation for images and
//! videos.
//!
//! Runs purely in memory in microseconds so every format pill shows realistic size, delta, and
//! frame-count estimates before `ffmpeg`, `cwebp`, `zip`, or `tar` does any work.

use std::path::Path;

use crate::format::detect_media_kind;
use crate::toolchain::Toolchain;
use crate::types::{
    ArchiveFormat, AudioChannels, ConvertSettings, FrameImageFormat, MAX_EXTRACTED_FRAMES,
    MAX_FPS_X100, MIN_FPS_X100, MediaKind, MediaProbe, OutputCategory, OutputFormat, ResizeMode,
    Rotation, VideoAudioMode,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    // Images
    Png,
    Jpg,
    WebP,
    Avif,
    Heic,
    Gif,
    Tiff,
    Bmp,
    Ico,
    Qoi,
    // Videos
    Mp4,
    Mov,
    Mkv,
    WebM,
    Avi,
    VideoOther,
    Other,
}

impl SourceKind {
    pub const fn media_kind(self) -> MediaKind {
        match self {
            Self::Mp4 | Self::Mov | Self::Mkv | Self::WebM | Self::Avi | Self::VideoOther => {
                MediaKind::Video
            }
            _ => MediaKind::Image,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputProfile {
    pub media_kind: MediaKind,
    pub kind: SourceKind,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub source_bytes: u64,
    pub has_alpha: bool,
    pub is_icon_sized: bool,
    pub duration_ms: Option<u64>,
    pub fps_x100: Option<u32>,
    pub has_audio: bool,
    pub audio_channels: Option<u8>,
}

impl InputProfile {
    pub fn from_item(path: &Path, source_bytes: u64, probe: Option<&MediaProbe>) -> Self {
        let kind = detect_source_kind(path, probe);
        let media_kind = detect_media_kind(path).unwrap_or_else(|| kind.media_kind());
        let width = probe.map(|p| p.width).filter(|&w| w > 0);
        let height = probe.map(|p| p.height).filter(|&h| h > 0);
        let has_alpha = if media_kind.is_video() {
            false
        } else {
            probe.map_or_else(
                || matches!(kind, SourceKind::Ico),
                |p| pix_fmt_has_alpha(&p.pix_fmt),
            )
        };
        let is_icon_sized = !media_kind.is_video()
            && match (width, height) {
                (Some(w), Some(h)) if w > 0 && h > 0 && w <= 512 && h <= 512 => {
                    let ratio = w.max(h) as f32 / w.min(h) as f32;
                    ratio <= 1.25
                }
                _ => false,
            };
        let duration_ms = probe.and_then(|p| p.duration_ms);
        let fps_x100 = probe.and_then(|p| p.fps_x100);
        // Before ffprobe completes on a video, assume audio exists so audio pill does not flash in.
        let has_audio = if media_kind.is_video() {
            probe.is_none_or(|p| p.has_audio)
        } else {
            false
        };
        let audio_channels = probe.and_then(|p| p.audio_channels);
        Self {
            media_kind,
            kind,
            width,
            height,
            source_bytes,
            has_alpha,
            is_icon_sized,
            duration_ms,
            fps_x100,
            has_audio,
            audio_channels,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatSuggestion {
    pub format: OutputFormat,
    pub badge: &'static str,
    pub reason: &'static str,
    pub recommended: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SizeEstimate {
    pub estimated_bytes: u64,
    pub low_bytes: u64,
    pub high_bytes: u64,
    /// Signed percentage change relative to source (`-84` = 84% smaller, `+30` = 30% larger).
    pub delta_percent: i32,
    /// Positive means bytes saved; negative means file will grow.
    pub savings_bytes: i64,
    pub out_width: Option<u32>,
    pub out_height: Option<u32>,
    /// Predicted frame count for animated GIF or extracted frame archives.
    pub estimated_frames: Option<u32>,
    /// True when source dimensions/duration from `ffprobe` were available to calibrate.
    pub calibrated: bool,
}

impl SizeEstimate {
    pub const fn is_smaller(&self) -> bool {
        self.savings_bytes >= 0
    }
}

pub fn detect_source_kind(path: &Path, probe: Option<&MediaProbe>) -> SourceKind {
    // Classify video containers by extension first so HEVC/AV1 videos never get misclassified as
    // HEIC or AVIF still images.
    if detect_media_kind(path) == Some(MediaKind::Video) {
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            return SourceKind::VideoOther;
        };
        return if ext.eq_ignore_ascii_case("mp4") || ext.eq_ignore_ascii_case("m4v") {
            SourceKind::Mp4
        } else if ext.eq_ignore_ascii_case("mov") {
            SourceKind::Mov
        } else if ext.eq_ignore_ascii_case("mkv") {
            SourceKind::Mkv
        } else if ext.eq_ignore_ascii_case("webm") {
            SourceKind::WebM
        } else if ext.eq_ignore_ascii_case("avi") {
            SourceKind::Avi
        } else {
            SourceKind::VideoOther
        };
    }

    if let Some(p) = probe {
        let c = p.codec.as_ref();
        let by_codec = if c.eq_ignore_ascii_case("png") || c.eq_ignore_ascii_case("apng") {
            Some(SourceKind::Png)
        } else if c.eq_ignore_ascii_case("mjpeg")
            || c.eq_ignore_ascii_case("jpeg")
            || c.eq_ignore_ascii_case("jpg")
            || c.eq_ignore_ascii_case("ljpeg")
        {
            Some(SourceKind::Jpg)
        } else if c.eq_ignore_ascii_case("webp") {
            Some(SourceKind::WebP)
        } else if c.eq_ignore_ascii_case("av1") {
            Some(SourceKind::Avif)
        } else if c.eq_ignore_ascii_case("hevc") || c.eq_ignore_ascii_case("h265") {
            Some(SourceKind::Heic)
        } else if c.eq_ignore_ascii_case("gif") {
            Some(SourceKind::Gif)
        } else if c.eq_ignore_ascii_case("tiff") {
            Some(SourceKind::Tiff)
        } else if c.eq_ignore_ascii_case("bmp") {
            Some(SourceKind::Bmp)
        } else if c.eq_ignore_ascii_case("qoi") {
            Some(SourceKind::Qoi)
        } else {
            None
        };
        if let Some(kind) = by_codec {
            return kind;
        }
    }

    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return SourceKind::Other;
    };
    if ext.eq_ignore_ascii_case("png") {
        SourceKind::Png
    } else if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") {
        SourceKind::Jpg
    } else if ext.eq_ignore_ascii_case("webp") {
        SourceKind::WebP
    } else if ext.eq_ignore_ascii_case("avif") {
        SourceKind::Avif
    } else if ext.eq_ignore_ascii_case("heic") || ext.eq_ignore_ascii_case("heif") {
        SourceKind::Heic
    } else if ext.eq_ignore_ascii_case("gif") {
        SourceKind::Gif
    } else if ext.eq_ignore_ascii_case("tif") || ext.eq_ignore_ascii_case("tiff") {
        SourceKind::Tiff
    } else if ext.eq_ignore_ascii_case("bmp") {
        SourceKind::Bmp
    } else if ext.eq_ignore_ascii_case("ico") {
        SourceKind::Ico
    } else if ext.eq_ignore_ascii_case("qoi") {
        SourceKind::Qoi
    } else {
        SourceKind::Other
    }
}

pub fn pix_fmt_has_alpha(pix_fmt: &str) -> bool {
    let b = pix_fmt.as_bytes();
    contains_ascii_icase(b, b"rgba")
        || contains_ascii_icase(b, b"bgra")
        || contains_ascii_icase(b, b"argb")
        || contains_ascii_icase(b, b"abgr")
        || contains_ascii_icase(b, b"yuva")
        || (b.len() >= 2 && b[..2].eq_ignore_ascii_case(b"ya"))
        || pix_fmt.eq_ignore_ascii_case("pal8")
}

fn contains_ascii_icase(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

/// Returns up to 4 contextual output format suggestions ranked for the given image or video input.
pub fn smart_suggestions(profile: InputProfile, toolchain: &Toolchain) -> Vec<FormatSuggestion> {
    if profile.media_kind.is_video() {
        return smart_video_suggestions(profile, toolchain);
    }

    let raw: &[(OutputFormat, &'static str, &'static str)] = match profile.kind {
        SourceKind::Heic => &[
            (OutputFormat::Jpg, "Best pick", "Universal photo · shares anywhere"),
            (OutputFormat::WebP, "Web ready", "Smaller file · crisp detail"),
            (OutputFormat::Png, "Lossless", "Exact copy · zero compression"),
            (OutputFormat::Avif, "Smallest", "Maximum savings · modern apps"),
        ],
        SourceKind::Png if profile.is_icon_sized && profile.has_alpha => &[
            (OutputFormat::WebP, "Best pick", "Tiny file · keeps transparency"),
            (OutputFormat::Ico, "Icon", "Website & Windows app icon"),
            (OutputFormat::Avif, "Smallest", "Ultra-compact modern format"),
            (OutputFormat::Jpg, "Universal", "Opens everywhere · no transparency"),
        ],
        SourceKind::Png if profile.has_alpha => &[
            (OutputFormat::WebP, "Best pick", "Much smaller · keeps transparency"),
            (OutputFormat::Avif, "Smallest", "Ultra-compact modern format"),
            (OutputFormat::Jpg, "Universal", "Works everywhere · flattens alpha"),
            (OutputFormat::Png, "Optimize", "Re-pack lossless PNG smaller"),
        ],
        SourceKind::Png => &[
            (OutputFormat::WebP, "Best pick", "Much smaller · stays sharp"),
            (OutputFormat::Jpg, "Universal", "Standard photo · works everywhere"),
            (OutputFormat::Avif, "Smallest", "Maximum size savings for web"),
            (OutputFormat::Png, "Optimize", "Re-pack lossless PNG smaller"),
        ],
        SourceKind::Jpg => &[
            (OutputFormat::WebP, "Best pick", "Smaller file · same visual quality"),
            (OutputFormat::Avif, "Smallest", "Maximum compression for web"),
            (OutputFormat::Jpg, "Compress", "Smaller universal JPG photo"),
            (OutputFormat::Png, "Lossless", "Edit cleanly without extra loss"),
        ],
        SourceKind::WebP if profile.has_alpha => &[
            (OutputFormat::Png, "Best pick", "Opens everywhere · keeps alpha"),
            (OutputFormat::Jpg, "Universal", "Small photo · flattens transparency"),
            (OutputFormat::Avif, "Smallest", "Even smaller modern format"),
            (OutputFormat::WebP, "Compress", "Re-encode WebP smaller"),
        ],
        SourceKind::WebP => &[
            (OutputFormat::Jpg, "Best pick", "Opens in every app & website"),
            (OutputFormat::Png, "Lossless", "Crisp copy · no re-compression"),
            (OutputFormat::Avif, "Smallest", "Even smaller modern format"),
            (OutputFormat::WebP, "Compress", "Re-encode WebP smaller"),
        ],
        SourceKind::Avif if profile.has_alpha => &[
            (OutputFormat::Png, "Best pick", "Opens everywhere · keeps alpha"),
            (OutputFormat::WebP, "Compact", "Wide web support · keeps alpha"),
            (OutputFormat::Jpg, "Universal", "Standard photo · flattens alpha"),
            (OutputFormat::Gif, "Classic", "Legacy compatibility"),
        ],
        SourceKind::Avif => &[
            (OutputFormat::Jpg, "Best pick", "Opens in every app & device"),
            (OutputFormat::WebP, "Compact", "Small · wider app support"),
            (OutputFormat::Png, "Lossless", "Zero extra quality loss"),
            (OutputFormat::Gif, "Classic", "Legacy compatibility"),
        ],
        SourceKind::Tiff | SourceKind::Bmp if profile.has_alpha => &[
            (OutputFormat::Png, "Best pick", "Huge savings · keeps transparency"),
            (OutputFormat::WebP, "Web ready", "Tiny file · keeps transparency"),
            (OutputFormat::Jpg, "Universal", "Smallest universal photo"),
            (OutputFormat::Avif, "Smallest", "Maximum compression"),
        ],
        SourceKind::Tiff | SourceKind::Bmp => &[
            (OutputFormat::Jpg, "Best pick", "Huge savings · universal photo"),
            (OutputFormat::WebP, "Web ready", "Even smaller & sharper for web"),
            (OutputFormat::Png, "Lossless", "Exact pixels · smaller than raw"),
            (OutputFormat::Avif, "Smallest", "Maximum compression"),
        ],
        SourceKind::Gif => &[
            (OutputFormat::WebP, "Best pick", "Smaller with full 24-bit color"),
            (OutputFormat::Png, "Lossless", "Crisp full-color still image"),
            (OutputFormat::Jpg, "Universal", "Standard photo format"),
            (OutputFormat::Avif, "Smallest", "Ultra-compact modern format"),
        ],
        SourceKind::Ico => &[
            (OutputFormat::Png, "Best pick", "Standard image · keeps alpha"),
            (OutputFormat::WebP, "Compact", "Tiny web image · keeps alpha"),
            (OutputFormat::Jpg, "Universal", "Standard image · flattens alpha"),
            (OutputFormat::Avif, "Smallest", "Ultra-compact modern format"),
        ],
        _ => &[
            (OutputFormat::WebP, "Best pick", "Compact & widely supported"),
            (OutputFormat::Jpg, "Universal", "Standard photo · works everywhere"),
            (OutputFormat::Png, "Lossless", "Exact copy · works everywhere"),
            (OutputFormat::Avif, "Smallest", "Maximum compression"),
        ],
    };

    filter_suggestions(raw, OutputFormat::IMAGE_ALL.as_slice(), toolchain)
}

fn smart_video_suggestions(profile: InputProfile, toolchain: &Toolchain) -> Vec<FormatSuggestion> {
    let raw: &[(OutputFormat, &'static str, &'static str)] = match (profile.kind, profile.has_audio)
    {
        (SourceKind::Mp4, true) => &[
            (OutputFormat::Mp4, "Compress", "Smaller H.264 MP4 · plays everywhere"),
            (OutputFormat::VideoGif, "Loop", "Animated GIF · palette optimized"),
            (OutputFormat::Mp3, "Audio", "Extract MP3 track · Stereo or Mono"),
            (OutputFormat::Frames, "Frames", "Extract frames at custom FPS · ZIP or GZIP"),
        ],
        (SourceKind::Mp4, false) => &[
            (OutputFormat::Mp4, "Compress", "Smaller H.264 MP4 · plays everywhere"),
            (OutputFormat::VideoGif, "Loop", "Animated GIF · palette optimized"),
            (OutputFormat::WebM, "Web", "Compact VP9 WebM video"),
            (OutputFormat::Frames, "Frames", "Extract frames at custom FPS · ZIP or GZIP"),
        ],
        (_, true) => &[
            (OutputFormat::Mp4, "Best pick", "Universal H.264 MP4 · plays everywhere"),
            (OutputFormat::VideoGif, "Loop", "Animated GIF · palette optimized"),
            (OutputFormat::Mp3, "Audio", "Extract MP3 track · Stereo or Mono"),
            (OutputFormat::Frames, "Frames", "Extract frames at custom FPS · ZIP or GZIP"),
        ],
        (_, false) => &[
            (OutputFormat::Mp4, "Best pick", "Universal H.264 MP4 · plays everywhere"),
            (OutputFormat::VideoGif, "Loop", "Animated GIF · palette optimized"),
            (OutputFormat::WebM, "Web", "Compact VP9 WebM video"),
            (OutputFormat::Frames, "Frames", "Extract frames at custom FPS · ZIP or GZIP"),
        ],
    };

    filter_suggestions(raw, OutputFormat::VIDEO_ALL.as_slice(), toolchain)
}

fn filter_suggestions(
    raw: &[(OutputFormat, &'static str, &'static str)],
    fallback_pool: &[OutputFormat],
    toolchain: &Toolchain,
) -> Vec<FormatSuggestion> {
    let mut out = Vec::with_capacity(4);
    for &(format, badge, reason) in raw {
        if !toolchain.supports(format) {
            continue;
        }
        let recommended = out.is_empty();
        out.push(FormatSuggestion { format, badge, reason, recommended });
    }

    if out.is_empty() {
        for &format in fallback_pool {
            if toolchain.supports(format) {
                out.push(FormatSuggestion {
                    format,
                    badge: if out.is_empty() { "Best pick" } else { "Option" },
                    reason: "Local ffmpeg encoder ready",
                    recommended: out.is_empty(),
                });
                if out.len() >= 4 {
                    break;
                }
            }
        }
    }

    out
}

/// Predicts exact output dimensions `(width, height)` after rotation, resize, and codec guards.
pub fn predict_output_dimensions(
    profile: InputProfile,
    settings: &ConvertSettings,
) -> Option<(u32, u32)> {
    if !settings.format.supports_visual_transforms() {
        return None;
    }

    let (mut w, mut h) = (profile.width?, profile.height?);
    if w == 0 || h == 0 {
        return None;
    }

    if matches!(settings.rotation, Rotation::Deg90 | Rotation::Deg270) {
        std::mem::swap(&mut w, &mut h);
    }

    match settings.resize_mode {
        ResizeMode::Original => {}
        ResizeMode::Fit => match (settings.target_width, settings.target_height) {
            (Some(tw), Some(th)) => {
                let scale = (tw as f64 / w as f64).min(th as f64 / h as f64);
                w = ((w as f64 * scale).round() as u32).max(1);
                h = ((h as f64 * scale).round() as u32).max(1);
            }
            (Some(tw), None) => {
                let scale = tw as f64 / w as f64;
                w = tw.max(1);
                h = (((h as f64 * scale) / 2.0).round() as u32 * 2).max(2);
            }
            (None, Some(th)) => {
                let scale = th as f64 / h as f64;
                w = (((w as f64 * scale) / 2.0).round() as u32 * 2).max(2);
                h = th.max(1);
            }
            (None, None) => {}
        },
        ResizeMode::Fill | ResizeMode::Force => {
            if let (Some(tw), Some(th)) = (settings.target_width, settings.target_height) {
                w = tw.max(1);
                h = th.max(1);
            }
        }
        ResizeMode::ScalePercent => {
            let pct = settings.scale_percent.clamp(5, 400) as u64;
            w = (((w as u64 * pct / 100) / 2) * 2).max(2) as u32;
            h = (((h as u64 * pct / 100) / 2) * 2).max(2) as u32;
        }
    }

    match settings.format {
        OutputFormat::Avif | OutputFormat::Mp4 | OutputFormat::WebM => {
            w = (w / 2 * 2).max(2);
            h = (h / 2 * 2).max(2);
        }
        OutputFormat::Ico if w > 256 || h > 256 => {
            let scale = (256.0 / w as f64).min(256.0 / h as f64);
            w = ((w as f64 * scale).round() as u32).clamp(1, 256);
            h = ((h as f64 * scale).round() as u32).clamp(1, 256);
        }
        _ => {}
    }

    Some((w, h))
}

/// Estimates converted file size, savings, and (for GIF/Frames) predicted frame count instantly.
pub fn estimate_output(profile: InputProfile, settings: &ConvertSettings) -> SizeEstimate {
    match settings.format.category() {
        OutputCategory::Image => estimate_image_output(profile, settings),
        OutputCategory::Video | OutputCategory::Audio | OutputCategory::Frames => {
            estimate_video_output(profile, settings)
        }
    }
}

fn estimate_video_output(profile: InputProfile, settings: &ConvertSettings) -> SizeEstimate {
    let out_dims = predict_output_dimensions(profile, settings);
    let calibrated = profile.duration_ms.is_some();
    let duration_secs = profile
        .duration_ms
        .map(|ms| (ms as f64 / 1_000.0).max(0.2))
        .unwrap_or(10.0);
    let (ow, oh) = out_dims.unwrap_or((profile.width.unwrap_or(1920), profile.height.unwrap_or(1080)));
    let out_pixels = (f64::from(ow) * f64::from(oh)).max(1.0);
    let src_fps = profile
        .fps_x100
        .map(|v| f64::from(v) / 100.0)
        .unwrap_or(30.0)
        .clamp(5.0, 120.0);
    let q_norm = ((f64::from(settings.quality.clamp(1, 100)) - 1.0) / 99.0).clamp(0.0, 1.0);

    let (estimated_bytes, spread, estimated_frames) = match settings.format {
        OutputFormat::Mp4 | OutputFormat::WebM => {
            // Empirical bits-per-pixel-per-frame for modern H.264 / VP9 encodes.
            let base_bppf = match settings.format {
                OutputFormat::Mp4 => 0.028 + 0.145 * q_norm.powf(2.0),
                OutputFormat::WebM => 0.019 + 0.105 * q_norm.powf(2.0),
                _ => 0.08,
            };
            let video_bps = out_pixels * src_fps.min(60.0) * base_bppf;
            let audio_bps = if !profile.has_audio || settings.video_audio == VideoAudioMode::Mute {
                0.0
            } else if settings.video_audio == VideoAudioMode::Mono {
                112_000.0
            } else if settings.format == OutputFormat::WebM {
                128_000.0
            } else {
                160_000.0
            };
            let raw = 8_192.0 + ((video_bps + audio_bps) / 8.0) * duration_secs;
            (raw.round().max(4_096.0) as u64, 0.25, None)
        }
        OutputFormat::VideoGif => {
            let gif_fps = f64::from(settings.gif_fps.clamp(1, 30));
            let frames = ((duration_secs * gif_fps).round() as u32).clamp(1, 18_000);
            // Palette-optimized GIF with temporal diff compression averages ~0.42 bpp per frame.
            let raw = 2_048.0 + (f64::from(frames) * out_pixels * 0.42) / 8.0;
            (raw.round().max(2_048.0) as u64, 0.30, Some(frames))
        }
        OutputFormat::Mp3 | OutputFormat::M4a | OutputFormat::Wav | OutputFormat::Flac => {
            let ch = f64::from(settings.audio_channels.count());
            let kbps = f64::from(settings.audio_bitrate_kbps.clamp(64, 320));
            let bytes_per_sec = match settings.format {
                OutputFormat::Mp3 | OutputFormat::M4a => {
                    let mono_factor = if settings.audio_channels == AudioChannels::Mono {
                        0.68
                    } else {
                        1.0
                    };
                    (kbps * 1_000.0 / 8.0) * mono_factor
                }
                // 44.1 kHz * 16-bit PCM = 88,200 B/s per channel.
                OutputFormat::Wav => 88_200.0 * ch,
                // FLAC typically compresses PCM to ~58%.
                OutputFormat::Flac => 88_200.0 * ch * 0.58,
                _ => 24_000.0,
            };
            let raw = 1_024.0 + bytes_per_sec * duration_secs;
            let spread = if settings.format == OutputFormat::Wav {
                0.04
            } else {
                0.12
            };
            (raw.round().max(1_024.0) as u64, spread, None)
        }
        OutputFormat::Frames => {
            let fps = f64::from(settings.frame_fps_x100.clamp(MIN_FPS_X100, MAX_FPS_X100)) / 100.0;
            let frames = ((duration_secs * fps).round() as u32).clamp(1, MAX_EXTRACTED_FRAMES);
            let bpp = match settings.frame_format {
                FrameImageFormat::Png => 4.2,
                FrameImageFormat::Jpg => 1.25,
            };
            let archive_mult = match (settings.frame_format, settings.archive_format) {
                (FrameImageFormat::Png, ArchiveFormat::Zip) => 0.96,
                (FrameImageFormat::Png, ArchiveFormat::TarGz) => 0.93,
                (FrameImageFormat::Jpg, ArchiveFormat::Zip) => 0.99,
                (FrameImageFormat::Jpg, ArchiveFormat::TarGz) => 0.98,
            };
            let raw = 1_024.0 + (f64::from(frames) * out_pixels * bpp / 8.0) * archive_mult;
            (raw.round().max(2_048.0) as u64, 0.24, Some(frames))
        }
        _ => (profile.source_bytes.max(1_024), 0.25, None),
    };

    finalize_estimate(
        profile.source_bytes,
        estimated_bytes,
        spread,
        out_dims,
        estimated_frames,
        calibrated,
    )
}

fn estimate_image_output(profile: InputProfile, settings: &ConvertSettings) -> SizeEstimate {
    let out_dims = predict_output_dimensions(profile, settings);
    let q_norm = ((f64::from(settings.quality.clamp(1, 100)) - 1.0) / 99.0).clamp(0.0, 1.0);
    let tgt_bpp = target_codec_bpp(settings.format, q_norm, settings.lossless, profile.has_alpha);

    let (estimated_bytes, spread, calibrated) =
        if let (Some(sw), Some(sh), Some((ow, oh))) = (profile.width, profile.height, out_dims) {
            let in_pixels = (f64::from(sw) * f64::from(sh)).max(1.0);
            let out_pixels = (f64::from(ow) * f64::from(oh)).max(1.0);
            let pixel_ratio = out_pixels / in_pixels;

            let est = if settings.format == OutputFormat::Bmp {
                let row_stride = (u64::from(ow) * 3).div_ceil(4) * 4;
                54.0 + (row_stride * u64::from(oh)) as f64
            } else {
                let source_bpp = (profile.source_bytes as f64 * 8.0) / in_pixels;
                let complexity = source_complexity(profile.kind, source_bpp, profile.has_alpha);
                let mut raw_bytes =
                    header_overhead(settings.format) + (out_pixels * tgt_bpp * complexity) / 8.0;

                if is_same_format(profile.kind, settings.format) && !settings.lossless {
                    let same_scale = match settings.format {
                        OutputFormat::Png => (1.03 - 0.18 * q_norm) * pixel_ratio,
                        OutputFormat::Jpg | OutputFormat::WebP | OutputFormat::Avif => {
                            (0.28 + 0.80 * q_norm.powf(1.5)) * pixel_ratio
                        }
                        _ => pixel_ratio,
                    };
                    let anchored = profile.source_bytes as f64 * same_scale;
                    raw_bytes = raw_bytes * 0.4 + anchored * 0.6;
                }
                raw_bytes
            };

            let spread = if settings.format == OutputFormat::Bmp {
                0.04
            } else {
                0.20
            };
            (est.round().max(128.0) as u64, spread, true)
        } else {
            let ref_src = reference_source_bpp(profile.kind, profile.has_alpha).max(0.5);
            let scale = match settings.resize_mode {
                ResizeMode::ScalePercent => {
                    let f = f64::from(settings.scale_percent.clamp(5, 400)) / 100.0;
                    f * f
                }
                _ => 1.0,
            };
            let est = ((profile.source_bytes as f64) * (tgt_bpp / ref_src) * scale)
                .round()
                .max(128.0) as u64;
            (est, 0.28, false)
        };

    finalize_estimate(
        profile.source_bytes,
        estimated_bytes,
        spread,
        out_dims,
        None,
        calibrated,
    )
}

fn finalize_estimate(
    source_bytes: u64,
    estimated_bytes: u64,
    spread: f64,
    out_dims: Option<(u32, u32)>,
    estimated_frames: Option<u32>,
    calibrated: bool,
) -> SizeEstimate {
    let low_bytes = ((estimated_bytes as f64) * (1.0 - spread)).round().max(64.0) as u64;
    let high_bytes = ((estimated_bytes as f64) * (1.0 + spread)).round().max(128.0) as u64;
    let savings_bytes = source_bytes as i64 - estimated_bytes as i64;
    let delta_percent = if source_bytes == 0 {
        0
    } else {
        (((estimated_bytes as f64 - source_bytes as f64) / source_bytes as f64) * 100.0).round()
            as i32
    };

    SizeEstimate {
        estimated_bytes,
        low_bytes,
        high_bytes,
        delta_percent,
        savings_bytes,
        out_width: out_dims.map(|d| d.0),
        out_height: out_dims.map(|d| d.1),
        estimated_frames,
        calibrated,
    }
}

pub fn estimate_for_format(
    profile: InputProfile,
    base: &ConvertSettings,
    format: OutputFormat,
) -> SizeEstimate {
    let mut trial = base.clone();
    trial.format = format;
    if !format.supports_lossless() {
        trial.lossless = false;
    }
    estimate_output(profile, &trial)
}

fn is_same_format(kind: SourceKind, format: OutputFormat) -> bool {
    matches!(
        (kind, format),
        (SourceKind::Png, OutputFormat::Png)
            | (SourceKind::Jpg, OutputFormat::Jpg)
            | (SourceKind::WebP, OutputFormat::WebP)
            | (SourceKind::Avif, OutputFormat::Avif)
            | (SourceKind::Gif, OutputFormat::Gif)
            | (SourceKind::Tiff, OutputFormat::Tiff)
            | (SourceKind::Bmp, OutputFormat::Bmp)
            | (SourceKind::Ico, OutputFormat::Ico)
            | (SourceKind::Qoi, OutputFormat::Qoi)
    )
}

fn reference_source_bpp(kind: SourceKind, has_alpha: bool) -> f64 {
    match kind {
        SourceKind::Png => if has_alpha { 8.5 } else { 6.8 },
        SourceKind::Jpg => 1.75,
        SourceKind::WebP => if has_alpha { 1.45 } else { 1.20 },
        SourceKind::Avif => 0.85,
        SourceKind::Heic => 1.40,
        SourceKind::Gif => 2.2,
        SourceKind::Tiff => 13.0,
        SourceKind::Bmp => 24.0,
        SourceKind::Ico => 4.2,
        SourceKind::Qoi => 10.0,
        _ => 4.0,
    }
}

fn source_complexity(kind: SourceKind, source_bpp: f64, has_alpha: bool) -> f64 {
    if kind == SourceKind::Bmp || (kind == SourceKind::Tiff && source_bpp >= 18.0) {
        return 1.0;
    }
    let ref_bpp = reference_source_bpp(kind, has_alpha);
    (source_bpp / ref_bpp).clamp(0.32, 2.20)
}

fn target_codec_bpp(format: OutputFormat, q_norm: f64, lossless: bool, has_alpha: bool) -> f64 {
    let alpha_mult = if has_alpha { 1.18 } else { 1.0 };
    match format {
        OutputFormat::Avif => {
            if lossless {
                4.4 * alpha_mult
            } else {
                0.14 + 1.05 * q_norm.powf(2.1)
            }
        }
        OutputFormat::WebP => {
            if lossless {
                5.2 * alpha_mult
            } else {
                (0.22 + 1.65 * q_norm.powf(1.9)) * alpha_mult
            }
        }
        OutputFormat::Jpg => 0.30 + 2.45 * q_norm.powf(2.0),
        OutputFormat::Png => (7.8 - 1.5 * q_norm) * if has_alpha { 1.15 } else { 1.0 },
        OutputFormat::Gif => 2.1,
        OutputFormat::Tiff => 12.5 * if has_alpha { 1.25 } else { 1.0 },
        OutputFormat::Bmp => 24.0,
        OutputFormat::Ico => 4.5,
        OutputFormat::Qoi => 10.2 * if has_alpha { 1.20 } else { 1.0 },
        _ => 2.0,
    }
}

fn header_overhead(format: OutputFormat) -> f64 {
    match format {
        OutputFormat::Avif => 650.0,
        OutputFormat::WebP => 220.0,
        OutputFormat::Jpg => 620.0,
        OutputFormat::Png => 320.0,
        OutputFormat::Gif => 820.0,
        OutputFormat::Tiff => 512.0,
        OutputFormat::Bmp => 54.0,
        OutputFormat::Ico => 256.0,
        OutputFormat::Qoi => 22.0,
        _ => 1_024.0,
    }
}

pub fn format_estimate_delta(delta_percent: i32) -> String {
    if delta_percent <= -1 {
        format!("−{}%", delta_percent.abs())
    } else if delta_percent >= 1 {
        format!("+{delta_percent}%")
    } else {
        "~0%".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_probe(w: u32, h: u32, codec: &str, pix_fmt: &str, bytes: u64) -> MediaProbe {
        MediaProbe {
            width: w,
            height: h,
            codec: Box::from(codec),
            pix_fmt: Box::from(pix_fmt),
            file_bytes: bytes,
            duration_ms: None,
            fps_x100: None,
            has_audio: false,
            audio_channels: None,
            audio_codec: None,
        }
    }

    fn video_probe(has_audio: bool) -> MediaProbe {
        MediaProbe {
            width: 1920,
            height: 1080,
            codec: Box::from("hevc"),
            pix_fmt: Box::from("yuv420p"),
            file_bytes: 24_000_000,
            duration_ms: Some(12_000),
            fps_x100: Some(3000),
            has_audio,
            audio_channels: has_audio.then_some(2),
            audio_codec: has_audio.then(|| Box::from("aac")),
        }
    }

    #[test]
    fn png_screenshot_recommends_webp_and_estimates_large_savings() {
        let tc = Toolchain::synthetic();
        let probe = test_probe(2560, 1440, "png", "rgba", 2_600_000);
        let profile = InputProfile::from_item(Path::new("shot.png"), 2_600_000, Some(&probe));
        let sugs = smart_suggestions(profile, &tc);
        assert_eq!(sugs[0].format, OutputFormat::WebP);
        assert!(sugs[0].recommended);

        let est = estimate_output(profile, &ConvertSettings::default());
        assert!(est.calibrated);
        assert!(est.estimated_bytes < 900_000);
        assert!(est.delta_percent < -50);
    }

    #[test]
    fn heic_recommends_jpg_first() {
        let tc = Toolchain::synthetic();
        let probe = test_probe(4032, 3024, "hevc", "yuv420p", 2_400_000);
        let profile = InputProfile::from_item(Path::new("IMG_1234.HEIC"), 2_400_000, Some(&probe));
        let sugs = smart_suggestions(profile, &tc);
        assert_eq!(sugs[0].format, OutputFormat::Jpg);
    }

    #[test]
    fn hevc_mov_video_classifies_as_video_and_adapts_audio_suggestions() {
        let tc = Toolchain::synthetic();
        let with_audio = video_probe(true);
        let p_audio = InputProfile::from_item(Path::new("IMG_4821.MOV"), 24_000_000, Some(&with_audio));
        assert_eq!(p_audio.media_kind, MediaKind::Video);
        assert_eq!(p_audio.kind, SourceKind::Mov);
        let sugs = smart_suggestions(p_audio, &tc);
        assert_eq!(
            sugs.iter().map(|s| s.format).collect::<Vec<_>>(),
            vec![
                OutputFormat::Mp4,
                OutputFormat::VideoGif,
                OutputFormat::Mp3,
                OutputFormat::Frames,
            ]
        );

        let silent = video_probe(false);
        let p_silent = InputProfile::from_item(Path::new("screen.mov"), 18_000_000, Some(&silent));
        let sugs_silent = smart_suggestions(p_silent, &tc);
        assert!(!sugs_silent.iter().any(|s| s.format == OutputFormat::Mp3));
        assert!(sugs_silent.iter().any(|s| s.format == OutputFormat::WebM));
    }

    #[test]
    fn video_audio_and_frames_estimates_are_monotonic_and_bounded() {
        let probe = video_probe(true);
        let profile = InputProfile::from_item(Path::new("clip.mov"), 24_000_000, Some(&probe));

        let mp4_low = estimate_output(
            profile,
            &ConvertSettings { format: OutputFormat::Mp4, quality: 58, ..Default::default() },
        );
        let mp4_high = estimate_output(
            profile,
            &ConvertSettings { format: OutputFormat::Mp4, quality: 94, ..Default::default() },
        );
        assert!(mp4_low.estimated_bytes < mp4_high.estimated_bytes);

        let wav_mono = estimate_output(
            profile,
            &ConvertSettings {
                format: OutputFormat::Wav,
                audio_channels: AudioChannels::Mono,
                ..Default::default()
            },
        );
        let wav_stereo = estimate_output(
            profile,
            &ConvertSettings {
                format: OutputFormat::Wav,
                audio_channels: AudioChannels::Stereo,
                ..Default::default()
            },
        );
        assert!(wav_mono.estimated_bytes < wav_stereo.estimated_bytes);

        let frames_1 = estimate_output(
            profile,
            &ConvertSettings {
                format: OutputFormat::Frames,
                frame_fps_x100: 100,
                ..Default::default()
            },
        );
        let frames_5 = estimate_output(
            profile,
            &ConvertSettings {
                format: OutputFormat::Frames,
                frame_fps_x100: 500,
                ..Default::default()
            },
        );
        assert_eq!(frames_1.estimated_frames, Some(12));
        assert_eq!(frames_5.estimated_frames, Some(60));
        assert!(frames_1.estimated_bytes < frames_5.estimated_bytes);
    }

    #[test]
    fn webp_picks_png_when_transparent_and_jpg_when_opaque() {
        let tc = Toolchain::synthetic();
        let alpha_probe = test_probe(1024, 1024, "webp", "yuva420p", 180_000);
        let p_alpha = InputProfile::from_item(Path::new("logo.webp"), 180_000, Some(&alpha_probe));
        assert_eq!(smart_suggestions(p_alpha, &tc)[0].format, OutputFormat::Png);

        let opaque_probe = test_probe(1920, 1080, "webp", "yuv420p", 240_000);
        let p_opaque = InputProfile::from_item(Path::new("hero.webp"), 240_000, Some(&opaque_probe));
        assert_eq!(smart_suggestions(p_opaque, &tc)[0].format, OutputFormat::Jpg);
    }

    #[test]
    fn jpg_to_png_honestly_predicts_file_growth() {
        let probe = test_probe(2000, 1500, "mjpeg", "yuvj420p", 450_000);
        let profile = InputProfile::from_item(Path::new("photo.jpg"), 450_000, Some(&probe));
        let est = estimate_output(
            profile,
            &ConvertSettings { format: OutputFormat::Png, ..Default::default() },
        );
        assert!(!est.is_smaller());
        assert!(est.delta_percent > 50);
    }

    #[test]
    fn quality_and_scale_estimates_are_monotonic() {
        let probe = test_probe(2000, 1500, "png", "rgb24", 2_200_000);
        let profile = InputProfile::from_item(Path::new("scene.png"), 2_200_000, Some(&probe));

        let low = estimate_output(profile, &ConvertSettings { quality: 45, ..Default::default() });
        let mid = estimate_output(profile, &ConvertSettings { quality: 82, ..Default::default() });
        let high = estimate_output(profile, &ConvertSettings { quality: 96, ..Default::default() });
        assert!(low.estimated_bytes < mid.estimated_bytes);
        assert!(mid.estimated_bytes < high.estimated_bytes);

        let half = estimate_output(
            profile,
            &ConvertSettings {
                resize_mode: ResizeMode::ScalePercent,
                scale_percent: 50,
                ..Default::default()
            },
        );
        assert!(half.estimated_bytes < mid.estimated_bytes / 2);
    }
}
