use ratatui::layout::Rect;

use crate::pickers::SettingChoice;

#[derive(Clone, Debug)]
pub struct Picker {
    pub key: String,
    pub choices: Vec<SettingChoice>,
    pub cursor: usize,
}

#[derive(Clone, Debug)]
pub struct TextEdit {
    pub key: String,
    pub text: String,
    pub number: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    SaveBeforeQuit,
    SaveBeforeStart,
    UseDefaults,
}

impl Question {
    pub fn message(self) -> &'static str {
        return match self {
            Self::SaveBeforeQuit => "Save your changes before closing?",
            Self::SaveBeforeStart => "Save before starting?",
            Self::UseDefaults => "The settings file couldn't be read. Start from the defaults?",
        };
    }

    pub fn buttons(self) -> &'static [&'static str] {
        return match self {
            Self::SaveBeforeQuit | Self::SaveBeforeStart => &["Save", "Don't save", "Cancel"],
            Self::UseDefaults => &["Use defaults", "Quit"],
        };
    }
}

#[derive(Clone, Debug)]
pub struct ConfirmDialog {
    pub ask: Question,
    pub selected: usize,
}

#[derive(Clone, Debug)]
pub enum InputMode {
    Browse,
    Pick(Picker),
    Edit(TextEdit),
    Confirm(ConfirmDialog),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitTarget {
    Item(usize),
    Choice(usize),
    Button(usize),
}

pub type HitAreas = Vec<(Rect, HitTarget)>;
