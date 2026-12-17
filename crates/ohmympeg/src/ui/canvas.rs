//! Full-bleed GPU image canvas: empty stage, framed artwork with localized checkerboard,
//! 1:1 Before/After split-wipe, floating telemetry pills, and error banner.

use ohmympeg_core::{
    InputProfile, SizeEstimate, estimate_output, format_bytes, format_estimate_delta,
    format_size_delta, is_supported_image_path,
};
use rune::tok::motion;
use rune::{
    Color, Cursor, Cycle, Drag, El, Image, ImageFilter, Phase, SurfaceFit, Tx, canvas, col, el,
    memo, row, text,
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

pub(super) fn canvas_view(s: &AppState, window_size: (f32, f32), p: &Palette) -> El {
    let mut stage = col()
        .key("stage")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .fill(p.bg)
        .accepts_drag(|_: &AppState, paths| paths.iter().any(|p| is_supported_image_path(p)))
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
        .label("Open images")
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
        .help("PNG, JPG, HEIC, WebP, AVIF, GIF, TIFF, BMP, ICO, QOI")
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
                "Drop an image"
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

    let (nat_w, nat_h) = item
        .probe
        .as_ref()
        .map(|pr| (pr.width as f32, pr.height as f32))
        .or_else(|| before_img.and_then(Image::size).map(|[w, h]| (w as f32, h as f32)))
        .unwrap_or((16.0, 10.0));
    let aspect = (nat_w / nat_h.max(1.0)).clamp(0.15, 8.0);

    let pad_x = 52.0;
    let pad_top = 56.0;
    let pad_bottom = 96.0;
    let avail_w = (stage_w - 2.0 * pad_x).max(160.0);
    let avail_h = (stage_h - pad_top - pad_bottom).max(120.0);

    let (base_w, base_h) = if avail_w / avail_h > aspect {
        (avail_h * aspect, avail_h)
    } else {
        (avail_w, avail_w / aspect)
    };
    let draw_w = base_w * s.zoom;
    let draw_h = base_h * s.zoom;
    let draw_x = (stage_w - draw_w) * 0.5 + s.pan[0];
    let draw_y = pad_top + (avail_h - draw_h) * 0.5 + s.pan[1];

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

    // Framed artwork container: checkerboard lives strictly inside the artwork bounds and
    // reports its exact window-space rect so split-wipe dragging tracks 1:1 with the pointer.
    let mut frame = el()
        .key("artwork-frame")
        .absolute(draw_x, draw_y)
        .size(draw_w, draw_h)
        .radius(10.0)
        .clip_rounded(10.0)
        .border(1.0, srgba(0xffffff, 0.08))
        .shadow(10.0, 32.0, srgba(0x000000, 0.55))
        .on_layout(|st: &mut AppState, rect| {
            if rect[2] > 0.0 && rect[3] > 0.0 {
                st.artwork_rect = rect;
            }
        });

    if let Some(checker) = &s.checkerboard {
        frame = frame.child(
            el().key("artwork-checker")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .pixels_tile(checker.pixels(), [14.0, 14.0])
                .image_filter(ImageFilter::Nearest)
                .a11y_hidden(),
        );
    }

    let full_img = |key: &'static str, img: &Image| {
        el().key(key)
            .absolute(0.0, 0.0)
            .size(draw_w, draw_h)
            .pixels_fit(img.pixels(), SurfaceFit::Fit)
            .image_filter(filter)
            .a11y_hidden()
    };

    let has_split = after_img.is_some() && before_img.is_some() && s.view_mode == ViewMode::Split;

    if has_split {
        let before = before_img.expect("checked");
        let after = after_img.expect("checked");
        let split_local_x = (draw_w * s.split_ratio).clamp(20.0, (draw_w - 20.0).max(20.0));

        frame = frame.child(full_img("img-after", after)).child(
            el().key("split-before-clip")
                .absolute(0.0, 0.0)
                .size(split_local_x, draw_h)
                .clip_rounded(0.0)
                .child(full_img("img-before", before)),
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
    } else if let Some(img) = match s.view_mode {
        ViewMode::Before => before_img,
        ViewMode::After | ViewMode::Split => after_img.or(before_img),
    } {
        frame = frame.child(full_img("img-single", img));
        viewport = viewport.child(frame);
    } else {
        frame = frame.child(
            row()
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .center()
                .child(
                    text("Decoding…")
                        .font(ts_mono(11.0, 500.0))
                        .color(p.text_muted),
                ),
        );
        viewport = viewport.child(frame);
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

fn top_left_pill(item: &QueueItem, profile: InputProfile, p: &Palette) -> El {
    let codec = item
        .probe
        .as_ref()
        .map(|pr| pr.codec.to_ascii_uppercase())
        .unwrap_or_else(|| format!("{:?}", profile.kind).to_ascii_uppercase());
    let label = match (profile.width, profile.height) {
        (Some(w), Some(h)) => format!("{codec} · {w}×{h} · {}", format_bytes(item.source_bytes)),
        _ => format!("{codec} · {}", format_bytes(item.source_bytes)),
    };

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
        let (delta, saved) = format_size_delta(item.source_bytes, out.file.file_bytes);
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
                "{}{} · {} · {delta} · {} ms",
                out.file.format.label(),
                dims,
                format_bytes(out.file.file_bytes),
                out.file.duration_ms
            ),
            "Converted output".to_owned(),
        )
    } else {
        let delta = format_estimate_delta(est.delta_percent);
        let dims = match (est.out_width, est.out_height) {
            (Some(w), Some(h))
                if Some((w, h)) != item.probe.as_ref().map(|pr| (pr.width, pr.height)) =>
            {
                format!(" · {w}×{h}")
            }
            _ => String::new(),
        };
        (
            if est.is_smaller() { p.accent } else { p.warn },
            format!(
                "{}{} · ~{} · {delta}",
                s.settings.format.label(),
                dims,
                format_bytes(est.estimated_bytes),
            ),
            format!(
                "Estimated range: {} – {}",
                format_bytes(est.low_bytes),
                format_bytes(est.high_bytes)
            ),
        )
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

fn error_banner(err: &str, p: &Palette) -> El {
    row()
        .key("error-banner-wrap")
        .pin(Some(16.0), None, Some(16.0), Some(80.0))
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
