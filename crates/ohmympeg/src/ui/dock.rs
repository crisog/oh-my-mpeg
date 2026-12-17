//! Floating frosted-glass bottom conversion dock: smart input-aware format pills with live
//! pre-conversion size estimates, quality stops, one-click convert, and native drag-out actions.

use ohmympeg_core::{
    InputProfile, OutputFormat, SizeEstimate, estimate_for_format, estimate_output, format_bytes,
    format_estimate_delta, smart_suggestions,
};
use rune::tok::motion;
use rune::{Color, Cursor, DragItem, El, Transition, Tx, canvas, col, el, memo, row, text};

use crate::command::Command;
use crate::state::{AppState, QueueItem};

use super::theme::{self, Palette, glass_surface, ts, ts_mono, ts_num};

pub(super) fn conversion_dock(
    s: &AppState,
    item: &QueueItem,
    profile: InputProfile,
    p: &Palette,
) -> El {
    let suggestions = smart_suggestions(profile, &s.toolchain);
    let mut fmt_group = row().key("dock-formats").items_center().gap(3.0);

    for sug in &suggestions {
        let fmt = sug.format;
        let active = s.settings.format == fmt;
        let est = estimate_for_format(profile, &s.settings, fmt);
        fmt_group = fmt_group.child(format_dock_pill(
            fmt,
            active,
            sug.recommended,
            sug.reason,
            est,
            p,
        ));
    }

    if !suggestions.iter().any(|sg| sg.format == s.settings.format) {
        let est = estimate_output(profile, &s.settings);
        fmt_group = fmt_group.child(format_dock_pill(
            s.settings.format,
            true,
            false,
            s.toolchain.encoder_note(s.settings.format),
            est,
            p,
        ));
    }

    fmt_group = fmt_group.child(
        row()
            .key("more-formats-btn")
            .role("button")
            .label("More formats")
            .focusable(true)
            .w(28.0)
            .h(36.0)
            .center()
            .radius(9.0)
            .fill(if s.more_formats_open {
                p.accent_bg
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if s.more_formats_open {
                    p.accent_border
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if s.more_formats_open {
                p.accent_bg
            } else {
                p.pill_hover
            })
            .press_scale(0.95)
            .motion(motion::SNAPPY)
            .help("All 9 formats")
            .help_above()
            .on_press(|st: &mut AppState, tx: &mut Tx| {
                st.apply(Command::ToggleMoreFormats, tx);
            })
            .child(
                text("···")
                    .font(ts(13.0, 600.0))
                    .color(if s.more_formats_open {
                        p.accent
                    } else {
                        p.text_dim
                    }),
            ),
    );

    let mut dock = glass_surface(
        row()
            .key("conversion-dock")
            .items_center()
            .gap(6.0)
            .padding(5.0)
            .radius(14.0),
        p,
    )
    .child(fmt_group);

    if s.settings.format.supports_quality() {
        dock = dock
            .child(el().w(1.0).h(22.0).fill(p.pill_border))
            .child(quality_dock_group(s, profile, p));
    }

    dock = dock
        .child(el().w(1.0).h(22.0).fill(p.pill_border))
        .child(action_dock_group(s, item, p));

    row()
        .key("dock-wrap")
        .pin(Some(16.0), None, Some(16.0), Some(18.0))
        .justify_center()
        .child(dock)
}

pub(super) fn more_formats_tray(s: &AppState, profile: InputProfile, p: &Palette) -> El {
    let suggestions = smart_suggestions(profile, &s.toolchain);
    let suggested: Vec<OutputFormat> = suggestions.iter().map(|sg| sg.format).collect();

    let mut tray = glass_surface(
        row()
            .key("more-formats-tray")
            .items_center()
            .gap(4.0)
            .padding(5.0)
            .radius(12.0),
        p,
    );

    for fmt in OutputFormat::ALL {
        if suggested.contains(&fmt) || !s.toolchain.supports(fmt) {
            continue;
        }
        let active = s.settings.format == fmt;
        let est = estimate_for_format(profile, &s.settings, fmt);
        let delta = format_estimate_delta(est.delta_percent);
        let delta_c = if est.is_smaller() { p.accent } else { p.warn };

        tray = tray.child(
            col()
                .key(format!("extra-{}", fmt.extension()))
                .role("radio")
                .label(fmt.label())
                .checked(active)
                .focusable(true)
                .px(10.0)
                .py(4.5)
                .items_center()
                .gap(1.5)
                .radius(8.0)
                .fill(if active {
                    p.accent_bg
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if active {
                        p.accent_border
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .hover_fill(if active { p.accent_bg } else { p.pill_hover })
                .press_scale(0.96)
                .motion(motion::SNAPPY)
                .help(s.toolchain.encoder_note(fmt))
                .help_above()
                .on_press(move |st: &mut AppState, tx: &mut Tx| {
                    st.apply(Command::SetFormat(fmt), tx);
                })
                .child(
                    text(fmt.label())
                        .font(ts(11.0, 600.0))
                        .color(if active { p.accent } else { p.text }),
                )
                .child(
                    row()
                        .gap(3.0)
                        .child(
                            text(format_bytes(est.estimated_bytes))
                                .font(ts_mono(9.5, 500.0))
                                .color(p.text_muted),
                        )
                        .child(text(delta).font(ts_mono(9.5, 600.0)).color(delta_c)),
                ),
        );
    }

    row()
        .key("more-formats-wrap")
        .pin(Some(16.0), None, Some(16.0), Some(76.0))
        .justify_center()
        .child(tray)
}

fn format_dock_pill(
    fmt: OutputFormat,
    active: bool,
    recommended: bool,
    tip: &'static str,
    est: SizeEstimate,
    p: &Palette,
) -> El {
    let delta = format_estimate_delta(est.delta_percent);
    let delta_c = if est.is_smaller() { p.accent } else { p.warn };
    let size_text = format_bytes(est.estimated_bytes);

    let mut top = row().items_center().gap(4.0).child(
        text(fmt.label())
            .font(ts(11.5, if active { 650.0 } else { 550.0 }))
            .color(if active { p.text } else { p.text_dim }),
    );
    if recommended {
        top = top.child(
            el().size(4.5, 4.5)
                .radius(2.5)
                .fill(p.accent)
                .a11y_hidden(),
        );
    }

    let bottom = row()
        .items_center()
        .gap(4.0)
        .child(text(size_text).font(ts_mono(9.5, 500.0)).color(p.text_muted))
        .child(text(delta).font(ts_mono(9.5, 600.0)).color(delta_c));

    let mut btn = el()
        .key(format!("fmt-{}", fmt.extension()))
        .role("radio")
        .label(fmt.label())
        .checked(active)
        .focusable(true)
        .px(10.0)
        .py(4.5)
        .radius(9.0)
        .fill(Color::TRANSPARENT)
        .hover_fill(if active {
            Color::TRANSPARENT
        } else {
            p.pill_hover
        })
        .press_scale(0.96)
        .motion(motion::SNAPPY)
        .help(tip)
        .help_above()
        .on_press(move |st: &mut AppState, tx: &mut Tx| {
            st.apply(Command::SetFormat(fmt), tx);
        });

    if active {
        btn = btn.child(
            el().key("fmt-active-pill")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(9.0)
                .fill(p.accent_bg)
                .border(1.0, p.accent_border)
                .matched("fmt-active-pill")
                .matched_in_place()
                .matched_motion(motion::SNAPPY),
        );
    }

    btn.child(col().items_center().gap(1.5).child(top).child(bottom))
}

fn quality_dock_group(s: &AppState, profile: InputProfile, p: &Palette) -> El {
    let is_png = s.settings.format == OutputFormat::Png;
    let stops: &[(&str, u8)] = if is_png {
        &[("Fast", 15), ("Mid", 55), ("Max", 100)]
    } else {
        &[("Low", 58), ("Mid", 82), ("High", 94)]
    };

    let mut seg = row().key("dock-quality").items_center().gap(2.0);

    for &(label, q) in stops {
        let active =
            !s.settings.lossless && (i16::from(s.settings.quality) - i16::from(q)).abs() <= 7;
        let mut trial = s.settings.clone();
        trial.quality = q;
        trial.lossless = false;
        let stop_est = estimate_output(profile, &trial);

        let mut btn = el()
            .key(format!("qual-{q}"))
            .role("radio")
            .label(label)
            .checked(active)
            .focusable(true)
            .px(8.0)
            .h(34.0)
            .center()
            .radius(8.0)
            .fill(Color::TRANSPARENT)
            .hover_fill(if active {
                Color::TRANSPARENT
            } else {
                p.pill_hover
            })
            .press_scale(0.96)
            .motion(motion::SNAPPY)
            .help(format!("{label} · ~{}", format_bytes(stop_est.estimated_bytes)))
            .help_above()
            .on_press(move |st: &mut AppState, tx: &mut Tx| {
                st.apply(Command::SetQuality(q), tx);
            });

        if active {
            btn = btn.child(
                el().key("qual-active-pill")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .radius(8.0)
                    .fill(p.pill_hover)
                    .border(1.0, p.pill_border)
                    .matched("qual-active-pill")
                    .matched_in_place()
                    .matched_motion(motion::SNAPPY),
            );
        }

        seg = seg.child(
            btn.child(
                text(label)
                    .font(ts(11.0, if active { 600.0 } else { 500.0 }))
                    .color(if active { p.text } else { p.text_muted }),
            ),
        );
    }

    seg
}

fn action_dock_group(s: &AppState, item: &QueueItem, p: &Palette) -> El {
    if s.is_any_converting() {
        return row()
            .key("dock-converting")
            .h(36.0)
            .px(14.0)
            .gap(7.0)
            .center()
            .radius(9.0)
            .fill(p.accent_bg)
            .border(1.0, p.accent_border)
            .child(el().size(6.0, 6.0).radius(3.0).fill(p.accent))
            .child(text("Converting…").font(ts(11.5, 600.0)).color(p.accent));
    }

    if let Some(out) = item.converted()
        && out.file.settings == s.settings
    {
        let out_name = out
            .file
            .path
            .file_name()
            .map_or_else(
                || out.file.path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
        let reveal_path = out.file.path.clone();
        let has_preview = out.preview_image.is_some();
        let bg_drag = p.bar;
        let grip_c = p.accent;
        let grip = memo("drag-grip", (), move || {
            canvas(theme::drag_grip_icon(grip_c))
                .size(13.0, 15.0)
                .a11y_hidden()
        });

        let drag_chip = row()
            .key("drag-out-chip")
            .role("button")
            .label("Drag converted image")
            .h(36.0)
            .px(11.0)
            .gap(6.0)
            .center_y()
            .radius(9.0)
            .fill(p.accent_bg)
            .hover_fill(p.accent_bg)
            .border(1.0, p.accent_border)
            .cursor(Cursor::Grab)
            .help("Drag file into Finder, Slack, or Figma")
            .help_above()
            .drag_out(move |st: &AppState| {
                let path = &st.current_item()?.converted()?.file.path;
                Some(DragItem::new().file(path).opaque(bg_drag))
            })
            .on_drag_start(|st: &mut AppState, _| st.dragging_output = true)
            .on_drag_end(|st: &mut AppState, _, _| st.dragging_output = false)
            .child(grip)
            .child(
                el().max_w(140.0).child(
                    text(out_name)
                        .font(ts(11.5, 600.0))
                        .color(p.text)
                        .single_line()
                        .truncate_fade(),
                ),
            );

        let mut actions = row()
            .key("dock-done-actions")
            .transition(Transition::none())
            .items_center()
            .gap(4.0)
            .child(drag_chip);

        if has_preview {
            actions = actions.child(dock_ghost_btn(
                "copy-img-btn",
                "Copy",
                "Copy image",
                p,
                |st, tx| {
                    st.apply(Command::CopyImage, tx);
                },
            ));
        }

        actions = actions
            .child(dock_ghost_btn(
                "reveal-btn",
                "Finder",
                "Reveal in Finder",
                p,
                move |st, tx| {
                    st.apply(Command::RevealOutput(reveal_path.clone()), tx);
                },
            ))
            .child(dock_ghost_btn(
                "save-as-btn",
                "Save…",
                "Save copy as…",
                p,
                |st, tx| {
                    st.apply(Command::SaveCopyAs, tx);
                },
            ));

        return actions;
    }

    let can_convert = s.toolchain.supports(s.settings.format);
    let label = if s.queue.len() > 1 {
        format!("Convert {}", s.queue.len())
    } else {
        "Convert".to_owned()
    };

    row()
        .key("convert-btn")
        .role("button")
        .label("Convert")
        .focusable(can_convert)
        .h(36.0)
        .px(16.0)
        .center()
        .radius(9.0)
        .fill(if can_convert { p.accent } else { p.accent_bg })
        .hover_fill(if can_convert {
            p.accent_hover
        } else {
            p.accent_bg
        })
        .opacity(if can_convert { 1.0 } else { 0.45 })
        .press_scale(0.96)
        .motion(motion::SNAPPY)
        .help(if s.queue.len() > 1 {
            format!(
                "Convert all {} images to {}",
                s.queue.len(),
                s.settings.format.label()
            )
        } else {
            format!("Convert to {}", s.settings.format.label())
        })
        .help_keys(["↩"])
        .help_above()
        .on_press(|st: &mut AppState, tx: &mut Tx| {
            st.apply(Command::ConvertPrimary, tx);
        })
        .child(
            text(label)
                .font(ts_num(12.0, 650.0))
                .color(if can_convert {
                    p.ink_on_accent
                } else {
                    p.text_dim
                }),
        )
}

fn dock_ghost_btn(
    key: &'static str,
    label: &'static str,
    tip: &'static str,
    p: &Palette,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .h(34.0)
        .px(9.0)
        .center()
        .radius(8.0)
        .hover_fill(p.pill_hover)
        .press_scale(0.95)
        .motion(motion::SNAPPY)
        .help(tip)
        .help_above()
        .on_press(on_press)
        .child(text(label).font(ts(11.0, 550.0)).color(p.text_dim))
}
