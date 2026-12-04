use octamedic_core::midi::{MidiDevice, input_devices, output_devices};
use rustuition::gadgets::dialog::{Dropdown, Label};

use crate::{
    app::{
        audio_devices::{WIDTH, shortened},
        state::AppState,
    },
    framework::{event::Event, widgets::Dialog},
};

// first in the list, before the ports: there's no default MIDI port to fall back to
const NO_DEVICE: &str = "None";

/// Which MIDI port a keyboard plays notes into the editor from. OctaMED had the Amiga's MIDI
/// ports and nothing to pick.
pub fn open_input_dialog(state: &mut AppState) {
    let dialog = input_dialog(state, input_devices());
    state.open_dialog(dialog);
}

/// Which MIDI port to send to. Nothing is sent yet, so picking one only saves it.
pub fn open_output_dialog(state: &mut AppState) {
    let dialog = output_dialog(state, output_devices());
    state.open_dialog(dialog);
}

fn input_dialog(state: &AppState, devices: Vec<MidiDevice>) -> Dialog {
    let chosen = chosen_index(&devices, state.midi_input_device());
    let mut dialog = devices_dialog("MIDI input", &devices, "No MIDI input found.");
    let device = dialog.add_field(device_dropdown(&devices, chosen));
    return dialog.on_submit(move |state, result| {
        let picked = *result.get(device);
        // left alone, a port that's missing from the list stays, and one that's there but isn't
        // being listened to, because it came after the start, gets tried again
        if picked != chosen || (picked != 0 && !state.midi_input_active()) {
            state.set_midi_input_device(picked_id(&devices, picked));
        }
    });
}

fn output_dialog(state: &AppState, devices: Vec<MidiDevice>) -> Dialog {
    let chosen = chosen_index(&devices, state.midi_output_device());
    let mut dialog = devices_dialog("MIDI output", &devices, "No MIDI output found.");
    let device = dialog.add_field(device_dropdown(&devices, chosen));
    return dialog.on_submit(move |state, result| {
        let picked = *result.get(device);
        if picked != chosen {
            state.set_midi_output_device(picked_id(&devices, picked));
        }
    });
}

fn devices_dialog(title: &str, devices: &[MidiDevice], none_found: &str) -> Dialog {
    let mut dialog = Dialog::new(title)
        .width(WIDTH)
        .submit_button("OK")
        .cancel_button("Cancel");
    if devices.is_empty() {
        dialog = dialog.with(Label::new(none_found));
    }
    return dialog;
}

fn device_dropdown(devices: &[MidiDevice], chosen: usize) -> Dropdown<AppState, Event> {
    let names: Vec<String> = [NO_DEVICE]
        .into_iter()
        .chain(devices.iter().map(|device| device.name.as_str()))
        .map(shortened)
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    return Dropdown::new("Port:", &names).chosen(chosen);
}

// a port that's gone shows as none
fn chosen_index(devices: &[MidiDevice], saved: Option<&str>) -> usize {
    return saved
        .and_then(|id| devices.iter().position(|device| device.id == id))
        .map_or(0, |index| index + 1);
}

fn picked_id(devices: &[MidiDevice], picked: usize) -> Option<String> {
    return picked
        .checked_sub(1)
        .and_then(|index| devices.get(index))
        .map(|device| device.id.clone());
}

#[cfg(test)]
mod tests {
    use ggez::input::keyboard::{KeyCode, KeyMods};
    use octamedic_core::{data::project::OctamedicProject, engine::handle::EngineHandle};
    use rustuition::gadget::Gadget;

    use super::*;

    fn devices() -> Vec<MidiDevice> {
        return ["Keyboard", "Synth"]
            .map(|name| MidiDevice {
                id: name.to_lowercase(),
                name: name.to_owned(),
            })
            .to_vec();
    }

    fn state() -> AppState {
        return AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
    }

    fn submit(dialog: &mut Dialog, state: &mut AppState) {
        let enter = Event::Key {
            key: KeyCode::Return,
            mods: KeyMods::NONE,
            repeat: false,
        };
        dialog.handle_event(state, &enter);
    }

    #[test]
    fn none_comes_before_the_ports() {
        let devices = devices();
        assert_eq!(chosen_index(&devices, None), 0);
        assert_eq!(chosen_index(&devices, Some("synth")), 2);
        assert_eq!(chosen_index(&devices, Some("unplugged")), 0);
        assert_eq!(picked_id(&devices, 0), None);
        assert_eq!(picked_id(&devices, 1), Some("keyboard".to_owned()));
        assert_eq!(picked_id(&devices, 3), None);
    }

    #[test]
    fn ok_with_nothing_picked_leaves_it_at_none() {
        let mut state = state();
        let mut dialog = input_dialog(&state, devices());
        submit(&mut dialog, &mut state);
        assert!(dialog.is_closed());
        assert_eq!(state.midi_input_device(), None);
        assert!(!state.midi_input_active());
    }

    #[test]
    fn a_port_that_is_missing_stays_when_left_alone() {
        let mut state = state();
        state.config_mut().midi.input = Some("unplugged".to_owned());
        state.config_mut().midi.output = Some("gone".to_owned());
        let mut dialog = input_dialog(&state, devices());
        submit(&mut dialog, &mut state);
        assert!(dialog.is_closed());
        assert_eq!(state.midi_input_device(), Some("unplugged"));
        let mut dialog = output_dialog(&state, devices());
        submit(&mut dialog, &mut state);
        assert_eq!(state.midi_output_device(), Some("gone"));
    }

    #[test]
    fn the_output_is_only_saved() {
        let mut state = state();
        state.set_midi_output_device(Some("synth".to_owned()));
        assert!(state.config_changed());
        assert_eq!(state.midi_output_device(), Some("synth"));
        state.set_midi_output_device(None);
        assert_eq!(state.midi_output_device(), None);
    }

    #[test]
    fn an_input_that_wont_open_says_so_and_stays_saved() {
        let mut state = state();
        state.set_midi_input_device(Some("no such port".to_owned()));
        assert_eq!(state.midi_input_device(), Some("no such port"));
        assert!(!state.midi_input_active());
        assert!(
            state
                .notification
                .as_deref()
                .unwrap()
                .starts_with("MIDI input:")
        );
    }
}
