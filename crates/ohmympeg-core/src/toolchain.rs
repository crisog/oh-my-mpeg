//! Local `ffmpeg`, `ffprobe`, and `cwebp` capability discovery and media probing.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::types::{MediaProbe, OutputFormat};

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

#[derive(Clone, Debug)]
pub struct Toolchain {
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
    pub ffmpeg_version: Option<Box<str>>,
    pub webp: WebpBackend,
    pub avif: AvifEncoder,
    pub encoders: BTreeSet<Box<str>>,
}

impl Toolchain {
    /// Probes local `ffmpeg`, `ffprobe`, and `cwebp` binaries (checking common macOS Homebrew paths
    /// as well as `PATH` so GUI `.app` bundles find Homebrew tools reliably).
    pub fn discover() -> Self {
        let ffmpeg = find_binary("ffmpeg");
        let ffprobe = find_binary("ffprobe");
        let cwebp = find_binary("cwebp");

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

        Self {
            ffmpeg,
            ffprobe,
            ffmpeg_version,
            webp,
            avif,
            encoders,
        }
    }

    /// Deterministic synthetic toolchain used in headless UI scenes and unit tests.
    pub fn synthetic() -> Self {
        let encoders: BTreeSet<Box<str>> = ["mjpeg", "png", "gif", "tiff", "bmp", "qoi", "libsvtav1"]
            .into_iter()
            .map(Box::from)
            .collect();
        Self {
            ffmpeg: Some(PathBuf::from("ffmpeg")),
            ffprobe: Some(PathBuf::from("ffprobe")),
            ffmpeg_version: Some(Box::from("8.1.2")),
            webp: WebpBackend::Cwebp(PathBuf::from("cwebp")),
            avif: AvifEncoder::LibSvtAv1,
            encoders,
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
            OutputFormat::Gif => self.encoders.contains("gif"),
            OutputFormat::Tiff => self.encoders.contains("tiff"),
            OutputFormat::Bmp => self.encoders.contains("bmp"),
            OutputFormat::Ico => self.encoders.contains("bmp") || self.encoders.contains("png"),
            OutputFormat::Qoi => self.encoders.contains("qoi"),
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
            OutputFormat::Gif => "ffmpeg (palettegen)",
            OutputFormat::Tiff => "ffmpeg (tiff)",
            OutputFormat::Bmp => "ffmpeg (bmp)",
            OutputFormat::Ico => "ffmpeg (ico <=256px)",
            OutputFormat::Qoi => "ffmpeg (qoi)",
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
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,codec_name,pix_fmt:format=size,format_name",
            "-of",
            "default=noprint_wrappers=1",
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

/// Parses `ffprobe -of default=noprint_wrappers=1` key=value output.
pub fn parse_ffprobe_output(stdout: &str, fallback_bytes: u64) -> Option<MediaProbe> {
    let mut width = None;
    let mut height = None;
    let mut codec: Option<&str> = None;
    let mut pix_fmt: Option<&str> = None;
    let mut size = None;

    for line in stdout.lines() {
        let Some((k, v)) = line.trim().split_once('=') else {
            continue;
        };
        match k {
            "width" => width = v.parse::<u32>().ok(),
            "height" => height = v.parse::<u32>().ok(),
            "codec_name" if codec.is_none() && !v.is_empty() => codec = Some(v),
            "pix_fmt" if pix_fmt.is_none() && !v.is_empty() => pix_fmt = Some(v),
            "size" => size = v.parse::<u64>().ok(),
            _ => {}
        }
    }

    let (w, h) = (width?, height?);
    if w == 0 || h == 0 {
        return None;
    }
    Some(MediaProbe {
        width: w,
        height: h,
        codec: Box::from(codec.unwrap_or("unknown")),
        pix_fmt: Box::from(pix_fmt.unwrap_or("unknown")),
        file_bytes: size.unwrap_or(fallback_bytes),
    })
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
        if flags.starts_with('V') {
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

        assert!(parse_ffprobe_output("codec_name=png\nwidth=0\nheight=100\n", 10).is_none());
    }
}
