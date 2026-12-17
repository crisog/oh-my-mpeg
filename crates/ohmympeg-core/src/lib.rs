//! Pure domain types, `ffmpeg`/`ffprobe`/`cwebp` discovery, conversion planning, smart format
//! suggestions, pre-conversion size estimation, and a bounded background worker pool.
//!
//! This crate has zero UI dependencies and compiles against `std` alone.

pub mod format;
pub mod plan;
pub mod suggest;
pub mod toolchain;
pub mod types;
pub mod worker;

pub use format::{format_bytes, format_size_delta, is_supported_image_path, resolve_output_path};
pub use plan::{
    CommandStep, ConversionPlan, PlanError, avif_quality_to_crf, build_plan, build_video_filters,
    format_cli_preview, jpg_quality_to_qscale, png_quality_to_compression,
};
pub use suggest::{
    FormatSuggestion, InputProfile, SizeEstimate, SourceKind, detect_source_kind,
    estimate_for_format, estimate_output, format_estimate_delta, pix_fmt_has_alpha,
    predict_output_dimensions, smart_suggestions,
};
pub use toolchain::{AvifEncoder, Toolchain, WebpBackend, parse_ffprobe_output, run_ffprobe};
pub use types::{
    ConvertSettings, ItemId, MAX_DIMENSION_PX, MAX_QUEUE_ITEMS, MediaProbe, OutputFormat,
    ResizeMode, Rotation, parse_dimension,
};
pub use worker::{ConvertedFile, WorkJob, WorkerEvent, WorkerPool, execute_conversion};
