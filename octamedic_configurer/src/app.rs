use std::{
    io,
    path::{Path, PathBuf},
};

use octamedic_config::{LoadedConfig, SettingEditor, describe_setting};
use octamedic_core::{
    devices::{self, AudioDevice},
    midi::{self, MidiDevice},
};
use toml::Value;

use crate::{
    document::Document,
    launch::AppLocation,
    pickers::{SettingChoice, audio_label, device_choices, port_choices, port_label, saved_port},
    store,
};

mod input;
mod modes;

pub use modes::{ConfirmDialog, HitAreas, HitTarget, InputMode, Picker, Question, TextEdit};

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
    /// Typed in a box, which only takes digits when it's a number.
    Type {
        number: bool,
    },
    Pick,
    Locked,
}

/// What this computer has to pick from.
#[derive(Clone, Debug, Default)]
pub struct Environment {
    pub outputs: Vec<AudioDevice>,
    pub inputs: Vec<AudioDevice>,
    pub midi_inputs: Vec<MidiDevice>,
    pub midi_outputs: Vec<MidiDevice>,
}

impl Environment {
    // listing devices can print to the terminal, so this is done before the screen is taken over
    pub fn detect() -> Self {
        return Self {
            outputs: devices::output_devices(),
            inputs: devices::input_devices(),
            midi_inputs: midi::input_devices(),
            midi_outputs: midi::output_devices(),
        };
    }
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
            (Some(SettingEditor::Range { .. }), _) => Edit::Type { number: true },
            (Some(_), _) => Edit::Pick,
            (None, Some(Value::Boolean(_))) => Edit::Toggle,
            (None, Some(Value::Integer(_) | Value::Float(_))) => Edit::Type { number: true },
            (None, Some(Value::String(_))) => Edit::Type { number: false },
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
                .map(|name| SettingChoice::new(&name, Some(Value::String(name.clone()))))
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
            choices.push(SettingChoice::new("(current setting)", current));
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

    use octamedic_config::{Config, GraphicsBackend};
    use octamedic_core::{devices::AudioDevice, midi::MidiDevice};

    use super::*;

    #[derive(Default)]
    pub(crate) struct Calls {
        pub started: Vec<AppLocation>,
        pub opened: Vec<PathBuf>,
        pub fail: bool,
    }

    pub(super) struct Fake(pub(super) Rc<RefCell<Calls>>);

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

    pub(super) fn folder(name: &str) -> PathBuf {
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

    pub fn setting(key: &str) -> ListItem {
        return ListItem::Setting(key.to_owned());
    }

    pub(super) fn value(app: &App, key: &str) -> Option<Value> {
        return app.document.get(key).cloned();
    }

    pub(super) fn text(app: &App, key: &str) -> String {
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
    fn a_saved_device_that_is_gone_stays_listed() {
        let mut config = Config::default();
        config.input.device = Some("usb:gone".into());
        let (app, _) = app_with(config, None, true);
        let choices = app.choices("input.device");
        assert_eq!(choices.last().unwrap().value, Some(Value::from("usb:gone")));
        assert_eq!(text(&app, "input.device"), "usb:gone (not found)");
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
    fn saving_with_nowhere_to_save_says_so() {
        let (mut app, _) = app_with(Config::default(), None, true);
        assert!(!app.save());
        assert_eq!(app.status.as_ref().unwrap().tone, StatusTone::Bad);
    }

    #[test]
    fn scrolling_keeps_the_selection_in_view() {
        assert_eq!(keep_visible(0, 3, 5), 0);
        assert_eq!(keep_visible(0, 7, 5), 3);
        assert_eq!(keep_visible(4, 2, 5), 2);
    }
}
