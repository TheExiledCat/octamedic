use std::sync::atomic::{AtomicBool, Ordering};

use ggez::winit::{
    monitor::{MonitorHandle, VideoMode},
    window::{Fullscreen, Window},
};

use crate::crash_log;

/// A video mode as the monitor lists it: size in pixels, refresh rate in millihertz and bit depth.
pub type ModeSpec = ([u32; 2], u32, u16);

// 59.94 Hz and 60 Hz are the same rate to anyone, and the desktop and the low modes often
// disagree by that much
const SAME_REFRESH: u32 = 500;
const FOUR_BY_THREE: f32 = 4.0 / 3.0;

/// The smallest of `modes` that holds `needed` pixels, or none when they're all too small. Among
/// the ones that fit it goes for the desktop's refresh rate, then 32 bit colour, then the least
/// pixels, then a shape closest to 4:3 or the monitor's own. Gives the index in `modes`.
pub fn pick_mode(
    modes: &[ModeSpec],
    needed: [u32; 2],
    monitor: [u32; 2],
    desktop_refresh: Option<u32>,
) -> Option<usize> {
    let monitor_shape = shape(monitor);
    let rank = |&(size, refresh, depth): &ModeSpec| {
        let other_refresh =
            desktop_refresh.is_some_and(|rate| refresh.abs_diff(rate) > SAME_REFRESH);
        let off_shape = (shape(size) - FOUR_BY_THREE)
            .abs()
            .min((shape(size) - monitor_shape).abs());
        return (
            other_refresh,
            depth != 32,
            size[0] as u64 * size[1] as u64,
            (off_shape * 1000.0) as u32,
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

/// What to ask the window for, to bring it to the fullscreen state that's wanted.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Enter,
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Applied {
    Windowed,
    // the size of the screen the mode was picked for
    Fullscreen([u32; 2]),
}

/// Remembers what the window was last asked for, so it's asked again only when that's different:
/// the mode is picked again if the screen needs another size, but not every frame.
pub struct FullscreenState {
    applied: Option<Applied>,
}

impl Default for FullscreenState {
    fn default() -> Self {
        return Self {
            applied: Some(Applied::Windowed),
        };
    }
}

impl FullscreenState {
    /// Not knowing what state the window is in, after it's been toggled or taken out of
    /// fullscreen by something else, so the next step asks for the wanted state again.
    pub fn forget(&mut self) {
        self.applied = None;
    }

    pub fn step(&mut self, wanted: bool, needed: [u32; 2]) -> Option<Step> {
        let target = match wanted {
            true => Applied::Fullscreen(needed),
            false => Applied::Windowed,
        };
        if self.applied == Some(target) {
            return None;
        }
        self.applied = Some(target);
        return Some(match wanted {
            true => Step::Enter,
            false => Step::Leave,
        });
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
    let mut modes: Vec<VideoMode> = monitor.video_modes().collect();
    let specs: Vec<ModeSpec> = modes.iter().map(spec).collect();
    let monitor_size = monitor.size();
    let picked = pick_mode(
        &specs,
        needed,
        [monitor_size.width, monitor_size.height],
        monitor.refresh_rate_millihertz(),
    );
    match picked {
        Some(index) => {
            let mode = modes.swap_remove(index);
            note_once(format!(
                "Fullscreen at {}x{} for a {}x{} screen",
                mode.size().width,
                mode.size().height,
                needed[0],
                needed[1]
            ));
            window.set_fullscreen(Some(Fullscreen::Exclusive(mode)));
        }
        None => {
            note_once(describe_fallback(&monitor, needed));
            window.set_fullscreen(Some(Fullscreen::Borderless(Some(monitor))));
        }
    }
}

/// Back to the window, which also puts the monitor's mode back. winit on X11 doesn't do that when
/// the window goes away, so quitting has to call this first.
pub fn leave(window: &Window) {
    if window.fullscreen().is_some() {
        window.set_fullscreen(None);
    }
}

fn spec(mode: &VideoMode) -> ModeSpec {
    let size = mode.size();
    return (
        [size.width, size.height],
        mode.refresh_rate_millihertz(),
        mode.bit_depth(),
    );
}

fn describe_fallback(monitor: &MonitorHandle, needed: [u32; 2]) -> String {
    return format!(
        "Fullscreen: none of {}'s video modes hold {}x{}, so it's borderless on the desktop",
        monitor.name().unwrap_or_else(|| "the monitor".to_owned()),
        needed[0],
        needed[1]
    );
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
    use octamedic_core::amiga::clock::VideoStandard;

    use super::*;
    use crate::app::screen;

    const SCREEN: [u32; 2] = [640, 512];
    const MONITOR: [u32; 2] = [1920, 1080];

    fn pick(modes: &[ModeSpec], refresh: Option<u32>) -> Option<ModeSpec> {
        return pick_mode(modes, SCREEN, MONITOR, refresh).map(|index| modes[index]);
    }

    fn mode(width: u32, height: u32, hertz: u32) -> ModeSpec {
        return ([width, height], hertz * 1000, 32);
    }

    fn needed(video: VideoStandard) -> [u32; 2] {
        let [width, height] = screen(video).window_size(1.0);
        return [width.ceil() as u32, height.ceil() as u32];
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
    fn nothing_big_enough_means_borderless() {
        let modes = [mode(640, 480, 60), mode(800, 480, 60)];
        assert_eq!(pick(&modes, Some(60_000)), None);
        assert_eq!(pick(&[], None), None);
    }

    #[test]
    fn pal_and_ntsc_need_the_same_window() {
        // NTSC has fewer, taller pixels, and shows the same picture
        assert_eq!(needed(VideoStandard::Pal), SCREEN);
        assert_eq!(needed(VideoStandard::Ntsc), SCREEN);
        let modes = [mode(800, 600, 60), mode(640, 512, 60)];
        let pal = pick_mode(&modes, needed(VideoStandard::Pal), MONITOR, Some(60_000));
        let ntsc = pick_mode(&modes, needed(VideoStandard::Ntsc), MONITOR, Some(60_000));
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
        assert_eq!(fullscreen.step(true, SCREEN), Some(Step::Enter));
        assert_eq!(fullscreen.step(true, SCREEN), None);
        assert_eq!(fullscreen.step(false, SCREEN), Some(Step::Leave));
        assert_eq!(fullscreen.step(false, SCREEN), None);
    }

    #[test]
    fn a_new_screen_size_picks_the_mode_again() {
        let mut fullscreen = FullscreenState::default();
        assert_eq!(fullscreen.step(true, SCREEN), Some(Step::Enter));
        assert_eq!(fullscreen.step(true, [640, 400]), Some(Step::Enter));
        assert_eq!(fullscreen.step(true, [640, 400]), None);
    }

    #[test]
    fn forgetting_asks_again_for_either_state() {
        let mut fullscreen = FullscreenState::default();
        fullscreen.forget();
        assert_eq!(fullscreen.step(false, SCREEN), Some(Step::Leave));
        fullscreen.forget();
        assert_eq!(fullscreen.step(false, SCREEN), Some(Step::Leave));
        assert_eq!(fullscreen.step(false, SCREEN), None);
        fullscreen.forget();
        assert_eq!(fullscreen.step(true, SCREEN), Some(Step::Enter));
    }
}
