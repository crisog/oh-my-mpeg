//! Floating frosted-glass bottom conversion dock: smart input-aware format pills with live
//! pre-conversion size estimates, contextual inline stops (quality, GIF fps, Stereo/Mono, or
//! frame FPS + ZIP/GZ), one-click convert, and native drag-out actions.

use ohmympeg_core::{
    ArchiveFormat, AudioChannels, InputProfile, OutputCategory, OutputFormat, SizeEstimate,
    estimate_for_format, estimate_output, format_bytes, format_estimate_delta, smart_suggestions,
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

    let more_tip = if profile.media_kind.is_video() {
        "More video & audio formats"
    } else {
        "All 9 image formats"
    };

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
            .help(more_tip)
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

    if let Some(middle) = middle_dock_group(s, profile, p) {
        dock = dock
            .child(el().w(1.0).h(22.0).fill(p.pill_border))
            .child(middle);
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

fn middle_dock_group(s: &AppState, profile: InputProfile, p: &Palette) -> Option<El> {
    match s.settings.format {
        fmt if fmt.supports_quality() => Some(quality_dock_group(s, profile, p)),
        OutputFormat::VideoGif => Some(gif_fps_dock_group(s, profile, p)),
        fmt if fmt.category() == OutputCategory::Audio => Some(audio_channel_dock_group(s, profile, p)),
        OutputFormat::Frames => Some(frames_dock_group(s, profile, p)),
        _ => None,
    }
}

pub(super) fn more_formats_tray(s: &AppState, profile: InputProfile, p: &Palette) -> El {
    let suggestions = smart_suggestions(profile, &s.toolchain);
    let suggested: Vec<OutputFormat> = suggestions.iter().map(|sg| sg.format).collect();
    let pool: &[OutputFormat] = if profile.media_kind.is_video() {
        &OutputFormat::VIDEO_ALL
    } else {
        &OutputFormat::IMAGE_ALL
    };

    let mut tray = glass_surface(
        row()
            .key("more-formats-tray")
            .items_center()
            .gap(4.0)
            .padding(5.0)
            .radius(12.0),
        p,
    );

    for &fmt in pool {
        if suggested.contains(&fmt) || !s.toolchain.supports(fmt) {
            continue;
        }
        if fmt.category() == OutputCategory::Audio && !profile.has_audio {
            continue;
        }
        let active = s.settings.format == fmt;
        let est = estimate_for_format(profile, &s.settings, fmt);
        let delta = format_estimate_delta(est.delta_percent);
        let delta_c = if est.is_smaller() { p.accent } else { p.warn };

        tray = tray.child(
            col()
                .key(format!("extra-{}", format_key_slug(fmt)))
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

    let bottom = if fmt == OutputFormat::Frames {
        let fr = est.estimated_frames.unwrap_or(1);
        row()
            .items_center()
            .gap(4.0)
            .child(
                text(format!("{fr} fr"))
                    .font(ts_mono(9.5, 600.0))
                    .color(p.accent),
            )
            .child(
                text(format_bytes(est.estimated_bytes))
                    .font(ts_mono(9.5, 500.0))
                    .color(p.text_muted),
            )
    } else {
        let delta = format_estimate_delta(est.delta_percent);
        let delta_c = if est.is_smaller() { p.accent } else { p.warn };
        row()
            .items_center()
            .gap(4.0)
            .child(
                text(format_bytes(est.estimated_bytes))
                    .font(ts_mono(9.5, 500.0))
                    .color(p.text_muted),
            )
            .child(text(delta).font(ts_mono(9.5, 600.0)).color(delta_c))
    };

    let mut btn = el()
        .key(format!("fmt-{}", format_key_slug(fmt)))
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

    let mut seg = row()
        .key("dock-quality")
        .transition(Transition::none())
        .items_center()
        .gap(2.0);
    for &(label, q) in stops {
        let active =
            !s.settings.lossless && (i16::from(s.settings.quality) - i16::from(q)).abs() <= 7;
        let mut trial = s.settings.clone();
        trial.quality = q;
        trial.lossless = false;
        let stop_est = estimate_output(profile, &trial);

        seg = seg.child(dock_seg_pill(
            format!("qual-{q}"),
            "qual-active-pill",
            label,
            active,
            format!("{label} · ~{}", format_bytes(stop_est.estimated_bytes)),
            p,
            move |st, tx| {
                st.apply(Command::SetQuality(q), tx);
            },
        ));
    }
    seg
}

fn gif_fps_dock_group(s: &AppState, profile: InputProfile, p: &Palette) -> El {
    let mut seg = row()
        .key("dock-gif-fps")
        .transition(Transition::none())
        .items_center()
        .gap(2.0);
    for &(label, fps) in &[("10fps", 10u8), ("15fps", 15), ("24fps", 24)] {
        let active = s.settings.gif_fps == fps;
        let mut trial = s.settings.clone();
        trial.gif_fps = fps;
        let est = estimate_output(profile, &trial);
        seg = seg.child(dock_seg_pill(
            format!("gif-fps-{fps}"),
            "gif-fps-active-pill",
            label,
            active,
            format!("{fps} fps · ~{}", format_bytes(est.estimated_bytes)),
            p,
            move |st, tx| {
                st.apply(Command::SetGifFps(fps), tx);
            },
        ));
    }
    seg
}

fn audio_channel_dock_group(s: &AppState, profile: InputProfile, p: &Palette) -> El {
    let mut seg = row()
        .key("dock-audio-ch")
        .transition(Transition::none())
        .items_center()
        .gap(2.0);
    for ch in [AudioChannels::Stereo, AudioChannels::Mono] {
        let active = s.settings.audio_channels == ch;
        let mut trial = s.settings.clone();
        trial.audio_channels = ch;
        let est = estimate_output(profile, &trial);
        seg = seg.child(dock_seg_pill(
            format!("audio-ch-{}", ch.count()),
            "audio-ch-active-pill",
            ch.label(),
            active,
            format!("{} · ~{}", ch.label(), format_bytes(est.estimated_bytes)),
            p,
            move |st, tx| {
                st.apply(Command::SetAudioChannels(ch), tx);
            },
        ));
    }
    seg
}

fn frames_dock_group(s: &AppState, profile: InputProfile, p: &Palette) -> El {
    let mut fps_seg = row().key("dock-frame-fps").items_center().gap(2.0);
    for &(label, fps_x100) in &[("1fps", 100u32), ("2fps", 200), ("5fps", 500)] {
        let active = s.settings.frame_fps_x100 == fps_x100;
        let mut trial = s.settings.clone();
        trial.frame_fps_x100 = fps_x100;
        let est = estimate_output(profile, &trial);
        let fr = est.estimated_frames.unwrap_or(1);
        fps_seg = fps_seg.child(dock_seg_pill(
            format!("frame-fps-{fps_x100}"),
            "frame-fps-active-pill",
            label,
            active,
            format!("~{fr} frames · ~{}", format_bytes(est.estimated_bytes)),
            p,
            move |st, tx| {
                st.apply(Command::SetFrameFps(fps_x100), tx);
            },
        ));
    }

    let mut arch_seg = row().key("dock-frame-arch").items_center().gap(2.0);
    for arch in [ArchiveFormat::Zip, ArchiveFormat::TarGz] {
        if !s.toolchain.supports_archive(arch) {
            continue;
        }
        let active = s.settings.archive_format == arch;
        arch_seg = arch_seg.child(dock_seg_pill(
            format!("arch-{}", arch.short_label().to_ascii_lowercase()),
            "arch-active-pill",
            arch.short_label(),
            active,
            format!("Package frames as .{}", arch.extension()),
            p,
            move |st, tx| {
                st.apply(Command::SetArchiveFormat(arch), tx);
            },
        ));
    }

    row()
        .key("dock-frames-controls")
        .transition(Transition::none())
        .items_center()
        .gap(5.0)
        .child(fps_seg)
        .child(el().w(1.0).h(18.0).fill(p.pill_border))
        .child(arch_seg)
}

fn dock_seg_pill(
    key: String,
    matched_id: &'static str,
    label: &'static str,
    active: bool,
    tip: String,
    p: &Palette,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let mut btn = el()
        .key(key)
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
        .help(tip)
        .help_above()
        .on_press(on_press);

    if active {
        btn = btn.child(
            el().key(matched_id)
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(8.0)
                .fill(p.pill_hover)
                .border(1.0, p.pill_border)
                .matched(matched_id)
                .matched_in_place()
                .matched_motion(motion::SNAPPY),
        );
    }

    btn.child(
        text(label)
            .font(ts(11.0, if active { 600.0 } else { 500.0 }))
            .color(if active { p.text } else { p.text_muted }),
    )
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
        let can_copy_image = out.file.format.category() == OutputCategory::Image
            && out.preview_image.is_some();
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
            .label("Drag converted file")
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
                el().max_w(150.0).child(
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

        if can_copy_image {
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
        match s.settings.format.category() {
            OutputCategory::Audio | OutputCategory::Frames => "Extract".to_owned(),
            OutputCategory::Image | OutputCategory::Video => "Convert".to_owned(),
        }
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
            format!("Convert all {} files", s.queue.len())
        } else {
            format!("{} to {}", label, s.settings.format.label())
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

const fn format_key_slug(fmt: OutputFormat) -> &'static str {
    match fmt {
        OutputFormat::VideoGif => "vgif",
        OutputFormat::Frames => "frames",
        _ => fmt.extension(),
    }
}
