use std::{
    fmt,
    sync::mpsc::{self, Receiver},
};

use midir::{MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use wmidi::MidiMessage;

const CLIENT_NAME: &str = "OctaMEDIC";

const LAST_NOTE: u8 = 0x7F;

/// A MIDI port. `id` opens it and `name` is for showing; see [`find_device`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiDevice {
    pub id: String,
    pub name: String,
}

impl MidiDevice {
    /// The name without the ALSA number (`24:0`) that changes with the order of plugging in.
    pub fn stable_name(&self) -> &str {
        return stable_name(&self.name);
    }
}

fn stable_name(name: &str) -> &str {
    let Some((rest, last)) = name.rsplit_once(' ') else {
        return name;
    };
    let is_number = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    return match last.split_once(':') {
        Some((client, port)) if is_number(client) && is_number(port) => rest,
        _ => name,
    };
}

/// The device a saved port is now: the same id and name, or else just the same name.
pub fn find_device<'a>(devices: &'a [MidiDevice], id: &str, name: &str) -> Option<&'a MidiDevice> {
    let same_name = |device: &&MidiDevice| device.stable_name() == name;
    return devices
        .iter()
        .find(|device| device.id == id && device.stable_name() == name)
        .or_else(|| devices.iter().find(same_name));
}

// Windows gives its built-in synthesizer no id, so the name picks it
fn port_key(id: String, name: &str) -> String {
    return if id.is_empty() { name.to_owned() } else { id };
}

/// Every port that can send to this program. Empty when there's no MIDI on the machine.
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
                id: port_key(port.id(), &name),
                name,
            });
        })
        .collect();
}

/// Every port this program can send to. Empty when there's no MIDI on the machine.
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
                id: port_key(port.id(), &name),
                name,
            });
        })
        .collect();
}

/// A note from a keyboard. A note on with no velocity is a note off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiNoteEvent {
    NoteOn { channel: u8, note: u8, velocity: u8 },
    NoteOff { channel: u8, note: u8 },
}

impl MidiNoteEvent {
    /// `None` for messages that aren't notes or don't parse.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        return match MidiMessage::try_from(bytes).ok()? {
            MidiMessage::NoteOn(channel, note, velocity) if u8::from(velocity) > 0 => {
                Some(MidiNoteEvent::NoteOn {
                    channel: channel.index(),
                    note: u8::from(note),
                    velocity: u8::from(velocity),
                })
            }
            MidiMessage::NoteOn(channel, note, _) | MidiMessage::NoteOff(channel, note, _) => {
                Some(MidiNoteEvent::NoteOff {
                    channel: channel.index(),
                    note: u8::from(note),
                })
            }
            _ => None,
        };
    }
}

pub const CLOCK: u8 = 0xF8;

/// The most the MIDI can be moved against the sound, either way.
pub const MAX_OFFSET_MS: i32 = 200;

pub const MIDI_START: u8 = 0xFA;
pub const MIDI_CONTINUE: u8 = 0xFB;
pub const MIDI_STOP: u8 = 0xFC;
pub const SONG_POSITION: u8 = 0xF2;
/// The furthest a song position pointer reaches, in 16ths.
pub const MAX_SONG_POSITION: u32 = 0x3FFF;
/// The controller that silences a channel.
pub const ALL_NOTES_OFF: u8 = 123;
/// One below MIDI's 36, which is OctaMED's C-1. C-3 is middle C, 60.
pub const MIDI_NOTE_BEFORE_C1: u8 = 35;

/// Takes MIDI messages on the audio thread, so `send` must not wait.
pub trait MidiSink: Send {
    fn send(&mut self, bytes: &[u8]);
}

impl MidiSink for mpsc::Sender<Vec<u8>> {
    fn send(&mut self, bytes: &[u8]) {
        let _ = mpsc::Sender::send(self, bytes.to_vec());
    }
}

/// A sink that also copies everything sent, to show it.
pub struct LoggedMidiSink<S> {
    sink: S,
    copies: mpsc::Sender<Vec<u8>>,
}

impl<S: MidiSink> LoggedMidiSink<S> {
    pub fn new(sink: S) -> (Self, Receiver<Vec<u8>>) {
        let (copies, receiver) = mpsc::channel();
        return (Self { sink, copies }, receiver);
    }
}

impl<S: MidiSink> MidiSink for LoggedMidiSink<S> {
    fn send(&mut self, bytes: &[u8]) {
        self.sink.send(bytes);
        // a clock pulse is never shown, so it isn't copied on the audio thread
        if bytes != [CLOCK] {
            let _ = self.copies.send(bytes.to_vec());
        }
    }
}

/// An open output port.
pub struct MidiPortSender {
    connection: MidiOutputConnection,
}

impl MidiPortSender {
    pub fn connect(id: &str) -> Result<Self, MidiError> {
        let midi = MidiOutput::new(CLIENT_NAME)
            .map_err(|error| MidiError::Unavailable(error.to_string()))?;
        let port = midi
            .ports()
            .into_iter()
            .find(|port| {
                let name = midi.port_name(port).unwrap_or_default();
                port_key(port.id(), &name) == id
            })
            .ok_or(MidiError::NoSuchDevice)?;
        let connection = midi
            .connect(&port, "OctaMEDIC output")
            .map_err(|error| MidiError::Refused(error.to_string()))?;
        return Ok(Self { connection });
    }
}

impl MidiSink for MidiPortSender {
    fn send(&mut self, bytes: &[u8]) {
        let _ = self.connection.send(bytes);
    }
}

/// A message in words for the console. `None` for the clock, which would bury everything else.
pub fn describe(direction: &str, bytes: &[u8]) -> Option<String> {
    return match MidiMessage::try_from(bytes) {
        Ok(MidiMessage::TimingClock) => None,
        Ok(message) => Some(format!("MIDI {direction}: {message:?}")),
        Err(_) => {
            let hex: Vec<String> = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
            Some(format!("MIDI {direction}: unknown {}", hex.join(" ")))
        }
    };
}

/// The song position pointer: how many 16ths from the start of the song to carry on from, as far
/// as it reaches.
pub fn song_position(sixteenths: u32) -> [u8; 3] {
    let position = sixteenths.min(MAX_SONG_POSITION);
    return [
        SONG_POSITION,
        (position & 0x7F) as u8,
        (position >> 7) as u8,
    ];
}

/// The OctaMED note for a MIDI one, `None` below C-1.
pub fn octamed_note(midi_note: u8) -> Option<u8> {
    let note = midi_note.checked_sub(MIDI_NOTE_BEFORE_C1)?;
    return (1..=LAST_NOTE).contains(&note).then_some(note);
}

#[derive(Debug, PartialEq, Eq)]
pub enum MidiError {
    Unavailable(String),
    NoSuchDevice,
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

/// Listens to a MIDI input port until dropped.
pub struct MidiPortListener {
    messages: Receiver<Vec<u8>>,
    _connection: MidiInputConnection<()>,
}

impl MidiPortListener {
    pub fn connect(id: &str) -> Result<Self, MidiError> {
        let midi = MidiInput::new(CLIENT_NAME)
            .map_err(|error| MidiError::Unavailable(error.to_string()))?;
        let port = midi
            .ports()
            .into_iter()
            .find(|port| {
                let name = midi.port_name(port).unwrap_or_default();
                port_key(port.id(), &name) == id
            })
            .ok_or(MidiError::NoSuchDevice)?;
        let (sender, messages) = mpsc::channel();
        let connection = midi
            .connect(
                &port,
                "OctaMEDIC input",
                move |_, bytes, _| {
                    let _ = sender.send(bytes.to_vec());
                },
                (),
            )
            .map_err(|error| MidiError::Refused(error.to_string()))?;
        return Ok(Self {
            messages,
            _connection: connection,
        });
    }

    /// The messages that came in since the last call.
    pub fn messages(&self) -> impl Iterator<Item = Vec<u8>> + '_ {
        return self.messages.try_iter();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_but_the_clock_is_described() {
        assert_eq!(describe("in", &[0xF8]), None);
        assert!(describe("in", &[0xFA]).unwrap().contains("Start"));
        assert!(describe("in", &[0xFB]).unwrap().contains("Continue"));
        assert!(describe("in", &[0xFC]).unwrap().contains("Stop"));
        assert!(describe("in", &[0x90, 60, 100]).unwrap().contains("NoteOn"));
        assert!(describe("in", &[0x42]).unwrap().contains("42"));
        assert!(describe("out", &[0xFA]).unwrap().starts_with("MIDI out:"));
    }

    #[test]
    fn a_logged_sink_hands_on_what_it_sends() {
        let (inner, sent) = mpsc::channel::<Vec<u8>>();
        let (mut logged, copies) = LoggedMidiSink::new(inner);
        logged.send(&[0xFA]);
        assert_eq!(sent.try_recv().unwrap(), [0xFA]);
        assert_eq!(copies.try_recv().unwrap(), [0xFA]);
    }

    #[test]
    fn notes_on_and_off() {
        assert_eq!(
            MidiNoteEvent::parse(&[0x90, 60, 100]),
            Some(MidiNoteEvent::NoteOn {
                channel: 0,
                note: 60,
                velocity: 100
            })
        );
        assert_eq!(
            MidiNoteEvent::parse(&[0x83, 72, 0]),
            Some(MidiNoteEvent::NoteOff {
                channel: 3,
                note: 72
            })
        );
    }

    #[test]
    fn a_note_on_with_no_velocity_is_a_note_off() {
        assert_eq!(
            MidiNoteEvent::parse(&[0x95, 48, 0]),
            Some(MidiNoteEvent::NoteOff {
                channel: 5,
                note: 48
            })
        );
    }

    #[test]
    fn what_isnt_a_note_is_left_out() {
        for bytes in [
            &[0xB0, 7, 100][..],
            &[0xE0, 0, 64],
            &[0xFE],
            &[],
            &[0x90, 60],
        ] {
            assert_eq!(MidiNoteEvent::parse(bytes), None, "{bytes:?}");
        }
    }

    #[test]
    fn middle_c_is_c_3() {
        assert_eq!(octamed_note(60), Some(25));
        assert_eq!(octamed_note(36), Some(1));
        assert_eq!(octamed_note(96), Some(61));
        assert_eq!(octamed_note(35), None);
        assert_eq!(octamed_note(0), None);
        assert_eq!(octamed_note(127), Some(92));
    }

    #[test]
    fn alsa_numbers_are_taken_off_names() {
        let device = |name: &str| MidiDevice {
            id: String::new(),
            name: name.to_owned(),
        };
        assert_eq!(
            device("Keyboard:Keyboard MIDI 1 24:0").stable_name(),
            "Keyboard:Keyboard MIDI 1"
        );
        assert_eq!(device("Synth 2").stable_name(), "Synth 2");
        assert_eq!(device("Synth").stable_name(), "Synth");
        assert_eq!(device("Port a:b").stable_name(), "Port a:b");
    }

    #[test]
    fn a_saved_port_is_found_when_its_number_changed() {
        let device = |id: &str, name: &str| MidiDevice {
            id: id.to_owned(),
            name: name.to_owned(),
        };
        let devices = [
            device("20:0", "Synth 20:0"),
            device("24:0", "Keyboard 24:0"),
        ];
        assert_eq!(find_device(&devices, "24:0", "Keyboard"), Some(&devices[1]));
        assert_eq!(find_device(&devices, "32:0", "Keyboard"), Some(&devices[1]));
        assert_eq!(find_device(&devices, "20:0", "Keyboard"), Some(&devices[1]));
        assert_eq!(find_device(&devices, "24:0", "Drum machine"), None);
    }

    #[test]
    fn two_of_the_same_are_told_apart_by_id() {
        let device = |id: &str| MidiDevice {
            id: id.to_owned(),
            name: format!("Pad {id}"),
        };
        let devices = [device("20:0"), device("24:0")];
        assert_eq!(find_device(&devices, "24:0", "Pad"), Some(&devices[1]));
        assert_eq!(find_device(&devices, "20:0", "Pad"), Some(&devices[0]));
    }

    #[test]
    fn a_port_with_no_id_is_picked_by_its_name() {
        assert_eq!(port_key("24:0".to_owned(), "Keyboard"), "24:0");
        assert_eq!(
            port_key(String::new(), "Wavetable Synth"),
            "Wavetable Synth"
        );
    }

    #[test]
    fn listing_never_fails() {
        let inputs = input_devices();
        let outputs = output_devices();
        for device in inputs.iter().chain(&outputs) {
            assert!(!device.id.is_empty());
        }
    }

    #[test]
    fn a_song_position_is_in_two_7_bit_halves_low_first() {
        assert_eq!(song_position(0), [SONG_POSITION, 0, 0]);
        assert_eq!(song_position(130), [SONG_POSITION, 2, 1]);
        assert_eq!(
            song_position(MAX_SONG_POSITION),
            [SONG_POSITION, 0x7F, 0x7F]
        );
        // past the furthest it reaches
        assert_eq!(song_position(100_000), [SONG_POSITION, 0x7F, 0x7F]);
    }

    #[test]
    fn a_port_that_isnt_there_wont_open() {
        let error = MidiPortListener::connect("no such port").err();
        assert!(error.is_some());
    }
}
