//! Pure domain types, `ffmpeg`/`ffprobe`/`cwebp`/`zip`/`tar` discovery, conversion planning,
//! smart format suggestions, pre-conversion size estimation, and a bounded background worker pool.
//!
//! This crate has zero UI dependencies and compiles against `std` alone.

pub mod format;
pub mod plan;
pub mod suggest;
pub mod toolchain;
pub mod types;
pub mod worker;

pub use format::{
    detect_media_kind, format_bytes, format_duration_ms, format_size_delta,
    is_supported_image_path, is_supported_media_path, is_supported_video_path, resolve_output_path,
    resolve_output_path_with,
};
pub use plan::{
    CommandStep, ConversionPlan, PlanError, avif_quality_to_crf, build_plan, build_plan_for,
    build_video_filters, format_cli_preview, jpg_quality_to_qscale, mp4_quality_to_crf,
    png_quality_to_compression, webm_quality_to_crf,
};
pub use suggest::{
    FormatSuggestion, InputProfile, SizeEstimate, SourceKind, detect_source_kind,
    estimate_for_format, estimate_output, format_estimate_delta, pix_fmt_has_alpha,
    predict_output_dimensions, smart_suggestions,
};
pub use toolchain::{
    AvifEncoder, H264Encoder, Toolchain, WebpBackend, parse_ffprobe_output, run_ffprobe,
};
pub use types::{
    ArchiveFormat, AudioChannels, ConvertSettings, FrameImageFormat, ItemId, MAX_DIMENSION_PX,
    MAX_EXTRACTED_FRAMES, MAX_FPS_X100, MAX_QUEUE_ITEMS, MIN_FPS_X100, MediaKind, MediaProbe,
    OutputCategory, OutputFormat, ResizeMode, Rotation, VideoAudioMode, format_fps_x100,
    parse_dimension, parse_fps_x100,
};
pub use worker::{ConvertedFile, WorkJob, WorkerEvent, WorkerPool, execute_conversion};
