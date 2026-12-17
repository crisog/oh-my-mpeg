//! Zero-allocation path filtering, non-destructive output naming, and human byte formatters.

use std::path::{Path, PathBuf};

use crate::types::OutputFormat;

const MAX_COLLISION_ATTEMPTS: u32 = 999;

const SUPPORTED_INPUT_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "avif", "gif", "bmp", "tif", "tiff", "ico", "qoi", "heic",
    "heif", "tga", "ppm", "pgm", "pbm",
];

pub fn is_supported_image_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
        SUPPORTED_INPUT_EXTS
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
    let dir = output_dir
        .map(Path::to_path_buf)
        .or_else(|| input.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("converted");
    let ext = format.extension();

    let primary = dir.join(format!("{stem}.{ext}"));
    if primary != input && !primary.exists() {
        return primary;
    }

    let suffixed = dir.join(format!("{stem}-ohmympeg.{ext}"));
    if suffixed != input && !suffixed.exists() {
        return suffixed;
    }

    for n in 2..=MAX_COLLISION_ATTEMPTS {
        let candidate = dir.join(format!("{stem}-ohmympeg-{n}.{ext}"));
        if candidate != input && !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem}-ohmympeg-out.{ext}"))
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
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
    fn matches_supported_extensions_case_insensitively() {
        assert!(is_supported_image_path(Path::new("IMG_4821.HEIC")));
        assert!(is_supported_image_path(Path::new("photo.WebP")));
        assert!(!is_supported_image_path(Path::new("notes.txt")));
        assert!(!is_supported_image_path(Path::new("no_extension")));
    }

    #[test]
    fn resolves_non_destructive_output_paths_on_same_format_or_existing_target() {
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

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn formats_human_bytes_and_size_deltas() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(25_600), "25.0 KB");
        assert_eq!(format_bytes(2_621_440), "2.50 MB");
        assert_eq!(format_size_delta(1000, 250), ("-75%".into(), true));
        assert_eq!(format_size_delta(1000, 1200), ("+20%".into(), false));
    }
}
