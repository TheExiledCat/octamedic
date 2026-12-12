use std::{
    io,
    path::{Path, PathBuf},
};

use octamedic_config::{LoadedConfig, SettingEditor, describe_setting};
use ratatui::{
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind},
    layout::Rect,
};
use toml::Value;

use crate::{
    document::Document,
    environment::Environment,
    launch::AppLocation,
    pickers::{
        SettingChoice, audio_label, choice, device_choices, port_choices, port_label, saved_port,
    },
    store,
};

const GENERAL_HEADING: &str = "General";
const FILTERS_HEADING: &str = "[[filters]]";
const FILTER_HELP: &str =
    "Space or Enter turns this screen filter on or off. Filters run in the order shown.";
const LOCKED_TEXT: &str = "(edit the file)";

/// Things done outside the program, so tests can fake them.
pub trait Launcher {
    fn start(&mut self, app: &AppLocation) -> io::Result<()>;
    fn open_folder(&mut self, folder: &Path) -> io::Result<()>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListItem {
    Start,
    OpenFolder,
    /// A setting by its key, like `output.mono`.
    Setting(String),
    /// A screen filter by its place in the list.
    Filter(usize),
}

/// How a setting is changed, from its kind in `octamedic_config` or else from its value.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Edit {
    Toggle,
    Number,
    Text,
    Pick,
    Locked,
}

#[derive(Clone, Debug)]
pub struct Picker {
    pub key: String,
    pub choices: Vec<SettingChoice>,
    pub cursor: usize,
}

#[derive(Clone, Debug)]
pub struct TextEdit {
    pub key: String,
    pub text: String,
    pub number: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    SaveBeforeQuit,
    SaveBeforeStart,
    UseDefaults,
}

impl Question {
    pub fn message(self) -> &'static str {
        return match self {
            Self::SaveBeforeQuit => "Save your changes before closing?",
            Self::SaveBeforeStart => "Save before starting?",
            Self::UseDefaults => "The settings file couldn't be read. Start from the defaults?",
        };
    }

    pub fn buttons(self) -> &'static [&'static str] {
        return match self {
            Self::SaveBeforeQuit | Self::SaveBeforeStart => &["Save", "Don't save", "Cancel"],
            Self::UseDefaults => &["Use defaults", "Quit"],
        };
    }
}

#[derive(Clone, Debug)]
pub struct ConfirmDialog {
    pub ask: Question,
    pub selected: usize,
}

#[derive(Clone, Debug)]
pub enum InputMode {
    Browse,
    Pick(Picker),
    Edit(TextEdit),
    Confirm(ConfirmDialog),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusTone {
    Good,
    Bad,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusMessage {
    pub text: String,
    pub tone: StatusTone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitTarget {
    Item(usize),
    Choice(usize),
    Button(usize),
}

pub type HitAreas = Vec<(Rect, HitTarget)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListLine {
    Heading(String),
    Row(usize),
    NoFilters,
}

pub struct App {
    pub document: Document,
    saved: Document,
    path: Option<PathBuf>,
    pub load_error: Option<String>,
    pub environment: Environment,
    pub app: Option<AppLocation>,
    launcher: Box<dyn Launcher>,
    items: Vec<ListItem>,
    lines: Vec<ListLine>,
    pub selected: usize,
    pub scroll: usize,
    pub mode: InputMode,
    pub status: Option<StatusMessage>,
    quit: bool,
}

pub fn keep_visible(scroll: usize, selected: usize, height: usize) -> usize {
    if selected < scroll {
        return selected;
    }
    if height > 0 && selected >= scroll + height {
        return selected + 1 - height;
    }
    return scroll;
}

impl App {
    pub fn new(
        loaded: LoadedConfig,
        environment: Environment,
        app: Option<AppLocation>,
        launcher: Box<dyn Launcher>,
    ) -> Self {
        let mode = match loaded.error {
            Some(_) => InputMode::Confirm(ConfirmDialog {
                ask: Question::UseDefaults,
                selected: 0,
            }),
            None => InputMode::Browse,
        };
        let file = loaded.path.as_deref().and_then(store::read_table);
        let document = Document::new(&loaded.config, file.as_ref());
        let mut items = vec![ListItem::Start, ListItem::OpenFolder];
        items.extend(document.keys().into_iter().map(ListItem::Setting));
        items.extend((0..document.filter_count()).map(ListItem::Filter));
        return Self {
            lines: list_lines(&items),
            items,
            saved: document.clone(),
            document,
            path: loaded.path,
            load_error: loaded.error,
            environment,
            app,
            launcher,
            // the first setting, since the buttons are reached with their keys or a click
            selected: 2,
            scroll: 0,
            mode,
            status: None,
            quit: false,
        };
    }

    pub fn should_quit(&self) -> bool {
        return self.quit;
    }

    pub fn dirty(&self) -> bool {
        return self.document != self.saved;
    }

    pub fn folder(&self) -> Option<PathBuf> {
        return match &self.path {
            Some(path) => path.parent().map(Path::to_path_buf),
            None => octamedic_config::get_config_directory_root(),
        };
    }

    pub fn can_start(&self) -> bool {
        return self.app.is_some();
    }

    pub fn items(&self) -> &[ListItem] {
        return &self.items;
    }

    pub fn selected_item(&self) -> ListItem {
        return self.items[self.selected.min(self.items.len() - 1)].clone();
    }

    pub fn lines(&self) -> &[ListLine] {
        return &self.lines;
    }

    pub fn help(&self) -> String {
        return match self.selected_item() {
            ListItem::Start if self.app.is_none() => {
                "OctaMEDIC wasn't found in this folder. Keep this program next to it.".to_owned()
            }
            ListItem::Start => "Starts OctaMEDIC and closes this program.".to_owned(),
            ListItem::OpenFolder => {
                "Shows the folder with config.toml and your other OctaMEDIC settings.".to_owned()
            }
            ListItem::Filter(_) => FILTER_HELP.to_owned(),
            ListItem::Setting(key) => describe_setting(&key).text.to_owned(),
        };
    }

    pub fn label_text(&self, item: &ListItem) -> String {
        return match item {
            ListItem::Setting(key) => key.clone(),
            ListItem::Filter(index) => match self.document.filter(*index) {
                Some((kind, _)) => kind.to_owned(),
                None => String::new(),
            },
            _ => String::new(),
        };
    }

    pub fn value_text(&self, item: &ListItem) -> String {
        return match item {
            ListItem::Setting(key) => self.setting_text(key),
            ListItem::Filter(index) => match self.document.filter(*index) {
                Some((_, enabled)) => on_off(enabled),
                None => String::new(),
            },
            _ => String::new(),
        };
    }

    fn setting_text(&self, key: &str) -> String {
        let value = self.document.get(key);
        let env = &self.environment;
        return match describe_setting(key).editor {
            Some(SettingEditor::AudioOutput) => {
                audio_label(&env.outputs, value.and_then(Value::as_str))
            }
            Some(SettingEditor::AudioInput) => {
                audio_label(&env.inputs, value.and_then(Value::as_str))
            }
            Some(SettingEditor::MidiOutput) => {
                port_label(&env.midi_outputs, saved_port(value).as_ref())
            }
            Some(SettingEditor::MidiInput) => {
                port_label(&env.midi_inputs, saved_port(value).as_ref())
            }
            _ => plain_text(value),
        };
    }

    pub fn load_error_text(&self) -> Option<String> {
        let error = self.load_error.as_ref()?;
        let kept = self
            .path
            .as_ref()
            .map(|path| path.with_extension("toml.bak"))
            .filter(|backup| backup.exists());
        return Some(match kept {
            Some(backup) => format!("{error} The old file was kept as {}.", backup.display()),
            None => error.clone(),
        });
    }

    pub fn number_range(&self, key: &str) -> Option<(f64, f64)> {
        return match describe_setting(key).editor {
            Some(SettingEditor::Range { low, high }) => Some((low.into(), high.into())),
            _ => None,
        };
    }

    fn edit_for(&self, key: &str) -> Edit {
        return match (describe_setting(key).editor, self.document.get(key)) {
            (Some(SettingEditor::Range { .. }), _) => Edit::Number,
            (Some(_), _) => Edit::Pick,
            (None, Some(Value::Boolean(_))) => Edit::Toggle,
            (None, Some(Value::Integer(_) | Value::Float(_))) => Edit::Number,
            (None, Some(Value::String(_))) => Edit::Text,
            (None, _) => Edit::Locked,
        };
    }

    pub fn choices(&self, key: &str) -> Vec<SettingChoice> {
        let env = &self.environment;
        let current = self.document.get(key).cloned();
        let name = current.as_ref().and_then(Value::as_str);
        let mut choices = match describe_setting(key).editor {
            Some(SettingEditor::Choices(names)) => names
                .into_iter()
                .map(|name| choice(&name, Some(Value::String(name.clone()))))
                .collect(),
            Some(SettingEditor::AudioOutput) => device_choices(&env.outputs, name),
            Some(SettingEditor::AudioInput) => device_choices(&env.inputs, name),
            Some(SettingEditor::MidiOutput) => {
                port_choices(&env.midi_outputs, saved_port(current.as_ref()).as_ref())
            }
            Some(SettingEditor::MidiInput) => {
                port_choices(&env.midi_inputs, saved_port(current.as_ref()).as_ref())
            }
            _ => Vec::new(),
        };
        // a value from another computer's file stays listed, so it isn't lost by looking
        if current.is_some() && !choices.iter().any(|c| c.value == current) {
            choices.push(choice("(current setting)", current));
        }
        return choices;
    }

    fn position_of_current(&self, key: &str, choices: &[SettingChoice]) -> usize {
        let current = self.document.get(key);
        return choices
            .iter()
            .position(|c| c.value.as_ref() == current)
            .unwrap_or(0);
    }

    fn number(&self, key: &str) -> f64 {
        return match self.document.get(key) {
            Some(Value::Integer(number)) => *number as f64,
            Some(Value::Float(number)) => *number,
            _ => 0.0,
        };
    }

    pub fn set_number(&mut self, key: &str, value: f64) {
        let value = match self.number_range(key) {
            Some((_, high)) if value.is_nan() => high,
            Some((low, high)) => value.clamp(low, high),
            None => value,
        };
        let new = match self.document.get(key) {
            Some(Value::Integer(_)) => Value::Integer(value.round() as i64),
            // an f32 setting is written as the f64 of it, so the same number isn't a change
            Some(Value::Float(old)) if *old as f32 == value as f32 => return,
            Some(Value::Float(_)) => Value::Float(value),
            _ => return,
        };
        self.document.set(key, Some(new));
    }

    fn toggle(&mut self, item: &ListItem) {
        match item {
            ListItem::Setting(key) => {
                if let Some(Value::Boolean(on)) = self.document.get(key) {
                    let flipped = Value::Boolean(!on);
                    self.document.set(key, Some(flipped));
                }
            }
            ListItem::Filter(index) => self.document.toggle_filter(*index),
            _ => {}
        }
    }

    pub fn save(&mut self) -> bool {
        let Some(path) = self.path.clone() else {
            self.say("There's no settings folder to save to.", StatusTone::Bad);
            return false;
        };
        match store::save_changes(&path, &self.saved, &self.document) {
            Ok(()) => {
                self.saved = self.document.clone();
                self.say(
                    format!(
                        "Saved to {}. The changes apply the next time OctaMEDIC starts.",
                        path.display()
                    ),
                    StatusTone::Good,
                );
                return true;
            }
            Err(error) => {
                self.say(
                    format!("Couldn't save {}: {error}", path.display()),
                    StatusTone::Bad,
                );
                return false;
            }
        }
    }

    fn say(&mut self, text: impl Into<String>, tone: StatusTone) {
        self.status = Some(StatusMessage {
            text: text.into(),
            tone,
        });
    }

    pub fn request_quit(&mut self) {
        if self.dirty() {
            self.mode = InputMode::Confirm(ConfirmDialog {
                ask: Question::SaveBeforeQuit,
                selected: 0,
            });
        } else {
            self.quit = true;
        }
    }

    pub fn request_start(&mut self) {
        if self.app.is_none() {
            self.say("OctaMEDIC wasn't found in this folder.", StatusTone::Bad);
        } else if self.dirty() {
            self.mode = InputMode::Confirm(ConfirmDialog {
                ask: Question::SaveBeforeStart,
                selected: 0,
            });
        } else {
            self.start();
        }
    }

    fn start(&mut self) {
        let Some(app) = self.app.clone() else {
            return;
        };
        match self.launcher.start(&app) {
            // the app writes config.toml when it closes, so this program goes away with it started
            Ok(()) => self.quit = true,
            Err(error) => self.say(
                format!("Couldn't start OctaMEDIC: {error}"),
                StatusTone::Bad,
            ),
        }
    }

    pub fn open_folder(&mut self) {
        let Some(folder) = self.folder() else {
            self.say("Couldn't find the settings folder.", StatusTone::Bad);
            return;
        };
        let opened =
            std::fs::create_dir_all(&folder).and_then(|()| self.launcher.open_folder(&folder));
        match opened {
            Ok(()) => self.say(format!("Opened {}", folder.display()), StatusTone::Good),
            Err(error) => self.say(
                format!("Couldn't open {}: {error}", folder.display()),
                StatusTone::Bad,
            ),
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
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

    pub fn activate(&mut self) {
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
            Edit::Number | Edit::Text => {
                let number = edit == Edit::Number;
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
            Edit::Number => self.set_number(key, self.number(key) + direction as f64),
            Edit::Pick => {
                let choices = self.choices(key);
                let at = self.position_of_current(key, &choices);
                let next = (at as i32 + direction).rem_euclid(choices.len() as i32) as usize;
                self.document.set(key, choices[next].value.clone());
            }
            Edit::Text | Edit::Locked => {}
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
        match edit.text.trim().parse::<f64>() {
            Ok(value) if value.is_finite() => {
                self.set_number(&edit.key, value);
                return true;
            }
            _ => {
                self.say("Type a number, like 0 or -6.", StatusTone::Bad);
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

    pub fn handle_mouse(&mut self, mouse: MouseEvent, hits: &[(Rect, HitTarget)]) {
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

fn list_lines(items: &[ListItem]) -> Vec<ListLine> {
    let mut lines = Vec::new();
    let mut heading = String::new();
    let mut filters = false;
    for (index, item) in items.iter().enumerate() {
        let wanted = match item {
            ListItem::Setting(key) => match key.split_once('.') {
                Some((section, _)) => format!("[{section}]"),
                None => GENERAL_HEADING.to_owned(),
            },
            ListItem::Filter(_) => {
                filters = true;
                FILTERS_HEADING.to_owned()
            }
            _ => continue,
        };
        if wanted != heading {
            lines.push(ListLine::Heading(wanted.clone()));
            heading = wanted;
        }
        lines.push(ListLine::Row(index));
    }
    if !filters {
        lines.push(ListLine::Heading(FILTERS_HEADING.to_owned()));
        lines.push(ListLine::NoFilters);
    }
    return lines;
}

fn on_off(on: bool) -> String {
    return if on { "[x] on" } else { "[ ] off" }.to_owned();
}

fn plain_text(value: Option<&Value>) -> String {
    return match value {
        None => String::new(),
        Some(Value::Boolean(on)) => on_off(*on),
        Some(Value::Integer(number)) => number.to_string(),
        // most floats are f32 settings that were widened, which shows as a long tail
        Some(Value::Float(number)) => (*number as f32).to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(_) => LOCKED_TEXT.to_owned(),
    };
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{cell::RefCell, fs, rc::Rc};

    use octamedic_config::{Config, FilterConfig, GraphicsBackend, SavedMidiPort};
    use octamedic_core::{devices::AudioDevice, midi::MidiDevice};
    use ratatui::crossterm::event::{KeyEventKind, KeyEventState};

    use super::*;

    #[derive(Default)]
    pub(crate) struct Calls {
        pub started: Vec<AppLocation>,
        pub opened: Vec<PathBuf>,
        pub fail: bool,
    }

    struct Fake(Rc<RefCell<Calls>>);

    impl Launcher for Fake {
        fn start(&mut self, app: &AppLocation) -> io::Result<()> {
            if self.0.borrow().fail {
                return Err(io::Error::other("no way"));
            }
            self.0.borrow_mut().started.push(app.clone());
            return Ok(());
        }

        fn open_folder(&mut self, folder: &Path) -> io::Result<()> {
            self.0.borrow_mut().opened.push(folder.to_path_buf());
            return Ok(());
        }
    }

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("octamedic-app-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        return folder;
    }

    pub fn environment() -> Environment {
        return Environment {
            outputs: vec![
                AudioDevice {
                    id: "alsa:a".into(),
                    name: "Speakers".into(),
                },
                AudioDevice {
                    id: "alsa:b".into(),
                    name: "Headphones".into(),
                },
            ],
            inputs: vec![AudioDevice {
                id: "alsa:mic".into(),
                name: "Mic".into(),
            }],
            midi_inputs: vec![MidiDevice {
                id: "20:0".into(),
                name: "Keys 20:0".into(),
            }],
            midi_outputs: vec![MidiDevice {
                id: "21:0".into(),
                name: "Synth 21:0".into(),
            }],
        };
    }

    pub fn app_with(
        config: Config,
        path: Option<PathBuf>,
        found: bool,
    ) -> (App, Rc<RefCell<Calls>>) {
        let calls = Rc::new(RefCell::new(Calls::default()));
        let loaded = LoadedConfig {
            config,
            path,
            error: None,
        };
        let location = found.then(|| AppLocation::Program(PathBuf::from("/x/octamedic_gui")));
        let app = App::new(
            loaded,
            environment(),
            location,
            Box::new(Fake(calls.clone())),
        );
        return (app, calls);
    }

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

    pub fn setting(key: &str) -> ListItem {
        return ListItem::Setting(key.to_owned());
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

    fn value(app: &App, key: &str) -> Option<Value> {
        return app.document.get(key).cloned();
    }

    fn text(app: &App, key: &str) -> String {
        return app.value_text(&setting(key));
    }

    #[test]
    fn starts_on_the_first_setting() {
        let (app, _) = app_with(Config::default(), None, true);
        assert_eq!(app.selected_item(), setting("video"));
        assert!(!app.dirty());
    }

    #[test]
    fn every_setting_is_a_row_labelled_with_its_key() {
        let (app, _) = app_with(Config::default(), None, true);
        let labels: Vec<_> = app
            .items()
            .iter()
            .skip(2)
            .map(|item| app.label_text(item))
            .collect();
        for key in [
            "graphics",
            "output.preview_gain",
            "midi.offset_ms",
            "profiler",
            "fullscreen",
        ] {
            assert!(labels.contains(&key.to_owned()), "{key} in {labels:?}");
        }
        let headings: Vec<_> = app
            .lines()
            .iter()
            .filter_map(|line| match line {
                ListLine::Heading(name) => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            headings,
            ["General", "[input]", "[output]", "[midi]", "[[filters]]"]
        );
    }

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
    fn a_backend_from_another_computers_file_stays_listed() {
        let mut config = Config::default();
        config.graphics = GraphicsBackend::Dx12;
        let (app, _) = app_with(config, None, true);
        let choices = app.choices("graphics");
        let here = GraphicsBackend::for_os(std::env::consts::OS);
        if !here.contains(&GraphicsBackend::Dx12) {
            assert_eq!(choices.last().unwrap().value, Some(Value::from("dx12")));
        }
        assert_eq!(text(&app, "graphics"), "dx12");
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
    fn the_input_channel_offers_its_three_values() {
        let (app, _) = app_with(Config::default(), None, true);
        let labels: Vec<_> = app
            .choices("input.channel")
            .into_iter()
            .map(|c| c.label)
            .collect();
        assert_eq!(labels, ["mixed", "left", "right"]);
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
    fn a_saved_device_that_is_gone_stays_listed() {
        let mut config = Config::default();
        config.input.device = Some("usb:gone".into());
        let (app, _) = app_with(config, None, true);
        let choices = app.choices("input.device");
        assert_eq!(choices.last().unwrap().value, Some(Value::from("usb:gone")));
        assert_eq!(text(&app, "input.device"), "usb:gone (not found)");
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
    fn numbers_stay_within_the_apps_limits() {
        let (mut app, _) = app_with(Config::default(), None, true);
        let float = |app: &App, key| match app.document.get(key) {
            Some(Value::Float(number)) => *number,
            other => panic!("{other:?}"),
        };
        app.set_number("output.preview_gain", 10.0);
        assert_eq!(float(&app, "output.preview_gain"), 0.0);
        app.set_number("output.preview_gain", -100.0);
        assert_eq!(float(&app, "output.preview_gain"), -40.0);
        app.set_number("input.gain", 99.0);
        assert_eq!(float(&app, "input.gain"), 30.0);
        app.set_number("input.gain", -99.0);
        assert_eq!(float(&app, "input.gain"), -20.0);
        app.set_number("midi.offset_ms", 5000.0);
        assert_eq!(value(&app, "midi.offset_ms"), Some(Value::Integer(200)));
        app.set_number("midi.offset_ms", -5000.0);
        assert_eq!(value(&app, "midi.offset_ms"), Some(Value::Integer(-200)));
        app.set_number("midi.offset_ms", f64::NAN);
        assert_eq!(value(&app, "midi.offset_ms"), Some(Value::Integer(200)));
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
    fn filters_are_listed_and_toggled() {
        let mut config = Config::default();
        config.filters.push(FilterConfig {
            kind: "scanlines".into(),
            enabled: true,
            settings: Default::default(),
        });
        let (mut app, _) = app_with(config, None, true);
        assert_eq!(app.items().len(), 2 + 14 + 1);
        app.selected = app.items().len() - 1;
        let item = app.selected_item();
        assert_eq!(app.label_text(&item), "scanlines");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.document.filter(0), Some(("scanlines", false)));
        assert_eq!(app.value_text(&item), "[ ] off");
        assert!(app.help().contains("screen filter"));
    }

    const FILE_WITH_EXTRAS: &str = "video = \"pal\"\ntheme = \"dark\"\nzoom = 2\nratio = 1.5\nlayers = [1, 2]\n\n[output]\nmono = true\nlatency = 40\n";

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
    fn saving_with_nowhere_to_save_says_so() {
        let (mut app, _) = app_with(Config::default(), None, true);
        assert!(!app.save());
        assert_eq!(app.status.as_ref().unwrap().tone, StatusTone::Bad);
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

    #[test]
    fn scrolling_keeps_the_selection_in_view() {
        assert_eq!(keep_visible(0, 3, 5), 0);
        assert_eq!(keep_visible(0, 7, 5), 3);
        assert_eq!(keep_visible(4, 2, 5), 2);
    }
}
