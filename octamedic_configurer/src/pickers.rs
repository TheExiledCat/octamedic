use octamedic_config::SavedMidiPort;
use octamedic_core::{
    devices::AudioDevice,
    midi::{MidiDevice, find_device},
};
use toml::Value;

pub const DEFAULT_DEVICE_LABEL: &str = "System default";
pub const NO_PORT_LABEL: &str = "None";

#[derive(Clone, Debug, PartialEq)]
pub struct SettingChoice {
    pub label: String,
    /// What the setting gets, or `None` to take it out of the file.
    pub value: Option<Value>,
}

impl SettingChoice {
    pub fn new(label: impl Into<String>, value: Option<Value>) -> Self {
        return Self {
            label: label.into(),
            value,
        };
    }
}

fn not_found(name: &str) -> String {
    return format!("{name} (not found)");
}

pub fn saved_port(value: Option<&Value>) -> Option<SavedMidiPort> {
    return value?.clone().try_into().ok();
}

fn port_value(port: &SavedMidiPort) -> Option<Value> {
    return Value::try_from(port).ok();
}

pub fn audio_label(devices: &[AudioDevice], saved: Option<&str>) -> String {
    return match saved {
        None => DEFAULT_DEVICE_LABEL.to_owned(),
        Some(id) => match devices.iter().find(|device| device.id == id) {
            Some(device) => device.name.clone(),
            None => not_found(id),
        },
    };
}

pub fn device_choices(devices: &[AudioDevice], current: Option<&str>) -> Vec<SettingChoice> {
    let mut choices = vec![SettingChoice::new(DEFAULT_DEVICE_LABEL, None)];
    for device in devices {
        choices.push(SettingChoice::new(
            &device.name,
            Some(Value::String(device.id.clone())),
        ));
    }
    if let Some(id) = current {
        if !devices.iter().any(|device| device.id == id) {
            choices.push(SettingChoice::new(
                not_found(id),
                Some(Value::String(id.to_owned())),
            ));
        }
    }
    return choices;
}

pub fn port_label(devices: &[MidiDevice], saved: Option<&SavedMidiPort>) -> String {
    return match saved {
        None => NO_PORT_LABEL.to_owned(),
        Some(port) => match find_device(devices, &port.id, &port.name) {
            Some(device) => device.name.clone(),
            None => not_found(&port.name),
        },
    };
}

pub fn port_choices(devices: &[MidiDevice], current: Option<&SavedMidiPort>) -> Vec<SettingChoice> {
    let mut choices = vec![SettingChoice::new(NO_PORT_LABEL, None)];
    // the port that's saved keeps its id when it's picked again
    let same = current.and_then(|port| find_device(devices, &port.id, &port.name));
    for device in devices {
        let port = match (same, current) {
            (Some(found), Some(port)) if found.id == device.id => port.clone(),
            _ => SavedMidiPort {
                id: device.id.clone(),
                name: device.stable_name().to_owned(),
            },
        };
        choices.push(SettingChoice::new(&device.name, port_value(&port)));
    }
    if let (None, Some(port)) = (same, current) {
        choices.push(SettingChoice::new(not_found(&port.name), port_value(port)));
    }
    return choices;
}
