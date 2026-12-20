use octamedic_core::amiga::clock::VideoStandard;
use rustuition::screen::Screen;

pub mod advance;
pub mod app;
pub mod audio_devices;
pub mod block_range;
pub mod chord;
pub mod clipboard;
pub mod copyright_bar;
pub mod cursor;
pub mod debug_console;
pub mod files;
pub mod fonts;
pub mod footer;
pub mod fullscreen;
pub mod header;
pub mod history;
pub mod icon;
pub mod keybinds;
pub mod keypad;
pub mod main;
pub mod main_view;
pub mod midi_devices;
pub mod mode;
pub mod pens;
pub mod profile_overlay;
pub mod profiling;
pub mod prompt;
pub mod screen_filters;
pub mod state;
pub mod status_bar;
pub mod title_bar;
pub mod transpose;
pub mod update_dialog;
pub mod window_shape;

// NTSC is the PAL screen with the bottom cut off, so the footer goes first
pub const fn screen(video: VideoStandard) -> Screen {
    return match video {
        VideoStandard::Pal => Screen::PAL_HIRES,
        VideoStandard::Ntsc => Screen::NTSC_HIRES,
    };
}
