use std::{
    collections::HashSet,
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

use ggez::winit::{dpi::PhysicalSize, window::Window};
use image::ImageError;
use octamedic_config::Config;
use octamedic_core::{
    amiga::clock::VideoStandard, data::project::OctamedicProject, engine::handle::EngineHandle,
    midi::MidiWaker,
};
use octamedic_util::{
    primitives::Flip,
    update::{self, Release},
};
use rustuition::{
    gadget::Gadget,
    painter::Painter,
    profiler::{FrameOutcome, FramePhase},
    rect::{Point, Rect},
    screen::{ScaleMode, Viewport},
    target::{Framebuffer, RenderTarget, Rgba},
};

#[cfg(target_os = "macos")]
use crate::macos;
use crate::{
    app::{
        fullscreen::{self, FullscreenState, FullscreenStep},
        keypad,
        main_view::MainView,
        profiling::{self, ProfilerConditions, Profiling},
        prompt, screen,
        state::AppState,
        update_dialog,
        window_shape::WindowShape,
    },
    crash_log,
    framework::{
        dialog_stack::DialogStack,
        event::{self, Event, Wheel},
        key_repeat::KeyRepeat,
        keymap::amiga_mods,
        keys::{KeyCode, KeyMods},
    },
};

pub const CURSOR: &[u8] = include_bytes!("../../assets/cursor.png");

// the pointer sprite's pixels are twice as wide as the screen's
pub const CURSOR_SCALE: [f32; 2] = [2.0, 1.0];
// the most a filter that bends the picture gets the screen enlarged each way. More than the window
// shows would only be squeezed out again
const MAX_FILTER_SCALE: i32 = 2;

/// What the app needs from the window and event loop it runs in.
pub trait WindowHost {
    fn window(&self) -> &Window;
    /// The inside of the window, in physical pixels.
    fn drawable_size(&self) -> [f32; 2];
    fn set_title(&mut self, title: &str);
    fn request_quit(&mut self);
}

/// The app, whichever runner it's in. Mouse positions given to it are physical window pixels.
pub struct App {
    state: AppState,
    main: MainView,
    dialogs: DialogStack,
    presses: Presses,
    video: VideoStandard,
    // the video standard the window's title was last set for
    titled: Option<VideoStandard>,
    // None when the config has the profiler off
    profiling: Option<Profiling>,
    // physical pixels, as the window last said
    drawable_size: [f32; 2],
    // painted into the screen in memory when it's filtered
    cursor_pixels: CursorPixels,
    buffers: FrameBuffers,
    scale_mode: ScaleMode,
    viewport: Viewport,
    window_shape: WindowShape,
    fullscreen: FullscreenState,
    // in screen pixels
    pointer: Point,
    // in window pixels, for the wheel, which doesn't say where it is
    window_pointer: [f32; 2],
    mods: KeyMods,
    held_keys: HashSet<KeyCode>,
    next_frame: Instant,
    // text input events don't say whether the key is repeating
    key_repeated: bool,
    // the last key pressed went to a prompt
    prompt_took_key: bool,
    // the keypad never types notes, only into a box being typed in
    drop_keypad_char: bool,
    key_repeat: KeyRepeat,
    // the text event after a held back repeat gets dropped too
    repeat_held_back: bool,
    // the modifiers don't say which Alt, and right Alt is the Amiga key
    alts_held: [bool; 2],
    update_check: Option<Receiver<Release>>,
}

impl App {
    /// `errors` are from starting up, before there was a window to show them in. `renderer` is
    /// what the profile says drew the screen.
    pub fn new(
        drawable_size: [f32; 2],
        renderer: &str,
        project: OctamedicProject,
        config: Config,
        config_path: Option<PathBuf>,
        errors: Vec<String>,
    ) -> Result<Self, ImageError> {
        let profiler = config.profiler;
        let check_updates = config.check_updates;
        // no audio device, run silent instead of bailing
        let mut state =
            AppState::with_config(project, EngineHandle::disconnected(), config, config_path);
        let audio = state.open_audio();
        let mut app = Self::with_state(state, drawable_size)?;
        if profiler {
            app.profiling = Some(Profiling::new(renderer, app.conditions()));
        }
        if check_updates {
            app.update_check = Some(start_update_check());
        }
        app.state
            .report_startup_errors(errors.into_iter().chain(audio.err()).collect());
        return Ok(app);
    }

    fn with_state(state: AppState, drawable_size: [f32; 2]) -> Result<Self, ImageError> {
        let video = state.video();
        let mut app = Self {
            state,
            main: MainView::new(),
            dialogs: DialogStack::default(),
            presses: Presses::default(),
            video,
            titled: None,
            profiling: None,
            drawable_size,
            cursor_pixels: CursorPixels::decode(CURSOR)?,
            buffers: FrameBuffers::new(),
            // fills the window at any size, not just whole steps
            scale_mode: ScaleMode::Fit,
            viewport: Viewport::default(),
            window_shape: WindowShape::new(drawable_size),
            fullscreen: FullscreenState::default(),
            pointer: Point::new(0, 0),
            window_pointer: [0.0, 0.0],
            mods: KeyMods::NONE,
            held_keys: HashSet::new(),
            next_frame: Instant::now(),
            key_repeated: false,
            prompt_took_key: false,
            drop_keypad_char: false,
            key_repeat: KeyRepeat::default(),
            repeat_held_back: false,
            alts_held: [false; 2],
            update_check: None,
        };
        app.fit_viewport(drawable_size);
        return Ok(app);
    }

    pub fn video(&self) -> VideoStandard {
        return self.video;
    }

    /// Where the screen goes in the window.
    pub fn viewport(&self) -> Viewport {
        return self.viewport;
    }

    /// The app's own pointer, in screen pixels.
    pub fn pointer(&self) -> Point {
        return self.pointer;
    }

    pub fn filters_on(&self) -> bool {
        return self.state.screen_filters.is_active();
    }

    // vsync is off, frames get paced to the PAL or NTSC rate by hand. fixed schedule so
    // oversleeping doesn't pile up, a late frame just restarts it, no catching up. the MIDI
    // keyboard is listened to while waiting, so a key plays when it's pressed, not a frame later
    pub fn wait_for_next_frame(&mut self) {
        let now = Instant::now();
        let period = Duration::from_secs(1) / self.video.clock().frame_rate;
        let schedule = next_frame_time(self.next_frame, period, now);
        self.next_frame = schedule.at;
        self.end_frame(now, schedule.late);
        self.state.wait_for_midi(self.next_frame);
    }

    /// For an event loop that waits for events: `wake` is called from MIDI's own thread when a
    /// message comes in, and the loop then calls [`take_midi`](Self::take_midi).
    pub fn set_midi_waker(&mut self, wake: MidiWaker) {
        self.state.set_midi_waker(wake);
    }

    /// What the MIDI keyboard sent since the last frame, taken now rather than at the next one.
    pub fn take_midi(&mut self) {
        self.state.take_midi();
    }

    fn conditions(&self) -> ProfilerConditions {
        let [width, height] = self.drawable_size;
        return ProfilerConditions {
            window: (width as u32, height as u32),
            video: self.video,
            filters: self.state.screen_filters.active_kinds(),
            overlay: self.state.profiler_overlay_shown(),
        };
    }

    fn profile(&mut self, action: impl FnOnce(&mut Profiling)) {
        if let Some(profiling) = &mut self.profiling {
            action(profiling);
        }
    }

    pub fn lap(&mut self, phase: FramePhase) {
        self.profile(|profiling| profiling.lap(phase));
    }

    pub fn set_outcome(&mut self, outcome: FrameOutcome) {
        self.profile(|profiling| profiling.set_outcome(outcome));
    }

    /// `late` is whether the frame missed its time, from `next_frame_time`.
    pub fn end_frame(&mut self, now: Instant, late: bool) {
        self.profile(|profiling| profiling.end_frame(now, late));
    }

    // the one place a profile gets written, once, as the app really closes
    fn save_profile(&mut self) {
        let Some(profiling) = self.profiling.take() else {
            return;
        };
        let Some(folder) = octamedic_config::get_config_directory_root() else {
            crash_log::note("Couldn't save profile.txt: no settings folder".to_owned());
            return;
        };
        if let Err(error) = profiling::write_report(&folder, &profiling.report()) {
            crash_log::note(format!("Couldn't save profile.txt: {error}"));
        }
    }

    fn fit_viewport(&mut self, drawable_size: [f32; 2]) {
        self.drawable_size = drawable_size;
        self.viewport = screen(self.video).viewport(drawable_size, self.scale_mode);
    }

    fn follow_fullscreen(&mut self, window: &Window) {
        if self
            .fullscreen
            .left_by_system(window.fullscreen().is_some())
        {
            self.state.set_fullscreen(false);
        }
        if self.state.take_fullscreen_toggle() {
            self.state.set_fullscreen(!self.state.fullscreen());
        }
        let wanted = self.state.fullscreen();
        let needed = fullscreen::screen_pixels(self.video);
        match self.fullscreen.step(wanted, needed) {
            Some(FullscreenStep::Enter) => fullscreen::enter(window, needed),
            Some(FullscreenStep::Leave) => fullscreen::leave(window),
            None => {}
        }
    }

    // a windowed window goes back to the screen's shape once it's been resized
    fn keep_window_shape(&mut self, window: &Window) {
        let free = !window.is_maximized() && window.fullscreen().is_none();
        let limit = window.current_monitor().map(|monitor| {
            let (outer, inner, area) = (window.outer_size(), window.inner_size(), monitor.size());
            // less the title bar and borders
            let room = |area: u32, outer: u32, inner: u32| {
                return area.saturating_sub(outer.saturating_sub(inner)) as f32;
            };
            [
                room(area.width, outer.width, inner.width),
                room(area.height, outer.height, inner.height),
            ]
        });
        let shape = screen(self.video).window_size(1.0);
        let settled = self.window_shape.settle(Instant::now(), shape, limit, free);
        if let Some([width, height]) = settled {
            window.set_inner_size(PhysicalSize::new(width as u32, height as u32));
        }
    }

    // Cmd+Q and the Dock's Quit go to the app delegate, not here, and it holds them back while
    // there are unsaved changes
    #[cfg(target_os = "macos")]
    fn ask_about_menu_quit(&mut self) {
        if macos::take_quit_request() {
            self.state.confirm_if_unsaved(AppState::request_exit);
        }
        macos::set_unsaved(!self.state.is_saved());
    }

    fn follow_video(&mut self, drawable_size: [f32; 2]) {
        if self.state.video() == self.video {
            return;
        }
        self.video = self.state.video();
        self.fit_viewport(drawable_size);
        // NTSC's screen is a different shape
        self.window_shape.resized(Instant::now(), drawable_size);
    }

    fn track_alt(&mut self, key: KeyCode, held: bool) {
        match key {
            KeyCode::LAlt => self.alts_held[0] = held,
            KeyCode::RAlt => self.alts_held[1] = held,
            _ => {}
        }
    }

    fn with_amiga(&self, mods: KeyMods) -> KeyMods {
        let [left, right] = self.alts_held;
        return amiga_mods(mods, left, right);
    }

    fn dispatch(&mut self, event: Event) -> bool {
        return route_event(
            &mut self.state,
            &mut self.dialogs,
            &mut self.main,
            &mut self.presses,
            &event,
        );
    }

    fn mouse_event(&mut self, x: f32, y: f32, event: impl FnOnce(Point) -> Event) {
        self.state.mouse_mods = self.with_amiga(self.mods);
        self.pointer = screen(self.video).to_screen(self.viewport, [x, y]);
        self.dispatch(event(self.pointer));
    }

    /// Paints the screen with the pointer, then through the filters when they're on. Get it with
    /// [`frame`](Self::frame).
    pub fn paint_frame(&mut self) {
        let area = screen(self.video).rect();
        let filters_on = self.filters_on();
        let mut frame = self.buffers.next_buffer(area, filters_on);
        self.paint(&mut frame);
        self.cursor_pixels.paint(&mut frame, self.pointer);
        self.lap(FramePhase::Paint);
        if !filters_on {
            self.buffers.keep(frame);
            return;
        }
        // curvature gets the pixels enlarged as far as the window shows, so it doesn't drop whole
        // rows and columns
        let shown = [
            self.viewport.w / area.w as f32,
            self.viewport.h / area.h as f32,
        ];
        let finer = shown.map(|scale| (scale.floor() as i32).clamp(1, MAX_FILTER_SCALE));
        self.buffers
            .keep_filtered(self.state.screen_filters.apply(frame, finer));
        self.lap(FramePhase::Filters);
    }

    /// What [`paint_frame`](Self::paint_frame) last painted.
    pub fn frame(&self) -> &Framebuffer {
        return self.buffers.current();
    }

    /// The frame before [`frame`](Self::frame), to compare against without a copy. `None` unless
    /// both were painted unfiltered at the same size.
    pub fn previous_frame(&self) -> Option<&Framebuffer> {
        return self.buffers.previous();
    }

    /// The screens and dialogs, without the pointer.
    pub fn paint(&mut self, target: &mut dyn RenderTarget) {
        let area = screen(self.video).rect();
        let mut painter = Painter::new(target, &self.state.palette);
        self.main.render(&self.state, area, &mut painter);
        self.dialogs.render(&self.state, area, &mut painter);
        if let Some(profiling) = &self.profiling {
            profiling.render_overlay(area, &mut painter);
        }
    }

    fn show_new_release(&mut self) {
        let Some(check) = &self.update_check else {
            return;
        };
        match check.try_recv() {
            Ok(release) => {
                update_dialog::open(&mut self.state, &release);
                self.update_check = None;
            }
            Err(TryRecvError::Disconnected) => self.update_check = None,
            Err(TryRecvError::Empty) => {}
        }
    }

    /// Once a frame, before it's painted.
    pub fn update(&mut self, host: &mut impl WindowHost) {
        let conditions = self.conditions();
        self.profile(|profiling| profiling.begin_frame(conditions));
        if self.titled != Some(self.video) {
            self.titled = Some(self.video);
            host.set_title(&window_title(self.video));
        }
        self.state.update();
        self.show_new_release();
        self.state.screen_filters.advance_frame();
        self.main.update(&mut self.state);
        self.dialogs.update(&mut self.state);
        self.follow_video(host.drawable_size());
        self.follow_fullscreen(host.window());
        self.keep_window_shape(host.window());
        #[cfg(target_os = "macos")]
        self.ask_about_menu_quit();
        if self.state.exit_requested {
            self.state.flush_config();
            host.request_quit();
        }
        self.lap(FramePhase::Update);
    }

    /// The inside of the window changed size. `drawable_size` is in physical pixels.
    pub fn resized(&mut self, drawable_size: [f32; 2]) {
        self.fit_viewport(drawable_size);
        self.window_shape.resized(Instant::now(), drawable_size);
    }

    pub fn mouse_moved(&mut self, x: f32, y: f32) {
        self.window_pointer = [x, y];
        self.mouse_event(x, y, |pos| Event::MouseMove { pos });
    }

    /// At the pointer, which is at `x`, `y` now. A touch is the left button.
    pub fn mouse_button(&mut self, button: event::MouseButton, pressed: bool, x: f32, y: f32) {
        self.window_pointer = [x, y];
        // presses in the bars around the screen would land on its edge
        if pressed && !self.viewport.contains([x, y]) {
            return;
        }
        if button == event::MouseButton::Right {
            self.state.right_button_held = pressed;
        }
        self.mouse_event(x, y, |pos| match pressed {
            true => Event::MouseDown { pos, button },
            false => Event::MouseUp { pos, button },
        });
    }

    /// `delta` is lines from a mouse wheel but logical pixels from a trackpad, so winit's
    /// `PixelDelta` needs turning into logical pixels with the window's scale factor first.
    pub fn wheel(&mut self, delta: [f32; 2]) {
        let [x, y] = self.window_pointer;
        // like presses, the bars around the screen would land on its edge
        if self.viewport.contains([x, y]) {
            self.mouse_event(x, y, |pos| Event::Wheel(Wheel { pos, delta }));
        }
    }

    /// The window's close button, or quitting once `WindowHost::request_quit` was called. False keeps
    /// the window open, while it asks about unsaved changes.
    pub fn close_requested(&mut self) -> bool {
        let closing = quit_now(&mut self.state);
        if closing {
            self.save_profile();
        }
        return closing;
    }

    /// The modifiers the system says are held, as winit's `ModifiersChanged` gives them.
    pub fn modifiers_changed(&mut self, mods: KeyMods) {
        self.mods = mods;
    }

    /// `key` is `None` for a key winit has no code for, which still says whether the text it types
    /// repeats. `repeat` is worked out like ggez does: the same scancode pressed again without a
    /// release in between.
    pub fn key_down(&mut self, key: Option<KeyCode>, repeat: bool) {
        self.key_repeated = repeat;
        let Some(key) = key else {
            return;
        };
        self.hold_key(key, true);
        self.track_alt(key, true);
        if key == KeyCode::Capital && !repeat {
            self.state.caps_lock.flip();
        }
        let now = Instant::now();
        let delay = self.state.video().clock().key_repeat_delay;
        self.repeat_held_back = repeat && !self.key_repeat.allows_repeat(key, now, delay);
        if self.repeat_held_back {
            return;
        }
        if !repeat {
            self.key_repeat.pressed(key, now);
        }
        let event = Event::Key {
            key,
            mods: self.with_amiga(self.mods),
            repeat,
        };
        self.prompt_took_key = self.state.prompt.is_some();
        self.drop_keypad_char = keypad::is_keypad(key) && !self.state.typing;
        self.dispatch(event);
    }

    /// The window lost focus, so no key or button it was holding will be let go of here.
    pub fn focus_lost(&mut self) {
        self.held_keys.clear();
        self.alts_held = [false; 2];
        self.key_repeat = KeyRepeat::default();
        self.repeat_held_back = false;
        self.mods = KeyMods::NONE;
        self.state.end_chord();
        self.state.right_button_held = false;
        for button in [event::MouseButton::Left, event::MouseButton::Right] {
            if *self.presses.pressed_on(button) != PressedOn::Other {
                let pos = self.pointer;
                self.dispatch(Event::MouseUp { pos, button });
            }
        }
    }

    pub fn key_up(&mut self, key: Option<KeyCode>) {
        let Some(key) = key else {
            return;
        };
        self.hold_key(key, false);
        self.key_repeat.released(key);
        self.track_alt(key, false);
        if !self.holding_other_keys(key) {
            self.state.end_chord();
        }
    }

    /// A typed character, after the key press that typed it.
    pub fn text(&mut self, character: char) {
        // the letter of a key that answered a prompt isn't typed as well
        if self.repeat_held_back || self.prompt_took_key || self.drop_keypad_char {
            return;
        }
        let shift = self.mods.contains(KeyMods::SHIFT);
        if let Some(caps_lock) = caps_lock_from_letter(character, shift) {
            self.state.caps_lock = caps_lock;
        }
        self.dispatch(Event::Text {
            character,
            mods: self.with_amiga(self.mods),
            repeat: self.key_repeated,
        });
    }

    // like ggez, a modifier key's own press and release change the modifiers, without waiting
    // for the system to say so
    fn hold_key(&mut self, key: KeyCode, held: bool) {
        if held {
            self.held_keys.insert(key);
        } else {
            self.held_keys.remove(&key);
        }
        if let Some(modifier) = key.modifier() {
            self.mods = match held {
                true => self.mods | modifier,
                false => self.mods - modifier,
            };
        }
    }

    fn holding_other_keys(&self, released: KeyCode) -> bool {
        return self
            .held_keys
            .iter()
            .any(|&key| key != released && key.modifier().is_none());
    }
}

pub struct FrameSchedule {
    pub at: Instant,
    /// The previous frame's time had passed already, so this one starts over from now.
    pub late: bool,
}

/// The screen is painted into one of two buffers while the other still holds the frame before, so
/// the two can be compared.
struct FrameBuffers {
    frames: [Framebuffer; 2],
    painting: usize,
    // the last frame's buffer is only worth comparing against if it was painted the same way
    previous_usable: bool,
    // the frame after the filters, which can be bigger than the screen
    filtered: Option<Framebuffer>,
}

impl FrameBuffers {
    fn new() -> Self {
        return Self {
            frames: [Framebuffer::new(0, 0), Framebuffer::new(0, 0)],
            painting: 0,
            previous_usable: false,
            filtered: None,
        };
    }

    /// A black buffer the size of `area`. Filters take the buffer and can hand back a bigger one,
    /// so with them on it's always a new one.
    fn next_buffer(&mut self, area: Rect, filters_on: bool) -> Framebuffer {
        let was_filtered = self.filtered.take().is_some();
        if filters_on {
            self.previous_usable = false;
            return Framebuffer::new(area.w, area.h);
        }
        self.painting = 1 - self.painting;
        self.previous_usable = !was_filtered && self.frames[1 - self.painting].bounds() == area;
        let mut frame = std::mem::replace(&mut self.frames[self.painting], Framebuffer::new(0, 0));
        if frame.bounds() == area {
            frame.set_clip(area);
            frame.clear(Rgba::rgb(0, 0, 0));
        } else {
            frame = Framebuffer::new(area.w, area.h);
        }
        return frame;
    }

    fn keep(&mut self, frame: Framebuffer) {
        self.frames[self.painting] = frame;
    }

    fn keep_filtered(&mut self, frame: Framebuffer) {
        self.filtered = Some(frame);
    }

    fn current(&self) -> &Framebuffer {
        return match &self.filtered {
            Some(filtered) => filtered,
            None => &self.frames[self.painting],
        };
    }

    fn previous(&self) -> Option<&Framebuffer> {
        if !self.previous_usable {
            return None;
        }
        return Some(&self.frames[1 - self.painting]);
    }
}

pub fn next_frame_time(previous: Instant, period: Duration, now: Instant) -> FrameSchedule {
    let due = previous + period;
    return FrameSchedule {
        at: due.max(now),
        late: due < now,
    };
}

// the target rate, not the measured one: setting the title every frame costs a message to the
// window system each time
fn window_title(video: VideoStandard) -> String {
    return format!("OctaMEDIC ({video} {} Hz)", video.clock().frame_rate);
}

// every quit ends up here: QUIT and Ctrl+Q once they've asked about unsaved changes, and the
// window's close button, which asks now
fn quit_now(state: &mut AppState) -> bool {
    if !state.exit_requested {
        state.confirm_if_unsaved(AppState::request_exit);
    }
    return state.exit_requested;
}

/// Where each mouse button's press went, so its release goes the same way.
#[derive(Default)]
struct Presses {
    left: PressedOn,
    right: PressedOn,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum PressedOn {
    // a prompt or a dialog, or nothing's held
    #[default]
    Other,
    Screens,
    // it was sampling's, and its release goes nowhere
    Sampling,
}

impl Presses {
    fn pressed_on(&mut self, button: event::MouseButton) -> &mut PressedOn {
        return match button {
            event::MouseButton::Left => &mut self.left,
            event::MouseButton::Right => &mut self.right,
        };
    }
}

// the prompt, then the top dialog, then the screens. a release goes back to the screens when they
// got its press, even if a prompt or dialog opened since, so whatever was pressed lets go. like a
// requester coming up ending the active gadget in Intuition. sampling comes before all of them:
// it takes everything, and the mouse buttons say what it does next
fn route_event(
    state: &mut AppState,
    dialogs: &mut DialogStack,
    screens: &mut impl Gadget<AppState, Event>,
    presses: &mut Presses,
    event: &Event,
) -> bool {
    match *event {
        Event::MouseDown { button, .. } => {
            let pressed_on = if state.sampling().is_some() {
                PressedOn::Sampling
            } else if state.prompt.is_none() && dialogs.is_empty() {
                PressedOn::Screens
            } else {
                PressedOn::Other
            };
            *presses.pressed_on(button) = pressed_on;
            if pressed_on == PressedOn::Sampling {
                state.sampling_click(button);
                return true;
            }
        }
        // forgetting the press either way
        Event::MouseUp { button, .. } => match std::mem::take(presses.pressed_on(button)) {
            PressedOn::Screens => return screens.handle_event(state, event),
            PressedOn::Sampling => return true,
            PressedOn::Other => {}
        },
        _ => {}
    }
    if state.sampling().is_some() {
        return true;
    }
    return prompt::handle_event(state, event)
        || dialogs.handle_event(state, event)
        || screens.handle_event(state, event);
}

// the key's toggle isn't in the modifiers, and it may already be on at startup, so a typed letter
// tells: uppercase without shift, or lowercase with it, means it's on
fn caps_lock_from_letter(character: char, shift: bool) -> Option<bool> {
    if !character.is_alphabetic() || character.is_uppercase() == character.is_lowercase() {
        return None;
    }
    return Some(character.is_uppercase() != shift);
}

// the pointer sprite as RGBA pixels, so it can go through the filters with the rest of the screen
struct CursorPixels {
    width: i32,
    rgba: Vec<[u8; 4]>,
}

impl CursorPixels {
    fn decode(png: &[u8]) -> Result<Self, ImageError> {
        let decoded = image::load_from_memory(png)?.to_rgba8();
        return Ok(Self {
            width: decoded.width() as i32,
            rgba: decoded.pixels().map(|pixel| pixel.0).collect(),
        });
    }

    fn paint(&self, frame: &mut Framebuffer, Point { x, y }: Point) {
        let [scale_x, scale_y] = CURSOR_SCALE.map(|scale| scale as i32);
        for (index, &[r, g, b, a]) in self.rgba.iter().enumerate() {
            if a == 0 {
                continue;
            }
            let (column, row) = (index as i32 % self.width, index as i32 / self.width);
            let pixel = Rect::new(x + column * scale_x, y + row * scale_y, scale_x, scale_y);
            frame.fill(pixel, Rgba { r, g, b, a });
        }
    }
}

fn start_update_check() -> Receiver<Release> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        if let Some(release) = update::newer_release(env!("CARGO_PKG_VERSION")) {
            let _ = sender.send(release);
        }
    });
    return receiver;
}

#[cfg(test)]
mod tests {
    use rustuition::rect::Rect;

    use super::*;
    use crate::{
        app::{
            chord::HeldChord,
            mode::{HeaderMode, MainMode},
            prompt::Prompt,
            screen_filters::FilterKind,
            state::SamplingMode,
        },
        framework::keymap::AMIGA,
    };

    fn mouse(down: bool, x: i32, y: i32) -> Event {
        let (pos, button) = (Point::new(x, y), event::MouseButton::Left);
        return match down {
            true => Event::MouseDown { pos, button },
            false => Event::MouseUp { pos, button },
        };
    }

    // stands in for the screens, keeping what it gets
    #[derive(Default)]
    struct Screens {
        events: Vec<Event>,
    }

    impl Gadget<AppState, Event> for Screens {
        fn handle_event(&mut self, _state: &mut AppState, event: &Event) -> bool {
            self.events.push(*event);
            return true;
        }

        fn render(&mut self, _state: &AppState, _area: Rect, _painter: &mut Painter) {}
    }

    #[test]
    fn sampling_takes_everything_until_a_mouse_press() {
        let mut state = state();
        let mut dialogs = DialogStack::default();
        let mut screens = Screens::default();
        let mut presses = Presses::default();
        let mut route = |state: &mut AppState, screens: &mut Screens, event: &Event| {
            route_event(state, &mut dialogs, screens, &mut presses, event);
        };
        // MONITOR clicks on press, so sampling has started before its release
        let (press, release) = (mouse(true, 5, 5), mouse(false, 5, 5));
        route(&mut state, &mut screens, &press);
        state.start_sampling_without_input(SamplingMode::Monitor);
        route(&mut state, &mut screens, &release);
        assert_eq!(screens.events, [press, release]);
        let key = Event::Key {
            key: KeyCode::Space,
            mods: KeyMods::NONE,
            repeat: false,
        };
        route(&mut state, &mut screens, &key);
        route(&mut state, &mut screens, &press);
        assert!(state.sampling().is_none());
        // and the press that stopped it doesn't let go of anything
        route(&mut state, &mut screens, &release);
        assert_eq!(screens.events, [press, release]);
    }

    #[test]
    fn a_release_goes_where_its_press_went() {
        let mut state = state();
        let mut dialogs = DialogStack::default();
        let mut screens = Screens::default();
        let mut presses = Presses::default();
        let (press, release) = (mouse(true, 5, 5), mouse(false, 5, 5));
        let mut route = |state: &mut AppState, screens: &mut Screens, event: &Event| {
            route_event(state, &mut dialogs, screens, &mut presses, event);
        };
        route(&mut state, &mut screens, &press);
        // the press opened a prompt, which gets everything but that release
        state.open_prompt(Prompt::yes_no("Sure?", |_| {}));
        route(&mut state, &mut screens, &release);
        assert_eq!(screens.events, [press, release]);
        // and a press on the prompt keeps its release there
        route(&mut state, &mut screens, &press);
        route(&mut state, &mut screens, &release);
        assert_eq!(screens.events.len(), 2);
    }

    #[test]
    fn load_asking_first_doesnt_leave_the_list_scrolling() {
        let folder =
            std::env::temp_dir().join(format!("octamedic-load-release-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        // more than the file list shows, so its scroll bar moves
        for index in 0..60 {
            std::fs::write(folder.join(format!("song{index:02}.mmd1")), []).unwrap();
        }
        let mut state = state();
        state.browser.open(&folder).unwrap();
        state.browser.select_file(Some("song00.mmd1".to_owned()));
        state.set_modes(HeaderMode::Files, MainMode::Files);
        state.set_song_name("changed");
        let mut dialogs = DialogStack::default();
        let mut main = MainView::new();
        let mut presses = Presses::default();
        let mut route = |state: &mut AppState, main: &mut MainView, event: Event| {
            route_event(state, &mut dialogs, main, &mut presses, &event);
            main.update(state);
        };
        let draw = |main: &mut MainView, state: &AppState| {
            let mut screen = Framebuffer::new(640, 256);
            main.render(
                state,
                screen.bounds(),
                &mut Painter::new(&mut screen, &state.palette),
            );
            return screen;
        };
        main.update(&mut state);
        let before = draw(&mut main, &state);
        // LOAD SONG asks about the changes, and the prompt is open when it's let go
        route(&mut state, &mut main, mouse(true, 170, 22));
        assert!(state.prompt.is_some());
        route(&mut state, &mut main, mouse(false, 170, 22));
        let no = Event::Key {
            key: KeyCode::N,
            mods: KeyMods::NONE,
            repeat: false,
        };
        route(&mut state, &mut main, no);
        assert!(state.prompt.is_none());
        // drag the file list's scroll bar down and let go
        route(&mut state, &mut main, mouse(true, 444, 105));
        route(
            &mut state,
            &mut main,
            Event::MouseMove {
                pos: Point::new(444, 150),
            },
        );
        route(&mut state, &mut main, mouse(false, 444, 150));
        let let_go = draw(&mut main, &state);
        // it's let go, so moving on doesn't scroll it any further
        route(
            &mut state,
            &mut main,
            Event::MouseMove {
                pos: Point::new(444, 190),
            },
        );
        let after = draw(&mut main, &state);
        let _ = std::fs::remove_dir_all(&folder);
        assert!(let_go != before, "the drag scrolled the list");
        assert!(after == let_go);
    }

    #[test]
    fn cursor_paints_into_the_framebuffer() {
        let cursor = CursorPixels::decode(CURSOR).unwrap();
        let mut frame = Framebuffer::new(64, 32);
        cursor.paint(&mut frame, Point::new(10, 5));
        let changed: Vec<(i32, i32)> = (0..32)
            .flat_map(|y| (0..64).map(move |x| (x, y)))
            .filter(|&(x, y)| frame.pixel(x, y) != Some([0, 0, 0]))
            .collect();
        assert!(!changed.is_empty());
        let width = cursor.width * CURSOR_SCALE[0] as i32;
        assert!(
            changed
                .iter()
                .all(|&(x, y)| (10..10 + width).contains(&x) && y >= 5)
        );
        // twice as wide as the sprite, like the GPU draws it
        assert!(changed.iter().any(|&(x, _)| x >= 10 + cursor.width));
    }

    #[test]
    fn letters_tell_whether_caps_lock_is_on() {
        assert_eq!(caps_lock_from_letter('A', false), Some(true));
        assert_eq!(caps_lock_from_letter('a', false), Some(false));
        assert_eq!(caps_lock_from_letter('a', true), Some(true));
        assert_eq!(caps_lock_from_letter('A', true), Some(false));
        assert_eq!(caps_lock_from_letter('5', false), None);
    }

    fn state() -> AppState {
        return AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
    }

    fn answer(state: &mut AppState, key: KeyCode) {
        let event = Event::Key {
            key,
            mods: KeyMods::NONE,
            repeat: false,
        };
        assert!(prompt::handle_event(state, &event));
    }

    #[test]
    fn the_title_shows_the_target_rate() {
        assert_eq!(window_title(VideoStandard::Pal), "OctaMEDIC (PAL 50 Hz)");
        assert_eq!(window_title(VideoStandard::Ntsc), "OctaMEDIC (NTSC 60 Hz)");
    }

    #[test]
    fn a_frame_is_late_when_its_time_had_passed() {
        let start = Instant::now();
        let period = Duration::from_millis(20);
        let on_time = next_frame_time(start, period, start + period);
        assert_eq!((on_time.at, on_time.late), (start + period, false));
        let late = next_frame_time(start, period, start + period * 3);
        assert_eq!((late.at, late.late), (start + period * 3, true));
    }

    #[test]
    fn closing_a_saved_song_quits() {
        assert!(quit_now(&mut state()));
    }

    #[test]
    fn closing_with_unsaved_changes_asks_first() {
        let mut state = state();
        state.set_song_name("changed");
        assert!(!quit_now(&mut state));
        answer(&mut state, KeyCode::N);
        assert!(!quit_now(&mut state));
        answer(&mut state, KeyCode::Y);
        // the yes doesn't ask again
        assert!(quit_now(&mut state));
        assert!(state.prompt.is_none());
    }

    // taller than the screen, so there are bars above and below it
    fn app() -> App {
        return App::with_state(state(), [1280.0, 1536.0]).unwrap();
    }

    // in the bar above the screen, and on the screen
    fn bar_and_screen(app: &App) -> ([f32; 2], [f32; 2]) {
        let Viewport { x, y, .. } = app.viewport();
        assert!(y > 2.0);
        return ([x + 10.0, y / 2.0], [x + 10.0, y + 10.0]);
    }

    #[test]
    fn a_modifier_key_counts_from_its_own_press() {
        let mut app = app();
        // the system hasn't said shift is held yet
        app.key_down(Some(KeyCode::LShift), false);
        app.text('A');
        assert!(!app.state.caps_lock);
        app.key_up(Some(KeyCode::LShift));
        app.text('A');
        assert!(app.state.caps_lock);
    }

    #[test]
    fn caps_lock_flips_on_its_press_but_not_its_repeats() {
        let mut app = app();
        app.key_down(Some(KeyCode::Capital), false);
        assert!(app.state.caps_lock);
        app.key_down(Some(KeyCode::Capital), true);
        assert!(app.state.caps_lock);
        app.key_up(Some(KeyCode::Capital));
        app.key_down(Some(KeyCode::Capital), false);
        assert!(!app.state.caps_lock);
    }

    #[test]
    fn an_early_repeat_types_nothing() {
        let mut app = app();
        app.key_down(Some(KeyCode::A), false);
        app.text('a');
        app.key_down(Some(KeyCode::A), true);
        app.text('A');
        assert!(!app.state.caps_lock);
    }

    #[test]
    fn a_key_that_answers_a_prompt_isnt_typed() {
        let mut app = app();
        app.state.open_prompt(Prompt::yes_no("Sure?", |_| {}));
        app.key_down(Some(KeyCode::Y), false);
        assert!(app.state.prompt.is_none());
        app.text('Y');
        assert!(!app.state.caps_lock);
        app.key_up(Some(KeyCode::Y));
        app.key_down(Some(KeyCode::B), false);
        app.text('B');
        assert!(app.state.caps_lock);
    }

    #[test]
    fn a_chord_ends_when_its_last_key_is_let_go() {
        let mut app = app();
        for key in [KeyCode::Q, KeyCode::W, KeyCode::LShift] {
            app.key_down(Some(key), false);
        }
        app.state.held_chord = Some(HeldChord {
            first_track: 0,
            line: 0,
            tracks: Vec::new(),
            entered: false,
        });
        app.key_up(Some(KeyCode::Q));
        assert!(app.state.held_chord.is_some());
        // shift's still held, but it's not part of the chord
        app.key_up(Some(KeyCode::W));
        assert!(app.state.held_chord.is_none());
    }

    #[test]
    fn right_alt_is_the_amiga_key() {
        let mut app = app();
        let (_, on_screen) = bar_and_screen(&app);
        app.key_down(Some(KeyCode::RAlt), false);
        app.modifiers_changed(KeyMods::ALT);
        app.mouse_moved(on_screen[0], on_screen[1]);
        assert_eq!(app.state.mouse_mods, AMIGA);
        app.key_down(Some(KeyCode::LAlt), false);
        app.mouse_moved(on_screen[0], on_screen[1]);
        assert_eq!(app.state.mouse_mods, AMIGA | KeyMods::ALT);
        app.key_up(Some(KeyCode::RAlt));
        // letting go of either Alt drops ALT until the system says the other's still held
        app.modifiers_changed(KeyMods::ALT);
        app.mouse_moved(on_screen[0], on_screen[1]);
        assert_eq!(app.state.mouse_mods, KeyMods::ALT);
    }

    #[test]
    fn only_left_alt_with_enter_goes_fullscreen() {
        let mut app = app();
        // right Alt is the Amiga key, so Amiga+Enter is not Alt+Enter
        app.key_down(Some(KeyCode::RAlt), false);
        app.modifiers_changed(KeyMods::ALT);
        app.key_down(Some(KeyCode::Return), false);
        assert!(!app.state.take_fullscreen_toggle());
        app.key_up(Some(KeyCode::Return));
        app.key_up(Some(KeyCode::RAlt));
        app.modifiers_changed(KeyMods::NONE);
        app.key_down(Some(KeyCode::Return), false);
        assert!(!app.state.take_fullscreen_toggle());
        app.key_up(Some(KeyCode::Return));
        app.key_down(Some(KeyCode::LAlt), false);
        app.modifiers_changed(KeyMods::ALT);
        app.key_down(Some(KeyCode::Return), false);
        assert!(app.state.take_fullscreen_toggle());
        // winit then sends the character the key typed, which mustn't go anywhere
        app.text('\r');
        assert!(!app.state.take_fullscreen_toggle());
    }

    #[test]
    fn presses_in_the_bars_are_ignored_but_not_releases() {
        let mut app = app();
        let (in_bar, on_screen) = bar_and_screen(&app);
        let right = event::MouseButton::Right;
        app.mouse_button(right, true, in_bar[0], in_bar[1]);
        assert!(!app.state.right_button_held);
        app.mouse_button(right, true, on_screen[0], on_screen[1]);
        assert!(app.state.right_button_held);
        app.mouse_button(right, false, in_bar[0], in_bar[1]);
        assert!(!app.state.right_button_held);
    }

    #[test]
    fn the_wheel_turns_where_the_pointer_was_last() {
        let mut app = app();
        let (in_bar, on_screen) = bar_and_screen(&app);
        app.mouse_moved(on_screen[0], on_screen[1]);
        app.modifiers_changed(KeyMods::SHIFT);
        app.wheel([0.0, 1.0]);
        assert_eq!(app.state.mouse_mods, KeyMods::SHIFT);
        app.mouse_moved(in_bar[0], in_bar[1]);
        app.modifiers_changed(KeyMods::CTRL);
        app.wheel([0.0, 1.0]);
        assert_eq!(app.state.mouse_mods, KeyMods::SHIFT);
    }

    #[test]
    fn losing_focus_lets_go_of_everything() {
        let mut app = app();
        let (_, on_screen) = bar_and_screen(&app);
        app.key_down(Some(KeyCode::RAlt), false);
        app.key_down(Some(KeyCode::Q), false);
        app.mouse_button(event::MouseButton::Right, true, on_screen[0], on_screen[1]);
        assert!(app.state.right_button_held);
        app.focus_lost();
        assert!(app.held_keys.is_empty());
        assert_eq!(app.alts_held, [false; 2]);
        assert_eq!(app.mods, KeyMods::NONE);
        assert!(!app.state.right_button_held);
        assert!(*app.presses.pressed_on(event::MouseButton::Right) == PressedOn::Other);
    }

    #[test]
    fn closing_the_app_with_unsaved_changes_asks_first() {
        let mut app = app();
        app.state.set_song_name("changed");
        assert!(!app.close_requested());
        assert!(app.state.prompt.is_some());
    }

    #[test]
    fn the_frame_is_the_screen_with_the_pointer() {
        let mut app = app();
        let (_, on_screen) = bar_and_screen(&app);
        app.paint_frame();
        let before = app.frame().clone();
        assert_eq!([before.width(), before.height()], [640, 256]);
        app.mouse_moved(on_screen[0], on_screen[1] + 100.0);
        app.paint_frame();
        assert!(*app.frame() != before);
    }

    fn painted_fresh(app: &mut App) -> Framebuffer {
        let area = screen(app.video).rect();
        let mut fresh = Framebuffer::new(area.w, area.h);
        app.paint(&mut fresh);
        app.cursor_pixels.paint(&mut fresh, app.pointer);
        return fresh;
    }

    #[test]
    fn swapped_buffers_paint_the_same_as_fresh_ones() {
        let mut app = app();
        let (_, on_screen) = bar_and_screen(&app);
        for step in 0..4 {
            app.mouse_moved(
                on_screen[0] + step as f32 * 30.0,
                on_screen[1] + step as f32 * 20.0,
            );
            let expected = painted_fresh(&mut app);
            app.paint_frame();
            assert!(*app.frame() == expected);
        }
        assert!(app.previous_frame().is_some());
        let last = app.frame().clone();
        app.mouse_moved(on_screen[0], on_screen[1]);
        app.paint_frame();
        assert!(app.previous_frame() == Some(&last));

        app.state.set_video(VideoStandard::Ntsc);
        app.follow_video([1280.0, 1536.0]);
        for _ in 0..3 {
            let expected = painted_fresh(&mut app);
            app.paint_frame();
            assert!(*app.frame() == expected);
        }
        app.state.set_video(VideoStandard::Pal);
        app.follow_video([1280.0, 1536.0]);
        app.paint_frame();
        let expected = painted_fresh(&mut app);
        assert!(*app.frame() == expected);
    }

    #[test]
    fn filtered_frames_are_the_same_as_fresh_ones() {
        let mut app = app();
        app.paint_frame();
        app.paint_frame();
        app.state.screen_filters.add(FilterKind::Scanlines);
        assert!(app.filters_on());
        let finer = [1, 1];
        for _ in 0..3 {
            let fresh = painted_fresh(&mut app);
            let expected = app.state.screen_filters.apply(fresh, finer);
            app.paint_frame();
            assert!(app.previous_frame().is_none());
            assert!(*app.frame() == expected);
        }
    }
}
