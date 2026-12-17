//! Studio palette, frosted-glass surface primitives, typography helpers (tabular figures and
//! optical tracking), checkerboard tile, and cached SVG icon paths.

use std::sync::{Arc, OnceLock};

use rune::tok::motion;
use rune::{
    BackdropBlur, Color, El, Image, ImageCache, LineCap, Path, Shadow, Shape, TextStyle, el, text,
};

pub const TITLEBAR_H: f32 = 42.0;

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub bg: Color,
    pub bar: Color,
    pub bar_border: Color,
    pub pill_bg: Color,
    pub glass_bg: Color,
    pub pill_border: Color,
    pub pill_hover: Color,
    pub input_bg: Color,
    pub specular_top: Color,
    pub glass_shadow: Color,
    pub text: Color,
    pub text_dim: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_bg: Color,
    pub accent_border: Color,
    pub ink_on_accent: Color,
    pub warn: Color,
    pub err: Color,
    pub err_bg: Color,
    pub err_border: Color,
    pub black: Color,
}

pub(super) fn srgba(rgb: u32, a: f32) -> Color {
    Color::srgb(rgb).alpha(a)
}

pub(super) fn palette() -> &'static Palette {
    static PALETTE: OnceLock<Palette> = OnceLock::new();
    PALETTE.get_or_init(|| Palette {
        bg: Color::srgb(0x07090e),
        bar: Color::srgb(0x0a0d14),
        bar_border: srgba(0xffffff, 0.06),
        pill_bg: srgba(0x0b0f17, 0.80),
        glass_bg: srgba(0x0b1019, 0.68),
        pill_border: srgba(0x3a4a64, 0.50),
        pill_hover: srgba(0x1b2536, 0.88),
        input_bg: srgba(0x070a10, 0.85),
        specular_top: srgba(0xffffff, 0.08),
        glass_shadow: srgba(0x000000, 0.40),
        text: Color::srgb(0xeef3fa),
        text_dim: Color::srgb(0xa8b6cb),
        text_muted: Color::srgb(0x6d7c94),
        accent: Color::srgb(0x34d399),
        accent_hover: Color::srgb(0x4adeaa),
        accent_bg: srgba(0x104735, 0.72),
        accent_border: srgba(0x34d399, 0.68),
        ink_on_accent: Color::srgb(0x041a12),
        warn: Color::srgb(0xfbbf24),
        err: Color::srgb(0xf87171),
        err_bg: srgba(0x471518, 0.74),
        err_border: srgba(0xf87171, 0.62),
        black: Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 },
    })
}

pub(super) const fn ts(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight)
}

/// Display heading with tighter size-specific tracking.
pub(super) fn ts_display(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).tracking(-0.015 * size)
}

/// Monospace with OpenType tabular figures so live size readouts never jitter.
pub(super) fn ts_mono(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).mono().features("'tnum' 1")
}

/// Sans text with OpenType tabular figures for counts inside labels.
pub(super) fn ts_num(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).features("'tnum' 1")
}

/// Translucent frosted-glass surface for floating overlays over the GPU image canvas.
pub(super) fn glass_surface(node: El, p: &Palette) -> El {
    node.backdrop_blur(BackdropBlur::new(14.0).saturate(1.35))
        .fill(p.glass_bg)
        .border(1.0, p.pill_border)
        .box_shadow(Shadow {
            x: 0.0,
            y: 1.0,
            blur: 0.0,
            spread: 0.0,
            color: p.specular_top,
            inset: true,
        })
        .shadow(4.0, 14.0, p.glass_shadow)
}

pub(super) fn toggle_pill(label: &str, active: bool, p: &Palette) -> El {
    el().px(9.0)
        .py(4.0)
        .radius(7.0)
        .fill(if active { p.accent_bg } else { p.pill_bg })
        .border(
            1.0,
            if active {
                p.accent_border
            } else {
                p.pill_border
            },
        )
        .hover_fill(if active { p.accent_bg } else { p.pill_hover })
        .press_scale(0.96)
        .motion(motion::SNAPPY)
        .child(
            text(label)
                .font(ts(11.0, if active { 600.0 } else { 500.0 }))
                .color(if active { p.accent } else { p.text_dim }),
        )
}

/// Subtle dark checkerboard RGBA tile placed strictly behind the framed artwork.
pub fn make_checkerboard(cache: &ImageCache) -> Image {
    const A: [u8; 4] = [15, 19, 27, 255];
    const B: [u8; 4] = [21, 26, 36, 255];
    let bytes: Arc<[u8]> = Arc::from([
        A[0], A[1], A[2], A[3], B[0], B[1], B[2], B[3], B[0], B[1], B[2], B[3], A[0], A[1], A[2],
        A[3],
    ]);
    cache.rgba(2, 2, bytes)
}

/// Synthetic gradient + orb sample image with a transparent corner for headless visual scenes.
pub(super) fn make_sample_image(
    cache: &ImageCache,
    width: u32,
    height: u32,
    compressed_look: bool,
) -> Image {
    make_sample_surface(cache, width, height, compressed_look, true)
}

/// Opaque widescreen gradient + orb poster frame for headless video scenes.
pub(super) fn make_sample_video_poster(
    cache: &ImageCache,
    width: u32,
    height: u32,
    compressed_look: bool,
) -> Image {
    make_sample_surface(cache, width, height, compressed_look, false)
}

fn make_sample_surface(
    cache: &ImageCache,
    width: u32,
    height: u32,
    compressed_look: bool,
    alpha_cutout: bool,
) -> Image {
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    for (idx, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = (idx as u32) % width;
        let y = (idx as u32) / width;
        let u = x as f32 / width.max(1) as f32;
        let v = y as f32 / height.max(1) as f32;

        let mut r = 20.0 + u * 48.0 + (1.0 - v) * 24.0;
        let mut g = 34.0 + (1.0 - u) * 70.0 + v * 32.0;
        let mut b = 62.0 + u * 96.0 + (1.0 - v) * 44.0;

        let dx = u - 0.54;
        let dy = (v - 0.46) * (height as f32 / width.max(1) as f32);
        let dist = (dx * dx + dy * dy).sqrt();
        if dist < 0.23 {
            let glow = (1.0 - dist / 0.23).powf(0.6);
            r = r * (1.0 - glow) + 52.0 * glow;
            g = g * (1.0 - glow) + 211.0 * glow;
            b = b * (1.0 - glow) + 153.0 * glow;
        }

        let corner_alpha = if alpha_cutout && u < 0.11 && v < 0.15 {
            0u8
        } else {
            255u8
        };
        if compressed_look {
            r = (r * 1.07).min(255.0);
            g = (g * 1.03).min(255.0);
        }

        px.copy_from_slice(&[r as u8, g as u8, b as u8, corner_alpha]);
    }
    cache.rgba(width, height, Arc::<[u8]>::from(rgba))
}

struct Icons {
    upload: Path,
    rotate: Path,
    flip_h: Path,
    flip_v: Path,
    split_arrows: Path,
    drag_grip: Path,
    play: Path,
    pause: Path,
    volume_on: Path,
    volume_off: Path,
}

fn icons() -> &'static Icons {
    static ICONS: OnceLock<Icons> = OnceLock::new();
    ICONS.get_or_init(|| Icons {
        upload: Path::from_svg(
            "M 14 20 V 8 M 9.5 12.5 L 14 8 L 18.5 12.5 M 6 18 V 21 A 1.5 1.5 0 0 0 7.5 22.5 H 20.5 A 1.5 1.5 0 0 0 22 21 V 18",
        ),
        rotate: Path::from_svg(
            "M 14.5 7.5 A 5.5 5.5 0 1 1 8.5 4.2 M 14.5 3.5 V 7.8 H 10.2",
        ),
        flip_h: Path::from_svg("M 9 3 V 15 M 5.5 6 L 2.5 9 L 5.5 12 M 12.5 6 L 15.5 9 L 12.5 12"),
        flip_v: Path::from_svg("M 3 9 H 15 M 6 5.5 L 9 2.5 L 12 5.5 M 6 12.5 L 9 15.5 L 12 12.5"),
        split_arrows: Path::from_svg("M 8 6 L 4.5 9 L 8 12 M 12 6 L 15.5 9 L 12 12"),
        drag_grip: Path::from_svg("M 5 5 H 5.5 M 9.5 5 H 10 M 5 9 H 5.5 M 9.5 9 H 10 M 5 13 H 5.5 M 9.5 13 H 10"),
        play: Path::from_svg("M 4.5 3 L 12.5 8 L 4.5 13 Z"),
        pause: Path::from_svg("M 5 3.5 V 12.5 M 11 3.5 V 12.5"),
        volume_on: Path::from_svg("M 2.5 6.2 H 5.5 L 9 3.5 V 12.5 L 5.5 9.8 H 2.5 Z M 11.5 5.8 C 12.8 7 12.8 9 11.5 10.2 M 13.3 4.2 C 15.4 6.3 15.4 9.7 13.3 11.8"),
        volume_off: Path::from_svg("M 2.5 6.2 H 5.5 L 9 3.5 V 12.5 L 5.5 9.8 H 2.5 Z M 11.5 6 L 15 10 M 15 6 L 11.5 10"),
    })
}

pub(super) fn upload_icon(color: Color) -> Shape {
    Shape::new().stroke_path(&icons().upload, 1.8, LineCap::Round, color)
}

pub(super) fn rotate_icon(color: Color) -> Shape {
    Shape::new().stroke_path(&icons().rotate, 1.5, LineCap::Round, color)
}

pub(super) fn flip_h_icon(color: Color) -> Shape {
    Shape::new().stroke_path(&icons().flip_h, 1.4, LineCap::Round, color)
}

pub(super) fn flip_v_icon(color: Color) -> Shape {
    Shape::new().stroke_path(&icons().flip_v, 1.4, LineCap::Round, color)
}

pub(super) fn split_arrows_icon(color: Color) -> Shape {
    Shape::new().stroke_path(&icons().split_arrows, 1.6, LineCap::Round, color)
}

pub(super) fn drag_grip_icon(color: Color) -> Shape {
    Shape::new().stroke_path(&icons().drag_grip, 2.2, LineCap::Round, color)
}

pub(super) fn play_icon(color: Color) -> Shape {
    Shape::new().fill_path(&icons().play, color)
}

pub(super) fn pause_icon(color: Color) -> Shape {
    Shape::new().stroke_path(&icons().pause, 2.0, LineCap::Round, color)
}

pub(super) fn volume_on_icon(color: Color) -> Shape {
    Shape::new().stroke_path(&icons().volume_on, 1.4, LineCap::Round, color)
}

pub(super) fn volume_off_icon(color: Color) -> Shape {
    Shape::new().stroke_path(&icons().volume_off, 1.4, LineCap::Round, color)
}
