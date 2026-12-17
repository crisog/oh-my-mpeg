//! Full-bleed GPU media canvas: empty stage, framed image/video preview with localized
//! checkerboard, live synchronized Split-Wipe & Side-by-Side video comparison, floating playback
//! transport bar, telemetry pills, and error banner.

use ohmympeg_core::{
    InputProfile, OutputCategory, OutputFormat, SizeEstimate, estimate_output, format_bytes,
    format_duration_ms, format_estimate_delta, format_fps_x100, format_size_delta,
    is_supported_media_path,
};
use rune::tok::motion;
use rune::{
    Color, Cursor, Cycle, Drag, El, Image, ImageFilter, Phase, Player, SurfaceFit, Transition, Tx,
    canvas, col, el, memo, row, text,
};

use crate::command::Command;
use crate::state::{AppState, JobStatus, QueueItem, ViewMode};

use super::dock::{conversion_dock, more_formats_tray};
use super::theme::{
    self, Palette, TITLEBAR_H, glass_surface, srgba, ts, ts_display, ts_mono,
};

const BREATHE_STOPS: &[(f32, f32)] = &[
    (0.0, 0.16),
    (0.25, 0.34),
    (0.50, 0.56),
    (0.75, 0.34),
    (1.0, 0.16),
];
const SIDE_GAP: f32 = 14.0;
const SCRUB_W: f32 = 180.0;
const SCRUB_KNOB: f32 = 10.0;

pub(super) fn canvas_view(s: &AppState, window_size: (f32, f32), p: &Palette) -> El {
    let mut stage = col()
        .key("stage")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .fill(p.bg)
        .accepts_drag(|_: &AppState, paths| paths.iter().any(|p| is_supported_media_path(p)))
        .on_drop_hover(|st: &mut AppState, over, _| st.drop_hover = over)
        .on_drop_files(|st: &mut AppState, files, tx| {
            st.drop_hover = false;
            st.apply(Command::AddPaths(files.to_vec()), tx);
        });

    if s.queue.is_empty() {
        stage = stage.child(empty_canvas(s, p));
    } else {
        stage = stage.child(loaded_canvas(s, window_size, p));
    }

    stage
}

fn empty_canvas(s: &AppState, p: &Palette) -> El {
    let icon_color = p.accent;
    let icon = memo("upload-icon", (), move || {
        canvas(theme::upload_icon(icon_color))
            .size(28.0, 28.0)
            .a11y_hidden()
    });

    let breathe_ring = el()
        .pin(Some(6.0), Some(6.0), Some(6.0), Some(6.0))
        .radius(13.0)
        .border(1.5, p.accent)
        .cycle(Cycle {
            period: 3.2,
            phase: 0.0,
            stops: BREATHE_STOPS,
            still: 0.28,
            fps: 30.0,
        });

    let badge = el()
        .key("drop-icon-badge")
        .size(56.0, 56.0)
        .radius(16.0)
        .fill(if s.drop_hover {
            p.accent_bg
        } else {
            srgba(0x111722, 0.92)
        })
        .border(
            if s.drop_hover { 1.5 } else { 1.0 },
            if s.drop_hover {
                p.accent
            } else {
                p.pill_border
            },
        )
        .center()
        .motion(motion::SNAPPY)
        .child(breathe_ring)
        .child(icon);

    let open_pill = row()
        .key("drop-open-pill")
        .role("button")
        .label("Open media")
        .focusable(true)
        .items_center()
        .gap(8.0)
        .px(13.0)
        .py(6.5)
        .radius(999.0)
        .fill(p.pill_bg)
        .border(1.0, p.pill_border)
        .hover_fill(p.pill_hover)
        .press_scale(0.96)
        .motion(motion::SNAPPY)
        .help("PNG, JPG, HEIC, WebP, AVIF, MP4, MOV, MKV, WebM, AVI")
        .on_press(|st: &mut AppState, tx: &mut Tx| {
            st.apply(Command::OpenDialog, tx);
        })
        .child(text("⌘O").font(ts_mono(10.5, 600.0)).color(p.accent))
        .child(text("Open").font(ts(11.5, 500.0)).color(p.text_dim));

    let mut empty = col()
        .key("empty-stage")
        .w_full()
        .grow(1.0)
        .center()
        .gap(14.0)
        .child(badge)
        .child(
            text(if s.drop_hover {
                "Release to load"
            } else {
                "Drop an image or video"
            })
            .font(ts_display(15.5, 600.0))
            .color(p.text),
        )
        .child(open_pill);

    if s.drop_hover {
        empty = empty.child(
            el().key("empty-drop-ring")
                .pin(Some(12.0), Some(12.0), Some(12.0), Some(12.0))
                .radius(14.0)
                .border(1.5, p.accent.alpha(0.65))
                .fill(p.accent_bg.alpha(0.14))
                .a11y_hidden(),
        );
    }

    empty
}

fn loaded_canvas(s: &AppState, window_size: (f32, f32), p: &Palette) -> El {
    let Some(item) = s.current_item() else {
        return el().grow(1.0);
    };

    let stage_w = if s.stage_rect[2] > 1.0 {
        s.stage_rect[2]
    } else {
        window_size.0.max(400.0)
    };
    let stage_h = if s.stage_rect[3] > 1.0 {
        s.stage_rect[3]
    } else {
        (window_size.1 - TITLEBAR_H).max(300.0)
    };

    let converted = item.converted();
    let before_img = item.source_image.as_ref();
    let after_img = converted.and_then(|o| o.preview_image.as_ref());
    let (before_player, after_player) = item.active_players();
    let has_video_player = before_player.is_some() || after_player.is_some();
    let show_transport = has_video_player && !s.more_formats_open;

    let (nat_w, nat_h) = item
        .probe
        .as_ref()
        .filter(|pr| pr.width > 0 && pr.height > 0)
        .map(|pr| (pr.width as f32, pr.height as f32))
        .or_else(|| {
            before_player
                .and_then(Player::natural_size)
                .map(|(w, h)| (w as f32, h as f32))
        })
        .or_else(|| before_img.and_then(Image::size).map(|[w, h]| (w as f32, h as f32)))
        .unwrap_or((16.0, 9.0));
    let aspect = (nat_w / nat_h.max(1.0)).clamp(0.15, 8.0);

    let pad_x = 52.0;
    let pad_top = 56.0;
    let pad_bottom = if show_transport { 118.0 } else { 96.0 };
    let avail_w = (stage_w - 2.0 * pad_x).max(160.0);
    let avail_h = (stage_h - pad_top - pad_bottom).max(120.0);

    let filter = if s.zoom >= 2.0 {
        ImageFilter::Nearest
    } else {
        ImageFilter::Linear
    };

    let mut viewport = el()
        .key("preview-viewport")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .clip_rounded(0.0)
        .on_layout(|st: &mut AppState, rect| {
            if rect[2] > 0.0 && rect[3] > 0.0 {
                st.stage_rect = rect;
            }
        })
        .on_drag(on_canvas_pan);

    if s.zoom > 1.01 {
        viewport = viewport.cursor(Cursor::Grab);
    }

    let has_before = before_player.is_some() || before_img.is_some();
    let has_after = after_player.is_some() || after_img.is_some();
    let can_compare = has_before && has_after;

    if can_compare && s.view_mode == ViewMode::SideBySide {
        let cell_w = ((avail_w - SIDE_GAP) * 0.5).max(100.0);
        let (card_w, card_h) = if cell_w / avail_h > aspect {
            (avail_h * aspect, avail_h)
        } else {
            (cell_w, cell_w / aspect)
        };
        let pair_w = card_w * 2.0 + SIDE_GAP;
        let start_x = (stage_w - pair_w) * 0.5;
        let card_y = pad_top + (avail_h - card_h) * 0.5;

        let after_badge = converted.map_or_else(
            || s.settings.format.label().to_owned(),
            |out| format!("{} · {}", out.file.format.label(), format_bytes(out.file.file_bytes)),
        );

        let left_card = build_framed_surface(
            "side-before-frame",
            start_x,
            card_y,
            card_w,
            card_h,
            !item.media_kind.is_video(),
            s.checkerboard.as_ref(),
            has_video_player,
            media_layer(
                "side-before",
                before_player,
                before_img,
                card_w,
                card_h,
                filter,
            ),
        )
        .child(corner_badge("Original", p.text_muted, p));

        let right_card = build_framed_surface(
            "side-after-frame",
            start_x + card_w + SIDE_GAP,
            card_y,
            card_w,
            card_h,
            !item.media_kind.is_video(),
            s.checkerboard.as_ref(),
            has_video_player,
            media_layer(
                "side-after",
                after_player,
                after_img,
                card_w,
                card_h,
                filter,
            ),
        )
        .child(corner_badge(&after_badge, p.accent, p));

        viewport = viewport.child(left_card).child(right_card);
    } else {
        let (base_w, base_h) = if avail_w / avail_h > aspect {
            (avail_h * aspect, avail_h)
        } else {
            (avail_w, avail_w / aspect)
        };
        let draw_w = base_w * s.zoom;
        let draw_h = base_h * s.zoom;
        let draw_x = (stage_w - draw_w) * 0.5 + s.pan[0];
        let draw_y = pad_top + (avail_h - draw_h) * 0.5 + s.pan[1];

        let mut frame = el()
            .key("artwork-frame")
            .absolute(draw_x, draw_y)
            .size(draw_w, draw_h)
            .radius(10.0)
            .clip_rounded(10.0)
            .fill(srgba(0x0a0e15, 1.0))
            .border(1.0, srgba(0xffffff, 0.08))
            .shadow(10.0, 32.0, srgba(0x000000, 0.55))
            .on_layout(|st: &mut AppState, rect| {
                if rect[2] > 0.0 && rect[3] > 0.0 {
                    st.artwork_rect = rect;
                }
            });

        if has_video_player && s.zoom <= 1.01 {
            frame = frame.on_press(|st: &mut AppState, tx: &mut Tx| {
                st.apply(Command::TogglePlayback, tx);
            });
        }

        if !item.media_kind.is_video()
            && let Some(checker) = &s.checkerboard
        {
            frame = frame.child(
                el().key("artwork-checker")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .pixels_tile(checker.pixels(), [14.0, 14.0])
                    .image_filter(ImageFilter::Nearest)
                    .a11y_hidden(),
            );
        }

        if can_compare && s.view_mode == ViewMode::Split {
            let split_local_x = (draw_w * s.split_ratio).clamp(20.0, (draw_w - 20.0).max(20.0));

            frame = frame
                .child(media_layer(
                    "img-after",
                    after_player,
                    after_img,
                    draw_w,
                    draw_h,
                    filter,
                ))
                .child(
                    el().key("split-before-clip")
                        .absolute(0.0, 0.0)
                        .size(split_local_x, draw_h)
                        .clip_rounded(0.0)
                        .child(media_layer(
                            "img-before",
                            before_player,
                            before_img,
                            draw_w,
                            draw_h,
                            filter,
                        )),
                );

            viewport = viewport.child(frame);

            let arrows = memo("split-arrows", (), move || {
                canvas(theme::split_arrows_icon(p.text))
                    .size(18.0, 16.0)
                    .a11y_hidden()
            });
            let divider_x = draw_x + split_local_x;
            viewport = viewport.child(
                el().key("split-divider")
                    .role("slider")
                    .label("Before and after split")
                    .focusable(true)
                    .absolute(divider_x - 16.0, draw_y)
                    .size(32.0, draw_h)
                    .cursor(Cursor::ResizeEw)
                    .on_drag(on_split_drag)
                    .child(
                        el().key("split-line")
                            .absolute(15.0, 0.0)
                            .size(2.0, draw_h)
                            .fill(Color::WHITE.alpha(0.85))
                            .shadow(0.0, 6.0, p.black.alpha(0.55)),
                    )
                    .child(
                        glass_surface(
                            row()
                                .key("split-handle")
                                .absolute(0.0, (draw_h - 32.0) * 0.5)
                                .size(32.0, 32.0)
                                .center()
                                .radius(16.0),
                            p,
                        )
                        .border(
                            1.5,
                            if s.dragging_split {
                                p.accent
                            } else {
                                Color::WHITE.alpha(0.75)
                            },
                        )
                        .child(arrows),
                    ),
            );
        } else {
            let (player, img) = match s.view_mode {
                ViewMode::Before => (before_player, before_img),
                ViewMode::After | ViewMode::Split | ViewMode::SideBySide => {
                    if has_after {
                        (after_player, after_img)
                    } else {
                        (before_player, before_img)
                    }
                }
            };

            if player.is_some() || img.is_some() {
                frame = frame.child(media_layer("img-single", player, img, draw_w, draw_h, filter));
            } else {
                frame = frame.child(
                    row()
                        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .center()
                        .child(
                            text(if item.media_kind.is_video() {
                                "Extracting poster…"
                            } else {
                                "Decoding…"
                            })
                            .font(ts_mono(11.0, 500.0))
                            .color(p.text_muted),
                        ),
                );
            }
            viewport = viewport.child(frame);
        }
    }

    let profile =
        InputProfile::from_item(&item.source_path, item.source_bytes, item.probe.as_ref());
    let est = estimate_output(profile, &s.settings);

    viewport = viewport.child(top_left_pill(item, profile, p));
    if !s.tune_open {
        viewport = viewport.child(top_right_pill(s, item, est, p));
    }

    let active_error = match &item.status {
        JobStatus::Failed(err) => Some(err.as_str()),
        _ => s.error_toast.as_deref(),
    };
    if let Some(err) = active_error {
        viewport = viewport.child(error_banner(err, p));
    }

    if s.more_formats_open {
        viewport = viewport.child(more_formats_tray(s, profile, p));
    } else if show_transport {
        viewport = viewport.child(video_transport_bar(s, item, p));
    }

    viewport = viewport.child(conversion_dock(s, item, profile, p));

    if s.drop_hover {
        viewport = viewport.child(
            el().key("drop-highlight")
                .pin(Some(10.0), Some(10.0), Some(10.0), Some(10.0))
                .radius(14.0)
                .fill(p.accent_bg.alpha(0.16))
                .border(1.5, p.accent)
                .a11y_hidden(),
        );
    }

    viewport
}

#[allow(clippy::too_many_arguments)]
fn build_framed_surface(
    key: &'static str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    show_checker: bool,
    checker: Option<&Image>,
    click_toggles_playback: bool,
    content: El,
) -> El {
    let mut frame = el()
        .key(key)
        .transition(Transition::none())
        .absolute(x, y)
        .size(w, h)
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(srgba(0x0a0e15, 1.0))
        .border(1.0, srgba(0xffffff, 0.08))
        .shadow(10.0, 28.0, srgba(0x000000, 0.52));

    if click_toggles_playback {
        frame = frame.on_press(|st: &mut AppState, tx: &mut Tx| {
            st.apply(Command::TogglePlayback, tx);
        });
    }

    if show_checker && let Some(ck) = checker {
        frame = frame.child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .pixels_tile(ck.pixels(), [14.0, 14.0])
                .image_filter(ImageFilter::Nearest)
                .a11y_hidden(),
        );
    }

    frame.child(content)
}

/// Renders a media surface with an optional poster fallback beneath the live hardware video layer.
fn media_layer(
    key: &'static str,
    player: Option<&Player>,
    poster: Option<&Image>,
    w: f32,
    h: f32,
    filter: ImageFilter,
) -> El {
    let mut layer = el()
        .key(key)
        .absolute(0.0, 0.0)
        .size(w, h)
        .a11y_hidden();

    if let Some(img) = poster {
        layer = layer.child(
            el().key(format!("{key}-poster"))
                .absolute(0.0, 0.0)
                .size(w, h)
                .pixels_fit(img.pixels(), SurfaceFit::Fit)
                .image_filter(filter)
                .a11y_hidden(),
        );
    }

    if let Some(p) = player {
        layer = layer.child(
            el().key(format!("{key}-video"))
                .absolute(0.0, 0.0)
                .size(w, h)
                .video(p, SurfaceFit::Fit)
                .a11y_hidden(),
        );
    }

    layer
}

fn corner_badge(label: &str, dot: Color, p: &Palette) -> El {
    glass_surface(
        row()
            .pin(Some(10.0), None, None, Some(10.0))
            .items_center()
            .gap(6.0)
            .px(9.0)
            .py(4.0)
            .radius(999.0),
        p,
    )
    .child(el().size(5.5, 5.5).radius(3.0).fill(dot))
    .child(text(label).font(ts_mono(10.0, 550.0)).color(p.text))
}

fn video_transport_bar(s: &AppState, item: &QueueItem, p: &Palette) -> El {
    let playing = s.is_video_playing();
    let duration = item.video_duration_secs().unwrap_or(0.0);
    let current = s
        .video_scrub_target
        .or_else(|| item.lead_player().map(Player::time))
        .unwrap_or(0.0)
        .clamp(0.0, duration.max(0.0));
    let progress = if duration > 0.0 {
        (current / duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let travel = SCRUB_W - SCRUB_KNOB;
    let fill_w = (SCRUB_KNOB * 0.5 + progress * travel).clamp(4.0, SCRUB_W);

    let play_c = p.text;
    let play_ic = memo("transport-play-icon", playing, move || {
        canvas(if playing {
            theme::pause_icon(play_c)
        } else {
            theme::play_icon(play_c)
        })
        .size(16.0, 16.0)
        .a11y_hidden()
    });

    let muted = s.video_muted;
    let vol_c = if muted { p.text_muted } else { p.accent };
    let vol_ic = memo("transport-vol-icon", muted, move || {
        canvas(if muted {
            theme::volume_off_icon(vol_c)
        } else {
            theme::volume_on_icon(vol_c)
        })
        .size(16.0, 16.0)
        .a11y_hidden()
    });

    let play_btn = el()
        .key("video-play-btn")
        .role("button")
        .label(if playing { "Pause" } else { "Play" })
        .focusable(true)
        .size(24.0, 24.0)
        .center()
        .radius(12.0)
        .hover_fill(p.pill_hover)
        .press_scale(0.92)
        .motion(motion::SNAPPY)
        .help(if playing { "Pause" } else { "Play" })
        .help_keys(["Space"])
        .help_above()
        .on_press(|st: &mut AppState, tx: &mut Tx| {
            st.apply(Command::TogglePlayback, tx);
        })
        .child(play_ic);

    let scrub = el()
        .key("video-scrub")
        .role("slider")
        .label("Playback position")
        .focusable(true)
        .size(SCRUB_W, 18.0)
        .cursor(Cursor::Pointer)
        .on_drag(on_video_scrub)
        .child(
            el().absolute(0.0, 7.0)
                .size(SCRUB_W, 4.0)
                .radius(2.0)
                .fill(p.input_bg)
                .border(1.0, p.pill_border)
                .a11y_hidden(),
        )
        .child(
            el().absolute(0.0, 7.0)
                .size(fill_w, 4.0)
                .radius(2.0)
                .fill(p.accent)
                .a11y_hidden(),
        )
        .child(
            el().absolute(progress * travel, 4.0)
                .size(SCRUB_KNOB, SCRUB_KNOB)
                .radius(SCRUB_KNOB * 0.5)
                .fill(p.text)
                .border(1.5, p.accent)
                .a11y_hidden(),
        );

    let time_label = format!(
        "{} / {}",
        format_timecode(current),
        format_timecode(duration),
    );

    let mute_btn = el()
        .key("video-mute-btn")
        .role("button")
        .label(if muted { "Unmute" } else { "Mute" })
        .focusable(true)
        .size(24.0, 24.0)
        .center()
        .radius(12.0)
        .hover_fill(p.pill_hover)
        .press_scale(0.92)
        .motion(motion::SNAPPY)
        .help(if muted { "Unmute audio" } else { "Mute audio" })
        .help_keys(["M"])
        .help_above()
        .on_press(|st: &mut AppState, tx: &mut Tx| {
            st.apply(Command::ToggleVideoMute, tx);
        })
        .child(vol_ic);

    let bar = glass_surface(
        row()
            .key("video-transport")
            .transition(Transition::none())
            .h(30.0)
            .px(8.0)
            .gap(8.0)
            .items_center()
            .radius(999.0),
        p,
    )
    .child(play_btn)
    .child(scrub)
    .child(text(time_label).font(ts_mono(10.0, 500.0)).color(p.text_dim))
    .child(mute_btn);

    row()
        .key("video-transport-wrap")
        .pin(Some(16.0), None, Some(16.0), Some(74.0))
        .justify_center()
        .child(bar)
}

fn on_video_scrub(s: &mut AppState, drag: &mut Drag, tx: &mut Tx) {
    let Some(dur) = s.current_item().and_then(QueueItem::video_duration_secs) else {
        return;
    };
    let travel = (drag.w - SCRUB_KNOB).max(1.0);
    let frac = ((drag.x - SCRUB_KNOB * 0.5) / travel).clamp(0.0, 1.0);
    let target = f64::from(frac) * dur;
    match drag.phase {
        Phase::Down | Phase::Move => {
            tx.instant();
            s.video_scrub_target = Some(target);
            s.seek_active_videos(target, true);
        }
        Phase::Up => {
            s.video_scrub_target = None;
            s.seek_active_videos(target, false);
        }
    }
}

fn top_left_pill(item: &QueueItem, profile: InputProfile, p: &Palette) -> El {
    let codec = item
        .probe
        .as_ref()
        .map(|pr| pr.codec.to_ascii_uppercase())
        .unwrap_or_else(|| format!("{:?}", profile.kind).to_ascii_uppercase());

    let mut parts = vec![codec];
    if let (Some(w), Some(h)) = (profile.width, profile.height) {
        parts.push(format!("{w}×{h}"));
    }
    if profile.media_kind.is_video() {
        if let Some(ms) = profile.duration_ms {
            parts.push(format_duration_ms(ms));
        }
        if let Some(fps) = profile.fps_x100 {
            parts.push(format!("{}fps", format_fps_x100(fps)));
        }
        if !profile.has_audio {
            parts.push("mute".to_owned());
        }
    }
    parts.push(format_bytes(item.source_bytes));
    let label = parts.join(" · ");

    glass_surface(
        row()
            .key("pill-source")
            .pin(Some(16.0), Some(14.0), None, None)
            .items_center()
            .gap(7.0)
            .px(11.0)
            .py(6.0)
            .radius(999.0),
        p,
    )
    .child(el().size(6.0, 6.0).radius(3.0).fill(p.text_muted))
    .child(text(label).font(ts_mono(10.5, 500.0)).color(p.text_dim))
}

fn top_right_pill(s: &AppState, item: &QueueItem, est: SizeEstimate, p: &Palette) -> El {
    let (dot_c, label, tip) = if let Some(out) = item.converted()
        && out.file.settings == s.settings
    {
        let elapsed = format_elapsed_ms(out.file.duration_ms);
        let (delta, saved) = format_size_delta(item.source_bytes, out.file.file_bytes);
        match out.file.format.category() {
            OutputCategory::Frames => {
                let count = out.file.frame_count.map_or_else(
                    || "Frames".to_owned(),
                    |n| format!("{n} {}", out.file.settings.frame_format.label()),
                );
                (
                    p.accent,
                    format!(
                        "{count} · {} · {} · {elapsed}",
                        out.file.settings.archive_format.label(),
                        format_bytes(out.file.file_bytes),
                    ),
                    "Extracted frame archive".to_owned(),
                )
            }
            OutputCategory::Audio => (
                p.accent,
                format!(
                    "{} · {} · {} · {delta} · {elapsed}",
                    out.file.format.label(),
                    out.file.settings.audio_channels.label(),
                    format_bytes(out.file.file_bytes),
                ),
                "Extracted audio track".to_owned(),
            ),
            OutputCategory::Image | OutputCategory::Video => {
                let dims = match (out.file.width, out.file.height) {
                    (Some(w), Some(h))
                        if Some((w, h)) != item.probe.as_ref().map(|pr| (pr.width, pr.height)) =>
                    {
                        format!(" · {w}×{h}")
                    }
                    _ => String::new(),
                };
                (
                    if saved { p.accent } else { p.warn },
                    format!(
                        "{}{} · {} · {delta} · {elapsed}",
                        out.file.format.label(),
                        dims,
                        format_bytes(out.file.file_bytes),
                    ),
                    "Converted output".to_owned(),
                )
            }
        }
    } else {
        let delta = format_estimate_delta(est.delta_percent);
        let tip = format!(
            "Estimated range: {} – {}",
            format_bytes(est.low_bytes),
            format_bytes(est.high_bytes)
        );
        match s.settings.format.category() {
            OutputCategory::Frames => {
                let n = est.estimated_frames.unwrap_or(1);
                (
                    p.accent,
                    format!(
                        "~{n} {} · {} · ~{}",
                        s.settings.frame_format.label(),
                        s.settings.archive_format.label(),
                        format_bytes(est.estimated_bytes),
                    ),
                    tip,
                )
            }
            OutputCategory::Audio => (
                if est.is_smaller() { p.accent } else { p.warn },
                format!(
                    "{} · {} · ~{} · {delta}",
                    s.settings.format.label(),
                    s.settings.audio_channels.label(),
                    format_bytes(est.estimated_bytes),
                ),
                tip,
            ),
            OutputCategory::Image | OutputCategory::Video => {
                let extra = if s.settings.format == OutputFormat::VideoGif {
                    format!(" · {}fps", s.settings.gif_fps)
                } else {
                    match (est.out_width, est.out_height) {
                        (Some(w), Some(h))
                            if Some((w, h))
                                != item.probe.as_ref().map(|pr| (pr.width, pr.height)) =>
                        {
                            format!(" · {w}×{h}")
                        }
                        _ => String::new(),
                    }
                };
                (
                    if est.is_smaller() { p.accent } else { p.warn },
                    format!(
                        "{}{} · ~{} · {delta}",
                        s.settings.format.label(),
                        extra,
                        format_bytes(est.estimated_bytes),
                    ),
                    tip,
                )
            }
        }
    };

    glass_surface(
        row()
            .key("pill-output")
            .pin(None, Some(14.0), Some(16.0), None)
            .items_center()
            .gap(7.0)
            .px(11.0)
            .py(6.0)
            .radius(999.0),
        p,
    )
    .help(tip)
    .child(el().size(6.0, 6.0).radius(3.0).fill(dot_c))
    .child(text(label).font(ts_mono(10.5, 500.0)).color(p.text))
}

fn format_timecode(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    let hours = total / 3_600;
    let mins = (total % 3_600) / 60;
    let rem = total % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{rem:02}")
    } else {
        format!("{mins}:{rem:02}")
    }
}

fn format_elapsed_ms(ms: u64) -> String {
    if ms >= 1_000 {
        format!("{:.1} s", ms as f64 / 1_000.0)
    } else {
        format!("{ms} ms")
    }
}

fn error_banner(err: &str, p: &Palette) -> El {
    row()
        .key("error-banner-wrap")
        .pin(Some(16.0), None, Some(16.0), Some(112.0))
        .justify_center()
        .child(
            glass_surface(
                row()
                    .key("error-banner")
                    .max_w(560.0)
                    .items_center()
                    .gap(8.0)
                    .px(12.0)
                    .py(7.0)
                    .radius(10.0),
                p,
            )
            .fill(p.err_bg)
            .border(1.0, p.err_border)
            .child(el().size(6.0, 6.0).radius(3.0).fill(p.err))
            .child(
                text(err)
                    .font(ts(11.5, 500.0))
                    .color(p.text)
                    .single_line()
                    .truncate_fade(),
            ),
        )
}

fn on_split_drag(s: &mut AppState, drag: &mut Drag, tx: &mut Tx) {
    tx.instant();
    match drag.phase {
        Phase::Down => s.dragging_split = true,
        Phase::Move => {
            let [wx, _] = drag.window_point();
            let rect = if s.artwork_rect[2] > 1.0 {
                s.artwork_rect
            } else {
                s.stage_rect
            };
            s.split_ratio = ((wx - rect[0]) / rect[2].max(1.0)).clamp(0.06, 0.94);
        }
        Phase::Up => s.dragging_split = false,
    }
}

fn on_canvas_pan(s: &mut AppState, drag: &mut Drag, tx: &mut Tx) {
    if s.zoom <= 1.01 {
        return;
    }
    tx.instant();
    let pt = drag.window_point();
    match drag.phase {
        Phase::Down => {
            s.drag_pan_start = s.pan;
            s.drag_pointer_start = pt;
        }
        Phase::Move => {
            let max_x = s.stage_rect[2] * (s.zoom - 1.0) * 0.55;
            let max_y = s.stage_rect[3] * (s.zoom - 1.0) * 0.55;
            s.pan[0] =
                (s.drag_pan_start[0] + (pt[0] - s.drag_pointer_start[0])).clamp(-max_x, max_x);
            s.pan[1] =
                (s.drag_pan_start[1] + (pt[1] - s.drag_pointer_start[1])).clamp(-max_y, max_y);
        }
        Phase::Up => {}
    }
}
