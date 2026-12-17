//! Application UI state, single `Command` reducer, synchronized video playback, worker event
//! draining, and timed feedback.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use ohmympeg_core::{
    ConvertSettings, ConvertedFile, InputProfile, ItemId, MAX_FPS_X100, MAX_QUEUE_ITEMS,
    MIN_FPS_X100, MediaKind, MediaProbe, OutputCategory, OutputFormat, ResizeMode, Toolchain,
    WorkJob, WorkerEvent, WorkerPool, detect_media_kind, format_fps_x100, parse_dimension,
    parse_fps_x100, smart_suggestions,
};
use rune::{
    FileDialogOptions, Image, ImageCache, MediaSource, Player, PlayerState, TextEdit, Tx, Waker,
};

use crate::command::Command;
use crate::ui::theme;

const COPY_FEEDBACK_SECS: f64 = 1.8;
const SYNC_DRIFT_THRESHOLD_SECS: f64 = 0.14;
const SYNC_COOLDOWN_SECS: f64 = 0.60;

#[derive(Clone, Debug)]
pub struct ConvertedOutput {
    pub file: ConvertedFile,
    pub preview_image: Option<Image>,
    pub output_player: Option<Player>,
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
    pub media_kind: MediaKind,
    pub source_path: PathBuf,
    pub display_name: Box<str>,
    pub probe: Option<MediaProbe>,
    pub source_bytes: u64,
    pub source_image: Option<Image>,
    pub source_player: Option<Player>,
    pub status: JobStatus,
}

impl QueueItem {
    pub fn converted(&self) -> Option<&ConvertedOutput> {
        match &self.status {
            JobStatus::Done(out) => Some(out),
            _ => None,
        }
    }

    /// True when the item has a converted visual result (image, animated GIF, or playable video)
    /// that can be compared in Split or Side-by-Side mode.
    pub fn has_visual_comparison(&self) -> bool {
        self.converted().is_some_and(|out| {
            out.preview_image.is_some() || usable_player(out.output_player.as_ref()).is_some()
        })
    }

    pub fn active_players(&self) -> (Option<&Player>, Option<&Player>) {
        let src = usable_player(self.source_player.as_ref());
        let out = self
            .converted()
            .and_then(|o| usable_player(o.output_player.as_ref()));
        (src, out)
    }

    pub fn has_video_player(&self) -> bool {
        let (src, out) = self.active_players();
        src.is_some() || out.is_some()
    }

    pub fn lead_player(&self) -> Option<&Player> {
        let (src, out) = self.active_players();
        out.or(src)
    }

    pub fn video_duration_secs(&self) -> Option<f64> {
        let (src, out) = self.active_players();
        out.and_then(Player::duration)
            .filter(|d| *d > 0.0)
            .or_else(|| src.and_then(Player::duration).filter(|d| *d > 0.0))
            .or_else(|| {
                self.probe
                    .as_ref()
                    .and_then(|p| p.duration_ms)
                    .map(|ms| ms as f64 / 1_000.0)
                    .filter(|d| *d > 0.0)
            })
    }

    pub fn pause_players(&self) {
        if let Some(p) = &self.source_player {
            p.pause();
        }
        if let Some(out) = self.converted()
            && let Some(p) = &out.output_player
        {
            p.pause();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    Split,
    SideBySide,
    After,
    Before,
}

impl ViewMode {
    pub const ALL: [Self; 4] = [Self::Split, Self::SideBySide, Self::After, Self::Before];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Split => "Split",
            Self::SideBySide => "Side",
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
    pub user_chose_view_mode: bool,
    pub width_input: TextEdit,
    pub height_input: TextEdit,
    pub fps_input: TextEdit,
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
    pub video_muted: bool,
    pub video_scrub_target: Option<f64>,
    last_video_time: f64,
    last_video_playing: bool,
    last_sync_at: f64,
    pub drop_hover: bool,
    pub dragging_output: bool,
    pub error_toast: Option<String>,
    pub clock_secs: f64,
    pub copied_until: Option<f64>,
    pub initial_files: Vec<PathBuf>,
    pub waker: Option<Waker>,
    pub images: Option<ImageCache>,
    pub checkerboard: Option<Image>,
    pub worker_rx: Option<mpsc::Receiver<WorkerEvent>>,
    pub worker: Option<WorkerPool>,
}

impl AppState {
    pub fn new(toolchain: Toolchain) -> Self {
        let mut settings = ConvertSettings::default();
        if !toolchain.supports(settings.format) {
            settings.format = OutputFormat::IMAGE_ALL
                .into_iter()
                .find(|&f| toolchain.supports(f))
                .unwrap_or(OutputFormat::Jpg);
        }
        let fps_text = format_fps_x100(settings.frame_fps_x100);
        Self {
            toolchain,
            settings,
            tune_open: false,
            more_formats_open: false,
            user_chose_format: false,
            user_chose_view_mode: false,
            width_input: TextEdit::new(""),
            height_input: TextEdit::new(""),
            fps_input: TextEdit::new(fps_text),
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
            video_muted: true,
            video_scrub_target: None,
            last_video_time: 0.0,
            last_video_playing: false,
            last_sync_at: 0.0,
            drop_hover: false,
            dragging_output: false,
            error_toast: None,
            clock_secs: 0.0,
            copied_until: None,
            initial_files: Vec::new(),
            waker: None,
            images: None,
            checkerboard: None,
            worker_rx: None,
            worker: None,
        }
    }

    pub fn init_runtime(&mut self, waker: Waker, spawn_worker: bool) {
        self.waker = Some(waker.clone());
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

    pub fn current_has_video_player(&self) -> bool {
        self.current_item().is_some_and(QueueItem::has_video_player)
    }

    pub fn is_video_playing(&self) -> bool {
        let Some(item) = self.current_item() else {
            return false;
        };
        let (src, out) = item.active_players();
        src.is_some_and(Player::is_playing) || out.is_some_and(Player::is_playing)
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

    pub fn sync_fps_from_input(&mut self) {
        if let Some(parsed) = parse_fps_x100(&self.fps_input.text) {
            self.settings.frame_fps_x100 = parsed;
        }
    }

    pub fn set_fps_input(&mut self, fps_x100: u32) {
        let clamped = fps_x100.clamp(MIN_FPS_X100, MAX_FPS_X100);
        self.settings.frame_fps_x100 = clamped;
        self.fps_input = TextEdit::new(format_fps_x100(clamped));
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

    fn ensure_format_compatible_with_selected(&mut self) {
        let Some(profile) = self.current_profile() else {
            return;
        };
        let kind_mismatch = self.settings.format.source_media_kind() != profile.media_kind;
        let audio_unavailable =
            self.settings.format.category() == OutputCategory::Audio && !profile.has_audio;
        if kind_mismatch || audio_unavailable || !self.user_chose_format {
            if kind_mismatch || audio_unavailable {
                self.user_chose_format = false;
            }
            self.apply_smart_default_for_selected();
        }
    }

    /// Ensures at most one active video player is unmuted so side-by-side playback never echoes.
    pub fn sync_audio_routing(&self) {
        let Some(item) = self.current_item() else {
            return;
        };
        let (src, out) = item.active_players();
        if self.video_muted {
            if let Some(p) = src {
                p.set_muted(true);
            }
            if let Some(p) = out {
                p.set_muted(true);
            }
            return;
        }
        match (src, out) {
            (Some(s), Some(o)) => {
                let prefer_before = self.view_mode == ViewMode::Before;
                s.set_muted(!prefer_before);
                o.set_muted(prefer_before);
            }
            (Some(s), None) => s.set_muted(false),
            (None, Some(o)) => o.set_muted(false),
            (None, None) => {}
        }
    }

    pub fn seek_active_videos(&mut self, target_secs: f64, fast: bool) {
        let Some(item) = self.current_item() else {
            return;
        };
        let max_t = item.video_duration_secs().unwrap_or(target_secs.max(0.0));
        let clamped = target_secs.clamp(0.0, max_t.max(0.0));
        let (src, out) = item.active_players();
        if let Some(p) = src {
            if fast {
                p.seek_fast(clamped);
            } else {
                p.seek(clamped);
            }
        }
        if let Some(p) = out {
            if fast {
                p.seek_fast(clamped);
            } else {
                p.seek(clamped);
            }
        }
        self.last_video_time = clamped;
        self.last_sync_at = self.clock_secs;
    }

    fn toggle_active_playback(&mut self) -> bool {
        let Some(item) = self.current_item() else {
            return false;
        };
        let (src, out) = item.active_players();
        if src.is_none() && out.is_none() {
            return false;
        }
        let currently_playing =
            src.is_some_and(Player::is_playing) || out.is_some_and(Player::is_playing);
        if currently_playing {
            if let Some(p) = src {
                p.pause();
            }
            if let Some(p) = out {
                p.pause();
            }
        } else {
            // Re-align both heads to the leader timestamp before resuming together.
            if let (Some(s), Some(o)) = (src, out) {
                let t = o.time();
                if (s.time() - t).abs() > 0.06 {
                    s.seek_fast(t);
                }
            }
            self.sync_audio_routing();
            if let Some(p) = src {
                p.play();
            }
            if let Some(p) = out {
                p.play();
            }
            self.last_sync_at = self.clock_secs;
        }
        true
    }

    fn step_active_videos(&mut self, delta: i32) -> bool {
        let Some(item) = self.current_item() else {
            return false;
        };
        let (src, out) = item.active_players();
        if src.is_none() && out.is_none() {
            return false;
        }
        if let Some(p) = src {
            p.pause();
            p.step(delta);
        }
        if let Some(p) = out {
            p.pause();
            p.step(delta);
        }
        true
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
                if self.settings.format.category() != fmt.category()
                    || (self.settings.format == OutputFormat::VideoGif)
                        != (fmt == OutputFormat::VideoGif)
                {
                    tx.instant();
                }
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
                        self.set_dimension_inputs(Some(1280), None);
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
            Command::SetVideoAudio(mode) => {
                self.settings.video_audio = mode;
                true
            }
            Command::SetAudioChannels(ch) => {
                self.settings.audio_channels = ch;
                true
            }
            Command::SetAudioBitrate(kbps) => {
                self.settings.audio_bitrate_kbps = kbps.clamp(64, 320);
                true
            }
            Command::SetGifFps(fps) => {
                self.settings.gif_fps = fps.clamp(1, 30);
                true
            }
            Command::SetFrameFps(fps_x100) => {
                self.set_fps_input(fps_x100);
                true
            }
            Command::SetFrameFormat(fmt) => {
                self.settings.frame_format = fmt;
                true
            }
            Command::SetArchiveFormat(arch) => {
                self.settings.archive_format = arch;
                true
            }
            Command::SetViewMode(mode) => {
                if self.view_mode == mode {
                    return false;
                }
                self.view_mode = mode;
                self.user_chose_view_mode = true;
                self.sync_audio_routing();
                true
            }
            Command::TogglePlayback => self.toggle_active_playback(),
            Command::ToggleVideoMute => {
                self.video_muted = !self.video_muted;
                self.sync_audio_routing();
                true
            }
            Command::StepVideoFrame(delta) => self.step_active_videos(delta),
            Command::SeekVideo(secs) => {
                self.seek_active_videos(secs, false);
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

    /// Drains background worker events, keeps synchronized dual-video players aligned, and
    /// advances momentary UI timers on each poll tick.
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

        let mut did_sync = false;
        let mut video_sample = None;
        if let Some(item) = self.queue.get(self.selected) {
            let (src, out) = item.active_players();
            let playing =
                src.is_some_and(Player::is_playing) || out.is_some_and(Player::is_playing);
            let seeking =
                src.is_some_and(Player::is_seeking) || out.is_some_and(Player::is_seeking);

            if playing || seeking {
                tx.wake_after(Duration::from_millis(33));
            }

            // Re-align dual players if loop wrap or decoder latency introduces noticeable skew.
            if let (Some(s), Some(o)) = (src, out)
                && s.is_playing()
                && o.is_playing()
                && !s.is_seeking()
                && !o.is_seeking()
                && self.video_scrub_target.is_none()
                && t - self.last_sync_at >= SYNC_COOLDOWN_SECS
            {
                let t_lead = o.time();
                let t_follow = s.time();
                if (t_lead - t_follow).abs() > SYNC_DRIFT_THRESHOLD_SECS {
                    s.seek_fast(t_lead);
                    did_sync = true;
                }
            }

            if let Some(lead) = item.lead_player() {
                video_sample = Some((lead.time(), playing));
            }
        }
        if did_sync {
            self.last_sync_at = t;
        }
        if let Some((cur_time, playing)) = video_sample
            && ((cur_time - self.last_video_time).abs() > 0.02 || playing != self.last_video_playing)
        {
            self.last_video_time = cur_time;
            self.last_video_playing = playing;
            changed = true;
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
                if is_selected {
                    self.ensure_format_compatible_with_selected();
                }
            }
            WorkerEvent::Converted { item_id, result } => match result {
                Ok(file) => {
                    let preview_image = if file.format.produces_visual_preview() {
                        let preview_path = file.temp_preview_path.as_deref().unwrap_or(&file.path);
                        self.images
                            .as_ref()
                            .map(|c| c.file(preview_path, 0.0, 2.0))
                    } else {
                        None
                    };
                    let is_selected = self
                        .current_item()
                        .is_some_and(|cur| cur.id == item_id);
                    let output_player = if file.format.category() == OutputCategory::Video {
                        spawn_video_player(&file.path, self.waker.as_ref(), false)
                    } else {
                        None
                    };
                    let is_video_visual = file.format.category() == OutputCategory::Video;

                    if let Some(item) = self.queue.iter_mut().find(|i| i.id == item_id) {
                        if let JobStatus::Done(prev) = &item.status {
                            if let Some(old_p) = &prev.output_player {
                                old_p.pause();
                            }
                            if let Some(old_tmp) = &prev.file.temp_preview_path {
                                let _ = fs::remove_file(old_tmp);
                            }
                        }
                        item.status = JobStatus::Done(Box::new(ConvertedOutput {
                            file: *file,
                            preview_image,
                            output_player,
                        }));

                        // Start synchronized side-by-side playback immediately when the selected
                        // video finishes converting.
                        if is_selected && is_video_visual {
                            let (src, out) = item.active_players();
                            if let Some(s) = src {
                                s.seek(0.0);
                                s.play();
                            }
                            if let Some(o) = out {
                                o.seek(0.0);
                                o.play();
                            }
                        }
                    }

                    if is_selected && is_video_visual {
                        if !self.user_chose_view_mode {
                            self.view_mode = ViewMode::SideBySide;
                        }
                        self.last_video_time = 0.0;
                        self.last_sync_at = self.clock_secs;
                        self.sync_audio_routing();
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
            let Some(media_kind) = detect_media_kind(path) else {
                continue;
            };
            if let Some(existing) = self.queue.iter().position(|q| q.source_path == *path) {
                first_new_index.get_or_insert(existing);
                continue;
            }

            let Some(id) = ItemId::new(self.next_item_raw) else {
                break;
            };
            self.next_item_raw = self.next_item_raw.saturating_add(1);

            let display_name: Box<str> = path.file_name().map_or_else(
                || Box::from(path.display().to_string()),
                |n| Box::from(n.to_string_lossy().as_ref()),
            );
            let source_bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            let source_image = if media_kind == MediaKind::Image {
                self.images.as_ref().map(|c| c.file(path, 0.0, 2.0))
            } else {
                None
            };
            let source_player = if media_kind == MediaKind::Video {
                spawn_video_player(path, self.waker.as_ref(), false)
            } else {
                None
            };

            let idx = self.queue.len();
            self.queue.push(QueueItem {
                id,
                media_kind,
                source_path: path.clone(),
                display_name,
                probe: None,
                source_bytes,
                source_image,
                source_player,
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
            self.user_chose_view_mode = false;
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
        if let Some(prev) = self.queue.get(self.selected) {
            prev.pause_players();
        }
        self.selected = idx;
        self.copied_until = None;
        self.error_toast = None;
        self.video_scrub_target = None;
        self.user_chose_view_mode = false;
        self.reset_zoom();
        self.ensure_format_compatible_with_selected();

        if let Some(item) = self.queue.get(self.selected) {
            self.view_mode = if item.media_kind.is_video() && item.has_visual_comparison() {
                ViewMode::SideBySide
            } else {
                ViewMode::Split
            };
            let (src, out) = item.active_players();
            if let Some(s) = src {
                s.play();
            }
            if let Some(o) = out {
                o.play();
            }
        }
        self.sync_audio_routing();
        true
    }

    fn remove_item(&mut self, id: ItemId) -> bool {
        let Some(pos) = self.queue.iter().position(|i| i.id == id) else {
            return false;
        };
        let removed = self.queue.remove(pos);
        removed.pause_players();
        if let JobStatus::Done(out) = removed.status
            && let Some(tmp) = out.file.temp_preview_path
        {
            let _ = fs::remove_file(tmp);
        }
        if self.queue.is_empty() {
            self.selected = 0;
            self.user_chose_format = false;
            self.user_chose_view_mode = false;
            self.tune_open = false;
            self.more_formats_open = false;
            self.video_scrub_target = None;
        } else {
            if self.selected >= self.queue.len() {
                self.selected = self.queue.len() - 1;
            }
            self.ensure_format_compatible_with_selected();
        }
        self.reset_zoom();
        true
    }

    fn clear_queue(&mut self) {
        for item in self.queue.drain(..) {
            item.pause_players();
            if let JobStatus::Done(out) = item.status
                && let Some(tmp) = out.file.temp_preview_path
            {
                let _ = fs::remove_file(tmp);
            }
        }
        self.selected = 0;
        self.user_chose_format = false;
        self.user_chose_view_mode = false;
        self.tune_open = false;
        self.more_formats_open = false;
        self.copied_until = None;
        self.error_toast = None;
        self.video_scrub_target = None;
        self.reset_zoom();
    }

    fn convert_current(&mut self) {
        self.sync_dimensions_from_inputs();
        self.sync_fps_from_input();
        self.more_formats_open = false;
        self.error_toast = None;
        let Some(item) = self.queue.get_mut(self.selected) else {
            return;
        };
        let job = WorkJob::Convert {
            item_id: item.id,
            source_path: item.source_path.clone(),
            has_audio: item.probe.as_ref().map(|p| p.has_audio),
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
        self.sync_fps_from_input();
        self.more_formats_open = false;
        self.error_toast = None;
        let base_settings = self.settings.clone();
        let toolchain = self.toolchain.clone();

        for item in &mut self.queue {
            let mut item_settings = base_settings.clone();
            if item.media_kind != item_settings.format.source_media_kind() {
                let profile = InputProfile::from_item(
                    &item.source_path,
                    item.source_bytes,
                    item.probe.as_ref(),
                );
                if let Some(best) = smart_suggestions(profile, &toolchain).first() {
                    item_settings.format = best.format;
                }
            }
            item.status = JobStatus::Converting;
            let job = WorkJob::Convert {
                item_id: item.id,
                source_path: item.source_path.clone(),
                has_audio: item.probe.as_ref().map(|p| p.has_audio),
                settings: item_settings,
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
        let ext = out
            .file
            .format
            .extension_with(out.file.settings.archive_format)
            .to_owned();
        let filter_ext = ext.rsplit('.').next().unwrap_or(ext.as_str()).to_owned();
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
        .filter(out.file.format.label(), &[filter_ext.as_str()]);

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

pub fn is_avfoundation_playable(path: &Path) -> bool {
    path.extension().and_then(|s| s.to_str()).is_some_and(|ext| {
        ["mp4", "mov", "m4v"]
            .iter()
            .any(|e| ext.eq_ignore_ascii_case(e))
    })
}

pub fn usable_player(player: Option<&Player>) -> Option<&Player> {
    player.filter(|p| !matches!(p.state(), PlayerState::Failed(_)))
}

pub fn spawn_video_player(path: &Path, waker: Option<&Waker>, autoplay: bool) -> Option<Player> {
    if !is_avfoundation_playable(path) || !path.is_file() {
        return None;
    }
    let player = Player::new(MediaSource::from(path.to_path_buf()));
    player.set_looping(true);
    player.set_muted(true);
    if let Some(w) = waker {
        player.set_waker(w.clone());
    }
    if autoplay {
        player.play();
    }
    Some(player)
}

fn open_files_dialog(tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Open Media".into(),
        ..Default::default()
    }
    .filter(
        "Images & Videos",
        &[
            "png", "jpg", "jpeg", "webp", "avif", "gif", "bmp", "tif", "tiff", "ico", "qoi",
            "heic", "heif", "mp4", "mov", "mkv", "webm", "avi", "m4v", "flv", "ts", "mts", "wmv",
            "ogv", "3gp",
        ],
    );
    tx.open_files(options, |s: &mut AppState, result, tx| {
        if let Ok(Some(paths)) = result {
            s.apply(Command::AddPaths(paths), tx);
        }
    });
}
