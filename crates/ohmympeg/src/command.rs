//! Typed UI/keyboard command enum and pure `key_to_command` mapping.

use std::path::PathBuf;

use ohmympeg_core::{ItemId, OutputFormat, ResizeMode};
use rune::{Key, KeyEvent};

use crate::state::ViewMode;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    OpenDialog,
    AddPaths(Vec<PathBuf>),
    SelectPrev,
    SelectNext,
    RemoveItem(ItemId),
    ClearQueue,
    SetFormat(OutputFormat),
    SetQuality(u8),
    ToggleLossless,
    SetResizeMode(ResizeMode),
    SetScalePercent(u16),
    RotateCw,
    ToggleFlipH,
    ToggleFlipV,
    ToggleStripMetadata,
    SetOutputDir(Option<PathBuf>),
    SetViewMode(ViewMode),
    ZoomBy(f32),
    ResetZoom,
    ToggleTune,
    ToggleMoreFormats,
    ConvertPrimary,
    SaveCopyAs,
    CopyImage,
    CopyCli(String),
    RevealOutput(PathBuf),
    DismissOverlayOrClear,
}

impl Command {
    /// High-frequency keyboard/tab transitions apply without spring delay.
    pub const fn is_instant(&self) -> bool {
        matches!(
            self,
            Self::ToggleTune
                | Self::SelectPrev
                | Self::SelectNext
                | Self::SetViewMode(_)
                | Self::ZoomBy(_)
                | Self::ResetZoom
        )
    }
}

/// Pure keyboard shortcut mapper (returns `None` for unhandled keys so focused text fields keep them).
pub fn key_to_command(ev: &KeyEvent, has_items: bool, has_multiple: bool) -> Option<Command> {
    if ev.mods.cmd {
        return match &ev.key {
            Key::Text(t) if t.eq_ignore_ascii_case("o") => Some(Command::OpenDialog),
            Key::Enter if has_items => Some(Command::ConvertPrimary),
            Key::Text(t) if t == "=" || t == "+" => Some(Command::ZoomBy(1.25)),
            Key::Text(t) if t == "-" => Some(Command::ZoomBy(0.8)),
            Key::Text(t) if t == "0" => Some(Command::ResetZoom),
            _ => None,
        };
    }

    match &ev.key {
        Key::Enter if has_items => Some(Command::ConvertPrimary),
        Key::Text(t) if t.eq_ignore_ascii_case("t") && has_items => Some(Command::ToggleTune),
        Key::Left if has_multiple => Some(Command::SelectPrev),
        Key::Right if has_multiple => Some(Command::SelectNext),
        Key::Text(t) if t == "1" => Some(Command::SetViewMode(ViewMode::Split)),
        Key::Text(t) if t == "2" => Some(Command::SetViewMode(ViewMode::After)),
        Key::Text(t) if t == "3" => Some(Command::SetViewMode(ViewMode::Before)),
        Key::Escape => Some(Command::DismissOverlayOrClear),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    #[test]
    fn maps_shortcuts_purely_based_on_queue_state() {
        let cmd_o = KeyEvent {
            key: Key::Text("o".into()),
            mods: Mods { cmd: true, ..Mods::NONE },
        };
        assert_eq!(key_to_command(&cmd_o, false, false), Some(Command::OpenDialog));

        let enter = KeyEvent { key: Key::Enter, mods: Mods::NONE };
        assert_eq!(key_to_command(&enter, false, false), None);
        assert_eq!(key_to_command(&enter, true, false), Some(Command::ConvertPrimary));

        let t_key = KeyEvent { key: Key::Text("T".into()), mods: Mods::NONE };
        assert_eq!(key_to_command(&t_key, false, false), None);
        assert_eq!(key_to_command(&t_key, true, false), Some(Command::ToggleTune));

        let left = KeyEvent { key: Key::Left, mods: Mods::NONE };
        assert_eq!(key_to_command(&left, true, false), None);
        assert_eq!(key_to_command(&left, true, true), Some(Command::SelectPrev));
    }
}
