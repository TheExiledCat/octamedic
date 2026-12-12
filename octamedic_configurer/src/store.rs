use std::{fs, io, path::Path};

use octamedic_config::Config;

// what Config writes itself, so anything else in the file is somebody's own
const TOP_KEYS: [&str; 8] = [
    "video",
    "graphics",
    "profiler",
    "fullscreen",
    "input",
    "output",
    "midi",
    "filters",
];
const SECTION_KEYS: [(&str, &[&str]); 3] = [
    ("input", &["device", "channel", "hear", "gain"]),
    ("output", &["device", "mono", "preview_gain"]),
    ("midi", &["offset_ms", "input", "output"]),
];

/// Writes the config the way the app does, and keeps the keys in the file that Config doesn't
/// know, so a setting added by a newer OctaMEDIC isn't lost by saving here.
pub fn save_config(config: &Config, path: &Path) -> io::Result<()> {
    let mut table = match toml::Value::try_from(config) {
        Ok(toml::Value::Table(table)) => table,
        _ => return config.save_to_path(path),
    };
    let old = fs::read_to_string(path)
        .ok()
        .and_then(|text| text.parse::<toml::Value>().ok());
    let Some(toml::Value::Table(old)) = old else {
        return config.save_to_path(path);
    };
    for (key, value) in &old {
        if !TOP_KEYS.contains(&key.as_str()) {
            table.insert(key.clone(), value.clone());
        }
    }
    for (section, known) in SECTION_KEYS {
        let (Some(toml::Value::Table(old_section)), Some(new_section)) =
            (old.get(section), table.get_mut(section))
        else {
            continue;
        };
        let Some(new_section) = new_section.as_table_mut() else {
            continue;
        };
        for (key, value) in old_section {
            if !known.contains(&key.as_str()) {
                new_section.insert(key.clone(), value.clone());
            }
        }
    }
    let text = toml::to_string_pretty(&toml::Value::Table(table))
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    return fs::write(path, text);
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use octamedic_config::{FilterConfig, SavedMidiPort};

    use super::*;

    fn file(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("octamedic-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        return folder.join("config.toml");
    }

    const FILE: &str = r#"
video = "ntsc"
graphics = "auto"
profiler = true
theme = "dark"

[input]
device = "mic"
channel = "left"
gain = 3.0
hear = false
boost = 2

[output]
mono = true
preview_gain = -6.0

[midi]
offset_ms = -30

[midi.input]
id = "24:0"
name = "Keys"

[midi.output]
id = "24:1"
name = "Synth"

[[filters]]
kind = "scanlines"
enabled = true
strength = 0.5

[[filters]]
kind = "blur"
enabled = false
radius = 2.0
"#;

    #[test]
    fn changing_and_saving_keeps_what_the_settings_screen_doesnt_show() {
        let path = file("round-trip");
        fs::write(&path, FILE).unwrap();
        let (mut config, error) = Config::load_from_path(&path);
        assert_eq!(error, None);
        config.graphics = octamedic_config::GraphicsBackend::Software;
        config.output.mono = false;
        config.profiler = false;
        config.fullscreen = true;
        config.filters[1].enabled = true;
        save_config(&config, &path).unwrap();

        let (again, error) = Config::load_from_path(&path);
        assert_eq!(error, None);
        assert_eq!(again, config);
        assert_eq!(
            again.midi.input,
            Some(SavedMidiPort {
                id: "24:0".into(),
                name: "Keys".into()
            })
        );
        assert_eq!(again.midi.output.as_ref().unwrap().id, "24:1");
        assert_eq!(again.midi.offset_ms, -30);
        assert_eq!(
            again.filters[0],
            FilterConfig {
                kind: "scanlines".into(),
                enabled: true,
                settings: [("strength".to_owned(), 0.5)].into()
            }
        );
        assert_eq!(again.filters[1].settings["radius"], 2.0);

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("profiler = false"));
        assert!(text.contains("fullscreen = true"));
        assert!(text.contains("theme = 'dark'"));
        assert!(text.contains("boost = 2"));
    }

    #[test]
    fn saves_a_new_file() {
        let path = file("new");
        let mut config = Config::default();
        config.input.gain = 4.0;
        save_config(&config, &path).unwrap();
        assert_eq!(Config::load_from_path(&path).0, config);
    }

    #[test]
    fn a_file_that_isnt_toml_is_written_over() {
        let path = file("broken");
        fs::write(&path, "not [ toml").unwrap();
        let config = Config::default();
        save_config(&config, &path).unwrap();
        assert_eq!(Config::load_from_path(&path).0, config);
    }
}
