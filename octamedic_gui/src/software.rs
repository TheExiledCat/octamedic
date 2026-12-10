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
use octamedic_core::data::project::OctamedicProject;
use rustuition::screen::Viewport;

use crate::{
    WINDOW_SCALE,
    app::{
        app::{App, Host},
        config::Config,
        icon, screen,
    },
    crash_log,
    framework::{
        event::{MouseButton, from_winit_button},
        keys::{self, KeyCode, KeyMods},
        system_clipboard,
    },
    start_placement,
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
            WindowEvent::Resized(size) => input.resized([size.width as f32, size.height as f32]),
            WindowEvent::ScaleFactorChanged {
                ref new_inner_size, ..
            } => input.resized([new_inner_size.width as f32, new_inner_size.height as f32]),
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
                let key = virtual_keycode.and_then(keys::from_winit);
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
        let width = self.window[0];
        if self.columns.is_empty() || buffer.len() < width * self.window[1] {
            return;
        }
        for (index, &source_row) in self.rows.iter().enumerate() {
            let start = (self.top + index) * width + self.left;
            let end = start + self.columns.len();
            if index > 0 && self.rows[index - 1] == source_row {
                // this row's the same as the one above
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

// vsync's off, so frames get paced to the Amiga's frame rate here, like `App` does for ggez. it
// keeps a fixed schedule, so a late frame restarts it instead of catching up
struct Pacer {
    next: Instant,
}

impl Pacer {
    fn after_frame(&mut self, now: Instant, period: Duration) -> Instant {
        self.next += period;
        if self.next < now {
            self.next = now;
        }
        return self.next;
    }
}

// frames per second, counted over the last second or so
struct FpsCounter {
    since: Instant,
    frames: u32,
    fps: f64,
}

impl FpsCounter {
    fn frame(&mut self, now: Instant) {
        self.frames += 1;
        let elapsed = now.duration_since(self.since);
        if elapsed >= Duration::from_secs(1) {
            self.fps = self.frames as f64 / elapsed.as_secs_f64();
            self.since = now;
            self.frames = 0;
        }
    }
}

// how long drawing takes on average, over the last 50 frames or so (about a second)
#[derive(Default)]
struct FrameTimes {
    total: Duration,
    frames: u32,
    average: Duration,
}

impl FrameTimes {
    const WINDOW: u32 = 50;

    fn record(&mut self, time: Duration) {
        self.total += time;
        self.frames += 1;
        if self.frames == Self::WINDOW {
            self.average = self.total / self.frames;
            self.total = Duration::ZERO;
            self.frames = 0;
        }
    }
}

// what the app gets to know the window by
struct Shell {
    window: Window,
    fps: FpsCounter,
    draw_times: FrameTimes,
    quit_requested: bool,
}

impl Host for Shell {
    fn window(&self) -> &Window {
        return &self.window;
    }

    fn drawable_size(&self) -> [f32; 2] {
        return size_of(&self.window);
    }

    fn set_title(&mut self, title: &str) {
        self.window.set_title(&format!(
            "{title}software, draw {:.1} ms",
            self.draw_times.average.as_secs_f64() * 1000.0
        ));
    }

    fn request_quit(&mut self) {
        self.quit_requested = true;
    }

    fn fps(&self) -> f64 {
        return self.fps.fps;
    }
}

fn size_of(window: &Window) -> [f32; 2] {
    let PhysicalSize { width, height } = window.inner_size();
    return [width as f32, height as f32];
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
    pacer: Pacer,
}

impl SoftwareRunner {
    fn resize_surface(&mut self, size: [u32; 2]) {
        self.surface_size = size;
        if let [Some(width), Some(height)] = size.map(NonZeroU32::new) {
            if let Err(error) = self.surface.resize(width, height) {
                crash_log::note(format!("Couldn't resize the software surface: {error}"));
            }
        }
    }

    fn frame(&mut self) {
        let now = Instant::now();
        self.shell.fps.frame(now);
        self.app.update(&mut self.shell);
        self.draw();
        let period = Duration::from_secs(1) / self.app.video().clock().frame_rate;
        self.pacer.after_frame(Instant::now(), period);
    }

    fn draw(&mut self) {
        let [width, height] = self.surface_size;
        if width == 0 || height == 0 {
            return;
        }
        let started = Instant::now();
        let frame = self.app.paint_frame();
        let window = [width as usize, height as usize];
        let source = [frame.width() as usize, frame.height() as usize];
        let viewport = self.app.viewport();
        let scaler = match self.scaler.take() {
            Some(scaler) if scaler.fits(viewport, source, window) => scaler,
            _ => Scaler::new(viewport, source, window),
        };
        match self.surface.buffer_mut() {
            Ok(mut buffer) => {
                scaler.draw(frame.pixels(), &mut buffer);
                if let Err(error) = buffer.present() {
                    crash_log::note(format!("Couldn't show the software frame: {error}"));
                }
            }
            Err(error) => crash_log::note(format!("Couldn't get the software buffer: {error}")),
        }
        self.scaler = Some(scaler);
        self.shell.draw_times.record(started.elapsed());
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
                    WindowEvent::Resized(size) => self.resize_surface([size.width, size.height]),
                    WindowEvent::ScaleFactorChanged { new_inner_size, .. } => {
                        self.resize_surface([new_inner_size.width, new_inner_size.height])
                    }
                    _ => {}
                }
            }
            Event::MainEventsCleared => {
                if Instant::now() >= self.pacer.next {
                    self.shell.window.request_redraw();
                }
            }
            Event::RedrawRequested(_) => {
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

/// Runs the app in a window of its own that's drawn on the CPU, with no GPU involved.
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
    let placement = start_placement(&window, video);
    if let Some(position) = placement.position {
        window.set_outer_position(position);
    }
    let [width, height] = placement.size;
    window.set_inner_size(PhysicalSize::new(width as u32, height as u32));
    window.set_visible(true);
    #[cfg(windows)]
    crate::system_keys::keep_menu_closed(&window);
    // the window lives as long as the event loop, which never returns
    let context = unsafe { softbuffer::Context::new(&window) }
        .map_err(|error| GameError::RenderError(error.to_string()))?;
    let surface = unsafe { softbuffer::Surface::new(&context, &window) }
        .map_err(|error| GameError::RenderError(error.to_string()))?;
    let drawable_size = size_of(&window);
    let app = App::new(drawable_size, project, config, config_path, errors.to_vec())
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
            fps: FpsCounter {
                since: now,
                frames: 0,
                fps: 0.0,
            },
            draw_times: FrameTimes::default(),
            quit_requested: false,
        },
        app,
        translator: Translator::default(),
        scaler: None,
        surface_size: [0, 0],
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
        assert_eq!(pacer.after_frame(start, period), start + period);
        assert_eq!(
            pacer.after_frame(start + period, period),
            start + period * 2
        );
        let late = start + Duration::from_secs(1);
        assert_eq!(pacer.after_frame(late, period), late);
    }

    #[test]
    fn frame_times_average_over_a_window() {
        let mut times = FrameTimes::default();
        for _ in 0..FrameTimes::WINDOW - 1 {
            times.record(Duration::from_millis(4));
        }
        assert_eq!(times.average, Duration::ZERO);
        times.record(Duration::from_millis(54));
        assert_eq!(times.average, Duration::from_millis(5));
        times.record(Duration::from_millis(100));
        assert_eq!(times.average, Duration::from_millis(5));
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
