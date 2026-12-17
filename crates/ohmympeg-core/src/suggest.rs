//! Input-aware smart format suggestions and instant pre-conversion size estimation.
//!
//! Runs purely in memory in microseconds so every format pill shows realistic size and savings
//! estimates before `ffmpeg` or `cwebp` does any work.

use std::path::Path;

use crate::toolchain::Toolchain;
use crate::types::{ConvertSettings, MediaProbe, OutputFormat, ResizeMode, Rotation};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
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
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputProfile {
    pub kind: SourceKind,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub source_bytes: u64,
    pub has_alpha: bool,
    pub is_icon_sized: bool,
}

impl InputProfile {
    pub fn from_item(path: &Path, source_bytes: u64, probe: Option<&MediaProbe>) -> Self {
        let kind = detect_source_kind(path, probe);
        let width = probe.map(|p| p.width);
        let height = probe.map(|p| p.height);
        let has_alpha = probe.map_or_else(
            || matches!(kind, SourceKind::Ico),
            |p| pix_fmt_has_alpha(&p.pix_fmt),
        );
        let is_icon_sized = match (width, height) {
            (Some(w), Some(h)) if w > 0 && h > 0 && w <= 512 && h <= 512 => {
                let ratio = w.max(h) as f32 / w.min(h) as f32;
                ratio <= 1.25
            }
            _ => false,
        };
        Self {
            kind,
            width,
            height,
            source_bytes,
            has_alpha,
            is_icon_sized,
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
    /// True when source dimensions from `ffprobe` were available to calibrate entropy.
    pub calibrated: bool,
}

impl SizeEstimate {
    pub const fn is_smaller(&self) -> bool {
        self.savings_bytes >= 0
    }
}

pub fn detect_source_kind(path: &Path, probe: Option<&MediaProbe>) -> SourceKind {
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

/// Returns up to 4 contextual output format suggestions ranked for the given input image.
pub fn smart_suggestions(profile: InputProfile, toolchain: &Toolchain) -> Vec<FormatSuggestion> {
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
        SourceKind::Qoi | SourceKind::Other => &[
            (OutputFormat::WebP, "Best pick", "Compact & widely supported"),
            (OutputFormat::Jpg, "Universal", "Standard photo · works everywhere"),
            (OutputFormat::Png, "Lossless", "Exact copy · works everywhere"),
            (OutputFormat::Avif, "Smallest", "Maximum compression"),
        ],
    };

    let mut out = Vec::with_capacity(4);
    for &(format, badge, reason) in raw {
        if !toolchain.supports(format) {
            continue;
        }
        let recommended = out.is_empty();
        out.push(FormatSuggestion { format, badge, reason, recommended });
    }

    if out.is_empty() {
        for format in OutputFormat::ALL {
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
        OutputFormat::Avif => {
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

/// Estimates converted file size and savings instantly using empirical source entropy + codec BPP.
pub fn estimate_output(profile: InputProfile, settings: &ConvertSettings) -> SizeEstimate {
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

    let low_bytes = ((estimated_bytes as f64) * (1.0 - spread)).round().max(64.0) as u64;
    let high_bytes = ((estimated_bytes as f64) * (1.0 + spread)).round().max(128.0) as u64;
    let savings_bytes = profile.source_bytes as i64 - estimated_bytes as i64;
    let delta_percent = if profile.source_bytes == 0 {
        0
    } else {
        (((estimated_bytes as f64 - profile.source_bytes as f64) / profile.source_bytes as f64)
            * 100.0)
            .round() as i32
    };

    SizeEstimate {
        estimated_bytes,
        low_bytes,
        high_bytes,
        delta_percent,
        savings_bytes,
        out_width: out_dims.map(|d| d.0),
        out_height: out_dims.map(|d| d.1),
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
        SourceKind::Other => 4.0,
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
        OutputFormat::Tiff => 14.0 * alpha_mult,
        OutputFormat::Bmp => 24.0,
        OutputFormat::Ico => 4.6,
        OutputFormat::Qoi => 9.8 * alpha_mult,
    }
}

fn header_overhead(format: OutputFormat) -> f64 {
    match format {
        OutputFormat::Avif => 450.0,
        OutputFormat::WebP => 160.0,
        OutputFormat::Jpg => 620.0,
        OutputFormat::Png => 180.0,
        OutputFormat::Gif => 820.0,
        OutputFormat::Tiff => 512.0,
        OutputFormat::Bmp => 54.0,
        OutputFormat::Ico => 256.0,
        OutputFormat::Qoi => 22.0,
    }
}

pub fn format_estimate_delta(delta_percent: i32) -> String {
    if delta_percent < 0 {
        format!("{delta_percent}%")
    } else if delta_percent > 0 {
        format!("+{delta_percent}%")
    } else {
        "~0%".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sample_probe(w: u32, h: u32, codec: &str, pix_fmt: &str, bytes: u64) -> MediaProbe {
        MediaProbe {
            width: w,
            height: h,
            codec: Box::from(codec),
            pix_fmt: Box::from(pix_fmt),
            file_bytes: bytes,
        }
    }

    #[test]
    fn heic_recommends_jpg_first() {
        let tc = Toolchain::synthetic();
        let probe = sample_probe(4032, 3024, "hevc", "yuv420p", 2_400_000);
        let profile =
            InputProfile::from_item(&PathBuf::from("IMG_1234.HEIC"), 2_400_000, Some(&probe));
        let picks = smart_suggestions(profile, &tc);
        assert_eq!(picks[0].format, OutputFormat::Jpg);
        assert!(picks[0].recommended);
        assert_eq!(picks[1].format, OutputFormat::WebP);
    }

    #[test]
    fn webp_picks_png_when_transparent_and_jpg_when_opaque() {
        let tc = Toolchain::synthetic();

        let alpha_probe = sample_probe(800, 600, "webp", "yuva420p", 90_000);
        let alpha_profile =
            InputProfile::from_item(&PathBuf::from("sticker.webp"), 90_000, Some(&alpha_probe));
        assert_eq!(smart_suggestions(alpha_profile, &tc)[0].format, OutputFormat::Png);

        let opaque_probe = sample_probe(1600, 1200, "webp", "yuv420p", 180_000);
        let opaque_profile =
            InputProfile::from_item(&PathBuf::from("photo.webp"), 180_000, Some(&opaque_probe));
        assert_eq!(smart_suggestions(opaque_profile, &tc)[0].format, OutputFormat::Jpg);
    }

    #[test]
    fn png_screenshot_recommends_webp_and_estimates_large_savings() {
        let tc = Toolchain::synthetic();
        let probe = sample_probe(2400, 1575, "png", "rgba", 1_842_000);
        let profile =
            InputProfile::from_item(&PathBuf::from("hero.png"), 1_842_000, Some(&probe));
        let picks = smart_suggestions(profile, &tc);
        assert_eq!(picks[0].format, OutputFormat::WebP);

        let webp_est = estimate_output(
            profile,
            &ConvertSettings { format: OutputFormat::WebP, quality: 82, ..Default::default() },
        );
        let avif_est = estimate_output(
            profile,
            &ConvertSettings { format: OutputFormat::Avif, quality: 82, ..Default::default() },
        );
        assert!(webp_est.calibrated);
        assert!(webp_est.is_smaller());
        assert!(webp_est.delta_percent <= -50);
        assert!(avif_est.estimated_bytes < webp_est.estimated_bytes);
    }

    #[test]
    fn jpg_to_png_honestly_predicts_file_growth() {
        let probe = sample_probe(1920, 1080, "mjpeg", "yuvj420p", 320_000);
        let profile =
            InputProfile::from_item(&PathBuf::from("vacation.jpg"), 320_000, Some(&probe));
        let png_est = estimate_output(
            profile,
            &ConvertSettings { format: OutputFormat::Png, quality: 82, ..Default::default() },
        );
        assert!(!png_est.is_smaller());
        assert!(png_est.delta_percent > 50);
    }

    #[test]
    fn quality_and_scale_estimates_are_monotonic() {
        let probe = sample_probe(2000, 1200, "png", "rgb24", 1_500_000);
        let profile = InputProfile::from_item(&PathBuf::from("a.png"), 1_500_000, Some(&probe));

        let small = estimate_output(
            profile,
            &ConvertSettings { format: OutputFormat::WebP, quality: 55, ..Default::default() },
        );
        let balanced = estimate_output(
            profile,
            &ConvertSettings { format: OutputFormat::WebP, quality: 82, ..Default::default() },
        );
        let best = estimate_output(
            profile,
            &ConvertSettings { format: OutputFormat::WebP, quality: 94, ..Default::default() },
        );
        assert!(small.estimated_bytes < balanced.estimated_bytes);
        assert!(balanced.estimated_bytes < best.estimated_bytes);

        let half = estimate_output(
            profile,
            &ConvertSettings {
                format: OutputFormat::WebP,
                quality: 82,
                resize_mode: ResizeMode::ScalePercent,
                scale_percent: 50,
                ..Default::default()
            },
        );
        assert_eq!((half.out_width, half.out_height), (Some(1000), Some(600)));
        assert!(half.estimated_bytes < balanced.estimated_bytes / 2);
    }
}
