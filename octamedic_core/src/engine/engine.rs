use std::{
    collections::VecDeque,
    ops::Range,
    sync::{Arc, mpsc::Receiver},
};

use mmd::mmd::module::SONG_TRACKS;

use super::{
    handle::{EngineCommand, EngineStatus},
    period::{Period, SampleNote, sample_note},
};
use crate::{
    amiga::{
        clock::AmigaClock,
        paula::{PaulaRenderer, PaulaWrite, PlayerMode, Renderer, SILENCE},
    },
    data::{
        command::{MidiAction, SampledAction, actions},
        instrument::{
            InstrumentId, MAX_INSTRUMENT_VOLUME, MIDI_CHANNELS, OctamedicInstrument,
            OctamedicSample,
        },
        note::OctamedicNote,
        pattern::{MAX_TRACKS, OctamedicPattern, OctamedicPatternTrack, PatternId},
        tempo::{MAX_TICKS_PER_LINE, OctamedicTempo},
        volume::volume_from_argument,
    },
    midi::{
        ALL_NOTES_OFF, BENDER_CENTRE, BENDER_MAX, CHANNEL_PRESSURE, CLOCK, CONTROL_CHANGE,
        MAX_DATA, MAX_OFFSET_MS, MIDI_CONTINUE, MIDI_NOTE_BEFORE_C1, MIDI_START, MIDI_STOP,
        MidiSink, NOTE_OFF, NOTE_ON, PITCH_BENDER, song_position,
    },
};

pub const MAX_NOTE: u8 = MAX_DATA;

// a channel past the tracks for previews and the sample editor, so they leave the song's alone
const PREVIEW_CHANNEL: usize = MAX_TRACKS;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum PlayMode {
    Paused,
    Song,
    SongLoop,
    PatternLoop,
    Pattern,
}

impl PlayMode {
    pub fn from_u8(value: u8) -> Self {
        return match value {
            1 => PlayMode::Song,
            2 => PlayMode::SongLoop,
            3 => PlayMode::PatternLoop,
            4 => PlayMode::Pattern,
            _ => PlayMode::Paused,
        };
    }
}

const SPLIT_REPEAT_STEP: usize = 400;

// the split player only takes loop starts and lengths in steps of 400 bytes, counted from the
// start of the sample. The song keeps what it has. A loop shorter than a step doesn't loop, which
// is a guess
fn split_repeat(repeat: Range<usize>, base: usize) -> Option<Range<usize>> {
    let start = (repeat.start - base) / SPLIT_REPEAT_STEP * SPLIT_REPEAT_STEP;
    let len = repeat.len() / SPLIT_REPEAT_STEP * SPLIT_REPEAT_STEP;
    return (len > 0).then(|| base + start..base + start + len);
}

/// Lives on the audio thread, the callback calls `process`.
pub struct OctamedicEngine {
    commands: Receiver<EngineCommand>,
    status: Arc<EngineStatus>,
    sample_rate: u32,
    machine: AmigaClock,

    patterns: Vec<Arc<OctamedicPattern>>,
    sequence: Vec<PatternId>,
    instruments: Vec<Option<OctamedicInstrument>>,
    tempo: OctamedicTempo,
    player_mode: PlayerMode,
    track_volumes: [u8; MAX_TRACKS],
    master_volume: u8,
    global_transpose: i8,
    volumes_hex: bool,
    st_slides: bool,
    // listener's volume, not saved with the song
    output_volume: u8,
    preview_volume: u8,
    mono: bool,
    send_sync: bool,
    ext_sync: bool,
    midi_output: Option<Box<dyn MidiSink>>,
    // the MIDI note each track has sounding, to end it
    midi_notes: [Option<SoundingMidiNote>; MAX_TRACKS],
    // frames rendered so far, which the delayed MIDI is timed by
    frames_rendered: u64,
    // frames the MIDI is sent after the sound, and what is waiting for its time
    midi_delay: u64,
    midi_pending: VecDeque<DelayedMidiMessage>,
    // frames the sound is held back, so MIDI that has to go earlier than it can is sent on time
    sound_delay: usize,
    delayed_sound: VecDeque<f32>,
    muted_tracks: [bool; SONG_TRACKS],

    mode: PlayMode,
    position: Position,
    queued_sequence_index: Option<usize>,
    // the song's place, None while stopped
    clock: Option<Clock>,
    // ticks go on while stopped, so notes played from the keyboard still hold and decay. keep
    // the fraction or the tempo drifts
    frames_until_tick: f64,
    clock_pulses_owed: f64,
    renderer: Box<dyn Renderer>,
    // last instrument per track, for notes with no instrument number
    track_instruments: [Option<InstrumentId>; MAX_TRACKS],
    voices: [Voice; MAX_TRACKS + 1],
    // before track and master volume
    note_volumes: [u8; MAX_TRACKS],
    holds: [Hold; MAX_TRACKS],
    line_effects: [LineEffect; MAX_TRACKS],
    secondary_tempo: Option<u8>,
    // set by a line's command, which stops the song once the line has played
    stop_after_line: bool,
    active_instrument: Option<InstrumentId>,
}

impl OctamedicEngine {
    pub fn new(
        commands: Receiver<EngineCommand>,
        status: Arc<EngineStatus>,
        sample_rate: u32,
        machine: AmigaClock,
    ) -> Self {
        let scopes = status.scopes().clone();
        let renderer = PaulaRenderer::new(sample_rate, machine, MAX_TRACKS + 1, scopes)
            .centre_channel(PREVIEW_CHANNEL);
        let mut engine = Self::with_renderer(commands, status, sample_rate, Box::new(renderer));
        engine.machine = machine;
        return engine;
    }

    pub fn with_renderer(
        commands: Receiver<EngineCommand>,
        status: Arc<EngineStatus>,
        sample_rate: u32,
        renderer: Box<dyn Renderer>,
    ) -> Self {
        return Self {
            commands,
            status,
            sample_rate,
            machine: AmigaClock::PAL,
            patterns: Vec::new(),
            sequence: Vec::new(),
            instruments: Vec::new(),
            tempo: OctamedicTempo::new(),
            player_mode: PlayerMode::Normal,
            track_volumes: [MAX_INSTRUMENT_VOLUME; MAX_TRACKS],
            master_volume: MAX_INSTRUMENT_VOLUME,
            global_transpose: 0,
            volumes_hex: false,
            st_slides: false,
            output_volume: MAX_INSTRUMENT_VOLUME,
            preview_volume: MAX_INSTRUMENT_VOLUME,
            mono: false,
            send_sync: false,
            ext_sync: false,
            midi_output: None,
            midi_notes: [None; MAX_TRACKS],
            frames_rendered: 0,
            midi_delay: 0,
            midi_pending: VecDeque::new(),
            sound_delay: 0,
            delayed_sound: VecDeque::new(),
            muted_tracks: [false; SONG_TRACKS],
            mode: PlayMode::Paused,
            position: Position {
                sequence_index: 0,
                pattern: PatternId(0),
                row: 0,
            },
            queued_sequence_index: None,
            clock: None,
            frames_until_tick: 0.0,
            clock_pulses_owed: 0.0,
            renderer,
            track_instruments: [None; MAX_TRACKS],
            voices: [Voice::default(); MAX_TRACKS + 1],
            note_volumes: [0; MAX_TRACKS],
            holds: [Hold::default(); MAX_TRACKS],
            line_effects: [LineEffect::default(); MAX_TRACKS],
            secondary_tempo: None,
            stop_after_line: false,
            active_instrument: None,
        };
    }

    /// Fills `out`, interleaved. Ticks land on the exact frame they're due.
    pub fn process(&mut self, out: &mut [f32], channels: usize) {
        out.fill(0.0);
        while let Ok(command) = self.commands.try_recv() {
            self.apply(command);
        }
        let frame_count = out.len() / channels;
        let mut frame = 0;
        while frame < frame_count {
            self.send_due_midi();
            if self.frames_until_tick <= 0.0 {
                self.tick();
                continue;
            }
            let mut frames = (self.frames_until_tick.ceil() as usize).min(frame_count - frame);
            // stop where delayed MIDI is due, so it goes out on its frame
            if let Some(next) = self.midi_pending.front() {
                let until = next.due.saturating_sub(self.frames_rendered).max(1);
                frames = frames.min(until as usize);
            }
            self.renderer.render(
                &mut out[frame * channels..(frame + frames) * channels],
                channels,
            );
            self.frames_until_tick -= frames as f64;
            self.frames_rendered += frames as u64;
            frame += frames;
        }
        self.send_due_midi();
        if self.mono {
            mix_to_mono(out, channels);
        }
        let gain = self.output_volume as f32 / MAX_INSTRUMENT_VOLUME as f32;
        out.iter_mut()
            .for_each(|sample| *sample = (*sample * gain).clamp(-1.0, 1.0));
        self.delay_sound(out, channels);
        self.publish_sample_position();
    }

    // the old port is left with nothing sounding and nothing queued
    fn set_midi_output(&mut self, output: Option<Box<dyn MidiSink>>) {
        self.send_pending_now();
        for track in 0..MAX_TRACKS {
            if let Some(sounding) = self.midi_notes[track].take() {
                self.send_now(&[NOTE_OFF | sounding.channel, sounding.note, 0]);
                self.send_now(&[CONTROL_CHANGE | sounding.channel, ALL_NOTES_OFF, 0]);
            }
        }
        self.midi_output = output;
    }

    fn send_pending_now(&mut self) {
        while let Some(pending) = self.midi_pending.pop_front() {
            self.send_now(&pending.bytes[..pending.len]);
        }
    }

    fn set_midi_offset(&mut self, milliseconds: i32) {
        let milliseconds = milliseconds.clamp(-MAX_OFFSET_MS, MAX_OFFSET_MS);
        let frames = |ms: i32| (ms as u64 * self.sample_rate as u64 / 1000) as usize;
        let previous_delay = self.midi_delay;
        self.midi_delay = frames(milliseconds.max(0)) as u64;
        self.sound_delay = frames((-milliseconds).max(0));
        // what was waiting goes now, it can't be given a time that's already gone
        if self.midi_delay < previous_delay {
            self.send_pending_now();
        }
    }

    // holds the sound back `sound_delay` frames, with silence in front of it. only with MIDI going
    // out, since without it there's nothing to line the sound up with
    fn delay_sound(&mut self, out: &mut [f32], channels: usize) {
        let held = match self.midi_output {
            Some(_) => self.sound_delay * channels,
            None => 0,
        };
        if held == 0 {
            self.delayed_sound.clear();
            return;
        }
        while self.delayed_sound.len() < held {
            self.delayed_sound.push_front(0.0);
        }
        self.delayed_sound.truncate(held);
        self.delayed_sound.extend(out.iter().copied());
        for sample in out.iter_mut() {
            *sample = self.delayed_sound.pop_front().unwrap_or(0.0);
        }
    }

    fn send_due_midi(&mut self) {
        while self
            .midi_pending
            .front()
            .is_some_and(|pending| pending.due <= self.frames_rendered)
        {
            if let Some(pending) = self.midi_pending.pop_front() {
                self.send_now(&pending.bytes[..pending.len]);
            }
        }
    }

    fn send_now(&mut self, bytes: &[u8]) {
        if let Some(output) = self.midi_output.as_mut() {
            output.send(bytes);
        }
    }

    fn publish_sample_position(&self) {
        let position = self.active_instrument.and_then(|active| {
            return (0..=PREVIEW_CHANNEL)
                .filter(|&channel| self.voices[channel].instrument == Some(active))
                .find_map(|channel| self.renderer.sample_position(channel));
        });
        self.status.set_sample_position(position);
    }

    fn apply(&mut self, command: EngineCommand) {
        match command {
            EngineCommand::PlayPattern {
                pattern,
                row,
                looping,
            } => self.play_pattern(pattern, row, looping),
            EngineCommand::PlaySong {
                sequence_start,
                row,
                looping,
            } => self.play_song(sequence_start, row, looping),
            EngineCommand::Jump {
                sequence_index,
                pattern,
                row,
            } => self.jump(sequence_index, pattern, row),
            EngineCommand::SwitchBlock {
                sequence_index,
                pattern,
            } => self.switch_block(sequence_index, pattern),
            EngineCommand::Stop => self.stop(),
            EngineCommand::SetPattern { id, pattern } => self.set_pattern(id, pattern),
            EngineCommand::SetSequence { sequence } => self.sequence = sequence,
            EngineCommand::QueueSequenceIndex(index) => self.queued_sequence_index = index,
            EngineCommand::SetInstrument { id, instrument } => self.set_instrument(id, instrument),
            EngineCommand::SetTempo(tempo) => {
                self.tempo = tempo;
                self.secondary_tempo = None;
            }
            EngineCommand::SetMachine(machine) => {
                self.machine = machine;
                self.renderer.set_clock(machine);
            }
            EngineCommand::SetFilter(on) => self.renderer.set_filter(on),
            EngineCommand::SetPlayerMode(mode) => {
                self.player_mode = mode;
                self.renderer.set_player_mode(mode);
            }
            EngineCommand::SetVolumesHex(hex) => self.volumes_hex = hex,
            EngineCommand::SetStSlides(on) => self.st_slides = on,
            EngineCommand::SetTrackVolume { track, volume } => {
                if let Some(track_volume) = self.track_volumes.get_mut(track) {
                    *track_volume = volume.min(MAX_INSTRUMENT_VOLUME);
                }
            }
            EngineCommand::SetMasterVolume(volume) => {
                self.master_volume = volume.min(MAX_INSTRUMENT_VOLUME)
            }
            EngineCommand::SetGlobalTranspose(transpose) => self.global_transpose = transpose,
            EngineCommand::SetTrackMuted { track, muted } => self.set_track_muted(track, muted),
            EngineCommand::SetOutputVolume(volume) => {
                self.output_volume = volume.min(MAX_INSTRUMENT_VOLUME)
            }
            EngineCommand::SetMono(mono) => self.mono = mono,
            EngineCommand::SetPreviewVolume(volume) => {
                self.preview_volume = volume.min(MAX_INSTRUMENT_VOLUME)
            }
            EngineCommand::SetMidiOutput(output) => self.set_midi_output(output),
            EngineCommand::SetMidiOffset(milliseconds) => self.set_midi_offset(milliseconds),
            EngineCommand::SetSendSync(on) => self.send_sync = on,
            EngineCommand::SetExtSync(on) => self.ext_sync = on,
            EngineCommand::PlayNote {
                track,
                note,
                instrument,
            } => {
                if self.note_on(track, NoteOn::new(note, Some(instrument))) {
                    self.report_note(track, note);
                }
            }
            EngineCommand::ReleaseNote { track } => self.release(track),
            EngineCommand::Preview(Some((sample, note))) => {
                let played = sample_note(note.value, 0, 0, sample.octaves);
                self.trigger(PREVIEW_CHANNEL, sample, played, self.preview_volume, 0);
                self.voices[PREVIEW_CHANNEL].instrument = None;
            }
            EngineCommand::Preview(None) => self.release(PREVIEW_CHANNEL),
            EngineCommand::SetActiveInstrument(instrument) => {
                self.active_instrument = Some(instrument)
            }
            EngineCommand::PlaySample {
                instrument,
                range,
                note,
            } => self.play_sample(instrument, range, note),
        }
    }

    fn set_track_muted(&mut self, track: usize, muted: bool) {
        let Some(track_muted) = self.muted_tracks.get_mut(track) else {
            return;
        };
        *track_muted = muted;
        // a looping sample would carry on forever otherwise
        if muted {
            self.renderer.write(track, PaulaWrite::DmaOff);
            self.end_midi_note(track);
        }
    }

    fn set_pattern(&mut self, id: PatternId, pattern: Arc<OctamedicPattern>) {
        if id.0 as usize >= self.patterns.len() {
            self.patterns
                .resize_with(id.0 as usize + 1, || Arc::new(OctamedicPattern::new()));
        }
        self.patterns[id.0 as usize] = pattern;
    }

    fn set_instrument(&mut self, id: InstrumentId, instrument: Option<OctamedicInstrument>) {
        let Some(index) = id.index() else {
            return;
        };
        if index >= self.instruments.len() {
            self.instruments.resize_with(index + 1, || None);
        }
        self.instruments[index] = instrument;
    }

    fn play_pattern(&mut self, id: PatternId, row: usize, looping: bool) {
        self.position = Position {
            sequence_index: 0,
            pattern: id,
            row,
        };
        self.start(if looping {
            PlayMode::PatternLoop
        } else {
            PlayMode::Pattern
        });
    }

    fn play_song(&mut self, sequence_index: usize, row: usize, looping: bool) {
        let Some(&pattern) = self.sequence.get(sequence_index) else {
            return;
        };
        self.position = Position {
            sequence_index,
            pattern,
            row,
        };
        self.start(if looping {
            PlayMode::SongLoop
        } else {
            PlayMode::Song
        });
    }

    // first tick is due immediately. rows past the end clamp to the last line
    fn start(&mut self, mode: PlayMode) {
        let Some(lines) = self.current_pattern().map(OctamedicPattern::line_count) else {
            self.stop();
            return;
        };
        self.position.row = self.position.row.min(lines.saturating_sub(1));
        self.release_all();
        self.track_instruments = [None; MAX_TRACKS];
        self.note_volumes = [0; MAX_TRACKS];
        self.queued_sequence_index = None;
        self.clock = Some(Clock { tick: 0 });
        self.frames_until_tick = 0.0;
        self.clock_pulses_owed = 0.0;
        self.secondary_tempo = None;
        if self.send_sync {
            self.send_start(mode);
        }
        self.mode = mode;
        self.status.set_play_mode(mode);
        self.publish_position();
    }

    // from the top is a start. from anywhere else the song carries on, from the position sent
    // first. like the clock, only with SEND SYNC: OctaMED sends sync only with Send Sync on
    fn send_start(&mut self, mode: PlayMode) {
        let in_song = matches!(mode, PlayMode::Song | PlayMode::SongLoop);
        let from_top = self.position.row == 0 && (!in_song || self.position.sequence_index == 0);
        if from_top {
            self.send_midi(&[MIDI_START]);
            return;
        }
        self.send_midi(&song_position(self.sixteenths_in(mode)));
        self.send_midi(&[MIDI_CONTINUE]);
    }

    // how far into the song playback is, or into the block when only the block plays, in the
    // 16ths a song position counts. a beat is lines_per_beat lines, and a 16th a quarter of one.
    // between two 16ths it's the one before
    fn sixteenths_in(&self, mode: PlayMode) -> u32 {
        let in_song = matches!(mode, PlayMode::Song | PlayMode::SongLoop);
        let blocks_before = if in_song {
            self.sequence
                .get(..self.position.sequence_index)
                .unwrap_or(&[])
        } else {
            &[]
        };
        let lines_before: usize = blocks_before
            .iter()
            .filter_map(|id| self.patterns.get(id.0 as usize))
            .map(|pattern| pattern.line_count())
            .sum();
        let lines = lines_before + self.position.row;
        return (lines * 4 / self.tempo.lines_per_beat.max(1) as usize) as u32;
    }

    // the block's sequence position and line count, if playback can move there
    fn jump_target(&self, sequence_index: usize, pattern: PatternId) -> Option<(usize, usize)> {
        self.clock.as_ref()?;
        let lines = self.patterns.get(pattern.0 as usize)?.lines.len();
        if !self.in_song() {
            return Some((0, lines));
        }
        return (sequence_index < self.sequence.len()).then_some((sequence_index, lines));
    }

    fn in_song(&self) -> bool {
        return matches!(self.mode, PlayMode::Song | PlayMode::SongLoop);
    }

    // like the row counter reaching that row by itself: nothing is released or reset, and the
    // row's events play on the next tick
    fn jump(&mut self, sequence_index: usize, pattern: PatternId, row: usize) {
        let Some((sequence_index, lines)) = self.jump_target(sequence_index, pattern) else {
            return;
        };
        self.position = Position {
            sequence_index,
            pattern,
            row: row.min(lines.saturating_sub(1)),
        };
        if self.position.row == 0 {
            self.queued_sequence_index = None;
        }
        if let Some(clock) = &mut self.clock {
            clock.tick = 0;
        }
        self.publish_position();
    }

    // Row events only fire on a row's first tick, so leaving the tick counter alone is what keeps
    // the row already under way from playing again. The next advance reads the new block.
    fn switch_block(&mut self, sequence_index: usize, pattern: PatternId) {
        let Some((sequence_index, lines)) = self.jump_target(sequence_index, pattern) else {
            return;
        };
        self.position = Position {
            sequence_index,
            pattern,
            row: self.position.row.min(lines.saturating_sub(1)),
        };
        if self.in_song() {
            self.queued_sequence_index = None;
        }
        self.publish_position();
    }

    fn stop(&mut self) {
        let was_playing = self.clock.is_some();
        if was_playing && self.send_sync {
            self.send_midi(&[MIDI_STOP]);
        }
        self.clock = None;
        self.mode = PlayMode::Paused;
        self.status.set_play_mode(PlayMode::Paused);
        self.release_all();
        self.line_effects = [LineEffect::default(); MAX_TRACKS];
        self.secondary_tempo = None;
        for track in 0..MAX_TRACKS {
            if self.voices[track].bender != BENDER_CENTRE {
                self.set_bender(track, BENDER_CENTRE);
            }
        }
        if was_playing {
            // every channel, not only the ones that had notes
            for channel in 0..MIDI_CHANNELS {
                self.send_midi(&[CONTROL_CHANGE | channel, ALL_NOTES_OFF, 0]);
            }
        }
    }

    fn current_pattern(&self) -> Option<&OctamedicPattern> {
        return self
            .patterns
            .get(self.position.pattern.0 as usize)
            .map(Arc::as_ref);
    }

    fn ticks_per_line(&self) -> u32 {
        return self
            .secondary_tempo
            .unwrap_or(self.tempo.ticks_per_line)
            .max(1) as u32;
    }

    fn frames_per_tick(&self) -> f64 {
        // tempo commands will change the tempo used here
        let tempo = self.tempo.for_player(self.player_mode);
        return self.sample_rate as f64 * tempo.tick_seconds(self.machine);
    }

    fn tick(&mut self) {
        self.frames_until_tick += self.frames_per_tick();
        if self.send_sync {
            let ticks_per_beat = self.tempo.lines_per_beat.max(1) as u32 * self.ticks_per_line();
            self.clock_pulses_owed += CLOCK_PULSES_PER_BEAT / ticks_per_beat as f64;
            while self.clock_pulses_owed >= 1.0 {
                self.clock_pulses_owed -= 1.0;
                self.send_midi(&[CLOCK]);
            }
        }
        self.song_tick();
        for track in 0..MAX_TRACKS {
            self.update_hold(track);
        }
    }

    fn song_tick(&mut self) {
        let ticks_per_line = self.ticks_per_line();
        // advance at the start of the next tick, not the end of this one, or the last row of a
        // song loses its last tick
        if self
            .clock
            .as_ref()
            .is_some_and(|clock| clock.tick >= ticks_per_line)
        {
            self.advance_row();
        }
        let Some(clock) = &mut self.clock else {
            return;
        };
        if clock.tick >= ticks_per_line {
            clock.tick = 0;
        }
        let tick = clock.tick;
        clock.tick += 1;
        if tick == 0 {
            self.play_row();
        }
        if tick > 0 {
            for track in 0..MAX_TRACKS {
                self.run_effects(track, tick);
            }
        }
    }

    fn update_hold(&mut self, track: usize) {
        let hold = &mut self.holds[track];
        let Some(left) = hold.ticks_left else {
            return;
        };
        if left == 0 {
            let volume = self.note_volumes[track];
            let step = if hold.decay == 0 { volume } else { hold.decay };
            let volume = volume.saturating_sub(step);
            if volume == 0 {
                hold.ticks_left = None;
                hold.ended = true;
                self.end_midi_note(track);
            }
            self.set_note_volume(track, volume);
        } else if !hold.paused {
            hold.ticks_left = Some(left - 1);
        }
    }

    fn advance_row(&mut self) {
        match self.next_position(&self.position) {
            Some(position) => {
                if position.row == 0 {
                    self.queued_sequence_index = None;
                    self.status.count_block();
                }
                self.position = position;
            }
            None => self.stop(),
        }
    }

    fn next_position(&self, position: &Position) -> Option<Position> {
        let mut next = *position;
        next.row += 1;
        let row_count = self
            .patterns
            .get(next.pattern.0 as usize)
            .map_or(0, |p| p.lines.len());
        if next.row < row_count {
            return Some(next);
        }
        next.row = 0;
        match self.mode {
            PlayMode::PatternLoop => return Some(next),
            PlayMode::Pattern => return None,
            _ => {}
        }
        // a queued position counts as the one the song is at, so the block after it plays
        let at = match self.queued_sequence_index {
            Some(index) if index < self.sequence.len() => index,
            _ => next.sequence_index,
        };
        next.sequence_index = at + 1;
        if next.sequence_index >= self.sequence.len() {
            if self.mode == PlayMode::Song {
                return None;
            }
            next.sequence_index = 0;
        }
        next.pattern = *self.sequence.get(next.sequence_index)?;
        return Some(next);
    }

    fn publish_position(&self) {
        self.status.set_position(
            self.position.sequence_index,
            self.position.pattern.0 as usize,
            self.position.row,
        );
    }

    fn current_track(&self, track: usize) -> Option<OctamedicPatternTrack> {
        return self
            .current_pattern()?
            .lines
            .get(self.position.row)?
            .tracks
            .get(track)
            .copied();
    }

    fn play_row(&mut self) {
        self.publish_position();
        let track_count = self
            .current_pattern()
            .and_then(|pattern| pattern.lines.get(self.position.row))
            .map_or(0, |line| line.tracks.len())
            .min(MAX_TRACKS);
        for track in 0..track_count {
            let Some(line) = self.current_track(track) else {
                continue;
            };
            let instrument = (line.instrument_id.0 != 0).then_some(line.instrument_id);
            let (sampled, midi) = actions(line.command_id.0, line.command_value);
            self.line_effects[track] = LineEffect {
                sampled,
                midi,
                argument: line.command_value,
                note: line.note.value,
            };
            let mut triggered = false;
            if line.note.value != 0 {
                let mut start = NoteOn::new(line.note, instrument);
                if sampled == Some(SampledAction::SampleOffset) {
                    start.start_offset = line.command_value as usize * SAMPLE_OFFSET_STEP;
                }
                if sampled == Some(SampledAction::SetVolume) {
                    start.volume = Some(volume_from_argument(line.command_value, self.volumes_hex));
                }
                start.plays_sample = !matches!(
                    sampled,
                    Some(SampledAction::Portamento | SampledAction::SetPitch)
                );
                triggered = self.note_on(track, start);
            } else if let Some(id) = instrument {
                self.hold_symbol(track, id);
            }
            self.run_effects(track, 0);
            // after the effects, so the meter shows a volume command on the note's line
            if triggered {
                self.report_note(track, line.note);
            }
            self.holds[track].paused = self.next_line_has_hold_symbol(track);
        }
        if self.stop_after_line {
            self.stop_after_line = false;
            self.stop();
        }
    }

    fn run_effects(&mut self, track: usize, tick: u32) {
        let line = self.line_effects[track];
        if tick == 0 {
            self.run_once(track, line);
        }
        if tick > 0 || !self.st_slides {
            self.run_each_tick(track, line);
        }
    }

    fn run_once(&mut self, track: usize, line: LineEffect) {
        let LineEffect {
            sampled,
            midi,
            argument,
            note,
        } = line;
        match sampled {
            Some(SampledAction::SetVolume) => self.set_volume(track, argument),
            Some(SampledAction::SecondaryTempo) => {
                if (1..=MAX_TICKS_PER_LINE).contains(&argument) {
                    self.secondary_tempo = Some(argument);
                }
            }
            Some(SampledAction::FilterOff) => self.renderer.set_filter(false),
            Some(SampledAction::FilterOn) => self.renderer.set_filter(true),
            Some(SampledAction::SetPitch) => self.set_pitch(track, note),
            Some(SampledAction::Portamento) => self.set_portamento(track, argument, note),
            Some(SampledAction::StopNote) => self.release_voice(track),
            Some(SampledAction::StopSong) => self.stop_after_line = true,
            _ => {}
        }
        match midi {
            Some(MidiAction::StopNote) => self.end_midi_note(track),
            Some(MidiAction::ChannelPressure) => {
                self.send_track_midi(track, CHANNEL_PRESSURE, &[argument.min(MAX_DATA)]);
            }
            Some(MidiAction::SetBender) => {
                self.set_bender(track, bender_from_argument(argument));
            }
            Some(MidiAction::BenderUp | MidiAction::BenderDown) if argument == 0 => {
                self.set_bender(track, BENDER_CENTRE);
            }
            _ => {}
        }
    }

    fn run_each_tick(&mut self, track: usize, line: LineEffect) {
        let argument = line.argument;
        match line.sampled {
            Some(SampledAction::SlideUp) => self.slide_period(track, -(argument as i32)),
            Some(SampledAction::SlideDown) => self.slide_period(track, argument as i32),
            Some(SampledAction::VolumeSlide) => self.slide_volume(track, argument),
            Some(SampledAction::Portamento) => self.slide_to_target(track),
            _ => {}
        }
        match line.midi {
            Some(MidiAction::BenderUp) => self.bend(track, argument, true),
            Some(MidiAction::BenderDown) => self.bend(track, argument, false),
            _ => {}
        }
    }

    fn set_period(&mut self, track: usize, period: Period) {
        self.voices[track].period = Some(period);
        self.write(track, PaulaWrite::Period(period));
    }

    fn slide_period(&mut self, track: usize, change: i32) {
        let Some(period) = self.voices[track].period else {
            return;
        };
        if change == 0 {
            return;
        }
        self.set_period(track, period.slid_by(change).clamp_to_range());
    }

    // the hold running out ends the note, which a slide doesn't bring back
    fn slide_volume(&mut self, track: usize, argument: u8) {
        if self.holds[track].ended {
            return;
        }
        let (up, down) = (argument >> 4, argument & 0x0F);
        let volume = self.note_volumes[track];
        let volume = if up != 0 {
            volume.saturating_add(up).min(MAX_INSTRUMENT_VOLUME)
        } else {
            volume.saturating_sub(down)
        };
        self.set_note_volume(track, volume);
    }

    // the line's note is only where to slide to
    fn set_portamento(&mut self, track: usize, speed: u8, note: u8) {
        if self.voices[track].period.is_none() {
            return;
        }
        if speed != 0 {
            self.voices[track].portamento_speed = speed;
        }
        if let Some(target) = self.note_period(track, note) {
            self.voices[track].target = Some(target);
        }
    }

    fn slide_to_target(&mut self, track: usize) {
        let state = self.voices[track];
        let (Some(period), Some(target)) = (state.period, state.target) else {
            return;
        };
        let speed = state.portamento_speed as u16;
        self.set_period(track, period.moved_toward(target, speed));
    }

    // also where a portamento on the following lines slides to
    fn set_pitch(&mut self, track: usize, note: u8) {
        if self.voices[track].period.is_none() {
            return;
        }
        if let Some(period) = self.note_period(track, note) {
            self.set_period(track, period);
            self.voices[track].target = Some(period);
        }
    }

    // the period the track's instrument plays the note at
    fn note_period(&self, track: usize, note: u8) -> Option<Period> {
        if note == 0 || note > MAX_NOTE {
            return None;
        }
        let instrument = self.instrument(self.track_instruments[track]?)?;
        let sample = instrument.sample()?;
        let transpose = instrument.transpose.wrapping_add(self.global_transpose);
        return Some(sample_note(note, transpose, instrument.finetune, sample.octaves).period);
    }

    // a new note doesn't reset the bender
    fn bend(&mut self, track: usize, argument: u8, up: bool) {
        if argument == 0 {
            return;
        }
        let step = argument as u16 * BENDER_STEP;
        let bender = self.voices[track].bender;
        let bender = if up {
            (bender + step).min(BENDER_MAX)
        } else {
            bender.saturating_sub(step)
        };
        self.set_bender(track, bender);
    }

    fn set_bender(&mut self, track: usize, bender: u16) {
        self.voices[track].bender = bender;
        self.send_track_midi(
            track,
            PITCH_BENDER,
            &[(bender & MAX_DATA as u16) as u8, (bender >> 7) as u8],
        );
    }

    // on the channel of the track's instrument
    fn send_track_midi(&mut self, track: usize, status: u8, data: &[u8]) {
        if self.is_muted(track) || self.midi_output.is_none() {
            return;
        }
        let Some(channel) = self.track_instruments[track]
            .and_then(|id| self.instrument(id))
            .and_then(|instrument| instrument.midi.channel)
        else {
            return;
        };
        let mut bytes = [0; MAX_MIDI_BYTES];
        bytes[0] = status | wire_channel(channel);
        bytes[1..=data.len()].copy_from_slice(data);
        self.send_midi(&bytes[..=data.len()]);
    }

    // lasts until the track's next note with an instrument number or -|-, or stop. once a hold
    // has run out the note's over, so it does nothing
    fn set_volume(&mut self, track: usize, argument: u8) {
        if !self.holds[track].ended {
            self.set_note_volume(track, volume_from_argument(argument, self.volumes_hex));
        }
    }

    // before track and master volume
    fn set_note_volume(&mut self, track: usize, volume: u8) {
        self.note_volumes[track] = volume;
        let volume = self.mixed_volume(track, volume);
        self.write(track, PaulaWrite::Volume(volume));
    }

    // OctaMED 3.00 on resets the volume here
    fn hold_symbol(&mut self, track: usize, id: InstrumentId) {
        self.track_instruments[track] = Some(id);
        let Some(default_volume) = self.instrument(id).map(|instrument| instrument.volume) else {
            return;
        };
        // brings a decayed note back
        self.holds[track].ended = false;
        self.set_note_volume(track, default_volume);
    }

    // -|- on the next line pauses the hold on this one. Like OctaMED, not across blocks
    fn next_line_has_hold_symbol(&self, track: usize) -> bool {
        if self.holds[track].ticks_left.is_none_or(|left| left == 0) {
            return false;
        }
        let next = self
            .current_pattern()
            .and_then(|pattern| pattern.lines.get(self.position.row + 1))
            .and_then(|line| line.tracks.get(track));
        return next.is_some_and(|cell| cell.note.value == 0 && cell.instrument_id.0 != 0);
    }

    fn instrument(&self, id: InstrumentId) -> Option<&OctamedicInstrument> {
        return id
            .index()
            .and_then(|index| self.instruments.get(index))
            .and_then(Option::as_ref);
    }

    fn mixed_volume(&self, track: usize, volume: u8) -> u8 {
        let max = MAX_INSTRUMENT_VOLUME as u32;
        let volume = volume as u32 * self.track_volumes[track] as u32 / max
            * self.master_volume as u32
            / max;
        return volume as u8;
    }

    // whether a note started
    fn note_on(&mut self, track: usize, start: NoteOn) -> bool {
        let NoteOn {
            note,
            instrument: instrument_number,
            volume: line_volume,
            plays_sample,
            start_offset,
        } = start;
        if track >= MAX_TRACKS || note.value == 0 || note.value > MAX_NOTE {
            return false;
        }
        let instrument_id = instrument_number.or(self.track_instruments[track]);
        self.track_instruments[track] = instrument_id;
        let Some(instrument) = instrument_id.and_then(|id| self.instrument(id)) else {
            self.release(track);
            return false;
        };
        let transpose = instrument.transpose.wrapping_add(self.global_transpose);
        let sample = instrument.sample().cloned();
        let (finetune, default_volume) = (instrument.finetune, instrument.volume);
        let hold = Hold::new(instrument.hold, instrument.decay);
        let midi = instrument
            .midi
            .channel
            .map(|channel| (channel, instrument.midi.suppress_note_off));
        // like MED, a note without an instrument number keeps the track's hold and volume
        if instrument_number.is_some() {
            self.holds[track] = hold;
            self.note_volumes[track] = default_volume;
        }
        // a MIDI instrument sends its note whether or not it has a sample to play too, with the
        // line's volume command as its velocity
        self.end_midi_note(track);
        if let Some((channel, suppress_off)) = midi {
            let midi_note = note.value as i32 + MIDI_NOTE_BEFORE_C1 as i32 + transpose as i32;
            let volume = line_volume.unwrap_or(self.note_volumes[track]);
            self.start_midi_note(track, channel, midi_note, volume, suppress_off);
        }
        if !plays_sample {
            return false;
        }
        let Some(sample) = sample else {
            self.write(track, PaulaWrite::DmaOff);
            return false;
        };
        let played = sample_note(note.value, transpose, finetune, sample.octaves);
        let volume = self.mixed_volume(track, self.note_volumes[track]);
        self.trigger(track, sample, played, volume, start_offset);
        self.voices[track].instrument = instrument_id;
        return true;
    }

    // for the footer's meters
    fn report_note(&self, track: usize, note: OctamedicNote) {
        if self.is_muted(track) {
            return;
        }
        let instrument = self.voices[track].instrument.map_or(0, |id| id.0);
        let volume = self.mixed_volume(track, self.note_volumes[track]);
        self.status
            .note_triggered(track, note.value, instrument, volume);
    }

    // same order the 68k player does it: dma off, sample, period, volume, dma on, then the
    // repeat range, which is the loop or silence
    fn trigger(
        &mut self,
        channel: usize,
        sample: Arc<OctamedicSample>,
        played: SampleNote,
        volume: u8,
        start_offset: usize,
    ) {
        let copy = sample.octave_copy(played.copy);
        let repeat_range = match self.player_mode {
            PlayerMode::Normal => copy.repeat.clone(),
            PlayerMode::Split { .. } => copy
                .repeat
                .clone()
                .and_then(|repeat| split_repeat(repeat, copy.data.start)),
        };
        let (end, repeat) = match repeat_range {
            Some(repeat) => (
                repeat.end,
                PaulaWrite::Sample {
                    sample: sample.clone(),
                    start: repeat.start,
                    len: repeat.len(),
                },
            ),
            None => (copy.data.end, silence()),
        };
        // an offset past the end of what plays leaves only silence
        let start = copy.data.start + start_offset;
        let (first, repeat) = if start < end {
            (
                PaulaWrite::Sample {
                    sample,
                    start,
                    len: end - start,
                },
                repeat,
            )
        } else {
            (silence(), silence())
        };
        self.voices[channel].period = Some(played.period);
        self.voices[channel].target = None;
        let writes = [
            PaulaWrite::DmaOff,
            first,
            PaulaWrite::Period(played.period),
            PaulaWrite::Volume(volume),
            PaulaWrite::DmaOn,
            repeat,
        ];
        for write in writes {
            self.write(channel, write);
        }
    }

    // the range is in bytes of the whole sample, so the note only picks the period, never an
    // octave copy
    fn play_sample(&mut self, instrument: InstrumentId, range: Range<usize>, note: OctamedicNote) {
        let Some(sample) = self
            .instrument(instrument)
            .and_then(|instrument| instrument.sample().cloned())
        else {
            return;
        };
        let end = range.end.min(sample.data.len());
        if range.start >= end {
            return;
        }
        let period = sample_note(note.value, 0, 0, sample.octaves).period;
        let writes = [
            PaulaWrite::DmaOff,
            PaulaWrite::Sample {
                sample,
                start: range.start,
                len: end - range.start,
            },
            PaulaWrite::Period(period),
            PaulaWrite::Volume(MAX_INSTRUMENT_VOLUME),
            PaulaWrite::DmaOn,
            silence(),
        ];
        for write in writes {
            self.write(PREVIEW_CHANNEL, write);
        }
        self.voices[PREVIEW_CHANNEL].instrument = Some(instrument);
    }

    fn send_midi(&mut self, bytes: &[u8]) {
        if self.midi_delay == 0 || bytes.len() > MAX_MIDI_BYTES {
            self.send_now(bytes);
            return;
        }
        let mut stored = [0; MAX_MIDI_BYTES];
        stored[..bytes.len()].copy_from_slice(bytes);
        self.midi_pending.push_back(DelayedMidiMessage {
            due: self.frames_rendered + self.midi_delay,
            bytes: stored,
            len: bytes.len(),
        });
    }

    fn start_midi_note(
        &mut self,
        track: usize,
        channel: u8,
        note: i32,
        volume: u8,
        suppress_off: bool,
    ) {
        if self.is_muted(track) || self.midi_output.is_none() {
            return;
        }
        let note = note.clamp(0, MAX_DATA as i32) as u8;
        let velocity = (volume as u32 * MAX_DATA as u32 / MAX_INSTRUMENT_VOLUME as u32)
            .clamp(1, MAX_DATA as u32) as u8;
        let channel = wire_channel(channel);
        self.send_midi(&[NOTE_ON | channel, note, velocity]);
        if let Some(sounding) = self.midi_notes.get_mut(track) {
            *sounding = Some(SoundingMidiNote {
                channel,
                note,
                suppress_off,
            });
        }
    }

    fn end_midi_note(&mut self, track: usize) {
        let Some(sounding) = self.midi_notes.get_mut(track).and_then(Option::take) else {
            return;
        };
        if !sounding.suppress_off {
            self.send_midi(&[NOTE_OFF | sounding.channel, sounding.note, 0]);
        }
    }

    fn release(&mut self, track: usize) {
        self.end_midi_note(track);
        self.release_voice(track);
    }

    fn release_voice(&mut self, track: usize) {
        self.write(track, PaulaWrite::DmaOff);
        if let Some(voice) = self.voices.get_mut(track) {
            voice.period = None;
            voice.target = None;
        }
        if let Some(hold) = self.holds.get_mut(track) {
            *hold = Hold::default();
        }
    }

    fn write(&mut self, channel: usize, write: PaulaWrite) {
        if !self.is_muted(channel) {
            self.renderer.write(channel, write);
        }
    }

    fn is_muted(&self, track: usize) -> bool {
        return self.muted_tracks.get(track).copied().unwrap_or(false);
    }

    fn release_all(&mut self) {
        for channel in 0..=PREVIEW_CHANNEL {
            self.release(channel);
        }
    }
}

const SAMPLE_OFFSET_STEP: usize = 256;
const BENDER_STEP: u16 = 8;

// channels are 1 to 16 here and 0 to 15 on the wire
fn wire_channel(channel: u8) -> u8 {
    return channel.saturating_sub(1).min(MIDI_CHANNELS - 1);
}

fn silence() -> PaulaWrite {
    return PaulaWrite::Sample {
        sample: SILENCE.clone(),
        start: 0,
        len: SILENCE.data.len(),
    };
}

// 80 to FF are negative, 00 the centre
fn bender_from_argument(argument: u8) -> u16 {
    let value = argument as i8 as i32;
    let bender = if value >= 0 {
        BENDER_CENTRE as i32 + value * (BENDER_MAX - BENDER_CENTRE) as i32 / MAX_DATA as i32
    } else {
        BENDER_CENTRE as i32 + value * (BENDER_CENTRE as i32 / 128)
    };
    return bender as u16;
}

struct NoteOn {
    note: OctamedicNote,
    instrument: Option<InstrumentId>,
    volume: Option<u8>,
    // false to leave the sample voice alone, with the note only sent to MIDI
    plays_sample: bool,
    // bytes into the played octave copy
    start_offset: usize,
}

impl NoteOn {
    fn new(note: OctamedicNote, instrument: Option<InstrumentId>) -> Self {
        return Self {
            note,
            instrument,
            volume: None,
            plays_sample: true,
            start_offset: 0,
        };
    }
}

// the line's command, which a track only has until its next line
#[derive(Clone, Copy, Default)]
struct LineEffect {
    sampled: Option<SampledAction>,
    midi: Option<MidiAction>,
    argument: u8,
    note: u8,
}

// what outlasts a line on a channel
#[derive(Clone, Copy)]
struct Voice {
    // the instrument it was last started with, None for a preview
    instrument: Option<InstrumentId>,
    // None until a note has played
    period: Option<Period>,
    // where a portamento slides to
    target: Option<Period>,
    portamento_speed: u8,
    bender: u16,
}

impl Default for Voice {
    fn default() -> Self {
        return Self {
            instrument: None,
            period: None,
            target: None,
            portamento_speed: 0,
            bender: BENDER_CENTRE,
        };
    }
}

#[derive(Clone, Copy)]
struct Position {
    sequence_index: usize,
    pattern: PatternId,
    row: usize,
}

struct Clock {
    tick: u32,
}

const MAX_MIDI_BYTES: usize = 3;
// MIDI clock is 24 pulses to a beat
const CLOCK_PULSES_PER_BEAT: f64 = 24.0;

struct DelayedMidiMessage {
    due: u64,
    bytes: [u8; MAX_MIDI_BYTES],
    len: usize,
}

#[derive(Clone, Copy)]
struct SoundingMidiNote {
    channel: u8,
    note: u8,
    suppress_off: bool,
}

#[derive(Clone, Copy, Default)]
struct Hold {
    // None without a hold, or once decayed
    ticks_left: Option<u32>,
    decay: u8,
    // the next line has a -|-
    paused: bool,
    // run out and decayed to nothing, which is the end of the note
    ended: bool,
}

impl Hold {
    fn new(hold: u8, decay: u8) -> Self {
        return Self {
            ticks_left: (hold > 0).then_some(hold as u32),
            decay,
            paused: false,
            ended: false,
        };
    }
}

// both sides become their average, so a channel panned to one side comes out of both at half
fn mix_to_mono(out: &mut [f32], channels: usize) {
    if channels < 2 {
        return;
    }
    for frame in out.chunks_exact_mut(channels) {
        let middle = (frame[0] + frame[1]) / 2.0;
        frame[0] = middle;
        frame[1] = middle;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Mutex,
        mpsc::{self, Sender},
    };

    use super::*;
    use crate::{
        data::{
            command::{CommandId, SET_VOLUME},
            instrument::{InstrumentKind, SampleOctaves},
        },
        engine::period::{Period, note_period},
    };

    const SAMPLE_RATE: u32 = 1000;

    fn engine() -> (OctamedicEngine, Sender<EngineCommand>, Arc<EngineStatus>) {
        let (sender, receiver) = mpsc::channel();
        let status = Arc::new(EngineStatus::default());
        let engine = OctamedicEngine::new(receiver, status.clone(), SAMPLE_RATE, AmigaClock::PAL);
        return (engine, sender, status);
    }

    // ~10 ticks/s, 99.997 frames per tick
    fn tempo(ticks_per_line: u8) -> OctamedicTempo {
        let mut tempo = OctamedicTempo::new();
        tempo.primary_tempo = 25;
        tempo.lines_per_beat = 4;
        tempo.ticks_per_line = ticks_per_line;
        return tempo;
    }

    fn pattern(lines: usize, notes: &[(usize, u8)]) -> OctamedicPattern {
        let mut pattern = OctamedicPattern::new();
        pattern.lines.truncate(lines);
        for &(line, note) in notes {
            let track = &mut pattern.lines[line].tracks[0];
            track.note = OctamedicNote { value: note };
            track.instrument_id = InstrumentId(1);
        }
        return pattern;
    }

    fn instrument() -> OctamedicInstrument {
        let mut instrument = OctamedicInstrument::new("test");
        instrument.kind = InstrumentKind::Sample(Arc::new(OctamedicSample {
            data: vec![127; 4],
            repeat: Some((0, 4)),
            octaves: SampleOctaves::One,
        }));
        return instrument;
    }

    fn run(engine: &mut OctamedicEngine, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0; frames];
        engine.process(&mut out, 1);
        return out;
    }

    #[test]
    fn start_row() {
        let (mut engine, commands, status) = engine();
        commands.send(EngineCommand::SetTempo(tempo(3))).unwrap();
        commands
            .send(EngineCommand::SetPattern {
                id: PatternId(0),
                pattern: Arc::new(pattern(4, &[])),
            })
            .unwrap();
        for (row, starts_at) in [(2, 2), (10, 3)] {
            commands
                .send(EngineCommand::PlayPattern {
                    pattern: PatternId(0),
                    row,
                    looping: false,
                })
                .unwrap();
            run(&mut engine, 1);
            assert_eq!(status.row(), starts_at, "from line {row}");
        }
    }

    #[test]
    fn row_advance() {
        let (mut engine, commands, status) = engine();
        commands.send(EngineCommand::SetTempo(tempo(3))).unwrap();
        commands
            .send(EngineCommand::SetPattern {
                id: PatternId(0),
                pattern: Arc::new(pattern(4, &[])),
            })
            .unwrap();
        commands
            .send(EngineCommand::PlayPattern {
                pattern: PatternId(0),
                row: 0,
                looping: false,
            })
            .unwrap();
        run(&mut engine, 299);
        assert_eq!(status.row(), 0);
        run(&mut engine, 2);
        assert_eq!(status.row(), 1);
        run(&mut engine, 300);
        assert_eq!(status.row(), 2);
    }

    #[test]
    fn note_timing() {
        let (mut engine, commands, _) = engine();
        commands.send(EngineCommand::SetTempo(tempo(2))).unwrap();
        commands
            .send(EngineCommand::SetInstrument {
                id: InstrumentId(1),
                instrument: Some(instrument()),
            })
            .unwrap();
        commands
            .send(EngineCommand::SetPattern {
                id: PatternId(0),
                pattern: Arc::new(pattern(2, &[(1, 13)])),
            })
            .unwrap();
        commands
            .send(EngineCommand::PlayPattern {
                pattern: PatternId(0),
                row: 0,
                looping: true,
            })
            .unwrap();
        let out = run(&mut engine, 250);
        assert!(out[..200].iter().all(|&sample| sample == 0.0));
        assert!(out[200..].iter().all(|&sample| sample != 0.0));
    }

    #[test]
    fn song_end() {
        let (mut engine, commands, status) = engine();
        commands.send(EngineCommand::SetTempo(tempo(1))).unwrap();
        for id in 0..2 {
            commands
                .send(EngineCommand::SetPattern {
                    id: PatternId(id),
                    pattern: Arc::new(pattern(2, &[])),
                })
                .unwrap();
        }
        commands
            .send(EngineCommand::SetSequence {
                sequence: vec![PatternId(1), PatternId(0)],
            })
            .unwrap();
        commands
            .send(EngineCommand::PlaySong {
                sequence_start: 0,
                row: 0,
                looping: false,
            })
            .unwrap();
        run(&mut engine, 250);
        assert_eq!(
            (status.sequence_index(), status.pattern(), status.row()),
            (1, 0, 0)
        );
        assert_eq!(status.play_mode(), PlayMode::Song);
        run(&mut engine, 200);
        assert_eq!(status.play_mode(), PlayMode::Paused);
    }

    #[derive(Clone, Default)]
    struct Recorder {
        writes: Arc<Mutex<Vec<(usize, PaulaWrite)>>>,
        filters: Arc<Mutex<Vec<bool>>>,
    }

    impl Renderer for Recorder {
        fn write(&mut self, channel: usize, write: PaulaWrite) {
            self.writes.lock().unwrap().push((channel, write));
        }

        fn set_filter(&mut self, on: bool) {
            self.filters.lock().unwrap().push(on);
        }

        fn render(&mut self, _out: &mut [f32], _channels: usize) {}
    }

    fn recording_engine() -> (OctamedicEngine, Sender<EngineCommand>, Recorder) {
        let (sender, receiver) = mpsc::channel();
        let status = Arc::new(EngineStatus::default());
        let recorder = Recorder::default();
        let renderer = Box::new(recorder.clone());
        let engine = OctamedicEngine::with_renderer(receiver, status, SAMPLE_RATE, renderer);
        return (engine, sender, recorder);
    }

    // note on track 0, returns channel 0's writes
    fn note_writes(instrument: OctamedicInstrument, note: u8) -> Vec<PaulaWrite> {
        let (mut engine, commands, recorder) = recording_engine();
        commands
            .send(EngineCommand::SetInstrument {
                id: InstrumentId(1),
                instrument: Some(instrument),
            })
            .unwrap();
        commands
            .send(EngineCommand::PlayNote {
                track: 0,
                note: OctamedicNote { value: note },
                instrument: InstrumentId(1),
            })
            .unwrap();
        run(&mut engine, 1);
        return recorder
            .writes
            .lock()
            .unwrap()
            .iter()
            .filter(|(channel, _)| *channel == 0)
            .map(|(_, write)| write.clone())
            .collect();
    }

    #[test]
    fn play_sample_plays_just_the_range_once() {
        let (mut engine, commands, recorder) = recording_engine();
        let id = InstrumentId(1);
        // 4 bytes long
        let instrument = instrument();
        let sample = instrument.sample().cloned().unwrap();
        let set = EngineCommand::SetInstrument {
            id,
            instrument: Some(instrument),
        };
        commands.send(set).unwrap();
        let note = OctamedicNote { value: 13 };
        // past the end is cut short, and all of it past the end plays nothing. so does an
        // instrument that isn't there
        let plays = [
            (id, 1..3),
            (id, 2..9),
            (id, 100..200),
            (InstrumentId(2), 0..4),
        ];
        for (instrument, range) in plays {
            let command = EngineCommand::PlaySample {
                instrument,
                range,
                note,
            };
            commands.send(command).unwrap();
        }
        run(&mut engine, 1);
        let preview = channel_writes(&recorder, PREVIEW_CHANNEL);
        let played: Vec<(usize, usize)> = preview
            .iter()
            .filter_map(|write| match write {
                PaulaWrite::Sample {
                    sample: played,
                    start,
                    len,
                } if Arc::ptr_eq(played, &sample) => Some((*start, *len)),
                _ => None,
            })
            .collect();
        assert_eq!(played, [(1, 2), (2, 2)]);
        assert!(preview.contains(&PaulaWrite::Period(note_period(13, 0, 0))));
        // no loop: silence takes over at the end
        let silence = PaulaWrite::Sample {
            sample: SILENCE.clone(),
            start: 0,
            len: SILENCE.data.len(),
        };
        assert_eq!(preview.last(), Some(&silence));
        // the song's tracks aren't touched
        assert!(channel_writes(&recorder, 0).is_empty());
    }

    #[test]
    fn status_follows_the_active_instruments_voice() {
        let (mut engine, commands, status) = engine();
        let mut long = instrument();
        long.kind = InstrumentKind::Sample(Arc::new(OctamedicSample {
            data: vec![1; 50_000],
            repeat: None,
            octaves: SampleOctaves::One,
        }));
        for id in [InstrumentId(1), InstrumentId(2)] {
            let instrument = Some(long.clone());
            commands
                .send(EngineCommand::SetInstrument { id, instrument })
                .unwrap();
        }
        let note = OctamedicNote { value: 13 };
        let play_sample = EngineCommand::PlaySample {
            instrument: InstrumentId(1),
            range: 20_000..50_000,
            note,
        };
        commands.send(play_sample).unwrap();
        let play_note = EngineCommand::PlayNote {
            track: 3,
            note,
            instrument: InstrumentId(2),
        };
        commands.send(play_note).unwrap();
        run(&mut engine, 64);
        assert_eq!(status.sample_position(), None);
        commands
            .send(EngineCommand::SetActiveInstrument(InstrumentId(1)))
            .unwrap();
        run(&mut engine, 64);
        let first = status.sample_position().unwrap();
        assert!(first > 20_000, "{first}");
        run(&mut engine, 64);
        let later = status.sample_position().unwrap();
        assert!(later > first, "{later} {first}");
        commands
            .send(EngineCommand::SetActiveInstrument(InstrumentId(2)))
            .unwrap();
        run(&mut engine, 64);
        let other = status.sample_position().unwrap();
        assert!(other < 20_000, "{other}");
        commands
            .send(EngineCommand::ReleaseNote { track: 3 })
            .unwrap();
        run(&mut engine, 64);
        assert_eq!(status.sample_position(), None);
    }

    #[test]
    fn preview_plays_without_an_instrument() {
        let (mut engine, commands, recorder) = recording_engine();
        let sample = instrument().sample().cloned().unwrap();
        let note = OctamedicNote { value: 13 };
        commands
            .send(EngineCommand::Preview(Some((sample, note))))
            .unwrap();
        commands.send(EngineCommand::Preview(None)).unwrap();
        run(&mut engine, 1);
        let preview = channel_writes(&recorder, PREVIEW_CHANNEL);
        assert!(preview.contains(&PaulaWrite::Period(note_period(13, 0, 0))));
        assert_eq!(preview.last(), Some(&PaulaWrite::DmaOff));
        assert!(channel_writes(&recorder, 0).is_empty());
    }

    // copies of 2, 4 and 8 bytes
    fn three_octave_instrument() -> OctamedicInstrument {
        let mut instrument = OctamedicInstrument::new("bass");
        instrument.kind = InstrumentKind::Sample(Arc::new(OctamedicSample {
            data: (0..14).collect(),
            repeat: None,
            octaves: SampleOctaves::Three,
        }));
        return instrument;
    }

    #[test]
    fn multi_octave_notes_play_their_copy() {
        // C-1 on a 3 octave sample is the longest copy, 8 bytes from byte 6, at C-1's period
        let writes = note_writes(three_octave_instrument(), 1);
        assert!(writes.iter().any(|write| matches!(
            write,
            PaulaWrite::Sample {
                start: 6,
                len: 8,
                ..
            }
        )));
        assert!(writes.contains(&PaulaWrite::Period(Period(856))));
    }

    #[test]
    fn notes_above_octave_6_play_like_octave_6() {
        // C-8 plays like C-6: the shortest copy, 2 bytes from the start, at C-3's period
        let writes = note_writes(three_octave_instrument(), 85);
        assert!(writes.iter().any(|write| matches!(
            write,
            PaulaWrite::Sample {
                start: 0,
                len: 2,
                ..
            }
        )));
        assert!(writes.contains(&PaulaWrite::Period(Period(214))));
    }

    #[test]
    fn note_writes_order() {
        let instrument = instrument();
        let sample = instrument.sample().cloned().unwrap();
        let writes = note_writes(instrument, 13);
        assert_eq!(
            writes,
            vec![
                PaulaWrite::DmaOff,
                PaulaWrite::Sample {
                    sample: sample.clone(),
                    start: 0,
                    len: 4,
                },
                PaulaWrite::Period(Period(428)),
                PaulaWrite::Volume(64),
                PaulaWrite::DmaOn,
                PaulaWrite::Sample {
                    sample,
                    start: 0,
                    len: 4,
                },
            ]
        );
    }

    #[test]
    fn note_periods() {
        let period = |note| {
            note_writes(instrument(), note)
                .into_iter()
                .find_map(|write| match write {
                    PaulaWrite::Period(period) => Some(period),
                    _ => None,
                })
        };
        assert_eq!(period(1), Some(Period(856)));
        assert_eq!(period(13), Some(Period(428)));
        assert_eq!(period(25), Some(Period(214)));
    }

    #[test]
    fn one_shot() {
        let mut instrument = instrument();
        instrument.kind = InstrumentKind::Sample(Arc::new(OctamedicSample {
            data: vec![127; 6],
            repeat: None,
            octaves: SampleOctaves::One,
        }));
        let writes = note_writes(instrument, 13);
        assert!(matches!(
            &writes[1],
            PaulaWrite::Sample {
                start: 0,
                len: 6,
                ..
            }
        ));
        assert_eq!(
            writes.last(),
            Some(&PaulaWrite::Sample {
                sample: SILENCE.clone(),
                start: 0,
                len: 2,
            })
        );
    }

    #[test]
    fn looped() {
        let mut instrument = instrument();
        let sample = Arc::new(OctamedicSample {
            data: vec![127; 10],
            repeat: Some((2, 6)),
            octaves: SampleOctaves::One,
        });
        instrument.kind = InstrumentKind::Sample(sample.clone());
        let writes = note_writes(instrument, 13);
        assert_eq!(
            writes[1],
            PaulaWrite::Sample {
                sample: sample.clone(),
                start: 0,
                len: 6,
            }
        );
        assert_eq!(
            writes.last(),
            Some(&PaulaWrite::Sample {
                sample,
                start: 2,
                len: 4,
            })
        );
    }

    #[test]
    fn finetune() {
        let mut tuned = instrument();
        tuned.finetune = -8;
        let periods: Vec<Period> = note_writes(tuned, 13)
            .into_iter()
            .filter_map(|write| match write {
                PaulaWrite::Period(period) => Some(period),
                _ => None,
            })
            .collect();
        assert_eq!(periods, vec![Period(453)]);
    }

    #[test]
    fn output_volume() {
        let (mut engine, commands, _) = engine();
        commands
            .send(EngineCommand::SetInstrument {
                id: InstrumentId(1),
                instrument: Some(instrument()),
            })
            .unwrap();
        commands
            .send(EngineCommand::PlayNote {
                track: 0,
                note: OctamedicNote { value: 13 },
                instrument: InstrumentId(1),
            })
            .unwrap();
        let full = run(&mut engine, 1)[0];
        // already playing note should drop too
        commands.send(EngineCommand::SetOutputVolume(16)).unwrap();
        let quarter = run(&mut engine, 1)[0];
        assert!(full > 0.0);
        assert!((quarter - full / 4.0).abs() < 1e-6, "{full} {quarter}");
    }

    #[test]
    fn mono_plays_a_left_track_on_both_sides() {
        let (mut engine, commands, _) = engine();
        commands
            .send(EngineCommand::SetInstrument {
                id: InstrumentId(1),
                instrument: Some(instrument()),
            })
            .unwrap();
        play_note(&commands, 0);
        let mut stereo = [0.0; 2];
        engine.process(&mut stereo, 2);
        commands.send(EngineCommand::SetMono(true)).unwrap();
        let mut mono = [0.0; 2];
        engine.process(&mut mono, 2);
        let [left, right] = stereo;
        assert!(left > 0.0);
        assert_eq!(right, 0.0);
        assert_eq!(mono, [left / 2.0; 2]);
    }

    #[test]
    fn previews_play_at_the_preview_volume() {
        let preview_writes = |volume: Option<u8>| {
            let (mut engine, commands, recorder) = recording_engine();
            if let Some(volume) = volume {
                commands
                    .send(EngineCommand::SetPreviewVolume(volume))
                    .unwrap();
            }
            let sample = Arc::new(OctamedicSample {
                data: vec![1, 2, 3, 4],
                repeat: None,
                octaves: SampleOctaves::One,
            });
            commands
                .send(EngineCommand::Preview(Some((
                    sample,
                    OctamedicNote { value: 13 },
                ))))
                .unwrap();
            run(&mut engine, 1);
            return channel_writes(&recorder, PREVIEW_CHANNEL);
        };
        let volumes = |writes: Vec<PaulaWrite>| {
            writes
                .into_iter()
                .filter_map(|write| match write {
                    PaulaWrite::Volume(volume) => Some(volume),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(volumes(preview_writes(None)), [64]);
        assert_eq!(volumes(preview_writes(Some(20))), [20]);
        assert_eq!(volumes(preview_writes(Some(200))), [64]);
    }

    #[test]
    fn a_clock_pulse_goes_out_every_tick_when_send_sync_is_on() {
        let (mut engine, commands, _) = engine();
        let (sink, pulses) = std::sync::mpsc::channel::<Vec<u8>>();
        commands
            .send(EngineCommand::SetMidiOutput(Some(Box::new(sink))))
            .unwrap();
        run(&mut engine, 1);
        assert!(pulses.try_iter().next().is_none());
        commands.send(EngineCommand::SetSendSync(true)).unwrap();
        let frames = SAMPLE_RATE as usize * 2;
        let mut out = vec![0.0; frames];
        engine.process(&mut out, 1);
        let sent: Vec<Vec<u8>> = pulses.try_iter().collect();
        let per_tick = engine.frames_per_tick();
        let expected = (frames as f64 / per_tick).ceil() as usize;
        assert!(sent.iter().all(|bytes| bytes == &[CLOCK]));
        assert!(
            sent.len().abs_diff(expected) <= 1,
            "{} of {expected}",
            sent.len()
        );
        commands.send(EngineCommand::SetSendSync(false)).unwrap();
        run(&mut engine, frames);
        assert!(pulses.try_iter().next().is_none());
    }

    #[test]
    fn clock_pulses_keep_to_24_a_beat_at_any_tempo() {
        let (mut engine, commands, _) = engine();
        let (sink, pulses) = std::sync::mpsc::channel::<Vec<u8>>();
        commands
            .send(EngineCommand::SetMidiOutput(Some(Box::new(sink))))
            .unwrap();
        commands.send(EngineCommand::SetSendSync(true)).unwrap();
        // 4 lines a beat and 3 ticks a line is 12 ticks a beat, so 2 pulses a tick
        commands.send(EngineCommand::SetTempo(tempo(3))).unwrap();
        run(&mut engine, 1);
        pulses.try_iter().for_each(drop);
        let frames = SAMPLE_RATE as usize * 2;
        run(&mut engine, frames);
        let ticks = frames as f64 / engine.frames_per_tick();
        let sent = pulses.try_iter().count() as f64;
        assert!(
            (sent - 2.0 * ticks).abs() <= 3.0,
            "{sent} for {ticks} ticks"
        );
    }

    #[test]
    fn a_queued_note_off_still_reaches_the_old_port_when_the_output_changes() {
        let (mut engine, commands, sent) = midi_engine(|i| i.midi.channel = Some(1));
        commands.send(EngineCommand::SetMidiOffset(50)).unwrap();
        play_note(&commands, 0);
        run(&mut engine, 60);
        sent.try_iter().for_each(drop);
        commands
            .send(EngineCommand::ReleaseNote { track: 0 })
            .unwrap();
        run(&mut engine, 5);
        assert!(sent.try_iter().next().is_none());
        commands.send(EngineCommand::SetMidiOutput(None)).unwrap();
        run(&mut engine, 1);
        assert_eq!(sent.try_iter().collect::<Vec<_>>(), [vec![0x80, 48, 0]]);
    }

    #[test]
    fn output_volume_kept() {
        let (mut engine, commands, _) = engine();
        commands.send(EngineCommand::SetOutputVolume(10)).unwrap();
        commands.send(EngineCommand::SetMasterVolume(64)).unwrap();
        run(&mut engine, 1);
        assert_eq!(engine.output_volume, 10);
    }

    fn play_note(commands: &Sender<EngineCommand>, track: usize) {
        commands
            .send(EngineCommand::PlayNote {
                track,
                note: OctamedicNote { value: 13 },
                instrument: InstrumentId(1),
            })
            .unwrap();
    }

    // the sink's end is what the engine sent; the instrument is in slot 1
    fn midi_engine(
        configure: impl FnOnce(&mut OctamedicInstrument),
    ) -> (
        OctamedicEngine,
        Sender<EngineCommand>,
        mpsc::Receiver<Vec<u8>>,
    ) {
        let (mut engine, commands, _) = engine();
        let (sink, sent) = mpsc::channel::<Vec<u8>>();
        let mut instrument = instrument();
        configure(&mut instrument);
        commands
            .send(EngineCommand::SetInstrument {
                id: InstrumentId(1),
                instrument: Some(instrument),
            })
            .unwrap();
        commands
            .send(EngineCommand::SetMidiOutput(Some(Box::new(sink))))
            .unwrap();
        run(&mut engine, 1);
        return (engine, commands, sent);
    }

    #[test]
    fn a_note_on_a_midi_instrument_goes_out_on_its_channel() {
        let (mut engine, commands, sent) = midi_engine(|i| i.midi.channel = Some(2));
        play_note(&commands, 0);
        run(&mut engine, 1);
        assert_eq!(sent.try_iter().collect::<Vec<_>>(), [vec![0x91, 48, 127]]);
        commands
            .send(EngineCommand::ReleaseNote { track: 0 })
            .unwrap();
        run(&mut engine, 1);
        assert_eq!(sent.try_iter().collect::<Vec<_>>(), [vec![0x81, 48, 0]]);
        commands
            .send(EngineCommand::ReleaseNote { track: 0 })
            .unwrap();
        run(&mut engine, 1);
        assert!(sent.try_iter().next().is_none());
    }

    #[test]
    fn a_new_note_ends_the_one_before_it() {
        let (mut engine, commands, sent) = midi_engine(|i| i.midi.channel = Some(1));
        play_note(&commands, 0);
        play_note(&commands, 0);
        run(&mut engine, 1);
        let sent: Vec<_> = sent.try_iter().collect();
        assert_eq!(
            sent,
            [vec![0x90, 48, 127], vec![0x80, 48, 0], vec![0x90, 48, 127]]
        );
    }

    #[test]
    fn no_midi_sends_no_notes() {
        let (mut engine, commands, sent) = midi_engine(|_| {});
        play_note(&commands, 0);
        commands
            .send(EngineCommand::ReleaseNote { track: 0 })
            .unwrap();
        run(&mut engine, 1);
        assert!(sent.try_iter().next().is_none());
    }

    #[test]
    fn suppressed_note_offs_are_not_sent() {
        let (mut engine, commands, sent) = midi_engine(|i| {
            i.midi.channel = Some(3);
            i.midi.suppress_note_off = true;
        });
        play_note(&commands, 0);
        commands
            .send(EngineCommand::ReleaseNote { track: 0 })
            .unwrap();
        run(&mut engine, 1);
        assert_eq!(sent.try_iter().collect::<Vec<_>>(), [vec![0x92, 48, 127]]);
    }

    #[test]
    fn a_midi_instrument_with_no_sample_still_sends_its_notes() {
        let (mut engine, commands, sent) = midi_engine(|i| {
            i.midi.channel = Some(1);
            i.kind = InstrumentKind::Empty;
        });
        play_note(&commands, 0);
        run(&mut engine, 1);
        assert_eq!(sent.try_iter().collect::<Vec<_>>(), [vec![0x90, 48, 127]]);
    }

    #[test]
    fn changing_the_output_lets_go_of_the_old_ports_notes() {
        let (mut engine, commands, sent) = midi_engine(|i| i.midi.channel = Some(2));
        play_note(&commands, 0);
        run(&mut engine, 1);
        sent.try_iter().for_each(drop);
        commands.send(EngineCommand::SetMidiOutput(None)).unwrap();
        run(&mut engine, 1);
        assert_eq!(
            sent.try_iter().collect::<Vec<_>>(),
            [vec![0x81, 48, 0], vec![0xB1, ALL_NOTES_OFF, 0]]
        );
    }

    #[test]
    fn muting_a_track_ends_its_midi_note() {
        let (mut engine, commands, sent) = midi_engine(|i| i.midi.channel = Some(1));
        play_note(&commands, 0);
        run(&mut engine, 1);
        sent.try_iter().for_each(drop);
        commands
            .send(EngineCommand::SetTrackMuted {
                track: 0,
                muted: true,
            })
            .unwrap();
        run(&mut engine, 1);
        assert_eq!(sent.try_iter().collect::<Vec<_>>(), [vec![0x80, 48, 0]]);
    }

    // the velocities a one track pattern sends, from cells of (line, instrument, volume command)
    fn pattern_velocities(volume: u8, cells: &[(usize, InstrumentId, Option<u8>)]) -> Vec<u8> {
        let (mut engine, commands, sent) = midi_engine(|i| {
            i.midi.channel = Some(1);
            i.volume = volume;
            i.kind = InstrumentKind::Empty;
        });
        let mut block = pattern(4, &[]);
        for &(line, instrument, command) in cells {
            let track = &mut block.lines[line].tracks[0];
            track.note.value = 13;
            track.instrument_id = instrument;
            if let Some(argument) = command {
                track.command_id = CommandId(SET_VOLUME);
                track.command_value = argument;
            }
        }
        commands.send(EngineCommand::SetTempo(tempo(1))).unwrap();
        commands
            .send(EngineCommand::SetPattern {
                id: PatternId(0),
                pattern: Arc::new(block),
            })
            .unwrap();
        commands
            .send(EngineCommand::PlayPattern {
                pattern: PatternId(0),
                row: 0,
                looping: false,
            })
            .unwrap();
        run(&mut engine, 2000);
        return sent
            .try_iter()
            .filter(|message| message[0] == 0x90)
            .map(|message| message[2])
            .collect();
    }

    #[test]
    fn a_volume_command_is_the_velocity_of_a_midi_note_on_its_line() {
        let with_command = pattern_velocities(64, &[(0, InstrumentId(1), Some(0))]);
        assert_eq!(with_command, [1]);
        assert_eq!(pattern_velocities(64, &[(0, InstrumentId(1), None)]), [127]);
    }

    #[test]
    fn a_midi_note_without_an_instrument_number_keeps_the_tracks_volume() {
        let velocities = pattern_velocities(
            32,
            &[(0, InstrumentId(1), None), (1, InstrumentId(0), None)],
        );
        assert_eq!(velocities, [63, 63]);
    }

    fn jump_engine(mode_song: bool) -> (OctamedicEngine, Sender<EngineCommand>, Arc<EngineStatus>) {
        let (mut engine, commands, status) = engine();
        commands.send(EngineCommand::SetTempo(tempo(2))).unwrap();
        commands
            .send(EngineCommand::SetInstrument {
                id: InstrumentId(1),
                instrument: Some(instrument()),
            })
            .unwrap();
        for id in 0..2 {
            commands
                .send(EngineCommand::SetPattern {
                    id: PatternId(id),
                    pattern: Arc::new(pattern(8, if id == 0 { &[(0, 13)] } else { &[] })),
                })
                .unwrap();
        }
        commands
            .send(EngineCommand::SetSequence {
                sequence: vec![PatternId(0), PatternId(1)],
            })
            .unwrap();
        let play = if mode_song {
            EngineCommand::PlaySong {
                sequence_start: 0,
                row: 0,
                looping: true,
            }
        } else {
            EngineCommand::PlayPattern {
                pattern: PatternId(0),
                row: 0,
                looping: true,
            }
        };
        commands.send(play).unwrap();
        run(&mut engine, 250);
        return (engine, commands, status);
    }

    #[test]
    fn a_jump_keeps_held_notes_sounding() {
        let (mut engine, commands, status) = jump_engine(false);
        assert!(engine.voices[0].instrument.is_some());
        for (pattern, row) in [(PatternId(0), 5), (PatternId(1), 3)] {
            commands
                .send(EngineCommand::Jump {
                    sequence_index: 0,
                    pattern,
                    row,
                })
                .unwrap();
            let out = run(&mut engine, 50);
            assert_eq!((status.pattern(), status.row()), (pattern.0 as usize, row));
            assert!(engine.voices[0].instrument.is_some());
            assert!(engine.track_instruments[0].is_some());
            assert!(out.iter().all(|&sample| sample != 0.0));
        }
    }

    #[test]
    fn a_jump_plays_the_new_row_on_the_next_tick() {
        let (mut engine, commands, status) = jump_engine(false);
        commands
            .send(EngineCommand::Jump {
                sequence_index: 0,
                pattern: PatternId(0),
                row: 0,
            })
            .unwrap();
        run(&mut engine, 1);
        assert_eq!(status.row(), 0);
        assert_eq!(engine.clock.as_ref().map(|clock| clock.tick), Some(0));
        run(&mut engine, 60);
        assert_eq!(status.row(), 0);
        assert_eq!(engine.clock.as_ref().map(|clock| clock.tick), Some(1));
    }

    #[test]
    fn a_jump_while_stopped_does_nothing() {
        let (mut engine, commands, status) = engine();
        commands
            .send(EngineCommand::SetPattern {
                id: PatternId(0),
                pattern: Arc::new(pattern(4, &[])),
            })
            .unwrap();
        commands
            .send(EngineCommand::Jump {
                sequence_index: 0,
                pattern: PatternId(0),
                row: 2,
            })
            .unwrap();
        run(&mut engine, 10);
        assert_eq!(status.play_mode(), PlayMode::Paused);
        assert_eq!(status.row(), 0);
        assert!(engine.clock.is_none());
    }

    #[test]
    fn a_jump_past_the_end_clamps() {
        let (mut engine, commands, status) = jump_engine(false);
        commands
            .send(EngineCommand::Jump {
                sequence_index: 0,
                pattern: PatternId(1),
                row: 100,
            })
            .unwrap();
        run(&mut engine, 1);
        assert_eq!((status.pattern(), status.row()), (1, 7));
    }

    #[test]
    fn a_jump_in_a_song_sets_the_sequence_index() {
        let (mut engine, commands, status) = jump_engine(true);
        commands
            .send(EngineCommand::Jump {
                sequence_index: 1,
                pattern: PatternId(1),
                row: 2,
            })
            .unwrap();
        run(&mut engine, 1);
        assert_eq!(
            (status.sequence_index(), status.pattern(), status.row()),
            (1, 1, 2)
        );
        assert_eq!(status.play_mode(), PlayMode::SongLoop);
        assert!(engine.voices[0].instrument.is_some());
    }

    fn switch_engine(
        song: bool,
    ) -> (
        OctamedicEngine,
        Sender<EngineCommand>,
        Arc<EngineStatus>,
        mpsc::Receiver<Vec<u8>>,
    ) {
        let (mut engine, commands, sent) = midi_engine(|i| i.midi.channel = Some(1));
        let status = engine.status.clone();
        commands.send(EngineCommand::SetTempo(tempo(3))).unwrap();
        let lines = [8, 4];
        for id in 0..2 {
            commands
                .send(EngineCommand::SetPattern {
                    id: PatternId(id),
                    pattern: Arc::new(pattern(lines[id as usize], &[(0, 13), (1, 13), (2, 13)])),
                })
                .unwrap();
        }
        commands
            .send(EngineCommand::SetSequence {
                sequence: vec![PatternId(0), PatternId(1)],
            })
            .unwrap();
        commands
            .send(if song {
                EngineCommand::PlaySong {
                    sequence_start: 0,
                    row: 0,
                    looping: true,
                }
            } else {
                EngineCommand::PlayPattern {
                    pattern: PatternId(0),
                    row: 0,
                    looping: true,
                }
            })
            .unwrap();
        run(&mut engine, 1);
        run(&mut engine, 100);
        sent.try_iter().for_each(drop);
        return (engine, commands, status, sent);
    }

    fn switch_to(commands: &Sender<EngineCommand>, sequence_index: usize, id: u8) {
        commands
            .send(EngineCommand::SwitchBlock {
                sequence_index,
                pattern: PatternId(id),
            })
            .unwrap();
    }

    #[test]
    fn a_block_switch_keeps_the_row_and_tick_and_doesnt_retrigger() {
        let (mut engine, commands, status, sent) = switch_engine(false);
        let tick = engine.clock.as_ref().map(|clock| clock.tick);
        let owed = engine.frames_until_tick;
        switch_to(&commands, 0, 1);
        run(&mut engine, 1);
        assert_eq!((status.pattern(), status.row()), (1, 0));
        assert_eq!(engine.clock.as_ref().map(|clock| clock.tick), tick);
        assert!((engine.frames_until_tick - owed).abs() < 2.0);
        run(&mut engine, 100);
        assert_eq!(status.row(), 0);
        assert!(sent.try_iter().next().is_none());
        run(&mut engine, 100);
        assert_eq!((status.pattern(), status.row()), (1, 1));
        assert_eq!(
            sent.try_iter().collect::<Vec<_>>(),
            [vec![0x80, 48, 0], vec![0x90, 48, 127]]
        );
    }

    #[test]
    fn a_block_switch_keeps_held_notes_sounding() {
        let (mut engine, commands, _, _) = switch_engine(false);
        assert!(engine.voices[0].instrument.is_some());
        switch_to(&commands, 0, 1);
        let out = run(&mut engine, 20);
        assert!(engine.voices[0].instrument.is_some());
        assert!(engine.track_instruments[0].is_some());
        assert!(out.iter().all(|&sample| sample != 0.0));
    }

    #[test]
    fn a_block_switch_while_stopped_does_nothing() {
        let (mut engine, commands, status) = engine();
        commands
            .send(EngineCommand::SetPattern {
                id: PatternId(1),
                pattern: Arc::new(pattern(4, &[])),
            })
            .unwrap();
        switch_to(&commands, 0, 1);
        run(&mut engine, 10);
        assert_eq!(status.pattern(), 0);
        assert!(engine.clock.is_none());
    }

    #[test]
    fn a_block_switch_to_a_missing_block_is_ignored() {
        let (mut engine, commands, status, _) = switch_engine(true);
        switch_to(&commands, 0, 9);
        switch_to(&commands, 5, 1);
        run(&mut engine, 1);
        assert_eq!((status.sequence_index(), status.pattern()), (0, 0));
    }

    #[test]
    fn a_block_switch_clamps_the_row_to_a_shorter_block() {
        let (mut engine, commands, status, _) = switch_engine(false);
        commands
            .send(EngineCommand::Jump {
                sequence_index: 0,
                pattern: PatternId(0),
                row: 7,
            })
            .unwrap();
        run(&mut engine, 1);
        switch_to(&commands, 0, 1);
        run(&mut engine, 1);
        assert_eq!((status.pattern(), status.row()), (1, 3));
    }

    #[test]
    fn a_block_switch_in_a_song_sets_the_sequence_index_and_clears_the_queue() {
        let (mut engine, commands, status, _) = switch_engine(true);
        commands
            .send(EngineCommand::QueueSequenceIndex(Some(0)))
            .unwrap();
        switch_to(&commands, 1, 1);
        run(&mut engine, 1);
        assert_eq!(
            (status.sequence_index(), status.pattern(), status.row()),
            (1, 1, 0)
        );
        assert_eq!(engine.queued_sequence_index, None);
        assert_eq!(status.play_mode(), PlayMode::SongLoop);
    }

    #[test]
    fn a_block_switch_sends_no_midi_transport() {
        let (mut engine, commands, _, sent) = switch_engine(false);
        switch_to(&commands, 0, 1);
        run(&mut engine, 1);
        assert!(sent.try_iter().next().is_none());
    }

    #[test]
    fn a_jump_sends_no_midi_transport() {
        let (mut engine, commands, sent) = midi_engine(|_| {});
        commands
            .send(EngineCommand::SetPattern {
                id: PatternId(0),
                pattern: Arc::new(pattern(4, &[])),
            })
            .unwrap();
        commands
            .send(EngineCommand::PlayPattern {
                pattern: PatternId(0),
                row: 0,
                looping: true,
            })
            .unwrap();
        run(&mut engine, 1);
        sent.try_iter().for_each(drop);
        commands
            .send(EngineCommand::Jump {
                sequence_index: 0,
                pattern: PatternId(0),
                row: 2,
            })
            .unwrap();
        run(&mut engine, 1);
        assert!(sent.try_iter().next().is_none());
    }

    // what went out, without the clock
    fn transport(sent: &mpsc::Receiver<Vec<u8>>) -> Vec<Vec<u8>> {
        return sent.try_iter().filter(|bytes| bytes != &[CLOCK]).collect();
    }

    // plays block 0 with this many lines from `row`
    fn play_block(commands: &Sender<EngineCommand>, lines: usize, row: usize) {
        let pattern = Arc::new(pattern(lines, &[]));
        commands
            .send(EngineCommand::SetPattern {
                id: PatternId(0),
                pattern,
            })
            .unwrap();
        commands
            .send(EngineCommand::PlayPattern {
                pattern: PatternId(0),
                row,
                looping: false,
            })
            .unwrap();
    }

    // an engine sending MIDI with SEND SYNC on, at this many lines a beat
    fn sync_engine(
        lines_per_beat: u8,
    ) -> (
        OctamedicEngine,
        Sender<EngineCommand>,
        mpsc::Receiver<Vec<u8>>,
    ) {
        let (engine, commands, sent) = midi_engine(|_| {});
        let mut tempo = tempo(6);
        tempo.lines_per_beat = lines_per_beat;
        commands.send(EngineCommand::SetTempo(tempo)).unwrap();
        commands.send(EngineCommand::SetSendSync(true)).unwrap();
        return (engine, commands, sent);
    }

    #[test]
    fn start_continue_and_stop_go_out_with_send_sync() {
        let (mut engine, commands, sent) = sync_engine(4);
        play_block(&commands, 4, 0);
        run(&mut engine, 1);
        assert_eq!(transport(&sent)[0], [MIDI_START]);
        commands.send(EngineCommand::Stop).unwrap();
        run(&mut engine, 1);
        let last = transport(&sent);
        // stop, then every channel is told to let go of its notes
        assert_eq!(last[0], [MIDI_STOP]);
        assert_eq!(last.len(), 17);
        assert_eq!(last[1], [0xB0, ALL_NOTES_OFF, 0]);
        assert_eq!(last[16], [0xBF, ALL_NOTES_OFF, 0]);
        // from further down it carries on, from the position sent first
        play_block(&commands, 4, 2);
        run(&mut engine, 1);
        let carried_on = transport(&sent);
        assert_eq!(
            carried_on[..2],
            [song_position(2).to_vec(), vec![MIDI_CONTINUE]]
        );
        commands.send(EngineCommand::Stop).unwrap();
        run(&mut engine, 1);
        sent.try_iter().for_each(drop);
        commands.send(EngineCommand::Stop).unwrap();
        run(&mut engine, 1);
        assert!(transport(&sent).is_empty());
    }

    #[test]
    fn a_block_from_row_zero_starts_whatever_the_song_cursor_says() {
        let (mut engine, commands, sent) = sync_engine(4);
        let sequence = vec![PatternId(0), PatternId(0)];
        commands
            .send(EngineCommand::SetPattern {
                id: PatternId(0),
                pattern: Arc::new(pattern(4, &[])),
            })
            .unwrap();
        commands
            .send(EngineCommand::SetSequence { sequence })
            .unwrap();
        commands
            .send(EngineCommand::PlaySong {
                sequence_start: 1,
                row: 0,
                looping: false,
            })
            .unwrap();
        run(&mut engine, 1);
        commands.send(EngineCommand::Stop).unwrap();
        run(&mut engine, 1);
        sent.try_iter().for_each(drop);
        play_block(&commands, 4, 0);
        run(&mut engine, 1);
        assert_eq!(transport(&sent)[0], [MIDI_START]);
    }

    #[test]
    fn without_send_sync_only_the_notes_are_let_go_of() {
        let (mut engine, commands, sent) = midi_engine(|_| {});
        for row in [0, 2] {
            play_block(&commands, 4, row);
            run(&mut engine, 1);
            commands.send(EngineCommand::Stop).unwrap();
            run(&mut engine, 1);
        }
        let sent: Vec<_> = sent.try_iter().collect();
        // all notes off on every channel, at each stop, and nothing else
        assert_eq!(sent.len(), 32);
        let all_notes_off = |bytes: &Vec<u8>| bytes[0] & 0xF0 == 0xB0 && bytes[1] == ALL_NOTES_OFF;
        assert!(sent.iter().all(all_notes_off), "{sent:?}");
    }

    #[test]
    fn carrying_on_in_the_song_counts_the_blocks_before() {
        let (mut engine, commands, sent) = sync_engine(4);
        for (id, lines) in [(0, 4), (1, 6)] {
            commands
                .send(EngineCommand::SetPattern {
                    id: PatternId(id),
                    pattern: Arc::new(pattern(lines, &[])),
                })
                .unwrap();
        }
        let sequence = vec![PatternId(0), PatternId(1), PatternId(0)];
        commands
            .send(EngineCommand::SetSequence { sequence })
            .unwrap();
        commands
            .send(EngineCommand::PlaySong {
                sequence_start: 2,
                row: 3,
                looping: false,
            })
            .unwrap();
        run(&mut engine, 1);
        // 4 and 6 lines before, and 3 into the third, at 4 lines a beat
        assert_eq!(
            transport(&sent)[..2],
            [song_position(13).to_vec(), vec![MIDI_CONTINUE]]
        );
    }

    #[test]
    fn a_song_position_counts_16ths_of_a_beat_of_lines() {
        let position = |lines_per_beat: u8, row: usize| {
            let (mut engine, commands, sent) = sync_engine(lines_per_beat);
            play_block(&commands, 16, row);
            run(&mut engine, 1);
            return transport(&sent)[0].clone();
        };
        // a 16th is two lines at 8 a beat, and between two it's the one before
        assert_eq!(position(8, 4), song_position(2));
        assert_eq!(position(8, 5), song_position(2));
        // one a line at 4 lines a beat, and two at 2
        assert_eq!(position(4, 5), song_position(5));
        assert_eq!(position(2, 5), song_position(10));
    }

    #[test]
    fn a_positive_offset_sends_the_midi_that_many_milliseconds_late() {
        let (mut engine, commands, sent) = midi_engine(|i| i.midi.channel = Some(1));
        // a frame is a millisecond at 1000 a second
        commands.send(EngineCommand::SetMidiOffset(40)).unwrap();
        play_note(&commands, 0);
        let mut frames_until_sent = 0;
        let mut out = [0.0];
        let first = loop {
            engine.process(&mut out, 1);
            frames_until_sent += 1;
            if let Some(message) = sent.try_iter().next() {
                break message;
            }
            assert!(frames_until_sent < 1000, "never sent");
        };
        assert_eq!(first, [0x90, 48, 127]);
        assert_eq!(frames_until_sent, 40);
        commands
            .send(EngineCommand::ReleaseNote { track: 0 })
            .unwrap();
        let mut buffer = [0.0; 100];
        engine.process(&mut buffer, 1);
        assert_eq!(sent.try_iter().collect::<Vec<_>>(), [vec![0x80, 48, 0]]);
    }

    #[test]
    fn turning_the_offset_off_sends_what_was_waiting() {
        let (mut engine, commands, sent) = midi_engine(|i| i.midi.channel = Some(1));
        commands.send(EngineCommand::SetMidiOffset(100)).unwrap();
        play_note(&commands, 0);
        run(&mut engine, 10);
        assert!(sent.try_iter().next().is_none());
        commands.send(EngineCommand::SetMidiOffset(0)).unwrap();
        run(&mut engine, 1);
        assert_eq!(sent.try_iter().collect::<Vec<_>>(), [vec![0x90, 48, 127]]);
    }

    #[test]
    fn a_negative_offset_does_nothing_without_a_midi_output() {
        let first_sound = |offset: i32| {
            let (mut engine, commands, _) = midi_engine(|_| {});
            commands.send(EngineCommand::SetMidiOutput(None)).unwrap();
            commands.send(EngineCommand::SetMidiOffset(offset)).unwrap();
            play_note(&commands, 0);
            let out = run(&mut engine, 200);
            return out.iter().position(|&sample| sample != 0.0);
        };
        assert!(first_sound(0).is_some());
        assert_eq!(first_sound(-30), first_sound(0));
    }

    #[test]
    fn a_negative_offset_holds_the_sound_back() {
        let first_sound = |offset: i32| {
            let (mut engine, commands, _) = midi_engine(|_| {});
            commands.send(EngineCommand::SetMidiOffset(offset)).unwrap();
            play_note(&commands, 0);
            let out = run(&mut engine, 200);
            return out.iter().position(|&sample| sample != 0.0).unwrap();
        };
        assert_eq!(first_sound(-30), first_sound(0) + 30);
        assert_eq!(first_sound(30), first_sound(0));
    }

    fn channel_writes(recorder: &Recorder, channel: usize) -> Vec<PaulaWrite> {
        return recorder
            .writes
            .lock()
            .unwrap()
            .iter()
            .filter(|(written, _)| *written == channel)
            .map(|(_, write)| write.clone())
            .collect();
    }

    #[test]
    fn keyboard_notes_hold_while_stopped() {
        let (mut engine, commands, recorder) = recording_engine();
        let mut held = instrument();
        held.hold = 2;
        commands
            .send(EngineCommand::SetInstrument {
                id: InstrumentId(1),
                instrument: Some(held),
            })
            .unwrap();
        play_note(&commands, 0);
        // a few ticks, nothing playing
        let ticks = 4.0 * engine.frames_per_tick();
        run(&mut engine, ticks as usize);
        let writes = channel_writes(&recorder, 0);
        assert_eq!(writes.last(), Some(&PaulaWrite::Volume(0)));
    }

    #[test]
    fn muted_track_writes_nothing() {
        let (mut engine, commands, recorder) = recording_engine();
        commands
            .send(EngineCommand::SetInstrument {
                id: InstrumentId(1),
                instrument: Some(instrument()),
            })
            .unwrap();
        commands
            .send(EngineCommand::SetTrackMuted {
                track: 1,
                muted: true,
            })
            .unwrap();
        run(&mut engine, 1);
        recorder.writes.lock().unwrap().clear();
        play_note(&commands, 0);
        play_note(&commands, 1);
        commands
            .send(EngineCommand::ReleaseNote { track: 1 })
            .unwrap();
        run(&mut engine, 1);
        assert!(channel_writes(&recorder, 1).is_empty());
        assert!(channel_writes(&recorder, 0).contains(&PaulaWrite::DmaOn));
    }

    #[test]
    fn muting_cuts_and_unmuting_plays() {
        let (mut engine, commands, recorder) = recording_engine();
        commands
            .send(EngineCommand::SetInstrument {
                id: InstrumentId(1),
                instrument: Some(instrument()),
            })
            .unwrap();
        play_note(&commands, 2);
        run(&mut engine, 1);
        recorder.writes.lock().unwrap().clear();
        commands
            .send(EngineCommand::SetTrackMuted {
                track: 2,
                muted: true,
            })
            .unwrap();
        run(&mut engine, 1);
        assert_eq!(channel_writes(&recorder, 2), vec![PaulaWrite::DmaOff]);
        commands
            .send(EngineCommand::SetTrackMuted {
                track: 2,
                muted: false,
            })
            .unwrap();
        play_note(&commands, 2);
        run(&mut engine, 1);
        assert!(channel_writes(&recorder, 2).contains(&PaulaWrite::DmaOn));
    }

    #[test]
    fn muted_track_is_silent() {
        let (mut engine, commands, _) = engine();
        commands
            .send(EngineCommand::SetInstrument {
                id: InstrumentId(1),
                instrument: Some(instrument()),
            })
            .unwrap();
        play_note(&commands, 0);
        assert!(run(&mut engine, 1)[0] > 0.0);
        commands
            .send(EngineCommand::SetTrackMuted {
                track: 0,
                muted: true,
            })
            .unwrap();
        assert_eq!(run(&mut engine, 1)[0], 0.0);
    }

    #[test]
    fn mutes_past_song_tracks_ignored() {
        let (mut engine, commands, _) = engine();
        commands
            .send(EngineCommand::SetTrackMuted {
                track: SONG_TRACKS,
                muted: true,
            })
            .unwrap();
        run(&mut engine, 1);
        assert_eq!(engine.muted_tracks, [false; SONG_TRACKS]);
    }

    fn play_sequence(
        sequence: Vec<u8>,
    ) -> (OctamedicEngine, Sender<EngineCommand>, Arc<EngineStatus>) {
        let (engine, commands, status) = engine();
        commands.send(EngineCommand::SetTempo(tempo(1))).unwrap();
        for id in 0..3 {
            commands
                .send(EngineCommand::SetPattern {
                    id: PatternId(id),
                    pattern: Arc::new(pattern(2, &[])),
                })
                .unwrap();
        }
        commands
            .send(EngineCommand::SetSequence {
                sequence: sequence.into_iter().map(PatternId).collect(),
            })
            .unwrap();
        commands
            .send(EngineCommand::PlaySong {
                sequence_start: 0,
                row: 0,
                looping: true,
            })
            .unwrap();
        return (engine, commands, status);
    }

    #[test]
    fn queued_index_plays_the_block_after_it() {
        let (mut engine, commands, status) = play_sequence(vec![0, 1, 2, 0, 1]);
        run(&mut engine, 50);
        commands
            .send(EngineCommand::QueueSequenceIndex(Some(2)))
            .unwrap();
        run(&mut engine, 100);
        assert_eq!(status.sequence_index(), 0);
        run(&mut engine, 100);
        assert_eq!(status.sequence_index(), 3);
        assert_eq!(status.blocks_played(), 1);
        run(&mut engine, 200);
        assert_eq!(status.sequence_index(), 4);
    }

    #[test]
    fn queued_last_index_wraps_in_a_song_loop() {
        let (mut engine, commands, status) = play_sequence(vec![0, 1, 2, 0]);
        run(&mut engine, 50);
        commands
            .send(EngineCommand::QueueSequenceIndex(Some(3)))
            .unwrap();
        run(&mut engine, 200);
        assert_eq!(status.sequence_index(), 0);
        run(&mut engine, 200);
        assert_eq!(status.sequence_index(), 1);
    }

    #[test]
    fn queued_last_index_ends_a_song() {
        let (mut engine, commands, status) = play_sequence(vec![0, 1, 2]);
        commands.send(EngineCommand::Stop).unwrap();
        commands
            .send(EngineCommand::PlaySong {
                sequence_start: 0,
                row: 0,
                looping: false,
            })
            .unwrap();
        run(&mut engine, 50);
        commands
            .send(EngineCommand::QueueSequenceIndex(Some(2)))
            .unwrap();
        run(&mut engine, 300);
        assert_eq!(status.play_mode(), PlayMode::Paused);
    }

    #[test]
    fn queued_index_past_the_sequence_goes_to_the_next_block() {
        let (mut engine, commands, status) = play_sequence(vec![0, 1, 2]);
        run(&mut engine, 50);
        commands
            .send(EngineCommand::QueueSequenceIndex(Some(9)))
            .unwrap();
        run(&mut engine, 200);
        assert_eq!(status.sequence_index(), 1);
    }

    #[test]
    fn queue_cancelled() {
        let (mut engine, commands, status) = play_sequence(vec![0, 1, 2]);
        run(&mut engine, 50);
        commands
            .send(EngineCommand::QueueSequenceIndex(Some(2)))
            .unwrap();
        commands
            .send(EngineCommand::QueueSequenceIndex(None))
            .unwrap();
        run(&mut engine, 200);
        assert_eq!(status.sequence_index(), 1);
    }

    #[test]
    fn sequence_edit_waits_for_block_end() {
        let (mut engine, commands, status) = play_sequence(vec![0, 1]);
        run(&mut engine, 50);
        commands
            .send(EngineCommand::SetSequence {
                sequence: vec![PatternId(0), PatternId(2)],
            })
            .unwrap();
        run(&mut engine, 100);
        assert_eq!(status.pattern(), 0);
        run(&mut engine, 100);
        assert_eq!((status.sequence_index(), status.pattern()), (1, 2));
    }

    #[test]
    fn notes_leave_a_trigger() {
        let (mut engine, commands, status) = engine();
        commands
            .send(EngineCommand::SetInstrument {
                id: InstrumentId(1),
                instrument: Some(instrument()),
            })
            .unwrap();
        commands
            .send(EngineCommand::SetTrackMuted {
                track: 1,
                muted: true,
            })
            .unwrap();
        play_note(&commands, 0);
        play_note(&commands, 1);
        run(&mut engine, 1);
        let trigger = status.note_trigger(0);
        assert_eq!(
            (trigger.count, trigger.note, trigger.instrument),
            (1, 13, 1)
        );
        assert_eq!(trigger.volume, 64);
        assert_eq!(status.note_trigger(1).count, 0);
        play_note(&commands, 0);
        run(&mut engine, 1);
        assert_eq!(status.note_trigger(0).count, 2);
    }

    #[test]
    fn machine_sets_tick_rate() {
        let (mut engine, commands, _) = engine();
        let pal = engine.frames_per_tick();
        commands
            .send(EngineCommand::SetMachine(AmigaClock::NTSC))
            .unwrap();
        run(&mut engine, 1);
        assert!(engine.frames_per_tick() < pal);
    }

    // the only one volume_per_tick loads
    const LOADED_INSTRUMENT: InstrumentId = InstrumentId(1);

    #[derive(Clone, Copy)]
    enum Cell {
        Note,
        NoteWithoutInstrument,
        HoldSymbol,
        // 0C with this argument, on top of whatever else is on the line
        SetVolume(u8),
    }

    // channel 0's volume after each tick, 0 while DMA's off
    fn volume_per_tick(
        volumes_hex: bool,
        hold: u8,
        decay: u8,
        ticks_per_line: u8,
        cells: &[(usize, Cell)],
        ticks: usize,
    ) -> Vec<u8> {
        let (mut engine, commands, recorder) = recording_engine();
        commands
            .send(EngineCommand::SetVolumesHex(volumes_hex))
            .unwrap();
        let mut instrument = instrument();
        instrument.hold = hold;
        instrument.decay = decay;
        commands
            .send(EngineCommand::SetInstrument {
                id: LOADED_INSTRUMENT,
                instrument: Some(instrument),
            })
            .unwrap();
        let mut block = pattern(16, &[]);
        for &(line, cell) in cells {
            let track = &mut block.lines[line].tracks[0];
            match cell {
                Cell::Note => {
                    track.note.value = 13;
                    track.instrument_id = LOADED_INSTRUMENT;
                }
                Cell::NoteWithoutInstrument => track.note.value = 13,
                Cell::HoldSymbol => track.instrument_id = LOADED_INSTRUMENT,
                Cell::SetVolume(argument) => {
                    track.command_id = CommandId(SET_VOLUME);
                    track.command_value = argument;
                }
            }
        }
        commands
            .send(EngineCommand::SetPattern {
                id: PatternId(0),
                pattern: Arc::new(block),
            })
            .unwrap();
        commands
            .send(EngineCommand::SetTempo(tempo(ticks_per_line)))
            .unwrap();
        commands
            .send(EngineCommand::PlayPattern {
                pattern: PatternId(0),
                row: 0,
                looping: false,
            })
            .unwrap();
        let (mut volume, mut on) = (0, false);
        let mut heard = Vec::new();
        for _ in 0..ticks {
            recorder.writes.lock().unwrap().clear();
            // a tick is just under 100 frames, so this runs exactly the one due at its start
            run(&mut engine, 100);
            for write in channel_writes(&recorder, 0) {
                match write {
                    PaulaWrite::Volume(written) => volume = written,
                    PaulaWrite::DmaOn => on = true,
                    PaulaWrite::DmaOff => on = false,
                    _ => {}
                }
            }
            heard.push(if on { volume } else { 0 });
        }
        return heard;
    }

    const FULL_VOLUME: u8 = MAX_INSTRUMENT_VOLUME;

    // (line, note, command, argument) on track 0, with the instrument in slot 1
    type EffectLine = (usize, u8, u8, u8);

    fn effect_pattern(lines: &[EffectLine]) -> OctamedicPattern {
        let mut block = pattern(16, &[]);
        for &(line, note, command, argument) in lines {
            let track = &mut block.lines[line].tracks[0];
            track.note.value = note;
            if note != 0 {
                track.instrument_id = InstrumentId(1);
            }
            track.command_id = CommandId(command);
            track.command_value = argument;
        }
        return block;
    }

    fn start_lines(commands: &Sender<EngineCommand>, lines: &[EffectLine], ticks_per_line: u8) {
        start_lines_with_sts(commands, lines, ticks_per_line, false);
    }

    fn start_lines_with_sts(
        commands: &Sender<EngineCommand>,
        lines: &[EffectLine],
        ticks_per_line: u8,
        st_slides: bool,
    ) {
        commands
            .send(EngineCommand::SetStSlides(st_slides))
            .unwrap();
        commands
            .send(EngineCommand::SetPattern {
                id: PatternId(0),
                pattern: Arc::new(effect_pattern(lines)),
            })
            .unwrap();
        commands
            .send(EngineCommand::SetTempo(tempo(ticks_per_line)))
            .unwrap();
        commands
            .send(EngineCommand::PlayPattern {
                pattern: PatternId(0),
                row: 0,
                looping: false,
            })
            .unwrap();
    }

    // channel 0's writes in each tick
    fn sampled_ticks(
        configure: impl FnOnce(&mut OctamedicInstrument),
        lines: &[EffectLine],
        ticks_per_line: u8,
        ticks: usize,
    ) -> Vec<Vec<PaulaWrite>> {
        let (mut engine, commands, recorder) = recording_engine();
        let mut instrument = instrument();
        configure(&mut instrument);
        commands
            .send(EngineCommand::SetInstrument {
                id: InstrumentId(1),
                instrument: Some(instrument),
            })
            .unwrap();
        start_lines(&commands, lines, ticks_per_line);
        return (0..ticks)
            .map(|_| {
                recorder.writes.lock().unwrap().clear();
                run(&mut engine, 100);
                channel_writes(&recorder, 0)
            })
            .collect();
    }

    // the period channel 0 has after each tick
    fn periods(ticks: &[Vec<PaulaWrite>]) -> Vec<u16> {
        let mut period = 0;
        return ticks
            .iter()
            .map(|writes| {
                for write in writes {
                    if let PaulaWrite::Period(written) = write {
                        period = written.0;
                    }
                }
                period
            })
            .collect();
    }

    // what the engine sent to the MIDI output in each tick, for an instrument on channel 1 in slot 1
    fn midi_ticks(lines: &[EffectLine], ticks_per_line: u8, ticks: usize) -> Vec<Vec<Vec<u8>>> {
        let (mut engine, commands, sent) = midi_engine(|instrument| {
            instrument.midi.channel = Some(1);
            instrument.kind = InstrumentKind::Empty;
        });
        start_lines(&commands, lines, ticks_per_line);
        return (0..ticks)
            .map(|_| {
                run(&mut engine, 100);
                sent.try_iter()
                    .filter(|message| message[0] != MIDI_START)
                    .collect()
            })
            .collect();
    }

    #[test]
    fn slide_up_lowers_the_period_every_tick() {
        let ticks = sampled_ticks(|_| {}, &[(0, 13, 0x01, 0x10)], 4, 4);
        assert_eq!(periods(&ticks), [412, 396, 380, 364]);
    }

    #[test]
    fn slide_up_stops_at_the_shortest_period() {
        let ticks = sampled_ticks(|_| {}, &[(0, 13, 0x01, 0xFF)], 4, 4);
        assert_eq!(periods(&ticks), [173, 113, 113, 113]);
    }

    #[test]
    fn slide_up_by_nothing_does_nothing() {
        let ticks = sampled_ticks(|_| {}, &[(0, 13, 0x01, 0x00)], 3, 3);
        assert_eq!(periods(&ticks), [428, 428, 428]);
    }

    #[test]
    fn slide_up_lasts_one_line() {
        let ticks = sampled_ticks(|_| {}, &[(0, 13, 0x01, 0x10), (1, 0, 0, 0)], 2, 4);
        assert_eq!(periods(&ticks), [412, 396, 396, 396]);
    }

    #[test]
    fn slide_up_needs_a_note() {
        let ticks = sampled_ticks(|_| {}, &[(0, 0, 0x01, 0x10)], 3, 3);
        assert!(
            ticks
                .iter()
                .flatten()
                .all(|write| !matches!(write, PaulaWrite::Period(_)))
        );
    }

    #[test]
    fn slide_down_raises_the_period_every_tick() {
        let ticks = sampled_ticks(|_| {}, &[(0, 13, 0x02, 0x10)], 4, 4);
        assert_eq!(periods(&ticks), [444, 460, 476, 492]);
    }

    #[test]
    fn slide_down_stops_at_the_longest_period() {
        let ticks = sampled_ticks(|_| {}, &[(0, 13, 0x02, 0xFF)], 4, 4);
        assert_eq!(periods(&ticks), [683, 856, 856, 856]);
    }

    #[test]
    fn bender_down_lowers_the_bender_every_tick() {
        let ticks = midi_ticks(&[(0, 13, 0x02, 0x10)], 3, 3);
        assert_eq!(ticks[0][1], [0xE0, 0x00, 0x3F]);
        assert_eq!(ticks[1], [vec![0xE0, 0x00, 0x3E]]);
        assert_eq!(ticks[2], [vec![0xE0, 0x00, 0x3D]]);
    }

    #[test]
    fn bender_down_stops_at_the_bottom() {
        let ticks = midi_ticks(&[(0, 13, 0x02, 0xFF)], 8, 8);
        assert_eq!(ticks[3], [vec![0xE0, 0x20, 0x00]]);
        assert_eq!(ticks[4], [vec![0xE0, 0x00, 0x00]]);
        assert_eq!(ticks[7], [vec![0xE0, 0x00, 0x00]]);
    }

    #[test]
    fn portamento_slides_to_the_notes_period_and_stops_there() {
        let lines = [(0, 13, 0, 0), (1, 25, 0x03, 0x50)];
        let ticks = sampled_ticks(|_| {}, &lines, 4, 8);
        assert_eq!(periods(&ticks), [428, 428, 428, 428, 348, 268, 214, 214]);
        let ticks = sampled_ticks(|_| {}, &[(0, 13, 0, 0), (1, 1, 0x03, 0x64)], 3, 6);
        assert_eq!(periods(&ticks), [428, 428, 428, 528, 628, 728]);
    }

    #[test]
    fn portamento_doesnt_play_its_note() {
        let lines = [(0, 13, 0, 0), (1, 25, 0x03, 0x50)];
        let ticks = sampled_ticks(|_| {}, &lines, 4, 8);
        for writes in &ticks[4..] {
            assert!(
                writes
                    .iter()
                    .all(|write| matches!(write, PaulaWrite::Period(_)))
            );
        }
    }

    #[test]
    fn portamento_without_speed_uses_the_last_one_and_goes_on_without_a_note() {
        let lines = [(0, 13, 0, 0), (1, 25, 0x03, 0x20), (2, 0, 0x03, 0x00)];
        let ticks = sampled_ticks(|_| {}, &lines, 3, 9);
        assert_eq!(
            periods(&ticks),
            [428, 428, 428, 396, 364, 332, 300, 268, 236]
        );
    }

    #[test]
    fn portamento_follows_the_instruments_transpose() {
        let lines = [(0, 13, 0, 0), (1, 1, 0x03, 0xFF)];
        let ticks = sampled_ticks(|i| i.transpose = 12, &lines, 2, 4);
        assert_eq!(periods(&ticks), [214, 214, 428, 428]);
    }

    #[test]
    fn portamento_before_any_note_does_nothing() {
        let ticks = sampled_ticks(|_| {}, &[(0, 13, 0x03, 0x10)], 3, 3);
        assert!(
            ticks
                .iter()
                .flatten()
                .all(|write| !matches!(write, PaulaWrite::Period(_)))
        );
    }

    #[test]
    fn a_new_note_clears_the_portamento_target() {
        let lines = [
            (0, 13, 0, 0),
            (1, 25, 0x03, 0x10),
            (2, 13, 0, 0),
            (3, 0, 0x03, 0x10),
        ];
        let ticks = sampled_ticks(|_| {}, &lines, 2, 8);
        assert_eq!(periods(&ticks), [428, 428, 412, 396, 428, 428, 428, 428]);
    }

    #[test]
    fn set_bender_sends_the_value_with_the_note_playing() {
        let value = |argument| midi_ticks(&[(0, 13, 0x03, argument)], 1, 1).remove(0);
        assert_eq!(value(0x7F), [vec![0x90, 48, 127], vec![0xE0, 0x7F, 0x7F]]);
        assert_eq!(value(0x00)[1], [0xE0, 0x00, 0x40]);
        assert_eq!(value(0x40)[1], [0xE0, 0x1F, 0x60]);
        assert_eq!(value(0xFF)[1], [0xE0, 0x40, 0x3F]);
        assert_eq!(value(0x80)[1], [0xE0, 0x00, 0x00]);
    }

    #[test]
    fn secondary_tempo_sets_the_ticks_per_line() {
        let lines = [(0, 0, 0x09, 0x03), (1, 13, 0, 0)];
        let ticks = sampled_ticks(|_| {}, &lines, 6, 6);
        assert_eq!(periods(&ticks), [0, 0, 0, 428, 428, 428]);
        let lines = [(0, 0, 0x09, 0x01), (1, 13, 0, 0)];
        let ticks = sampled_ticks(|_| {}, &lines, 6, 3);
        assert_eq!(periods(&ticks), [0, 428, 428]);
    }

    #[test]
    fn secondary_tempo_lasts_only_until_the_song_is_played_again() {
        let (mut engine, commands, status) = engine();
        let lines = [(2, 0, 0x09, 0x01)];
        start_lines(&commands, &lines, 4);
        run(&mut engine, 100 * 14);
        assert_eq!(status.row(), 7);
        commands.send(EngineCommand::Stop).unwrap();
        commands
            .send(EngineCommand::PlayPattern {
                pattern: PatternId(0),
                row: 0,
                looping: false,
            })
            .unwrap();
        run(&mut engine, 100 * 8);
        assert_eq!(status.row(), 1);
    }

    #[test]
    fn secondary_tempo_outside_01_to_20_is_ignored() {
        for argument in [0x00, 0x21, 0xFF] {
            let lines = [(0, 0, 0x09, argument), (1, 13, 0, 0)];
            let ticks = sampled_ticks(|_| {}, &lines, 4, 5);
            assert_eq!(periods(&ticks), [0, 0, 0, 0, 428]);
        }
    }

    // channel 0's volume after each tick, 0 while DMA's off
    fn volumes(ticks: &[Vec<PaulaWrite>]) -> Vec<u8> {
        let (mut volume, mut on) = (0, false);
        return ticks
            .iter()
            .map(|writes| {
                for write in writes {
                    match write {
                        PaulaWrite::Volume(written) => volume = *written,
                        PaulaWrite::DmaOn => on = true,
                        PaulaWrite::DmaOff => on = false,
                        _ => {}
                    }
                }
                if on { volume } else { 0 }
            })
            .collect();
    }

    #[test]
    fn volume_slide_lowers_the_volume_every_tick() {
        let ticks = sampled_ticks(|_| {}, &[(0, 13, 0x0D, 0x01)], 4, 4);
        assert_eq!(volumes(&ticks), [63, 62, 61, 60]);
    }

    fn sts_ticks(st_slides: bool, lines: &[EffectLine]) -> Vec<Vec<PaulaWrite>> {
        let (mut engine, commands, recorder) = recording_engine();
        commands
            .send(EngineCommand::SetInstrument {
                id: InstrumentId(1),
                instrument: Some(instrument()),
            })
            .unwrap();
        start_lines_with_sts(&commands, lines, 3, st_slides);
        return (0..6)
            .map(|_| {
                recorder.writes.lock().unwrap().clear();
                run(&mut engine, 100);
                channel_writes(&recorder, 0)
            })
            .collect();
    }

    #[test]
    fn sts_skips_slides_on_the_first_tick() {
        let lines = [(0, 13, 0x0C, 0x20), (1, 0, 0x0D, 0x01)];
        let ticks = sts_ticks(true, &lines);
        assert_eq!(volumes(&ticks), [20, 20, 20, 20, 19, 18]);
        let ticks = sts_ticks(false, &lines);
        assert_eq!(volumes(&ticks), [20, 20, 20, 19, 18, 17]);
    }

    #[test]
    fn volume_slide_crescendo_wins_over_decrescendo() {
        let lines = [(0, 13, 0x0C, 0x10), (1, 0, 0x0D, 0x21)];
        let ticks = sampled_ticks(|_| {}, &lines, 3, 6);
        assert_eq!(volumes(&ticks), [10, 10, 10, 12, 14, 16]);
    }

    #[test]
    fn volume_slide_stops_at_0_and_64() {
        let lines = [(0, 13, 0x0C, 0x02), (1, 0, 0x0D, 0x05)];
        let ticks = sampled_ticks(|_| {}, &lines, 3, 6);
        assert_eq!(volumes(&ticks), [2, 2, 2, 0, 0, 0]);
        let lines = [(0, 13, 0x0C, 0x60), (1, 0, 0x0D, 0x50)];
        let ticks = sampled_ticks(|_| {}, &lines, 3, 6);
        assert_eq!(volumes(&ticks), [60, 60, 60, 64, 64, 64]);
    }

    #[test]
    fn volume_slide_after_the_hold_ended_does_nothing() {
        let ticks = sampled_ticks(|i| i.hold = 1, &[(0, 13, 0x0D, 0x30)], 4, 4);
        assert_eq!(volumes(&ticks), [64, 0, 0, 0]);
    }

    #[test]
    fn channel_pressure_goes_out_on_the_instruments_channel() {
        let ticks = midi_ticks(&[(0, 13, 0x0D, 0x40)], 2, 2);
        assert_eq!(ticks[0], [vec![0x90, 48, 127], vec![0xD0, 0x40]]);
        assert!(ticks[1].is_empty());
        let ticks = midi_ticks(&[(0, 13, 0x0D, 0xFF)], 1, 1);
        assert_eq!(ticks[0][1], [0xD0, 0x7F]);
    }

    // every filter setting the engine made, after the song's own
    fn filter_settings(lines: &[EffectLine], start_on: bool) -> Vec<bool> {
        let (mut engine, commands, recorder) = recording_engine();
        commands.send(EngineCommand::SetFilter(start_on)).unwrap();
        start_lines(&commands, lines, 3);
        for _ in 0..6 {
            run(&mut engine, 100);
        }
        let settings = recorder.filters.lock().unwrap().clone();
        return settings;
    }

    #[test]
    fn filter_off_turns_the_filter_off_once() {
        assert_eq!(filter_settings(&[(0, 0, 0x0F, 0xF8)], true), [true, false]);
    }

    #[test]
    fn filter_on_turns_the_filter_on_once() {
        assert_eq!(filter_settings(&[(0, 0, 0x0F, 0xF9)], false), [false, true]);
    }

    #[test]
    fn set_pitch_changes_the_period_without_playing_the_note() {
        let lines = [(0, 13, 0, 0), (1, 25, 0x0F, 0xFD), (2, 0, 0x03, 0x10)];
        let ticks = sampled_ticks(|_| {}, &lines, 2, 6);
        assert_eq!(periods(&ticks), [428, 428, 214, 214, 214, 214]);
        for writes in &ticks[2..4] {
            assert_eq!(writes, &[PaulaWrite::Period(Period(214))][..writes.len()]);
        }
    }

    #[test]
    fn set_pitch_without_a_note_or_a_playing_note_does_nothing() {
        let lines = [(0, 13, 0, 0), (1, 0, 0x0F, 0xFD)];
        let ticks = sampled_ticks(|_| {}, &lines, 2, 4);
        assert_eq!(periods(&ticks), [428, 428, 428, 428]);
        let ticks = sampled_ticks(|_| {}, &[(0, 13, 0x0F, 0xFD)], 2, 2);
        assert_eq!(periods(&ticks), [0, 0]);
    }

    #[test]
    fn stop_note_ends_the_sample() {
        let lines = [(0, 13, 0, 0), (1, 0, 0x0F, 0xFF)];
        let ticks = sampled_ticks(|_| {}, &lines, 2, 4);
        assert_eq!(volumes(&ticks), [64, 64, 0, 0]);
    }

    #[test]
    fn stop_note_ends_the_slide_with_the_note() {
        let lines = [(0, 13, 0, 0), (1, 0, 0x0F, 0xFF), (2, 0, 0x03, 0x10)];
        let ticks = sampled_ticks(|_| {}, &lines, 2, 6);
        assert_eq!(periods(&ticks), [428; 6]);
    }

    #[test]
    fn stop_note_sends_the_midi_note_off() {
        let lines = [(0, 13, 0, 0), (1, 0, 0x0F, 0xFF)];
        let ticks = midi_ticks(&lines, 2, 4);
        assert_eq!(ticks[0], [vec![0x90, 48, 127]]);
        assert_eq!(ticks[2], [vec![0x80, 48, 0]]);
        assert!(ticks[3].is_empty());
    }

    #[test]
    fn stop_song_stops_the_song_after_its_line() {
        let (mut stopping, commands, status) = engine();
        start_lines(&commands, &[(0, 0, 0x0F, 0xFE)], 3);
        run(&mut stopping, 1);
        assert_eq!(status.play_mode(), PlayMode::Paused);
        let (mut playing, commands, status) = engine();
        start_lines(&commands, &[(0, 0, 0, 0)], 3);
        run(&mut playing, 1);
        assert_eq!(status.play_mode(), PlayMode::Pattern);
    }

    fn offset_instrument(
        octaves: SampleOctaves,
        len: usize,
        repeat: Option<(usize, usize)>,
    ) -> impl FnOnce(&mut OctamedicInstrument) {
        return move |instrument| {
            instrument.kind = InstrumentKind::Sample(Arc::new(OctamedicSample {
                data: vec![100; len],
                repeat,
                octaves,
            }));
        };
    }

    // the sample ranges written in the first tick, as start, length and whether it's silence
    fn ranges(ticks: &[Vec<PaulaWrite>]) -> Vec<(usize, usize, bool)> {
        return ticks[0]
            .iter()
            .filter_map(|write| match write {
                PaulaWrite::Sample { sample, start, len } => {
                    Some((*start, *len, sample.data.iter().all(|byte| *byte == 0)))
                }
                _ => None,
            })
            .collect();
    }

    #[test]
    fn sample_offset_starts_the_sample_that_many_256_bytes_in() {
        let configure = offset_instrument(SampleOctaves::One, 1024, None);
        let ticks = sampled_ticks(configure, &[(0, 13, 0x19, 0x02)], 2, 1);
        assert_eq!(ranges(&ticks)[0], (512, 512, false));
    }

    #[test]
    fn sample_offset_keeps_the_loop() {
        let configure = offset_instrument(SampleOctaves::One, 1024, Some((512, 1024)));
        let ticks = sampled_ticks(configure, &[(0, 13, 0x19, 0x01)], 2, 1);
        assert_eq!(ranges(&ticks), [(256, 768, false), (512, 512, false)]);
    }

    #[test]
    fn sample_offset_counts_from_the_played_octave_copy() {
        let configure = offset_instrument(SampleOctaves::Two, 768, None);
        let ticks = sampled_ticks(configure, &[(0, 13, 0x19, 0x01)], 2, 1);
        assert_eq!(ranges(&ticks)[0], (512, 256, false));
    }

    #[test]
    fn sample_offset_past_the_end_plays_silence() {
        let configure = offset_instrument(SampleOctaves::One, 1024, None);
        let ticks = sampled_ticks(configure, &[(0, 13, 0x19, 0x04)], 2, 1);
        assert!(ranges(&ticks)[0].2);
        let configure = offset_instrument(SampleOctaves::One, 1024, Some((512, 1024)));
        let ticks = sampled_ticks(configure, &[(0, 13, 0x19, 0xFF)], 2, 1);
        assert!(ranges(&ticks).iter().all(|range| range.2));
    }

    #[test]
    fn bender_up_raises_the_bender_every_tick() {
        let ticks = midi_ticks(&[(0, 13, 0x01, 0x10)], 3, 3);
        assert_eq!(ticks[0], [vec![0x90, 48, 127], vec![0xE0, 0x00, 0x41]]);
        assert_eq!(ticks[1], [vec![0xE0, 0x00, 0x42]]);
        assert_eq!(ticks[2], [vec![0xE0, 0x00, 0x43]]);
    }

    #[test]
    fn bender_up_stops_at_the_top() {
        let ticks = midi_ticks(&[(0, 13, 0x01, 0xFF)], 8, 8);
        assert_eq!(ticks[3], [vec![0xE0, 0x60, 0x7F]]);
        assert_eq!(ticks[4], [vec![0xE0, 0x7F, 0x7F]]);
        assert_eq!(ticks[7], [vec![0xE0, 0x7F, 0x7F]]);
    }

    #[test]
    fn bender_up_with_00_resets_the_bender() {
        let ticks = midi_ticks(&[(0, 13, 0x01, 0x10), (1, 0, 0x01, 0x00)], 2, 4);
        assert_eq!(ticks[2], [vec![0xE0, 0x00, 0x40]]);
    }

    #[test]
    fn stopping_centres_the_bender() {
        let (mut engine, commands, sent) = midi_engine(|instrument| {
            instrument.midi.channel = Some(1);
            instrument.kind = InstrumentKind::Empty;
        });
        start_lines(&commands, &[(0, 13, 0x01, 0x10)], 2);
        run(&mut engine, 100);
        commands.send(EngineCommand::Stop).unwrap();
        run(&mut engine, 1);
        assert!(sent.try_iter().any(|message| message == [0xE0, 0x00, 0x40]));
    }

    #[test]
    fn a_new_note_keeps_the_bender() {
        let lines = [(0, 13, 0x01, 0x10), (1, 13, 0, 0), (2, 13, 0x01, 0x10)];
        let ticks = midi_ticks(&lines, 2, 6);
        assert_eq!(ticks[1], [vec![0xE0, 0x00, 0x42]]);
        assert!(ticks[2].iter().all(|message| message[0] != 0xE0));
        assert_eq!(ticks[4][2], [0xE0, 0x00, 0x43]);
    }

    #[test]
    fn hold_cuts_note() {
        // the manual's example
        let heard = volume_per_tick(false, 2, 0, 6, &[(0, Cell::Note), (1, Cell::Note)], 9);
        assert_eq!(
            heard,
            [
                FULL_VOLUME,
                FULL_VOLUME,
                0,
                0,
                0,
                0,
                FULL_VOLUME,
                FULL_VOLUME,
                0
            ]
        );
    }

    #[test]
    fn no_hold_plays_on() {
        let heard = volume_per_tick(false, 0, 3, 6, &[(0, Cell::Note)], 12);
        assert!(heard.iter().all(|&volume| volume == FULL_VOLUME));
    }

    #[test]
    fn decay_fades_each_tick() {
        let heard = volume_per_tick(false, 2, 16, 6, &[(0, Cell::Note)], 8);
        assert_eq!(heard, [FULL_VOLUME, FULL_VOLUME, 48, 32, 16, 0, 0, 0]);
    }

    #[test]
    fn hold_symbols_extend_hold() {
        // the manual's 08 example, 6 + 6 + 4 ticks
        let cells = [
            (0, Cell::Note),
            (1, Cell::HoldSymbol),
            (2, Cell::HoldSymbol),
        ];
        let heard = volume_per_tick(false, 4, 0, 6, &cells, 20);
        assert!(heard[..16].iter().all(|&volume| volume == FULL_VOLUME));
        assert!(heard[16..].iter().all(|&volume| volume == 0));
    }

    #[test]
    fn note_without_instrument_keeps_hold() {
        // still cut 8 ticks after line 0's note
        let heard = volume_per_tick(
            false,
            8,
            0,
            6,
            &[(0, Cell::Note), (1, Cell::NoteWithoutInstrument)],
            10,
        );
        assert_eq!(&heard[6..], [FULL_VOLUME, FULL_VOLUME, 0, 0]);
        // silent once decayed, like MED
        let heard = volume_per_tick(
            false,
            1,
            0,
            6,
            &[(0, Cell::Note), (1, Cell::NoteWithoutInstrument)],
            8,
        );
        assert_eq!(&heard[6..], [0, 0]);
    }

    #[test]
    fn hold_symbol_resets_volume() {
        // -|- after the decay brings the volume back for good
        let cells = [(0, Cell::Note), (2, Cell::HoldSymbol)];
        let heard = volume_per_tick(false, 1, 32, 6, &cells, 18);
        assert_eq!(&heard[..4], [FULL_VOLUME, 32, 0, 0]);
        assert!(heard[12..].iter().all(|&volume| volume == FULL_VOLUME));
    }

    #[test]
    fn set_volume_decimal() {
        let cells = [(0, Cell::Note), (0, Cell::SetVolume(0x20))];
        assert_eq!(volume_per_tick(false, 0, 0, 2, &cells, 2), [20, 20]);
        // and never above 64
        let cells = [(0, Cell::Note), (0, Cell::SetVolume(0x99))];
        assert_eq!(volume_per_tick(false, 0, 0, 2, &cells, 1), [FULL_VOLUME]);
    }

    #[test]
    fn set_volume_hex() {
        let cells = [(0, Cell::Note), (0, Cell::SetVolume(0x20))];
        assert_eq!(volume_per_tick(true, 0, 0, 2, &cells, 1), [32]);
    }

    #[test]
    fn set_volume_on_playing_note() {
        let cells = [(0, Cell::Note), (1, Cell::SetVolume(0x10))];
        assert_eq!(
            volume_per_tick(false, 0, 0, 2, &cells, 4),
            [FULL_VOLUME, FULL_VOLUME, 10, 10]
        );
    }

    #[test]
    fn set_volume_until_numbered_note() {
        let cells = [
            (0, Cell::Note),
            (0, Cell::SetVolume(0x10)),
            (1, Cell::NoteWithoutInstrument),
            (2, Cell::Note),
        ];
        assert_eq!(
            volume_per_tick(false, 0, 0, 1, &cells, 3),
            [10, 10, FULL_VOLUME]
        );
    }

    #[test]
    fn decay_from_set_volume() {
        let cells = [(0, Cell::Note), (0, Cell::SetVolume(0x40))];
        assert_eq!(volume_per_tick(false, 1, 16, 6, &cells, 4), [40, 24, 8, 0]);
    }

    #[test]
    fn hold_symbol_resets_set_volume() {
        let cells = [
            (0, Cell::Note),
            (0, Cell::SetVolume(0x20)),
            (1, Cell::HoldSymbol),
            (2, Cell::HoldSymbol),
            (2, Cell::SetVolume(0x10)),
        ];
        assert_eq!(
            volume_per_tick(false, 0, 0, 1, &cells, 3),
            [20, FULL_VOLUME, 10]
        );
    }

    #[test]
    fn set_volume_after_the_hold_ended_does_nothing() {
        let cells = [(0, Cell::Note), (3, Cell::SetVolume(0x30))];
        assert_eq!(
            volume_per_tick(false, 1, 0, 1, &cells, 5),
            [FULL_VOLUME, 0, 0, 0, 0]
        );
        // a -|- brings the note back, and volume commands work on it again
        let cells = [
            (0, Cell::Note),
            (3, Cell::HoldSymbol),
            (3, Cell::SetVolume(0x30)),
        ];
        assert_eq!(
            volume_per_tick(false, 1, 0, 1, &cells, 4),
            [FULL_VOLUME, 0, 0, 30]
        );
    }

    #[test]
    fn meter_shows_set_volume_on_the_notes_line() {
        let (mut engine, commands, _) = recording_engine();
        commands
            .send(EngineCommand::SetInstrument {
                id: LOADED_INSTRUMENT,
                instrument: Some(instrument()),
            })
            .unwrap();
        let mut block = pattern(1, &[]);
        let track = &mut block.lines[0].tracks[0];
        track.note.value = 13;
        track.instrument_id = LOADED_INSTRUMENT;
        track.command_id = CommandId(SET_VOLUME);
        track.command_value = 0x10;
        commands
            .send(EngineCommand::SetPattern {
                id: PatternId(0),
                pattern: Arc::new(block),
            })
            .unwrap();
        commands
            .send(EngineCommand::PlayPattern {
                pattern: PatternId(0),
                row: 0,
                looping: false,
            })
            .unwrap();
        run(&mut engine, 1);
        assert_eq!(engine.status.note_trigger(0).volume, 10);
    }
}

#[cfg(test)]
mod split_tempo_tests {
    use crate::{amiga::paula::PlayerMode, data::tempo::OctamedicTempo};

    #[test]
    fn split_player_clamps_and_keeps_the_song() {
        let mut tempo = OctamedicTempo::new();
        tempo.is_bpm_mode = true;
        tempo.primary_tempo = 120;
        let split = PlayerMode::Split {
            channels: 8,
            hq: false,
        };
        let played = tempo.for_player(split);
        assert!(!played.is_bpm_mode);
        assert_eq!(played.primary_tempo, 10);
        assert!(tempo.is_bpm_mode && tempo.primary_tempo == 120);
        assert_eq!(tempo.for_player(PlayerMode::Normal).primary_tempo, 120);
    }
}

#[cfg(test)]
mod split_repeat_tests {
    use super::split_repeat;

    #[test]
    fn rounds_down_to_400() {
        assert_eq!(split_repeat(1000..2500, 0), Some(800..2000));
        // counted from the start of the sample, here 100
        assert_eq!(split_repeat(1000..2500, 100), Some(900..2100));
        assert_eq!(split_repeat(1000..1300, 0), None);
    }
}
