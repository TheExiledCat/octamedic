use std::{
    collections::BTreeMap,
    fmt, fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    str::FromStr,
    thread,
};

use octamedic_core::{amiga::clock::VideoStandard, import::sample::SampleChannel};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

mod settings;

pub use settings::{
    NO_DESCRIPTION, OMITTED_WHEN_UNSET, SettingDescription, SettingEditor, describe_setting,
};

pub const FOLDER_ROOT_NAME: &str = "octamedic";
const CONFIG_FILE_NAME: &str = "config.toml";

pub use octamedic_core::midi::MAX_OFFSET_MS;

pub const DEFAULT_VIDEO: VideoStandard = VideoStandard::Pal;

/// What the output's preview gain goes from and to, in decibels.
pub const PREVIEW_GAIN_RANGE: [f32; 2] = [-40.0, 0.0];

/// What the input's gain goes from and to, in decibels: down for a hot input, up for a quiet one.
pub const INPUT_GAIN_RANGE: [f32; 2] = [-20.0, 30.0];

pub fn get_config_directory_root() -> Option<PathBuf> {
    return dirs::config_local_dir().map(|dir| dir.join(FOLDER_ROOT_NAME));
}

fn get_config_file_path() -> io::Result<PathBuf> {
    return config_file(CONFIG_FILE_NAME);
}

pub fn config_file(name: &str) -> io::Result<PathBuf> {
    let root = get_config_directory_root().ok_or_else(|| missing_folder_error("config"))?;
    return Ok(root.join(name));
}

pub fn missing_folder_error(folder: &str) -> io::Error {
    return io::Error::new(
        io::ErrorKind::NotFound,
        format!("couldn't find the {folder} folder"),
    );
}

pub fn open_in_file_manager(folder: &Path) -> io::Result<()> {
    let mut command = file_manager_command(folder)?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    thread::spawn(move || child.wait());
    return Ok(());
}

#[cfg(windows)]
fn file_manager_command(folder: &Path) -> io::Result<Command> {
    let mut command = Command::new("explorer");
    command.arg(folder);
    return Ok(command);
}

#[cfg(target_os = "macos")]
fn file_manager_command(folder: &Path) -> io::Result<Command> {
    let mut command = Command::new("open");
    command.arg(folder);
    return Ok(command);
}

// xdg-open usually can't open folders on WSL
#[cfg(not(any(windows, target_os = "macos")))]
fn file_manager_command(folder: &Path) -> io::Result<Command> {
    if std::env::var_os("WSL_DISTRO_NAME").is_none() {
        let mut command = Command::new("xdg-open");
        command.arg(folder);
        return Ok(command);
    }
    let output = Command::new("wslpath").arg("-w").arg(folder).output()?;
    let windows_path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let mut command = Command::new("explorer.exe");
    command.arg(windows_path);
    return Ok(command);
}

/// Persisted configuration, saved in `config.toml` between runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Config {
    #[serde(
        default = "default_video",
        serialize_with = "serialize_video",
        deserialize_with = "deserialize_video"
    )]
    pub video: VideoStandard,
    // before the tables, toml can't write a plain value after one
    #[serde(default)]
    pub graphics: GraphicsBackend,
    /// Records frame timing and saves it to `profile.txt` when the app closes.
    #[serde(default = "switched_on")]
    pub profiler: bool,
    #[serde(default = "switched_on")]
    pub check_updates: bool,
    /// Starts in fullscreen, and is kept up to date as the window goes in and out of it.
    #[serde(default)]
    pub fullscreen: bool,
    #[serde(default)]
    pub input: InputConfig,
    #[serde(default)]
    pub output: OutputConfig,
    // left out until there's a port to write, so a file that never used MIDI stays as it was
    #[serde(default, skip_serializing_if = "MidiConfig::is_empty")]
    pub midi: MidiConfig,
    /// The screen filters in the order they run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<FilterConfig>,
}

/// One screen filter: which it is, whether it's on, and its settings by name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FilterConfig {
    pub kind: String,
    #[serde(default = "switched_on")]
    pub enabled: bool,
    #[serde(flatten)]
    pub settings: BTreeMap<String, f32>,
}

fn switched_on() -> bool {
    return true;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(
        default = "mixed",
        serialize_with = "serialize_channel",
        deserialize_with = "deserialize_channel"
    )]
    pub channel: SampleChannel,
    // played through the output while monitoring and recording, like OctaMED
    #[serde(default = "switched_on")]
    pub hear: bool,
    // in decibels, for a quiet input
    #[serde(default)]
    pub gain: f32,
}

impl Default for InputConfig {
    fn default() -> Self {
        return Self {
            device: None,
            channel: mixed(),
            hear: true,
            gain: 0.0,
        };
    }
}

fn mixed() -> SampleChannel {
    return SampleChannel::Mixed;
}

const CHANNELS: [SampleChannel; 3] = [
    SampleChannel::Mixed,
    SampleChannel::Left,
    SampleChannel::Right,
];

fn channel_name(channel: SampleChannel) -> &'static str {
    return match channel {
        SampleChannel::Left => "left",
        SampleChannel::Right => "right",
        SampleChannel::Mixed => "mixed",
    };
}

fn serialize_channel<S>(channel: &SampleChannel, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    return serializer.serialize_str(channel_name(*channel));
}

fn deserialize_channel<'de, D>(deserializer: D) -> Result<SampleChannel, D::Error>
where
    D: Deserializer<'de>,
{
    let name = String::deserialize(deserializer)?.to_ascii_lowercase();
    return CHANNELS
        .into_iter()
        .find(|&channel| channel_name(channel) == name)
        .ok_or_else(|| {
            serde::de::Error::custom(format!(
                "unknown input channel \"{name}\", expected \"left\", \"right\" or \"mixed\""
            ))
        });
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OutputConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default)]
    pub mono: bool,
    /// In decibels, 0 is the loudest.
    #[serde(default)]
    pub preview_gain: f32,
}

/// The MIDI ports to use, by their ids. No port means don't use one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiConfig {
    /// Milliseconds the MIDI goes out after the sound, or before it when it's negative.
    // first, since TOML wants a table's plain values before its sub-tables
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset_ms: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<SavedMidiPort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<SavedMidiPort>,
}

/// A MIDI port as it was when it was picked. The system's id for it can change between runs, so
/// the name is what finds it again when the id no longer fits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedMidiPort {
    pub id: String,
    /// The port's name without the number ALSA ends it with.
    pub name: String,
}

fn is_zero(value: &i32) -> bool {
    return *value == 0;
}

impl MidiConfig {
    fn is_empty(&self) -> bool {
        return *self == Self::default();
    }
}

/// What wgpu draws with. Auto tries Vulkan, Metal and DX12, then GL. wgpu 0.16's DX11 backend is
/// unfinished (its render pipelines are `todo!()`), so it isn't offered. Software skips the GPU
/// and draws on the CPU.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum GraphicsBackend {
    #[default]
    Auto,
    Vulkan,
    Metal,
    Dx12,
    Gl,
    Software,
}

impl GraphicsBackend {
    const ALL: [Self; 6] = [
        Self::Auto,
        Self::Vulkan,
        Self::Metal,
        Self::Dx12,
        Self::Gl,
        Self::Software,
    ];

    /// The backends that exist on an OS, a value of `std::env::consts::OS`, in the order to offer
    /// them.
    pub fn for_os(os: &str) -> Vec<Self> {
        let native = match os {
            "windows" => vec![Self::Vulkan, Self::Dx12, Self::Gl],
            "macos" => vec![Self::Metal],
            _ => vec![Self::Vulkan, Self::Gl],
        };
        let mut backends = vec![Self::Auto];
        backends.extend(native);
        backends.push(Self::Software);
        return backends;
    }

    pub fn name(self) -> &'static str {
        return match self {
            Self::Auto => "auto",
            Self::Vulkan => "vulkan",
            Self::Metal => "metal",
            Self::Dx12 => "dx12",
            Self::Gl => "gl",
            Self::Software => "software",
        };
    }
}

impl FromStr for GraphicsBackend {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        let name = name.trim().to_ascii_lowercase();
        return Self::ALL
            .into_iter()
            .find(|backend| backend.name() == name)
            .ok_or_else(|| {
                format!(
                    "unknown graphics backend \"{name}\", expected auto, vulkan, metal, dx12, gl or software"
                )
            });
    }
}

impl TryFrom<String> for GraphicsBackend {
    type Error = String;

    fn try_from(name: String) -> Result<Self, String> {
        return name.parse();
    }
}

impl From<GraphicsBackend> for String {
    fn from(backend: GraphicsBackend) -> Self {
        return backend.name().to_owned();
    }
}

impl fmt::Display for GraphicsBackend {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        return f.write_str(self.name());
    }
}

fn default_video() -> VideoStandard {
    return DEFAULT_VIDEO;
}

const VIDEO_STANDARDS: [VideoStandard; 2] = [VideoStandard::Pal, VideoStandard::Ntsc];

fn video_name(video: VideoStandard) -> &'static str {
    return match video {
        VideoStandard::Pal => "pal",
        VideoStandard::Ntsc => "ntsc",
    };
}

fn serialize_video<S>(video: &VideoStandard, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    return serializer.serialize_str(video_name(*video));
}

fn deserialize_video<'de, D>(deserializer: D) -> Result<VideoStandard, D::Error>
where
    D: Deserializer<'de>,
{
    let s = String::deserialize(deserializer)?;
    return match s.to_ascii_lowercase().as_str() {
        "pal" => Ok(VideoStandard::Pal),
        "ntsc" => Ok(VideoStandard::Ntsc),
        other => Err(serde::de::Error::custom(format!(
            "unknown video standard \"{other}\", expected \"pal\" or \"ntsc\""
        ))),
    };
}

impl Default for Config {
    fn default() -> Self {
        return Self {
            video: DEFAULT_VIDEO,
            graphics: GraphicsBackend::Auto,
            profiler: true,
            check_updates: true,
            fullscreen: false,
            input: InputConfig::default(),
            output: OutputConfig::default(),
            midi: MidiConfig::default(),
            filters: Vec::new(),
        };
    }
}

/// The outcome of loading configuration at startup.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedConfig {
    pub config: Config,
    pub path: Option<PathBuf>,
    pub error: Option<String>,
}

impl Config {
    /// Loads configuration from `config.toml`, or creates it with defaults if it doesn't exist
    /// yet. Returns the config, its path if found, and any error from reading or parsing so
    /// startup can report it.
    pub fn load() -> LoadedConfig {
        let path = match get_config_file_path() {
            Ok(path) => path,
            Err(error) => {
                return LoadedConfig {
                    config: Self::default(),
                    path: None,
                    error: Some(format!("Config folder missing: {error}")),
                };
            }
        };
        let (config, error) = Self::load_from_path(&path);
        return LoadedConfig {
            config,
            path: Some(path),
            error,
        };
    }

    pub fn load_from_path(path: &Path) -> (Self, Option<String>) {
        if !path.exists() {
            let config = Self::default();
            let _ = config.save_to_path(path);
            return (config, None);
        }
        let content = match fs::read_to_string(path) {
            Ok(content) => content,
            Err(error) => {
                return (
                    Self::default(),
                    Some(format!("Couldn't read {}: {error}", path.display())),
                );
            }
        };
        return match toml::from_str(&content) {
            Ok(config) => (config, None),
            Err(error) => {
                let _ = fs::rename(path, path.with_extension("toml.bak"));
                (
                    Self::default(),
                    Some(format!("Couldn't parse {}: {error}", path.display())),
                )
            }
        };
    }

    pub fn save_to_path(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let toml_string = toml::to_string_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        return fs::write(path, toml_string);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_os_lists_its_own_backends() {
        use GraphicsBackend::*;
        assert_eq!(
            GraphicsBackend::for_os("windows"),
            [Auto, Vulkan, Dx12, Gl, Software]
        );
        assert_eq!(GraphicsBackend::for_os("macos"), [Auto, Metal, Software]);
        assert_eq!(
            GraphicsBackend::for_os("linux"),
            [Auto, Vulkan, Gl, Software]
        );
    }

    #[test]
    fn default_config() {
        let config = Config::default();
        assert_eq!(config.video, VideoStandard::Pal);
        assert_eq!(config.input.device, None);
        assert_eq!(config.output.device, None);
        assert!(!config.output.mono);
    }

    #[test]
    fn round_trips_toml() {
        let folder = std::env::temp_dir().join(format!("octamedic-config-{}", std::process::id()));
        let path = folder.join("config.toml");
        let config = Config {
            video: VideoStandard::Ntsc,
            graphics: GraphicsBackend::Dx12,
            profiler: false,
            check_updates: false,
            fullscreen: true,
            input: InputConfig {
                device: Some("Microphone".to_owned()),
                channel: SampleChannel::Left,
                hear: false,
                gain: 12.0,
            },
            output: OutputConfig {
                device: Some("Headphones".to_owned()),
                mono: true,
                preview_gain: -12.0,
            },
            midi: MidiConfig {
                input: Some(SavedMidiPort {
                    id: "24:0".to_owned(),
                    name: "Keyboard".to_owned(),
                }),
                output: Some(SavedMidiPort {
                    id: "20:0".to_owned(),
                    name: "Synth".to_owned(),
                }),
                offset_ms: -35,
            },
            filters: vec![FilterConfig {
                kind: "vignette".to_owned(),
                enabled: false,
                settings: BTreeMap::from([("strength".to_owned(), 0.5), ("size".to_owned(), 0.25)]),
            }],
        };
        config.save_to_path(&path).unwrap();
        let (loaded, error) = Config::load_from_path(&path);
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(error, None);
        assert_eq!(loaded, config);
    }

    #[test]
    fn an_offset_alone_is_saved_and_none_is_left_out() {
        let mut config = Config::default();
        config.midi.offset_ms = -20;
        let text = toml::to_string(&config).unwrap();
        assert!(text.contains("offset_ms = -20"), "{text}");
        let loaded: Config = toml::from_str(&text).unwrap();
        assert_eq!(loaded.midi.offset_ms, -20);
        config.midi.offset_ms = 0;
        assert!(!toml::to_string(&config).unwrap().contains("midi"));
    }

    #[test]
    fn midi_is_left_out_until_there_is_a_port() {
        let text = toml::to_string(&Config::default()).unwrap();
        assert!(!text.contains("midi"), "{text}");
        let text = "[midi.input]\nid = \"24:0\"\nname = \"Keyboard\"";
        let config: Config = toml::from_str(text).unwrap();
        let input = config.midi.input.unwrap();
        assert_eq!(
            (input.id.as_str(), input.name.as_str()),
            ("24:0", "Keyboard")
        );
        assert_eq!(config.midi.output, None);
        let none: Config = toml::from_str("video = \"pal\"").unwrap();
        assert_eq!(none.midi, MidiConfig::default());
    }

    #[test]
    fn parses_video_case_insensitive() {
        let ntsc: Config = toml::from_str("video = \"NTSC\"").unwrap();
        assert_eq!(ntsc.video, VideoStandard::Ntsc);
        let pal: Config = toml::from_str("video = \"pal\"").unwrap();
        assert_eq!(pal.video, VideoStandard::Pal);
    }

    #[test]
    fn unknown_video_standard_fails_parsing() {
        let result: Result<Config, _> = toml::from_str("video = \"ntcs\"");
        assert!(result.is_err());
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("unknown video standard")
        );
    }

    #[test]
    fn parses_graphics_backend_case_insensitive() {
        let config: Config = toml::from_str("graphics = \"DX12\"").unwrap();
        assert_eq!(config.graphics, GraphicsBackend::Dx12);
        assert_eq!(" Vulkan ".parse(), Ok(GraphicsBackend::Vulkan));
    }

    #[test]
    fn unknown_graphics_backend_fails_parsing() {
        let result: Result<Config, _> = toml::from_str("graphics = \"directx\"");
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("unknown graphics backend")
        );
    }

    #[test]
    fn parses_input_channel_case_insensitive() {
        let config: Config = toml::from_str("[input]\nchannel = \"Right\"").unwrap();
        assert_eq!(config.input.channel, SampleChannel::Right);
        let missing: Config = toml::from_str("[input]").unwrap();
        assert_eq!(missing.input.channel, SampleChannel::Mixed);
        assert!(missing.input.hear);
        assert_eq!(missing.input.gain, 0.0);
        assert!(toml::from_str::<Config>("[input]\nchannel = \"both\"").is_err());
    }

    #[test]
    fn the_profiler_is_on_unless_the_file_turns_it_off() {
        assert!(Config::default().profiler);
        let old: Config = toml::from_str("video = \"ntsc\"\ngraphics = \"gl\"").unwrap();
        assert!(old.profiler);
        let off: Config = toml::from_str("profiler = false").unwrap();
        assert!(!off.profiler);
    }

    #[test]
    fn fullscreen_is_off_unless_the_file_turns_it_on() {
        assert!(!Config::default().fullscreen);
        let old: Config = toml::from_str("video = \"ntsc\"").unwrap();
        assert!(!old.fullscreen);
        let on: Config = toml::from_str("fullscreen = true").unwrap();
        assert!(on.fullscreen);
    }

    #[test]
    fn parses_missing_fields_as_defaults() {
        let config: Config = toml::from_str("").unwrap();
        assert_eq!(config, Config::default());
    }

    #[test]
    fn missing_file_creates_default() {
        let folder =
            std::env::temp_dir().join(format!("octamedic-missing-config-{}", std::process::id()));
        let path = folder.join("config.toml");
        let (loaded, error) = Config::load_from_path(&path);
        let written = fs::read_to_string(&path).unwrap();
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(error, None);
        assert_eq!(loaded, Config::default());
        assert!(written.contains("video = 'pal'"));
        assert!(written.contains("graphics = 'auto'"));
    }

    #[test]
    fn damaged_file_returns_error() {
        let folder =
            std::env::temp_dir().join(format!("octamedic-bad-config-{}", std::process::id()));
        let path = folder.join("config.toml");
        let bak = folder.join("config.toml.bak");
        fs::create_dir_all(&folder).unwrap();
        fs::write(&path, "invalid [[[ toml").unwrap();
        let (loaded, error) = Config::load_from_path(&path);
        assert_eq!(loaded, Config::default());
        assert!(error.is_some());
        assert!(error.unwrap().contains("Couldn't parse"));
        assert!(bak.exists());
        assert_eq!(fs::read_to_string(&bak).unwrap(), "invalid [[[ toml");
        let _ = fs::remove_dir_all(&folder);
    }
}
