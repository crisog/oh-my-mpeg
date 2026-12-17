//! Zero-allocation path filtering, non-destructive output naming, and human byte/duration formatters.

use std::path::{Path, PathBuf};

use crate::types::{ArchiveFormat, MediaKind, OutputFormat};

const MAX_COLLISION_ATTEMPTS: u32 = 999;

const SUPPORTED_IMAGE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "avif", "gif", "bmp", "tif", "tiff", "ico", "qoi", "heic",
    "heif", "tga", "ppm", "pgm", "pbm",
];

const SUPPORTED_VIDEO_EXTS: &[&str] = &[
    "mp4", "mov", "mkv", "webm", "avi", "m4v", "flv", "ts", "mts", "m2ts", "wmv", "ogv", "3gp",
];

pub fn is_supported_image_path(path: &Path) -> bool {
    has_ext_in(path, SUPPORTED_IMAGE_EXTS)
}

pub fn is_supported_video_path(path: &Path) -> bool {
    has_ext_in(path, SUPPORTED_VIDEO_EXTS)
}

pub fn is_supported_media_path(path: &Path) -> bool {
    detect_media_kind(path).is_some()
}

pub fn detect_media_kind(path: &Path) -> Option<MediaKind> {
    if is_supported_image_path(path) {
        Some(MediaKind::Image)
    } else if is_supported_video_path(path) {
        Some(MediaKind::Video)
    } else {
        None
    }
}

fn has_ext_in(path: &Path, allowed: &[&str]) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
        allowed
            .iter()
            .any(|candidate| ext.eq_ignore_ascii_case(candidate))
    })
}

/// Resolves a non-destructive output path that never overwrites the input or an existing file.
pub fn resolve_output_path(
    input: &Path,
    format: OutputFormat,
    output_dir: Option<&Path>,
) -> PathBuf {
    resolve_output_path_with(input, format, ArchiveFormat::Zip, output_dir)
}

/// Resolves a non-destructive output path accounting for frame-archive extensions (`.zip` / `.tar.gz`).
pub fn resolve_output_path_with(
    input: &Path,
    format: OutputFormat,
    archive: ArchiveFormat,
    output_dir: Option<&Path>,
) -> PathBuf {
    let dir = output_dir
        .map(Path::to_path_buf)
        .or_else(|| input.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("converted");
    let ext = format.extension_with(archive);
    let base_stem = if format == OutputFormat::Frames {
        format!("{stem}-frames")
    } else {
        stem.to_owned()
    };

    let primary = dir.join(format!("{base_stem}.{ext}"));
    if primary != input && !primary.exists() {
        return primary;
    }

    let suffixed = dir.join(format!("{base_stem}-ohmympeg.{ext}"));
    if suffixed != input && !suffixed.exists() {
        return suffixed;
    }

    for n in 2..=MAX_COLLISION_ATTEMPTS {
        let candidate = dir.join(format!("{base_stem}-ohmympeg-{n}.{ext}"));
        if candidate != input && !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{base_stem}-ohmympeg-out.{ext}"))
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_duration_ms(ms: u64) -> String {
    if ms < 1_000 {
        return format!("{:.1}s", (ms as f64 / 1_000.0).max(0.1));
    }
    let total_secs = (ms + 500) / 1_000;
    let hours = total_secs / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

pub fn format_size_delta(input_bytes: u64, output_bytes: u64) -> (String, bool) {
    if input_bytes == 0 {
        return ("0%".to_owned(), true);
    }
    let diff = output_bytes as f64 - input_bytes as f64;
    let pct = (diff / input_bytes as f64) * 100.0;
    let saved = output_bytes <= input_bytes;
    let label = if pct <= -0.5 {
        format!("-{:.0}%", pct.abs())
    } else if pct >= 0.5 {
        format!("+{:.0}%", pct)
    } else {
        "0%".to_owned()
    };
    (label, saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_supported_image_and_video_extensions_case_insensitively() {
        assert_eq!(detect_media_kind(Path::new("IMG_4821.HEIC")), Some(MediaKind::Image));
        assert_eq!(detect_media_kind(Path::new("photo.WebP")), Some(MediaKind::Image));
        assert_eq!(detect_media_kind(Path::new("clip.MOV")), Some(MediaKind::Video));
        assert_eq!(detect_media_kind(Path::new("capture.mkv")), Some(MediaKind::Video));
        assert_eq!(detect_media_kind(Path::new("demo.WEBM")), Some(MediaKind::Video));
        assert_eq!(detect_media_kind(Path::new("notes.txt")), None);
        assert_eq!(detect_media_kind(Path::new("no_extension")), None);
    }

    #[test]
    fn resolves_non_destructive_output_paths_including_frame_archives() {
        let dir = std::env::temp_dir().join(format!("ohmympeg-path-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("shot.png");
        std::fs::write(&src, b"png").unwrap();

        assert_eq!(
            resolve_output_path(&src, OutputFormat::Png, None),
            dir.join("shot-ohmympeg.png")
        );
        assert_eq!(
            resolve_output_path(&src, OutputFormat::Avif, None),
            dir.join("shot.avif")
        );
        std::fs::write(dir.join("shot.avif"), b"a").unwrap();
        std::fs::write(dir.join("shot-ohmympeg.avif"), b"b").unwrap();
        assert_eq!(
            resolve_output_path(&src, OutputFormat::Avif, None),
            dir.join("shot-ohmympeg-2.avif")
        );

        let vid = dir.join("clip.mov");
        assert_eq!(
            resolve_output_path_with(&vid, OutputFormat::Frames, ArchiveFormat::Zip, None),
            dir.join("clip-frames.zip")
        );
        assert_eq!(
            resolve_output_path_with(&vid, OutputFormat::Frames, ArchiveFormat::TarGz, None),
            dir.join("clip-frames.tar.gz")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn formats_human_bytes_durations_and_size_deltas() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(25_600), "25.0 KB");
        assert_eq!(format_bytes(2_621_440), "2.50 MB");
        assert_eq!(format_duration_ms(400), "0.4s");
        assert_eq!(format_duration_ms(12_300), "0:12");
        assert_eq!(format_duration_ms(3_725_000), "1:02:05");
        assert_eq!(format_size_delta(1000, 250), ("-75%".into(), true));
        assert_eq!(format_size_delta(1000, 1200), ("+20%".into(), false));
    }
}
