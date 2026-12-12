use octamedic_config::SavedMidiPort;
use octamedic_core::midi::{MAX_OFFSET_MS, MidiDevice, find_device, input_devices, output_devices};
use rustuition::gadgets::dialog::{Dropdown, Label, NumberField};

use crate::{
    app::{
        audio_devices::{WIDTH, shortened},
        state::AppState,
    },
    framework::{event::Event, widgets::Dialog},
};

// first in the list, before the ports: there's no default MIDI port to fall back to
const NO_DEVICE: &str = "None";

/// Which MIDI ports to listen to and send to, and how far the MIDI is moved against the sound.
/// MIDI ACTIVE and INPUT turn the ports on, this only says which ones. Everything takes effect as
/// it's changed.
pub fn open_dialog(state: &mut AppState) {
    let dialog = config_dialog(state, input_devices(), output_devices());
    state.open_dialog(dialog);
}

fn config_dialog(state: &AppState, inputs: Vec<MidiDevice>, outputs: Vec<MidiDevice>) -> Dialog {
    let input_chosen = chosen_index(&inputs, state.midi_input_device());
    let output_chosen = chosen_index(&outputs, state.midi_output_device());
    // no Cancel: what's picked takes effect straight away, so there's nothing to take back
    let mut dialog = Dialog::new("MIDI").width(WIDTH).submit_button("OK");
    let input = dialog.add_field(device_dropdown("Input:", &inputs, input_chosen));
    if inputs.is_empty() {
        dialog = dialog.with(Label::new("No MIDI input found."));
    }
    let output = dialog.add_field(device_dropdown("Output:", &outputs, output_chosen));
    if outputs.is_empty() {
        dialog = dialog.with(Label::new("No MIDI output found."));
    }
    let limit = MAX_OFFSET_MS as f32;
    let offset_field =
        NumberField::new("Offset (ms):", -limit, limit, 1.0).value(state.midi_offset() as f32);
    let offset = dialog.add_field(offset_field);
    // what the fields showed last, so only what was changed is applied. A port that's missing
    // from the list shows as none, and isn't forgotten until another is picked
    let mut shown = MidiDialogPicks {
        input: input_chosen,
        output: output_chosen,
        offset: state.midi_offset(),
    };
    return dialog.on_change(move |state, fields| {
        let picks = MidiDialogPicks {
            input: fields.get(input),
            output: fields.get(output),
            offset: fields.get(offset).round() as i32,
        };
        apply(state, &inputs, &outputs, picks, &mut shown);
    });
}

/// What the dialog's fields have picked: the position in each list, with none first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct MidiDialogPicks {
    input: usize,
    output: usize,
    offset: i32,
}

fn apply(
    state: &mut AppState,
    inputs: &[MidiDevice],
    outputs: &[MidiDevice],
    picks: MidiDialogPicks,
    shown: &mut MidiDialogPicks,
) {
    if picks.input != shown.input {
        state.set_midi_input_device(picked_port(inputs, picks.input));
    }
    if picks.output != shown.output {
        state.set_midi_output_device(picked_port(outputs, picks.output));
    }
    if picks.offset != shown.offset {
        state.set_midi_offset(picks.offset);
    }
    *shown = picks;
}

fn device_dropdown(
    label: &str,
    devices: &[MidiDevice],
    chosen: usize,
) -> Dropdown<AppState, Event> {
    let names: Vec<String> = [NO_DEVICE]
        .into_iter()
        .chain(devices.iter().map(|device| device.name.as_str()))
        .map(shortened)
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    return Dropdown::new(label, &names).chosen(chosen);
}

// a port that's gone shows as none
fn chosen_index(devices: &[MidiDevice], saved: Option<&SavedMidiPort>) -> usize {
    return saved
        .and_then(|saved| find_device(devices, &saved.id, &saved.name))
        .and_then(|found| devices.iter().position(|device| device == found))
        .map_or(0, |index| index + 1);
}

fn picked_port(devices: &[MidiDevice], picked: usize) -> Option<SavedMidiPort> {
    let device = picked.checked_sub(1).and_then(|index| devices.get(index))?;
    return Some(SavedMidiPort {
        id: device.id.clone(),
        name: device.stable_name().to_owned(),
    });
}

#[cfg(test)]
mod tests {
    use octamedic_core::{data::project::OctamedicProject, engine::handle::EngineHandle};
    use rustuition::gadget::Gadget;

    use super::*;
    use crate::framework::keys::{KeyCode, KeyMods};

    fn devices() -> Vec<MidiDevice> {
        return ["Keyboard", "Synth"]
            .map(|name| MidiDevice {
                id: name.to_lowercase(),
                name: name.to_owned(),
            })
            .to_vec();
    }

    fn port(name: &str) -> SavedMidiPort {
        return SavedMidiPort {
            id: name.to_lowercase(),
            name: name.to_owned(),
        };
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
        assert_eq!(chosen_index(&devices, Some(&port("Synth"))), 2);
        assert_eq!(chosen_index(&devices, Some(&port("Unplugged"))), 0);
        assert_eq!(picked_port(&devices, 0), None);
        assert_eq!(picked_port(&devices, 1), Some(port("Keyboard")));
        assert_eq!(picked_port(&devices, 3), None);
    }

    #[test]
    fn a_port_whose_number_changed_still_shows() {
        let devices = [MidiDevice {
            id: "32:0".to_owned(),
            name: "Keyboard 32:0".to_owned(),
        }];
        let saved = SavedMidiPort {
            id: "24:0".to_owned(),
            name: "Keyboard".to_owned(),
        };
        assert_eq!(chosen_index(&devices, Some(&saved)), 1);
        // and what's picked is saved without the number
        let picked = picked_port(&devices, 1).unwrap();
        assert_eq!(
            (picked.id.as_str(), picked.name.as_str()),
            ("32:0", "Keyboard")
        );
    }

    fn both(state: &AppState) -> Dialog {
        return config_dialog(state, devices(), devices());
    }

    // the dialog's first update runs its change handler, like opening it does
    fn open(state: &mut AppState) -> Dialog {
        let mut dialog = both(state);
        dialog.update(state);
        return dialog;
    }

    #[test]
    fn opening_it_changes_nothing() {
        let mut state = state();
        state.set_midi_offset(-12);
        state.config_mut().midi.input = Some(port("Unplugged"));
        state.config_mut().midi.output = Some(port("Gone"));
        let dialog = open(&mut state);
        assert!(!dialog.is_closed());
        // a port that's missing from the list stays
        assert_eq!(state.midi_input_device(), Some(&port("Unplugged")));
        assert_eq!(state.midi_output_device(), Some(&port("Gone")));
        assert_eq!(state.midi_offset(), -12);
    }

    #[test]
    fn there_is_no_cancel_and_ok_just_closes() {
        let mut state = state();
        let mut dialog = open(&mut state);
        submit(&mut dialog, &mut state);
        assert!(dialog.is_closed());
        assert!(!state.config_changed());
    }

    #[test]
    fn what_is_picked_takes_effect_at_once() {
        let mut state = state();
        let (inputs, outputs) = (devices(), devices());
        let mut shown = MidiDialogPicks {
            input: 0,
            output: 0,
            offset: 0,
        };
        let picks = MidiDialogPicks {
            input: 2,
            output: 1,
            offset: -30,
        };
        apply(&mut state, &inputs, &outputs, picks, &mut shown);
        assert_eq!(state.midi_input_device(), Some(&port("Synth")));
        assert_eq!(state.midi_output_device(), Some(&port("Keyboard")));
        assert_eq!(state.midi_offset(), -30);
        assert_eq!(shown, picks);
        // one field changing leaves the others as they are
        let picks = MidiDialogPicks { output: 0, ..picks };
        apply(&mut state, &inputs, &outputs, picks, &mut shown);
        assert_eq!(state.midi_input_device(), Some(&port("Synth")));
        assert_eq!(state.midi_output_device(), None);
        assert_eq!(state.midi_offset(), -30);
    }

    #[test]
    fn the_output_is_only_saved() {
        let mut state = state();
        state.set_midi_output_device(Some(port("Synth")));
        assert!(state.config_changed());
        assert_eq!(state.midi_output_device(), Some(&port("Synth")));
        state.set_midi_output_device(None);
        assert_eq!(state.midi_output_device(), None);
    }

    #[test]
    fn the_switches_are_off_until_they_are_turned_on() {
        let mut state = state();
        assert!(!state.midi_active() && !state.midi_note_input());
        // a port that isn't there isn't tried while the switches are off
        state.set_midi_input_device(Some(port("No such port")));
        assert!(state.notification.is_none());
        state.set_midi_active(true);
        assert!(state.notification.is_none());
        state.set_midi_note_input(true);
        assert!(
            state
                .notification
                .as_deref()
                .unwrap()
                .starts_with("MIDI input:")
        );
        assert!(!state.midi_input_active());
        assert_eq!(state.midi_input_device(), Some(&port("No such port")));
    }

    #[test]
    fn the_switches_are_for_the_session_and_not_saved() {
        let mut state = state();
        state.set_midi_active(true);
        state.set_midi_note_input(true);
        assert!(state.midi_active() && state.midi_note_input());
        assert!(!state.config_changed());
        state.set_midi_active(false);
        assert!(!state.midi_active() && state.midi_note_input());
        assert!(!state.config_changed());
    }
}
