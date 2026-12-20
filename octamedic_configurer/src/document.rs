use octamedic_config::{Config, OMITTED_WHEN_UNSET};
use toml::{Value, value::Table};

/// The screen filters have their own section, so they aren't listed with the plain settings.
const FILTERS: &str = "filters";

/// The settings as they are being edited: the live `Config` as it serializes, plus the keys from
/// the file that `Config` has no field for.
///
/// Its settings are listed in the order `Config` serializes them: the plain top level keys, then
/// each section with its keys together. The keys `Config` leaves out while they're unset come first
/// in their section, where `Config` declares them, so a row doesn't move when it's set.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    table: Table,
}

impl Document {
    pub fn new(config: &Config, file: Option<&Table>) -> Self {
        let table = match Value::try_from(config) {
            Ok(Value::Table(table)) => table,
            _ => unreachable!("Config always serializes to a table"),
        };
        let mut document = Self { table };
        for (key, value) in OMITTED_WHEN_UNSET {
            if let (Some(section), _) = split(key) {
                document
                    .table
                    .entry(section)
                    .or_insert_with(|| Value::Table(Table::new()));
            }
            if document.get(key).is_none() {
                document.set(key, value.clone());
            }
        }
        if let Some(file) = file {
            document.add_unknown(file);
        }
        return document;
    }

    // one section deep, like the file Config writes, so a port's own table stays what it was
    fn add_unknown(&mut self, file: &Table) {
        for (name, value) in file {
            match (self.table.get_mut(name), value) {
                (Some(Value::Table(section)), Value::Table(from_file)) => {
                    for (key, value) in from_file {
                        if !section.contains_key(key) {
                            section.insert(key.clone(), value.clone());
                        }
                    }
                }
                (Some(_), _) => {}
                (None, _) => {
                    self.table.insert(name.clone(), value.clone());
                }
            }
        }
    }

    pub(crate) fn table(&self) -> &Table {
        return &self.table;
    }

    /// What `Config` would write: without the unset settings that are still unset.
    pub(crate) fn as_written(&self) -> Table {
        let mut table = self.table.clone();
        for (key, unset) in OMITTED_WHEN_UNSET {
            if self.get(key) == unset.as_ref() {
                remove(&mut table, key);
            }
        }
        let empty: Vec<String> = table
            .iter()
            .filter(|(_, value)| value.as_table().is_some_and(Table::is_empty))
            .map(|(name, _)| name.clone())
            .collect();
        for name in empty {
            table.remove(&name);
        }
        return table;
    }

    /// The keys of the settings to list, like `graphics` and `output.preview_gain`.
    pub fn keys(&self) -> Vec<String> {
        let unset: Vec<&str> = OMITTED_WHEN_UNSET.iter().map(|(key, _)| *key).collect();
        let mut keys = listed(None, &self.table, &unset);
        for (name, value) in &self.table {
            if let Value::Table(section) = value {
                keys.extend(listed(Some(name), section, &unset));
            }
        }
        return keys;
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        let (section, name) = split(key);
        let table = match section {
            Some(section) => self.table.get(section)?.as_table()?,
            None => &self.table,
        };
        return table.get(name);
    }

    /// Sets a setting, or takes it out of the file for `None`.
    pub fn set(&mut self, key: &str, value: Option<Value>) {
        let (section, name) = split(key);
        let table = match section {
            Some(section) => match self.table.get_mut(section).and_then(Value::as_table_mut) {
                Some(table) => table,
                None => return,
            },
            None => &mut self.table,
        };
        match value {
            Some(value) => {
                table.insert(name.to_owned(), value);
            }
            None => {
                table.remove(name);
            }
        }
    }

    pub fn filter_count(&self) -> usize {
        return self.filters().len();
    }

    /// A filter's kind and whether it's on.
    pub fn filter(&self, index: usize) -> Option<(&str, bool)> {
        let filter = self.filters().get(index)?.as_table()?;
        let kind = filter.get("kind")?.as_str()?;
        let enabled = filter
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        return Some((kind, enabled));
    }

    pub fn toggle_filter(&mut self, index: usize) {
        let Some((_, enabled)) = self.filter(index) else {
            return;
        };
        let Some(Value::Array(filters)) = self.table.get_mut(FILTERS) else {
            return;
        };
        if let Some(Value::Table(filter)) = filters.get_mut(index) {
            filter.insert("enabled".to_owned(), Value::Boolean(!enabled));
        }
    }

    fn filters(&self) -> &[Value] {
        return match self.table.get(FILTERS) {
            Some(Value::Array(filters)) => filters,
            _ => &[],
        };
    }
}

fn split(key: &str) -> (Option<&str>, &str) {
    return match key.split_once('.') {
        Some((section, name)) => (Some(section), name),
        None => (None, key),
    };
}

fn remove(table: &mut Table, key: &str) {
    match split(key) {
        (Some(section), name) => {
            if let Some(Value::Table(section)) = table.get_mut(section) {
                section.remove(name);
            }
        }
        (None, name) => {
            table.remove(name);
        }
    }
}

// the unset keys first, then the rest of the table in its own order
fn listed(section: Option<&str>, table: &Table, unset: &[&str]) -> Vec<String> {
    let mut keys: Vec<String> = unset
        .iter()
        .filter(|key| split(key).0 == section)
        .map(|key| key.to_string())
        .collect();
    for (name, value) in table {
        let key = match section {
            Some(section) => format!("{section}.{name}"),
            None => name.clone(),
        };
        let own_section = section.is_none() && (value.is_table() || name == FILTERS);
        if !own_section && !keys.contains(&key) {
            keys.push(key);
        }
    }
    return keys;
}

#[cfg(test)]
mod tests {
    use octamedic_config::{
        FilterConfig, GraphicsBackend, MidiConfig, NO_DESCRIPTION, SavedMidiPort, describe_setting,
    };

    use super::*;

    const DEFAULT_KEYS: [&str; 15] = [
        "video",
        "graphics",
        "profiler",
        "check_updates",
        "fullscreen",
        "input.device",
        "input.channel",
        "input.hear",
        "input.gain",
        "output.device",
        "output.mono",
        "output.preview_gain",
        "midi.offset_ms",
        "midi.input",
        "midi.output",
    ];

    fn everything_set() -> Config {
        let mut config = Config::default();
        config.graphics = GraphicsBackend::Gl;
        config.input.device = Some("mic".into());
        config.output.device = Some("speakers".into());
        config.midi = MidiConfig {
            offset_ms: 5,
            input: Some(SavedMidiPort {
                id: "1:0".into(),
                name: "Keys".into(),
            }),
            output: Some(SavedMidiPort {
                id: "2:0".into(),
                name: "Synth".into(),
            }),
        };
        config.filters.push(FilterConfig {
            kind: "noise".into(),
            enabled: true,
            settings: Default::default(),
        });
        return config;
    }

    fn table(text: &str) -> Table {
        return text.parse::<Value>().unwrap().try_into().unwrap();
    }

    #[test]
    fn the_settings_are_listed_in_the_order_config_serializes() {
        let document = Document::new(&Config::default(), None);
        assert_eq!(document.keys(), DEFAULT_KEYS);
    }

    #[test]
    fn the_order_doesnt_change_when_an_unset_setting_gets_a_value() {
        let before = Document::new(&Config::default(), None).keys();
        let filled = Document::new(&everything_set(), None);
        assert_eq!(filled.keys(), before);
    }

    #[test]
    fn every_setting_config_writes_is_listed_and_described() {
        // a field that Config leaves out when unset has to be in OMITTED_WHEN_UNSET to be listed
        let default = Document::new(&Config::default(), None).keys();
        let mut full = Document::new(&everything_set(), None).keys();
        full.sort();
        let mut sorted = default.clone();
        sorted.sort();
        assert_eq!(full, sorted);
        for key in default {
            assert_ne!(describe_setting(&key).text, NO_DESCRIPTION, "{key}");
        }
    }

    #[test]
    fn a_key_added_to_the_serialized_table_is_listed() {
        let mut document = Document::new(&Config::default(), None);
        document
            .table
            .insert("pixel_size".to_owned(), Value::Integer(2));
        document
            .table
            .get_mut("output")
            .and_then(Value::as_table_mut)
            .unwrap()
            .insert("latency".to_owned(), Value::Float(0.5));
        let keys = document.keys();
        assert_eq!(keys[5], "pixel_size");
        assert!(keys.contains(&"output.latency".to_owned()));
    }

    #[test]
    fn keys_the_file_has_and_config_doesnt_are_listed_after_the_known_ones() {
        let file = table("theme = \"dark\"\n[input]\nboost = 2\n[look]\nsize = 3\n");
        let document = Document::new(&Config::default(), Some(&file));
        let keys = document.keys();
        assert_eq!(keys[4], "fullscreen");
        assert_eq!(keys[5], "theme");
        assert_eq!(keys.iter().position(|k| k == "input.boost"), Some(10));
        assert_eq!(&keys[keys.len() - 2..], ["midi.output", "look.size"]);
        assert_eq!(document.get("theme"), Some(&Value::String("dark".into())));
        assert_eq!(document.get("input.boost"), Some(&Value::Integer(2)));
    }

    #[test]
    fn what_config_knows_wins_over_the_file() {
        let file = table("video = \"ntsc\"\n[input]\ngain = 3.0\n");
        let document = Document::new(&Config::default(), Some(&file));
        assert_eq!(document.get("video"), Some(&Value::String("pal".into())));
        assert_eq!(document.get("input.gain"), Some(&Value::Float(0.0)));
    }

    #[test]
    fn the_screen_filters_are_not_plain_settings() {
        let document = Document::new(&everything_set(), None);
        assert!(!document.keys().iter().any(|key| key.contains("filters")));
        assert_eq!(document.filter_count(), 1);
        assert_eq!(document.filter(0), Some(("noise", true)));
    }

    #[test]
    fn toggling_a_filter_flips_only_it() {
        let mut config = everything_set();
        config.filters.push(config.filters[0].clone());
        let mut document = Document::new(&config, None);
        document.toggle_filter(1);
        assert_eq!(document.filter(0), Some(("noise", true)));
        assert_eq!(document.filter(1), Some(("noise", false)));
        document.toggle_filter(7);
    }

    #[test]
    fn written_leaves_out_what_config_leaves_out() {
        let document = Document::new(&Config::default(), None);
        let written = document.as_written();
        assert_eq!(
            Value::Table(written),
            Value::try_from(Config::default()).unwrap()
        );
    }
}
