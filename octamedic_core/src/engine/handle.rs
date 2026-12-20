use std::{
    fmt::Display,
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicU32, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
};

use cpal::{
    Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};

use super::engine::{OctamedicEngine, PlayMode};
use crate::{
    amiga::{
        clock::AmigaClock,
        paula::{PlayerMode, Scopes},
    },
    data::{
        instrument::{InstrumentId, OctamedicInstrument, OctamedicSample},
        note::OctamedicNote,
        pattern::{MAX_TRACKS, OctamedicPattern, PatternId},
        song::OctamedicSong,
        tempo::OctamedicTempo,
    },
    midi::MidiSink,
    passthrough::{Listener, Passthrough},
};

pub enum EngineCommand {
    /// Where MIDI goes, or nowhere with `None`.
    SetMidiOutput(Option<Box<dyn MidiSink>>),
    /// Moves the MIDI against the sound by this many milliseconds. Positive sends it later,
    /// negative earlier, which holds the sound back instead.
    SetMidiOffset(i32),
    /// Sends the MIDI clock, and start, continue and stop with the song position.
    SetSendSync(bool),
    /// Follows the MIDI clock coming in. Nothing reads it yet.
    SetExtSync(bool),
    PlayPattern {
        pattern: PatternId,
        row: usize,
        looping: bool,
    },
    PlaySong {
        sequence_start: usize,
        row: usize,
        looping: bool,
    },
    /// Moves playback to another row without cutting off what's sounding. Does nothing
    /// while stopped.
    Jump {
        sequence_index: usize,
        pattern: PatternId,
        row: usize,
    },
    /// Swaps the block under the playhead and carries on: same row, same tick, nothing
    /// retriggered. Does nothing while stopped.
    SwitchBlock {
        sequence_index: usize,
        pattern: PatternId,
    },
    Stop,
    SetPattern {
        id: PatternId,
        pattern: Arc<OctamedicPattern>,
    },
    SetSequence {
        sequence: Vec<PatternId>,
    },
    QueueSequenceIndex(Option<usize>),
    SetInstrument {
        id: InstrumentId,
        instrument: Option<OctamedicInstrument>,
    },
    SetTempo(OctamedicTempo),
    SetMachine(AmigaClock),
    SetFilter(bool),
    SetStSlides(bool),
    SetPlayerMode(PlayerMode),
    /// Whether volume commands are read as hex rather than two decimal digits.
    SetVolumesHex(bool),
    SetTrackVolume {
        track: usize,
        volume: u8,
    },
    SetMasterVolume(u8),
    SetOutputVolume(u8),
    SetPreviewVolume(u8),
    /// Mixes the left and right sides together, for one speaker.
    SetMono(bool),
    SetGlobalTranspose(i8),
    SetTrackMuted {
        track: usize,
        muted: bool,
    },
    PlayNote {
        track: usize,
        note: OctamedicNote,
        instrument: InstrumentId,
    },
    ReleaseNote {
        track: usize,
    },
    /// Plays a sample that isn't in the song on the first track, or stops it with `None`.
    Preview(Option<(Arc<OctamedicSample>, OctamedicNote)>),
    /// The instrument whose voice's place in its sample is in the status.
    SetActiveInstrument(InstrumentId),
    /// Plays `range` of an instrument's sample data once on the first track, for the sample
    /// editor. Stopped like a preview.
    PlaySample {
        instrument: InstrumentId,
        range: Range<usize>,
        note: OctamedicNote,
    },
}

impl EngineCommand {
    pub fn load_song(song: &OctamedicSong) -> Vec<Self> {
        let mut commands = vec![
            EngineCommand::SetTempo(song.tempo()),
            EngineCommand::SetMasterVolume(song.master_volume.get()),
            EngineCommand::SetGlobalTranspose(song.global_transpose),
            EngineCommand::SetFilter(song.flags.filter_on),
            EngineCommand::SetStSlides(song.flags.st_slides),
            EngineCommand::SetPlayerMode(song.flags.player_mode),
            EngineCommand::SetVolumesHex(song.flags.volumes_hex),
        ];
        for (track, volume) in song.track_volumes.iter().enumerate() {
            commands.push(EngineCommand::SetTrackVolume {
                track,
                volume: volume.get(),
            });
        }
        for (index, instrument) in song.instruments.iter().enumerate() {
            commands.push(EngineCommand::SetInstrument {
                id: InstrumentId(index as u8 + 1),
                instrument: instrument.clone(),
            });
        }
        for (index, pattern) in song.patterns.iter().enumerate() {
            commands.push(EngineCommand::SetPattern {
                id: PatternId(index as u8),
                pattern: pattern.clone(),
            });
        }
        commands.push(EngineCommand::SetSequence {
            sequence: song.sequence().to_vec(),
        });
        return commands;
    }
}

/// The last note started on a track. `count` goes up by one with every note, so a reader can tell
/// a new note from the same one again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoteTrigger {
    pub count: u8,
    pub note: u8,
    pub instrument: u8,
    pub volume: u8,
}

// stored while the active instrument isn't sounding
const NOT_PLAYING: usize = usize::MAX;

pub struct EngineStatus {
    play_mode: AtomicU8,
    sequence_index: AtomicUsize,
    pattern: AtomicUsize,
    row: AtomicUsize,
    blocks_played: AtomicUsize,
    scopes: Arc<Scopes>,
    sample_position: AtomicUsize,
    // a NoteTrigger per track, packed so it's read in one go
    triggers: Vec<AtomicU32>,
}

impl Default for EngineStatus {
    fn default() -> Self {
        return Self {
            play_mode: AtomicU8::default(),
            sequence_index: AtomicUsize::default(),
            pattern: AtomicUsize::default(),
            row: AtomicUsize::default(),
            blocks_played: AtomicUsize::default(),
            scopes: Arc::default(),
            sample_position: AtomicUsize::new(NOT_PLAYING),
            triggers: (0..MAX_TRACKS).map(|_| AtomicU32::default()).collect(),
        };
    }
}

impl EngineStatus {
    pub fn note_trigger(&self, track: usize) -> NoteTrigger {
        let packed = self
            .triggers
            .get(track)
            .map_or(0, |trigger| trigger.load(Ordering::Relaxed));
        let [count, note, instrument, volume] = packed.to_be_bytes();
        return NoteTrigger {
            count,
            note,
            instrument,
            volume,
        };
    }

    pub fn note_triggered(&self, track: usize, note: u8, instrument: u8, volume: u8) {
        let Some(trigger) = self.triggers.get(track) else {
            return;
        };
        let count = self.note_trigger(track).count.wrapping_add(1);
        let packed = u32::from_be_bytes([count, note, instrument, volume]);
        trigger.store(packed, Ordering::Relaxed);
    }

    pub fn play_mode(&self) -> PlayMode {
        return PlayMode::from_u8(self.play_mode.load(Ordering::Relaxed));
    }

    pub fn sequence_index(&self) -> usize {
        return self.sequence_index.load(Ordering::Relaxed);
    }

    pub fn pattern(&self) -> usize {
        return self.pattern.load(Ordering::Relaxed);
    }

    pub fn row(&self) -> usize {
        return self.row.load(Ordering::Relaxed);
    }

    /// Counts every time playback reaches the start of a block by itself, not by a jump.
    pub fn blocks_played(&self) -> usize {
        return self.blocks_played.load(Ordering::Relaxed);
    }

    pub fn scopes(&self) -> &Arc<Scopes> {
        return &self.scopes;
    }

    pub fn sample_position(&self) -> Option<usize> {
        let position = self.sample_position.load(Ordering::Relaxed);
        return (position != NOT_PLAYING).then_some(position);
    }

    pub fn set_sample_position(&self, position: Option<usize>) {
        let stored = position.unwrap_or(NOT_PLAYING);
        self.sample_position.store(stored, Ordering::Relaxed);
    }

    pub fn set_play_mode(&self, mode: PlayMode) {
        self.play_mode.store(mode as u8, Ordering::Relaxed);
    }

    pub fn count_block(&self) {
        self.blocks_played.fetch_add(1, Ordering::Relaxed);
    }

    pub fn set_position(&self, sequence_index: usize, pattern: usize, row: usize) {
        self.sequence_index.store(sequence_index, Ordering::Relaxed);
        self.pattern.store(pattern, Ordering::Relaxed);
        self.row.store(row, Ordering::Relaxed);
    }
}

#[derive(Debug)]
pub enum EngineError {
    NoOutputDevice,
    DeviceNotFound(String),
    UnsupportedSampleFormat(SampleFormat),
    Audio(String),
    Thread(std::io::Error),
}

impl Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        return match self {
            EngineError::NoOutputDevice => write!(f, "no audio output device available"),
            EngineError::DeviceNotFound(id) => write!(f, "output device {id} not found"),
            EngineError::UnsupportedSampleFormat(format) => {
                write!(f, "unsupported output sample format {format}")
            }
            EngineError::Audio(error) => write!(f, "audio error: {error}"),
            EngineError::Thread(error) => write!(f, "could not start the engine thread: {error}"),
        };
    }
}

impl std::error::Error for EngineError {}

impl EngineError {
    fn audio(error: impl Display) -> Self {
        return Self::Audio(error.to_string());
    }
}

/// UI side of the engine. The stream lives on its own thread until the handle drops.
pub struct EngineHandle {
    commands: Sender<EngineCommand>,
    shutdown: Option<Sender<()>>,
    status: Arc<EngineStatus>,
    thread: Option<JoinHandle<()>>,
    passthrough: Passthrough,
}

impl EngineHandle {
    /// Plays through the device with the id `device`, or the default one with `None`.
    pub fn spawn(machine: AmigaClock, device: Option<&str>) -> Result<Self, EngineError> {
        let device = device.map(str::to_owned);
        let (commands, receiver) = mpsc::channel();
        let (shutdown, shutdown_receiver) = mpsc::channel::<()>();
        let (ready, ready_receiver) = mpsc::channel();
        let status = Arc::new(EngineStatus::default());
        let engine_status = status.clone();
        let passthrough = Passthrough::default();
        let stream_passthrough = passthrough.clone();
        // cpal streams aren't Send on every platform
        let thread = thread::Builder::new()
            .name("octamedic-engine".into())
            .spawn(move || {
                let opened =
                    open_stream(device, receiver, engine_status, machine, stream_passthrough);
                let stream = match opened {
                    Ok(stream) => stream,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                let _ = ready.send(Ok(()));
                let _ = shutdown_receiver.recv();
                drop(stream);
            })
            .map_err(EngineError::Thread)?;
        let started = ready_receiver
            .recv()
            .unwrap_or_else(|_| Err(EngineError::audio("engine thread exited")));
        if let Err(error) = started {
            let _ = thread.join();
            return Err(error);
        }
        return Ok(Self {
            commands,
            shutdown: Some(shutdown),
            status,
            thread: Some(thread),
            passthrough,
        });
    }

    // no audio device, commands go nowhere
    pub fn disconnected() -> Self {
        let (commands, _) = mpsc::channel();
        return Self {
            commands,
            shutdown: None,
            status: Arc::new(EngineStatus::default()),
            thread: None,
            passthrough: Passthrough::default(),
        };
    }

    pub fn status(&self) -> &EngineStatus {
        return &self.status;
    }

    /// Where an input goes to be heard through this engine's device.
    pub fn passthrough(&self) -> &Passthrough {
        return &self.passthrough;
    }

    pub fn load_song(&self, song: &OctamedicSong) {
        EngineCommand::load_song(song)
            .into_iter()
            .for_each(|command| self.send(command));
    }

    pub fn play_pattern(&self, pattern: PatternId, row: usize, looping: bool) {
        self.send(EngineCommand::PlayPattern {
            pattern,
            row,
            looping,
        });
    }

    pub fn play_song(&self, sequence_start: usize, row: usize, looping: bool) {
        self.send(EngineCommand::PlaySong {
            sequence_start,
            row,
            looping,
        });
    }

    pub fn jump(&self, sequence_index: usize, pattern: PatternId, row: usize) {
        self.send(EngineCommand::Jump {
            sequence_index,
            pattern,
            row,
        });
    }

    pub fn switch_block(&self, sequence_index: usize, pattern: PatternId) {
        self.send(EngineCommand::SwitchBlock {
            sequence_index,
            pattern,
        });
    }

    pub fn stop(&self) {
        self.send(EngineCommand::Stop);
    }

    pub fn set_global_transpose(&self, semitones: i8) {
        self.send(EngineCommand::SetGlobalTranspose(semitones));
    }

    pub fn set_pattern(&self, id: PatternId, pattern: Arc<OctamedicPattern>) {
        self.send(EngineCommand::SetPattern { id, pattern });
    }

    pub fn set_sequence(&self, sequence: Vec<PatternId>) {
        self.send(EngineCommand::SetSequence { sequence });
    }

    pub fn queue_sequence_index(&self, index: Option<usize>) {
        self.send(EngineCommand::QueueSequenceIndex(index));
    }

    pub fn set_instrument(&self, id: InstrumentId, instrument: Option<OctamedicInstrument>) {
        self.send(EngineCommand::SetInstrument { id, instrument });
    }

    pub fn set_machine(&self, machine: AmigaClock) {
        self.send(EngineCommand::SetMachine(machine));
    }

    pub fn set_filter(&self, on: bool) {
        self.send(EngineCommand::SetFilter(on));
    }

    pub fn set_st_slides(&self, on: bool) {
        self.send(EngineCommand::SetStSlides(on));
    }

    pub fn set_player_mode(&self, mode: PlayerMode) {
        self.send(EngineCommand::SetPlayerMode(mode));
    }

    pub fn set_volumes_hex(&self, hex: bool) {
        self.send(EngineCommand::SetVolumesHex(hex));
    }

    pub fn set_tempo(&self, tempo: OctamedicTempo) {
        self.send(EngineCommand::SetTempo(tempo));
    }

    pub fn set_track_volume(&self, track: usize, volume: u8) {
        self.send(EngineCommand::SetTrackVolume { track, volume });
    }

    // the song's master volume, from the module
    pub fn set_master_volume(&self, volume: u8) {
        self.send(EngineCommand::SetMasterVolume(volume));
    }

    // listener volume, 0-64, survives loading another song
    pub fn set_output_volume(&self, volume: u8) {
        self.send(EngineCommand::SetOutputVolume(volume));
    }

    pub fn set_preview_volume(&self, volume: u8) {
        self.send(EngineCommand::SetPreviewVolume(volume));
    }

    pub fn set_midi_output(&self, output: Option<Box<dyn MidiSink>>) {
        self.send(EngineCommand::SetMidiOutput(output));
    }

    pub fn set_midi_offset(&self, milliseconds: i32) {
        self.send(EngineCommand::SetMidiOffset(milliseconds));
    }

    pub fn set_send_sync(&self, on: bool) {
        self.send(EngineCommand::SetSendSync(on));
    }

    pub fn set_ext_sync(&self, on: bool) {
        self.send(EngineCommand::SetExtSync(on));
    }

    pub fn set_mono(&self, mono: bool) {
        self.send(EngineCommand::SetMono(mono));
    }

    pub fn set_track_muted(&self, track: usize, muted: bool) {
        self.send(EngineCommand::SetTrackMuted { track, muted });
    }

    pub fn play_note(&self, track: usize, note: OctamedicNote, instrument: InstrumentId) {
        self.send(EngineCommand::PlayNote {
            track,
            note,
            instrument,
        });
    }

    pub fn release_note(&self, track: usize) {
        self.send(EngineCommand::ReleaseNote { track });
    }

    pub fn preview(&self, sample: Arc<OctamedicSample>, note: OctamedicNote) {
        self.send(EngineCommand::Preview(Some((sample, note))));
    }

    pub fn set_active_instrument(&self, instrument: InstrumentId) {
        self.send(EngineCommand::SetActiveInstrument(instrument));
    }

    pub fn play_sample(&self, instrument: InstrumentId, range: Range<usize>, note: OctamedicNote) {
        self.send(EngineCommand::PlaySample {
            instrument,
            range,
            note,
        });
    }

    pub fn stop_preview(&self) {
        self.send(EngineCommand::Preview(None));
    }

    pub fn shut_down(&mut self) {
        self.shutdown.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    fn send(&self, command: EngineCommand) {
        let _ = self.commands.send(command);
    }
}

impl Drop for EngineHandle {
    fn drop(&mut self) {
        self.shut_down();
    }
}

fn open_stream(
    device: Option<String>,
    commands: Receiver<EngineCommand>,
    status: Arc<EngineStatus>,
    machine: AmigaClock,
    passthrough: Passthrough,
) -> Result<Stream, EngineError> {
    let host = cpal::default_host();
    let device = match device {
        Some(id) => id
            .parse()
            .ok()
            .and_then(|parsed| host.device_by_id(&parsed))
            .ok_or(EngineError::DeviceNotFound(id))?,
        None => host
            .default_output_device()
            .ok_or(EngineError::NoOutputDevice)?,
    };
    let config = device.default_output_config().map_err(EngineError::audio)?;
    let engine = OctamedicEngine::new(commands, status, config.sample_rate(), machine);
    let stream_config = config.config();
    let input = passthrough.listener(stream_config.sample_rate);
    let stream = match config.sample_format() {
        SampleFormat::F32 => build_stream::<f32>(&device, &stream_config, engine, input),
        SampleFormat::I16 => build_stream::<i16>(&device, &stream_config, engine, input),
        SampleFormat::U16 => build_stream::<u16>(&device, &stream_config, engine, input),
        SampleFormat::I32 => build_stream::<i32>(&device, &stream_config, engine, input),
        format => Err(EngineError::UnsupportedSampleFormat(format)),
    }?;
    stream.play().map_err(EngineError::audio)?;
    return Ok(stream);
}

fn build_stream<T>(
    device: &Device,
    config: &StreamConfig,
    mut engine: OctamedicEngine,
    mut input: Listener,
) -> Result<Stream, EngineError>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    let mut mix: Vec<f32> = Vec::new();
    return device
        .build_output_stream::<T, _, _>(
            config,
            move |data: &mut [T], _| {
                mix.resize(data.len(), 0.0);
                engine.process(&mut mix, channels);
                input.mix_into(&mut mix, channels);
                for (out, &sample) in data.iter_mut().zip(&mix) {
                    *out = T::from_sample(sample);
                }
            },
            |error| eprintln!("audio error: {error}"),
            None,
        )
        .map_err(EngineError::audio);
}
