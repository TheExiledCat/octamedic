use ratatui::{
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind},
    layout::Rect,
};
use toml::Value;

use super::{
    App, ConfirmDialog, Edit, HitTarget, InputMode, ListItem, Picker, Question, StatusTone,
    TextEdit, plain_text,
};

impl App {
    pub(crate) fn handle_key(&mut self, key: KeyEvent) {
        self.status = None;
        match self.mode.clone() {
            InputMode::Browse => self.browse_key(key),
            InputMode::Pick(picker) => self.pick_key(key, picker),
            InputMode::Edit(edit) => self.edit_key(key, edit),
            InputMode::Confirm(confirm) => self.confirm_key(key, confirm),
        }
    }

    fn browse_key(&mut self, key: KeyEvent) {
        let count = self.items.len();
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('c') {
                self.request_quit();
            }
            return;
        }
        match key.code {
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => self.selected = (self.selected + 1).min(count - 1),
            KeyCode::Home => self.selected = 0,
            KeyCode::End => self.selected = count - 1,
            KeyCode::Left => self.step(-1),
            KeyCode::Right => self.step(1),
            KeyCode::Enter | KeyCode::Char(' ') => self.activate(),
            KeyCode::Char(c) => match c.to_ascii_lowercase() {
                's' => {
                    self.save();
                }
                'r' => self.request_start(),
                'o' => self.open_folder(),
                'q' => self.request_quit(),
                _ => {}
            },
            KeyCode::Esc => self.request_quit(),
            _ => {}
        }
    }

    pub(crate) fn activate(&mut self) {
        let item = self.selected_item();
        let key = match &item {
            ListItem::Start => return self.request_start(),
            ListItem::OpenFolder => return self.open_folder(),
            ListItem::Filter(_) => return self.toggle(&item),
            ListItem::Setting(key) => key.clone(),
        };
        let edit = self.edit_for(&key);
        match edit {
            Edit::Toggle => self.toggle(&item),
            Edit::Type { number } => {
                let text = plain_text(self.document.get(&key));
                self.mode = InputMode::Edit(TextEdit { key, text, number });
            }
            Edit::Pick => {
                let choices = self.choices(&key);
                let cursor = self.position_of_current(&key, &choices);
                self.mode = InputMode::Pick(Picker {
                    key,
                    choices,
                    cursor,
                });
            }
            Edit::Locked => self.say(
                "This one can only be changed in config.toml.",
                StatusTone::Bad,
            ),
        }
    }

    fn step(&mut self, direction: i32) {
        let item = self.selected_item();
        let ListItem::Setting(key) = &item else {
            return self.toggle(&item);
        };
        match self.edit_for(key) {
            Edit::Toggle => self.toggle(&item),
            Edit::Type { number: true } => {
                self.set_number(key, self.number(key) + direction as f64)
            }
            Edit::Pick => {
                let choices = self.choices(key);
                let at = self.position_of_current(key, &choices);
                let next = (at as i32 + direction).rem_euclid(choices.len() as i32) as usize;
                self.document.set(key, choices[next].value.clone());
            }
            Edit::Type { number: false } | Edit::Locked => {}
        }
    }

    fn pick_key(&mut self, key: KeyEvent, mut picker: Picker) {
        match key.code {
            KeyCode::Up => picker.cursor = picker.cursor.saturating_sub(1),
            KeyCode::Down => picker.cursor = (picker.cursor + 1).min(picker.choices.len() - 1),
            KeyCode::Home => picker.cursor = 0,
            KeyCode::End => picker.cursor = picker.choices.len() - 1,
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.choose(&picker, picker.cursor);
                return;
            }
            KeyCode::Esc | KeyCode::Char('q') => {
                self.mode = InputMode::Browse;
                return;
            }
            _ => {}
        }
        self.mode = InputMode::Pick(picker);
    }

    fn choose(&mut self, picker: &Picker, index: usize) {
        if let Some(choice) = picker.choices.get(index) {
            self.document.set(&picker.key, choice.value.clone());
        }
        self.mode = InputMode::Browse;
    }

    fn edit_key(&mut self, key: KeyEvent, mut edit: TextEdit) {
        let typed = !key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char(c)
                if typed && (!edit.number || c.is_ascii_digit() || "-.".contains(c)) =>
            {
                edit.text.push(c)
            }
            KeyCode::Backspace => {
                edit.text.pop();
            }
            KeyCode::Up | KeyCode::Down if edit.number => {
                let direction = if key.code == KeyCode::Up { 1.0 } else { -1.0 };
                let now = edit.text.parse::<f64>().unwrap_or(self.number(&edit.key));
                self.set_number(&edit.key, now + direction);
                edit.text = plain_text(self.document.get(&edit.key));
            }
            KeyCode::Enter => {
                if self.finish_edit(&edit) {
                    self.mode = InputMode::Browse;
                    return;
                }
            }
            KeyCode::Esc => {
                self.mode = InputMode::Browse;
                return;
            }
            _ => {}
        }
        self.mode = InputMode::Edit(edit);
    }

    fn finish_edit(&mut self, edit: &TextEdit) -> bool {
        if !edit.number {
            self.document
                .set(&edit.key, Some(Value::String(edit.text.clone())));
            return true;
        }
        let whole = matches!(self.document.get(&edit.key), Some(Value::Integer(_)));
        match edit.text.trim().parse::<f64>() {
            Ok(value) if value.is_finite() && !(whole && value.fract() != 0.0) => {
                self.set_number(&edit.key, value);
                return true;
            }
            _ => {
                let message = match whole {
                    true => "Type a whole number, like 0 or -30.",
                    false => "Type a number, like 0 or -6.",
                };
                self.say(message, StatusTone::Bad);
                return false;
            }
        }
    }
    fn confirm_key(&mut self, key: KeyEvent, mut confirm: ConfirmDialog) {
        let count = confirm.ask.buttons().len();
        match key.code {
            KeyCode::Left | KeyCode::Up | KeyCode::BackTab => {
                confirm.selected = (confirm.selected + count - 1) % count;
            }
            KeyCode::Right | KeyCode::Down | KeyCode::Tab => {
                confirm.selected = (confirm.selected + 1) % count;
            }
            KeyCode::Enter => {
                self.answer(confirm.ask, confirm.selected);
                return;
            }
            KeyCode::Esc => {
                self.answer(confirm.ask, count - 1);
                return;
            }
            KeyCode::Char(c) => {
                let c = c.to_ascii_lowercase();
                let hotkeys: &[char] = match confirm.ask {
                    Question::UseDefaults => &['u', 'q'],
                    _ => &['s', 'd', 'c'],
                };
                if let Some(index) = hotkeys.iter().position(|&h| h == c) {
                    self.answer(confirm.ask, index);
                    return;
                }
            }
            _ => {}
        }
        self.mode = InputMode::Confirm(confirm);
    }

    fn answer(&mut self, ask: Question, button: usize) {
        self.mode = InputMode::Browse;
        match (ask, button) {
            (Question::UseDefaults, 0) => {
                self.load_error = None;
                self.say(
                    "Using the defaults. Nothing is written until you save.",
                    StatusTone::Good,
                );
            }
            (Question::UseDefaults, _) => self.quit = true,
            (Question::SaveBeforeQuit, 0) => {
                if self.save() {
                    self.quit = true;
                }
            }
            (Question::SaveBeforeQuit, 1) => self.quit = true,
            (Question::SaveBeforeStart, 0) => {
                if self.save() {
                    self.start();
                }
            }
            (Question::SaveBeforeStart, 1) => self.start(),
            _ => {}
        }
    }

    pub(crate) fn handle_mouse(&mut self, mouse: MouseEvent, hits: &[(Rect, HitTarget)]) {
        let up = mouse.kind == MouseEventKind::ScrollUp;
        if up || mouse.kind == MouseEventKind::ScrollDown {
            let code = if up { KeyCode::Up } else { KeyCode::Down };
            if !matches!(self.mode, InputMode::Confirm(_)) {
                self.handle_key(KeyEvent::from(code));
            }
            return;
        }
        if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
            return;
        }
        self.status = None;
        let target = hits
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains((mouse.column, mouse.row).into()))
            .map(|&(_, target)| target);
        match (self.mode.clone(), target) {
            (InputMode::Browse, Some(HitTarget::Item(index))) => {
                self.selected = index;
                self.activate();
            }
            (InputMode::Pick(picker), Some(HitTarget::Choice(index))) => {
                self.choose(&picker, index)
            }
            (InputMode::Pick(_) | InputMode::Edit(_), _) => self.mode = InputMode::Browse,
            (InputMode::Confirm(confirm), Some(HitTarget::Button(index))) => {
                self.answer(confirm.ask, index)
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, fs, path::PathBuf, rc::Rc};

    use octamedic_config::{Config, FilterConfig, GraphicsBackend, LoadedConfig, SavedMidiPort};
    use ratatui::crossterm::event::{KeyEventKind, KeyEventState};

    use super::*;
    use crate::{
        app::{
            LOCKED_TEXT, on_off,
            tests::{Calls, Fake, app_with, environment, folder, setting, text, value},
        },
        pickers::saved_port,
    };

    /// An app on a config file with this text, loaded the way main does.
    fn app_on_file(name: &str, text: &str) -> (App, PathBuf) {
        let path = folder(name).join("config.toml");
        fs::write(&path, text).unwrap();
        let (config, error) = Config::load_from_path(&path);
        let loaded = LoadedConfig {
            config,
            path: Some(path.clone()),
            error,
        };
        let calls = Rc::new(RefCell::new(Calls::default()));
        return (
            App::new(loaded, environment(), None, Box::new(Fake(calls))),
            path,
        );
    }

    fn press(app: &mut App, code: KeyCode) {
        app.handle_key(KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        });
    }

    fn type_char(app: &mut App, c: char) {
        press(app, KeyCode::Char(c));
    }

    fn select(app: &mut App, key: &str) {
        let item = setting(key);
        app.selected = app.items().iter().position(|i| *i == item).unwrap();
    }

    const FILE_WITH_EXTRAS: &str = "video = \"pal\"\ntheme = \"dark\"\nzoom = 2\nratio = 1.5\nlayers = [1, 2]\n\n[output]\nmono = true\nlatency = 40\n";

    #[test]
    fn arrows_move_and_stop_at_the_ends() {
        let (mut app, _) = app_with(Config::default(), None, true);
        press(&mut app, KeyCode::Home);
        assert_eq!(app.selected_item(), ListItem::Start);
        press(&mut app, KeyCode::Up);
        assert_eq!(app.selected_item(), ListItem::Start);
        press(&mut app, KeyCode::End);
        assert_eq!(app.selected_item(), setting("midi.output"));
        press(&mut app, KeyCode::Down);
        assert_eq!(app.selected_item(), setting("midi.output"));
    }

    #[test]
    fn picking_a_backend_from_the_list() {
        let (mut app, _) = app_with(Config::default(), None, true);
        select(&mut app, "graphics");
        press(&mut app, KeyCode::Enter);
        let InputMode::Pick(picker) = &app.mode else {
            panic!("no list")
        };
        let labels: Vec<_> = picker.choices.iter().map(|c| c.label.clone()).collect();
        let here = GraphicsBackend::for_os(std::env::consts::OS);
        assert_eq!(labels, here.iter().map(|b| b.name()).collect::<Vec<_>>());
        for _ in 1..labels.len() {
            press(&mut app, KeyCode::Down);
        }
        press(&mut app, KeyCode::Enter);
        assert_eq!(value(&app, "graphics"), Some(Value::from("software")));
        assert!(matches!(app.mode, InputMode::Browse));
        assert!(app.dirty());
    }

    #[test]
    fn escape_leaves_a_list_without_changing_anything() {
        let (mut app, _) = app_with(Config::default(), None, true);
        select(&mut app, "graphics");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Esc);
        assert!(matches!(app.mode, InputMode::Browse));
        assert!(!app.dirty());
    }

    #[test]
    fn left_and_right_cycle_a_choice() {
        let (mut app, _) = app_with(Config::default(), None, true);
        select(&mut app, "video");
        press(&mut app, KeyCode::Right);
        assert_eq!(value(&app, "video"), Some(Value::from("ntsc")));
        press(&mut app, KeyCode::Right);
        assert_eq!(value(&app, "video"), Some(Value::from("pal")));
    }

    #[test]
    fn toggles_flip_with_enter_space_and_the_arrows() {
        let (mut app, _) = app_with(Config::default(), None, true);
        assert_eq!(text(&app, "profiler"), on_off(true));
        select(&mut app, "profiler");
        press(&mut app, KeyCode::Enter);
        assert_eq!(value(&app, "profiler"), Some(Value::Boolean(false)));
        assert_eq!(text(&app, "profiler"), on_off(false));
        assert!(app.dirty());
        type_char(&mut app, ' ');
        assert_eq!(value(&app, "profiler"), Some(Value::Boolean(true)));
        assert!(!app.dirty());
        select(&mut app, "fullscreen");
        press(&mut app, KeyCode::Right);
        assert_eq!(text(&app, "fullscreen"), on_off(true));
    }

    #[test]
    fn devices_come_with_a_system_default_first() {
        let (mut app, _) = app_with(Config::default(), None, true);
        select(&mut app, "output.device");
        assert_eq!(text(&app, "output.device"), "System default");
        let labels: Vec<_> = app
            .choices("output.device")
            .into_iter()
            .map(|c| c.label)
            .collect();
        assert_eq!(labels, ["System default", "Speakers", "Headphones"]);
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        assert_eq!(value(&app, "output.device"), Some(Value::from("alsa:a")));
        assert_eq!(text(&app, "output.device"), "Speakers");
        press(&mut app, KeyCode::Left);
        assert_eq!(value(&app, "output.device"), None);
        assert!(!app.dirty());
    }

    #[test]
    fn picking_the_same_midi_port_again_keeps_its_saved_id() {
        let mut config = Config::default();
        config.midi.input = Some(SavedMidiPort {
            id: "old-id".into(),
            name: "Keys".into(),
        });
        let (mut app, _) = app_with(config, None, true);
        assert_eq!(text(&app, "midi.input"), "Keys 20:0");
        select(&mut app, "midi.input");
        press(&mut app, KeyCode::Enter);
        let InputMode::Pick(picker) = &app.mode else {
            panic!()
        };
        assert_eq!(picker.cursor, 1);
        press(&mut app, KeyCode::Enter);
        assert_eq!(
            saved_port(app.document.get("midi.input")).unwrap().id,
            "old-id"
        );
        assert!(!app.dirty());
    }

    #[test]
    fn a_new_midi_port_is_saved_by_id_and_plain_name() {
        let (mut app, _) = app_with(Config::default(), None, true);
        select(&mut app, "midi.output");
        press(&mut app, KeyCode::Right);
        let port = saved_port(app.document.get("midi.output")).unwrap();
        assert_eq!((port.id.as_str(), port.name.as_str()), ("21:0", "Synth"));
        press(&mut app, KeyCode::Right);
        assert_eq!(value(&app, "midi.output"), None);
    }

    #[test]
    fn typing_a_number() {
        let (mut app, _) = app_with(Config::default(), None, true);
        select(&mut app, "output.preview_gain");
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.mode, InputMode::Edit(_)));
        for _ in 0..3 {
            press(&mut app, KeyCode::Backspace);
        }
        for c in "-12".chars() {
            type_char(&mut app, c);
        }
        press(&mut app, KeyCode::Enter);
        assert_eq!(
            value(&app, "output.preview_gain"),
            Some(Value::Float(-12.0))
        );
        assert!(matches!(app.mode, InputMode::Browse));
    }

    #[test]
    fn something_that_isnt_a_number_is_refused_and_the_box_stays() {
        let (mut app, _) = app_with(Config::default(), None, true);
        select(&mut app, "midi.offset_ms");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Backspace);
        type_char(&mut app, '-');
        type_char(&mut app, '-');
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.mode, InputMode::Edit(_)));
        assert_eq!(app.status.as_ref().unwrap().tone, StatusTone::Bad);
        press(&mut app, KeyCode::Esc);
        assert!(matches!(app.mode, InputMode::Browse));
        assert_eq!(value(&app, "midi.offset_ms"), Some(Value::Integer(0)));
    }

    #[test]
    fn a_decimal_in_a_whole_number_row_is_refused_not_rounded() {
        let (mut app, _) = app_with(Config::default(), None, true);
        select(&mut app, "midi.offset_ms");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Backspace);
        for c in "2.5".chars() {
            type_char(&mut app, c);
        }
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.mode, InputMode::Edit(_)));
        assert!(app.status.as_ref().unwrap().text.contains("whole number"));
        assert_eq!(value(&app, "midi.offset_ms"), Some(Value::Integer(0)));
        press(&mut app, KeyCode::Backspace);
        press(&mut app, KeyCode::Backspace);
        type_char(&mut app, '.');
        type_char(&mut app, '0');
        press(&mut app, KeyCode::Enter);
        assert_eq!(value(&app, "midi.offset_ms"), Some(Value::Integer(2)));
    }

    #[test]
    fn filters_are_listed_and_toggled() {
        let mut config = Config::default();
        config.filters.push(FilterConfig {
            kind: "scanlines".into(),
            enabled: true,
            settings: Default::default(),
        });
        let (mut app, _) = app_with(config, None, true);
        assert_eq!(app.items().len(), 2 + 15 + 1);
        app.selected = app.items().len() - 1;
        let item = app.selected_item();
        assert_eq!(app.label_text(&item), "scanlines");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.document.filter(0), Some(("scanlines", false)));
        assert_eq!(app.value_text(&item), "[ ] off");
        assert!(app.help().contains("screen filter"));
    }

    #[test]
    fn a_key_only_the_file_has_is_a_row_with_a_raw_editor_and_survives_saving() {
        let (mut app, path) = app_on_file("unknown", FILE_WITH_EXTRAS);
        assert_eq!(text(&app, "theme"), "dark");
        assert_eq!(text(&app, "zoom"), "2");
        assert_eq!(text(&app, "ratio"), "1.5");
        assert_eq!(text(&app, "output.latency"), "40");
        select(&mut app, "theme");
        assert_eq!(app.help(), "No description yet.");
        press(&mut app, KeyCode::Enter);
        for _ in 0..4 {
            press(&mut app, KeyCode::Backspace);
        }
        for c in "light".chars() {
            type_char(&mut app, c);
        }
        press(&mut app, KeyCode::Enter);
        select(&mut app, "zoom");
        press(&mut app, KeyCode::Right);
        select(&mut app, "output.mono");
        press(&mut app, KeyCode::Enter);
        assert!(app.dirty());
        assert!(app.save());

        let written = fs::read_to_string(&path).unwrap();
        for wanted in [
            "theme = 'light'",
            "zoom = 3",
            "ratio = 1.5",
            "latency = 40",
            "mono = false",
            "layers = [",
        ] {
            assert!(written.contains(wanted), "{wanted} in\n{written}");
        }
        assert_eq!(Config::load_from_path(&path).1, None);
    }

    #[test]
    fn a_list_or_table_in_the_file_is_shown_and_left_alone() {
        let (mut app, _) = app_on_file("locked", FILE_WITH_EXTRAS);
        assert_eq!(text(&app, "layers"), LOCKED_TEXT);
        select(&mut app, "layers");
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.mode, InputMode::Browse));
        assert_eq!(app.status.as_ref().unwrap().tone, StatusTone::Bad);
        assert!(!app.dirty());
    }

    #[test]
    fn saving_says_where_and_clears_the_unsaved_mark() {
        let dir = folder("save");
        let path = dir.join("config.toml");
        let (mut app, _) = app_with(Config::default(), Some(path.clone()), true);
        select(&mut app, "output.mono");
        press(&mut app, KeyCode::Enter);
        assert!(app.dirty());
        type_char(&mut app, 's');
        assert!(!app.dirty());
        let status = app.status.clone().unwrap();
        assert_eq!(status.tone, StatusTone::Good);
        assert!(status.text.contains(&path.display().to_string()));
        assert!(status.text.contains("next time OctaMEDIC starts"));
        assert!(Config::load_from_path(&path).0.output.mono);
    }

    #[test]
    fn quitting_with_nothing_changed_just_quits() {
        let (mut app, _) = app_with(Config::default(), None, true);
        type_char(&mut app, 'q');
        assert!(app.should_quit());
    }

    #[test]
    fn quitting_with_changes_asks_first() {
        let dir = folder("quit");
        let path = dir.join("config.toml");
        let (mut app, _) = app_with(Config::default(), Some(path.clone()), true);
        select(&mut app, "output.mono");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Esc);
        assert!(!app.should_quit());
        let InputMode::Confirm(confirm) = &app.mode else {
            panic!("no question")
        };
        assert_eq!(confirm.ask, Question::SaveBeforeQuit);
        press(&mut app, KeyCode::Esc);
        assert!(!app.should_quit());
        assert!(matches!(app.mode, InputMode::Browse));

        press(&mut app, KeyCode::Char('q'));
        type_char(&mut app, 'd');
        assert!(app.should_quit());
        assert!(!path.exists());
    }

    #[test]
    fn save_and_quit_writes_the_file() {
        let dir = folder("save-quit");
        let path = dir.join("config.toml");
        let (mut app, _) = app_with(Config::default(), Some(path.clone()), true);
        select(&mut app, "input.hear");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char('q'));
        press(&mut app, KeyCode::Enter);
        assert!(app.should_quit());
        assert!(!Config::load_from_path(&path).0.input.hear);
    }

    #[test]
    fn starting_runs_the_app_and_quits() {
        let (mut app, calls) = app_with(Config::default(), None, true);
        type_char(&mut app, 'r');
        assert_eq!(calls.borrow().started.len(), 1);
        assert!(app.should_quit());
    }

    #[test]
    fn starting_with_changes_asks_to_save_first() {
        let dir = folder("start");
        let path = dir.join("config.toml");
        let (mut app, calls) = app_with(Config::default(), Some(path.clone()), true);
        select(&mut app, "output.mono");
        press(&mut app, KeyCode::Enter);
        type_char(&mut app, 'r');
        assert!(calls.borrow().started.is_empty());
        let InputMode::Confirm(confirm) = &app.mode else {
            panic!("no question")
        };
        assert_eq!(confirm.ask.message(), "Save before starting?");
        press(&mut app, KeyCode::Esc);
        assert!(calls.borrow().started.is_empty() && !app.should_quit());
        type_char(&mut app, 'r');
        type_char(&mut app, 's');
        assert_eq!(calls.borrow().started.len(), 1);
        assert!(app.should_quit());
        assert!(Config::load_from_path(&path).0.output.mono);
    }

    #[test]
    fn starting_without_saving_leaves_the_file_alone() {
        let dir = folder("start-nosave");
        let path = dir.join("config.toml");
        let (mut app, calls) = app_with(Config::default(), Some(path.clone()), true);
        select(&mut app, "output.mono");
        press(&mut app, KeyCode::Enter);
        type_char(&mut app, 'r');
        type_char(&mut app, 'd');
        assert_eq!(calls.borrow().started.len(), 1);
        assert!(!path.exists());
    }

    #[test]
    fn a_missing_app_cant_be_started() {
        let (mut app, calls) = app_with(Config::default(), None, false);
        assert!(!app.can_start());
        app.selected = 0;
        assert!(app.help().contains("wasn't found"));
        type_char(&mut app, 'r');
        assert!(calls.borrow().started.is_empty());
        assert!(!app.should_quit());
        assert_eq!(app.status.as_ref().unwrap().tone, StatusTone::Bad);
    }

    #[test]
    fn a_failed_start_shows_the_error_and_stays_open() {
        let (mut app, calls) = app_with(Config::default(), None, true);
        calls.borrow_mut().fail = true;
        type_char(&mut app, 'r');
        assert!(!app.should_quit());
        assert!(app.status.as_ref().unwrap().text.contains("no way"));
    }

    #[test]
    fn opening_the_folder_makes_it_first() {
        let dir = folder("open").join("not-yet");
        let (mut app, calls) = app_with(Config::default(), Some(dir.join("config.toml")), true);
        type_char(&mut app, 'o');
        assert!(dir.is_dir());
        assert_eq!(calls.borrow().opened, [dir]);
    }

    #[test]
    fn a_broken_file_asks_before_using_defaults() {
        let dir = folder("broken");
        let path = dir.join("config.toml");
        fs::write(&path, "video = [").unwrap();
        let loaded = {
            let (config, error) = Config::load_from_path(&path);
            LoadedConfig {
                config,
                path: Some(path.clone()),
                error,
            }
        };
        let calls = Rc::new(RefCell::new(Calls::default()));
        let mut app = App::new(loaded, environment(), None, Box::new(Fake(calls)));
        let InputMode::Confirm(confirm) = &app.mode else {
            panic!("no question")
        };
        assert_eq!(confirm.ask, Question::UseDefaults);
        let text = app.load_error_text().unwrap();
        assert!(text.contains("Couldn't parse") && text.contains("config.toml.bak"));
        assert!(!path.exists());
        type_char(&mut app, 'u');
        assert!(matches!(app.mode, InputMode::Browse));
        assert!(!path.exists());
        type_char(&mut app, 's');
        assert!(path.exists());
        assert_eq!(Config::load_from_path(&path), (Config::default(), None));
        assert!(path.with_extension("toml.bak").exists());
    }

    #[test]
    fn a_broken_file_can_be_walked_away_from() {
        let loaded = LoadedConfig {
            config: Config::default(),
            path: None,
            error: Some("Couldn't read it".into()),
        };
        let calls = Rc::new(RefCell::new(Calls::default()));
        let mut app = App::new(loaded, environment(), None, Box::new(Fake(calls)));
        press(&mut app, KeyCode::Esc);
        assert!(app.should_quit());
    }

    #[test]
    fn clicks_pick_and_press() {
        use ratatui::crossterm::event::MouseEvent;
        let (mut app, _) = app_with(Config::default(), None, true);
        let click = |column, row| MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row,
            modifiers: KeyModifiers::NONE,
        };
        let mono = app
            .items()
            .iter()
            .position(|i| *i == setting("output.mono"))
            .unwrap();
        let hits = vec![(Rect::new(0, 5, 20, 1), HitTarget::Item(mono))];
        app.handle_mouse(click(3, 5), &hits);
        assert_eq!(value(&app, "output.mono"), Some(Value::Boolean(true)));
        app.handle_mouse(click(50, 9), &hits);
        assert_eq!(value(&app, "output.mono"), Some(Value::Boolean(true)));
    }
}
