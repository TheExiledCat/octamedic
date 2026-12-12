use std::{
    cmp::Reverse,
    sync::atomic::{AtomicBool, Ordering},
};

use ggez::winit::{
    monitor::{MonitorHandle, VideoMode},
    window::{Fullscreen, Window},
};
use octamedic_core::amiga::clock::VideoStandard;

use crate::{app::screen, crash_log};

// size in pixels, refresh rate in millihertz and bit depth
type ModeSpec = ([u32; 2], u32, u16);

// 59.94 Hz and 60 Hz count as the same rate
const SAME_REFRESH: u32 = 500;
const FOUR_BY_THREE: f32 = 4.0 / 3.0;
// shapes are compared in steps of a thousandth
const SHAPE_STEPS: f32 = 1000.0;

/// The pixels the whole screen takes at 1x, which is what the monitor's mode has to hold.
pub fn screen_pixels(video: VideoStandard) -> [u32; 2] {
    let [width, height] = screen(video).window_size(1.0);
    return [width.ceil() as u32, height.ceil() as u32];
}

// The index of the smallest of `modes` that holds `needed` pixels, or none when they're all too
// small. Among the ones that fit it goes for the desktop's refresh rate, then 32 bit colour, then
// the least pixels, then a shape closest to 4:3 or the monitor's. What's left is told apart by
// the modes themselves, so the order the monitor lists them in doesn't matter.
fn pick_mode(
    modes: &[ModeSpec],
    needed: [u32; 2],
    monitor: [u32; 2],
    desktop_refresh: Option<u32>,
) -> Option<usize> {
    // some platforms report 0 when they don't know
    let desktop_refresh = desktop_refresh.filter(|&rate| rate > 0);
    let monitor_shape = shape(monitor);
    let rank = |&(size, refresh, depth): &ModeSpec| {
        let distance = desktop_refresh.map_or(0, |rate| refresh.abs_diff(rate));
        let off_shape = (shape(size) - FOUR_BY_THREE)
            .abs()
            .min((shape(size) - monitor_shape).abs());
        return (
            distance > SAME_REFRESH,
            depth != 32,
            size[0] as u64 * size[1] as u64,
            (off_shape * SHAPE_STEPS) as u32,
            distance,
            size,
            Reverse(refresh),
            Reverse(depth),
        );
    };
    return modes
        .iter()
        .enumerate()
        .filter(|(_, (size, _, _))| size[0] >= needed[0] && size[1] >= needed[1])
        .min_by_key(|(_, mode)| rank(mode))
        .map(|(index, _)| index);
}

fn shape([width, height]: [u32; 2]) -> f32 {
    return width as f32 / height.max(1) as f32;
}

#[derive(Debug, PartialEq, Eq)]
pub enum FullscreenStep {
    Enter,
    Leave,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Applied {
    #[default]
    Windowed,
    // the size of the screen the mode was picked for
    Fullscreen([u32; 2]),
}

/// Remembers what the window was last asked for, so it's asked again only when that's different:
/// the mode is picked again if the screen needs another size, but not every frame.
pub struct FullscreenState {
    applied: Applied,
    // the window has been seen in fullscreen since it was last asked
    confirmed: bool,
}

impl Default for FullscreenState {
    fn default() -> Self {
        return Self {
            applied: Applied::Windowed,
            confirmed: false,
        };
    }
}

impl FullscreenState {
    pub fn step(&mut self, wanted: bool, needed: [u32; 2]) -> Option<FullscreenStep> {
        let target = match wanted {
            true => Applied::Fullscreen(needed),
            false => Applied::Windowed,
        };
        if self.applied == target {
            return None;
        }
        self.applied = target;
        self.confirmed = false;
        return Some(match wanted {
            true => FullscreenStep::Enter,
            false => FullscreenStep::Leave,
        });
    }

    /// Whether the window is out of the fullscreen it was asked for, which the system can do
    /// without being asked. A request the window was never seen to take up doesn't count, so a
    /// slow or refused mode change can't pass for the user leaving.
    pub fn left_by_system(&mut self, in_fullscreen: bool) -> bool {
        if !matches!(self.applied, Applied::Fullscreen(_)) {
            return false;
        }
        if in_fullscreen {
            self.confirmed = true;
            return false;
        }
        if !self.confirmed {
            return false;
        }
        self.applied = Applied::Windowed;
        self.confirmed = false;
        return true;
    }
}

/// Fullscreen at the lowest resolution the monitor has that fits `needed` pixels, so the monitor
/// does the scaling. Falls back to a borderless window over the desktop when there's no such
/// mode, and on Wayland, which has no exclusive fullscreen.
pub fn enter(window: &Window, needed: [u32; 2]) {
    let monitor = window.current_monitor();
    if on_wayland(window) {
        note_once("Wayland has no exclusive fullscreen, so fullscreen uses the desktop resolution");
        window.set_fullscreen(Some(Fullscreen::Borderless(monitor)));
        return;
    }
    let Some(monitor) = monitor else {
        note_once("Fullscreen: the window has no monitor, so it's borderless on the desktop");
        window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        return;
    };
    match exclusive_mode(&monitor, needed) {
        Some(mode) => {
            let size = mode.size();
            note_once(format!(
                "Fullscreen at {}x{} for a {}x{} screen",
                size.width, size.height, needed[0], needed[1]
            ));
            window.set_fullscreen(Some(Fullscreen::Exclusive(mode)));
        }
        None => {
            note_once(format!(
                "Fullscreen: {} has no video mode to use for {}x{}, so it's borderless on the desktop",
                monitor.name().unwrap_or_else(|| "the monitor".to_owned()),
                needed[0],
                needed[1]
            ));
            window.set_fullscreen(Some(Fullscreen::Borderless(Some(monitor))));
        }
    }
}

/// Back to the window, which also puts the monitor's mode back. The runners call this on every
/// way out, since the process can end before the window is dropped.
pub fn leave(window: &Window) {
    if window.fullscreen().is_some() {
        window.set_fullscreen(None);
    }
}

fn exclusive_mode(monitor: &MonitorHandle, needed: [u32; 2]) -> Option<VideoMode> {
    let mut modes: Vec<VideoMode> = monitor.video_modes().collect();
    let specs: Vec<ModeSpec> = modes.iter().map(spec).collect();
    let size = monitor.size();
    let index = pick_mode(
        &specs,
        needed,
        [size.width, size.height],
        monitor.refresh_rate_millihertz(),
    )?;
    let mode = modes.swap_remove(index);
    return mode_is_accepted(monitor, specs[index]).then_some(mode);
}

fn spec(mode: &VideoMode) -> ModeSpec {
    let size = mode.size();
    return (
        [size.width, size.height],
        mode.refresh_rate_millihertz(),
        mode.bit_depth(),
    );
}

// winit on Windows panics when the mode change fails, so the system gets asked first
#[cfg(windows)]
fn mode_is_accepted(monitor: &MonitorHandle, (size, millihertz, depth): ModeSpec) -> bool {
    use windows_sys::Win32::Graphics::Gdi::{
        CDS_TEST, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
        EnumDisplaySettingsExW,
    };

    let Some(name) = monitor.name() else {
        return false;
    };
    let device: Vec<u16> = name.encode_utf16().chain([0]).collect();
    for index in 0.. {
        let mut mode = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if unsafe { EnumDisplaySettingsExW(device.as_ptr(), index, &mut mode, 0) } == 0 {
            break;
        }
        let same = [mode.dmPelsWidth, mode.dmPelsHeight] == size
            && mode.dmDisplayFrequency * 1000 == millihertz
            && mode.dmBitsPerPel as u16 == depth;
        if same {
            let result = unsafe {
                ChangeDisplaySettingsExW(
                    device.as_ptr(),
                    &mode,
                    std::ptr::null_mut(),
                    CDS_TEST,
                    std::ptr::null(),
                )
            };
            return result == DISP_CHANGE_SUCCESSFUL;
        }
    }
    return false;
}

#[cfg(not(windows))]
fn mode_is_accepted(_monitor: &MonitorHandle, _mode: ModeSpec) -> bool {
    return true;
}

// the notes go in crash.log, and toggling shouldn't fill them up
fn note_once(line: impl Into<String>) {
    static NOTED: AtomicBool = AtomicBool::new(false);
    if !NOTED.swap(true, Ordering::Relaxed) {
        crash_log::note(line.into());
    }
}

#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
fn on_wayland(window: &Window) -> bool {
    use ggez::winit::platform::wayland::WindowExtWayland;
    return window.wayland_surface().is_some();
}

#[cfg(not(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
)))]
fn on_wayland(_window: &Window) -> bool {
    return false;
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: [u32; 2] = [640, 512];
    const MONITOR: [u32; 2] = [1920, 1080];

    fn pick(modes: &[ModeSpec], refresh: Option<u32>) -> Option<ModeSpec> {
        return pick_mode(modes, SCREEN, MONITOR, refresh).map(|index| modes[index]);
    }

    fn mode(width: u32, height: u32, hertz: u32) -> ModeSpec {
        return ([width, height], hertz * 1000, 32);
    }

    #[test]
    fn an_exact_fit_is_taken() {
        let modes = [
            mode(1024, 768, 60),
            mode(640, 512, 60),
            mode(1920, 1080, 60),
        ];
        assert_eq!(pick(&modes, Some(60_000)), Some(mode(640, 512, 60)));
    }

    #[test]
    fn the_next_size_up_when_nothing_fits_exactly() {
        // 640x480 is too short for the screen's 512 rows
        let modes = [
            mode(1920, 1080, 60),
            mode(640, 480, 60),
            mode(1024, 768, 60),
            mode(800, 600, 60),
            mode(1280, 1024, 60),
        ];
        assert_eq!(pick(&modes, Some(60_000)), Some(mode(800, 600, 60)));
    }

    #[test]
    fn the_desktops_refresh_rate_wins_over_a_smaller_size() {
        let modes = [mode(800, 600, 60), mode(1024, 768, 144), mode(800, 600, 75)];
        assert_eq!(pick(&modes, Some(144_000)), Some(mode(1024, 768, 144)));
        let same_size = [mode(800, 600, 60), mode(800, 600, 75)];
        assert_eq!(pick(&same_size, Some(75_000)), Some(mode(800, 600, 75)));
    }

    #[test]
    fn rates_a_hair_apart_count_as_the_same() {
        let modes = [mode(800, 600, 75), ([1024, 768], 59_940, 32)];
        assert_eq!(pick(&modes, Some(60_000)), Some(([1024, 768], 59_940, 32)));
    }

    #[test]
    fn any_rate_will_do_when_the_desktops_is_unknown() {
        let modes = [mode(1024, 768, 60), mode(800, 600, 75)];
        assert_eq!(pick(&modes, None), Some(mode(800, 600, 75)));
    }

    #[test]
    fn thirty_two_bit_colour_wins_over_a_smaller_size() {
        let modes = [([800, 600], 60_000, 16), ([1024, 768], 60_000, 32)];
        assert_eq!(pick(&modes, Some(60_000)), Some(([1024, 768], 60_000, 32)));
    }

    #[test]
    fn the_shape_breaks_a_tie_in_size() {
        // the same number of pixels, one 4:3 and one wide
        let modes = [mode(1152, 576, 60), mode(768, 864, 60), mode(864, 768, 60)];
        assert_eq!(pick(&modes, Some(60_000)), Some(mode(864, 768, 60)));
    }

    #[test]
    fn a_zero_refresh_rate_is_an_unknown_one() {
        let modes = [mode(1024, 768, 60), mode(800, 600, 75)];
        assert_eq!(pick(&modes, Some(0)), pick(&modes, None));
        let zero = [([1024, 768], 0, 32), mode(1024, 768, 60)];
        assert_eq!(pick(&zero, Some(0)), Some(mode(1024, 768, 60)));
    }

    #[test]
    fn equal_candidates_are_chosen_whatever_the_order() {
        let modes = [mode(800, 600, 60), mode(800, 600, 75), mode(800, 600, 50)];
        let mut reversed = modes;
        reversed.reverse();
        assert_eq!(pick(&modes, None), pick(&reversed, None));
        assert_eq!(pick(&modes, None), Some(mode(800, 600, 75)));
        assert_eq!(pick(&modes, Some(59_900)), Some(mode(800, 600, 60)));
    }

    #[test]
    fn nothing_big_enough_means_borderless() {
        let modes = [mode(640, 480, 60), mode(800, 480, 60)];
        assert_eq!(pick(&modes, Some(60_000)), None);
        assert_eq!(pick(&[], None), None);
    }

    #[test]
    fn pal_and_ntsc_need_the_same_window() {
        // NTSC has fewer, taller pixels, and shows the same picture
        assert_eq!(screen_pixels(VideoStandard::Pal), SCREEN);
        assert_eq!(screen_pixels(VideoStandard::Ntsc), SCREEN);
        let modes = [mode(800, 600, 60), mode(640, 512, 60)];
        let pal = pick_mode(
            &modes,
            screen_pixels(VideoStandard::Pal),
            MONITOR,
            Some(60_000),
        );
        let ntsc = pick_mode(
            &modes,
            screen_pixels(VideoStandard::Ntsc),
            MONITOR,
            Some(60_000),
        );
        assert_eq!(pal, ntsc);
    }

    #[test]
    fn a_different_size_picks_a_different_mode() {
        // for a screen that did differ, like a future lores one
        let modes = [mode(640, 400, 60), mode(800, 600, 60)];
        assert_eq!(
            pick_mode(&modes, [640, 400], MONITOR, Some(60_000)),
            Some(0)
        );
        assert_eq!(
            pick_mode(&modes, [640, 512], MONITOR, Some(60_000)),
            Some(1)
        );
    }

    #[test]
    fn it_asks_once_per_change() {
        let mut fullscreen = FullscreenState::default();
        assert_eq!(fullscreen.step(false, SCREEN), None);
        assert_eq!(fullscreen.step(true, SCREEN), Some(FullscreenStep::Enter));
        assert_eq!(fullscreen.step(true, SCREEN), None);
        assert_eq!(fullscreen.step(false, SCREEN), Some(FullscreenStep::Leave));
        assert_eq!(fullscreen.step(false, SCREEN), None);
    }

    #[test]
    fn a_new_screen_size_picks_the_mode_again() {
        let mut fullscreen = FullscreenState::default();
        assert_eq!(fullscreen.step(true, SCREEN), Some(FullscreenStep::Enter));
        assert_eq!(
            fullscreen.step(true, [640, 400]),
            Some(FullscreenStep::Enter)
        );
        assert_eq!(fullscreen.step(true, [640, 400]), None);
    }

    #[test]
    fn the_system_taking_the_window_out_is_noticed_once_it_was_seen_in() {
        let mut fullscreen = FullscreenState::default();
        assert!(!fullscreen.left_by_system(false));
        fullscreen.step(true, SCREEN);
        assert!(!fullscreen.left_by_system(true));
        assert!(fullscreen.left_by_system(false));
        assert!(!fullscreen.left_by_system(false));
        assert_eq!(fullscreen.step(false, SCREEN), None);
        assert_eq!(fullscreen.step(true, SCREEN), Some(FullscreenStep::Enter));
    }

    #[test]
    fn a_request_that_never_took_effect_is_not_the_system_leaving() {
        let mut fullscreen = FullscreenState::default();
        fullscreen.step(true, SCREEN);
        for _ in 0..100 {
            assert!(!fullscreen.left_by_system(false));
        }
        // still wanted, so it isn't asked again either
        assert_eq!(fullscreen.step(true, SCREEN), None);
    }

    #[test]
    fn a_slow_mode_change_is_waited_for() {
        let mut fullscreen = FullscreenState::default();
        fullscreen.step(true, SCREEN);
        assert!(!fullscreen.left_by_system(false));
        assert!(!fullscreen.left_by_system(false));
        assert!(!fullscreen.left_by_system(true));
        assert!(fullscreen.left_by_system(false));
    }

    #[test]
    fn asking_again_needs_a_new_confirmation() {
        let mut fullscreen = FullscreenState::default();
        fullscreen.step(true, SCREEN);
        fullscreen.left_by_system(true);
        fullscreen.step(true, [640, 400]);
        assert!(!fullscreen.left_by_system(false));
    }
}
