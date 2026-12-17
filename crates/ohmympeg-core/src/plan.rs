//! Pure ffmpeg/cwebp filter-graph assembly, conversion command planning, and CLI formatting.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::toolchain::{AvifEncoder, Toolchain, WebpBackend};
use crate::types::{ConvertSettings, OutputFormat, ResizeMode, Rotation};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandStep {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConversionPlan {
    pub steps: Vec<CommandStep>,
    pub temp_files: Vec<PathBuf>,
    pub staging_output: PathBuf,
    pub final_output: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanError {
    MissingFfmpeg,
    UnsupportedFormat(OutputFormat),
    MissingResizeDimension(&'static str),
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingFfmpeg => write!(f, "ffmpeg binary not found on PATH or /opt/homebrew/bin"),
            Self::UnsupportedFormat(fmt) => {
                write!(f, "{} encoding is not available in the installed toolchain", fmt.label())
            }
            Self::MissingResizeDimension(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for PlanError {}

pub fn jpg_quality_to_qscale(quality: u8) -> u8 {
    let q = quality.clamp(1, 100) as f32;
    let raw = 31.0 - ((q - 1.0) / 99.0) * 29.0;
    raw.round().clamp(2.0, 31.0) as u8
}

pub fn avif_quality_to_crf(quality: u8) -> u8 {
    let q = quality.clamp(1, 100) as f32;
    let raw = 60.0 - ((q - 1.0) / 99.0) * 46.0;
    raw.round().clamp(14.0, 60.0) as u8
}

pub fn png_quality_to_compression(quality: u8) -> u8 {
    let q = quality.clamp(1, 100) as f32;
    ((q - 1.0) / 99.0 * 9.0).round().clamp(0.0, 9.0) as u8
}

/// Builds the ordered `-vf` filter chain for transforms, resize, and codec constraints.
pub fn build_video_filters(settings: &ConvertSettings) -> Result<Vec<String>, PlanError> {
    let mut filters = Vec::new();

    match settings.rotation {
        Rotation::Deg0 => {}
        Rotation::Deg90 => filters.push("transpose=1".to_owned()),
        Rotation::Deg180 => {
            filters.push("hflip".to_owned());
            filters.push("vflip".to_owned());
        }
        Rotation::Deg270 => filters.push("transpose=2".to_owned()),
    }
    if settings.flip_h {
        filters.push("hflip".to_owned());
    }
    if settings.flip_v {
        filters.push("vflip".to_owned());
    }

    match settings.resize_mode {
        ResizeMode::Original => {}
        ResizeMode::Fit => {
            if settings.target_width.is_none() && settings.target_height.is_none() {
                return Err(PlanError::MissingResizeDimension(
                    "Fit mode requires a width or height",
                ));
            }
            let w = settings
                .target_width
                .map_or_else(|| "-2".to_owned(), |v| v.to_string());
            let h = settings
                .target_height
                .map_or_else(|| "-2".to_owned(), |v| v.to_string());
            filters.push(format!(
                "scale={w}:{h}:force_original_aspect_ratio=decrease:flags=lanczos"
            ));
        }
        ResizeMode::Fill => {
            let (Some(w), Some(h)) = (settings.target_width, settings.target_height) else {
                return Err(PlanError::MissingResizeDimension(
                    "Fill mode requires both width and height",
                ));
            };
            filters.push(format!(
                "scale={w}:{h}:force_original_aspect_ratio=increase:flags=lanczos"
            ));
            filters.push(format!("crop={w}:{h}"));
        }
        ResizeMode::Force => {
            let (Some(w), Some(h)) = (settings.target_width, settings.target_height) else {
                return Err(PlanError::MissingResizeDimension(
                    "Force mode requires both width and height",
                ));
            };
            filters.push(format!("scale={w}:{h}:flags=lanczos"));
        }
        ResizeMode::ScalePercent => {
            let pct = settings.scale_percent.clamp(5, 400);
            filters.push(format!(
                "scale=max(2\\,trunc(iw*{pct}/100/2)*2):max(2\\,trunc(ih*{pct}/100/2)*2):flags=lanczos"
            ));
        }
    }

    match settings.format {
        OutputFormat::Avif => {
            filters.push("scale=max(2\\,trunc(iw/2)*2):max(2\\,trunc(ih/2)*2)".to_owned());
        }
        OutputFormat::Ico => {
            filters.push(
                "scale=256:256:force_original_aspect_ratio=decrease:flags=lanczos".to_owned(),
            );
        }
        _ => {}
    }

    Ok(filters)
}

pub fn build_plan(
    toolchain: &Toolchain,
    input: &Path,
    final_output: &Path,
    settings: &ConvertSettings,
) -> Result<ConversionPlan, PlanError> {
    let Some(ffmpeg) = toolchain.ffmpeg.clone() else {
        return Err(PlanError::MissingFfmpeg);
    };
    if !toolchain.supports(settings.format) {
        return Err(PlanError::UnsupportedFormat(settings.format));
    }

    let filters = build_video_filters(settings)?;
    let ext = settings.format.extension();
    let staging_output = make_staging_path(final_output, ext);

    if settings.format == OutputFormat::WebP
        && let WebpBackend::Cwebp(cwebp_bin) = &toolchain.webp
    {
        return Ok(build_cwebp_plan(
            ffmpeg,
            cwebp_bin.clone(),
            input,
            &staging_output,
            final_output,
            &filters,
            settings,
        ));
    }

    let mut args = vec![
        "-hide_banner".to_owned(),
        "-loglevel".to_owned(),
        "error".to_owned(),
        "-y".to_owned(),
        "-i".to_owned(),
        input.to_string_lossy().into_owned(),
    ];

    if settings.strip_metadata {
        args.push("-map_metadata".to_owned());
        args.push("-1".to_owned());
    }

    let mut env = Vec::new();

    match settings.format {
        OutputFormat::Gif => {
            let prefix = if filters.is_empty() {
                String::new()
            } else {
                format!("{},", filters.join(","))
            };
            args.push("-filter_complex".to_owned());
            args.push(format!(
                "[0:v]{prefix}split[s0][s1];[s0]palettegen=reserve_transparent=1[p];[s1][p]paletteuse=dither=bayer"
            ));
            args.extend(["-frames:v".into(), "1".into(), "-update".into(), "1".into()]);
        }
        OutputFormat::Avif => {
            if !filters.is_empty() {
                args.push("-vf".to_owned());
                args.push(filters.join(","));
            }
            args.extend(["-frames:v".into(), "1".into()]);
            match toolchain.avif {
                AvifEncoder::LibSvtAv1 => {
                    let crf = if settings.lossless {
                        10
                    } else {
                        avif_quality_to_crf(settings.quality)
                    };
                    args.extend([
                        "-c:v".into(),
                        "libsvtav1".into(),
                        "-crf".into(),
                        crf.to_string(),
                        "-preset".into(),
                        "6".into(),
                        "-pix_fmt".into(),
                        "yuv420p".into(),
                        "-f".into(),
                        "avif".into(),
                    ]);
                    env.push(("SVT_LOG".into(), "1".into()));
                }
                AvifEncoder::LibAomAv1 => {
                    let crf = if settings.lossless {
                        0
                    } else {
                        avif_quality_to_crf(settings.quality)
                    };
                    args.extend([
                        "-c:v".into(),
                        "libaom-av1".into(),
                        "-crf".into(),
                        crf.to_string(),
                        "-still-picture".into(),
                        "1".into(),
                        "-pix_fmt".into(),
                        "yuv420p".into(),
                        "-f".into(),
                        "avif".into(),
                    ]);
                }
                AvifEncoder::Unavailable => {
                    return Err(PlanError::UnsupportedFormat(OutputFormat::Avif));
                }
            }
        }
        OutputFormat::WebP => {
            if !filters.is_empty() {
                args.push("-vf".to_owned());
                args.push(filters.join(","));
            }
            args.extend(["-frames:v".into(), "1".into(), "-c:v".into(), "libwebp".into()]);
            if settings.lossless {
                args.extend(["-lossless".into(), "1".into()]);
            } else {
                args.extend(["-q:v".into(), settings.quality.clamp(1, 100).to_string()]);
            }
            args.extend(["-f".into(), "webp".into()]);
        }
        OutputFormat::Jpg => {
            if !filters.is_empty() {
                args.push("-vf".to_owned());
                args.push(filters.join(","));
            }
            args.extend([
                "-frames:v".into(),
                "1".into(),
                "-update".into(),
                "1".into(),
                "-q:v".into(),
                jpg_quality_to_qscale(settings.quality).to_string(),
            ]);
        }
        OutputFormat::Png => {
            if !filters.is_empty() {
                args.push("-vf".to_owned());
                args.push(filters.join(","));
            }
            args.extend([
                "-frames:v".into(),
                "1".into(),
                "-update".into(),
                "1".into(),
                "-compression_level".into(),
                png_quality_to_compression(settings.quality).to_string(),
            ]);
        }
        OutputFormat::Tiff | OutputFormat::Bmp | OutputFormat::Ico | OutputFormat::Qoi => {
            if !filters.is_empty() {
                args.push("-vf".to_owned());
                args.push(filters.join(","));
            }
            args.extend(["-frames:v".into(), "1".into(), "-update".into(), "1".into()]);
        }
    }

    args.push(staging_output.to_string_lossy().into_owned());

    Ok(ConversionPlan {
        steps: vec![CommandStep { program: ffmpeg, args, env }],
        temp_files: Vec::new(),
        staging_output,
        final_output: final_output.to_path_buf(),
    })
}

fn build_cwebp_plan(
    ffmpeg: PathBuf,
    cwebp: PathBuf,
    input: &Path,
    staging_output: &Path,
    final_output: &Path,
    filters: &[String],
    settings: &ConvertSettings,
) -> ConversionPlan {
    let direct_ok = filters.is_empty()
        && input.extension().and_then(|s| s.to_str()).is_some_and(|ext| {
            ["png", "jpg", "jpeg", "tif", "tiff", "webp"]
                .iter()
                .any(|e| ext.eq_ignore_ascii_case(e))
        });

    let mut steps = Vec::new();
    let mut temp_files = Vec::new();

    let cwebp_input = if direct_ok {
        input.to_path_buf()
    } else {
        let mid_png = make_staging_path(final_output, "mid.png");
        let mut ff_args = vec![
            "-hide_banner".to_owned(),
            "-loglevel".to_owned(),
            "error".to_owned(),
            "-y".to_owned(),
            "-i".to_owned(),
            input.to_string_lossy().into_owned(),
        ];
        if !filters.is_empty() {
            ff_args.push("-vf".to_owned());
            ff_args.push(filters.join(","));
        }
        ff_args.extend([
            "-frames:v".into(),
            "1".into(),
            "-update".into(),
            "1".into(),
            "-compression_level".into(),
            "1".into(),
            mid_png.to_string_lossy().into_owned(),
        ]);
        steps.push(CommandStep { program: ffmpeg, args: ff_args, env: Vec::new() });
        temp_files.push(mid_png.clone());
        mid_png
    };

    let mut cw_args = vec!["-quiet".to_owned()];
    if settings.lossless {
        cw_args.push("-lossless".to_owned());
    } else {
        cw_args.push("-q".to_owned());
        cw_args.push(settings.quality.clamp(1, 100).to_string());
    }
    cw_args.push("-metadata".to_owned());
    cw_args.push(if settings.strip_metadata { "none" } else { "all" }.to_owned());
    cw_args.push(cwebp_input.to_string_lossy().into_owned());
    cw_args.push("-o".to_owned());
    cw_args.push(staging_output.to_string_lossy().into_owned());

    steps.push(CommandStep { program: cwebp, args: cw_args, env: Vec::new() });

    ConversionPlan {
        steps,
        temp_files,
        staging_output: staging_output.to_path_buf(),
        final_output: final_output.to_path_buf(),
    }
}

/// Renders a clean, copy-pasteable shell command preview using the final output filename.
pub fn format_cli_preview(
    toolchain: &Toolchain,
    input: &Path,
    final_output: &Path,
    settings: &ConvertSettings,
) -> String {
    let plan = match build_plan(toolchain, input, final_output, settings) {
        Ok(p) => p,
        Err(err) => return format!("# {err}"),
    };
    let staging_str = plan.staging_output.to_string_lossy();
    let final_str = final_output.to_string_lossy();

    let mut out = String::with_capacity(128);
    for (idx, step) in plan.steps.iter().enumerate() {
        if idx > 0 {
            out.push_str(" && ");
        }
        let prog = step
            .program
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("ffmpeg");
        out.push_str(prog);
        for arg in &step.args {
            if matches!(arg.as_str(), "-hide_banner" | "-loglevel" | "error" | "-quiet") {
                continue;
            }
            let display_arg = if arg.as_str() == staging_str.as_ref() {
                final_str.as_ref()
            } else {
                arg.as_str()
            };
            out.push(' ');
            push_shell_quoted(&mut out, display_arg);
        }
    }
    out
}

fn push_shell_quoted(out: &mut String, s: &str) {
    if !s.is_empty()
        && s.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/' | b':' | b'=' | b',')
        })
    {
        out.push_str(s);
        return;
    }
    out.push('\'');
    for (i, part) in s.split('\'').enumerate() {
        if i > 0 {
            out.push_str("'\\''");
        }
        out.push_str(part);
    }
    out.push('\'');
}

fn make_staging_path(final_output: &Path, ext: &str) -> PathBuf {
    static NEXT_STAGING_ID: AtomicU64 = AtomicU64::new(1);
    let dir = final_output.parent().unwrap_or_else(|| Path::new("."));
    let stem = final_output
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("out");
    let pid = std::process::id();
    let seq = NEXT_STAGING_ID.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".{stem}.ohmympeg-{pid}-{seq}.tmp.{ext}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_quality_ranges_across_codecs_without_out_of_bounds() {
        assert_eq!(jpg_quality_to_qscale(100), 2);
        assert_eq!(jpg_quality_to_qscale(1), 31);
        assert_eq!(jpg_quality_to_qscale(0), 31);

        assert_eq!(avif_quality_to_crf(100), 14);
        assert_eq!(avif_quality_to_crf(1), 60);

        assert_eq!(png_quality_to_compression(100), 9);
        assert_eq!(png_quality_to_compression(1), 0);
    }

    #[test]
    fn builds_resize_rotate_and_codec_guard_filters_accurately() {
        let mut s = ConvertSettings {
            format: OutputFormat::Avif,
            resize_mode: ResizeMode::Fit,
            target_width: Some(1920),
            target_height: None,
            rotation: Rotation::Deg90,
            flip_h: true,
            ..Default::default()
        };
        let vf = build_video_filters(&s).expect("fit filter");
        assert_eq!(
            vf,
            vec![
                "transpose=1",
                "hflip",
                "scale=1920:-2:force_original_aspect_ratio=decrease:flags=lanczos",
                "scale=max(2\\,trunc(iw/2)*2):max(2\\,trunc(ih/2)*2)",
            ]
        );

        s.resize_mode = ResizeMode::Fill;
        assert!(matches!(
            build_video_filters(&s),
            Err(PlanError::MissingResizeDimension(_))
        ));

        s.target_height = Some(1080);
        s.format = OutputFormat::Png;
        s.rotation = Rotation::Deg0;
        s.flip_h = false;
        let fill = build_video_filters(&s).expect("fill filter");
        assert_eq!(
            fill,
            vec![
                "scale=1920:1080:force_original_aspect_ratio=increase:flags=lanczos",
                "crop=1920:1080",
            ]
        );

        s.resize_mode = ResizeMode::Original;
        s.format = OutputFormat::Ico;
        let ico = build_video_filters(&s).expect("ico filter");
        assert_eq!(
            ico,
            vec!["scale=256:256:force_original_aspect_ratio=decrease:flags=lanczos"]
        );
    }

    #[test]
    fn cwebp_fallback_runs_directly_when_untransformed_and_stages_png_when_resized() {
        let tc = Toolchain::synthetic();
        let input = Path::new("/tmp/photo.png");
        let output = Path::new("/tmp/photo.webp");

        let direct = build_plan(&tc, input, output, &ConvertSettings::default()).expect("direct webp");
        assert_eq!(direct.steps.len(), 1);
        assert_eq!(direct.steps[0].program, PathBuf::from("cwebp"));
        assert!(direct.temp_files.is_empty());

        let resized = ConvertSettings {
            format: OutputFormat::WebP,
            resize_mode: ResizeMode::Fit,
            target_width: Some(800),
            ..Default::default()
        };
        let two_step = build_plan(&tc, input, output, &resized).expect("two-step webp");
        assert_eq!(two_step.steps.len(), 2);
        assert_eq!(two_step.steps[0].program, PathBuf::from("ffmpeg"));
        assert_eq!(two_step.steps[1].program, PathBuf::from("cwebp"));
        assert_eq!(two_step.temp_files.len(), 1);
    }

    #[test]
    fn shell_quotes_paths_with_spaces_and_single_quotes() {
        let mut buf = String::new();
        push_shell_quoted(&mut buf, "/tmp/my 'hero' shot.png");
        assert_eq!(buf, "'/tmp/my '\\''hero'\\'' shot.png'");
    }
}
