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

use crate::format::resolve_output_path;
use crate::plan::build_plan;
use crate::toolchain::{Toolchain, run_ffprobe};
use crate::types::{ConvertSettings, ItemId, MediaProbe, OutputFormat};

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
    /// Temporary PNG preview path for formats like TIFF/QOI not decoded natively by the UI.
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
                    render_preview_png(&toolchain, &path, item_id, "src")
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
                settings,
            } => {
                let result =
                    execute_conversion(&toolchain, item_id, &source_path, &settings).map(Box::new);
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
/// file and cleaning up all intermediate files on both success and failure.
pub fn execute_conversion(
    toolchain: &Toolchain,
    item_id: ItemId,
    source_path: &Path,
    settings: &ConvertSettings,
) -> Result<ConvertedFile, String> {
    let start = Instant::now();
    let final_output = resolve_output_path(
        source_path,
        settings.format,
        settings.output_dir.as_deref(),
    );
    if let Some(parent) = final_output.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create output folder: {e}"))?;
    }

    let plan = build_plan(toolchain, source_path, &final_output, settings)
        .map_err(|e| e.to_string())?;

    let mut step_err = None;
    for step in &plan.steps {
        let mut cmd = Command::new(&step.program);
        cmd.args(&step.args);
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

    for tmp in &plan.temp_files {
        let _ = fs::remove_file(tmp);
    }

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
    let out_probe = run_ffprobe(toolchain, &plan.final_output);
    let temp_preview_path = if !settings.format.native_preview_supported() {
        render_preview_png(toolchain, &plan.final_output, item_id, "out")
    } else {
        None
    };

    Ok(ConvertedFile {
        path: plan.final_output,
        format: settings.format,
        settings: settings.clone(),
        width: out_probe.as_ref().map(|p| p.width),
        height: out_probe.as_ref().map(|p| p.height),
        file_bytes,
        duration_ms: start.elapsed().as_millis() as u64,
        temp_preview_path,
    })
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
) -> Option<PathBuf> {
    let ffmpeg = toolchain.ffmpeg.as_ref()?;
    let preview_path = std::env::temp_dir().join(format!(
        "ohmympeg-preview-{}-{}-{tag}.png",
        std::process::id(),
        item_id.get(),
    ));
    let out = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(source)
        .args(["-frames:v", "1", "-update", "1", "-compression_level", "1"])
        .arg(&preview_path)
        .output()
        .ok()?;
    if out.status.success() && preview_path.is_file() {
        Some(preview_path)
    } else {
        let _ = fs::remove_file(&preview_path);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ResizeMode, Rotation};

    #[test]
    fn converts_odd_dimension_png_across_all_supported_local_formats() {
        let tc = Toolchain::discover();
        let Some(ffmpeg) = tc.ffmpeg.as_ref() else {
            eprintln!("skipping real ffmpeg test: ffmpeg not installed");
            return;
        };

        let dir = std::env::temp_dir().join(format!("ohmympeg-e2e-{}", std::process::id()));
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
        for fmt in OutputFormat::ALL {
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
}
