use std::{
    convert::Infallible,
    num::NonZeroU32,
    path::PathBuf,
    time::{Duration, Instant},
};

use ggez::{
    GameError, GameResult,
    winit::{
        dpi::{LogicalPosition, PhysicalSize},
        event::{ElementState, Event, KeyboardInput, MouseScrollDelta, TouchPhase, WindowEvent},
        event_loop::{ControlFlow, EventLoop},
        window::{Window, WindowBuilder},
    },
};
use octamedic_config::Config;
use octamedic_core::data::project::OctamedicProject;
use rustuition::{
    profiler::{Outcome, Phase},
    screen::Viewport,
};

use crate::{
    WINDOW_SCALE,
    app::{
        app::{App, Host, next_frame_time},
        icon, screen,
    },
    crash_log,
    framework::{
        event::{MouseButton, from_winit_button},
        keys::{self, KeyCode, KeyMods},
        system_clipboard,
    },
    place_window,
};

/// What the window's events turn into, which is `App`'s methods.
pub trait Input {
    fn key_down(&mut self, key: Option<KeyCode>, repeat: bool);
    fn key_up(&mut self, key: Option<KeyCode>);
    fn text(&mut self, character: char);
    fn modifiers_changed(&mut self, mods: KeyMods);
    fn mouse_moved(&mut self, x: f32, y: f32);
    fn mouse_button(&mut self, button: MouseButton, pressed: bool, x: f32, y: f32);
    fn wheel(&mut self, delta: [f32; 2]);
    fn resized(&mut self, drawable_size: [f32; 2]);
    fn focus_lost(&mut self);
    fn close_requested(&mut self) -> bool;
}

impl Input for App {
    fn key_down(&mut self, key: Option<KeyCode>, repeat: bool) {
        App::key_down(self, key, repeat);
    }

    fn key_up(&mut self, key: Option<KeyCode>) {
        App::key_up(self, key);
    }

    fn text(&mut self, character: char) {
        App::text(self, character);
    }

    fn modifiers_changed(&mut self, mods: KeyMods) {
        App::modifiers_changed(self, mods);
    }

    fn mouse_moved(&mut self, x: f32, y: f32) {
        App::mouse_moved(self, x, y);
    }

    fn mouse_button(&mut self, button: MouseButton, pressed: bool, x: f32, y: f32) {
        App::mouse_button(self, button, pressed, x, y);
    }

    fn wheel(&mut self, delta: [f32; 2]) {
        App::wheel(self, delta);
    }

    fn resized(&mut self, drawable_size: [f32; 2]) {
        App::resized(self, drawable_size);
    }

    fn focus_lost(&mut self) {
        App::focus_lost(self);
    }

    fn close_requested(&mut self) -> bool {
        return App::close_requested(self);
    }
}

/// Whether the event loop goes on.
#[derive(Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Quit,
}

/// Does what ggez's event loop does with winit's window events, so the app can't tell which
/// runner it's in.
#[derive(Default)]
pub struct Translator {
    // ggez works out repeats from the scancodes: the same one pressed again with no release of
    // any key in between
    last_scancode: Option<u32>,
    current_scancode: Option<u32>,
    // the mouse events don't carry a position of their own
    cursor: [f32; 2],
}

impl Translator {
    pub fn handle(
        &mut self,
        input: &mut impl Input,
        event: &WindowEvent,
        scale_factor: f64,
    ) -> Flow {
        match *event {
            WindowEvent::Resized(size) => input.resized(size_array(size)),
            WindowEvent::ScaleFactorChanged {
                ref new_inner_size, ..
            } => input.resized(size_array(**new_inner_size)),
            WindowEvent::CloseRequested => {
                if input.close_requested() {
                    return Flow::Quit;
                }
            }
            WindowEvent::Focused(false) => input.focus_lost(),
            WindowEvent::ReceivedCharacter(character) => input.text(character),
            WindowEvent::ModifiersChanged(mods) => {
                input.modifiers_changed(keys::from_winit_mods(mods))
            }
            WindowEvent::KeyboardInput {
                input:
                    KeyboardInput {
                        state,
                        scancode,
                        virtual_keycode,
                        ..
                    },
                ..
            } => {
                let key = virtual_keycode.map(keys::from_winit);
                match state {
                    ElementState::Pressed => {
                        self.last_scancode = self.current_scancode;
                        self.current_scancode = Some(scancode);
                        let repeat = self.last_scancode.is_some()
                            && self.last_scancode == self.current_scancode;
                        input.key_down(key, repeat);
                    }
                    ElementState::Released => {
                        self.current_scancode = None;
                        input.key_up(key);
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let [x, y] = match delta {
                    MouseScrollDelta::LineDelta(x, y) => [x, y],
                    MouseScrollDelta::PixelDelta(position) => {
                        let LogicalPosition { x, y } = position.to_logical::<f32>(scale_factor);
                        [x, y]
                    }
                };
                input.wheel([x, y]);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if let Some(button) = from_winit_button(button) {
                    let [x, y] = self.cursor;
                    input.mouse_button(button, state == ElementState::Pressed, x, y);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = [position.x as f32, position.y as f32];
                input.mouse_moved(self.cursor[0], self.cursor[1]);
            }
            // like ggez, a touch is the left button
            WindowEvent::Touch(touch) => {
                self.cursor = [touch.location.x as f32, touch.location.y as f32];
                let [x, y] = self.cursor;
                match touch.phase {
                    TouchPhase::Started => input.mouse_button(MouseButton::Left, true, x, y),
                    TouchPhase::Moved => input.mouse_moved(x, y),
                    TouchPhase::Ended | TouchPhase::Cancelled => {
                        input.mouse_button(MouseButton::Left, false, x, y)
                    }
                }
            }
            _ => {}
        }
        return Flow::Continue;
    }
}

/// softbuffer's pixels are 0x00RRGGBB.
pub fn pack(pixel: [u8; 3]) -> u32 {
    let [red, green, blue] = pixel.map(u32::from);
    return red << 16 | green << 8 | blue;
}

/// Where each window pixel of the viewport gets its colour from, nearest neighbour. Worked out
/// once per window, viewport or frame size, not every frame.
#[derive(Debug, PartialEq)]
pub struct Scaler {
    window: [usize; 2],
    source: [usize; 2],
    viewport: [f32; 4],
    // the viewport's top left in the window, after rounding and clipping to it
    left: usize,
    top: usize,
    // for each window column and row inside the viewport, the frame's
    columns: Vec<usize>,
    rows: Vec<usize>,
}

impl Scaler {
    pub fn new(viewport: Viewport, source: [usize; 2], window: [usize; 2]) -> Self {
        let Viewport { x, y, w, h } = viewport;
        let (left, columns) = Self::axis(x, w, source[0], window[0]);
        let (top, rows) = Self::axis(y, h, source[1], window[1]);
        return Self {
            window,
            source,
            viewport: [x, y, w, h],
            left,
            top,
            columns,
            rows,
        };
    }

    pub fn fits(&self, viewport: Viewport, source: [usize; 2], window: [usize; 2]) -> bool {
        let Viewport { x, y, w, h } = viewport;
        return self.window == window && self.source == source && self.viewport == [x, y, w, h];
    }

    // the window pixels from `start` that are mostly inside `start..start + length`, and the
    // source pixel under the middle of each
    fn axis(start: f32, length: f32, source: usize, window: usize) -> (usize, Vec<usize>) {
        if source == 0 || !(length > 0.0) {
            return (0, Vec::new());
        }
        let first = start.round().clamp(0.0, window as f32) as usize;
        let end = (start + length).round().clamp(0.0, window as f32) as usize;
        let indices = (first..end)
            .map(|pixel| {
                let across = (pixel as f32 + 0.5 - start) / length;
                return ((across * source as f32) as usize).min(source - 1);
            })
            .collect();
        return (first, indices);
    }

    /// Fills `buffer`, the window's pixels, with black and the frame scaled into the viewport.
    pub fn draw(&self, frame: &[[u8; 3]], buffer: &mut [u32]) {
        buffer.fill(0);
        self.draw_rows(frame, buffer, 0, self.rows.len());
    }

    /// Writes only the `regions` from [`bands`](Self::bands), leaving the rest of `buffer` as it was.
    pub fn draw_regions(&self, frame: &[[u8; 3]], buffer: &mut [u32], regions: &[Region]) {
        for region in regions {
            self.draw_rows(frame, buffer, region.y - self.top, region.height);
        }
    }

    /// The viewport as a region, or none when nothing of it is inside the window.
    pub fn viewport_region(&self) -> Option<Region> {
        if self.columns.is_empty() || self.rows.is_empty() {
            return None;
        }
        return Some(Region {
            x: self.left,
            y: self.top,
            width: self.columns.len(),
            height: self.rows.len(),
        });
    }

    /// The window regions to rewrite when the source rows marked in `changed` differ, with
    /// neighbouring rows merged into one region.
    pub fn bands(&self, changed: &[bool]) -> Vec<Region> {
        let mut regions: Vec<Region> = Vec::new();
        if self.columns.is_empty() {
            return regions;
        }
        for (index, &source_row) in self.rows.iter().enumerate() {
            if !changed.get(source_row).copied().unwrap_or(true) {
                continue;
            }
            let y = self.top + index;
            match regions.last_mut() {
                Some(last) if last.y + last.height == y => last.height += 1,
                _ => regions.push(Region {
                    x: self.left,
                    y,
                    width: self.columns.len(),
                    height: 1,
                }),
            }
        }
        return regions;
    }

    // `count` viewport rows from `first`
    fn draw_rows(&self, frame: &[[u8; 3]], buffer: &mut [u32], first: usize, count: usize) {
        let width = self.window[0];
        if self.columns.is_empty() || buffer.len() < width * self.window[1] {
            return;
        }
        for index in first..first + count {
            let source_row = self.rows[index];
            let start = (self.top + index) * width + self.left;
            let end = start + self.columns.len();
            if index > 0 && self.rows[index - 1] == source_row {
                // the row above is already right, written now or kept from the last frame
                let (above, here) = buffer.split_at_mut(start);
                let count = self.columns.len();
                here[..count].copy_from_slice(&above[start - width..][..count]);
                continue;
            }
            let row = &frame[source_row * self.source[0]..][..self.source[0]];
            for (target, &column) in buffer[start..end].iter_mut().zip(&self.columns) {
                *target = pack(row[column]);
            }
        }
    }
}

/// A rectangle of window pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl Region {
    fn damage(&self) -> Option<softbuffer::Rect> {
        return Some(softbuffer::Rect {
            x: u32::try_from(self.x).ok()?,
            y: u32::try_from(self.y).ok()?,
            width: NonZeroU32::new(u32::try_from(self.width).ok()?)?,
            height: NonZeroU32::new(u32::try_from(self.height).ok()?)?,
        });
    }
}

/// Which rows of `current` differ from `previous`, or none when they can't be compared.
pub fn changed_rows(current: &[[u8; 3]], previous: &[[u8; 3]], width: usize) -> Option<Vec<bool>> {
    if width == 0 || current.len() != previous.len() {
        return None;
    }
    let rows = current
        .chunks_exact(width)
        .zip(previous.chunks_exact(width));
    return Some(rows.map(|(now, before)| now != before).collect());
}

/// What to do with a painted frame.
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    /// Nothing changed, so the window already shows it.
    Skip,
    /// Clear and write the whole window, present all of it.
    Full,
    /// Write and present only these regions; the rest of the buffer has to be the last frame.
    Bands(Vec<Region>),
}

impl Plan {
    /// A buffer that isn't the last one presented has older pixels than the bands assume. softbuffer
    /// calls the last one age 1; the older ones would need the changes of several frames.
    pub fn for_age(self, age: u8) -> Plan {
        return match self {
            Plan::Bands(_) if age != 1 => Plan::Full,
            plan => plan,
        };
    }
}

/// Whether the window still shows the last painted frame, laid out like the next one.
#[derive(Default)]
pub struct Shown {
    valid: bool,
}

impl Shown {
    /// After anything that can leave the window's pixels lost or different: a resize, an expose,
    /// a failed present.
    pub fn forget(&mut self) {
        self.valid = false;
    }

    pub fn remember(&mut self) {
        self.valid = true;
    }

    /// `changed` is the source rows that differ from the last frame, none when that isn't known
    /// (the filters are on). `same_layout` is whether `scaler` is the one the last frame used.
    pub fn plan(&self, scaler: &Scaler, same_layout: bool, changed: Option<&[bool]>) -> Plan {
        if !self.valid || !same_layout {
            return Plan::Full;
        }
        let Some(changed) = changed else {
            return match scaler.viewport_region() {
                Some(viewport) => Plan::Bands(vec![viewport]),
                None => Plan::Full,
            };
        };
        let bands = scaler.bands(changed);
        if bands.is_empty() {
            return Plan::Skip;
        }
        return Plan::Bands(bands);
    }
}

// vsync's off, so frames get paced to the Amiga's frame rate here, like `App` does for ggez. it
// keeps a fixed schedule, so a late frame restarts it instead of catching up
struct Pacer {
    next: Instant,
}

impl Pacer {
    // whether the frame was late
    fn after_frame(&mut self, now: Instant, period: Duration) -> bool {
        let schedule = next_frame_time(self.next, period, now);
        self.next = schedule.at;
        return schedule.late;
    }
}

struct Shell {
    window: Window,
    quit_requested: bool,
}

impl Host for Shell {
    fn window(&self) -> &Window {
        return &self.window;
    }

    fn drawable_size(&self) -> [f32; 2] {
        return size_array(self.window.inner_size());
    }

    fn set_title(&mut self, title: &str) {
        self.window.set_title(&format!("{title} software"));
    }

    fn request_quit(&mut self) {
        self.quit_requested = true;
    }
}

fn size_array(size: PhysicalSize<u32>) -> [f32; 2] {
    return [size.width as f32, size.height as f32];
}

// field order matters: the surface has to go before the window it draws on
struct SoftwareRunner {
    surface: softbuffer::Surface,
    _context: softbuffer::Context,
    shell: Shell,
    app: App,
    translator: Translator,
    scaler: Option<Scaler>,
    // what the surface was last made
    surface_size: [u32; 2],
    shown: Shown,
    // the OS asks for redraws too (an uncovered window), and those come as the same event
    redraw_asked: bool,
    pacer: Pacer,
}

impl SoftwareRunner {
    fn resize_surface(&mut self, size: [u32; 2]) {
        self.surface_size = size;
        self.shown.forget();
        if let [Some(width), Some(height)] = size.map(NonZeroU32::new) {
            if let Err(error) = self.surface.resize(width, height) {
                crash_log::note(format!("Couldn't resize the software surface: {error}"));
            }
        }
    }

    fn frame(&mut self) {
        self.app.update(&mut self.shell);
        self.draw();
        let now = Instant::now();
        let period = Duration::from_secs(1) / self.app.video().clock().frame_rate;
        let late = self.pacer.after_frame(now, period);
        self.app.end_frame(now, late);
    }

    fn draw(&mut self) {
        let [width, height] = self.surface_size;
        if width == 0 || height == 0 {
            self.shown.forget();
            return;
        }
        self.app.paint_frame();
        let frame = self.app.frame();
        let window = [width as usize, height as usize];
        let source = [frame.width() as usize, frame.height() as usize];
        let viewport = self.app.viewport();
        let (scaler, same_layout) = match self.scaler.take() {
            Some(scaler) if scaler.fits(viewport, source, window) => (scaler, true),
            _ => (Scaler::new(viewport, source, window), false),
        };
        let changed = self.app.previous_frame().and_then(|previous| {
            return changed_rows(frame.pixels(), previous.pixels(), source[0]);
        });
        let plan = self.shown.plan(&scaler, same_layout, changed.as_deref());
        let mut outcome = Outcome::Skipped;
        if plan != Plan::Skip {
            match self.surface.buffer_mut() {
                Ok(mut buffer) => {
                    let plan = plan.for_age(buffer.age());
                    let shown = match &plan {
                        Plan::Bands(regions) => {
                            scaler.draw_regions(frame.pixels(), &mut buffer, regions);
                            let damage: Option<Vec<_>> =
                                regions.iter().map(Region::damage).collect();
                            outcome =
                                Outcome::Damaged(regions.iter().map(|r| r.height as u32).sum());
                            self.app.lap(Phase::Scale);
                            match damage {
                                Some(damage) => buffer.present_with_damage(&damage),
                                None => buffer.present(),
                            }
                        }
                        _ => {
                            scaler.draw(frame.pixels(), &mut buffer);
                            outcome = Outcome::Full;
                            self.app.lap(Phase::Scale);
                            buffer.present()
                        }
                    };
                    match shown {
                        Ok(()) => self.shown.remember(),
                        Err(error) => {
                            self.shown.forget();
                            crash_log::note(format!("Couldn't show the software frame: {error}"));
                        }
                    }
                }
                Err(error) => {
                    self.shown.forget();
                    crash_log::note(format!("Couldn't get the software buffer: {error}"));
                }
            }
        }
        self.scaler = Some(scaler);
        self.app.set_outcome(outcome);
        self.app.lap(Phase::Present);
    }

    fn event(&mut self, event: Event<()>, control_flow: &mut ControlFlow) {
        *control_flow = ControlFlow::WaitUntil(self.pacer.next);
        match event {
            Event::WindowEvent { event, .. } => {
                let scale_factor = self.shell.window.scale_factor();
                if self.translator.handle(&mut self.app, &event, scale_factor) == Flow::Quit {
                    *control_flow = ControlFlow::Exit;
                    return;
                }
                match event {
                    WindowEvent::Focused(_) => self.shown.forget(),
                    WindowEvent::Resized(size) => self.resize_surface([size.width, size.height]),
                    WindowEvent::ScaleFactorChanged { new_inner_size, .. } => {
                        self.resize_surface([new_inner_size.width, new_inner_size.height])
                    }
                    _ => {}
                }
            }
            Event::MainEventsCleared => {
                if Instant::now() >= self.pacer.next {
                    self.redraw_asked = true;
                    self.shell.window.request_redraw();
                }
            }
            Event::RedrawRequested(_) => {
                if !self.redraw_asked {
                    self.shown.forget();
                }
                self.redraw_asked = false;
                self.frame();
                if self.shell.quit_requested && self.app.close_requested() {
                    *control_flow = ControlFlow::Exit;
                    return;
                }
                self.shell.quit_requested = false;
                *control_flow = ControlFlow::WaitUntil(self.pacer.next);
            }
            _ => {}
        }
    }
}

pub fn run(
    project: OctamedicProject,
    config: Config,
    config_path: Option<PathBuf>,
    errors: &[String],
) -> GameResult<Infallible> {
    let video = config.video;
    let event_loop = EventLoop::new();
    #[cfg(target_os = "macos")]
    crate::macos::ask_before_quitting();
    let [width, height] = screen(video).window_size(WINDOW_SCALE);
    let window = WindowBuilder::new()
        .with_title("OctaMEDIC")
        .with_inner_size(PhysicalSize::new(width as u32, height as u32))
        .with_resizable(true)
        // shown once it's placed, like the GPU window
        .with_visible(false)
        .build(&event_loop)
        .map_err(|error| GameError::WindowError(error.to_string()))?;
    place_window(&window, video);
    window.set_visible(true);
    #[cfg(windows)]
    crate::system_keys::keep_menu_closed(&window);
    // the window lives as long as the event loop, which never returns
    let context = unsafe { softbuffer::Context::new(&window) }
        .map_err(|error| GameError::RenderError(error.to_string()))?;
    let surface = unsafe { softbuffer::Surface::new(&context, &window) }
        .map_err(|error| GameError::RenderError(error.to_string()))?;
    let drawable_size = size_array(window.inner_size());
    let app = App::new(
        drawable_size,
        "software",
        project,
        config,
        config_path,
        errors.to_vec(),
    )
    .map_err(|error| GameError::ResourceLoadError(error.to_string()))?;
    icon::set_window_icons(&window)?;
    if let Err(error) = system_clipboard::install() {
        crash_log::note(error);
    }
    // the app paints its own
    window.set_cursor_visible(false);
    let size = window.inner_size();
    let now = Instant::now();
    let mut runner = SoftwareRunner {
        surface,
        _context: context,
        shell: Shell {
            window,
            quit_requested: false,
        },
        app,
        translator: Translator::default(),
        scaler: None,
        surface_size: [0, 0],
        shown: Shown::default(),
        redraw_asked: false,
        pacer: Pacer { next: now },
    };
    runner.resize_surface([size.width, size.height]);
    event_loop.run(move |event, _, control_flow| runner.event(event, control_flow));
}

#[cfg(test)]
mod tests {
    use ggez::winit::{
        dpi::{PhysicalPosition, PhysicalSize},
        event::{DeviceId, ModifiersState, MouseButton as WinitButton, VirtualKeyCode},
    };

    use super::*;

    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const WHITE: [u8; 3] = [255, 255, 255];

    fn draw(
        viewport: Viewport,
        source: [usize; 2],
        window: [usize; 2],
        frame: &[[u8; 3]],
    ) -> Vec<u32> {
        let mut buffer = vec![0xdead_beef; window[0] * window[1]];
        Scaler::new(viewport, source, window).draw(frame, &mut buffer);
        return buffer;
    }

    fn view(x: f32, y: f32, w: f32, h: f32) -> Viewport {
        return Viewport { x, y, w, h };
    }

    fn region(y: usize, height: usize, x: usize, width: usize) -> Region {
        return Region {
            x,
            y,
            width,
            height,
        };
    }

    fn ready() -> Shown {
        let mut shown = Shown::default();
        shown.remember();
        return shown;
    }

    #[test]
    fn unchanged_rows_give_no_bands() {
        let scaler = Scaler::new(view(0.0, 0.0, 4.0, 4.0), [4, 4], [4, 4]);
        assert!(scaler.bands(&[false; 4]).is_empty());
    }

    #[test]
    fn one_changed_row_is_one_band() {
        let scaler = Scaler::new(view(1.0, 1.0, 4.0, 4.0), [4, 4], [6, 6]);
        let bands = scaler.bands(&[false, false, true, false]);
        assert_eq!(bands, vec![region(3, 1, 1, 4)]);
    }

    #[test]
    fn neighbouring_rows_merge_and_gaps_split() {
        let scaler = Scaler::new(view(0.0, 0.0, 3.0, 6.0), [3, 6], [3, 6]);
        let bands = scaler.bands(&[true, true, false, true, false, true]);
        assert_eq!(
            bands,
            vec![region(0, 2, 0, 3), region(3, 1, 0, 3), region(5, 1, 0, 3)]
        );
    }

    #[test]
    fn a_scaled_row_covers_all_its_window_rows() {
        let scaler = Scaler::new(view(0.0, 0.0, 2.0, 6.0), [2, 2], [2, 8]);
        let bands = scaler.bands(&[false, true]);
        assert_eq!(bands, vec![region(3, 3, 0, 2)]);
    }

    #[test]
    fn bands_stop_at_the_window_edge() {
        let scaler = Scaler::new(view(-1.0, 2.0, 6.0, 6.0), [3, 3], [4, 5]);
        let bands = scaler.bands(&[true; 3]);
        assert_eq!(bands, vec![region(2, 3, 0, 4)]);
        let rect = bands[0].damage().unwrap();
        assert_eq!((rect.x, rect.y), (0, 2));
        assert_eq!((rect.width.get(), rect.height.get()), (4, 3));
    }

    #[test]
    fn drawing_bands_only_touches_them() {
        let source = [2, 2];
        let frame = [RED, RED, GREEN, GREEN];
        let scaler = Scaler::new(view(0.0, 0.0, 2.0, 4.0), source, [2, 4]);
        let mut buffer = vec![0xdead_beef; 8];
        let bands = scaler.bands(&[false, true]);
        scaler.draw_regions(&frame, &mut buffer, &bands);
        let green = pack(GREEN);
        assert_eq!(
            buffer,
            [
                0xdead_beef,
                0xdead_beef,
                0xdead_beef,
                0xdead_beef,
                green,
                green,
                green,
                green
            ]
        );
    }

    #[test]
    fn changed_rows_compare_row_by_row() {
        let before = [RED, RED, GREEN, GREEN, BLUE, BLUE];
        let mut after = before;
        after[3] = WHITE;
        assert_eq!(
            changed_rows(&after, &before, 2),
            Some(vec![false, true, false])
        );
        assert_eq!(changed_rows(&before, &before, 2), Some(vec![false; 3]));
        assert_eq!(changed_rows(&before[..4], &before, 2), None);
        assert_eq!(changed_rows(&before, &before, 0), None);
    }

    #[test]
    fn an_unchanged_frame_is_skipped() {
        let scaler = Scaler::new(view(0.0, 0.0, 4.0, 4.0), [4, 4], [4, 4]);
        let plan = ready().plan(&scaler, true, Some(&[false; 4]));
        assert_eq!(plan, Plan::Skip);
    }

    #[test]
    fn nothing_is_skipped_until_something_was_shown() {
        let scaler = Scaler::new(view(0.0, 0.0, 4.0, 4.0), [4, 4], [4, 4]);
        let mut shown = Shown::default();
        assert_eq!(shown.plan(&scaler, true, Some(&[false; 4])), Plan::Full);
        shown.remember();
        assert_eq!(shown.plan(&scaler, true, Some(&[false; 4])), Plan::Skip);
        // a resize, expose or focus change
        shown.forget();
        assert_eq!(shown.plan(&scaler, true, Some(&[false; 4])), Plan::Full);
    }

    #[test]
    fn a_new_layout_is_never_skipped() {
        let scaler = Scaler::new(view(0.0, 0.0, 4.0, 4.0), [4, 4], [4, 4]);
        assert_eq!(ready().plan(&scaler, false, Some(&[false; 4])), Plan::Full);
    }

    #[test]
    fn filtered_frames_are_never_skipped() {
        let scaler = Scaler::new(view(1.0, 1.0, 4.0, 4.0), [4, 4], [6, 6]);
        let plan = ready().plan(&scaler, true, None);
        assert_eq!(plan, Plan::Bands(vec![region(1, 4, 1, 4)]));
    }

    #[test]
    fn only_the_last_presented_buffer_can_be_patched() {
        let bands = || Plan::Bands(vec![region(0, 1, 0, 1)]);
        assert_eq!(bands().for_age(1), bands());
        assert_eq!(bands().for_age(0), Plan::Full);
        assert_eq!(bands().for_age(2), Plan::Full);
        assert_eq!(Plan::Skip.for_age(0), Plan::Skip);
    }

    #[test]
    fn colours_pack_as_red_green_blue() {
        assert_eq!(pack(RED), 0x00ff_0000);
        assert_eq!(pack(GREEN), 0x0000_ff00);
        assert_eq!(pack(BLUE), 0x0000_00ff);
        assert_eq!(pack([0x12, 0x34, 0x56]), 0x0012_3456);
        assert_eq!(pack([0; 3]), 0);
    }

    #[test]
    fn one_to_one_is_a_copy() {
        let frame = [RED, GREEN, BLUE, WHITE, WHITE, BLUE];
        let buffer = draw(view(0.0, 0.0, 3.0, 2.0), [3, 2], [3, 2], &frame);
        assert_eq!(buffer, frame.map(pack));
    }

    #[test]
    fn double_size_repeats_every_pixel() {
        let frame = [RED, GREEN, BLUE, WHITE];
        let buffer = draw(view(0.0, 0.0, 4.0, 4.0), [2, 2], [4, 4], &frame);
        let [r, g, b, w] = frame.map(pack);
        let expected = [[r, r, g, g], [r, r, g, g], [b, b, w, w], [b, b, w, w]];
        assert_eq!(buffer, expected.concat());
    }

    #[test]
    fn the_bars_around_the_viewport_are_black() {
        let frame = [RED, GREEN];
        let buffer = draw(view(1.0, 1.0, 4.0, 2.0), [2, 1], [6, 4], &frame);
        let [r, g] = frame.map(pack);
        let expected = [
            [0, 0, 0, 0, 0, 0],
            [0, r, r, g, g, 0],
            [0, r, r, g, g, 0],
            [0, 0, 0, 0, 0, 0],
        ];
        assert_eq!(buffer, expected.concat());
    }

    #[test]
    fn a_fractional_scale_picks_the_pixel_under_each_middle() {
        let frame = [RED, GREEN, BLUE];
        let buffer = draw(view(0.0, 0.0, 5.0, 1.0), [3, 1], [5, 1], &frame);
        let [r, g, b] = frame.map(pack);
        assert_eq!(buffer, [r, r, g, b, b]);
        // and across rows
        let tall = [RED, GREEN, BLUE];
        let buffer = draw(view(0.0, 0.0, 1.0, 5.0), [1, 3], [1, 5], &tall);
        assert_eq!(buffer, [r, r, g, b, b]);
    }

    #[test]
    fn a_viewport_off_the_edge_is_cut_off() {
        let frame = [RED, GREEN, BLUE, WHITE];
        let buffer = draw(view(-2.0, 0.0, 8.0, 1.0), [4, 1], [4, 1], &frame);
        let [_, g, b, _] = frame.map(pack);
        assert_eq!(buffer, [g, g, b, b]);
        let buffer = draw(view(2.0, 0.0, 8.0, 1.0), [4, 1], [4, 1], &frame);
        let r = pack(RED);
        assert_eq!(buffer, [0, 0, r, r]);
    }

    #[test]
    fn an_empty_viewport_draws_only_black() {
        let frame = [RED; 4];
        assert_eq!(
            draw(view(0.0, 0.0, 0.0, 0.0), [2, 2], [3, 3], &frame),
            [0; 9]
        );
        assert_eq!(
            draw(view(0.0, 0.0, f32::NAN, 2.0), [2, 2], [3, 3], &frame),
            [0; 9]
        );
        assert_eq!(
            draw(view(5.0, 5.0, 2.0, 2.0), [2, 2], [3, 3], &frame),
            [0; 9]
        );
    }

    #[test]
    fn the_scaler_is_kept_while_nothing_changes() {
        let scaler = Scaler::new(view(0.0, 4.0, 640.0, 512.0), [640, 256], [640, 520]);
        assert!(scaler.fits(view(0.0, 4.0, 640.0, 512.0), [640, 256], [640, 520]));
        assert!(!scaler.fits(view(0.0, 4.0, 640.0, 512.0), [640, 256], [641, 520]));
        assert!(!scaler.fits(view(0.0, 4.0, 640.0, 512.0), [1280, 512], [640, 520]));
        assert!(!scaler.fits(view(0.0, 5.0, 640.0, 512.0), [640, 256], [640, 520]));
    }

    #[test]
    fn a_late_frame_restarts_the_schedule() {
        let start = Instant::now();
        let period = Duration::from_millis(20);
        let mut pacer = Pacer { next: start };
        assert!(!pacer.after_frame(start + period, period));
        assert_eq!(pacer.next, start + period);
        assert!(!pacer.after_frame(start + period, period));
        assert_eq!(pacer.next, start + period * 2);
        let late = start + Duration::from_secs(1);
        assert!(pacer.after_frame(late, period));
        assert_eq!(pacer.next, late);
    }

    #[derive(Default)]
    struct Recorder(Vec<String>);

    impl Input for Recorder {
        fn key_down(&mut self, key: Option<KeyCode>, repeat: bool) {
            self.0.push(format!("down {key:?} {repeat}"));
        }

        fn key_up(&mut self, key: Option<KeyCode>) {
            self.0.push(format!("up {key:?}"));
        }

        fn text(&mut self, character: char) {
            self.0.push(format!("text {character}"));
        }

        fn modifiers_changed(&mut self, mods: KeyMods) {
            self.0.push(format!("mods {}", mods == KeyMods::ALT));
        }

        fn mouse_moved(&mut self, x: f32, y: f32) {
            self.0.push(format!("moved {x} {y}"));
        }

        fn mouse_button(&mut self, button: MouseButton, pressed: bool, x: f32, y: f32) {
            self.0.push(format!("button {button:?} {pressed} {x} {y}"));
        }

        fn wheel(&mut self, delta: [f32; 2]) {
            self.0.push(format!("wheel {delta:?}"));
        }

        fn resized(&mut self, drawable_size: [f32; 2]) {
            self.0.push(format!("resized {drawable_size:?}"));
        }

        fn focus_lost(&mut self) {
            self.0.push("focus lost".to_owned());
        }

        fn close_requested(&mut self) -> bool {
            self.0.push("close".to_owned());
            return false;
        }
    }

    fn device() -> DeviceId {
        // only a stand-in for the events built here
        return unsafe { DeviceId::dummy() };
    }

    #[allow(deprecated)]
    fn key(
        state: ElementState,
        scancode: u32,
        code: Option<VirtualKeyCode>,
    ) -> WindowEvent<'static> {
        return WindowEvent::KeyboardInput {
            device_id: device(),
            input: KeyboardInput {
                scancode,
                state,
                virtual_keycode: code,
                modifiers: ModifiersState::empty(),
            },
            is_synthetic: false,
        };
    }

    fn run_events(events: &[WindowEvent]) -> Vec<String> {
        let mut translator = Translator::default();
        let mut recorder = Recorder::default();
        for event in events {
            translator.handle(&mut recorder, event, 2.0);
        }
        return recorder.0;
    }

    #[test]
    fn keys_text_and_repeats_arrive_like_they_do_from_ggez() {
        use ElementState::{Pressed, Released};
        let log = run_events(&[
            key(Pressed, 30, Some(VirtualKeyCode::A)),
            WindowEvent::ReceivedCharacter('a'),
            // the system repeating it
            key(Pressed, 30, Some(VirtualKeyCode::A)),
            WindowEvent::ReceivedCharacter('a'),
            key(Pressed, 30, Some(VirtualKeyCode::A)),
            // another key in between isn't a repeat of either
            key(Pressed, 48, Some(VirtualKeyCode::B)),
            key(Pressed, 30, Some(VirtualKeyCode::A)),
            key(Released, 30, Some(VirtualKeyCode::A)),
            // any release forgets what was held
            key(Pressed, 48, Some(VirtualKeyCode::B)),
            // a key winit has no code for
            key(Pressed, 99, None),
            key(Released, 99, None),
        ]);
        assert_eq!(
            log,
            [
                "down Some(A) false",
                "text a",
                "down Some(A) true",
                "text a",
                "down Some(A) true",
                "down Some(B) false",
                "down Some(A) false",
                "up Some(A)",
                "down Some(B) false",
                "down None false",
                "up None",
            ]
        );
    }

    #[test]
    fn the_alts_come_through_as_keys_and_modifiers() {
        use ElementState::{Pressed, Released};
        let log = run_events(&[
            key(Pressed, 100, Some(VirtualKeyCode::RAlt)),
            WindowEvent::ModifiersChanged(ModifiersState::ALT),
            key(Pressed, 56, Some(VirtualKeyCode::LAlt)),
            key(Released, 100, Some(VirtualKeyCode::RAlt)),
            WindowEvent::ModifiersChanged(ModifiersState::empty()),
        ]);
        assert_eq!(
            log,
            [
                "down Some(RAlt) false",
                "mods true",
                "down Some(LAlt) false",
                "up Some(RAlt)",
                "mods false",
            ]
        );
    }

    #[test]
    fn the_mouse_acts_where_the_cursor_last_was() {
        let moved = WindowEvent::CursorMoved {
            device_id: device(),
            position: PhysicalPosition::new(10.0, 20.5),
            modifiers: ModifiersState::empty(),
        };
        let click = |state, button| WindowEvent::MouseInput {
            device_id: device(),
            state,
            button,
            modifiers: ModifiersState::empty(),
        };
        let log = run_events(&[
            click(ElementState::Pressed, WinitButton::Left),
            moved,
            click(ElementState::Pressed, WinitButton::Right),
            click(ElementState::Pressed, WinitButton::Middle),
            click(ElementState::Released, WinitButton::Right),
        ]);
        assert_eq!(
            log,
            [
                "button Left true 0 0",
                "moved 10 20.5",
                "button Right true 10 20.5",
                "button Right false 10 20.5",
            ]
        );
    }

    #[test]
    fn a_touch_is_the_left_button() {
        let touch = |phase, x, y| {
            WindowEvent::Touch(ggez::winit::event::Touch {
                device_id: device(),
                phase,
                location: PhysicalPosition::new(x, y),
                force: None,
                id: 0,
            })
        };
        let log = run_events(&[
            touch(TouchPhase::Started, 1.0, 2.0),
            touch(TouchPhase::Moved, 3.0, 4.0),
            touch(TouchPhase::Ended, 3.0, 4.0),
        ]);
        assert_eq!(
            log,
            ["button Left true 1 2", "moved 3 4", "button Left false 3 4"]
        );
    }

    #[test]
    fn the_wheel_is_in_lines_or_logical_pixels() {
        let wheel = |delta| WindowEvent::MouseWheel {
            device_id: device(),
            delta,
            phase: TouchPhase::Moved,
            modifiers: ModifiersState::empty(),
        };
        let log = run_events(&[
            wheel(MouseScrollDelta::LineDelta(0.0, -1.0)),
            // 2x scale factor: 40 physical pixels are 20 logical ones
            wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
                8.0, 40.0,
            ))),
        ]);
        assert_eq!(log, ["wheel [0.0, -1.0]", "wheel [4.0, 20.0]"]);
    }

    #[test]
    fn focus_size_and_closing() {
        let log = run_events(&[
            WindowEvent::Focused(true),
            WindowEvent::Focused(false),
            WindowEvent::Resized(PhysicalSize::new(1280, 1024)),
            WindowEvent::CloseRequested,
        ]);
        assert_eq!(log, ["focus lost", "resized [1280.0, 1024.0]", "close"]);
    }

    #[test]
    fn closing_quits_only_when_the_app_says_so() {
        struct Quits;
        impl Input for Quits {
            fn key_down(&mut self, _: Option<KeyCode>, _: bool) {}
            fn key_up(&mut self, _: Option<KeyCode>) {}
            fn text(&mut self, _: char) {}
            fn modifiers_changed(&mut self, _: KeyMods) {}
            fn mouse_moved(&mut self, _: f32, _: f32) {}
            fn mouse_button(&mut self, _: MouseButton, _: bool, _: f32, _: f32) {}
            fn wheel(&mut self, _: [f32; 2]) {}
            fn resized(&mut self, _: [f32; 2]) {}
            fn focus_lost(&mut self) {}
            fn close_requested(&mut self) -> bool {
                return true;
            }
        }
        let mut translator = Translator::default();
        assert_eq!(
            translator.handle(&mut Quits, &WindowEvent::CloseRequested, 1.0),
            Flow::Quit
        );
        assert_eq!(
            translator.handle(&mut Recorder::default(), &WindowEvent::CloseRequested, 1.0),
            Flow::Continue
        );
    }
}
