use std::ops::{BitAnd, BitOr, BitOrAssign, Sub};

use ggez::{
    input::keyboard::KeyMods as GgezMods,
    winit::event::{ModifiersState, VirtualKeyCode},
};

macro_rules! key_codes {
    ($($name:ident),* $(,)?) => {
        /// Same variant names as winit's `VirtualKeyCode`, because keybinds are saved with them.
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
        pub enum KeyCode {
            $($name),*
        }

        impl KeyCode {
            #[cfg(test)]
            pub const ALL: &'static [KeyCode] = &[$(KeyCode::$name),*];
        }

        pub fn from_winit(key: VirtualKeyCode) -> KeyCode {
            return match key {
                $(VirtualKeyCode::$name => KeyCode::$name),*
            };
        }
    };
}

key_codes!(
    Key1,
    Key2,
    Key3,
    Key4,
    Key5,
    Key6,
    Key7,
    Key8,
    Key9,
    Key0,
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Escape,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    F13,
    F14,
    F15,
    F16,
    F17,
    F18,
    F19,
    F20,
    F21,
    F22,
    F23,
    F24,
    Snapshot,
    Scroll,
    Pause,
    Insert,
    Home,
    Delete,
    End,
    PageDown,
    PageUp,
    Left,
    Up,
    Right,
    Down,
    Back,
    Return,
    Space,
    Compose,
    Caret,
    Numlock,
    Numpad0,
    Numpad1,
    Numpad2,
    Numpad3,
    Numpad4,
    Numpad5,
    Numpad6,
    Numpad7,
    Numpad8,
    Numpad9,
    NumpadAdd,
    NumpadDivide,
    NumpadDecimal,
    NumpadComma,
    NumpadEnter,
    NumpadEquals,
    NumpadMultiply,
    NumpadSubtract,
    AbntC1,
    AbntC2,
    Apostrophe,
    Apps,
    Asterisk,
    At,
    Ax,
    Backslash,
    Calculator,
    Capital,
    Colon,
    Comma,
    Convert,
    Equals,
    Grave,
    Kana,
    Kanji,
    LAlt,
    LBracket,
    LControl,
    LShift,
    LWin,
    Mail,
    MediaSelect,
    MediaStop,
    Minus,
    Mute,
    MyComputer,
    NavigateForward,
    NavigateBackward,
    NextTrack,
    NoConvert,
    OEM102,
    Period,
    PlayPause,
    Plus,
    Power,
    PrevTrack,
    RAlt,
    RBracket,
    RControl,
    RShift,
    RWin,
    Semicolon,
    Slash,
    Sleep,
    Stop,
    Sysrq,
    Tab,
    Underline,
    Unlabeled,
    VolumeDown,
    VolumeUp,
    Wake,
    WebBack,
    WebFavorites,
    WebForward,
    WebHome,
    WebRefresh,
    WebSearch,
    WebStop,
    Yen,
    Copy,
    Paste,
    Cut,
);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct KeyMods(u8);

impl KeyMods {
    pub const NONE: KeyMods = KeyMods(0);
    pub const SHIFT: KeyMods = KeyMods(1);
    pub const CTRL: KeyMods = KeyMods(2);
    pub const ALT: KeyMods = KeyMods(4);
    pub const LOGO: KeyMods = KeyMods(8);

    pub const fn is_empty(self) -> bool {
        return self.0 == 0;
    }

    pub const fn contains(self, other: KeyMods) -> bool {
        return self.0 & other.0 == other.0;
    }

    pub const fn intersects(self, other: KeyMods) -> bool {
        return self.0 & other.0 != 0;
    }
}

impl BitOr for KeyMods {
    type Output = KeyMods;

    fn bitor(self, other: KeyMods) -> KeyMods {
        return KeyMods(self.0 | other.0);
    }
}

impl BitOrAssign for KeyMods {
    fn bitor_assign(&mut self, other: KeyMods) {
        self.0 |= other.0;
    }
}

impl KeyCode {
    pub fn modifier(self) -> Option<KeyMods> {
        return match self {
            KeyCode::LShift | KeyCode::RShift => Some(KeyMods::SHIFT),
            KeyCode::LControl | KeyCode::RControl => Some(KeyMods::CTRL),
            KeyCode::LAlt | KeyCode::RAlt => Some(KeyMods::ALT),
            KeyCode::LWin | KeyCode::RWin => Some(KeyMods::LOGO),
            _ => None,
        };
    }
}

impl BitAnd for KeyMods {
    type Output = KeyMods;

    fn bitand(self, other: KeyMods) -> KeyMods {
        return KeyMods(self.0 & other.0);
    }
}

impl Sub for KeyMods {
    type Output = KeyMods;

    fn sub(self, other: KeyMods) -> KeyMods {
        return KeyMods(self.0 & !other.0);
    }
}

pub fn from_winit_mods(state: ModifiersState) -> KeyMods {
    let mut mods = KeyMods::NONE;
    for (held, flag) in [
        (state.shift(), KeyMods::SHIFT),
        (state.ctrl(), KeyMods::CTRL),
        (state.alt(), KeyMods::ALT),
        (state.logo(), KeyMods::LOGO),
    ] {
        if held {
            mods |= flag;
        }
    }
    return mods;
}

pub fn from_ggez_mods(state: GgezMods) -> KeyMods {
    let mut mods = KeyMods::NONE;
    for (from, flag) in [
        (GgezMods::SHIFT, KeyMods::SHIFT),
        (GgezMods::CTRL, KeyMods::CTRL),
        (GgezMods::ALT, KeyMods::ALT),
        (GgezMods::LOGO, KeyMods::LOGO),
    ] {
        if state.contains(from) {
            mods |= flag;
        }
    }
    return mods;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mods_combine_like_flags() {
        let both = KeyMods::SHIFT | KeyMods::ALT;
        assert!(both.contains(KeyMods::SHIFT));
        assert!(!both.contains(KeyMods::SHIFT | KeyMods::CTRL));
        assert!(both.intersects(KeyMods::SHIFT | KeyMods::CTRL));
        assert_eq!(both - KeyMods::SHIFT, KeyMods::ALT);
    }

    #[test]
    fn winit_mods_convert() {
        let state = ModifiersState::SHIFT | ModifiersState::LOGO;
        assert_eq!(from_winit_mods(state), KeyMods::SHIFT | KeyMods::LOGO);
    }

    #[test]
    fn every_winit_key_converts() {
        assert_eq!(format!("{:?}", from_winit(VirtualKeyCode::LAlt)), "LAlt");
        assert_eq!(KeyCode::ALL.len(), 163);
    }
}
