# ohmympeg

A native GPU-rendered macOS image conversion studio wrapping local `ffmpeg` and `cwebp`, built in Rust with [Rune](https://github.com/anomalyco/rune).

Drop an image, pick from ranked format suggestions with live size estimates, inspect the Before/After split-wipe, and drag the output chip straight into Finder, Slack, or Figma. Every studio view also runs headlessly so you can render PNGs, dump the element tree, and replay pointer scripts.

<p align="center">
  <img src="demo/studio-split.png" alt="ohmympeg converted studio view with Before/After split-wipe, frosted glass dock, and native drag-out chip" width="100%">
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
    format_estimate_delta, resolve_output_path, run_ffprobe, smart_suggestions,
};

let input = Path::new("hero-banner.png");
let toolchain = Toolchain::discover();
let probe = run_ffprobe(&toolchain, input);
let bytes = std::fs::metadata(input)?.len();
let profile = InputProfile::from_item(input, bytes, probe.as_ref());

let ranked = smart_suggestions(profile, &toolchain);
let settings = ConvertSettings { format: ranked[0].format, ..Default::default() };
let est = estimate_output(profile, &settings);
let output = resolve_output_path(input, settings.format, None);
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

The bundle installs into `/Applications/OhMyMpeg.app` with Finder "Open With" associations for `PNG`, `JPG`, `HEIC`, `WebP`, `AVIF`, `GIF`, `TIFF`, `BMP`, `ICO`, and `QOI`.

## Shortcuts

| Input | Action |
| --- | --- |
| `Cmd+O` | Open the native image picker |
| `Enter` / `Cmd+Enter` | Convert the active image, or every file in a multi-file batch |
| `T` | Toggle the floating `Tune` popover |
| `1` / `2` / `3` | Switch preview mode between `Split`, `After`, and `Before` |
| `Left` / `Right` | Step through files in a batch queue |
| `Cmd+=` / `Cmd+-` / `Cmd+0` | Zoom in, zoom out, or reset zoom to fit |
| `Esc` | Close an open popover, reset zoom, or clear the loaded queue |

## How it works

- **Input-aware suggestions and size estimates.** `ohmympeg-core` probes source dimensions, pixel format, and byte size. It ranks output formats for that input and estimates output size ranges in memory before any encoder runs ([`suggest.rs`](crates/ohmympeg-core/src/suggest.rs)).
- **Automatic codec fallbacks and atomic writes.** The planner routes `WebP` through `cwebp` when local `ffmpeg` omits `libwebp`, enforces even dimensions for `libsvtav1` `AVIF`, and caps `ICO` outputs at 256px. Every encode writes to a hidden sibling file before renaming into place ([`plan.rs`](crates/ohmympeg-core/src/plan.rs)).
- **Zero-dependency core crate.** All domain types, path resolution, encoder discovery, planning, estimation, and background worker threads live in `ohmympeg-core` against `std` alone. The Rune shell receives worker events over `std::sync::mpsc` and wakes frames through a callback ([`worker.rs`](crates/ohmympeg-core/src/worker.rs)).
- **Canvas-first Metal studio.** The window mounts an integrated 42pt macOS titlebar, a checkerboard clipped inside the artwork frame, and a frosted-glass dock and `Tune` popover. The Before/After split-wipe tracks 1:1 against the measured artwork rectangle ([`canvas.rs`](crates/ohmympeg/src/ui/canvas.rs)).

## Workspace

```text
crates/
├── ohmympeg-core/src/
│   ├── lib.rs           # Public domain boundary (std only, forbid(unsafe_code))
│   ├── types.rs         # ItemId(NonZeroU64), OutputFormat, ConvertSettings, MediaProbe
│   ├── format.rs        # Case-insensitive extension checks, collision-safe paths, byte formatters
│   ├── toolchain.rs     # ffmpeg, ffprobe, and cwebp discovery and encoder probing
│   ├── plan.rs          # Filter chains, quality curves, atomic staging, shell quoting
│   ├── suggest.rs       # Ranked format recommendations and pre-conversion size estimator
│   └── worker.rs        # Bounded background worker pool and live 9-format codec E2E test
└── ohmympeg/src/
    ├── main.rs          # CLI (--probe-tools / headless), Rune App, titlebar, file open wiring
    ├── command.rs       # Typed Command enum and pure keyboard shortcut mapper
    ├── state.rs         # AppState, single apply() reducer, mpsc worker event draining
    └── ui/
        ├── mod.rs       # Top-level view composition
        ├── theme.rs     # Cached sRGB palette, glass surface primitive, SVG icons
        ├── titlebar.rs  # 42pt titlebar, batch queue switcher, view mode tabs
        ├── canvas.rs    # Full-bleed preview stage, checkerboard, 1:1 split-wipe, telemetry pills
        ├── dock.rs      # Floating glass conversion dock, format pills, native drag-out chip
        ├── tune.rs      # Floating Tune popover (quality, resize, transform, EXIF, CLI copy)
        └── scenes.rs    # Deterministic headless scenes (behind opt-in tooling feature)
```

## Verify headlessly

`ohmympeg` builds without Rune devtools by default. Run the workspace checks and the live odd-dimension codec E2E test across every supported local format:

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Enable the `tooling` feature to render headless GPU snapshots, dump element trees, and run scripted UI checks against the production views:

```sh
cargo run -p ohmympeg --features tooling -- --scene studio-split --snap demo/studio-split.png
cargo run -p ohmympeg --features tooling -- --scene smart-png --script scripts/interact.json --frames 50 --tree target/after-interact.json
```

## License

MIT. See [`LICENSE`](LICENSE).
