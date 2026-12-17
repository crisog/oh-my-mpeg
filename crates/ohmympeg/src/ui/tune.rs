//! Compact floating frosted-glass `Tune` popover adapting cleanly to Image, Video, GIF, Audio,
//! and Frames outputs (quality/CRF, FPS, Stereo/Mono, bitrate, ZIP/GZIP, resize, transforms,
//! metadata, output folder, and timed copyable `ffmpeg` CLI pill).

use std::path::Path;

use ohmympeg_core::{
    ArchiveFormat, AudioChannels, FrameImageFormat, OutputCategory, OutputFormat, ResizeMode,
    Rotation, VideoAudioMode, avif_quality_to_crf, format_cli_preview, jpg_quality_to_qscale,
    mp4_quality_to_crf, png_quality_to_compression, resolve_output_path_with, webm_quality_to_crf,
};
use rune::tok::motion;
use rune::{
    Color, Cursor, Drag, El, FileDialogOptions, Phase, Transition, Tx, canvas, col, el, memo, row,
    text, text_input,
};

use crate::command::Command;
use crate::state::AppState;

use super::theme::{self, Palette, glass_surface, srgba, ts, ts_mono};

const POPOVER_W: f32 = 282.0;
const INNER_W: f32 = POPOVER_W - 24.0;

pub(super) fn tune_popover(s: &AppState, p: &Palette) -> El {
    let mut panel = col().w_full().padding(12.0).gap(11.0);
    let fmt = s.settings.format;
    let has_audio = s
        .current_profile()
        .is_some_and(|pr| pr.media_kind.is_video() && pr.has_audio);

    if fmt.supports_quality() {
        panel = panel.child(quality_control(s, p));
    }

    match fmt.category() {
        OutputCategory::Video => {
            if fmt == OutputFormat::VideoGif {
                panel = panel.child(gif_fps_control(s, p));
            }
            panel = panel
                .child(resize_control(s, p))
                .child(transform_control(s, p));
            if fmt != OutputFormat::VideoGif && has_audio {
                panel = panel.child(video_audio_control(s, p));
            }
        }
        OutputCategory::Audio => {
            panel = panel.child(audio_channels_control(s, p));
            if fmt.supports_audio_bitrate() {
                panel = panel.child(audio_bitrate_control(s, p));
            }
        }
        OutputCategory::Frames => {
            panel = panel
                .child(frames_fps_control(s, p))
                .child(frames_format_archive_control(s, p))
                .child(resize_control(s, p));
        }
        OutputCategory::Image => {
            panel = panel
                .child(resize_control(s, p))
                .child(transform_control(s, p));
        }
    }

    panel = panel
        .child(output_control(s, p))
        .child(cli_copy_pill(s, p));

    glass_surface(
        el().key("tune-popover")
            .pin(None, Some(54.0), Some(16.0), None)
            .w(POPOVER_W)
            .radius(12.0)
            .transition(Transition::none())
            .child(panel),
        p,
    )
}

fn quality_control(s: &AppState, p: &Palette) -> El {
    let fmt = s.settings.format;
    let is_png = fmt == OutputFormat::Png;
    let readout = if s.settings.lossless {
        "Lossless".to_owned()
    } else if is_png {
        format!("L{}", png_quality_to_compression(s.settings.quality))
    } else {
        match fmt {
            OutputFormat::Avif => format!(
                "{}% · CRF {}",
                s.settings.quality,
                avif_quality_to_crf(s.settings.quality)
            ),
            OutputFormat::Mp4 => format!(
                "{}% · CRF {}",
                s.settings.quality,
                mp4_quality_to_crf(s.settings.quality)
            ),
            OutputFormat::WebM => format!(
                "{}% · CRF {}",
                s.settings.quality,
                webm_quality_to_crf(s.settings.quality)
            ),
            OutputFormat::Jpg => format!(
                "{}% · q{}",
                s.settings.quality,
                jpg_quality_to_qscale(s.settings.quality)
            ),
            _ => format!("{}%", s.settings.quality),
        }
    };

    let mut top = row()
        .w_full()
        .justify_between()
        .items_center()
        .child(
            row()
                .items_center()
                .gap(7.0)
                .child(
                    text(if is_png { "Compression" } else { "Quality" })
                        .font(ts(11.0, 550.0))
                        .color(p.text_dim),
                )
                .child(
                    text(readout)
                        .key("tune-quality-readout")
                        .font(ts_mono(10.5, 600.0))
                        .color(if s.settings.lossless { p.accent } else { p.text }),
                ),
        );

    if fmt.supports_lossless() {
        let on = s.settings.lossless;
        top = top.child(
            el().key("lossless-toggle")
                .role("switch")
                .label("Lossless")
                .checked(on)
                .focusable(true)
                .px(7.0)
                .py(2.5)
                .radius(6.0)
                .fill(if on { p.accent_bg } else { p.pill_bg })
                .border(1.0, if on { p.accent_border } else { p.pill_border })
                .hover_fill(if on { p.accent_bg } else { p.pill_hover })
                .press_scale(0.95)
                .motion(motion::SNAPPY)
                .on_press(|st: &mut AppState, tx: &mut Tx| {
                    st.apply(Command::ToggleLossless, tx);
                })
                .child(
                    text("Lossless")
                        .font(ts(10.0, 600.0))
                        .color(if on { p.accent } else { p.text_muted }),
                ),
        );
    }

    let frac = ((f32::from(s.settings.quality) - 1.0) / 99.0).clamp(0.0, 1.0);
    let fill_w = (INNER_W * frac).max(6.0);
    let knob_x = ((INNER_W - 12.0) * frac).clamp(0.0, INNER_W - 12.0);

    let slider = el()
        .key("quality-slider")
        .role("slider")
        .label("Quality")
        .focusable(true)
        .w_full()
        .h(20.0)
        .cursor(Cursor::Pointer)
        .opacity(if s.settings.lossless { 0.4 } else { 1.0 })
        .on_drag(on_quality_drag)
        .child(
            el().absolute(0.0, 7.0)
                .size(INNER_W, 5.0)
                .radius(2.5)
                .fill(p.input_bg)
                .border(1.0, p.pill_border)
                .child(
                    el().absolute(0.0, 0.0)
                        .size(fill_w, 5.0)
                        .radius(2.5)
                        .fill(p.accent),
                ),
        )
        .child(
            el().absolute(knob_x, 3.5)
                .size(12.0, 12.0)
                .radius(6.0)
                .fill(p.text)
                .border(1.5, p.accent),
        );

    col().w_full().gap(6.0).child(top).child(slider)
}

fn on_quality_drag(s: &mut AppState, drag: &mut Drag, tx: &mut Tx) {
    if matches!(drag.phase, Phase::Down | Phase::Move) {
        tx.instant();
        let frac = (drag.x / drag.w.max(1.0)).clamp(0.0, 1.0);
        let q = (1.0 + frac * 99.0).round().clamp(1.0, 100.0) as u8;
        s.apply(Command::SetQuality(q), tx);
    }
}

fn gif_fps_control(s: &AppState, p: &Palette) -> El {
    let mut seg = row().key("tune-gif-fps").w_full().gap(4.0);
    for fps in [5u8, 10, 15, 24, 30] {
        let active = s.settings.gif_fps == fps;
        seg = seg.child(tune_chip(
            format!("tune-gif-fps-{fps}"),
            format!("{fps}"),
            active,
            p,
            move |st, tx| {
                st.apply(Command::SetGifFps(fps), tx);
            },
        ));
    }
    labeled_row("FPS", seg, p)
}

fn video_audio_control(s: &AppState, p: &Palette) -> El {
    let mut seg = row().key("tune-video-audio").w_full().gap(4.0);
    for mode in [VideoAudioMode::Keep, VideoAudioMode::Mono, VideoAudioMode::Mute] {
        let active = s.settings.video_audio == mode;
        seg = seg.child(tune_chip(
            format!("video-audio-{}", mode.label().to_ascii_lowercase()),
            mode.label().to_owned(),
            active,
            p,
            move |st, tx| {
                st.apply(Command::SetVideoAudio(mode), tx);
            },
        ));
    }
    labeled_row("Audio", seg, p)
}

fn audio_channels_control(s: &AppState, p: &Palette) -> El {
    let mut seg = row().key("tune-audio-channels").w_full().gap(4.0);
    for ch in [AudioChannels::Stereo, AudioChannels::Mono] {
        let active = s.settings.audio_channels == ch;
        seg = seg.child(tune_chip(
            format!("tune-ch-{}", ch.count()),
            ch.label().to_owned(),
            active,
            p,
            move |st, tx| {
                st.apply(Command::SetAudioChannels(ch), tx);
            },
        ));
    }
    labeled_row("Channels", seg, p)
}

fn audio_bitrate_control(s: &AppState, p: &Palette) -> El {
    let mut seg = row().key("tune-audio-bitrate").w_full().gap(4.0);
    for kbps in [128u16, 192, 320] {
        let active = s.settings.audio_bitrate_kbps == kbps;
        seg = seg.child(tune_chip(
            format!("tune-kbps-{kbps}"),
            format!("{kbps}k"),
            active,
            p,
            move |st, tx| {
                st.apply(Command::SetAudioBitrate(kbps), tx);
            },
        ));
    }
    labeled_row("Bitrate", seg, p)
}

fn frames_fps_control(s: &AppState, p: &Palette) -> El {
    let mut presets = row().key("tune-frame-fps").w_full().gap(4.0).items_center();
    for &(label, fps_x100) in &[("0.5", 50u32), ("1", 100), ("2", 200), ("5", 500)] {
        let active = s.settings.frame_fps_x100 == fps_x100;
        presets = presets.child(tune_chip(
            format!("tune-fps-{fps_x100}"),
            label.to_owned(),
            active,
            p,
            move |st, tx| {
                st.apply(Command::SetFrameFps(fps_x100), tx);
            },
        ));
    }

    let custom_box = row()
        .key("fps-input-box")
        .w(68.0)
        .h(24.0)
        .px(7.0)
        .gap(4.0)
        .items_center()
        .radius(6.0)
        .fill(p.input_bg)
        .border(1.0, p.pill_border)
        .child(
            text_input(&s.fps_input, ts_mono(10.5, 500.0).lh(18.0))
                .key("fps-input")
                .label("Custom FPS")
                .single_line()
                .grow(1.0)
                .color(p.text)
                .placeholder("fps", p.text_muted)
                .on_edit(|st: &mut AppState| &mut st.fps_input)
                .on_input_change(|st: &mut AppState, _| st.sync_fps_from_input()),
        )
        .child(text("fps").font(ts_mono(9.0, 500.0)).color(p.text_muted));

    presets = presets.child(custom_box);
    labeled_row("Frame rate", presets, p)
}

fn frames_format_archive_control(s: &AppState, p: &Palette) -> El {
    let mut fmt_seg = row().key("tune-frame-img").grow(1.0).gap(4.0);
    for fmt in [FrameImageFormat::Png, FrameImageFormat::Jpg] {
        let active = s.settings.frame_format == fmt;
        fmt_seg = fmt_seg.child(tune_chip(
            format!("frame-fmt-{}", fmt.extension()),
            fmt.label().to_owned(),
            active,
            p,
            move |st, tx| {
                st.apply(Command::SetFrameFormat(fmt), tx);
            },
        ));
    }

    let mut arch_seg = row().key("tune-frame-arch").grow(1.0).gap(4.0);
    for arch in [ArchiveFormat::Zip, ArchiveFormat::TarGz] {
        if !s.toolchain.supports_archive(arch) {
            continue;
        }
        let active = s.settings.archive_format == arch;
        arch_seg = arch_seg.child(tune_chip(
            format!("tune-arch-{}", arch.short_label().to_ascii_lowercase()),
            arch.label().to_owned(),
            active,
            p,
            move |st, tx| {
                st.apply(Command::SetArchiveFormat(arch), tx);
            },
        ));
    }

    row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(fmt_seg)
        .child(el().w(1.0).h(16.0).fill(p.pill_border))
        .child(arch_seg)
}

fn labeled_row(title: &'static str, content: El, p: &Palette) -> El {
    col()
        .w_full()
        .gap(5.0)
        .child(text(title).font(ts(10.5, 550.0)).color(p.text_dim))
        .child(content)
}

fn tune_chip(
    key: String,
    label: String,
    active: bool,
    p: &Palette,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .grow(1.0)
        .h(24.0)
        .center()
        .radius(6.0)
        .fill(if active { p.accent_bg } else { p.pill_bg })
        .border(1.0, if active { p.accent_border } else { p.pill_border })
        .hover_fill(if active { p.accent_bg } else { p.pill_hover })
        .press_scale(0.95)
        .motion(motion::SNAPPY)
        .on_press(on_press)
        .child(
            text(label)
                .font(ts_mono(10.0, if active { 600.0 } else { 500.0 }))
                .color(if active { p.accent } else { p.text_dim }),
        )
}

fn resize_control(s: &AppState, p: &Palette) -> El {
    let modes = [
        (ResizeMode::Original, "orig", "Orig"),
        (ResizeMode::Fit, "fit", "Fit"),
        (ResizeMode::Fill, "fill", "Fill"),
        (ResizeMode::Force, "force", "Force"),
        (ResizeMode::ScalePercent, "pct", "%"),
    ];

    let mut seg = row()
        .key("resize-modes")
        .w_full()
        .gap(2.0)
        .padding(2.0)
        .radius(8.0)
        .fill(p.input_bg)
        .border(1.0, p.pill_border);

    for (mode, slug, label) in modes {
        let active = s.settings.resize_mode == mode;
        let mut btn = el()
            .key(format!("resize-{slug}"))
            .role("radio")
            .label(mode.label())
            .checked(active)
            .focusable(true)
            .grow(1.0)
            .h(22.0)
            .center()
            .radius(6.0)
            .fill(Color::TRANSPARENT)
            .hover_fill(if active {
                Color::TRANSPARENT
            } else {
                p.pill_hover
            })
            .press_scale(0.96)
            .motion(motion::SNAPPY)
            .on_press(move |st: &mut AppState, tx: &mut Tx| {
                st.apply(Command::SetResizeMode(mode), tx);
            });

        if active {
            btn = btn.child(
                el().key("resize-active-pill")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .radius(6.0)
                    .fill(p.accent_bg)
                    .border(1.0, p.accent_border)
                    .matched("resize-active-pill")
                    .matched_in_place()
                    .matched_motion(motion::SNAPPY),
            );
        }

        seg = seg.child(
            btn.child(
                text(label)
                    .font(ts(10.5, if active { 600.0 } else { 500.0 }))
                    .color(if active { p.accent } else { p.text_dim }),
            ),
        );
    }

    let mut sec = col().w_full().gap(6.0).child(seg);

    match s.settings.resize_mode {
        ResizeMode::Original => {}
        ResizeMode::Fit | ResizeMode::Fill | ResizeMode::Force => {
            let ph = if s.settings.resize_mode == ResizeMode::Fit {
                "auto"
            } else {
                "px"
            };
            let input_box = |box_key: &'static str,
                             input_key: &'static str,
                             prefix: &'static str,
                             val: &rune::TextEdit,
                             edit_fn: fn(&mut AppState) -> &mut rune::TextEdit| {
                row()
                    .key(box_key)
                    .grow(1.0)
                    .h(26.0)
                    .px(7.0)
                    .gap(5.0)
                    .items_center()
                    .radius(7.0)
                    .fill(p.input_bg)
                    .border(1.0, p.pill_border)
                    .child(text(prefix).font(ts_mono(10.0, 500.0)).color(p.text_muted))
                    .child(
                        text_input(val, ts_mono(11.0, 500.0).lh(20.0))
                            .key(input_key)
                            .label(prefix)
                            .single_line()
                            .grow(1.0)
                            .color(p.text)
                            .placeholder(ph, p.text_muted)
                            .on_edit(edit_fn)
                            .on_input_change(|st: &mut AppState, _| {
                                st.sync_dimensions_from_inputs()
                            }),
                    )
            };

            sec = sec.child(
                row()
                    .w_full()
                    .gap(5.0)
                    .items_center()
                    .child(input_box("width-box", "width-input", "W", &s.width_input, |st| {
                        &mut st.width_input
                    }))
                    .child(text("×").font(ts(10.5, 500.0)).color(p.text_muted))
                    .child(input_box(
                        "height-box",
                        "height-input",
                        "H",
                        &s.height_input,
                        |st| &mut st.height_input,
                    )),
            );
        }
        ResizeMode::ScalePercent => {
            let mut pct_row = row().key("scale-presets").w_full().gap(4.0);
            for pct in [25u16, 50, 75, 150, 200] {
                let active = s.settings.scale_percent == pct;
                pct_row = pct_row.child(tune_chip(
                    format!("scale-{pct}"),
                    format!("{pct}%"),
                    active,
                    p,
                    move |st, tx| {
                        st.apply(Command::SetScalePercent(pct), tx);
                    },
                ));
            }
            sec = sec.child(pct_row);
        }
    }

    sec
}

fn transform_control(s: &AppState, p: &Palette) -> El {
    let rot_on = s.settings.rotation != Rotation::Deg0;
    let rot_c = if rot_on { p.accent } else { p.text_dim };
    let fh_c = if s.settings.flip_h { p.accent } else { p.text_dim };
    let fv_c = if s.settings.flip_v { p.accent } else { p.text_dim };

    let rot_ic = memo("icon-rot", rot_on, move || {
        canvas(theme::rotate_icon(rot_c)).size(16.0, 16.0).a11y_hidden()
    });
    let fh_ic = memo("icon-fh", s.settings.flip_h, move || {
        canvas(theme::flip_h_icon(fh_c)).size(16.0, 16.0).a11y_hidden()
    });
    let fv_ic = memo("icon-fv", s.settings.flip_v, move || {
        canvas(theme::flip_v_icon(fv_c)).size(16.0, 16.0).a11y_hidden()
    });

    let pill = |key: &'static str, active: bool, ic: El, label: String| {
        row()
            .key(key)
            .grow(1.0)
            .h(28.0)
            .gap(5.0)
            .center()
            .radius(7.0)
            .fill(if active { p.accent_bg } else { p.pill_bg })
            .border(1.0, if active { p.accent_border } else { p.pill_border })
            .hover_fill(if active { p.accent_bg } else { p.pill_hover })
            .press_scale(0.95)
            .motion(motion::SNAPPY)
            .child(ic)
            .child(
                text(label)
                    .font(ts(10.5, 550.0))
                    .color(if active { p.accent } else { p.text_dim }),
            )
    };

    row()
        .w_full()
        .gap(5.0)
        .child(
            pill("rotate-btn", rot_on, rot_ic, s.settings.rotation.label().to_owned())
                .help("Rotate 90° clockwise")
                .on_press(|st: &mut AppState, tx: &mut Tx| {
                    st.apply(Command::RotateCw, tx);
                }),
        )
        .child(
            pill("flip-h-btn", s.settings.flip_h, fh_ic, "Flip H".to_owned()).on_press(
                |st: &mut AppState, tx: &mut Tx| {
                    st.apply(Command::ToggleFlipH, tx);
                },
            ),
        )
        .child(
            pill("flip-v-btn", s.settings.flip_v, fv_ic, "Flip V".to_owned()).on_press(
                |st: &mut AppState, tx: &mut Tx| {
                    st.apply(Command::ToggleFlipV, tx);
                },
            ),
        )
}

fn output_control(s: &AppState, p: &Palette) -> El {
    let strip = s.settings.strip_metadata;
    let is_video = s.current_item().is_some_and(|i| i.media_kind.is_video());
    let strip_label = if is_video { "Strip Meta" } else { "Strip EXIF" };
    let folder_name = s.settings.output_dir.as_ref().map(|d| {
        d.file_name()
            .map_or_else(|| d.display().to_string(), |n| n.to_string_lossy().into_owned())
    });

    let meta_btn = row()
        .key("strip-meta-toggle")
        .role("switch")
        .label(strip_label)
        .checked(strip)
        .focusable(true)
        .h(26.0)
        .px(9.0)
        .gap(6.0)
        .items_center()
        .radius(7.0)
        .fill(if strip { p.accent_bg } else { p.pill_bg })
        .border(1.0, if strip { p.accent_border } else { p.pill_border })
        .hover_fill(if strip { p.accent_bg } else { p.pill_hover })
        .press_scale(0.95)
        .motion(motion::SNAPPY)
        .help("Remove camera, GPS & container tags")
        .on_press(|st: &mut AppState, tx: &mut Tx| {
            st.apply(Command::ToggleStripMetadata, tx);
        })
        .child(
            el().size(5.5, 5.5)
                .radius(3.0)
                .fill(if strip { p.accent } else { p.text_muted }),
        )
        .child(
            text(strip_label)
                .font(ts(10.5, 550.0))
                .color(if strip { p.accent } else { p.text_dim }),
        );

    let folder_label = folder_name.as_deref().unwrap_or("Output folder…");
    let folder_set = folder_name.is_some();

    let mut folder_row = row()
        .key("choose-dir-btn")
        .role("button")
        .label("Output folder")
        .focusable(true)
        .grow(1.0)
        .min_w(0.0)
        .h(26.0)
        .px(9.0)
        .gap(5.0)
        .items_center()
        .justify_between()
        .radius(7.0)
        .fill(if folder_set { p.accent_bg } else { p.pill_bg })
        .border(1.0, if folder_set { p.accent_border } else { p.pill_border })
        .hover_fill(if folder_set { p.accent_bg } else { p.pill_hover })
        .press_scale(0.96)
        .motion(motion::SNAPPY)
        .help("Defaults to beside original file")
        .on_press(|st: &mut AppState, tx: &mut Tx| {
            let options = FileDialogOptions {
                title: "Choose Output Folder".into(),
                directory: st.settings.output_dir.clone(),
                ..Default::default()
            };
            tx.open_folder(options, |st: &mut AppState, res, tx| {
                if let Ok(Some(folder)) = res {
                    st.apply(Command::SetOutputDir(Some(folder)), tx);
                }
            });
        })
        .child(
            el().min_w(0.0).shrink().child(
                text(folder_label)
                    .font(ts(10.5, 500.0))
                    .color(if folder_set { p.accent } else { p.text_dim })
                    .single_line()
                    .truncate_fade(),
            ),
        );

    if folder_set {
        folder_row = folder_row.child(
            el().key("reset-dir-btn")
                .px(3.0)
                .on_press(|st: &mut AppState, tx: &mut Tx| {
                    st.apply(Command::SetOutputDir(None), tx);
                })
                .child(text("×").font(ts(11.5, 600.0)).color(p.text_dim)),
        );
    }

    let mut out = row().w_full().gap(5.0);
    if s.settings.format != OutputFormat::Frames {
        out = out.child(meta_btn);
    }
    out.child(folder_row)
}

fn cli_copy_pill(s: &AppState, p: &Palette) -> El {
    let sample_in = s
        .current_item()
        .map(|i| i.source_path.as_path())
        .unwrap_or_else(|| Path::new("input.png"));
    let sample_out = resolve_output_path_with(
        sample_in,
        s.settings.format,
        s.settings.archive_format,
        s.settings.output_dir.as_deref(),
    );
    let has_audio = s
        .current_item()
        .and_then(|i| i.probe.as_ref())
        .map(|pr| pr.has_audio);
    let cli = format_cli_preview(&s.toolchain, sample_in, &sample_out, &s.settings, has_audio);
    let cli_copy = cli.clone();
    let copied = s.is_cli_copied();

    row()
        .key("copy-cli-btn")
        .role("button")
        .label("Copy ffmpeg command")
        .focusable(true)
        .w_full()
        .items_center()
        .gap(8.0)
        .px(9.0)
        .py(6.0)
        .radius(8.0)
        .fill(if copied {
            srgba(0x0f2f26, 0.78)
        } else {
            p.input_bg
        })
        .border(1.0, if copied { p.accent_border } else { p.pill_border })
        .hover_fill(if copied {
            srgba(0x0f2f26, 0.78)
        } else {
            p.pill_hover
        })
        .press_scale(0.97)
        .motion(motion::SNAPPY)
        .help(cli.clone())
        .on_press(move |st: &mut AppState, tx: &mut Tx| {
            st.apply(Command::CopyCli(cli_copy.clone()), tx);
        })
        .child(
            el().w(INNER_W - 64.0).clip_rounded(0.0).child(
                text(cli)
                    .font(ts_mono(10.0, 400.0))
                    .color(if copied { p.accent } else { p.text_muted })
                    .single_line()
                    .truncate_fade(),
            ),
        )
        .child(
            text(if copied { "Copied" } else { "Copy" })
                .font(ts_mono(10.0, 600.0))
                .color(p.accent),
        )
}
