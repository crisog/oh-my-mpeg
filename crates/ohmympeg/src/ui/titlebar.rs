//! Integrated 42pt macOS titlebar (traffic-light inset, window drag, pure command triggers).

use rune::tok::motion;
use rune::{Color, El, Transition, Tx, el, row, text};

use crate::command::Command;
use crate::state::{AppState, JobStatus, QueueItem, ViewMode};

use super::theme::{Palette, TITLEBAR_H, toggle_pill, ts, ts_mono, ts_num};

pub(super) fn titlebar(s: &AppState, p: &Palette) -> El {
    let left = if let Some(item) = s.current_item() {
        let dot_c = match &item.status {
            JobStatus::Ready => p.text_muted,
            JobStatus::Converting | JobStatus::Done(_) => p.accent,
            JobStatus::Failed(_) => p.err,
        };

        let mut cluster = row()
            .key("tb-loaded-left")
            .transition(Transition::none())
            .min_w(0.0)
            .shrink()
            .items_center()
            .gap(8.0)
            .no_window_drag()
            .child(
                el().key("clear-btn")
                    .px(9.0)
                    .py(4.0)
                    .radius(7.0)
                    .fill(p.pill_bg)
                    .border(1.0, p.pill_border)
                    .hover_fill(p.pill_hover)
                    .press_scale(0.96)
                    .motion(motion::SNAPPY)
                    .help("Close")
                    .help_keys(["Esc"])
                    .on_press(|st: &mut AppState, tx: &mut Tx| {
                        st.apply(Command::ClearQueue, tx);
                    })
                    .child(text("← Clear").font(ts_num(11.5, 500.0)).color(p.text)),
            );

        if s.queue.len() > 1 {
            let total = s.queue.len();
            let idx = s.selected;
            let cur_id = item.id;
            cluster = cluster.child(
                row()
                    .key("batch-nav")
                    .items_center()
                    .gap(2.0)
                    .padding(2.0)
                    .radius(7.0)
                    .fill(p.pill_bg)
                    .border(1.0, p.pill_border)
                    .child(
                        el().key("batch-prev")
                            .px(6.0)
                            .py(2.0)
                            .radius(5.0)
                            .hover_fill(p.pill_hover)
                            .press_scale(0.94)
                            .motion(motion::SNAPPY)
                            .help("Previous file")
                            .help_keys(["←"])
                            .on_press(|st: &mut AppState, tx: &mut Tx| {
                                st.apply(Command::SelectPrev, tx);
                            })
                            .child(text("‹").font(ts(12.5, 600.0)).color(p.text_dim)),
                    )
                    .child(
                        text(format!("{}/{total}", idx + 1))
                            .font(ts_mono(10.5, 500.0))
                            .color(p.text_dim),
                    )
                    .child(
                        el().key("batch-next")
                            .px(6.0)
                            .py(2.0)
                            .radius(5.0)
                            .hover_fill(p.pill_hover)
                            .press_scale(0.94)
                            .motion(motion::SNAPPY)
                            .help("Next file")
                            .help_keys(["→"])
                            .on_press(|st: &mut AppState, tx: &mut Tx| {
                                st.apply(Command::SelectNext, tx);
                            })
                            .child(text("›").font(ts(12.5, 600.0)).color(p.text_dim)),
                    )
                    .child(el().w(1.0).h(12.0).fill(p.pill_border))
                    .child(
                        el().key("batch-remove")
                            .px(5.0)
                            .py(2.0)
                            .radius(5.0)
                            .hover_fill(p.err_bg)
                            .press_scale(0.94)
                            .motion(motion::SNAPPY)
                            .help("Remove from batch")
                            .on_press(move |st: &mut AppState, tx: &mut Tx| {
                                st.apply(Command::RemoveItem(cur_id), tx);
                            })
                            .child(text("×").font(ts(11.5, 600.0)).color(p.text_muted)),
                    ),
            );
        }

        cluster
            .child(el().size(6.0, 6.0).radius(3.0).fill(dot_c))
            .child(
                el().min_w(0.0).shrink().max_w(280.0).child(
                    text(item.display_name.as_ref())
                        .font(ts(12.5, 600.0))
                        .color(p.text)
                        .single_line()
                        .truncate_fade()
                        .help_when_truncated(item.display_name.as_ref()),
                ),
            )
    } else {
        let (dot_c, status_text, tip) = match &s.toolchain.ffmpeg_version {
            Some(v) => (
                p.accent,
                "ready".to_owned(),
                format!("Local ffmpeg {v} · all formats ready"),
            ),
            None => (
                p.err,
                "no ffmpeg".to_owned(),
                "Install ffmpeg via Homebrew: brew install ffmpeg".to_owned(),
            ),
        };

        row()
            .key("tb-empty-left")
            .transition(Transition::none())
            .items_center()
            .gap(8.0)
            .child(
                el().size(19.0, 19.0)
                    .radius(5.0)
                    .fill(p.accent_bg)
                    .border(1.0, p.accent_border)
                    .center()
                    .child(text("O").font(ts(10.5, 700.0)).color(p.accent)),
            )
            .child(text("ohmympeg").font(ts(13.0, 600.0)).color(p.text))
            .child(
                row()
                    .items_center()
                    .gap(5.0)
                    .px(8.0)
                    .py(3.0)
                    .radius(999.0)
                    .fill(p.pill_bg)
                    .border(1.0, p.pill_border)
                    .help(tip)
                    .child(el().size(5.5, 5.5).radius(3.0).fill(dot_c))
                    .child(
                        text(status_text)
                            .font(ts_mono(10.5, 500.0))
                            .color(p.text_dim),
                    ),
            )
    };

    let mut right = row().items_center().gap(5.0).no_window_drag();

    if s.current_item().is_some_and(QueueItem::has_visual_comparison) {
        let mut seg = row()
            .key("view-mode-switch")
            .items_center()
            .gap(2.0)
            .padding(2.0)
            .radius(8.0)
            .fill(p.pill_bg)
            .border(1.0, p.pill_border);

        for (idx, mode) in ViewMode::ALL.into_iter().enumerate() {
            let active = s.view_mode == mode;
            let shortcut = match idx {
                0 => "1",
                1 => "2",
                2 => "3",
                _ => "4",
            };
            let mut btn = el()
                .key(format!("mode-{}", mode.label().to_ascii_lowercase()))
                .px(9.0)
                .py(3.5)
                .radius(6.0)
                .fill(Color::TRANSPARENT)
                .hover_fill(if active {
                    Color::TRANSPARENT
                } else {
                    p.pill_hover
                })
                .press_scale(0.96)
                .motion(motion::SNAPPY)
                .help(mode.label())
                .help_keys([shortcut])
                .on_press(move |st: &mut AppState, tx: &mut Tx| {
                    st.apply(Command::SetViewMode(mode), tx);
                });

            if active {
                btn = btn.child(
                    el().key("view-active-pill")
                        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .radius(6.0)
                        .fill(p.accent_bg)
                        .border(1.0, p.accent_border)
                        .matched("view-active-pill")
                        .matched_in_place()
                        .matched_motion(motion::SNAPPY),
                );
            }

            seg = seg.child(
                btn.child(
                    text(mode.label())
                        .font(ts(11.0, if active { 600.0 } else { 500.0 }))
                        .color(if active { p.accent } else { p.text_dim }),
                ),
            );
        }
        right = right.child(seg);
    }

    if !s.queue.is_empty() {
        if s.zoom > 1.01 {
            let pct = (s.zoom * 100.0).round() as u32;
            right = right.child(
                toggle_pill(&format!("{pct}%"), false, p)
                    .key("zoom-fit-btn")
                    .help("Reset zoom")
                    .help_keys(["⌘0"])
                    .on_press(|st: &mut AppState, tx: &mut Tx| {
                        st.apply(Command::ResetZoom, tx);
                    }),
            );
        }

        right = right
            .child(
                toggle_pill("+", false, p)
                    .key("add-files-btn")
                    .help("Add files")
                    .help_keys(["⌘O"])
                    .on_press(|st: &mut AppState, tx: &mut Tx| {
                        st.apply(Command::OpenDialog, tx);
                    }),
            )
            .child(
                toggle_pill("Tune", s.tune_open, p)
                    .key("tune-btn")
                    .help("Resize, transform & CLI")
                    .help_keys(["T"])
                    .on_press(|st: &mut AppState, tx: &mut Tx| {
                        st.apply(Command::ToggleTune, tx);
                    }),
            );
    } else {
        right = right.child(
            toggle_pill("Open", false, p)
                .key("open-btn")
                .help("Open files")
                .help_keys(["⌘O"])
                .on_press(|st: &mut AppState, tx: &mut Tx| {
                    st.apply(Command::OpenDialog, tx);
                }),
        );
    }

    row()
        .key("titlebar")
        .w_full()
        .h(TITLEBAR_H)
        .pl(82.0)
        .pr(12.0)
        .gap(12.0)
        .items_center()
        .justify_between()
        .fill(p.bar)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.bar_border)
        .window_drag()
        .child(left)
        .child(right)
}
