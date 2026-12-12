use std::{fs, io, path::Path};

use octamedic_config::Config;
use toml::{Value, value::Table};

use crate::document::Document;

/// The file's tables and keys, or nothing when it isn't there or isn't TOML.
pub fn read_table(path: &Path) -> Option<Table> {
    let text = fs::read_to_string(path).ok()?;
    return match text.parse::<Value>() {
        Ok(Value::Table(table)) => Some(table),
        _ => None,
    };
}

/// Writes what changed between `saved` and `live` into the file as it is now, so the keys that
/// weren't touched, like the ones Config doesn't know, stay as they were. A file that's missing or
/// isn't TOML is written whole, and one that can't be read at all is kept as a .bak first.
pub fn save_changes(path: &Path, saved: &Document, live: &Document) -> io::Result<()> {
    let unreadable = path.exists() && fs::read_to_string(path).is_err();
    let table = match read_table(path) {
        Some(mut table) => {
            apply_changes(&mut table, saved.table(), live.table());
            table
        }
        None => live.as_written(),
    };
    let text = toml::to_string_pretty(&Value::Table(table))
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    // the app moves a file it can't read aside, so one it would refuse isn't written
    toml::from_str::<Config>(&text)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if unreadable {
        fs::rename(path, path.with_extension("toml.bak"))?;
    }
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    return fs::write(path, text);
}

fn apply_changes(target: &mut Table, saved: &Table, live: &Table) {
    let kept = live.keys().filter(|key| !saved.contains_key(*key));
    for key in saved.keys().chain(kept) {
        let (old, new) = (saved.get(key), live.get(key));
        if old == new {
            continue;
        }
        match (old, new, target.get_mut(key)) {
            (Some(Value::Table(old)), Some(Value::Table(new)), Some(Value::Table(target))) => {
                apply_changes(target, old, new);
            }
            (Some(Value::Table(old)), Some(Value::Table(new)), None) => {
                let mut section = Table::new();
                apply_changes(&mut section, old, new);
                target.insert(key.clone(), Value::Table(section));
            }
            (Some(Value::Array(old)), Some(Value::Array(new)), Some(Value::Array(target)))
                if old.len() == new.len() && target.len() == new.len() =>
            {
                for index in 0..new.len() {
                    if let (Value::Table(old), Value::Table(new), Value::Table(target)) =
                        (&old[index], &new[index], &mut target[index])
                    {
                        apply_changes(target, old, new);
                    }
                }
            }
            (_, Some(new), _) => {
                target.insert(key.clone(), new.clone());
            }
            (_, None, _) => {
                target.remove(key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use octamedic_config::{FilterConfig, GraphicsBackend, SavedMidiPort};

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

    fn open(path: &Path) -> (Document, Document) {
        let (config, error) = Config::load_from_path(path);
        assert_eq!(error, None);
        let document = Document::new(&config, read_table(path).as_ref());
        return (document.clone(), document);
    }

    #[test]
    fn changing_and_saving_keeps_what_the_settings_screen_doesnt_change() {
        let path = file("round-trip");
        fs::write(&path, FILE).unwrap();
        let (saved, mut live) = open(&path);
        live.set("graphics", Some(Value::String("software".into())));
        live.set("output.mono", Some(Value::Boolean(false)));
        live.set("profiler", Some(Value::Boolean(false)));
        live.set("fullscreen", Some(Value::Boolean(true)));
        live.toggle_filter(1);
        save_changes(&path, &saved, &live).unwrap();

        let (again, error) = Config::load_from_path(&path);
        assert_eq!(error, None);
        assert_eq!(again.graphics, GraphicsBackend::Software);
        assert!(!again.output.mono && !again.profiler && again.fullscreen);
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
        assert!(again.filters[1].enabled);
        assert_eq!(again.filters[1].settings["radius"], 2.0);
        assert_eq!(
            again.video,
            octamedic_core::amiga::clock::VideoStandard::Ntsc
        );

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("theme = 'dark'"), "{text}");
        assert!(text.contains("boost = 2"), "{text}");
    }

    #[test]
    fn an_unknown_key_that_is_changed_is_saved_with_the_rest() {
        let path = file("unknown");
        fs::write(&path, FILE).unwrap();
        let (saved, mut live) = open(&path);
        live.set("theme", Some(Value::String("light".into())));
        live.set("input.boost", Some(Value::Integer(5)));
        save_changes(&path, &saved, &live).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("theme = 'light'"), "{text}");
        assert!(text.contains("boost = 5"), "{text}");
        assert!(text.contains("mono = true"), "{text}");
    }

    #[test]
    fn a_setting_can_be_set_and_taken_out() {
        let path = file("optional");
        fs::write(&path, FILE).unwrap();
        let (saved, mut live) = open(&path);
        live.set("output.device", Some(Value::String("speakers".into())));
        live.set("input.device", None);
        live.set("midi.output", None);
        save_changes(&path, &saved, &live).unwrap();
        let (config, error) = Config::load_from_path(&path);
        assert_eq!(error, None);
        assert_eq!(config.output.device.as_deref(), Some("speakers"));
        assert_eq!(config.input.device, None);
        assert_eq!(config.midi.output, None);
        assert!(config.midi.input.is_some());
    }

    #[test]
    fn a_file_without_the_newer_keys_is_not_given_them() {
        let path = file("old");
        fs::write(&path, "video = \"pal\"\n").unwrap();
        let (saved, mut live) = open(&path);
        live.set("output.mono", Some(Value::Boolean(true)));
        save_changes(&path, &saved, &live).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("mono = true"), "{text}");
        assert!(
            !text.contains("fullscreen") && !text.contains("midi"),
            "{text}"
        );
        assert!(Config::load_from_path(&path).0.output.mono);
    }

    #[test]
    fn saves_a_new_file_the_way_the_app_does() {
        let path = file("new");
        let mut config = Config::default();
        config.input.gain = 4.0;
        let document = Document::new(&config, None);
        save_changes(&path, &document, &document).unwrap();
        assert_eq!(Config::load_from_path(&path).0, config);
        assert!(!fs::read_to_string(&path).unwrap().contains("midi"));
    }

    #[test]
    fn a_file_that_isnt_toml_is_written_over() {
        let path = file("broken");
        fs::write(&path, "not [ toml").unwrap();
        let document = Document::new(&Config::default(), None);
        save_changes(&path, &document, &document).unwrap();
        assert_eq!(Config::load_from_path(&path).0, Config::default());
    }

    #[test]
    fn a_file_that_cant_be_read_is_kept_before_it_is_written_over() {
        let path = file("unreadable");
        fs::write(&path, [0x76, 0xff, 0xfe, 0x0a]).unwrap();
        let document = Document::new(&Config::default(), None);
        save_changes(&path, &document, &document).unwrap();
        assert_eq!(
            fs::read(path.with_extension("toml.bak")).unwrap(),
            [0x76, 0xff, 0xfe, 0x0a]
        );
        assert_eq!(Config::load_from_path(&path).0, Config::default());
    }

    #[test]
    fn a_value_the_app_would_refuse_is_not_written() {
        let path = file("refused");
        fs::write(&path, FILE).unwrap();
        let (saved, mut live) = open(&path);
        live.set("graphics", Some(Value::String("directx".into())));
        assert!(save_changes(&path, &saved, &live).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), FILE);
    }
}
