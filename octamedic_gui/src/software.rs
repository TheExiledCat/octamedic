use std::{
    convert::Infallible,
    num::NonZeroU32,
    path::PathBuf,
    sync::{Arc, Mutex},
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
use rustuition::profiler::{FrameOutcome, FramePhase};

use crate::{
    WINDOW_SCALE,
    app::{
        app::{App, WindowHost, next_frame_time},
        fullscreen, icon, screen,
    },
    crash_log,
    framework::{
        event::{MouseButton, from_winit_button},
        keys::{self, KeyCode, KeyMods},
        system_clipboard,
    },
    place_window,
};

mod plan;

use plan::{DamageRegion, PresentPlan, PresentedFrame, Scaler, changed_rows};

/// What the window's events turn into, which is `App`'s methods.
pub trait WindowEvents {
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

impl WindowEvents for App {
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
pub enum LoopFlow {
    Continue,
    Quit,
}

/// Does what ggez's event loop does with winit's window events, so the app can't tell which
/// runner it's in.
#[derive(Default)]
pub struct EventTranslator {
    // ggez works out repeats from the scancodes: the same one pressed again with no release of
    // any key in between
    last_scancode: Option<u32>,
    current_scancode: Option<u32>,
    // the mouse events don't carry a position of their own
    cursor: [f32; 2],
}

impl EventTranslator {
    pub fn handle(
        &mut self,
        input: &mut impl WindowEvents,
        event: &WindowEvent,
        scale_factor: f64,
    ) -> LoopFlow {
        match *event {
            WindowEvent::Resized(size) => input.resized(size_array(size)),
            WindowEvent::ScaleFactorChanged {
                ref new_inner_size, ..
            } => input.resized(size_array(**new_inner_size)),
            WindowEvent::CloseRequested => {
                if input.close_requested() {
                    return LoopFlow::Quit;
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
        return LoopFlow::Continue;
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

impl WindowHost for Shell {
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
    translator: EventTranslator,
    scaler: Option<Scaler>,
    // what the surface was last made
    surface_size: [u32; 2],
    shown: PresentedFrame,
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
        let outcome = self.draw();
        let now = Instant::now();
        let period = Duration::from_secs(1) / self.app.video().clock().frame_rate;
        let late = self.pacer.after_frame(now, period);
        // a frame that had no window to draw into or no buffer to draw in isn't one to count
        if let Some(outcome) = outcome {
            self.app.set_outcome(outcome);
            self.app.end_frame(now, late);
        }
    }

    /// What happened to the frame, or none when there was nowhere to put it.
    fn draw(&mut self) -> Option<FrameOutcome> {
        let [width, height] = self.surface_size;
        if width == 0 || height == 0 {
            self.shown.forget();
            return None;
        }
        self.app.paint_frame();
        let (scaler, plan) = self.plan_frame([width as usize, height as usize]);
        let outcome = match plan {
            PresentPlan::Skip => Some(FrameOutcome::Skipped),
            plan => self.present(&scaler, plan),
        };
        self.scaler = Some(scaler);
        if outcome.is_some() {
            self.app.lap(FramePhase::Present);
        }
        return outcome;
    }

    fn plan_frame(&mut self, window: [usize; 2]) -> (Scaler, PresentPlan) {
        let frame = self.app.frame();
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
        return (scaler, plan);
    }

    fn present(&mut self, scaler: &Scaler, plan: PresentPlan) -> Option<FrameOutcome> {
        let buffer = self.surface.buffer_mut();
        let mut buffer = match buffer {
            Ok(buffer) => buffer,
            Err(error) => {
                present_failed(&mut self.shown, "get the software buffer", error);
                return None;
            }
        };
        let plan = plan.for_age(buffer.age());
        let pixels = self.app.frame().pixels();
        let (outcome, damage) = match &plan {
            PresentPlan::Bands(regions) => {
                scaler.draw_regions(pixels, &mut buffer, regions);
                let damage: Option<Vec<_>> = regions.iter().map(DamageRegion::damage).collect();
                (FrameOutcome::Damaged(plan.rows()), damage)
            }
            _ => {
                scaler.draw(pixels, &mut buffer);
                (FrameOutcome::Full, None)
            }
        };
        self.app.lap(FramePhase::Scale);
        let shown = match damage {
            Some(damage) => buffer.present_with_damage(&damage),
            None => buffer.present(),
        };
        match shown {
            Ok(()) => self.shown.remember(),
            Err(error) => present_failed(&mut self.shown, "show the software frame", error),
        }
        return Some(outcome);
    }

    fn event(&mut self, event: Event<()>, control_flow: &mut ControlFlow) {
        *control_flow = ControlFlow::WaitUntil(self.pacer.next);
        match event {
            Event::WindowEvent { event, .. } => {
                let scale_factor = self.shell.window.scale_factor();
                if self.translator.handle(&mut self.app, &event, scale_factor) == LoopFlow::Quit {
                    fullscreen::leave(&self.shell.window);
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
            // a MIDI message came in
            Event::UserEvent(()) => self.app.take_midi(),
            Event::RedrawRequested(_) => {
                if !self.redraw_asked {
                    self.shown.forget();
                }
                self.redraw_asked = false;
                self.frame();
                if self.shell.quit_requested && self.app.close_requested() {
                    fullscreen::leave(&self.shell.window);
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

fn present_failed(shown: &mut PresentedFrame, what: &str, error: impl std::fmt::Display) {
    shown.forget();
    crash_log::note(format!("Couldn't {what}: {error}"));
}

pub fn run_software(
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
    let mut app = App::new(
        drawable_size,
        "software",
        project,
        config,
        config_path,
        errors.to_vec(),
    )
    .map_err(|error| GameError::ResourceLoadError(error.to_string()))?;
    // the loop sleeps until the next frame or an event, so a MIDI key would otherwise wait for
    // the frame
    let proxy = Mutex::new(event_loop.create_proxy());
    app.set_midi_waker(Arc::new(move || {
        if let Ok(proxy) = proxy.lock() {
            let _ = proxy.send_event(());
        }
    }));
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
        translator: EventTranslator::default(),
        scaler: None,
        surface_size: [0, 0],
        shown: PresentedFrame::default(),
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

    impl WindowEvents for Recorder {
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
        let mut translator = EventTranslator::default();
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
        impl WindowEvents for Quits {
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
        let mut translator = EventTranslator::default();
        assert_eq!(
            translator.handle(&mut Quits, &WindowEvent::CloseRequested, 1.0),
            LoopFlow::Quit
        );
        assert_eq!(
            translator.handle(&mut Recorder::default(), &WindowEvent::CloseRequested, 1.0),
            LoopFlow::Continue
        );
    }
}
