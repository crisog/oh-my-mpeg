# ohmympeg

A native GPU-rendered macOS image and video conversion studio wrapping local `ffmpeg`, `cwebp`, `zip`, and `tar`, built in Rust with [Rune](https://github.com/anomalyco/rune).

Drop any image or video, pick from ranked format suggestions with live size and frame-count estimates, compare the result with a live synchronized Side-by-Side player or Before/After split-wipe, and drag the output chip straight into Finder, Slack, or Figma. Every studio view also runs headlessly so you can render PNGs, dump the element tree, and replay pointer scripts.

<p align="center">
  <img src="demo/studio-split.png" alt="ohmympeg converted image studio with Before/After split-wipe, frosted glass dock, and native drag-out chip" width="100%">
</p>

<p align="center">
  <img src="demo/video-side.png" alt="Synchronized side-by-side video playback comparing original and converted MP4 output" width="49%">
  <img src="demo/video-frames.png" alt="Video frame extraction at custom FPS with PNG or JPG frames packaged as ZIP or GZIP" width="49%">
</p>
<p align="center">
  <img src="demo/smart-png.png" alt="PNG source with ranked WebP, AVIF, JPG, and PNG format pills and pre-conversion size estimates" width="49%">
  <img src="demo/tune-open.png" alt="Floating glass Tune popover with quality slider, resize modes, rotation, EXIF strip, and copyable ffmpeg CLI" width="49%">
</p>
<p align="center">
  <img src="demo/smart-heic.png" alt="iPhone HEIC photo automatically ranking JPG first with size delta estimates" width="49%">
  <img src="demo/batch-queue.png" alt="Multi-file batch queue switcher in the integrated 42pt macOS titlebar" width="49%">
</p>

```rust
use std::path::Path;
use ohmympeg_core::{
    ConvertSettings, InputProfile, Toolchain, build_plan, estimate_output, format_bytes,
    format_estimate_delta, resolve_output_path_with, run_ffprobe, smart_suggestions,
};

let input = Path::new("launch-demo.mov");
let toolchain = Toolchain::discover();
let probe = run_ffprobe(&toolchain, input);
let bytes = std::fs::metadata(input)?.len();
let profile = InputProfile::from_item(input, bytes, probe.as_ref());

let ranked = smart_suggestions(profile, &toolchain);
let settings = ConvertSettings { format: ranked[0].format, ..Default::default() };
let est = estimate_output(profile, &settings);
let output = resolve_output_path_with(input, settings.format, settings.archive_format, None);
let plan = build_plan(&toolchain, input, &output, &settings)?;
println!(
    "~{} ({}) -> {}",
    format_bytes(est.estimated_bytes),
    format_estimate_delta(est.delta_percent),
    plan.final_output.display(),
);
```

## Install and run

Requires macOS 14+ (Apple Silicon or Intel), Homebrew `ffmpeg` and `webp`, and Rust `1.99.1` (pinned in [`rust-toolchain.toml`](rust-toolchain.toml) to match Rune).

```sh
brew install ffmpeg webp
./scripts/bundle-macos.sh
open /Applications/OhMyMpeg.app
```

To inspect detected local encoders or run directly from source without bundling:

```sh
cargo run -- --probe-tools
cargo run
```

The bundle installs into `/Applications/OhMyMpeg.app` with Finder "Open With" associations for images (`PNG`, `JPG`, `HEIC`, `WebP`, `AVIF`, `GIF`, `TIFF`, `BMP`, `ICO`, `QOI`) and videos (`MP4`, `MOV`, `MKV`, `WebM`, `AVI`, `M4V`).

## Shortcuts

| Input | Action |
| --- | --- |
| `Cmd+O` | Open the native image and video picker |
| `Enter` / `Cmd+Enter` | Convert or extract the active file, or every file in a batch |
| `T` | Toggle the floating `Tune` popover |
| `1` / `2` / `3` / `4` | Switch preview mode between `Split`, `Side`, `After`, and `Before` |
| `Space` / `M` | Play or pause synchronized video playback; mute or unmute audio |
| `,` / `.` / `0` | Step one frame back or forward in lockstep; jump to start |
| `Left` / `Right` | Step through files in a batch queue |
| `Cmd+=` / `Cmd+-` / `Cmd+0` | Zoom in, zoom out, or reset zoom to fit |
| `Esc` | Close an open popover, reset zoom, or clear the loaded queue |

## How it works

- **Input-aware suggestions and size estimates.** `ohmympeg-core` probes image and video streams, duration, framerate, and audio channels. It ranks output formats for each input, hides audio extraction on silent videos, and estimates output sizes and frame counts in memory before any encoder runs ([`suggest.rs`](crates/ohmympeg-core/src/suggest.rs)).
- **Image, video, audio, and frame pipelines.** Images convert across 9 formats (`WebP`, `AVIF`, `JPG`, `PNG`, `GIF`, `TIFF`, `BMP`, `ICO`, `QOI`). Videos convert to `MP4` (H.264 + AAC), `WebM` (VP9 + Opus), palette-optimized animated `GIF`, extracted `MP3`/`M4A`/`WAV`/`FLAC` audio (`Stereo` or `Mono`), or extracted `PNG`/`JPG` frames at custom FPS compressed as `.zip` or `.tar.gz` ([`plan.rs`](crates/ohmympeg-core/src/plan.rs)).
- **Automatic codec guards and atomic writes.** The planner routes `WebP` through `cwebp` when local `ffmpeg` omits `libwebp`, enforces even dimensions for `libx264`, `libvpx-vp9`, and `libsvtav1`, caps extracted frames at 1,000, and stages every output before renaming into place ([`worker.rs`](crates/ohmympeg-core/src/worker.rs)).
- **Zero-dependency core crate and canvas-first Metal shell.** All domain types, probing, planning, estimation, and background worker threads live in `ohmympeg-core` against `std` alone. The Rune shell renders an integrated 42pt macOS titlebar, frosted-glass dock and `Tune` popover, hardware-decoded synchronized side-by-side and split-wipe video playback via AVFoundation, and animated GIF previews ([`canvas.rs`](crates/ohmympeg/src/ui/canvas.rs)).

## Workspace

```text
crates/
├── ohmympeg-core/src/
│   ├── lib.rs           # Public domain boundary (std only, forbid(unsafe_code))
│   ├── types.rs         # ItemId, MediaKind, OutputFormat, audio/frame settings, FPS parser
│   ├── format.rs        # Case-insensitive media checks, collision-safe paths, formatters
│   ├── toolchain.rs     # ffmpeg, ffprobe, cwebp, zip, and tar discovery and multi-stream probing
│   ├── plan.rs          # Image, MP4/WebM/GIF, Stereo/Mono audio, and ZIP/GZIP frame planning
│   ├── suggest.rs       # Ranked image/video suggestions and pre-conversion size/frame estimator
│   └── worker.rs        # Bounded worker pool and live image + video/audio/frames codec E2E tests
└── ohmympeg/src/
    ├── main.rs          # CLI (--probe-tools / headless), Rune App, titlebar, file open wiring
    ├── command.rs       # Typed Command enum and pure keyboard shortcut mapper
    ├── state.rs         # AppState, single apply() reducer, mpsc worker event draining
    └── ui/
        ├── mod.rs       # Top-level view composition
        ├── theme.rs     # Cached sRGB palette, glass surface primitive, SVG icons
        ├── titlebar.rs  # 42pt titlebar, batch queue switcher, view mode tabs
        ├── canvas.rs    # Full-bleed preview stage, checkerboard, 1:1 split-wipe, telemetry pills
        ├── dock.rs      # Adaptive dock: format pills, quality/FPS/Stereo-Mono/ZIP-GZ, drag-out
        ├── tune.rs      # Adaptive Tune popover (quality/CRF, FPS, bitrate, resize, CLI copy)
        └── scenes.rs    # Deterministic headless image and video scenes (opt-in tooling feature)
```

## Verify headlessly

`ohmympeg` builds without Rune devtools by default. Run the workspace checks plus the live odd-dimension image and video/audio/frame-archive codec E2E tests:

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Enable the `tooling` feature to render headless GPU snapshots, dump element trees, and run scripted UI checks against the production views:

```sh
cargo run -p ohmympeg --features tooling -- --scene video-mov --snap target/video-mov.png
cargo run -p ohmympeg --features tooling -- --scene video-mov --script scripts/interact-video.json --frames 95 --tree target/video-interact.json
```

## License

MIT. See [`LICENSE`](LICENSE).
