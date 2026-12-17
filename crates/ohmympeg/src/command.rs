//! Typed UI/keyboard command enum and pure `key_to_command` mapping.

use std::path::PathBuf;

use ohmympeg_core::{
    ArchiveFormat, AudioChannels, FrameImageFormat, ItemId, OutputFormat, ResizeMode,
    VideoAudioMode,
};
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
    SetVideoAudio(VideoAudioMode),
    SetAudioChannels(AudioChannels),
    SetAudioBitrate(u16),
    SetGifFps(u8),
    SetFrameFps(u32),
    SetFrameFormat(FrameImageFormat),
    SetArchiveFormat(ArchiveFormat),
    SetViewMode(ViewMode),
    TogglePlayback,
    ToggleVideoMute,
    StepVideoFrame(i32),
    SeekVideo(f64),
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
                | Self::TogglePlayback
                | Self::ToggleVideoMute
                | Self::StepVideoFrame(_)
                | Self::SeekVideo(_)
                | Self::ZoomBy(_)
                | Self::ResetZoom
        )
    }
}

/// Pure keyboard shortcut mapper (returns `None` for unhandled keys so focused text fields keep them).
pub fn key_to_command(
    ev: &KeyEvent,
    has_items: bool,
    has_multiple: bool,
    has_video_player: bool,
) -> Option<Command> {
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
        Key::Text(t) if t == " " && has_video_player => Some(Command::TogglePlayback),
        Key::Text(t) if t.eq_ignore_ascii_case("m") && has_video_player => {
            Some(Command::ToggleVideoMute)
        }
        Key::Text(t) if t == "," && has_video_player => Some(Command::StepVideoFrame(-1)),
        Key::Text(t) if t == "." && has_video_player => Some(Command::StepVideoFrame(1)),
        Key::Text(t) if t == "0" && has_video_player => Some(Command::SeekVideo(0.0)),
        Key::Text(t) if t.eq_ignore_ascii_case("t") && has_items => Some(Command::ToggleTune),
        Key::Left if has_multiple => Some(Command::SelectPrev),
        Key::Right if has_multiple => Some(Command::SelectNext),
        Key::Text(t) if t == "1" => Some(Command::SetViewMode(ViewMode::Split)),
        Key::Text(t) if t == "2" => Some(Command::SetViewMode(ViewMode::SideBySide)),
        Key::Text(t) if t == "3" => Some(Command::SetViewMode(ViewMode::After)),
        Key::Text(t) if t == "4" => Some(Command::SetViewMode(ViewMode::Before)),
        Key::Escape => Some(Command::DismissOverlayOrClear),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    #[test]
    fn maps_shortcuts_purely_based_on_queue_and_video_state() {
        let cmd_o = KeyEvent {
            key: Key::Text("o".into()),
            mods: Mods { cmd: true, ..Mods::NONE },
        };
        assert_eq!(key_to_command(&cmd_o, false, false, false), Some(Command::OpenDialog));

        let enter = KeyEvent { key: Key::Enter, mods: Mods::NONE };
        assert_eq!(key_to_command(&enter, false, false, false), None);
        assert_eq!(key_to_command(&enter, true, false, false), Some(Command::ConvertPrimary));

        let space = KeyEvent { key: Key::Text(" ".into()), mods: Mods::NONE };
        assert_eq!(key_to_command(&space, true, false, false), None);
        assert_eq!(key_to_command(&space, true, false, true), Some(Command::TogglePlayback));

        let m_key = KeyEvent { key: Key::Text("m".into()), mods: Mods::NONE };
        assert_eq!(key_to_command(&m_key, true, false, true), Some(Command::ToggleVideoMute));

        let side_key = KeyEvent { key: Key::Text("2".into()), mods: Mods::NONE };
        assert_eq!(
            key_to_command(&side_key, true, false, true),
            Some(Command::SetViewMode(ViewMode::SideBySide))
        );
    }
}
