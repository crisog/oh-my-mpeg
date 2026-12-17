//! Pure ffmpeg/cwebp/zip/tar filter-graph assembly, conversion planning, and CLI formatting.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::toolchain::{AvifEncoder, H264Encoder, Toolchain, WebpBackend};
use crate::types::{
    ArchiveFormat, ConvertSettings, FrameImageFormat, MAX_EXTRACTED_FRAMES, MAX_FPS_X100,
    MIN_FPS_X100, OutputFormat, ResizeMode, Rotation, VideoAudioMode, format_fps_x100,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandStep {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConversionPlan {
    pub steps: Vec<CommandStep>,
    pub prepare_dirs: Vec<PathBuf>,
    pub temp_files: Vec<PathBuf>,
    pub temp_dirs: Vec<PathBuf>,
    pub staging_output: PathBuf,
    pub final_output: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanError {
    MissingFfmpeg,
    UnsupportedFormat(OutputFormat),
    MissingResizeDimension(&'static str),
    NoAudioTrack,
    MissingArchiveTool(&'static str),
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingFfmpeg => write!(f, "ffmpeg binary not found on PATH or /opt/homebrew/bin"),
            Self::UnsupportedFormat(fmt) => {
                write!(f, "{} encoding is not available in the installed toolchain", fmt.label())
            }
            Self::MissingResizeDimension(msg) => f.write_str(msg),
            Self::NoAudioTrack => write!(f, "Source video has no audio track to extract"),
            Self::MissingArchiveTool(tool) => {
                write!(f, "{tool} binary is required to package extracted frames")
            }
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

pub fn mp4_quality_to_crf(quality: u8) -> u8 {
    let q = quality.clamp(1, 100) as f32;
    let raw = 36.0 - ((q - 1.0) / 99.0) * 19.0;
    raw.round().clamp(17.0, 36.0) as u8
}

pub fn webm_quality_to_crf(quality: u8) -> u8 {
    let q = quality.clamp(1, 100) as f32;
    let raw = 50.0 - ((q - 1.0) / 99.0) * 30.0;
    raw.round().clamp(20.0, 50.0) as u8
}

pub fn png_quality_to_compression(quality: u8) -> u8 {
    let q = quality.clamp(1, 100) as f32;
    ((q - 1.0) / 99.0 * 9.0).round().clamp(0.0, 9.0) as u8
}

/// Builds the ordered `-vf` filter chain for transforms, resize, and codec constraints.
pub fn build_video_filters(settings: &ConvertSettings) -> Result<Vec<String>, PlanError> {
    if !settings.format.supports_visual_transforms() {
        return Ok(Vec::new());
    }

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
        OutputFormat::Avif | OutputFormat::Mp4 | OutputFormat::WebM => {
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
    build_plan_for(toolchain, input, final_output, settings, None)
}

/// Builds a conversion plan, optionally using probed `has_audio` to reject silent audio extracts
/// early and omit audio streams cleanly from silent video encodes.
pub fn build_plan_for(
    toolchain: &Toolchain,
    input: &Path,
    final_output: &Path,
    settings: &ConvertSettings,
    has_audio: Option<bool>,
) -> Result<ConversionPlan, PlanError> {
    let Some(ffmpeg) = toolchain.ffmpeg.clone() else {
        return Err(PlanError::MissingFfmpeg);
    };
    if !toolchain.supports(settings.format) {
        return Err(PlanError::UnsupportedFormat(settings.format));
    }

    let filters = build_video_filters(settings)?;
    let ext = settings.format.extension_with(settings.archive_format);
    let staging_output = make_staging_path(final_output, ext);

    if settings.format == OutputFormat::Frames {
        return build_frames_plan(
            toolchain,
            ffmpeg,
            input,
            staging_output,
            final_output,
            &filters,
            settings,
        );
    }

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
        OutputFormat::VideoGif => {
            let fps = settings.gif_fps.clamp(1, 30);
            let mut chain = vec![format!("fps={fps}")];
            chain.extend(filters);
            args.extend([
                "-an".into(),
                "-filter_complex".into(),
                format!(
                    "[0:v]{},split[s0][s1];[s0]palettegen=stats_mode=diff[p];[s1][p]paletteuse=dither=bayer:bayer_scale=3",
                    chain.join(",")
                ),
                "-loop".into(),
                "0".into(),
                "-f".into(),
                "gif".into(),
            ]);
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
        OutputFormat::Mp4 => {
            if !filters.is_empty() {
                args.push("-vf".to_owned());
                args.push(filters.join(","));
            }
            match toolchain.h264 {
                H264Encoder::LibX264 => {
                    args.extend([
                        "-c:v".into(),
                        "libx264".into(),
                        "-crf".into(),
                        mp4_quality_to_crf(settings.quality).to_string(),
                        "-preset".into(),
                        "medium".into(),
                        "-pix_fmt".into(),
                        "yuv420p".into(),
                    ]);
                }
                H264Encoder::VideoToolbox => {
                    args.extend([
                        "-c:v".into(),
                        "h264_videotoolbox".into(),
                        "-q:v".into(),
                        settings.quality.clamp(1, 100).to_string(),
                        "-pix_fmt".into(),
                        "yuv420p".into(),
                    ]);
                }
                H264Encoder::Unavailable => {
                    return Err(PlanError::UnsupportedFormat(OutputFormat::Mp4));
                }
            }
            append_video_audio_args(&mut args, has_audio, settings.video_audio, "aac", "160k");
            args.extend(["-movflags".into(), "+faststart".into(), "-f".into(), "mp4".into()]);
        }
        OutputFormat::WebM => {
            if !filters.is_empty() {
                args.push("-vf".to_owned());
                args.push(filters.join(","));
            }
            args.extend([
                "-c:v".into(),
                "libvpx-vp9".into(),
                "-crf".into(),
                webm_quality_to_crf(settings.quality).to_string(),
                "-b:v".into(),
                "0".into(),
                "-row-mt".into(),
                "1".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
            ]);
            let audio_codec = if toolchain.encoders.contains("libopus") {
                "libopus"
            } else {
                "opus"
            };
            append_video_audio_args(&mut args, has_audio, settings.video_audio, audio_codec, "128k");
            args.extend(["-f".into(), "webm".into()]);
        }
        OutputFormat::Mp3 | OutputFormat::M4a | OutputFormat::Wav | OutputFormat::Flac => {
            if has_audio == Some(false) {
                return Err(PlanError::NoAudioTrack);
            }
            let ch = settings.audio_channels.count().to_string();
            let kbps = settings.audio_bitrate_kbps.clamp(64, 320);
            args.extend(["-vn".into(), "-map".into(), "0:a:0".into(), "-ac".into(), ch]);
            match settings.format {
                OutputFormat::Mp3 => {
                    args.extend([
                        "-c:a".into(),
                        "libmp3lame".into(),
                        "-b:a".into(),
                        format!("{kbps}k"),
                        "-f".into(),
                        "mp3".into(),
                    ]);
                }
                OutputFormat::M4a => {
                    let enc = if toolchain.encoders.contains("aac") {
                        "aac"
                    } else {
                        "aac_at"
                    };
                    args.extend([
                        "-c:a".into(),
                        enc.into(),
                        "-b:a".into(),
                        format!("{kbps}k"),
                        "-movflags".into(),
                        "+faststart".into(),
                        "-f".into(),
                        "ipod".into(),
                    ]);
                }
                OutputFormat::Wav => {
                    args.extend(["-c:a".into(), "pcm_s16le".into(), "-f".into(), "wav".into()]);
                }
                OutputFormat::Flac => {
                    args.extend([
                        "-c:a".into(),
                        "flac".into(),
                        "-compression_level".into(),
                        "5".into(),
                        "-f".into(),
                        "flac".into(),
                    ]);
                }
                _ => unreachable!(),
            }
        }
        OutputFormat::Frames => unreachable!("handled above"),
    }

    args.push(staging_output.to_string_lossy().into_owned());

    Ok(ConversionPlan {
        steps: vec![CommandStep { program: ffmpeg, args, env, cwd: None }],
        prepare_dirs: Vec::new(),
        temp_files: Vec::new(),
        temp_dirs: Vec::new(),
        staging_output,
        final_output: final_output.to_path_buf(),
    })
}

fn append_video_audio_args(
    args: &mut Vec<String>,
    has_audio: Option<bool>,
    mode: VideoAudioMode,
    codec: &str,
    stereo_bitrate: &str,
) {
    if has_audio == Some(false) || mode == VideoAudioMode::Mute {
        args.push("-an".to_owned());
        return;
    }
    args.extend(["-c:a".into(), codec.into()]);
    match mode {
        VideoAudioMode::Keep => {
            args.extend(["-b:a".into(), stereo_bitrate.into()]);
        }
        VideoAudioMode::Mono => {
            args.extend(["-ac".into(), "1".into(), "-b:a".into(), "128k".into()]);
        }
        VideoAudioMode::Mute => unreachable!(),
    }
}

fn build_frames_plan(
    toolchain: &Toolchain,
    ffmpeg: PathBuf,
    input: &Path,
    staging_output: PathBuf,
    final_output: &Path,
    filters: &[String],
    settings: &ConvertSettings,
) -> Result<ConversionPlan, PlanError> {
    let archiver = match settings.archive_format {
        ArchiveFormat::Zip => toolchain
            .zip
            .clone()
            .ok_or(PlanError::MissingArchiveTool("zip"))?,
        ArchiveFormat::TarGz => toolchain
            .tar
            .clone()
            .ok_or(PlanError::MissingArchiveTool("tar"))?,
    };

    let tmp_root = make_temp_frames_root();
    let folder_name = final_output
        .file_name()
        .and_then(|s| s.to_str())
        .map(|name| {
            name.strip_suffix(".tar.gz")
                .or_else(|| name.strip_suffix(".zip"))
                .unwrap_or(name)
        })
        .filter(|s| !s.is_empty())
        .unwrap_or("frames")
        .to_owned();
    let frames_dir = tmp_root.join(&folder_name);

    let fps_x100 = settings.frame_fps_x100.clamp(MIN_FPS_X100, MAX_FPS_X100);
    let mut vf_parts = vec![format!("fps={}", format_fps_x100(fps_x100))];
    vf_parts.extend(filters.iter().cloned());

    let frame_ext = settings.frame_format.extension();
    let pattern = frames_dir.join(format!("frame_%04d.{frame_ext}"));

    let mut ff_args = vec![
        "-hide_banner".to_owned(),
        "-loglevel".to_owned(),
        "error".to_owned(),
        "-y".to_owned(),
        "-i".to_owned(),
        input.to_string_lossy().into_owned(),
        "-an".to_owned(),
        "-vf".to_owned(),
        vf_parts.join(","),
        "-frames:v".to_owned(),
        MAX_EXTRACTED_FRAMES.to_string(),
    ];
    match settings.frame_format {
        FrameImageFormat::Png => {
            ff_args.extend(["-compression_level".into(), "3".into()]);
        }
        FrameImageFormat::Jpg => {
            ff_args.extend(["-q:v".into(), "3".into()]);
        }
    }
    ff_args.push(pattern.to_string_lossy().into_owned());

    // Archive steps may run from `tmp_root`, so staging output must be absolute.
    let abs_staging =
        std::path::absolute(&staging_output).unwrap_or_else(|_| staging_output.clone());

    let archive_step = match settings.archive_format {
        ArchiveFormat::Zip => CommandStep {
            program: archiver,
            args: vec![
                "-q".to_owned(),
                "-r".to_owned(),
                abs_staging.to_string_lossy().into_owned(),
                folder_name,
            ],
            env: Vec::new(),
            cwd: Some(tmp_root.clone()),
        },
        ArchiveFormat::TarGz => CommandStep {
            program: archiver,
            args: vec![
                "-czf".to_owned(),
                abs_staging.to_string_lossy().into_owned(),
                "-C".to_owned(),
                tmp_root.to_string_lossy().into_owned(),
                folder_name,
            ],
            env: Vec::new(),
            cwd: None,
        },
    };

    Ok(ConversionPlan {
        steps: vec![
            CommandStep { program: ffmpeg, args: ff_args, env: Vec::new(), cwd: None },
            archive_step,
        ],
        prepare_dirs: vec![frames_dir],
        temp_files: Vec::new(),
        temp_dirs: vec![tmp_root],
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
        steps.push(CommandStep { program: ffmpeg, args: ff_args, env: Vec::new(), cwd: None });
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

    steps.push(CommandStep { program: cwebp, args: cw_args, env: Vec::new(), cwd: None });

    ConversionPlan {
        steps,
        prepare_dirs: Vec::new(),
        temp_files,
        temp_dirs: Vec::new(),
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
    has_audio: Option<bool>,
) -> String {
    let plan = match build_plan_for(toolchain, input, final_output, settings, has_audio) {
        Ok(p) => p,
        Err(err) => return format!("# {err}"),
    };
    let staging_str = plan.staging_output.to_string_lossy();
    let final_str = final_output.to_string_lossy();

    let mut out = String::with_capacity(160);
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
            if matches!(arg.as_str(), "-hide_banner" | "-loglevel" | "error" | "-quiet")
                || (prog == "zip" && arg == "-q")
            {
                continue;
            }
            let display_arg = if arg.as_str() == staging_str.as_ref()
                || arg.ends_with(staging_str.as_ref())
            {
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

fn make_temp_frames_root() -> PathBuf {
    static NEXT_FRAMES_DIR_ID: AtomicU64 = AtomicU64::new(1);
    let pid = std::process::id();
    let seq = NEXT_FRAMES_DIR_ID.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("ohmympeg-frames-{pid}-{seq}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::AudioChannels;

    #[test]
    fn maps_quality_ranges_across_codecs_without_out_of_bounds() {
        assert_eq!(jpg_quality_to_qscale(100), 2);
        assert_eq!(jpg_quality_to_qscale(1), 31);
        assert_eq!(jpg_quality_to_qscale(0), 31);

        assert_eq!(avif_quality_to_crf(100), 14);
        assert_eq!(avif_quality_to_crf(1), 60);

        assert_eq!(mp4_quality_to_crf(100), 17);
        assert_eq!(mp4_quality_to_crf(1), 36);

        assert_eq!(webm_quality_to_crf(100), 20);
        assert_eq!(webm_quality_to_crf(1), 50);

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

        s.format = OutputFormat::Mp4;
        let mp4 = build_video_filters(&s).expect("mp4 even guard");
        assert_eq!(
            mp4,
            vec!["scale=max(2\\,trunc(iw/2)*2):max(2\\,trunc(ih/2)*2)"]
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
    fn builds_video_gif_audio_and_frame_archive_plans_with_guards() {
        let tc = Toolchain::synthetic();
        let input = Path::new("/tmp/clip.mov");

        // Silent MP4 omits audio flags cleanly.
        let mp4_settings = ConvertSettings { format: OutputFormat::Mp4, ..Default::default() };
        let silent_mp4 = build_plan_for(&tc, input, Path::new("/tmp/clip.mp4"), &mp4_settings, Some(false))
            .expect("silent mp4");
        assert!(silent_mp4.steps[0].args.contains(&"-an".to_owned()));
        assert!(silent_mp4.steps[0].args.contains(&"+faststart".to_owned()));

        // Audio extract rejects silent video upfront and respects Mono vs Stereo.
        let mono_mp3 = ConvertSettings {
            format: OutputFormat::Mp3,
            audio_channels: AudioChannels::Mono,
            audio_bitrate_kbps: 128,
            ..Default::default()
        };
        assert_eq!(
            build_plan_for(&tc, input, Path::new("/tmp/clip.mp3"), &mono_mp3, Some(false)),
            Err(PlanError::NoAudioTrack)
        );
        let ok_mp3 = build_plan_for(&tc, input, Path::new("/tmp/clip.mp3"), &mono_mp3, Some(true))
            .expect("mono mp3");
        let ac_pos = ok_mp3.steps[0].args.iter().position(|a| a == "-ac").expect("-ac");
        assert_eq!(ok_mp3.steps[0].args[ac_pos + 1], "1");

        // VideoGif merges fps + palettegen into a single -filter_complex without -vf.
        let gif_settings = ConvertSettings {
            format: OutputFormat::VideoGif,
            gif_fps: 15,
            ..Default::default()
        };
        let gif_plan = build_plan(&tc, input, Path::new("/tmp/clip.gif"), &gif_settings).expect("vgif");
        assert!(!gif_plan.steps[0].args.contains(&"-vf".to_owned()));
        assert!(gif_plan.steps[0].args.iter().any(|a| a.contains("fps=15") && a.contains("palettegen")));

        // Frames extraction bounds frame count and stages temp directory for both ZIP and TAR.GZ.
        let zip_frames = ConvertSettings {
            format: OutputFormat::Frames,
            frame_fps_x100: 250,
            archive_format: ArchiveFormat::Zip,
            ..Default::default()
        };
        let zp = build_plan(&tc, input, Path::new("/tmp/clip-frames.zip"), &zip_frames).expect("zip frames");
        assert_eq!(zp.steps.len(), 2);
        assert_eq!(zp.temp_dirs.len(), 1);
        assert!(zp.steps[0].args.iter().any(|a| a == "fps=2.5"));
        assert!(zp.steps[0].args.iter().any(|a| a == "1000"));
        assert_eq!(zp.steps[1].program, PathBuf::from("zip"));
        assert!(zp.steps[1].cwd.is_some());

        let gz_frames = ConvertSettings {
            archive_format: ArchiveFormat::TarGz,
            ..zip_frames
        };
        let gp = build_plan(&tc, input, Path::new("/tmp/clip-frames.tar.gz"), &gz_frames).expect("gz frames");
        assert_eq!(gp.steps[1].program, PathBuf::from("tar"));
        assert!(gp.steps[1].args.contains(&"-czf".to_owned()));
    }

    #[test]
    fn shell_quotes_paths_with_spaces_and_single_quotes() {
        let mut buf = String::new();
        push_shell_quoted(&mut buf, "/tmp/my 'hero' shot.png");
        assert_eq!(buf, "'/tmp/my '\\''hero'\\'' shot.png'");
    }

    #[test]
    fn cli_preview_preserves_cwebp_quality_flag_while_hiding_zip_quiet_flag() {
        let tc = Toolchain::synthetic();
        let webp_cli = format_cli_preview(
            &tc,
            Path::new("/tmp/photo.png"),
            Path::new("/tmp/photo.webp"),
            &ConvertSettings { format: OutputFormat::WebP, quality: 82, ..Default::default() },
            None,
        );
        assert!(webp_cli.contains("cwebp -q 82"), "unexpected cwebp cli: {webp_cli}");

        let zip_cli = format_cli_preview(
            &tc,
            Path::new("/tmp/clip.mov"),
            Path::new("/tmp/clip-frames.zip"),
            &ConvertSettings { format: OutputFormat::Frames, ..Default::default() },
            None,
        );
        assert!(!zip_cli.contains(" -q "), "zip -q should be hidden: {zip_cli}");
    }
}
