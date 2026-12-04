use std::{
    fmt,
    sync::mpsc::{self, Receiver},
};

use midir::{MidiInput, MidiInputConnection, MidiOutput};
use wmidi::MidiMessage;

// what other programs see this one as
const CLIENT_NAME: &str = "OctaMEDIC";

// OctaMED's C-1 is the note 1, and C-3 is middle C, which is MIDI's note 60
const MIDI_NOTE_BEFORE_C1: u8 = 35;
const LAST_NOTE: u8 = 0x7F;

/// A MIDI port to play to or listen to. `id` picks it and stays the same between runs, `name` is
/// for showing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiDevice {
    pub id: String,
    pub name: String,
}

/// Every port a keyboard or a synth can send to this program from. Empty when there's no MIDI
/// to ask, like on a machine without ALSA's sequencer.
pub fn input_devices() -> Vec<MidiDevice> {
    let Ok(midi) = MidiInput::new(CLIENT_NAME) else {
        return Vec::new();
    };
    return midi
        .ports()
        .iter()
        .filter_map(|port| {
            let name = midi.port_name(port).ok()?;
            return Some(MidiDevice {
                id: port.id(),
                name,
            });
        })
        .collect();
}

/// Every port this program can send to.
pub fn output_devices() -> Vec<MidiDevice> {
    let Ok(midi) = MidiOutput::new(CLIENT_NAME) else {
        return Vec::new();
    };
    return midi
        .ports()
        .iter()
        .filter_map(|port| {
            let name = midi.port_name(port).ok()?;
            return Some(MidiDevice {
                id: port.id(),
                name,
            });
        })
        .collect();
}

/// What a keyboard says that matters here. A note on with no velocity is a note off, as MIDI
/// has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiEvent {
    NoteOn { channel: u8, note: u8, velocity: u8 },
    NoteOff { channel: u8, note: u8 },
}

impl MidiEvent {
    /// The event in a message, `None` for the ones that aren't notes or that don't parse.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        return match MidiMessage::try_from(bytes).ok()? {
            MidiMessage::NoteOn(channel, note, velocity) if u8::from(velocity) > 0 => {
                Some(MidiEvent::NoteOn {
                    channel: channel.index(),
                    note: u8::from(note),
                    velocity: u8::from(velocity),
                })
            }
            MidiMessage::NoteOn(channel, note, _) | MidiMessage::NoteOff(channel, note, _) => {
                Some(MidiEvent::NoteOff {
                    channel: channel.index(),
                    note: u8::from(note),
                })
            }
            _ => None,
        };
    }
}

/// The OctaMED note for a MIDI one: 36, the C two octaves under middle C, is C-1. `None` for
/// the ones under it.
pub fn octamed_note(midi_note: u8) -> Option<u8> {
    let note = midi_note.checked_sub(MIDI_NOTE_BEFORE_C1)?;
    return (1..=LAST_NOTE).contains(&note).then_some(note);
}

#[derive(Debug, PartialEq, Eq)]
pub enum MidiError {
    /// There's no MIDI to ask on this machine.
    Unavailable(String),
    /// The port isn't there any more.
    NoSuchDevice,
    /// The port is there but wouldn't open.
    Refused(String),
}

impl fmt::Display for MidiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        return match self {
            MidiError::Unavailable(reason) => write!(f, "no MIDI here: {reason}"),
            MidiError::NoSuchDevice => write!(f, "that MIDI device isn't there"),
            MidiError::Refused(reason) => write!(f, "the MIDI device wouldn't open: {reason}"),
        };
    }
}

impl std::error::Error for MidiError {}

/// Listens to a MIDI input port until it's dropped. What comes in waits to be read with `events`.
pub struct MidiListener {
    events: Receiver<MidiEvent>,
    // closes the port when it's dropped
    _connection: MidiInputConnection<()>,
}

impl MidiListener {
    /// Starts listening to the port with this `id`, from [`input_devices`].
    pub fn connect(id: &str) -> Result<Self, MidiError> {
        let midi = MidiInput::new(CLIENT_NAME)
            .map_err(|error| MidiError::Unavailable(error.to_string()))?;
        let port = midi.find_port_by_id(id).ok_or(MidiError::NoSuchDevice)?;
        let (sender, events) = mpsc::channel();
        let connection = midi
            .connect(
                &port,
                "OctaMEDIC input",
                move |_, bytes, _| {
                    if let Some(event) = MidiEvent::parse(bytes) {
                        // the other end is gone if the listener is, and it's closing too
                        let _ = sender.send(event);
                    }
                },
                (),
            )
            .map_err(|error| MidiError::Refused(error.to_string()))?;
        return Ok(Self {
            events,
            _connection: connection,
        });
    }

    /// Everything that came in since the last time.
    pub fn events(&self) -> impl Iterator<Item = MidiEvent> + '_ {
        return self.events.try_iter();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_on_and_off() {
        // channel 1 is 0, note 60 at velocity 100
        assert_eq!(
            MidiEvent::parse(&[0x90, 60, 100]),
            Some(MidiEvent::NoteOn {
                channel: 0,
                note: 60,
                velocity: 100
            })
        );
        assert_eq!(
            MidiEvent::parse(&[0x83, 72, 0]),
            Some(MidiEvent::NoteOff {
                channel: 3,
                note: 72
            })
        );
    }

    #[test]
    fn a_note_on_with_no_velocity_is_a_note_off() {
        assert_eq!(
            MidiEvent::parse(&[0x95, 48, 0]),
            Some(MidiEvent::NoteOff {
                channel: 5,
                note: 48
            })
        );
    }

    #[test]
    fn what_isnt_a_note_is_left_out() {
        // control change, pitch bend, active sensing, and nothing at all or half a message
        for bytes in [
            &[0xB0, 7, 100][..],
            &[0xE0, 0, 64],
            &[0xFE],
            &[],
            &[0x90, 60],
        ] {
            assert_eq!(MidiEvent::parse(bytes), None, "{bytes:?}");
        }
    }

    #[test]
    fn middle_c_is_c_3() {
        assert_eq!(octamed_note(60), Some(25));
        // a 61 key keyboard, C2 to C7, is C-1 to C-6
        assert_eq!(octamed_note(36), Some(1));
        assert_eq!(octamed_note(96), Some(61));
        assert_eq!(octamed_note(35), None);
        assert_eq!(octamed_note(0), None);
        assert_eq!(octamed_note(127), Some(92));
    }

    #[test]
    fn listing_never_fails() {
        // there may be no MIDI here, or any ports, so it's only that it comes back
        let inputs = input_devices();
        let outputs = output_devices();
        for device in inputs.iter().chain(&outputs) {
            assert!(!device.id.is_empty());
        }
    }

    #[test]
    fn a_port_that_isnt_there_wont_open() {
        let error = MidiListener::connect("no such port").err();
        assert!(error.is_some());
    }
}
