use std::{
    io,
    path::{Path, PathBuf},
};

use octamedic_config::{
    Config, GraphicsBackend, INPUT_GAIN_RANGE, LoadedConfig, MAX_OFFSET_MS, PREVIEW_GAIN_RANGE,
    SavedMidiPort,
};
use octamedic_core::{
    amiga::clock::VideoStandard,
    devices::AudioDevice,
    import::sample::SampleChannel,
    midi::{MidiDevice, find_device},
};
use ratatui::{
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind},
    layout::Rect,
};

use crate::{environment::Environment, launch::AppLocation, store};

pub const DEFAULT_DEVICE_LABEL: &str = "System default";
pub const NO_PORT_LABEL: &str = "None";

/// Things done outside the program, so tests can fake them.
pub trait Launcher {
    fn start(&mut self, app: &AppLocation) -> io::Result<()>;
    fn open_folder(&mut self, folder: &Path) -> io::Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Graphics,
    Fullscreen,
    Video,
    OutputDevice,
    Mono,
    PreviewGain,
    InputDevice,
    InputChannel,
    Hear,
    InputGain,
    MidiInput,
    MidiOutput,
    MidiOffset,
    Profiler,
    Filter(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListItem {
    Start,
    OpenFolder,
    Setting(Setting),
}

const SETTINGS: [Setting; 14] = [
    Setting::Graphics,
    Setting::Fullscreen,
    Setting::Video,
    Setting::OutputDevice,
    Setting::Mono,
    Setting::PreviewGain,
    Setting::InputDevice,
    Setting::InputChannel,
    Setting::Hear,
    Setting::InputGain,
    Setting::MidiInput,
    Setting::MidiOutput,
    Setting::MidiOffset,
    Setting::Profiler,
];

impl Setting {
    pub fn section(self) -> &'static str {
        return match self {
            Self::Graphics | Self::Fullscreen => "Graphics",
            Self::Video => "Video",
            Self::OutputDevice | Self::Mono | Self::PreviewGain => "Audio output",
            Self::InputDevice | Self::InputChannel | Self::Hear | Self::InputGain => "Audio input",
            Self::MidiInput | Self::MidiOutput | Self::MidiOffset => "MIDI",
            Self::Profiler => "Diagnostics",
            Self::Filter(_) => "Screen filters",
        };
    }

    pub fn label(self) -> &'static str {
        return match self {
            Self::Graphics => "Graphics",
            Self::Fullscreen => "Fullscreen",
            Self::Video => "Video standard",
            Self::OutputDevice => "Output device",
            Self::Mono => "Mix to mono",
            Self::PreviewGain => "Preview gain (dB)",
            Self::InputDevice => "Input device",
            Self::InputChannel => "Input channel",
            Self::Hear => "Hear while sampling",
            Self::InputGain => "Input gain (dB)",
            Self::MidiInput => "MIDI input",
            Self::MidiOutput => "MIDI output",
            Self::MidiOffset => "MIDI offset (ms)",
            Self::Profiler => "Record performance",
            Self::Filter(_) => "",
        };
    }

    pub fn help(self) -> &'static str {
        return match self {
            Self::Graphics => {
                "Software works on any computer. Use it if OctaMEDIC won't open. Auto picks for you."
            }
            Self::Fullscreen => {
                "Starts OctaMEDIC filling the screen, switching the monitor to a low resolution if it can. Alt+Enter turns it on and off while it runs."
            }
            Self::Video => "PAL is 50 Hz and NTSC is 60 Hz. It sets the speed songs play at.",
            Self::OutputDevice => "The speakers or sound card OctaMEDIC plays through.",
            Self::Mono => "Plays the left and right sides mixed together, like a mono speaker.",
            Self::PreviewGain => {
                "How loud sample previews are. 0 is the loudest, lower is quieter."
            }
            Self::InputDevice => "The microphone or line-in you sample from.",
            Self::InputChannel => "Which side of the input to record: left, right or both mixed.",
            Self::Hear => "Plays the input through the speakers while you sample.",
            Self::InputGain => "Makes the input louder (above 0) or quieter (below 0).",
            Self::MidiInput => "The keyboard or controller you play notes with.",
            Self::MidiOutput => "The synth or device that OctaMEDIC sends notes to.",
            Self::MidiOffset => {
                "Delays the MIDI after the sound, or sends it earlier when negative."
            }
            Self::Profiler => {
                "Records how smoothly OctaMEDIC runs and saves it to profile.txt when you quit. It uses almost no CPU time. Turn it off if you don't need it."
            }
            Self::Filter(_) => "Space or Enter turns this screen filter on or off.",
        };
    }

    pub fn number_range(self) -> Option<(f32, f32)> {
        let [low, high] = match self {
            Self::PreviewGain => PREVIEW_GAIN_RANGE,
            Self::InputGain => INPUT_GAIN_RANGE,
            Self::MidiOffset => [-(MAX_OFFSET_MS as f32), MAX_OFFSET_MS as f32],
            _ => return None,
        };
        return Some((low, high));
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SettingValue {
    Backend(GraphicsBackend),
    Video(VideoStandard),
    Channel(SampleChannel),
    Device(Option<String>),
    Port(Option<SavedMidiPort>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingChoice {
    pub label: String,
    pub value: SettingValue,
}

#[derive(Clone, Debug)]
pub struct Picker {
    pub setting: Setting,
    pub choices: Vec<SettingChoice>,
    pub cursor: usize,
}

#[derive(Clone, Debug)]
pub struct NumberEdit {
    pub setting: Setting,
    pub text: String,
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
    Number(NumberEdit),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListLine {
    Heading(&'static str),
    Row(usize),
    NoFilters,
}

pub struct App {
    pub config: Config,
    saved: Config,
    path: Option<PathBuf>,
    pub load_error: Option<String>,
    pub environment: Environment,
    pub app: Option<AppLocation>,
    launcher: Box<dyn Launcher>,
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
        return Self {
            saved: loaded.config.clone(),
            config: loaded.config,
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
        return self.config != self.saved;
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

    pub fn items(&self) -> Vec<ListItem> {
        let mut items = vec![ListItem::Start, ListItem::OpenFolder];
        items.extend(SETTINGS.map(ListItem::Setting));
        items.extend((0..self.config.filters.len()).map(|i| ListItem::Setting(Setting::Filter(i))));
        return items;
    }

    pub fn selected_item(&self) -> ListItem {
        let items = self.items();
        return items[self.selected.min(items.len() - 1)];
    }

    pub fn lines(&self) -> Vec<ListLine> {
        let mut lines = Vec::new();
        let mut section = "";
        for (index, item) in self.items().into_iter().enumerate() {
            let ListItem::Setting(setting) = item else {
                continue;
            };
            if setting.section() != section {
                section = setting.section();
                lines.push(ListLine::Heading(section));
            }
            lines.push(ListLine::Row(index));
        }
        if self.config.filters.is_empty() {
            lines.push(ListLine::Heading("Screen filters"));
            lines.push(ListLine::NoFilters);
        }
        return lines;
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
            ListItem::Setting(Setting::Filter(i)) => {
                format!(
                    "{} Filters run in the order shown.",
                    Setting::Filter(i).help()
                )
            }
            ListItem::Setting(setting) => setting.help().to_owned(),
        };
    }

    pub fn value_text(&self, setting: Setting) -> String {
        return match setting {
            Setting::Graphics => backend_label(self.config.graphics).to_owned(),
            Setting::Video => match self.config.video {
                VideoStandard::Pal => "PAL".to_owned(),
                VideoStandard::Ntsc => "NTSC".to_owned(),
            },
            Setting::OutputDevice => audio_label(
                &self.environment.outputs,
                self.config.output.device.as_deref(),
            ),
            Setting::InputDevice => audio_label(
                &self.environment.inputs,
                self.config.input.device.as_deref(),
            ),
            Setting::Mono => on_off(self.config.output.mono),
            Setting::Hear => on_off(self.config.input.hear),
            Setting::Fullscreen => on_off(self.config.fullscreen),
            Setting::Profiler => on_off(self.config.profiler),
            Setting::InputChannel => channel_label(self.config.input.channel).to_owned(),
            Setting::PreviewGain => self.config.output.preview_gain.to_string(),
            Setting::InputGain => self.config.input.gain.to_string(),
            Setting::MidiOffset => self.config.midi.offset_ms.to_string(),
            Setting::MidiInput => port_label(
                &self.environment.midi_inputs,
                self.config.midi.input.as_ref(),
            ),
            Setting::MidiOutput => port_label(
                &self.environment.midi_outputs,
                self.config.midi.output.as_ref(),
            ),
            Setting::Filter(i) => match self.config.filters.get(i) {
                Some(filter) => on_off(filter.enabled),
                None => String::new(),
            },
        };
    }

    pub fn label_text(&self, setting: Setting) -> String {
        return match setting {
            Setting::Filter(i) => self
                .config
                .filters
                .get(i)
                .map_or(String::new(), |f| f.kind.clone()),
            other => other.label().to_owned(),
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

    fn current(&self, setting: Setting) -> Option<SettingValue> {
        return Some(match setting {
            Setting::Graphics => SettingValue::Backend(self.config.graphics),
            Setting::Video => SettingValue::Video(self.config.video),
            Setting::InputChannel => SettingValue::Channel(self.config.input.channel),
            Setting::OutputDevice => SettingValue::Device(self.config.output.device.clone()),
            Setting::InputDevice => SettingValue::Device(self.config.input.device.clone()),
            Setting::MidiInput => SettingValue::Port(self.config.midi.input.clone()),
            Setting::MidiOutput => SettingValue::Port(self.config.midi.output.clone()),
            _ => return None,
        });
    }

    pub fn choices(&self, setting: Setting) -> Vec<SettingChoice> {
        let env = &self.environment;
        let mut choices = match setting {
            Setting::Graphics => {
                let mut backends = env.backends.clone();
                // a backend from another computer's file stays listed, so it isn't lost by looking
                if !backends.contains(&self.config.graphics) {
                    backends.push(self.config.graphics);
                }
                backends
                    .into_iter()
                    .map(|backend| SettingChoice {
                        label: backend_label(backend).to_owned(),
                        value: SettingValue::Backend(backend),
                    })
                    .collect()
            }
            Setting::Video => vec![
                choice("PAL", SettingValue::Video(VideoStandard::Pal)),
                choice("NTSC", SettingValue::Video(VideoStandard::Ntsc)),
            ],
            Setting::InputChannel => [
                SampleChannel::Mixed,
                SampleChannel::Left,
                SampleChannel::Right,
            ]
            .into_iter()
            .map(|channel| choice(channel_label(channel), SettingValue::Channel(channel)))
            .collect(),
            Setting::OutputDevice => {
                device_choices(&env.outputs, self.config.output.device.as_deref())
            }
            Setting::InputDevice => {
                device_choices(&env.inputs, self.config.input.device.as_deref())
            }
            Setting::MidiInput => port_choices(&env.midi_inputs, self.config.midi.input.as_ref()),
            Setting::MidiOutput => {
                port_choices(&env.midi_outputs, self.config.midi.output.as_ref())
            }
            _ => Vec::new(),
        };
        if let Some(current) = self.current(setting) {
            if !choices.iter().any(|c| c.value == current) {
                choices.push(choice("(current setting)", current));
            }
        }
        return choices;
    }

    fn apply(&mut self, setting: Setting, value: SettingValue) {
        match (setting, value) {
            (Setting::Graphics, SettingValue::Backend(backend)) => self.config.graphics = backend,
            (Setting::Video, SettingValue::Video(video)) => self.config.video = video,
            (Setting::InputChannel, SettingValue::Channel(channel)) => {
                self.config.input.channel = channel
            }
            (Setting::OutputDevice, SettingValue::Device(device)) => {
                self.config.output.device = device
            }
            (Setting::InputDevice, SettingValue::Device(device)) => {
                self.config.input.device = device
            }
            (Setting::MidiInput, SettingValue::Port(port)) => self.config.midi.input = port,
            (Setting::MidiOutput, SettingValue::Port(port)) => self.config.midi.output = port,
            _ => {}
        }
    }

    fn number(&self, setting: Setting) -> f32 {
        return match setting {
            Setting::PreviewGain => self.config.output.preview_gain,
            Setting::InputGain => self.config.input.gain,
            Setting::MidiOffset => self.config.midi.offset_ms as f32,
            _ => 0.0,
        };
    }

    pub fn set_number(&mut self, setting: Setting, value: f32) {
        let Some((low, high)) = setting.number_range() else {
            return;
        };
        let value = if value.is_nan() {
            high
        } else {
            value.clamp(low, high)
        };
        match setting {
            Setting::PreviewGain => self.config.output.preview_gain = value,
            Setting::InputGain => self.config.input.gain = value,
            Setting::MidiOffset => self.config.midi.offset_ms = value.round() as i32,
            _ => {}
        }
    }

    fn toggle(&mut self, setting: Setting) {
        match setting {
            Setting::Mono => self.config.output.mono = !self.config.output.mono,
            Setting::Hear => self.config.input.hear = !self.config.input.hear,
            Setting::Fullscreen => self.config.fullscreen = !self.config.fullscreen,
            Setting::Profiler => self.config.profiler = !self.config.profiler,
            Setting::Filter(i) => {
                if let Some(filter) = self.config.filters.get_mut(i) {
                    filter.enabled = !filter.enabled;
                }
            }
            _ => {}
        }
    }

    fn is_toggle(setting: Setting) -> bool {
        return matches!(
            setting,
            Setting::Mono
                | Setting::Hear
                | Setting::Fullscreen
                | Setting::Profiler
                | Setting::Filter(_)
        );
    }

    pub fn save(&mut self) -> bool {
        let Some(path) = self.path.clone() else {
            self.say("There's no settings folder to save to.", StatusTone::Bad);
            return false;
        };
        match store::save_config(&self.config, &path) {
            Ok(()) => {
                self.saved = self.config.clone();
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
            InputMode::Number(edit) => self.number_key(key, edit),
            InputMode::Confirm(confirm) => self.confirm_key(key, confirm),
        }
    }

    fn browse_key(&mut self, key: KeyEvent) {
        let count = self.items().len();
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
        match self.selected_item() {
            ListItem::Start => self.request_start(),
            ListItem::OpenFolder => self.open_folder(),
            ListItem::Setting(setting) if Self::is_toggle(setting) => self.toggle(setting),
            ListItem::Setting(setting) if setting.number_range().is_some() => {
                self.mode = InputMode::Number(NumberEdit {
                    setting,
                    text: self.value_text(setting),
                });
            }
            ListItem::Setting(setting) => {
                let choices = self.choices(setting);
                let current = self.current(setting);
                let cursor = choices
                    .iter()
                    .position(|c| Some(&c.value) == current.as_ref())
                    .unwrap_or(0);
                self.mode = InputMode::Pick(Picker {
                    setting,
                    choices,
                    cursor,
                });
            }
        }
    }

    fn step(&mut self, direction: i32) {
        let ListItem::Setting(setting) = self.selected_item() else {
            return;
        };
        if Self::is_toggle(setting) {
            self.toggle(setting);
        } else if setting.number_range().is_some() {
            self.set_number(setting, self.number(setting) + direction as f32);
        } else {
            let choices = self.choices(setting);
            let current = self.current(setting);
            let at = choices
                .iter()
                .position(|c| Some(&c.value) == current.as_ref())
                .unwrap_or(0);
            let next = (at as i32 + direction).rem_euclid(choices.len() as i32) as usize;
            self.apply(setting, choices[next].value.clone());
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
            self.apply(picker.setting, choice.value.clone());
        }
        self.mode = InputMode::Browse;
    }

    fn number_key(&mut self, key: KeyEvent, mut edit: NumberEdit) {
        match key.code {
            KeyCode::Char(c) if c.is_ascii_digit() || c == '-' || c == '.' => edit.text.push(c),
            KeyCode::Backspace => {
                edit.text.pop();
            }
            KeyCode::Up | KeyCode::Down => {
                let direction = if key.code == KeyCode::Up { 1.0 } else { -1.0 };
                let now = edit
                    .text
                    .parse::<f32>()
                    .unwrap_or(self.number(edit.setting));
                self.set_number(edit.setting, now + direction);
                edit.text = self.value_text(edit.setting);
            }
            KeyCode::Enter => {
                match edit.text.trim().parse::<f32>() {
                    Ok(value) if value.is_finite() => {
                        self.set_number(edit.setting, value);
                        self.mode = InputMode::Browse;
                    }
                    _ => self.say("Type a number, like 0 or -6.", StatusTone::Bad),
                }
                if matches!(self.mode, InputMode::Browse) {
                    return;
                }
            }
            KeyCode::Esc => {
                self.mode = InputMode::Browse;
                return;
            }
            _ => {}
        }
        self.mode = InputMode::Number(edit);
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
            (InputMode::Pick(_) | InputMode::Number(_), _) => self.mode = InputMode::Browse,
            (InputMode::Confirm(confirm), Some(HitTarget::Button(index))) => {
                self.answer(confirm.ask, index)
            }
            _ => {}
        }
    }
}

fn choice(label: &str, value: SettingValue) -> SettingChoice {
    return SettingChoice {
        label: label.to_owned(),
        value,
    };
}

fn on_off(on: bool) -> String {
    return if on { "[x] on" } else { "[ ] off" }.to_owned();
}

fn backend_label(backend: GraphicsBackend) -> &'static str {
    return match backend {
        GraphicsBackend::Auto => "Auto",
        GraphicsBackend::Vulkan => "Vulkan",
        GraphicsBackend::Metal => "Metal",
        GraphicsBackend::Dx12 => "DX12",
        GraphicsBackend::Gl => "GL",
        GraphicsBackend::Software => "Software",
    };
}

fn channel_label(channel: SampleChannel) -> &'static str {
    return match channel {
        SampleChannel::Left => "Left",
        SampleChannel::Right => "Right",
        SampleChannel::Mixed => "Mixed",
    };
}

fn audio_label(devices: &[AudioDevice], saved: Option<&str>) -> String {
    return match saved {
        None => DEFAULT_DEVICE_LABEL.to_owned(),
        Some(id) => match devices.iter().find(|device| device.id == id) {
            Some(device) => device.name.clone(),
            None => format!("{id} (not found)"),
        },
    };
}

fn device_choices(devices: &[AudioDevice], current: Option<&str>) -> Vec<SettingChoice> {
    let mut choices = vec![choice(DEFAULT_DEVICE_LABEL, SettingValue::Device(None))];
    for device in devices {
        choices.push(choice(
            &device.name,
            SettingValue::Device(Some(device.id.clone())),
        ));
    }
    if let Some(id) = current {
        if !devices.iter().any(|device| device.id == id) {
            choices.push(choice(
                &format!("{id} (not found)"),
                SettingValue::Device(Some(id.to_owned())),
            ));
        }
    }
    return choices;
}

fn port_label(devices: &[MidiDevice], saved: Option<&SavedMidiPort>) -> String {
    return match saved {
        None => NO_PORT_LABEL.to_owned(),
        Some(port) => match find_device(devices, &port.id, &port.name) {
            Some(device) => device.name.clone(),
            None => format!("{} (not found)", port.name),
        },
    };
}

fn port_choices(devices: &[MidiDevice], current: Option<&SavedMidiPort>) -> Vec<SettingChoice> {
    let mut choices = vec![choice(NO_PORT_LABEL, SettingValue::Port(None))];
    // the port that's saved keeps its id when it's picked again
    let same = current.and_then(|port| find_device(devices, &port.id, &port.name));
    for device in devices {
        let value = match (same, current) {
            (Some(found), Some(port)) if found.id == device.id => {
                SettingValue::Port(Some(port.clone()))
            }
            _ => SettingValue::Port(Some(SavedMidiPort {
                id: device.id.clone(),
                name: device.stable_name().to_owned(),
            })),
        };
        choices.push(choice(&device.name, value));
    }
    if let (None, Some(port)) = (same, current) {
        choices.push(choice(
            &format!("{} (not found)", port.name),
            SettingValue::Port(Some(port.clone())),
        ));
    }
    return choices;
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{cell::RefCell, fs, rc::Rc};

    use octamedic_config::FilterConfig;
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
            backends: crate::environment::backends_for("linux"),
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

    fn select(app: &mut App, setting: Setting) {
        app.selected = app
            .items()
            .iter()
            .position(|i| *i == ListItem::Setting(setting))
            .unwrap();
    }

    #[test]
    fn starts_on_the_first_setting() {
        let (app, _) = app_with(Config::default(), None, true);
        assert_eq!(app.selected_item(), ListItem::Setting(Setting::Graphics));
        assert!(!app.dirty());
    }

    #[test]
    fn arrows_move_and_stop_at_the_ends() {
        let (mut app, _) = app_with(Config::default(), None, true);
        press(&mut app, KeyCode::Home);
        assert_eq!(app.selected_item(), ListItem::Start);
        press(&mut app, KeyCode::Up);
        assert_eq!(app.selected_item(), ListItem::Start);
        press(&mut app, KeyCode::End);
        assert_eq!(app.selected_item(), ListItem::Setting(Setting::Profiler));
        press(&mut app, KeyCode::Down);
        assert_eq!(app.selected_item(), ListItem::Setting(Setting::Profiler));
    }

    #[test]
    fn picking_a_backend_from_the_list() {
        let (mut app, _) = app_with(Config::default(), None, true);
        press(&mut app, KeyCode::Enter);
        let InputMode::Pick(picker) = &app.mode else {
            panic!("no list")
        };
        let labels: Vec<_> = picker.choices.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["Auto", "Vulkan", "GL", "Software"]);
        for _ in 0..3 {
            press(&mut app, KeyCode::Down);
        }
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.config.graphics, GraphicsBackend::Software);
        assert!(matches!(app.mode, InputMode::Browse));
        assert!(app.dirty());
    }

    #[test]
    fn escape_leaves_a_list_without_changing_anything() {
        let (mut app, _) = app_with(Config::default(), None, true);
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Esc);
        assert!(matches!(app.mode, InputMode::Browse));
        assert!(!app.dirty());
    }

    #[test]
    fn left_and_right_cycle_a_choice() {
        let (mut app, _) = app_with(Config::default(), None, true);
        select(&mut app, Setting::Video);
        press(&mut app, KeyCode::Right);
        assert_eq!(app.config.video, VideoStandard::Ntsc);
        press(&mut app, KeyCode::Right);
        assert_eq!(app.config.video, VideoStandard::Pal);
    }

    #[test]
    fn the_profiler_toggle_flips_and_marks_the_config_changed() {
        let (mut app, _) = app_with(Config::default(), None, true);
        assert_eq!(Setting::Profiler.section(), "Diagnostics");
        assert_eq!(app.value_text(Setting::Profiler), on_off(true));
        select(&mut app, Setting::Profiler);
        press(&mut app, KeyCode::Enter);
        assert!(!app.config.profiler);
        assert_eq!(app.value_text(Setting::Profiler), on_off(false));
        assert!(app.dirty());
        type_char(&mut app, ' ');
        assert!(app.config.profiler);
    }

    #[test]
    fn the_fullscreen_toggle_flips_and_marks_the_config_changed() {
        let (mut app, _) = app_with(Config::default(), None, true);
        assert_eq!(Setting::Fullscreen.section(), "Graphics");
        assert_eq!(app.value_text(Setting::Fullscreen), on_off(false));
        select(&mut app, Setting::Fullscreen);
        press(&mut app, KeyCode::Enter);
        assert!(app.config.fullscreen);
        assert_eq!(app.value_text(Setting::Fullscreen), on_off(true));
        assert!(app.dirty());
        type_char(&mut app, ' ');
        assert!(!app.config.fullscreen);
    }

    #[test]
    fn toggles_flip_with_enter_and_space() {
        let (mut app, _) = app_with(Config::default(), None, true);
        select(&mut app, Setting::Mono);
        press(&mut app, KeyCode::Enter);
        assert!(app.config.output.mono);
        type_char(&mut app, ' ');
        assert!(!app.config.output.mono);
    }

    #[test]
    fn devices_come_with_a_system_default_first() {
        let (mut app, _) = app_with(Config::default(), None, true);
        select(&mut app, Setting::OutputDevice);
        assert_eq!(app.value_text(Setting::OutputDevice), "System default");
        let labels: Vec<_> = app
            .choices(Setting::OutputDevice)
            .into_iter()
            .map(|c| c.label)
            .collect();
        assert_eq!(labels, ["System default", "Speakers", "Headphones"]);
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.config.output.device.as_deref(), Some("alsa:a"));
        assert_eq!(app.value_text(Setting::OutputDevice), "Speakers");
    }

    #[test]
    fn a_saved_device_that_is_gone_stays_listed() {
        let mut config = Config::default();
        config.input.device = Some("usb:gone".into());
        let (app, _) = app_with(config, None, true);
        let choices = app.choices(Setting::InputDevice);
        assert_eq!(
            choices.last().unwrap().value,
            SettingValue::Device(Some("usb:gone".into()))
        );
        assert_eq!(app.value_text(Setting::InputDevice), "usb:gone (not found)");
    }

    #[test]
    fn picking_the_same_midi_port_again_keeps_its_saved_id() {
        let mut config = Config::default();
        config.midi.input = Some(SavedMidiPort {
            id: "old-id".into(),
            name: "Keys".into(),
        });
        let (mut app, _) = app_with(config.clone(), None, true);
        assert_eq!(app.value_text(Setting::MidiInput), "Keys 20:0");
        select(&mut app, Setting::MidiInput);
        press(&mut app, KeyCode::Enter);
        let InputMode::Pick(picker) = &app.mode else {
            panic!()
        };
        assert_eq!(picker.cursor, 1);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.config.midi.input, config.midi.input);
        assert!(!app.dirty());
    }

    #[test]
    fn a_new_midi_port_is_saved_by_id_and_plain_name() {
        let (mut app, _) = app_with(Config::default(), None, true);
        select(&mut app, Setting::MidiOutput);
        press(&mut app, KeyCode::Right);
        let port = app.config.midi.output.clone().unwrap();
        assert_eq!((port.id.as_str(), port.name.as_str()), ("21:0", "Synth"));
        press(&mut app, KeyCode::Right);
        assert_eq!(app.config.midi.output, None);
    }

    #[test]
    fn numbers_stay_within_the_apps_limits() {
        let (mut app, _) = app_with(Config::default(), None, true);
        app.set_number(Setting::PreviewGain, 10.0);
        assert_eq!(app.config.output.preview_gain, PREVIEW_GAIN_RANGE[1]);
        app.set_number(Setting::PreviewGain, -100.0);
        assert_eq!(app.config.output.preview_gain, PREVIEW_GAIN_RANGE[0]);
        app.set_number(Setting::InputGain, 99.0);
        assert_eq!(app.config.input.gain, INPUT_GAIN_RANGE[1]);
        app.set_number(Setting::InputGain, -99.0);
        assert_eq!(app.config.input.gain, INPUT_GAIN_RANGE[0]);
        app.set_number(Setting::MidiOffset, 5000.0);
        assert_eq!(app.config.midi.offset_ms, MAX_OFFSET_MS);
        app.set_number(Setting::MidiOffset, -5000.0);
        assert_eq!(app.config.midi.offset_ms, -MAX_OFFSET_MS);
        app.set_number(Setting::MidiOffset, f32::NAN);
        assert_eq!(app.config.midi.offset_ms, MAX_OFFSET_MS);
    }

    #[test]
    fn the_limits_match_what_the_app_allows() {
        assert_eq!(PREVIEW_GAIN_RANGE, [-40.0, 0.0]);
        assert_eq!(INPUT_GAIN_RANGE, [-20.0, 30.0]);
        assert_eq!(MAX_OFFSET_MS, 200);
    }

    #[test]
    fn typing_a_number() {
        let (mut app, _) = app_with(Config::default(), None, true);
        select(&mut app, Setting::PreviewGain);
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.mode, InputMode::Number(_)));
        for _ in 0..3 {
            press(&mut app, KeyCode::Backspace);
        }
        for c in "-12".chars() {
            type_char(&mut app, c);
        }
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.config.output.preview_gain, -12.0);
        assert!(matches!(app.mode, InputMode::Browse));
    }

    #[test]
    fn something_that_isnt_a_number_is_refused_and_the_box_stays() {
        let (mut app, _) = app_with(Config::default(), None, true);
        select(&mut app, Setting::MidiOffset);
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Backspace);
        type_char(&mut app, '-');
        type_char(&mut app, '-');
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.mode, InputMode::Number(_)));
        assert_eq!(app.status.as_ref().unwrap().tone, StatusTone::Bad);
        press(&mut app, KeyCode::Esc);
        assert!(matches!(app.mode, InputMode::Browse));
        assert_eq!(app.config.midi.offset_ms, 0);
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
        select(&mut app, Setting::Filter(0));
        assert_eq!(app.label_text(Setting::Filter(0)), "scanlines");
        press(&mut app, KeyCode::Enter);
        assert!(!app.config.filters[0].enabled);
        assert_eq!(app.value_text(Setting::Filter(0)), "[ ] off");
    }

    #[test]
    fn saving_says_where_and_clears_the_unsaved_mark() {
        let dir = folder("save");
        let path = dir.join("config.toml");
        let (mut app, _) = app_with(Config::default(), Some(path.clone()), true);
        select(&mut app, Setting::Mono);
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
        select(&mut app, Setting::Mono);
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
        select(&mut app, Setting::Hear);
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
        select(&mut app, Setting::Mono);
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
        select(&mut app, Setting::Mono);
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
            .position(|i| *i == ListItem::Setting(Setting::Mono))
            .unwrap();
        let hits = vec![(Rect::new(0, 5, 20, 1), HitTarget::Item(mono))];
        app.handle_mouse(click(3, 5), &hits);
        assert!(app.config.output.mono);
        app.handle_mouse(click(50, 9), &hits);
        assert!(app.config.output.mono);
    }

    #[test]
    fn scrolling_keeps_the_selection_in_view() {
        assert_eq!(keep_visible(0, 3, 5), 0);
        assert_eq!(keep_visible(0, 7, 5), 3);
        assert_eq!(keep_visible(4, 2, 5), 2);
    }
}
