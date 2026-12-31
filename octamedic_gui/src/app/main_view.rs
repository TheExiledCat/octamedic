use rustuition::{
    gadget::Gadget,
    painter::{Align, CHAR_HEIGHT, Painter, Pen},
    rect::Rect,
    text::Line,
};

use crate::{
    app::{
        copyright_bar::CopyrightBar,
        debug_console::DebugConsole,
        footer::{Footer, INFO_HEIGHT},
        header::{Header, files::hot_save},
        main::MainScreens,
        mode::{HeaderMode, MainMode, buttons::ModeBinding},
        screen_filters::open_filters_dialog,
        state::{AppState, PlayStart, SamplingMode},
        title_bar::TitleBar,
    },
    framework::{
        event::{Event, MouseButton},
        keymap::{Action, Key, KeyActions, Keymap},
        keys::{KeyCode, KeyMods},
    },
};

// the footer takes the rest of the screen
const TITLE_HEIGHT: i32 = 13;
const HEADER_HEIGHT: i32 = 64;
const EDITOR_HEIGHT: i32 = 120;

const CONSOLE_HEIGHT: i32 = 128;

// the notification bar covers the title bar
const NOTIFICATION_TEXT_X: i32 = 2;

// Ctrl and the function keys, in the order of the manual's list of panels
const PANEL_KEYS: [(KeyCode, ModeBinding, &str); 10] = [
    (
        KeyCode::F1,
        ModeBinding::Both(HeaderMode::Files, MainMode::Files),
        "Files",
    ),
    (KeyCode::F2, ModeBinding::Play, "Play"),
    (
        KeyCode::F3,
        ModeBinding::Header(HeaderMode::Instrument),
        "Instruments",
    ),
    (KeyCode::F4, ModeBinding::Header(HeaderMode::Block), "Block"),
    (KeyCode::F5, ModeBinding::Header(HeaderMode::Edit), "Edit"),
    (KeyCode::F6, ModeBinding::Header(HeaderMode::Misc), "Misc"),
    (
        KeyCode::F7,
        ModeBinding::Header(HeaderMode::Volume),
        "Volume",
    ),
    (KeyCode::F8, ModeBinding::Main(MainMode::Midi), "MIDI"),
    (
        KeyCode::F9,
        ModeBinding::Header(HeaderMode::Transpose),
        "Transpose",
    ),
    (
        KeyCode::F10,
        ModeBinding::Header(HeaderMode::Range),
        "Range",
    ),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MainAction {
    Quit,
    ToggleVideo,
    ScreenFilters,
    ToggleProfiler,
    ToggleFullscreen,
    Play(PlayStart),
    ToggleFilter,
    Panel(ModeBinding),
    HotSave,
}

impl Action for MainAction {
    // starting again while held would keep restarting, and toggling would flicker
    fn repeats(self) -> bool {
        return !matches!(
            self,
            MainAction::Play(_) | MainAction::ToggleFullscreen | MainAction::HotSave
        );
    }
}

pub struct MainView {
    keys: Keymap<MainAction>,
    title: TitleBar,
    header: Header,
    screens: MainScreens,
    footer: Footer,
    console: DebugConsole,
    copyright: CopyrightBar,
}

impl MainView {
    pub fn new() -> Self {
        let keys = Keymap::new("main")
            .bind(Key::ctrl(KeyCode::Q), MainAction::Quit, "Quit")
            .bind(Key::ctrl(KeyCode::S), MainAction::HotSave, "Hot save")
            // temporary, until there's a setting for it
            .bind(Key::ctrl(KeyCode::F12), MainAction::ToggleVideo, "PAL/NTSC")
            .bind(
                Key::ctrl(KeyCode::F11),
                MainAction::ScreenFilters,
                "Filters",
            )
            // Ctrl+F10 is the RANGE panel's
            .bind(
                Key::new(KeyCode::F10, KeyMods::CTRL | KeyMods::SHIFT),
                MainAction::ToggleProfiler,
                "Profiler",
            )
            // left Alt only: right Alt is the Amiga key, which counts as Amiga and not as Alt
            .bind(
                Key::alt(KeyCode::Return),
                MainAction::ToggleFullscreen,
                "Fullscreen",
            )
            .bind(
                Key::amiga(KeyCode::P),
                MainAction::Play(PlayStart::Song),
                "Play song",
            )
            .bind(
                Key::new(KeyCode::Space, KeyMods::SHIFT | KeyMods::ALT),
                MainAction::Play(PlayStart::Song),
                "Play song",
            )
            .bind(
                Key::amiga(KeyCode::Space),
                MainAction::Play(PlayStart::Block),
                "Play block",
            )
            .bind(
                Key::alt(KeyCode::Space),
                MainAction::Play(PlayStart::ContinueBlock),
                "Cont. block",
            );
        let keys = keys.bind(Key::amiga(KeyCode::F), MainAction::ToggleFilter, "Filter");
        // macOS's own shortcut for it, which the window menu would answer if winit had one
        #[cfg(target_os = "macos")]
        let keys = keys.bind(
            Key::new(KeyCode::F, KeyMods::CTRL | KeyMods::LOGO),
            MainAction::ToggleFullscreen,
            "Fullscreen",
        );
        let keys = PANEL_KEYS
            .into_iter()
            .fold(keys, |keys, (code, panel, name)| {
                return keys.bind(Key::ctrl(code), MainAction::Panel(panel), name);
            });
        return Self {
            keys,
            title: TitleBar::new(),
            header: Header::new(),
            screens: MainScreens::new(),
            footer: Footer::new(),
            console: DebugConsole::default(),
            copyright: CopyrightBar::default(),
        };
    }

    fn widgets(&mut self, mode: MainMode) -> Vec<&mut dyn Gadget<AppState, Event>> {
        // the footer first, its song name box needs every click to know when it's left
        let mut widgets: Vec<&mut dyn Gadget<AppState, Event>> =
            vec![&mut self.footer, &mut self.title, &mut self.header];
        widgets.extend(self.screens.screen(mode));
        return widgets;
    }

    // every panel sees a click, so a text box in one finds out a click in another took its
    // focus. anything else stops at the first that takes it
    fn pass_to_widgets(&mut self, state: &mut AppState, event: &Event) -> bool {
        let mut widgets = self.widgets(state.main_mode()).into_iter();
        if matches!(event, Event::MouseDown { .. }) {
            return widgets.fold(false, |taken, widget| {
                widget.handle_event(state, event) | taken
            });
        }
        return widgets.any(|widget| widget.handle_event(state, event));
    }
}

impl Gadget<AppState, Event> for MainView {
    fn update(&mut self, state: &mut AppState) {
        state.typing = false;
        for widget in self.widgets(state.main_mode()) {
            widget.update(state);
        }
    }

    fn handle_event(&mut self, state: &mut AppState, event: &Event) -> bool {
        // global keys first, or a child eats them
        let taken = self.console.handle_event(state, event)
            || self.copyright.handle_event(state, event)
            || self.dispatch(state, event)
            || self.pass_to_widgets(state, event);
        let right_click = matches!(
            event,
            Event::MouseDown {
                button: MouseButton::Right,
                ..
            }
        );
        if !taken && right_click {
            state.displays_off = !state.displays_off;
            return true;
        }
        // last, so a text field being typed in gets its space first. space stops, shift+space
        // continues the song, like the STOP and CONT. SONG buttons
        let space_stops =
            |mods: &KeyMods| mods.contains(KeyMods::SHIFT) || !state.space_bar_deletes();
        if let Some(mods) = space_bar_mods(event).filter(|_| !taken).filter(space_stops) {
            if mods.contains(KeyMods::SHIFT) {
                state.start(PlayStart::ContinueSong);
            } else {
                state.stop();
            }
            return true;
        }
        // any screen plays the keyboard's notes, unless a text field or the block editor took them
        if let Some(key) = typed_key(event).filter(|_| !taken) {
            if state.chord_mode && is_repeat(event) {
                return state.key_to_note(key).is_some();
            }
            if state.chord_mode {
                return state.play_chord_key(key);
            }
            return state.play_key(state.cursor.track, key).is_some();
        }
        return taken;
    }

    fn render(&mut self, state: &AppState, area: Rect, painter: &mut Painter) {
        let (title, rest) = area.split_top(TITLE_HEIGHT);
        let (header, rest) = rest.split_top(HEADER_HEIGHT);
        // NTSC is too short for all of it, the editor gives up lines so the info line stays
        let editor_height = EDITOR_HEIGHT.min(rest.h - INFO_HEIGHT);
        let (editor, footer) = rest.split_top(editor_height);
        self.title.render(state, title, painter);
        self.copyright.render(state, title, painter);
        self.header.render(state, header, painter);
        match self.screens.screen(state.main_mode()) {
            Some(screen) => screen.render(state, editor, painter),
            None => {
                painter.fill(editor, Pen::BACKGROUND);

                painter.line_in(
                    editor,
                    &Line::from("Not implemented yet"),
                    Pen::SHINE,
                    Align::Center,
                );
            }
        }
        self.footer.render(state, footer, painter);
        let (console, _) = area.split_top(CONSOLE_HEIGHT);
        self.console.render(state, console, painter);
        let prompt = state.prompt.as_ref().map(|prompt| prompt.text());
        let sampling = sampling_text(state);
        let sampling = sampling.as_deref();
        if let Some(text) = sampling.or(prompt).or(state.notification.as_deref()) {
            let bar = Rect::new(area.x, area.y, area.w, TITLE_HEIGHT);
            let y = bar.y + (bar.h - CHAR_HEIGHT + 1) / 2;
            painter.fill(bar, Pen::BACKGROUND);
            painter.text(bar.x + NOTIFICATION_TEXT_X, y, text, Pen::SHINE);
        }
    }
}

fn sampling_text(state: &AppState) -> Option<String> {
    return Some(match state.sampling()? {
        SamplingMode::Monitor => "Monitoring: press a mouse button to stop".to_owned(),
        SamplingMode::ReadyToRecord => format!(
            "Records {}: left mouse button starts, right gives up",
            seconds(state.record_seconds().unwrap_or(0.0))
        ),
        SamplingMode::Recording => "Recording: right mouse button stops".to_owned(),
    });
}

fn seconds(seconds: f64) -> String {
    return format!("{seconds:.2} s");
}

// a typed character that isn't part of a shortcut
fn typed_key(event: &Event) -> Option<char> {
    let Event::Text {
        character, mods, ..
    } = *event
    else {
        return None;
    };
    if mods.intersects(KeyMods::CTRL | KeyMods::ALT | KeyMods::LOGO) {
        return None;
    }
    return Some(character);
}

fn is_repeat(event: &Event) -> bool {
    return matches!(event, Event::Text { repeat: true, .. });
}

// what's held with a typed space, if it's not a shortcut
fn space_bar_mods(event: &Event) -> Option<KeyMods> {
    let Event::Text {
        character: ' ',
        mods,
        ..
    } = *event
    else {
        return None;
    };
    if mods.intersects(KeyMods::CTRL | KeyMods::ALT | KeyMods::LOGO) {
        return None;
    }
    return Some(mods);
}

impl KeyActions for MainView {
    type Action = MainAction;

    fn keymap(&self) -> &Keymap<MainAction> {
        return &self.keys;
    }

    fn perform(&mut self, action: MainAction, state: &mut AppState) {
        match action {
            MainAction::Quit => state.confirm_if_unsaved(AppState::request_exit),
            MainAction::ToggleVideo => state.set_video(state.video().other()),
            MainAction::ScreenFilters => open_filters_dialog(state),
            MainAction::ToggleProfiler => state.toggle_profiler_overlay(),
            MainAction::ToggleFullscreen => state.toggle_fullscreen(),
            MainAction::Play(start) => state.start(start),
            MainAction::ToggleFilter => state.set_filter(!state.song().flags.filter_on),
            MainAction::Panel(panel) => panel.apply(state),
            MainAction::HotSave => hot_save(state),
        }
    }

    fn describe(action: MainAction) -> &'static str {
        return match action {
            MainAction::Quit => "Quit OctaMEDIC",
            MainAction::ToggleVideo => "Switch between PAL and NTSC",
            MainAction::ScreenFilters => "Scanlines and other screen filters",
            MainAction::ToggleProfiler => "Show or hide the live frame timing numbers",
            MainAction::ToggleFullscreen => "Switch between fullscreen and a window",
            MainAction::Play(PlayStart::Song) => "Play the song from the start",
            MainAction::Play(PlayStart::ContinueSong) => "Continue playing the song",
            MainAction::Play(PlayStart::Block) => "Play the block from the start",
            MainAction::Play(PlayStart::ContinueBlock) => "Continue playing the block",
            MainAction::ToggleFilter => "Switch the low pass filter on or off",
            MainAction::Panel(_) => "Show a panel",
            MainAction::HotSave => "Save over the song file last loaded or saved",
        };
    }
}

#[cfg(test)]
mod tests {
    use octamedic_core::{
        data::{pattern::OctamedicPattern, project::OctamedicProject},
        engine::handle::EngineHandle,
    };
    use rustuition::rect::Point;

    use super::*;

    #[test]
    fn ready_to_record_says_how_long_it_takes() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        assert_eq!(sampling_text(&state), None);
        state.start_sampling_without_input(SamplingMode::ReadyToRecord);
        let text = sampling_text(&state).unwrap();
        assert!(text.starts_with("Records 0.00 s:"), "{text}");
        // a 32K buffer at PAL's 428 is a bit under 4 seconds
        assert_eq!(seconds(32768.0 / 8287.0), "3.95 s");
    }

    fn right_click(view: &mut MainView, state: &mut AppState) -> bool {
        let event = Event::MouseDown {
            pos: Point::new(300, 150),
            button: MouseButton::Right,
        };
        return view.handle_event(state, &event);
    }

    #[test]
    fn f1_to_f5_pick_the_octave_on_any_screen() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        state.set_modes(
            crate::app::mode::HeaderMode::Instrument,
            MainMode::SampleEditor,
        );
        let mut view = MainView::new();
        let keys = [
            KeyCode::F1,
            KeyCode::F2,
            KeyCode::F3,
            KeyCode::F4,
            KeyCode::F5,
        ];
        for (octave, key) in (1..).zip(keys) {
            let event = Event::Key {
                key,
                mods: KeyMods::NONE,
                repeat: false,
            };
            assert!(view.handle_event(&mut state, &event));
            assert_eq!(state.current_octave, octave, "{key:?}");
        }
    }

    #[test]
    fn play_keys() {
        use crate::framework::keymap::AMIGA;

        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        let mut view = MainView::new();
        let mut press = |state: &mut AppState, key, mods| {
            let event = Event::Key {
                key,
                mods,
                repeat: false,
            };
            assert!(view.handle_event(state, &event));
            return state.started();
        };
        let space = KeyCode::Space;
        assert_eq!(press(&mut state, KeyCode::P, AMIGA), Some(PlayStart::Song));
        assert_eq!(press(&mut state, space, AMIGA), Some(PlayStart::Block));
        let alt = KeyMods::ALT;
        assert_eq!(
            press(&mut state, space, alt),
            Some(PlayStart::ContinueBlock)
        );
        let shift_alt = KeyMods::SHIFT | KeyMods::ALT;
        assert_eq!(press(&mut state, space, shift_alt), Some(PlayStart::Song));
    }

    #[test]
    fn alt_enter_toggles_fullscreen_and_nothing_else_does() {
        use crate::framework::keymap::AMIGA;
        let mut view = MainView::new();
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        let mut press = |state: &mut AppState, key, mods| {
            let event = Event::Key {
                key,
                mods,
                repeat: false,
            };
            view.handle_event(state, &event);
            return state.take_fullscreen_toggle();
        };
        assert!(press(&mut state, KeyCode::Return, KeyMods::ALT));
        assert!(!press(&mut state, KeyCode::Return, AMIGA));
        assert!(!press(&mut state, KeyCode::Return, KeyMods::NONE));
        assert!(!press(
            &mut state,
            KeyCode::Return,
            KeyMods::SHIFT | KeyMods::ALT
        ));
        assert!(!press(&mut state, KeyCode::Return, KeyMods::CTRL));
    }

    #[test]
    fn ctrl_q_asks_about_unsaved_changes() {
        let ctrl_q = Event::Key {
            key: KeyCode::Q,
            mods: KeyMods::CTRL,
            repeat: false,
        };
        let mut view = MainView::new();
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        state.set_song_name("changed");
        assert!(view.handle_event(&mut state, &ctrl_q));
        assert!(!state.exit_requested);
        assert!(state.prompt.is_some());

        let mut saved = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        assert!(view.handle_event(&mut saved, &ctrl_q));
        assert!(saved.exit_requested);
    }

    fn press_profiler_key(state: &mut AppState) {
        let event = Event::Key {
            key: KeyCode::F10,
            mods: KeyMods::CTRL | KeyMods::SHIFT,
            repeat: false,
        };
        assert!(MainView::new().handle_event(state, &event));
    }

    #[test]
    fn the_profiler_key_says_so_when_the_setting_is_off() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        state.config_mut().profiler = false;
        press_profiler_key(&mut state);
        assert_eq!(
            state.notification.as_deref(),
            Some("The profiler is off in settings")
        );
        assert!(!state.profiler_overlay_shown());
    }

    #[test]
    fn the_profiler_key_toggles_the_overlay_when_the_setting_is_on() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        state.config_mut().profiler = true;
        press_profiler_key(&mut state);
        assert!(state.profiler_overlay_shown());
        assert!(state.notification.is_none());
        press_profiler_key(&mut state);
        assert!(!state.profiler_overlay_shown());
    }

    #[test]
    fn ctrl_and_a_function_key_shows_a_panel() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        let mut view = MainView::new();
        // each starts from the PLAY panel over the block editor
        let panels = [
            (KeyCode::F1, HeaderMode::Files, MainMode::Files),
            (KeyCode::F2, HeaderMode::Play, MainMode::BlockEditor),
            (KeyCode::F3, HeaderMode::Instrument, MainMode::BlockEditor),
            (KeyCode::F4, HeaderMode::Block, MainMode::BlockEditor),
            (KeyCode::F5, HeaderMode::Edit, MainMode::BlockEditor),
            (KeyCode::F6, HeaderMode::Misc, MainMode::BlockEditor),
            (KeyCode::F7, HeaderMode::Volume, MainMode::BlockEditor),
            (KeyCode::F8, HeaderMode::Play, MainMode::Midi),
            (KeyCode::F9, HeaderMode::Transpose, MainMode::BlockEditor),
            (KeyCode::F10, HeaderMode::Range, MainMode::BlockEditor),
        ];
        for (key, header, main) in panels {
            state.set_modes(HeaderMode::Play, MainMode::BlockEditor);
            let event = Event::Key {
                key,
                mods: KeyMods::CTRL,
                repeat: false,
            };
            assert!(view.handle_event(&mut state, &event), "{key:?}");
            assert_eq!(
                (state.header_mode(), state.main_mode()),
                (header, main),
                "{key:?}"
            );
        }
    }

    #[test]
    fn ctrl_a_switches_the_auto_advance() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        let mut view = MainView::new();
        let before = state.space_enabled;
        let event = Event::Key {
            key: KeyCode::A,
            mods: KeyMods::CTRL,
            repeat: false,
        };
        assert!(view.handle_event(&mut state, &event));
        assert_ne!(state.space_enabled, before);
    }

    #[test]
    fn amiga_f_switches_the_filter() {
        use crate::framework::keymap::AMIGA;

        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        let mut view = MainView::new();
        let before = state.song().flags.filter_on;
        let event = Event::Key {
            key: KeyCode::F,
            mods: AMIGA,
            repeat: false,
        };
        assert!(view.handle_event(&mut state, &event));
        assert_eq!(state.song().flags.filter_on, !before);
    }

    #[test]
    fn keypad_edits_the_sequence() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        for index in 1..=2 {
            state
                .song_mut()
                .insert_pattern(index, OctamedicPattern::new());
        }
        let mut view = MainView::new();
        let mut press = |state: &mut AppState, key| {
            let event = Event::Key {
                key,
                mods: KeyMods::CTRL,
                repeat: false,
            };
            assert!(view.handle_event(state, &event));
        };
        let blocks = |state: &AppState| {
            let sequence = state.song().sequence();
            sequence.iter().map(|block| block.0).collect::<Vec<_>>()
        };
        press(&mut state, KeyCode::Numpad5);
        press(&mut state, KeyCode::Numpad6);
        press(&mut state, KeyCode::Numpad6);
        assert_eq!(blocks(&state), [0, 2]);
        assert_eq!(state.active_sequence_index, 1);
        press(&mut state, KeyCode::Numpad8);
        press(&mut state, KeyCode::Numpad0);
        assert_eq!(blocks(&state), [0, 0, 2]);
        press(&mut state, KeyCode::Numpad2);
        press(&mut state, KeyCode::Numpad4);
        assert_eq!(blocks(&state), [0, 0, 1]);
        press(&mut state, KeyCode::Numpad7);
        assert_eq!(state.active_sequence_index, 0);
        press(&mut state, KeyCode::NumpadDecimal);
        assert_eq!(blocks(&state), [0, 1]);
        press(&mut state, KeyCode::Numpad1);
        assert_eq!(state.active_sequence_index, 1);
    }

    #[test]
    fn caps_lock_keypad_needs_no_ctrl() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        let mut view = MainView::new();
        let keypad_5 = Event::Key {
            key: KeyCode::Numpad5,
            mods: KeyMods::NONE,
            repeat: false,
        };
        // without Caps Lock it's the EDIT panel's keypad map, track 9 on and off by default
        assert!(view.handle_event(&mut state, &keypad_5));
        assert!(state.is_track_muted(9));
        assert_eq!(state.song().sequence().len(), 1);
        state.caps_lock = true;
        assert!(view.handle_event(&mut state, &keypad_5));
        assert_eq!(state.song().sequence().len(), 2);
    }

    #[test]
    fn notes_play_on_any_screen() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        state.set_modes(crate::app::mode::HeaderMode::Play, MainMode::SampleEditor);
        let mut view = MainView::new();
        assert!(view.handle_event(&mut state, &Event::text('z')));
        // not a note key
        assert!(!view.handle_event(&mut state, &Event::text('`')));
        let with_ctrl = Event::Text {
            character: 'z',
            mods: KeyMods::CTRL,
            repeat: false,
        };
        assert!(!view.handle_event(&mut state, &with_ctrl));
    }

    #[test]
    fn shift_space_continues_the_song() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        let mut view = MainView::new();
        let shift_space = Event::Text {
            character: ' ',
            mods: KeyMods::SHIFT,
            repeat: false,
        };
        assert!(view.handle_event(&mut state, &shift_space));
        assert_eq!(state.started(), Some(PlayStart::ContinueSong));
        assert!(view.handle_event(&mut state, &Event::text(' ')));
        assert_eq!(state.started(), None);
    }

    #[test]
    fn space_stops_unless_typing() {
        use rustuition::target::Framebuffer;

        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        state.set_song_name("ab");
        let mut view = MainView::new();
        assert!(view.handle_event(&mut state, &Event::text(' ')));
        view.update(&mut state);
        let mut screen = Framebuffer::new(640, 256);
        view.render(
            &state,
            screen.bounds(),
            &mut Painter::new(&mut screen, &state.palette),
        );
        let song_name = Event::MouseDown {
            pos: Point::new(600, 200),
            button: MouseButton::Left,
        };
        assert!(view.handle_event(&mut state, &song_name));
        assert!(view.handle_event(&mut state, &Event::text(' ')));
        assert_eq!(state.song().name(), "ab ");
    }

    #[test]
    fn right_click_copyright() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        let mut view = MainView::new();
        assert!(right_click(&mut view, &mut state));
        assert!(state.displays_off);
        assert!(!state.active_meters().scopes);
        assert!(right_click(&mut view, &mut state));
        assert!(!state.displays_off);
    }

    #[test]
    fn notification_bar_across_the_top() {
        use rustuition::{painter::text_width, target::Framebuffer};

        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        let mut view = MainView::new();
        let mut draw = |state: &AppState| {
            let mut screen = Framebuffer::new(640, 256);
            view.render(
                state,
                screen.bounds(),
                &mut Painter::new(&mut screen, &state.palette),
            );
            screen
        };
        let before = draw(&state);
        let message = "NO AUDIO: SOMETHING LONG";
        state.notify(message.to_string());
        let after = draw(&state);
        // black right across, the text in the background's light grey
        let bar_pixels: Vec<[u8; 3]> = (0..10)
            .flat_map(|y| (0..640).map(move |x| (x, y)))
            .map(|(x, y)| after.pixel(x, y).unwrap())
            .collect();
        assert!(
            bar_pixels
                .iter()
                .all(|&pixel| pixel == [0, 0, 0] || pixel == [0xCC; 3])
        );
        assert_eq!(after.pixel(639, 5), Some([0, 0, 0]));
        let text_end = text_width(message);
        let changed =
            (0..10).any(|y| (0..text_end).any(|x| before.pixel(x, y) != after.pixel(x, y)));
        assert!(changed);
        assert_eq!(after.pixel(10, 10), before.pixel(10, 10));
    }
}
