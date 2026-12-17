//! Application UI state, single `Command` reducer, worker event draining, and timed feedback.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use ohmympeg_core::{
    ConvertSettings, ConvertedFile, InputProfile, ItemId, MAX_QUEUE_ITEMS, MediaProbe,
    OutputFormat, ResizeMode, Toolchain, WorkJob, WorkerEvent, WorkerPool, is_supported_image_path,
    parse_dimension, smart_suggestions,
};
use rune::{FileDialogOptions, Image, ImageCache, TextEdit, Tx, Waker};

use crate::command::Command;
use crate::ui::theme;

const COPY_FEEDBACK_SECS: f64 = 1.8;

#[derive(Clone, Debug)]
pub struct ConvertedOutput {
    pub file: ConvertedFile,
    pub preview_image: Option<Image>,
}

#[derive(Clone, Debug)]
pub enum JobStatus {
    Ready,
    Converting,
    Done(Box<ConvertedOutput>),
    Failed(String),
}

pub struct QueueItem {
    pub id: ItemId,
    pub source_path: PathBuf,
    pub display_name: Box<str>,
    pub probe: Option<MediaProbe>,
    pub source_bytes: u64,
    pub source_image: Option<Image>,
    pub status: JobStatus,
}

impl QueueItem {
    pub fn converted(&self) -> Option<&ConvertedOutput> {
        match &self.status {
            JobStatus::Done(out) => Some(out),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    Split,
    After,
    Before,
}

impl ViewMode {
    pub const ALL: [Self; 3] = [Self::Split, Self::After, Self::Before];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Split => "Split",
            Self::After => "After",
            Self::Before => "Before",
        }
    }
}

pub struct AppState {
    pub toolchain: Toolchain,
    pub settings: ConvertSettings,
    pub tune_open: bool,
    pub more_formats_open: bool,
    pub user_chose_format: bool,
    pub width_input: TextEdit,
    pub height_input: TextEdit,
    pub queue: Vec<QueueItem>,
    pub selected: usize,
    next_item_raw: u64,
    pub view_mode: ViewMode,
    /// Horizontal split divider fraction `0.06..=0.94` relative to the artwork frame.
    pub split_ratio: f32,
    pub dragging_split: bool,
    pub zoom: f32,
    pub pan: [f32; 2],
    pub drag_pan_start: [f32; 2],
    pub drag_pointer_start: [f32; 2],
    pub stage_rect: [f32; 4],
    /// Exact window-space `[x, y, w, h]` of the centered artwork frame for 1:1 split-wipe tracking.
    pub artwork_rect: [f32; 4],
    pub drop_hover: bool,
    pub dragging_output: bool,
    pub error_toast: Option<String>,
    pub clock_secs: f64,
    pub copied_until: Option<f64>,
    pub initial_files: Vec<PathBuf>,
    pub images: Option<ImageCache>,
    pub checkerboard: Option<Image>,
    pub worker_rx: Option<mpsc::Receiver<WorkerEvent>>,
    pub worker: Option<WorkerPool>,
}

impl AppState {
    pub fn new(toolchain: Toolchain) -> Self {
        let mut settings = ConvertSettings::default();
        if !toolchain.supports(settings.format) {
            settings.format = OutputFormat::ALL
                .into_iter()
                .find(|&f| toolchain.supports(f))
                .unwrap_or(OutputFormat::Jpg);
        }
        Self {
            toolchain,
            settings,
            tune_open: false,
            more_formats_open: false,
            user_chose_format: false,
            width_input: TextEdit::new(""),
            height_input: TextEdit::new(""),
            queue: Vec::new(),
            selected: 0,
            next_item_raw: 1,
            view_mode: ViewMode::Split,
            split_ratio: 0.5,
            dragging_split: false,
            zoom: 1.0,
            pan: [0.0, 0.0],
            drag_pan_start: [0.0, 0.0],
            drag_pointer_start: [0.0, 0.0],
            stage_rect: [0.0, 0.0, 0.0, 0.0],
            artwork_rect: [0.0, 0.0, 0.0, 0.0],
            drop_hover: false,
            dragging_output: false,
            error_toast: None,
            clock_secs: 0.0,
            copied_until: None,
            initial_files: Vec::new(),
            images: None,
            checkerboard: None,
            worker_rx: None,
            worker: None,
        }
    }

    pub fn init_runtime(&mut self, waker: Waker, spawn_worker: bool) {
        if self.images.is_none() {
            let cache = ImageCache::new(waker.clone());
            self.checkerboard = Some(theme::make_checkerboard(&cache));
            self.images = Some(cache);
        }
        if spawn_worker && self.worker.is_none() {
            let (tx, rx) = mpsc::channel();
            let pool = WorkerPool::spawn(self.toolchain.clone(), tx, move || waker());
            self.worker_rx = Some(rx);
            self.worker = Some(pool);
        }
        let pending = std::mem::take(&mut self.initial_files);
        if !pending.is_empty() {
            self.add_paths(&pending);
        }
    }

    pub fn is_cli_copied(&self) -> bool {
        self.copied_until.is_some_and(|until| self.clock_secs < until)
    }

    pub fn current_item(&self) -> Option<&QueueItem> {
        self.queue.get(self.selected)
    }

    pub fn current_profile(&self) -> Option<InputProfile> {
        let item = self.current_item()?;
        Some(InputProfile::from_item(
            &item.source_path,
            item.source_bytes,
            item.probe.as_ref(),
        ))
    }

    pub fn is_any_converting(&self) -> bool {
        self.queue
            .iter()
            .any(|item| matches!(item.status, JobStatus::Converting))
    }

    pub fn sync_dimensions_from_inputs(&mut self) {
        self.settings.target_width = parse_dimension(&self.width_input.text);
        self.settings.target_height = parse_dimension(&self.height_input.text);
    }

    pub fn set_dimension_inputs(&mut self, w: Option<u32>, h: Option<u32>) {
        self.settings.target_width = w;
        self.settings.target_height = h;
        self.width_input = TextEdit::new(w.map_or_else(String::new, |v| v.to_string()));
        self.height_input = TextEdit::new(h.map_or_else(String::new, |v| v.to_string()));
    }

    pub fn apply_smart_default_for_selected(&mut self) {
        if let Some(profile) = self.current_profile()
            && let Some(best) = smart_suggestions(profile, &self.toolchain).first()
        {
            self.settings.format = best.format;
            if !best.format.supports_lossless() {
                self.settings.lossless = false;
            }
        }
    }

    /// Central command reducer shared by all views, toolbar actions, and keyboard shortcuts.
    pub fn apply(&mut self, cmd: Command, tx: &mut Tx) -> bool {
        if cmd.is_instant() {
            tx.instant();
        }
        match cmd {
            Command::OpenDialog => {
                open_files_dialog(tx);
                false
            }
            Command::AddPaths(paths) => {
                self.add_paths(&paths);
                true
            }
            Command::SelectPrev => {
                self.selected > 0 && self.select_item(self.selected - 1)
            }
            Command::SelectNext => {
                self.selected + 1 < self.queue.len() && self.select_item(self.selected + 1)
            }
            Command::RemoveItem(id) => self.remove_item(id),
            Command::ClearQueue => {
                if self.queue.is_empty() {
                    return false;
                }
                self.clear_queue();
                true
            }
            Command::SetFormat(fmt) => {
                self.settings.format = fmt;
                self.user_chose_format = true;
                self.more_formats_open = false;
                if !fmt.supports_lossless() {
                    self.settings.lossless = false;
                }
                true
            }
            Command::SetQuality(q) => {
                self.settings.lossless = false;
                self.settings.quality = q.clamp(1, 100);
                true
            }
            Command::ToggleLossless => {
                self.settings.lossless = !self.settings.lossless;
                true
            }
            Command::SetResizeMode(mode) => {
                self.settings.resize_mode = mode;
                if matches!(mode, ResizeMode::Fit | ResizeMode::Fill | ResizeMode::Force)
                    && self.settings.target_width.is_none()
                    && self.settings.target_height.is_none()
                {
                    if matches!(mode, ResizeMode::Fill | ResizeMode::Force) {
                        self.set_dimension_inputs(Some(1080), Some(1080));
                    } else {
                        self.set_dimension_inputs(Some(1920), None);
                    }
                }
                true
            }
            Command::SetScalePercent(pct) => {
                self.settings.scale_percent = pct.clamp(5, 400);
                true
            }
            Command::RotateCw => {
                self.settings.rotation = self.settings.rotation.next_cw();
                true
            }
            Command::ToggleFlipH => {
                self.settings.flip_h = !self.settings.flip_h;
                true
            }
            Command::ToggleFlipV => {
                self.settings.flip_v = !self.settings.flip_v;
                true
            }
            Command::ToggleStripMetadata => {
                self.settings.strip_metadata = !self.settings.strip_metadata;
                true
            }
            Command::SetOutputDir(dir) => {
                self.settings.output_dir = dir;
                true
            }
            Command::SetViewMode(mode) => {
                if self.view_mode == mode {
                    return false;
                }
                self.view_mode = mode;
                true
            }
            Command::ZoomBy(factor) => {
                self.zoom = (self.zoom * factor).clamp(1.0, 6.0);
                if self.zoom <= 1.01 {
                    self.reset_zoom();
                }
                true
            }
            Command::ResetZoom => {
                if self.zoom <= 1.01 && self.pan == [0.0, 0.0] {
                    return false;
                }
                self.reset_zoom();
                true
            }
            Command::ToggleTune => {
                self.tune_open = !self.tune_open;
                self.more_formats_open = false;
                true
            }
            Command::ToggleMoreFormats => {
                self.more_formats_open = !self.more_formats_open;
                self.tune_open = false;
                true
            }
            Command::ConvertPrimary => {
                if self.queue.is_empty() || self.is_any_converting() {
                    return false;
                }
                if self.queue.len() > 1 {
                    self.convert_all();
                } else {
                    self.convert_current();
                }
                true
            }
            Command::SaveCopyAs => {
                self.save_current_as(tx);
                false
            }
            Command::CopyImage => {
                if let Some(img) = self
                    .current_item()
                    .and_then(QueueItem::converted)
                    .and_then(|o| o.preview_image.clone())
                {
                    tx.copy_image(&img);
                }
                false
            }
            Command::CopyCli(cli) => {
                tx.copy(cli);
                self.copied_until = Some(self.clock_secs + COPY_FEEDBACK_SECS);
                tx.wake_after(Duration::from_secs_f64(COPY_FEEDBACK_SECS));
                true
            }
            Command::RevealOutput(path) => {
                if let Err(err) = tx.reveal_path(&path) {
                    self.error_toast = Some(format!("Could not reveal file: {err}"));
                    return true;
                }
                false
            }
            Command::DismissOverlayOrClear => {
                if self.tune_open {
                    self.tune_open = false;
                    true
                } else if self.more_formats_open {
                    self.more_formats_open = false;
                    true
                } else if self.zoom > 1.01 {
                    tx.instant();
                    self.reset_zoom();
                    true
                } else if !self.queue.is_empty() {
                    self.clear_queue();
                    true
                } else {
                    false
                }
            }
        }
    }

    /// Drains background worker events and advances momentary feedback timers on each frame poll.
    pub fn poll(&mut self, t: f64, tx: &mut Tx) -> bool {
        self.clock_secs = t;
        let mut changed = false;

        let mut events = Vec::new();
        if let Some(rx) = &self.worker_rx {
            while let Ok(ev) = rx.try_recv() {
                events.push(ev);
            }
        }
        for ev in events {
            self.handle_worker_event(ev);
            changed = true;
        }

        if let Some(until) = self.copied_until {
            if t >= until {
                self.copied_until = None;
                changed = true;
            } else {
                tx.wake_after(Duration::from_secs_f64((until - t).max(0.0)));
            }
        }

        changed
    }

    fn handle_worker_event(&mut self, ev: WorkerEvent) {
        match ev {
            WorkerEvent::Probed {
                item_id,
                probe,
                fallback_preview_png,
            } => {
                let preview_img = fallback_preview_png
                    .as_deref()
                    .and_then(|p| self.images.as_ref().map(|c| c.file(p, 0.0, 2.0)));
                let is_selected = self
                    .current_item()
                    .is_some_and(|cur| cur.id == item_id);
                if let Some(item) = self.queue.iter_mut().find(|i| i.id == item_id) {
                    item.probe = probe;
                    if let Some(img) = preview_img {
                        item.source_image = Some(img);
                    }
                }
                if is_selected && !self.user_chose_format {
                    self.apply_smart_default_for_selected();
                }
            }
            WorkerEvent::Converted { item_id, result } => match result {
                Ok(file) => {
                    let preview_path = file.temp_preview_path.as_deref().unwrap_or(&file.path);
                    let preview_image = self
                        .images
                        .as_ref()
                        .map(|c| c.file(preview_path, 0.0, 2.0));
                    if let Some(item) = self.queue.iter_mut().find(|i| i.id == item_id) {
                        if let JobStatus::Done(prev) = &item.status
                            && let Some(old_tmp) = &prev.file.temp_preview_path
                        {
                            let _ = fs::remove_file(old_tmp);
                        }
                        item.status = JobStatus::Done(Box::new(ConvertedOutput {
                            file: *file,
                            preview_image,
                        }));
                    }
                    self.error_toast = None;
                }
                Err(err) => {
                    if let Some(item) = self.queue.iter_mut().find(|i| i.id == item_id) {
                        item.status = JobStatus::Failed(err);
                    }
                }
            },
        }
    }

    pub fn add_paths(&mut self, paths: &[PathBuf]) {
        let mut first_new_index = None;

        for path in paths {
            if self.queue.len() >= MAX_QUEUE_ITEMS {
                self.error_toast = Some(format!("Queue limit reached ({MAX_QUEUE_ITEMS} files)"));
                break;
            }
            if !is_supported_image_path(path) {
                continue;
            }
            if let Some(existing) = self.queue.iter().position(|q| q.source_path == *path) {
                first_new_index.get_or_insert(existing);
                continue;
            }

            let Some(id) = ItemId::new(self.next_item_raw) else {
                break;
            };
            self.next_item_raw = self.next_item_raw.saturating_add(1);

            let display_name: Box<str> = path
                .file_name()
                .map_or_else(
                    || Box::from(path.display().to_string()),
                    |n| Box::from(n.to_string_lossy().as_ref()),
                );
            let source_bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            let source_image = self.images.as_ref().map(|c| c.file(path, 0.0, 2.0));

            let idx = self.queue.len();
            self.queue.push(QueueItem {
                id,
                source_path: path.clone(),
                display_name,
                probe: None,
                source_bytes,
                source_image,
                status: JobStatus::Ready,
            });
            first_new_index.get_or_insert(idx);

            if let Some(worker) = &self.worker {
                worker.enqueue(WorkJob::Probe {
                    item_id: id,
                    path: path.clone(),
                });
            }
        }

        if let Some(idx) = first_new_index {
            self.user_chose_format = false;
            self.more_formats_open = false;
            self.copied_until = None;
            self.error_toast = None;
            self.select_item(idx);
        }
    }

    fn select_item(&mut self, idx: usize) -> bool {
        if idx >= self.queue.len() {
            return false;
        }
        self.selected = idx;
        self.copied_until = None;
        self.error_toast = None;
        self.reset_zoom();
        if !self.user_chose_format {
            self.apply_smart_default_for_selected();
        }
        true
    }

    fn remove_item(&mut self, id: ItemId) -> bool {
        let Some(pos) = self.queue.iter().position(|i| i.id == id) else {
            return false;
        };
        let removed = self.queue.remove(pos);
        if let JobStatus::Done(out) = removed.status
            && let Some(tmp) = out.file.temp_preview_path
        {
            let _ = fs::remove_file(tmp);
        }
        if self.queue.is_empty() {
            self.selected = 0;
            self.user_chose_format = false;
            self.tune_open = false;
            self.more_formats_open = false;
        } else if self.selected >= self.queue.len() {
            self.selected = self.queue.len() - 1;
        }
        self.reset_zoom();
        true
    }

    fn clear_queue(&mut self) {
        for item in self.queue.drain(..) {
            if let JobStatus::Done(out) = item.status
                && let Some(tmp) = out.file.temp_preview_path
            {
                let _ = fs::remove_file(tmp);
            }
        }
        self.selected = 0;
        self.user_chose_format = false;
        self.tune_open = false;
        self.more_formats_open = false;
        self.copied_until = None;
        self.error_toast = None;
        self.reset_zoom();
    }

    fn convert_current(&mut self) {
        self.sync_dimensions_from_inputs();
        self.more_formats_open = false;
        self.error_toast = None;
        let Some(item) = self.queue.get_mut(self.selected) else {
            return;
        };
        let job = WorkJob::Convert {
            item_id: item.id,
            source_path: item.source_path.clone(),
            settings: self.settings.clone(),
        };
        item.status = JobStatus::Converting;
        if let Some(worker) = &self.worker {
            if !worker.enqueue(job) {
                item.status = JobStatus::Failed("Worker queue is full".into());
            }
        } else {
            item.status = JobStatus::Failed("Background worker is unavailable".into());
        }
    }

    fn convert_all(&mut self) {
        self.sync_dimensions_from_inputs();
        self.more_formats_open = false;
        self.error_toast = None;
        let settings = self.settings.clone();
        for item in &mut self.queue {
            item.status = JobStatus::Converting;
            let job = WorkJob::Convert {
                item_id: item.id,
                source_path: item.source_path.clone(),
                settings: settings.clone(),
            };
            let ok = self.worker.as_ref().is_some_and(|w| w.enqueue(job));
            if !ok {
                item.status = JobStatus::Failed("Worker queue is unavailable".into());
            }
        }
    }

    fn save_current_as(&self, tx: &mut Tx) {
        let Some(out) = self.current_item().and_then(QueueItem::converted) else {
            return;
        };
        let src_output = out.file.path.clone();
        let ext = out.file.format.extension().to_owned();
        let suggested = out
            .file
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        let options = FileDialogOptions {
            title: format!("Save {} Copy", out.file.format.label()),
            directory: out.file.path.parent().map(PathBuf::from),
            file_name: suggested,
            ..Default::default()
        }
        .filter(out.file.format.label(), &[ext.as_str()]);

        tx.save_file(options, move |s: &mut AppState, res, _| match res {
            Ok(Some(dest)) if dest != src_output => match fs::copy(&src_output, &dest) {
                Ok(_) => s.error_toast = None,
                Err(err) => s.error_toast = Some(format!("Save failed: {err}")),
            },
            Err(err) => s.error_toast = Some(format!("Save dialog failed: {err}")),
            _ => {}
        });
    }

    fn reset_zoom(&mut self) {
        self.zoom = 1.0;
        self.pan = [0.0, 0.0];
    }
}

fn open_files_dialog(tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Open Images".into(),
        ..Default::default()
    }
    .filter(
        "Images",
        &[
            "png", "jpg", "jpeg", "webp", "avif", "gif", "bmp", "tif", "tiff", "ico", "qoi",
            "heic", "heif",
        ],
    );
    tx.open_files(options, |s: &mut AppState, result, tx| {
        if let Ok(Some(paths)) = result {
            s.apply(Command::AddPaths(paths), tx);
        }
    });
}
