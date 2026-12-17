//! Pure UI composition root: titlebar + full-bleed canvas (+ floating `Tune` popover).

mod canvas;
mod dock;
pub mod scenes;
pub mod theme;
mod titlebar;
mod tune;

use rune::{Cursor, Cx, El, col};

use crate::state::AppState;

pub const TITLEBAR_H: f32 = theme::TITLEBAR_H;

pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    cx.press_cursor(Cursor::Pointer);
    let p = theme::palette();
    let window_size = cx.window_size();

    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(p.bg)
        .child(titlebar::titlebar(s, p))
        .child(canvas::canvas_view(s, window_size, p));

    if s.tune_open && !s.queue.is_empty() {
        root = root.child(tune::tune_popover(s, p));
    }

    root
}
