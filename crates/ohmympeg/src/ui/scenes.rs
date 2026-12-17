//! Deterministic headless UI scenes for `--snap`, `--tree`, and `--script`.

use std::path::PathBuf;
use std::sync::Arc;

use ohmympeg_core::{
    ConvertSettings, ConvertedFile, ItemId, MediaProbe, OutputFormat, ResizeMode, Toolchain,
};
use rune::ImageCache;

use crate::state::{AppState, ConvertedOutput, JobStatus, QueueItem, ViewMode};

use super::theme;

#[allow(clippy::type_complexity)]
pub const SCENES: &[(&str, fn(&mut AppState))] = &[
    ("empty", scene_empty),
    ("smart-png", scene_smart_png),
    ("smart-heic", scene_smart_heic),
    ("studio-split", scene_studio_split),
    ("tune-open", scene_tune_open),
    ("batch-queue", scene_batch_queue),
    ("error", scene_error),
];

fn ensure_scene_cache(s: &mut AppState) -> &ImageCache {
    if s.images.is_none() {
        let cache = ImageCache::new(Arc::new(|| {}));
        s.checkerboard = Some(theme::make_checkerboard(&cache));
        s.images = Some(cache);
    }
    s.images.as_ref().expect("initialized")
}

fn scene_empty(s: &mut AppState) {
    s.toolchain = Toolchain::synthetic();
    s.tune_open = false;
    s.more_formats_open = false;
    let _ = ensure_scene_cache(s);
    s.queue.clear();
}

fn scene_smart_png(s: &mut AppState) {
    s.toolchain = Toolchain::synthetic();
    s.tune_open = false;
    s.more_formats_open = false;
    let before = {
        let cache = ensure_scene_cache(s);
        theme::make_sample_image(cache, 640, 420, false)
    };
    s.queue = vec![QueueItem {
        id: ItemId::new(1).expect("non-zero"),
        source_path: PathBuf::from("/Users/studio/hero-banner.png"),
        display_name: Box::from("hero-banner.png"),
        probe: Some(MediaProbe {
            width: 2400,
            height: 1575,
            codec: Box::from("png"),
            pix_fmt: Box::from("rgba"),
            file_bytes: 1_842_000,
        }),
        source_bytes: 1_842_000,
        source_image: Some(before),
        status: JobStatus::Ready,
    }];
    s.selected = 0;
    s.user_chose_format = false;
    s.apply_smart_default_for_selected();
}

fn scene_smart_heic(s: &mut AppState) {
    s.toolchain = Toolchain::synthetic();
    s.tune_open = false;
    s.more_formats_open = false;
    let before = {
        let cache = ensure_scene_cache(s);
        theme::make_sample_image(cache, 640, 480, false)
    };
    s.queue = vec![QueueItem {
        id: ItemId::new(1).expect("non-zero"),
        source_path: PathBuf::from("/Users/studio/IMG_4821.HEIC"),
        display_name: Box::from("IMG_4821.HEIC"),
        probe: Some(MediaProbe {
            width: 4032,
            height: 3024,
            codec: Box::from("hevc"),
            pix_fmt: Box::from("yuv420p"),
            file_bytes: 2_380_000,
        }),
        source_bytes: 2_380_000,
        source_image: Some(before),
        status: JobStatus::Ready,
    }];
    s.selected = 0;
    s.user_chose_format = false;
    s.apply_smart_default_for_selected();
}

fn scene_studio_split(s: &mut AppState) {
    s.toolchain = Toolchain::synthetic();
    s.tune_open = false;
    s.more_formats_open = false;
    let (before, after) = {
        let cache = ensure_scene_cache(s);
        (
            theme::make_sample_image(cache, 640, 420, false),
            theme::make_sample_image(cache, 640, 420, true),
        )
    };
    let done_settings = ConvertSettings {
        format: OutputFormat::WebP,
        quality: 82,
        ..Default::default()
    };
    s.settings = done_settings.clone();
    s.view_mode = ViewMode::Split;
    s.split_ratio = 0.50;
    s.queue = vec![QueueItem {
        id: ItemId::new(1).expect("non-zero"),
        source_path: PathBuf::from("/Users/studio/hero-banner.png"),
        display_name: Box::from("hero-banner.png"),
        probe: Some(MediaProbe {
            width: 2400,
            height: 1575,
            codec: Box::from("png"),
            pix_fmt: Box::from("rgba"),
            file_bytes: 1_842_000,
        }),
        source_bytes: 1_842_000,
        source_image: Some(before),
        status: JobStatus::Done(Box::new(ConvertedOutput {
            file: ConvertedFile {
                path: PathBuf::from("/Users/studio/hero-banner.webp"),
                format: OutputFormat::WebP,
                settings: done_settings,
                width: Some(2400),
                height: Some(1575),
                file_bytes: 294_000,
                duration_ms: 142,
                temp_preview_path: None,
            },
            preview_image: Some(after),
        })),
    }];
    s.selected = 0;
}

fn scene_tune_open(s: &mut AppState) {
    scene_smart_png(s);
    s.tune_open = true;
    s.settings.format = OutputFormat::Avif;
    s.settings.resize_mode = ResizeMode::Fill;
    s.set_dimension_inputs(Some(1080), Some(1080));
}

fn scene_batch_queue(s: &mut AppState) {
    scene_studio_split(s);
    let (img2, img3) = {
        let cache = ensure_scene_cache(s);
        (
            theme::make_sample_image(cache, 480, 320, false),
            theme::make_sample_image(cache, 480, 320, true),
        )
    };
    s.queue.push(QueueItem {
        id: ItemId::new(2).expect("non-zero"),
        source_path: PathBuf::from("/Users/studio/product-shot-02.jpg"),
        display_name: Box::from("product-shot-02.jpg"),
        probe: Some(MediaProbe {
            width: 1920,
            height: 1280,
            codec: Box::from("mjpeg"),
            pix_fmt: Box::from("yuvj420p"),
            file_bytes: 742_000,
        }),
        source_bytes: 742_000,
        source_image: Some(img2),
        status: JobStatus::Ready,
    });
    s.queue.push(QueueItem {
        id: ItemId::new(3).expect("non-zero"),
        source_path: PathBuf::from("/Users/studio/icon-sheet.png"),
        display_name: Box::from("icon-sheet.png"),
        probe: Some(MediaProbe {
            width: 1024,
            height: 1024,
            codec: Box::from("png"),
            pix_fmt: Box::from("rgba"),
            file_bytes: 412_000,
        }),
        source_bytes: 412_000,
        source_image: Some(img3),
        status: JobStatus::Ready,
    });
}

fn scene_error(s: &mut AppState) {
    scene_smart_png(s);
    if let Some(first) = s.queue.first_mut() {
        first.status = JobStatus::Failed("Fill mode requires both width and height".into());
    }
}
