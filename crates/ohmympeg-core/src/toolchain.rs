//! Local `ffmpeg`, `ffprobe`, `cwebp`, `zip`, and `tar` capability discovery and media probing.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::types::{ArchiveFormat, MediaProbe, OutputFormat};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebpBackend {
    FfmpegLibWebp,
    Cwebp(PathBuf),
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AvifEncoder {
    LibSvtAv1,
    LibAomAv1,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum H264Encoder {
    LibX264,
    VideoToolbox,
    Unavailable,
}

#[derive(Clone, Debug)]
pub struct Toolchain {
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
    pub zip: Option<PathBuf>,
    pub tar: Option<PathBuf>,
    pub ffmpeg_version: Option<Box<str>>,
    pub webp: WebpBackend,
    pub avif: AvifEncoder,
    pub h264: H264Encoder,
    pub encoders: BTreeSet<Box<str>>,
}

impl Toolchain {
    /// Probes local `ffmpeg`, `ffprobe`, `cwebp`, `zip`, and `tar` binaries (checking common macOS
    /// Homebrew and system paths as well as `PATH` so GUI `.app` bundles find them reliably).
    pub fn discover() -> Self {
        let ffmpeg = find_binary("ffmpeg");
        let ffprobe = find_binary("ffprobe");
        let cwebp = find_binary("cwebp");
        let zip = find_binary("zip");
        let tar = find_binary("tar");

        let ffmpeg_version = ffmpeg.as_deref().and_then(probe_ffmpeg_version);
        let encoders = ffmpeg
            .as_deref()
            .map(probe_ffmpeg_encoders)
            .unwrap_or_default();

        let webp = if encoders.contains("libwebp") {
            WebpBackend::FfmpegLibWebp
        } else if let Some(path) = cwebp {
            WebpBackend::Cwebp(path)
        } else {
            WebpBackend::Unavailable
        };

        let avif = if encoders.contains("libsvtav1") {
            AvifEncoder::LibSvtAv1
        } else if encoders.contains("libaom-av1") {
            AvifEncoder::LibAomAv1
        } else {
            AvifEncoder::Unavailable
        };

        let h264 = if encoders.contains("libx264") {
            H264Encoder::LibX264
        } else if encoders.contains("h264_videotoolbox") {
            H264Encoder::VideoToolbox
        } else {
            H264Encoder::Unavailable
        };

        Self {
            ffmpeg,
            ffprobe,
            zip,
            tar,
            ffmpeg_version,
            webp,
            avif,
            h264,
            encoders,
        }
    }

    /// Deterministic synthetic toolchain used in headless UI scenes and unit tests.
    pub fn synthetic() -> Self {
        let encoders: BTreeSet<Box<str>> = [
            "mjpeg",
            "png",
            "gif",
            "tiff",
            "bmp",
            "qoi",
            "libsvtav1",
            "libx264",
            "libvpx-vp9",
            "aac",
            "libmp3lame",
            "libopus",
            "flac",
            "pcm_s16le",
        ]
        .into_iter()
        .map(Box::from)
        .collect();
        Self {
            ffmpeg: Some(PathBuf::from("ffmpeg")),
            ffprobe: Some(PathBuf::from("ffprobe")),
            zip: Some(PathBuf::from("zip")),
            tar: Some(PathBuf::from("tar")),
            ffmpeg_version: Some(Box::from("8.1.2")),
            webp: WebpBackend::Cwebp(PathBuf::from("cwebp")),
            avif: AvifEncoder::LibSvtAv1,
            h264: H264Encoder::LibX264,
            encoders,
        }
    }

    pub fn supports_archive(&self, archive: ArchiveFormat) -> bool {
        match archive {
            ArchiveFormat::Zip => self.zip.is_some(),
            ArchiveFormat::TarGz => self.tar.is_some(),
        }
    }

    pub fn supports(&self, format: OutputFormat) -> bool {
        if self.ffmpeg.is_none() {
            return false;
        }
        match format {
            OutputFormat::WebP => !matches!(self.webp, WebpBackend::Unavailable),
            OutputFormat::Avif => !matches!(self.avif, AvifEncoder::Unavailable),
            OutputFormat::Jpg => self.encoders.contains("mjpeg"),
            OutputFormat::Png => self.encoders.contains("png"),
            OutputFormat::Gif | OutputFormat::VideoGif => self.encoders.contains("gif"),
            OutputFormat::Tiff => self.encoders.contains("tiff"),
            OutputFormat::Bmp => self.encoders.contains("bmp"),
            OutputFormat::Ico => self.encoders.contains("bmp") || self.encoders.contains("png"),
            OutputFormat::Qoi => self.encoders.contains("qoi"),
            OutputFormat::Mp4 => !matches!(self.h264, H264Encoder::Unavailable),
            OutputFormat::WebM => self.encoders.contains("libvpx-vp9"),
            OutputFormat::Mp3 => self.encoders.contains("libmp3lame"),
            OutputFormat::M4a => self.encoders.contains("aac") || self.encoders.contains("aac_at"),
            OutputFormat::Wav => self.encoders.contains("pcm_s16le"),
            OutputFormat::Flac => self.encoders.contains("flac"),
            OutputFormat::Frames => {
                (self.encoders.contains("png") || self.encoders.contains("mjpeg"))
                    && (self.zip.is_some() || self.tar.is_some())
            }
        }
    }

    pub fn encoder_note(&self, format: OutputFormat) -> &'static str {
        match format {
            OutputFormat::WebP => match self.webp {
                WebpBackend::FfmpegLibWebp => "ffmpeg (libwebp)",
                WebpBackend::Cwebp(_) => "ffmpeg + cwebp",
                WebpBackend::Unavailable => "needs libwebp or cwebp",
            },
            OutputFormat::Avif => match self.avif {
                AvifEncoder::LibSvtAv1 => "ffmpeg (libsvtav1)",
                AvifEncoder::LibAomAv1 => "ffmpeg (libaom-av1)",
                AvifEncoder::Unavailable => "needs libsvtav1 or libaom-av1",
            },
            OutputFormat::Jpg => "ffmpeg (mjpeg)",
            OutputFormat::Png => "ffmpeg (png)",
            OutputFormat::Gif | OutputFormat::VideoGif => "ffmpeg (palettegen)",
            OutputFormat::Tiff => "ffmpeg (tiff)",
            OutputFormat::Bmp => "ffmpeg (bmp)",
            OutputFormat::Ico => "ffmpeg (ico <=256px)",
            OutputFormat::Qoi => "ffmpeg (qoi)",
            OutputFormat::Mp4 => match self.h264 {
                H264Encoder::LibX264 => "ffmpeg (libx264 + aac)",
                H264Encoder::VideoToolbox => "ffmpeg (h264_videotoolbox + aac)",
                H264Encoder::Unavailable => "needs libx264 or h264_videotoolbox",
            },
            OutputFormat::WebM => "ffmpeg (libvpx-vp9 + opus)",
            OutputFormat::Mp3 => "ffmpeg (libmp3lame)",
            OutputFormat::M4a => "ffmpeg (aac)",
            OutputFormat::Wav => "ffmpeg (pcm_s16le)",
            OutputFormat::Flac => "ffmpeg (flac)",
            OutputFormat::Frames => match (self.zip.is_some(), self.tar.is_some()) {
                (true, true) => "ffmpeg + zip / tar.gz",
                (true, false) => "ffmpeg + zip",
                (false, true) => "ffmpeg + tar.gz",
                (false, false) => "needs zip or tar",
            },
        }
    }
}

pub fn run_ffprobe(toolchain: &Toolchain, path: &Path) -> Option<MediaProbe> {
    let ffprobe = toolchain.ffprobe.as_ref()?;
    let fallback_bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let out = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,codec_name,width,height,pix_fmt,avg_frame_rate,channels:format=size,duration,format_name",
            "-of",
            "default=noprint_wrappers=0",
        ])
        .arg(path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_ffprobe_output(&stdout, fallback_bytes)
}

#[derive(Default)]
struct StreamDraft<'a> {
    codec_type: Option<&'a str>,
    codec_name: Option<&'a str>,
    width: Option<u32>,
    height: Option<u32>,
    pix_fmt: Option<&'a str>,
    fps_x100: Option<u32>,
    channels: Option<u8>,
}

/// Parses `ffprobe` default key=value output (supporting both `[STREAM]`/`[FORMAT]` wrapped blocks
/// for multi-stream video/audio files and legacy unwrapped single-stream image output).
pub fn parse_ffprobe_output(stdout: &str, fallback_bytes: u64) -> Option<MediaProbe> {
    let mut video: Option<StreamDraft<'_>> = None;
    let mut audio: Option<StreamDraft<'_>> = None;
    let mut current: Option<StreamDraft<'_>> = None;
    let mut in_format = false;
    let mut saw_wrappers = false;

    let mut size = None;
    let mut duration_ms = None;

    // Legacy unwrapped fields (when `[STREAM]` markers are absent).
    let mut legacy = StreamDraft::default();

    for raw in stdout.lines() {
        let line = raw.trim();
        match line {
            "[STREAM]" => {
                saw_wrappers = true;
                in_format = false;
                current = Some(StreamDraft::default());
                continue;
            }
            "[/STREAM]" => {
                if let Some(st) = current.take() {
                    match st.codec_type {
                        Some("video") if video.is_none() => video = Some(st),
                        Some("audio") if audio.is_none() => audio = Some(st),
                        _ => {}
                    }
                }
                continue;
            }
            "[FORMAT]" => {
                saw_wrappers = true;
                in_format = true;
                continue;
            }
            "[/FORMAT]" => {
                in_format = false;
                continue;
            }
            _ => {}
        }

        let Some((k, v)) = line.split_once('=') else {
            continue;
        };

        if in_format || !saw_wrappers {
            match k {
                "size" => size = v.parse::<u64>().ok(),
                "duration" => duration_ms = parse_duration_secs_to_ms(v),
                _ => {}
            }
        }

        let target = if saw_wrappers {
            match &mut current {
                Some(st) => st,
                None => continue,
            }
        } else {
            &mut legacy
        };

        match k {
            "codec_type" if !v.is_empty() => target.codec_type = Some(v),
            "codec_name" if target.codec_name.is_none() && !v.is_empty() => {
                target.codec_name = Some(v)
            }
            "width" => target.width = v.parse::<u32>().ok(),
            "height" => target.height = v.parse::<u32>().ok(),
            "pix_fmt" if target.pix_fmt.is_none() && !v.is_empty() => target.pix_fmt = Some(v),
            "avg_frame_rate" => target.fps_x100 = parse_rational_fps_x100(v),
            "channels" => target.channels = v.parse::<u8>().ok().filter(|&c| c > 0),
            _ => {}
        }
    }

    if !saw_wrappers {
        if legacy.codec_type == Some("audio") {
            audio = Some(legacy);
        } else {
            video = Some(legacy);
        }
    }

    let (w, h, codec, pix_fmt, fps_x100) = match video {
        Some(v) => match (v.width, v.height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => (
                w,
                h,
                v.codec_name.unwrap_or("unknown"),
                v.pix_fmt.unwrap_or("unknown"),
                v.fps_x100,
            ),
            _ if audio.is_some() => (0, 0, "none", "none", None),
            _ => return None,
        },
        None if audio.is_some() => (0, 0, "none", "none", None),
        None => return None,
    };

    let (has_audio, audio_channels, audio_codec) = match audio {
        Some(a) => (true, a.channels, a.codec_name.map(Box::from)),
        None => (false, None, None),
    };

    Some(MediaProbe {
        width: w,
        height: h,
        codec: Box::from(codec),
        pix_fmt: Box::from(pix_fmt),
        file_bytes: size.unwrap_or(fallback_bytes),
        duration_ms,
        fps_x100,
        has_audio,
        audio_channels,
        audio_codec,
    })
}

fn parse_duration_secs_to_ms(raw: &str) -> Option<u64> {
    let secs = raw.parse::<f64>().ok()?;
    if !secs.is_finite() || secs <= 0.0 {
        return None;
    }
    Some((secs * 1_000.0).round() as u64)
}

fn parse_rational_fps_x100(raw: &str) -> Option<u32> {
    let (num_s, den_s) = raw.split_once('/')?;
    let num = num_s.parse::<f64>().ok()?;
    let den = den_s.parse::<f64>().ok()?;
    if den <= 0.0 || num <= 0.0 {
        return None;
    }
    let fps = num / den;
    if !fps.is_finite() || !(0.1..=240.0).contains(&fps) {
        return None;
    }
    Some((fps * 100.0).round() as u32)
}

fn find_binary(name: &str) -> Option<PathBuf> {
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    for extra in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
        let candidate = Path::new(extra).join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn probe_ffmpeg_version(ffmpeg: &Path) -> Option<Box<str>> {
    let out = Command::new(ffmpeg).arg("-version").output().ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let first_line = stdout.lines().next()?;
    let ver = first_line
        .strip_prefix("ffmpeg version ")
        .and_then(|rest| rest.split_whitespace().next())?;
    Some(Box::from(ver))
}

fn probe_ffmpeg_encoders(ffmpeg: &Path) -> BTreeSet<Box<str>> {
    let mut set = BTreeSet::new();
    let Ok(out) = Command::new(ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .output()
    else {
        return set;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut in_table = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("------") {
            in_table = true;
            continue;
        }
        if !in_table {
            continue;
        }
        let mut cols = trimmed.split_whitespace();
        let Some(flags) = cols.next() else { continue };
        let Some(name) = cols.next() else { continue };
        if flags.starts_with('V') || flags.starts_with('A') {
            set.insert(Box::from(name));
        }
    }
    set
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_ffprobe_key_value_output_and_rejects_missing_dimensions() {
        let sample = "codec_name=mjpeg\nwidth=400\nheight=267\npix_fmt=yuvj420p\nformat_name=image2\nsize=25043\n";
        let probe = parse_ffprobe_output(sample, 0).expect("valid probe");
        assert_eq!(probe.width, 400);
        assert_eq!(probe.height, 267);
        assert_eq!(probe.codec.as_ref(), "mjpeg");
        assert_eq!(probe.pix_fmt.as_ref(), "yuvj420p");
        assert_eq!(probe.file_bytes, 25043);
        assert!(!probe.has_audio);

        assert!(parse_ffprobe_output("codec_name=png\nwidth=0\nheight=100\n", 10).is_none());
    }

    #[test]
    fn parses_multi_stream_video_and_audio_only_ffprobe_blocks() {
        let video_sample = "\
[STREAM]
codec_name=h264
codec_type=video
width=1920
height=1080
pix_fmt=yuv420p
avg_frame_rate=30000/1001
[/STREAM]
[STREAM]
codec_name=aac
codec_type=audio
channels=2
avg_frame_rate=0/0
[/STREAM]
[FORMAT]
format_name=mov,mp4,m4a,3gp,3g2,mj2
duration=12.450000
size=18400000
[/FORMAT]
";
        let probe = parse_ffprobe_output(video_sample, 0).expect("video probe");
        assert_eq!((probe.width, probe.height), (1920, 1080));
        assert_eq!(probe.codec.as_ref(), "h264");
        assert_eq!(probe.fps_x100, Some(2997));
        assert_eq!(probe.duration_ms, Some(12_450));
        assert!(probe.has_audio);
        assert_eq!(probe.audio_channels, Some(2));
        assert_eq!(probe.audio_codec.as_deref(), Some("aac"));

        let silent_sample = "\
[STREAM]
codec_name=vp9
codec_type=video
width=640
height=360
pix_fmt=yuv420p
avg_frame_rate=24/1
[/STREAM]
[FORMAT]
duration=N/A
size=500000
[/FORMAT]
";
        let silent = parse_ffprobe_output(silent_sample, 0).expect("silent video");
        assert!(!silent.has_audio);
        assert_eq!(silent.duration_ms, None);
        assert_eq!(silent.fps_x100, Some(2400));

        let audio_only = "\
[STREAM]
codec_name=mp3
codec_type=audio
channels=1
[/STREAM]
[FORMAT]
duration=2.000000
size=32000
[/FORMAT]
";
        let audio = parse_ffprobe_output(audio_only, 0).expect("audio-only probe");
        assert!(audio.has_audio);
        assert_eq!(audio.audio_channels, Some(1));
        assert_eq!(audio.width, 0);
    }
}
