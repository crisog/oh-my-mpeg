//! Bounded background worker pool decoupled from any UI runtime via `mpsc` + a generic `wake`
//! callback, with automatic thread shutdown on `Drop`.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Instant;

use crate::format::{detect_media_kind, resolve_output_path_with};
use crate::plan::build_plan_for;
use crate::toolchain::{Toolchain, run_ffprobe};
use crate::types::{ConvertSettings, ItemId, MediaKind, MediaProbe, OutputCategory, OutputFormat};

const MAX_WORKERS: usize = 4;
const MAX_PENDING_JOBS: usize = 512;

#[derive(Clone, Debug)]
pub struct ConvertedFile {
    pub path: PathBuf,
    pub format: OutputFormat,
    pub settings: ConvertSettings,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub file_bytes: u64,
    pub duration_ms: u64,
    /// Actual number of extracted frames when `format == OutputFormat::Frames`.
    pub frame_count: Option<u32>,
    /// Temporary PNG preview path for formats like TIFF/QOI/MP4/WebM/VideoGif.
    pub temp_preview_path: Option<PathBuf>,
}

pub enum WorkJob {
    Probe {
        item_id: ItemId,
        path: PathBuf,
    },
    Convert {
        item_id: ItemId,
        source_path: PathBuf,
        has_audio: Option<bool>,
        settings: ConvertSettings,
    },
}

pub enum WorkerEvent {
    Probed {
        item_id: ItemId,
        probe: Option<MediaProbe>,
        fallback_preview_png: Option<PathBuf>,
    },
    Converted {
        item_id: ItemId,
        result: Result<Box<ConvertedFile>, String>,
    },
}

struct QueueInner {
    jobs: VecDeque<WorkJob>,
    shutdown: bool,
}

/// Owned handle to the background worker pool; signals shutdown automatically when dropped.
pub struct WorkerPool {
    queue: Arc<(Mutex<QueueInner>, Condvar)>,
}

impl WorkerPool {
    pub fn spawn<W>(
        toolchain: Toolchain,
        events: mpsc::Sender<WorkerEvent>,
        wake: W,
    ) -> Self
    where
        W: Fn() + Send + Sync + 'static,
    {
        let queue = Arc::new((
            Mutex::new(QueueInner {
                jobs: VecDeque::new(),
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);

        let n_workers = thread::available_parallelism()
            .map(|n| n.get().clamp(2, MAX_WORKERS))
            .unwrap_or(2);

        for idx in 0..n_workers {
            let q = Arc::clone(&queue);
            let tc = toolchain.clone();
            let tx = events.clone();
            let w = Arc::clone(&wake);
            thread::Builder::new()
                .name(format!("ohmympeg-worker-{idx}"))
                .spawn(move || worker_loop(q, tc, tx, w))
                .expect("failed to spawn ohmympeg worker thread");
        }

        Self { queue }
    }

    pub fn enqueue(&self, job: WorkJob) -> bool {
        let (lock, cv) = &*self.queue;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if guard.shutdown || guard.jobs.len() >= MAX_PENDING_JOBS {
            return false;
        }
        guard.jobs.push_back(job);
        cv.notify_one();
        true
    }

    pub fn shutdown(&self) {
        let (lock, cv) = &*self.queue;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.shutdown = true;
        guard.jobs.clear();
        cv.notify_all();
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn worker_loop(
    queue: Arc<(Mutex<QueueInner>, Condvar)>,
    toolchain: Toolchain,
    events: mpsc::Sender<WorkerEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
) {
    let (lock, cv) = &*queue;
    loop {
        let job = {
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            while guard.jobs.is_empty() && !guard.shutdown {
                guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
            if guard.shutdown {
                return;
            }
            guard.jobs.pop_front()
        };

        let Some(job) = job else { continue };
        let event = match job {
            WorkJob::Probe { item_id, path } => {
                let probe = run_ffprobe(&toolchain, &path);
                let fallback_preview_png = if !is_native_preview_ext(&path) {
                    let seek_secs = video_poster_seek_secs(&path, probe.as_ref());
                    render_preview_png(&toolchain, &path, item_id, "src", seek_secs)
                } else {
                    None
                };
                WorkerEvent::Probed {
                    item_id,
                    probe,
                    fallback_preview_png,
                }
            }
            WorkJob::Convert {
                item_id,
                source_path,
                has_audio,
                settings,
            } => {
                let result = execute_conversion_for(
                    &toolchain,
                    item_id,
                    &source_path,
                    has_audio,
                    &settings,
                )
                .map(Box::new);
                WorkerEvent::Converted { item_id, result }
            }
        };

        if events.send(event).is_err() {
            return;
        }
        wake();
    }
}

/// Runs a planned conversion synchronously on a worker thread, writing atomically via a staging
/// file and cleaning up all intermediate files and directories on both success and failure.
pub fn execute_conversion(
    toolchain: &Toolchain,
    item_id: ItemId,
    source_path: &Path,
    settings: &ConvertSettings,
) -> Result<ConvertedFile, String> {
    let has_audio = if settings.format.source_media_kind().is_video() {
        run_ffprobe(toolchain, source_path).map(|p| p.has_audio)
    } else {
        None
    };
    execute_conversion_for(toolchain, item_id, source_path, has_audio, settings)
}

fn execute_conversion_for(
    toolchain: &Toolchain,
    item_id: ItemId,
    source_path: &Path,
    has_audio: Option<bool>,
    settings: &ConvertSettings,
) -> Result<ConvertedFile, String> {
    let start = Instant::now();
    let final_output = resolve_output_path_with(
        source_path,
        settings.format,
        settings.archive_format,
        settings.output_dir.as_deref(),
    );
    if let Some(parent) = final_output.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create output folder: {e}"))?;
    }

    let resolved_has_audio = match (has_audio, settings.format.source_media_kind()) {
        (Some(v), _) => Some(v),
        (None, MediaKind::Video) => run_ffprobe(toolchain, source_path).map(|p| p.has_audio),
        (None, MediaKind::Image) => None,
    };

    let plan = build_plan_for(
        toolchain,
        source_path,
        &final_output,
        settings,
        resolved_has_audio,
    )
    .map_err(|e| e.to_string())?;

    for dir in &plan.prepare_dirs {
        if let Err(err) = fs::create_dir_all(dir) {
            cleanup_temp_artifacts(&plan.temp_files, &plan.temp_dirs);
            return Err(format!("Failed to prepare temporary directory: {err}"));
        }
    }

    let mut step_err = None;
    for step in &plan.steps {
        let mut cmd = Command::new(&step.program);
        cmd.args(&step.args);
        if let Some(cwd) = &step.cwd {
            cmd.current_dir(cwd);
        }
        for (k, v) in &step.env {
            cmd.env(k, v);
        }
        match cmd.output() {
            Ok(out) if out.status.success() => {}
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                let msg = if stderr.is_empty() {
                    format!(
                        "{} exited with status {}",
                        step.program.display(),
                        out.status
                    )
                } else {
                    stderr
                };
                step_err = Some(msg);
                break;
            }
            Err(err) => {
                step_err = Some(format!("Failed to launch {}: {err}", step.program.display()));
                break;
            }
        }
    }

    let frame_count = if step_err.is_none() && settings.format == OutputFormat::Frames {
        plan.prepare_dirs.first().and_then(|dir| {
            let count = fs::read_dir(dir)
                .ok()?
                .filter_map(Result::ok)
                .filter(|e| e.path().is_file())
                .count();
            u32::try_from(count).ok().filter(|&n| n > 0)
        })
    } else {
        None
    };

    cleanup_temp_artifacts(&plan.temp_files, &plan.temp_dirs);

    if let Some(err) = step_err {
        let _ = fs::remove_file(&plan.staging_output);
        return Err(err);
    }

    fs::rename(&plan.staging_output, &plan.final_output).map_err(|e| {
        let _ = fs::remove_file(&plan.staging_output);
        format!("Failed to finalize output file: {e}")
    })?;

    let file_bytes = fs::metadata(&plan.final_output)
        .map(|m| m.len())
        .unwrap_or(0);

    let out_probe = if settings.format.category() == OutputCategory::Frames {
        None
    } else {
        run_ffprobe(toolchain, &plan.final_output)
    };

    let temp_preview_path = if settings.format.produces_visual_preview()
        && !settings.format.native_preview_supported()
    {
        let seek = if settings.format.category() == OutputCategory::Video {
            video_poster_seek_secs(&plan.final_output, out_probe.as_ref())
        } else {
            None
        };
        render_preview_png(toolchain, &plan.final_output, item_id, "out", seek)
    } else {
        None
    };

    Ok(ConvertedFile {
        path: plan.final_output,
        format: settings.format,
        settings: settings.clone(),
        width: out_probe.as_ref().map(|p| p.width).filter(|&w| w > 0),
        height: out_probe.as_ref().map(|p| p.height).filter(|&h| h > 0),
        file_bytes,
        duration_ms: start.elapsed().as_millis() as u64,
        frame_count,
        temp_preview_path,
    })
}

fn cleanup_temp_artifacts(files: &[PathBuf], dirs: &[PathBuf]) {
    for tmp in files {
        let _ = fs::remove_file(tmp);
    }
    for dir in dirs {
        let _ = fs::remove_dir_all(dir);
    }
}

fn video_poster_seek_secs(path: &Path, probe: Option<&MediaProbe>) -> Option<f64> {
    if detect_media_kind(path) != Some(MediaKind::Video) {
        return None;
    }
    let ms = probe.and_then(|p| p.duration_ms)?;
    if ms < 500 {
        return None;
    }
    Some(((ms as f64 / 1_000.0) * 0.15).min(1.0))
}

fn is_native_preview_ext(path: &Path) -> bool {
    path.extension().and_then(|s| s.to_str()).is_some_and(|ext| {
        ["png", "jpg", "jpeg", "webp", "avif", "gif", "bmp", "ico"]
            .iter()
            .any(|e| ext.eq_ignore_ascii_case(e))
    })
}

fn render_preview_png(
    toolchain: &Toolchain,
    source: &Path,
    item_id: ItemId,
    tag: &str,
    seek_secs: Option<f64>,
) -> Option<PathBuf> {
    let ffmpeg = toolchain.ffmpeg.as_ref()?;
    let preview_path = std::env::temp_dir().join(format!(
        "ohmympeg-preview-{}-{}-{tag}.png",
        std::process::id(),
        item_id.get(),
    ));

    let try_extract = |seek: Option<f64>| -> bool {
        let mut cmd = Command::new(ffmpeg);
        cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);
        if let Some(s) = seek {
            cmd.args(["-ss", &format!("{s:.3}")]);
        }
        cmd.arg("-i")
            .arg(source)
            .args(["-frames:v", "1", "-update", "1", "-compression_level", "1"])
            .arg(&preview_path);
        cmd.output()
            .ok()
            .is_some_and(|out| out.status.success() && preview_path.is_file())
    };

    if try_extract(seek_secs) || (seek_secs.is_some() && try_extract(None)) {
        Some(preview_path)
    } else {
        let _ = fs::remove_file(&preview_path);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ArchiveFormat, AudioChannels, FrameImageFormat, ResizeMode, Rotation};

    #[test]
    fn converts_odd_dimension_png_across_all_supported_local_formats() {
        let tc = Toolchain::discover();
        let Some(ffmpeg) = tc.ffmpeg.as_ref() else {
            eprintln!("skipping real ffmpeg test: ffmpeg not installed");
            return;
        };

        let dir = std::env::temp_dir().join(format!("ohmympeg-e2e-img-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let src = dir.join("odd-input.png");
        let generated = Command::new(ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=127x93:duration=1",
                "-frames:v",
                "1",
                "-update",
                "1",
            ])
            .arg(&src)
            .output()
            .expect("generate test png");
        assert!(generated.status.success(), "failed to generate test png");

        let probe = run_ffprobe(&tc, &src).expect("ffprobe generated png");
        assert_eq!((probe.width, probe.height), (127, 93));

        let id = ItemId::new(1).expect("non-zero");
        for fmt in OutputFormat::IMAGE_ALL {
            if !tc.supports(fmt) {
                continue;
            }
            let out_dir = dir.join(fmt.extension());
            let settings = ConvertSettings {
                format: fmt,
                quality: 80,
                resize_mode: if fmt == OutputFormat::Jpg {
                    ResizeMode::Fit
                } else {
                    ResizeMode::Original
                },
                target_width: if fmt == OutputFormat::Jpg {
                    Some(96)
                } else {
                    None
                },
                rotation: if fmt == OutputFormat::Png {
                    Rotation::Deg90
                } else {
                    Rotation::Deg0
                },
                output_dir: Some(out_dir),
                ..Default::default()
            };
            let converted = execute_conversion(&tc, id, &src, &settings)
                .unwrap_or_else(|e| panic!("{} conversion failed: {e}", fmt.label()));
            assert!(converted.path.is_file(), "{} output missing", fmt.label());
            assert!(converted.file_bytes > 0, "{} output empty", fmt.label());

            if fmt == OutputFormat::Jpg {
                assert_eq!(converted.width, Some(96));
            }
            if fmt == OutputFormat::Png {
                assert_eq!((converted.width, converted.height), (Some(93), Some(127)));
            }
            if fmt == OutputFormat::Avif {
                assert_eq!((converted.width, converted.height), (Some(126), Some(92)));
            }
            if let Some(tmp) = &converted.temp_preview_path {
                assert!(tmp.is_file());
                let _ = fs::remove_file(tmp);
            }
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn converts_odd_dimension_video_across_mp4_webm_gif_audio_and_frame_archives() {
        let tc = Toolchain::discover();
        let Some(ffmpeg) = tc.ffmpeg.as_ref() else {
            eprintln!("skipping real video test: ffmpeg not installed");
            return;
        };

        let dir = std::env::temp_dir().join(format!("ohmympeg-e2e-vid-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Generate a real 2-second odd-dimension (127x93) RGB QuickTime MOV with stereo audio.
        let src_mov = dir.join("clip.mov");
        let gen_mov = Command::new(ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=127x93:duration=2:rate=24",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=2",
                "-c:v",
                "png",
                "-c:a",
                "pcm_s16le",
                "-ac",
                "2",
            ])
            .arg(&src_mov)
            .output()
            .expect("generate test mov");
        assert!(
            gen_mov.status.success(),
            "failed to generate test mov: {}",
            String::from_utf8_lossy(&gen_mov.stderr)
        );

        let mov_probe = run_ffprobe(&tc, &src_mov).expect("ffprobe mov");
        assert_eq!((mov_probe.width, mov_probe.height), (127, 93));
        assert!(mov_probe.has_audio);
        assert_eq!(mov_probe.audio_channels, Some(2));
        assert!(mov_probe.duration_ms.unwrap_or(0) >= 1_800);

        // Generate a silent MP4 (no audio track) to verify fail-fast audio extraction guard.
        let silent_mp4 = dir.join("silent.mp4");
        let gen_silent = Command::new(ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=128x96:duration=1:rate=15",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-an",
            ])
            .arg(&silent_mp4)
            .output()
            .expect("generate silent mp4");
        assert!(gen_silent.status.success(), "failed to generate silent mp4");

        let id = ItemId::new(2).expect("non-zero");

        // 1. MOV -> MP4 (odd dimensions rounded to 126x92, stereo audio preserved, preview frame).
        let mp4 = execute_conversion(
            &tc,
            id,
            &src_mov,
            &ConvertSettings {
                format: OutputFormat::Mp4,
                quality: 80,
                output_dir: Some(dir.join("mp4")),
                ..Default::default()
            },
        )
        .expect("mp4 conversion");
        assert_eq!((mp4.width, mp4.height), (Some(126), Some(92)));
        assert!(mp4.file_bytes > 0);
        let mp4_probe = run_ffprobe(&tc, &mp4.path).expect("probe mp4");
        assert!(mp4_probe.has_audio);
        if let Some(tmp) = &mp4.temp_preview_path {
            assert!(tmp.is_file());
            let _ = fs::remove_file(tmp);
        }

        // 2. MOV -> WebM.
        if tc.supports(OutputFormat::WebM) {
            let webm = execute_conversion(
                &tc,
                id,
                &src_mov,
                &ConvertSettings {
                    format: OutputFormat::WebM,
                    quality: 75,
                    output_dir: Some(dir.join("webm")),
                    ..Default::default()
                },
            )
            .expect("webm conversion");
            assert_eq!((webm.width, webm.height), (Some(126), Some(92)));
            assert!(webm.file_bytes > 0);
            if let Some(tmp) = &webm.temp_preview_path {
                let _ = fs::remove_file(tmp);
            }
        }

        // 3. MOV -> Animated GIF at 8 fps.
        let gif = execute_conversion(
            &tc,
            id,
            &src_mov,
            &ConvertSettings {
                format: OutputFormat::VideoGif,
                gif_fps: 8,
                output_dir: Some(dir.join("gif")),
                ..Default::default()
            },
        )
        .expect("animated gif conversion");
        assert!(gif.path.is_file() && gif.file_bytes > 0);
        if let Some(tmp) = &gif.temp_preview_path {
            let _ = fs::remove_file(tmp);
        }

        // 4. Audio extraction: MP3 stereo vs mono, M4A, WAV mono, FLAC stereo.
        let mp3_stereo = execute_conversion(
            &tc,
            id,
            &src_mov,
            &ConvertSettings {
                format: OutputFormat::Mp3,
                audio_channels: AudioChannels::Stereo,
                audio_bitrate_kbps: 192,
                output_dir: Some(dir.join("mp3-stereo")),
                ..Default::default()
            },
        )
        .expect("mp3 stereo");
        assert_eq!(
            run_ffprobe(&tc, &mp3_stereo.path).and_then(|p| p.audio_channels),
            Some(2)
        );

        let mp3_mono = execute_conversion(
            &tc,
            id,
            &src_mov,
            &ConvertSettings {
                format: OutputFormat::Mp3,
                audio_channels: AudioChannels::Mono,
                audio_bitrate_kbps: 128,
                output_dir: Some(dir.join("mp3-mono")),
                ..Default::default()
            },
        )
        .expect("mp3 mono");
        assert_eq!(
            run_ffprobe(&tc, &mp3_mono.path).and_then(|p| p.audio_channels),
            Some(1)
        );

        for (fmt, ch, tag) in [
            (OutputFormat::M4a, AudioChannels::Stereo, "m4a"),
            (OutputFormat::Wav, AudioChannels::Mono, "wav"),
            (OutputFormat::Flac, AudioChannels::Stereo, "flac"),
        ] {
            if !tc.supports(fmt) {
                continue;
            }
            let out = execute_conversion(
                &tc,
                id,
                &src_mov,
                &ConvertSettings {
                    format: fmt,
                    audio_channels: ch,
                    output_dir: Some(dir.join(tag)),
                    ..Default::default()
                },
            )
            .unwrap_or_else(|e| panic!("{} extract failed: {e}", fmt.label()));
            assert!(out.path.is_file() && out.file_bytes > 0);
            assert_eq!(
                run_ffprobe(&tc, &out.path).and_then(|p| p.audio_channels),
                Some(ch.count())
            );
        }

        // 5. Silent video rejects audio extraction cleanly, succeeds for MP4.
        let silent_audio_err = execute_conversion(
            &tc,
            id,
            &silent_mp4,
            &ConvertSettings {
                format: OutputFormat::Mp3,
                output_dir: Some(dir.join("silent-err")),
                ..Default::default()
            },
        )
        .expect_err("silent audio extract must fail");
        assert!(
            silent_audio_err.contains("no audio track"),
            "unexpected error: {silent_audio_err}"
        );

        let silent_reencode = execute_conversion(
            &tc,
            id,
            &silent_mp4,
            &ConvertSettings {
                format: OutputFormat::Mp4,
                output_dir: Some(dir.join("silent-mp4")),
                ..Default::default()
            },
        )
        .expect("silent mp4 re-encode");
        assert!(silent_reencode.path.is_file());
        if let Some(tmp) = &silent_reencode.temp_preview_path {
            let _ = fs::remove_file(tmp);
        }

        // 6. Frame extraction at 2 fps compressed as ZIP (PNG) and GZIP .tar.gz (JPG).
        if tc.supports_archive(ArchiveFormat::Zip) {
            let frames_zip = execute_conversion(
                &tc,
                id,
                &src_mov,
                &ConvertSettings {
                    format: OutputFormat::Frames,
                    frame_fps_x100: 200,
                    frame_format: FrameImageFormat::Png,
                    archive_format: ArchiveFormat::Zip,
                    output_dir: Some(dir.join("frames-zip")),
                    ..Default::default()
                },
            )
            .expect("frames zip");
            assert!(frames_zip.path.ends_with("clip-frames.zip"));
            assert!(frames_zip.frame_count.unwrap_or(0) >= 3);
            let listing = Command::new("unzip")
                .args(["-l"])
                .arg(&frames_zip.path)
                .output()
                .expect("unzip -l");
            assert!(listing.status.success());
            let list_text = String::from_utf8_lossy(&listing.stdout);
            assert!(list_text.contains("clip-frames/frame_0001.png"), "{list_text}");
        }

        if tc.supports_archive(ArchiveFormat::TarGz) {
            let frames_gz = execute_conversion(
                &tc,
                id,
                &src_mov,
                &ConvertSettings {
                    format: OutputFormat::Frames,
                    frame_fps_x100: 200,
                    frame_format: FrameImageFormat::Jpg,
                    archive_format: ArchiveFormat::TarGz,
                    output_dir: Some(dir.join("frames-gz")),
                    ..Default::default()
                },
            )
            .expect("frames tar.gz");
            assert!(frames_gz.path.ends_with("clip-frames.tar.gz"));
            assert!(frames_gz.frame_count.unwrap_or(0) >= 3);
            let listing = Command::new("tar")
                .args(["-tzf"])
                .arg(&frames_gz.path)
                .output()
                .expect("tar -tzf");
            assert!(listing.status.success());
            let list_text = String::from_utf8_lossy(&listing.stdout);
            assert!(list_text.contains("clip-frames/frame_0001.jpg"), "{list_text}");
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
