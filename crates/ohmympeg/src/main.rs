//! ohmympeg: native macOS GPU image and video conversion studio wrapping local `ffmpeg`,
//! `cwebp`, `zip`, and `tar`.

mod command;
mod state;
mod ui;

use std::path::PathBuf;

use ohmympeg_core::{OutputFormat, Toolchain};
use rune::{App, AppSpec, Chrome, KeyEvent, Titlebar, Tx, Waker};

use crate::command::{Command, key_to_command};
use crate::state::AppState;

const WINDOW_SIZE: (f32, f32) = (1180.0, 760.0);
const MIN_WINDOW_SIZE: (f32, f32) = (760.0, 520.0);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "--probe-tools") {
        print_toolchain_probe();
        return;
    }

    let headless = is_headless_invocation(&args);
    let initial_files: Vec<PathBuf> = if headless {
        Vec::new()
    } else {
        args.iter()
            .filter(|a| !a.starts_with('-'))
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .collect()
    };

    let spec = AppSpec::<AppState> {
        min_size: Some(MIN_WINDOW_SIZE),
        setup: Some(if headless { setup_headless } else { setup_live }),
        poll: Some(poll),
        on_key: Some(on_key),
        scenes: ui::scenes::SCENES,
        ..AppSpec::new(
            "ohmympeg",
            WINDOW_SIZE,
            || AppState::new(Toolchain::synthetic()),
            ui::view,
        )
    };

    let app = if headless {
        App::new(spec)
    } else {
        let mut initial = AppState::new(Toolchain::discover());
        initial.initial_files = initial_files;
        App::new(spec).with_state(initial)
    };

    app.titlebar(Titlebar::new(ui::TITLEBAR_H))
        .chrome(Chrome {
            full_size_content: true,
            traffic_lights: Some((16.0, 14.0)),
            drag_regions: true,
        })
        .on_open_files(|s, files, tx| {
            s.apply(Command::AddPaths(files.to_vec()), tx);
        })
        .run();
}

fn setup_live(s: &mut AppState, waker: Waker) {
    s.init_runtime(waker, true);
}

fn setup_headless(s: &mut AppState, waker: Waker) {
    s.init_runtime(waker, false);
}

fn poll(s: &mut AppState, t: f64, tx: &mut Tx) -> bool {
    s.poll(t, tx)
}

fn on_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(cmd) = key_to_command(
        ev,
        !s.queue.is_empty(),
        s.queue.len() > 1,
        s.current_has_video_player(),
    ) else {
        return false;
    };
    s.apply(cmd, tx)
}

fn is_headless_invocation(args: &[String]) -> bool {
    args.iter().any(|a| {
        matches!(
            a.as_str(),
            "--snap"
                | "--tree"
                | "--script"
                | "--strip"
                | "--video"
                | "--scene"
                | "--list-scenes"
                | "--frames"
                | "--headless"
        )
    })
}

fn print_toolchain_probe() {
    let tc = Toolchain::discover();
    println!(
        "ffmpeg:  {}",
        tc.ffmpeg
            .as_ref()
            .map_or_else(|| "not found".to_owned(), |p| p.display().to_string())
    );
    println!(
        "version: {}",
        tc.ffmpeg_version.as_deref().unwrap_or("unknown")
    );
    println!(
        "ffprobe: {}",
        tc.ffprobe
            .as_ref()
            .map_or_else(|| "not found".to_owned(), |p| p.display().to_string())
    );
    println!(
        "archive: zip={}  tar={}",
        tc.zip
            .as_ref()
            .map_or_else(|| "not found".to_owned(), |p| p.display().to_string()),
        tc.tar
            .as_ref()
            .map_or_else(|| "not found".to_owned(), |p| p.display().to_string()),
    );
    println!("image formats:");
    for fmt in OutputFormat::IMAGE_ALL {
        let status = if tc.supports(fmt) { "ready" } else { "missing" };
        println!("  {:6}  {:7}  {}", fmt.label(), status, tc.encoder_note(fmt));
    }
    println!("video / audio / frame formats:");
    for fmt in OutputFormat::VIDEO_ALL {
        let status = if tc.supports(fmt) { "ready" } else { "missing" };
        println!("  {:6}  {:7}  {}", fmt.label(), status, tc.encoder_note(fmt));
    }
}
