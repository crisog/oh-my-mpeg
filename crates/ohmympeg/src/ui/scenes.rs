//! Deterministic headless UI scenes for `--snap`, `--tree`, and `--script`.

use std::path::PathBuf;
use std::sync::Arc;

use ohmympeg_core::{
    ArchiveFormat, AudioChannels, ConvertSettings, ConvertedFile, FrameImageFormat, ItemId,
    MediaKind, MediaProbe, OutputFormat, ResizeMode, Toolchain,
};
use rune::ImageCache;

use crate::state::{
    AppState, ConvertedOutput, JobStatus, QueueItem, ViewMode, spawn_video_player,
};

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
    ("video-mov", scene_video_mov),
    ("video-audio", scene_video_audio),
    ("video-frames", scene_video_frames),
    ("video-split", scene_video_split),
    ("video-side", scene_video_side),
];

fn image_probe(w: u32, h: u32, codec: &str, pix_fmt: &str, file_bytes: u64) -> MediaProbe {
    MediaProbe {
        width: w,
        height: h,
        codec: Box::from(codec),
        pix_fmt: Box::from(pix_fmt),
        file_bytes,
        duration_ms: None,
        fps_x100: None,
        has_audio: false,
        audio_channels: None,
        audio_codec: None,
    }
}

fn sample_video_probe() -> MediaProbe {
    MediaProbe {
        width: 1920,
        height: 1080,
        codec: Box::from("hevc"),
        pix_fmt: Box::from("yuv420p"),
        file_bytes: 24_800_000,
        duration_ms: Some(12_000),
        fps_x100: Some(3000),
        has_audio: true,
        audio_channels: Some(2),
        audio_codec: Some(Box::from("aac")),
    }
}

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
        media_kind: MediaKind::Image,
        source_path: PathBuf::from("/Users/studio/hero-banner.png"),
        display_name: Box::from("hero-banner.png"),
        probe: Some(image_probe(2400, 1575, "png", "rgba", 1_842_000)),
        source_bytes: 1_842_000,
        source_image: Some(before),
        source_player: None,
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
        media_kind: MediaKind::Image,
        source_path: PathBuf::from("/Users/studio/IMG_4821.HEIC"),
        display_name: Box::from("IMG_4821.HEIC"),
        probe: Some(image_probe(4032, 3024, "hevc", "yuv420p", 2_380_000)),
        source_bytes: 2_380_000,
        source_image: Some(before),
        source_player: None,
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
        media_kind: MediaKind::Image,
        source_path: PathBuf::from("/Users/studio/hero-banner.png"),
        display_name: Box::from("hero-banner.png"),
        probe: Some(image_probe(2400, 1575, "png", "rgba", 1_842_000)),
        source_bytes: 1_842_000,
        source_image: Some(before),
        source_player: None,
        status: JobStatus::Done(Box::new(ConvertedOutput {
            file: ConvertedFile {
                path: PathBuf::from("/Users/studio/hero-banner.webp"),
                format: OutputFormat::WebP,
                settings: done_settings,
                width: Some(2400),
                height: Some(1575),
                file_bytes: 294_000,
                duration_ms: 142,
                frame_count: None,
                temp_preview_path: None,
            },
            preview_image: Some(after),
            output_player: None,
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
        media_kind: MediaKind::Image,
        source_path: PathBuf::from("/Users/studio/product-shot-02.jpg"),
        display_name: Box::from("product-shot-02.jpg"),
        probe: Some(image_probe(1920, 1280, "mjpeg", "yuvj420p", 742_000)),
        source_bytes: 742_000,
        source_image: Some(img2),
        source_player: None,
        status: JobStatus::Ready,
    });
    s.queue.push(QueueItem {
        id: ItemId::new(3).expect("non-zero"),
        media_kind: MediaKind::Image,
        source_path: PathBuf::from("/Users/studio/icon-sheet.png"),
        display_name: Box::from("icon-sheet.png"),
        probe: Some(image_probe(1024, 1024, "png", "rgba", 412_000)),
        source_bytes: 412_000,
        source_image: Some(img3),
        source_player: None,
        status: JobStatus::Ready,
    });
}

fn scene_error(s: &mut AppState) {
    scene_smart_png(s);
    if let Some(first) = s.queue.first_mut() {
        first.status = JobStatus::Failed("Fill mode requires both width and height".into());
    }
}

fn scene_video_mov(s: &mut AppState) {
    s.toolchain = Toolchain::synthetic();
    s.tune_open = false;
    s.more_formats_open = false;
    let poster = {
        let cache = ensure_scene_cache(s);
        theme::make_sample_video_poster(cache, 640, 360, false)
    };
    s.queue = vec![QueueItem {
        id: ItemId::new(10).expect("non-zero"),
        media_kind: MediaKind::Video,
        source_path: PathBuf::from("/Users/studio/launch-demo.mov"),
        display_name: Box::from("launch-demo.mov"),
        probe: Some(sample_video_probe()),
        source_bytes: 24_800_000,
        source_image: Some(poster),
        source_player: None,
        status: JobStatus::Ready,
    }];
    s.selected = 0;
    s.user_chose_format = false;
    s.apply_smart_default_for_selected();
}

fn scene_video_audio(s: &mut AppState) {
    scene_video_mov(s);
    s.settings.format = OutputFormat::Mp3;
    s.settings.audio_channels = AudioChannels::Mono;
    s.settings.audio_bitrate_kbps = 192;
    s.tune_open = true;
}

fn scene_video_frames(s: &mut AppState) {
    scene_video_mov(s);
    s.settings.format = OutputFormat::Frames;
    s.settings.frame_format = FrameImageFormat::Png;
    s.settings.archive_format = ArchiveFormat::TarGz;
    s.set_fps_input(200);
    s.tune_open = true;
}

fn populate_converted_video(s: &mut AppState, mode: ViewMode) {
    scene_video_mov(s);
    let after = {
        let cache = ensure_scene_cache(s);
        theme::make_sample_video_poster(cache, 640, 360, true)
    };
    let done_settings = ConvertSettings {
        format: OutputFormat::Mp4,
        quality: 82,
        ..Default::default()
    };
    s.settings = done_settings.clone();
    s.view_mode = mode;
    s.split_ratio = 0.50;

    // Optional real-clip override for headless dual-Player playback verification via env vars.
    let real_src = std::env::var_os("OHMYMPEG_SCENE_VIDEO_BEFORE").map(PathBuf::from);
    let real_out = std::env::var_os("OHMYMPEG_SCENE_VIDEO_AFTER").map(PathBuf::from);
    let src_player = real_src
        .as_deref()
        .and_then(|p| spawn_video_player(p, s.waker.as_ref(), true));
    let out_player = real_out
        .as_deref()
        .and_then(|p| spawn_video_player(p, s.waker.as_ref(), true));

    if let Some(first) = s.queue.first_mut() {
        first.source_player = src_player;
        first.status = JobStatus::Done(Box::new(ConvertedOutput {
            file: ConvertedFile {
                path: real_out.unwrap_or_else(|| PathBuf::from("/Users/studio/launch-demo.mp4")),
                format: OutputFormat::Mp4,
                settings: done_settings,
                width: Some(1920),
                height: Some(1080),
                file_bytes: 4_920_000,
                duration_ms: 1_240,
                frame_count: None,
                temp_preview_path: None,
            },
            preview_image: Some(after),
            output_player: out_player,
        }));
    }
}

fn scene_video_split(s: &mut AppState) {
    populate_converted_video(s, ViewMode::Split);
}

fn scene_video_side(s: &mut AppState) {
    populate_converted_video(s, ViewMode::SideBySide);
}
