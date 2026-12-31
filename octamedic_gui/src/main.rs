// a GUI program on Windows, so it doesn't open a console window first
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::{convert::Infallible, path::PathBuf};

use ggez::{
    Context, ContextBuilder, GameError, GameResult,
    conf::{Backend, WindowMode, WindowSetup},
    event,
    winit::{
        dpi::{PhysicalPosition, PhysicalSize},
        monitor::MonitorHandle,
        window::Window,
    },
};
use octamedic_config::{Config, GraphicsBackend, LoadedConfig};
use octamedic_core::{amiga::clock::VideoStandard, data::project::OctamedicProject};
use rustuition::screen::Screen;

use crate::{
    app::{
        app::App,
        files::{self, shortcuts::ShortcutsConfig},
        icon, screen,
    },
    ggez_runner::GgezRunner,
};

mod alert;
mod app;
mod crash_log;
mod framework;
mod ggez_runner;
#[cfg(target_os = "macos")]
mod macos;
mod software;
#[cfg(windows)]
mod system_keys;

// just the file's name in the error, a whole path doesn't fit in the notification bar
fn load_project() -> Result<OctamedicProject, String> {
    let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) else {
        return Ok(OctamedicProject::new());
    };
    return files::load_module(&path)
        .map(|(project, _)| project)
        .map_err(|error| {
            let name = path.file_name().unwrap_or(path.as_os_str());
            format!("Couldn't open {}: {error}", name.to_string_lossy())
        });
}

// window points per screen pixel across; screen pixels are twice as tall
pub const WINDOW_SCALE: f32 = 2.0;
// how much of the monitor the window can start out on, leaving room for the menu bar, taskbar or
// dock, which winit doesn't tell us about
const MONITOR_SHARE: f32 = 0.9;

// lets someone whose window won't open try another backend without finding config.toml
const GRAPHICS_VARIABLE: &str = "OCTAMEDIC_GRAPHICS";

fn main() {
    crash_log::log_panics();
    crash_log::log_records();
    // shown once the window's open, there's no console to print them to on Windows
    let mut errors = Vec::new();
    if let Err(error) = files::initialize() {
        errors.push(format!("Couldn't create OctaMEDIC's folders: {error}"));
    }
    let LoadedConfig {
        config,
        path: config_path,
        error: config_error,
    } = Config::load();
    if let Some(error) = config_error {
        errors.push(error);
    }
    // loaded again by the file browser, this is for reporting what's wrong with the file
    if let (_, Some(error)) = ShortcutsConfig::load() {
        errors.push(error);
    }
    let graphics = graphics_backend(&config, &mut errors);
    crash_log::note(format!("Graphics backend asked for: {graphics}"));
    let project = load_project().unwrap_or_else(|error| {
        errors.push(error);
        OctamedicProject::new()
    });
    for error in &errors {
        crash_log::note(error.clone());
    }
    // only comes back if the window couldn't open
    let Err(error) = run(project, config, graphics, config_path, &errors);
    let mut message = error.to_string();
    if graphics != GraphicsBackend::Software {
        message.push_str(
            "\nIf this keeps happening, try the software renderer: set graphics = \"software\" in config.toml (see docs/SUPPORT.md).",
        );
    }
    crash_log::log_error(&message);
    std::process::exit(1);
}

fn graphics_backend(config: &Config, errors: &mut Vec<String>) -> GraphicsBackend {
    let Ok(name) = std::env::var(GRAPHICS_VARIABLE) else {
        return config.graphics;
    };
    return name.parse().unwrap_or_else(|error| {
        errors.push(format!("{GRAPHICS_VARIABLE}: {error}"));
        config.graphics
    });
}

fn ggez_backend(graphics: GraphicsBackend) -> Backend {
    return match graphics {
        // never asked of ggez, run goes to the software runner first
        GraphicsBackend::Auto | GraphicsBackend::Software => Backend::All,
        GraphicsBackend::Vulkan => Backend::Vulkan,
        GraphicsBackend::Metal => Backend::Metal,
        GraphicsBackend::Dx12 => Backend::Dx12,
        GraphicsBackend::Gl => Backend::Gl,
    };
}

fn run(
    project: OctamedicProject,
    config: Config,
    graphics: GraphicsBackend,
    config_path: Option<PathBuf>,
    errors: &[String],
) -> GameResult<Infallible> {
    if graphics == GraphicsBackend::Software {
        return software::run_software(project, config, config_path, errors);
    }
    let [width, height] = screen(config.video).window_size(WINDOW_SCALE);
    let mode = WindowMode {
        maximized: false,
        fullscreen_type: ggez::conf::FullscreenType::Windowed,
        borderless: false,
        width,
        height,
        resizable: true,
        // shown by open_window, once it knows the monitor
        visible: false,
        // keeps its size in points when moved to a monitor with more or fewer pixels per point
        resize_on_scale_factor_change: true,
        ..Default::default()
    };
    let (mut ctx, event_loop) = ContextBuilder::new("OctaMEDIC", "Amano Rosuko")
        .window_mode(mode)
        // vsync queues frames and the pointer ends up trailing the mouse, so App paces itself
        .window_setup(WindowSetup::default().title("OctaMEDIC").vsync(false))
        .backend(ggez_backend(graphics))
        .build()?;
    #[cfg(target_os = "macos")]
    macos::ask_before_quitting();
    open_window(&mut ctx, mode, config.video)?;
    #[cfg(windows)]
    system_keys::keep_menu_closed(ctx.gfx.window());
    let drawable_size = ggez_runner::drawable_size(&ctx);
    let renderer = match graphics {
        GraphicsBackend::Auto => "GPU, backend picked automatically".to_owned(),
        backend => format!("GPU, {backend}"),
    };
    let app = App::new(
        drawable_size,
        &renderer,
        project,
        config,
        config_path,
        errors.to_vec(),
    )
    .map_err(|error| GameError::ResourceLoadError(error.to_string()))?;
    let runner = GgezRunner::new(&mut ctx, app)?;
    icon::set_window_icons(ctx.gfx.window())?;
    if let Err(error) = framework::system_clipboard::install() {
        crash_log::note(error);
    }
    event::run(ctx, event_loop, runner);
}

/// Where a new window goes and how big it is, both in physical pixels.
pub struct Placement {
    pub size: [f32; 2],
    pub position: Option<PhysicalPosition<i32>>,
}

// sizes are in physical pixels, so a 2x display (Retina) needs twice as many for the same size
pub fn start_placement(window: &Window, video: VideoStandard) -> Placement {
    let screen = screen(video);
    let most = WINDOW_SCALE * window.scale_factor() as f32;
    let [frame_width, frame_height] = frame_size(window);
    let monitor = window
        .current_monitor()
        .or_else(|| window.primary_monitor());
    let space = monitor.as_ref().map(|monitor| {
        let size = monitor.size();
        [
            size.width as f32 * MONITOR_SHARE - frame_width,
            size.height as f32 * MONITOR_SHARE - frame_height,
        ]
    });
    let size = screen.window_size(start_scale(screen, most, space));
    let position = monitor.map(|monitor| {
        let outer = [size[0] + frame_width, size[1] + frame_height];
        centered(&monitor, outer)
    });
    return Placement { size, position };
}

pub fn place_window(window: &Window, video: VideoStandard) {
    let Placement {
        size: [width, height],
        position,
    } = start_placement(window, video);
    if let Some(position) = position {
        window.set_outer_position(position);
    }
    window.set_inner_size(PhysicalSize::new(width as u32, height as u32));
}

fn open_window(ctx: &mut Context, mode: WindowMode, video: VideoStandard) -> GameResult {
    let Placement {
        size: [width, height],
        position,
    } = start_placement(ctx.gfx.window(), video);
    if let Some(position) = position {
        ctx.gfx.set_window_position(position)?;
    }
    return ctx.gfx.set_mode(WindowMode {
        width,
        height,
        visible: true,
        ..mode
    });
}

// the title bar and borders, which the window's size doesn't count
fn frame_size(window: &Window) -> [f32; 2] {
    let (outer, inner) = (window.outer_size(), window.inner_size());
    return [
        outer.width.saturating_sub(inner.width) as f32,
        outer.height.saturating_sub(inner.height) as f32,
    ];
}

// the screen's scaled to fit the window, so any size that fits will do
fn start_scale(screen: Screen, most: f32, space: Option<[f32; 2]>) -> f32 {
    let [width, height] = screen.window_size(1.0);
    let fit = space.map_or(most, |[space_width, space_height]| {
        (space_width / width).min(space_height / height)
    });
    return most.min(fit).max(1.0);
}

fn centered(monitor: &MonitorHandle, size: [f32; 2]) -> PhysicalPosition<i32> {
    let (position, area) = (monitor.position(), monitor.size());
    let offset = |area: u32, size: f32| ((area as f32 - size) / 2.0).max(0.0) as i32;
    return PhysicalPosition::new(
        position.x + offset(area.width, size[0]),
        position.y + offset(area.height, size[1]),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Screen = Screen::PAL_HIRES;

    #[test]
    fn start_scale_is_the_most_that_fits() {
        // a 5K display at 2x, with the space it leaves for 2x points (4)
        assert_eq!(start_scale(SCREEN, 4.0, Some([4608.0, 2536.0])), 4.0);
        // a 13" MacBook at 2x is too short for 4
        assert_eq!(start_scale(SCREEN, 4.0, Some([2646.0, 1664.0])), 3.25);
        // 1080p at 1x, too short for 2
        assert_eq!(
            start_scale(SCREEN, 2.0, Some([1712.0, 941.0])),
            941.0 / 512.0
        );
    }

    #[test]
    fn start_scale_needs_not_be_whole() {
        // 125% Windows scaling
        assert_eq!(start_scale(SCREEN, 2.5, Some([3000.0, 3000.0])), 2.5);
    }

    #[test]
    fn start_scale_without_a_monitor() {
        assert_eq!(start_scale(SCREEN, 4.0, None), 4.0);
    }

    #[test]
    fn start_scale_at_least_one() {
        assert_eq!(start_scale(SCREEN, 2.0, Some([300.0, 200.0])), 1.0);
    }
}
