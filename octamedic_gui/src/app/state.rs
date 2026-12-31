use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use mmd::{mmd::module::SONG_TRACKS, utility::note::SEMITONES_PER_OCTAVE};
use octamedic_config::{Config, PREVIEW_GAIN_RANGE, SavedMidiPort};
use octamedic_core::{
    amiga::{clock::VideoStandard, paula::PlayerMode},
    data::{
        instrument::{
            InstrumentId, InstrumentKind, MAX_INSTRUMENT_VOLUME, MAX_INSTRUMENTS, MIDI_CHANNELS,
            OctamedicInstrument,
        },
        note::OctamedicNote,
        palette::{OctamedColorPalette, PALETTE_SIZE},
        pattern::{MAX_PATTERNS, OctamedicPattern, OctamedicPatternTrack, PatternId},
        project::OctamedicProject,
        song::{OctamedicSong, SongId},
        tempo::OctamedicTempo,
        volume::MAX_VOLUME,
    },
    engine::{engine::PlayMode, handle::EngineHandle},
    import::sample::SampleChannel,
    input::{AudioInput, InputSettings, Recorder},
    midi::{
        LoggedMidiSink, MAX_OFFSET_MS, MidiDevice, MidiError, MidiNoteEvent, MidiPortListener,
        MidiPortSender, MidiWaker, describe, find_device, input_devices, octamed_note,
        output_devices,
    },
};
use rustuition::palette::{Channel, Color, IntuitionColorPalette, Pen};

use crate::{
    app::{
        advance::{CommandAdvance, NoteAdvance},
        block_range::{BlockRange, Cell},
        chord::HeldChord,
        clipboard::Clipboard,
        cursor::EditCursor,
        files::{browser::Browser, load_instrument::play_decoded_preview, preview::PreviewWorker},
        history::History,
        keypad::KeypadMap,
        mode::{HeaderMode, MainMode},
        prompt::Prompt,
        screen_filters::ScreenFilters,
    },
    framework::{event::MouseButton, keys::KeyMods, widgets::Dialog},
};

const JUMP_WAIT: Duration = Duration::from_millis(250);
/// Where the engine should report playback once it has applied a jump.
#[derive(Clone, Copy)]
struct PendingJump {
    at: Instant,
    block: usize,
    row: usize,
}

const NOTIFICATION_DURATION: Duration = Duration::from_secs(2);

pub const MAX_INSTRUMENT: u8 = MAX_INSTRUMENTS as u8;

// the keyboard's bottom row. F1 to F5 only go up to 5, the status bar's octaves box to 9
pub const MAX_OCTAVE: u8 = 9;
// the most SPC's box takes, from the manual
pub const MAX_SPACE_VALUE: u8 = 16;

const SEMITONES: u8 = SEMITONES_PER_OCTAVE;

// OctaMED's sequence limit
const MAX_SEQUENCE_ENTRIES: usize = 256;

const MAX_DEBUG_LINES: usize = 256;
pub const SELECTABLE_TRACKS: usize = 16;
const MULTIPLE_ERRORS: &str = "Multiple errors have occurred";

const UNSAVED_PROMPT: &str = "Song has unsaved changes";

// C up to the next C, laid out like a piano keyboard
const BOTTOM_OCTAVE_KEYS: [char; 13] = [
    'z', 's', 'x', 'd', 'c', 'v', 'g', 'b', 'h', 'n', 'j', 'm', ',',
];

const TOP_OCTAVE_KEYS: [char; 13] = [
    'q', '2', 'w', '3', 'e', 'r', '5', 't', '6', 'y', '7', 'u', 'i',
];

/// How the instrument name box gets selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameEdit {
    Select,
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayStart {
    Song,
    ContinueSong,
    Block,
    ContinueBlock,
}

/// The format the Files panel saves instruments in, picked in the sample editor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InstrumentSaveType {
    #[default]
    Raw,
    Iff,
    Wav,
}

impl InstrumentSaveType {
    pub const ALL: [Self; 3] = [Self::Raw, Self::Iff, Self::Wav];

    pub fn next(self) -> Self {
        return Self::ALL[(self as usize + 1) % Self::ALL.len()];
    }

    pub fn previous(self) -> Self {
        return Self::ALL[(self as usize + Self::ALL.len() - 1) % Self::ALL.len()];
    }
}

/// The MOD variant the Files panel saves the song as, cycled through with its one button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModFormat {
    #[default]
    Mod1WithInstruments,
    Mod1NoInstruments,
    Mod0,
}

impl ModFormat {
    pub const ALL: [Self; 3] = [
        Self::Mod1WithInstruments,
        Self::Mod1NoInstruments,
        Self::Mod0,
    ];

    pub fn next(self) -> Self {
        return Self::ALL[(self as usize + 1) % Self::ALL.len()];
    }

    pub fn previous(self) -> Self {
        return Self::ALL[(self as usize + Self::ALL.len() - 1) % Self::ALL.len()];
    }
}

/// Which of the Files panel's save-format buttons is picked; SAVE SONG acts on this one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SaveFormat {
    #[default]
    Mod,
    Wav,
    Mp3,
    StModule,
}

// the E1, E2 and E3 switches
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meters {
    pub bars: bool,
    pub vu: bool,
    pub scopes: bool,
}

impl Default for Meters {
    fn default() -> Self {
        return Self {
            bars: true,
            vu: true,
            scopes: true,
        };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SamplingMode {
    Monitor,
    // RECORD was clicked, and the left mouse button starts it
    ReadyToRecord,
    Recording,
}

/// The sample editor listening to the input. While it does, it has the screen and every event,
/// and the mouse buttons say what happens next.
struct Sampling {
    input: AudioInput,
    purpose: SamplingPurpose,
}

enum SamplingPurpose {
    Monitor,
    // into the sample buffer at the PITCH period's rate, once the left mouse button starts it
    Record {
        rate: u32,
        length: usize,
        recorder: Option<Recorder>,
    },
}

/// The MIDI switches. They're off at the start and aren't saved.
#[derive(Clone, Copy, Debug, Default)]
struct MidiSwitches {
    active: bool,
    note_input: bool,
    send_sync: bool,
    ext_sync: bool,
}

pub struct AppState {
    pub engine: EngineHandle,
    pub active_song: SongId,
    pub active_pattern: PatternId,
    pub cursor: EditCursor,
    pub active_sequence_index: usize,
    pub active_instrument: InstrumentId,
    pub current_octave: u8,
    // how far note entry moves, and the multiple the up and down arrows snap to, while SP is on. can be 0, read it with used_space_value
    pub space_value: u8,
    // SP: note entry adds the space value, the arrows snap to its multiples
    pub space_enabled: bool,
    // the keypad edits the play sequence without Ctrl while it's on
    pub caps_lock: bool,
    // Amiga+I asked for the instrument name box
    pub name_edit_request: Option<NameEdit>,
    pub recording: bool,
    pub exit_requested: bool,
    // the fullscreen key was pressed, and the window hasn't been asked yet
    fullscreen_toggled: bool,
    pub notification: Option<String>,
    pub clipboard: Clipboard,
    // the RANGE panel's range, shown and used only while its block is the active one. It knows
    // its block by number, so it's dropped when blocks move
    pub range: Option<BlockRange>,
    // the RANGE panel's SELECT: 0 to F. PASTE SELECT goes to the first, the transpose panel will
    // use them all
    pub selected_tracks: [bool; SELECTABLE_TRACKS],
    pub chord_mode: bool,
    pub chord_reset: bool,
    pub keypad_map: KeypadMap,
    pub keypad_map2: bool,
    pub space_deletes: bool,
    pub note_advance: NoteAdvance,
    pub command_advance: Option<CommandAdvance>,
    pub play_on_move: bool,
    pub held_chord: Option<HeldChord>,
    pub last_chord_tracks: Vec<usize>,
    // shown instead of the notification, and holding everything up until it's answered
    pub prompt: Option<Prompt>,
    pub instrument_save_type: InstrumentSaveType,
    pub mod_format: ModFormat,
    pub save_format: SaveFormat,
    // what Ctrl+S saves over: the song file last loaded or saved, and its format
    pub last_song: Option<(PathBuf, ModFormat)>,
    pub palette: IntuitionColorPalette,
    // the D switch
    pub play_on_note: bool,
    pub meters: Meters,
    pub browser: Browser,
    pub screen_filters: ScreenFilters,
    // not saved, it starts hidden every launch
    profiler_overlay: bool,
    // opened since the dialog stack last looked
    pending_dialogs: Vec<Dialog>,
    // right click: the title bar shows and the meters and scrolling stop
    pub displays_off: bool,
    // the modifier keys down at the last mouse event, Amiga included
    pub mouse_mods: KeyMods,
    // a text box on the screen below the header has the keyboard, so the status bar's keys, which
    // come first, leave it alone. set again by the screen each update
    pub typing: bool,
    // the application config, saved between runs
    config: Config,
    pub preview_worker: PreviewWorker,
    // true when config has been modified, flushed by save_config in update
    config_changed: bool,
    // where config is saved when it changes. None in tests
    config_path: Option<PathBuf>,
    // set by App whichever widget gets the press and release, so a drag knows when it's over
    pub right_button_held: bool,
    // the last try at opening it didn't work, so the engine is disconnected
    audio_failed: bool,
    // running on the default device because the configured device couldn't be opened
    using_fallback: bool,
    queued_sequence_index: Option<usize>,
    // the engine's block count when the position was queued
    queued_at_block: usize,
    pending_jump: Option<PendingJump>,
    started: Option<PlayStart>,
    muted_tracks: [bool; SONG_TRACKS],
    // the active instrument the engine was last told about
    engine_active_instrument: Option<InstrumentId>,
    project: OctamedicProject,
    header_mode: HeaderMode,
    main_mode: MainMode,
    // where playing goes back to: the block or the notation editor
    last_editor: MainMode,
    debug_lines: VecDeque<String>,
    notified_at: Instant,
    // time played before `timer_resumed`, which is set while playing
    timer: Duration,
    timer_resumed: Option<Instant>,
    time: Duration,
    playback_start_time: Option<Instant>,
    // changes undo can't take back. The blocks are compared by `saved_position` instead
    has_changes: bool,
    changed_patterns: HashSet<PatternId>,
    sequence_changed: bool,
    history: History,
    saved_position: u64,
    sampling: Option<Sampling>,
    // what RECORD got, for the sample editor to put in the sample
    recorded: Option<Vec<i8>>,
    midi: MidiSwitches,
    // listening to the MIDI keyboard, if there is one
    midi_listener: Option<MidiPortListener>,
    // copies of what the engine sends to the MIDI output, for the debug console
    midi_sent: Option<std::sync::mpsc::Receiver<Vec<u8>>>,
    // the MIDI keys that are down and still have their note playing, and the track it plays on,
    // for letting go of it. one at most for each track
    midi_notes: Vec<(u8, usize)>,
    // wakes the window's event loop when a MIDI message comes in, if it waits for events
    midi_waker: Option<MidiWaker>,
}

// the id to open a saved port with, which is the port it is now
fn port_id(devices: Vec<MidiDevice>, saved: &SavedMidiPort) -> Result<String, MidiError> {
    return find_device(&devices, &saved.id, &saved.name)
        .map(|device| device.id.clone())
        .ok_or(MidiError::NoSuchDevice);
}

// a config file can say anything, a number that isn't one is the loudest
fn within_preview_range(gain: f32) -> f32 {
    if gain.is_nan() {
        return PREVIEW_GAIN_RANGE[1];
    }
    return gain.clamp(PREVIEW_GAIN_RANGE[0], PREVIEW_GAIN_RANGE[1]);
}

fn preview_volume(gain: f32) -> u8 {
    let volume = MAX_INSTRUMENT_VOLUME as f32 * 10f32.powf(gain / 20.0);
    return (volume.round() as u8).min(MAX_INSTRUMENT_VOLUME);
}

// the song's colours, as the screen shows them
pub fn screen_palette(palette: &OctamedColorPalette) -> IntuitionColorPalette {
    let colors: Vec<Color> = (0..PALETTE_SIZE)
        .map(|pen| Color(palette.get(pen)))
        .collect();
    return IntuitionColorPalette::new(colors);
}

fn song_palette(palette: &IntuitionColorPalette) -> OctamedColorPalette {
    let mut colors = OctamedColorPalette::DEFAULT;
    for pen in 0..PALETTE_SIZE {
        colors.set(pen, palette.get(Pen(pen)).0);
    }
    return colors;
}

impl AppState {
    pub fn new(project: OctamedicProject, engine: EngineHandle) -> Self {
        return Self::with_config(project, engine, Config::default(), None);
    }

    pub fn with_config(
        project: OctamedicProject,
        engine: EngineHandle,
        config: Config,
        config_path: Option<PathBuf>,
    ) -> Self {
        let palette = screen_palette(&project.palette());
        let mut state = Self {
            engine,
            active_song: SongId(0),
            active_pattern: PatternId(0),
            cursor: EditCursor::default(),
            active_sequence_index: 0,
            active_instrument: InstrumentId(1),
            current_octave: 1,
            space_value: 2,
            space_enabled: false,
            caps_lock: false,
            name_edit_request: None,
            recording: false,
            exit_requested: false,
            fullscreen_toggled: false,
            notification: None,
            clipboard: Clipboard::default(),
            range: None,
            selected_tracks: [true; SELECTABLE_TRACKS],
            chord_mode: false,
            chord_reset: false,
            keypad_map: KeypadMap::default(),
            keypad_map2: false,
            space_deletes: false,
            note_advance: NoteAdvance::default(),
            command_advance: None,
            play_on_move: false,
            held_chord: None,
            last_chord_tracks: Vec::new(),
            prompt: None,
            instrument_save_type: InstrumentSaveType::default(),
            mod_format: ModFormat::default(),
            save_format: SaveFormat::default(),
            palette,
            play_on_note: false,
            meters: Meters::default(),
            browser: Browser::new(),
            screen_filters: ScreenFilters::from_config(&config.filters),
            profiler_overlay: false,
            pending_dialogs: Vec::new(),
            displays_off: false,
            mouse_mods: KeyMods::NONE,
            typing: false,
            config,
            preview_worker: PreviewWorker::default(),
            config_changed: false,
            config_path,
            right_button_held: false,
            audio_failed: false,
            using_fallback: false,
            queued_sequence_index: None,
            queued_at_block: 0,
            pending_jump: None,
            started: None,
            muted_tracks: [false; SONG_TRACKS],
            engine_active_instrument: None,
            project,
            header_mode: HeaderMode::default(),
            main_mode: MainMode::default(),
            last_editor: MainMode::default(),
            debug_lines: VecDeque::new(),
            notified_at: Instant::now(),
            timer: Duration::ZERO,
            timer_resumed: None,
            last_song: None,
            time: Duration::ZERO,
            playback_start_time: None,
            has_changes: false,
            changed_patterns: HashSet::new(),
            sequence_changed: false,
            history: History::default(),
            saved_position: 0,
            sampling: None,
            recorded: None,
            midi: MidiSwitches::default(),
            midi_listener: None,
            midi_sent: None,
            midi_notes: Vec::new(),
            midi_waker: None,
        };
        state.connect_midi_input();
        state.send_all_to_engine();
        state.reset_history();
        state.saved_position = state.history.position();
        return state;
    }

    pub fn flush_config(&mut self) {
        if self.config_changed {
            self.config_changed = false;
            self.save_config();
        }
    }

    pub fn update(&mut self) {
        self.flush_config();
        self.browser.poll();
        play_decoded_preview(self);
        let sent: Vec<Vec<u8>> = self
            .midi_sent
            .iter()
            .flat_map(|sent| sent.try_iter())
            .collect();
        for line in sent.iter().filter_map(|bytes| describe("out", bytes)) {
            self.debug(line);
        }
        self.take_midi();
        if let Some(start) = self.playback_start_time {
            if self.is_playing() {
                self.time = start.elapsed();
            }
        }
        self.run_timer(self.is_playing());
        if self.notified_at.elapsed() >= NOTIFICATION_DURATION {
            self.notification = None;
        }
        self.send_changes_to_engine();
        if self.is_playing() {
            let status = self.engine.status();
            let blocks_played = status.blocks_played();
            let (mode, index, block, row) = (
                status.play_mode(),
                status.sequence_index(),
                status.pattern(),
                status.row(),
            );
            let waiting = self.waiting_for_jump(block, row);
            // a block plays outside the sequence
            if !waiting && matches!(mode, PlayMode::Song | PlayMode::SongLoop) {
                self.follow_sequence(index, blocks_played);
            }
            if !waiting {
                self.select_block(block);
            }
        }
    }

    pub fn open_dialog(&mut self, dialog: Dialog) {
        self.pending_dialogs.push(dialog);
    }

    pub fn take_pending_dialogs(&mut self) -> Vec<Dialog> {
        return std::mem::take(&mut self.pending_dialogs);
    }

    pub fn project(&self) -> &OctamedicProject {
        return &self.project;
    }

    pub fn project_mut(&mut self) -> &mut OctamedicProject {
        self.has_changes = true;
        return &mut self.project;
    }

    pub fn set_palette(&mut self, palette: IntuitionColorPalette) {
        self.palette = palette;
        let colors = song_palette(&self.palette);
        self.project_mut().set_palette(colors);
    }

    pub fn set_palette_channel(&mut self, pen: Pen, channel: Channel, level: u8) {
        let mut palette = self.palette.clone();
        palette.set_channel(pen, channel, level);
        self.set_palette(palette);
    }

    pub fn config(&self) -> &Config {
        return &self.config;
    }

    pub fn config_mut(&mut self) -> &mut Config {
        self.config_changed = true;
        return &mut self.config;
    }

    #[cfg(test)]
    pub fn config_changed(&self) -> bool {
        return self.config_changed;
    }

    #[cfg(test)]
    pub fn set_config_path(&mut self, path: Option<PathBuf>) {
        self.config_path = path;
    }

    pub fn using_fallback(&self) -> bool {
        return self.using_fallback;
    }

    #[cfg(test)]
    pub fn set_using_fallback(&mut self, using_fallback: bool) {
        self.using_fallback = using_fallback;
    }

    // keeps what isn't the song's, like the file browser and which screen is showing
    pub fn load_project(&mut self, project: OctamedicProject) {
        self.stop();
        for track in 0..SONG_TRACKS {
            if self.muted_tracks[track] {
                self.engine.set_track_muted(track, false);
            }
        }
        self.palette = screen_palette(&project.palette());
        self.project = project;
        self.last_song = None;
        self.range = None;
        self.active_song = SongId(0);
        self.active_pattern = PatternId(0);
        self.cursor = EditCursor::default();
        self.active_sequence_index = 0;
        self.active_instrument = InstrumentId(1);
        self.muted_tracks = [false; SONG_TRACKS];
        self.restart_timer();
        self.send_all_to_engine();
        self.reset_history();
        self.mark_saved();
    }

    pub fn song(&self) -> &OctamedicSong {
        return self
            .project
            .get_song(self.active_song)
            .expect("the active song should exist");
    }

    pub fn song_mut(&mut self) -> &mut OctamedicSong {
        self.has_changes = true;
        let song = self.active_song;
        return self
            .project
            .get_song_mut(song)
            .expect("the active song should exist");
    }

    pub fn active_pattern(&self) -> Option<&OctamedicPattern> {
        return self.song().get_pattern(&self.active_pattern);
    }

    // not through song_mut: an edit can be undone, so `is_saved` goes by the history for these
    pub fn active_pattern_mut(&mut self) -> Option<&mut OctamedicPattern> {
        let id = self.active_pattern;
        self.changed_patterns.insert(id);
        return self.song_and_history().0.get_pattern_mut(id);
    }

    pub fn toggle_highlight(&mut self, line: usize) {
        if let Some(line) = self
            .active_pattern_mut()
            .and_then(|pattern| pattern.lines.get_mut(line))
        {
            line.highlighted = !line.highlighted;
        }
    }

    pub fn header_mode(&self) -> HeaderMode {
        return self.header_mode;
    }

    pub fn main_mode(&self) -> MainMode {
        return self.main_mode;
    }

    pub fn last_editor(&self) -> MainMode {
        return self.last_editor;
    }

    pub fn set_modes(&mut self, header: HeaderMode, main: MainMode) {
        self.header_mode = header;
        self.main_mode = main;
        if main.is_editor() {
            self.last_editor = main;
        }
    }

    pub fn is_playing(&self) -> bool {
        return self.engine.status().play_mode() != PlayMode::Paused;
    }

    pub fn time(&self) -> Duration {
        return self.time;
    }

    pub fn timer(&self) -> Duration {
        return self.timer + self.timer_resumed.map_or(Duration::ZERO, |at| at.elapsed());
    }

    // SPACE=DEL only takes the space bar in the block editor in edit mode, elsewhere it still stops
    pub fn space_bar_deletes(&self) -> bool {
        return self.space_deletes
            && self.cursor.edit_mode
            && self.main_mode() == MainMode::BlockEditor;
    }

    pub fn is_track_muted(&self, track: usize) -> bool {
        return self.muted_tracks.get(track).copied().unwrap_or(false);
    }

    pub fn set_track_muted(&mut self, track: usize, muted: bool) {
        if self.is_track_muted(track) != muted {
            self.toggle_track_mute(track);
        }
    }

    pub fn set_all_tracks_muted(&mut self, muted: bool) {
        for track in 0..SONG_TRACKS {
            self.set_track_muted(track, muted);
        }
    }

    pub fn toggle_track_mute(&mut self, track: usize) {
        let Some(muted) = self.muted_tracks.get_mut(track) else {
            return;
        };
        *muted = !*muted;
        self.engine.set_track_muted(track, *muted);
    }

    pub fn restart_timer(&mut self) {
        self.timer = Duration::ZERO;
        self.timer_resumed = self.timer_resumed.map(|_| Instant::now());
    }

    pub fn is_saved(&self) -> bool {
        return !self.has_changes
            && self.changed_patterns.is_empty()
            && self.history.position() == self.saved_position;
    }

    pub fn mark_saved(&mut self) {
        self.record_history();
        self.has_changes = false;
        self.saved_position = self.history.position();
    }

    pub fn open_prompt(&mut self, prompt: Prompt) {
        self.prompt = Some(prompt);
    }

    pub fn profiler_overlay_shown(&self) -> bool {
        return self.profiler_overlay;
    }

    /// With the profiler off in the settings there's nothing to show, and it isn't started here.
    pub fn toggle_profiler_overlay(&mut self) {
        if !self.config.profiler {
            self.notify("The profiler is off in settings");
            return;
        }
        self.profiler_overlay = !self.profiler_overlay;
    }

    pub fn toggle_fullscreen(&mut self) {
        self.fullscreen_toggled = true;
    }

    /// Whether the fullscreen key was pressed since the last call.
    pub fn take_fullscreen_toggle(&mut self) -> bool {
        return std::mem::take(&mut self.fullscreen_toggled);
    }

    pub fn fullscreen(&self) -> bool {
        return self.config.fullscreen;
    }

    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        if fullscreen != self.config.fullscreen {
            self.config_mut().fullscreen = fullscreen;
        }
    }

    pub fn notify(&mut self, notification: impl Into<String>) {
        self.notification = Some(notification.into());
        self.notified_at = Instant::now();
    }

    /// Each goes in the debug console, and the notification bar shows the one there is, or that
    /// there were more.
    pub fn report_startup_errors(&mut self, errors: Vec<String>) {
        let notification = match errors.as_slice() {
            [] => return,
            [error] => error.clone(),
            _ => MULTIPLE_ERRORS.to_owned(),
        };
        for error in errors {
            self.debug(error);
        }
        self.notify(notification);
    }

    pub fn debug(&mut self, line: impl Into<String>) {
        if self.debug_lines.len() == MAX_DEBUG_LINES {
            self.debug_lines.pop_front();
        }
        self.debug_lines.push_back(line.into());
    }

    pub fn debug_lines(&self) -> &VecDeque<String> {
        return &self.debug_lines;
    }

    pub fn request_exit(&mut self) {
        self.exit_requested = true;
    }

    /// Runs `action` now if the song is saved, otherwise once the unsaved changes prompt gets a
    /// yes.
    pub fn confirm_if_unsaved(&mut self, action: impl FnOnce(&mut AppState) + 'static) {
        if self.is_saved() {
            action(self);
        } else {
            self.open_prompt(Prompt::yes_no(UNSAVED_PROMPT, action));
        }
    }

    pub fn play_song(&mut self, sequence_index: usize, row: usize) {
        self.send_all_to_engine();
        self.engine.play_song(sequence_index, row, !self.recording);
        self.playback_start_time = Some(Instant::now());
    }

    pub fn play_pattern(&mut self, id: PatternId, row: usize) {
        self.send_all_to_engine();
        self.engine.play_pattern(id, row, !self.recording);
        self.playback_start_time = Some(Instant::now());
    }

    pub fn video(&self) -> VideoStandard {
        return self.config.video;
    }

    pub fn set_video(&mut self, video: VideoStandard) {
        self.config_mut().video = video;
        self.engine.set_machine(video.clock());
    }

    pub fn audio_failed(&self) -> bool {
        return self.audio_failed;
    }

    pub fn output_device(&self) -> Option<&str> {
        return self.config.output.device.as_deref();
    }

    /// MIDI ACTIVE: whether MIDI is used at all.
    pub fn midi_active(&self) -> bool {
        return self.midi.active;
    }

    pub fn set_midi_active(&mut self, active: bool) {
        self.midi.active = active;
        self.connect_midi_input();
        self.connect_midi_output();
    }

    /// INPUT: whether notes from the MIDI keyboard play and go into the editor.
    pub fn midi_note_input(&self) -> bool {
        return self.midi.note_input;
    }

    pub fn set_midi_note_input(&mut self, on: bool) {
        self.midi.note_input = on;
        self.connect_midi_input();
    }

    /// SEND SYNC: whether the MIDI clock, and start, continue and stop with the song position,
    /// go out.
    pub fn midi_send_sync(&self) -> bool {
        return self.midi.send_sync;
    }

    pub fn set_midi_send_sync(&mut self, on: bool) {
        self.midi.send_sync = on;
        self.engine.set_send_sync(on);
    }

    /// EXT SYNC: whether the tempo follows the MIDI clock coming in.
    pub fn midi_ext_sync(&self) -> bool {
        return self.midi.ext_sync;
    }

    pub fn set_midi_ext_sync(&mut self, on: bool) {
        self.midi.ext_sync = on;
        self.engine.set_ext_sync(on);
    }

    /// The active instrument's MIDI channel, 1 to 16, or None for NO MIDI.
    pub fn midi_channel(&self) -> Option<u8> {
        return self
            .song()
            .instrument(self.active_instrument)
            .and_then(|instrument| instrument.midi.channel);
    }

    pub fn set_midi_channel(&mut self, channel: Option<u8>) {
        let channel = channel.filter(|channel| (1..=MIDI_CHANNELS).contains(channel));
        // there's nothing to edit on an instrument that isn't there
        if channel != self.midi_channel() {
            self.edit_active_instrument(|instrument| instrument.midi.channel = channel);
        }
    }

    pub fn midi_input_device(&self) -> Option<&SavedMidiPort> {
        return self.config.midi.input.as_ref();
    }

    /// Listens to this MIDI port from now on, or to none.
    pub fn set_midi_input_device(&mut self, device: Option<SavedMidiPort>) {
        if device != self.config.midi.input {
            self.config_mut().midi.input = device;
        }
        self.connect_midi_input();
    }

    /// Milliseconds the MIDI goes out after the sound, before it when negative.
    pub fn midi_offset(&self) -> i32 {
        return self.config.midi.offset_ms;
    }

    pub fn set_midi_offset(&mut self, milliseconds: i32) {
        let milliseconds = milliseconds.clamp(-MAX_OFFSET_MS, MAX_OFFSET_MS);
        if milliseconds != self.config.midi.offset_ms {
            self.config_mut().midi.offset_ms = milliseconds;
        }
        self.engine.set_midi_offset(milliseconds);
    }

    pub fn midi_output_device(&self) -> Option<&SavedMidiPort> {
        return self.config.midi.output.as_ref();
    }

    /// Sends to this MIDI port from now on, or to none.
    pub fn set_midi_output_device(&mut self, device: Option<SavedMidiPort>) {
        if device != self.config.midi.output {
            self.config_mut().midi.output = device;
        }
        self.connect_midi_output();
    }

    // open while MIDI is active. A port that isn't there says so and stays saved
    fn connect_midi_output(&mut self) {
        self.engine.set_midi_output(None);
        self.midi_sent = None;
        let Some(device) = self.config.midi.output.clone().filter(|_| self.midi.active) else {
            return;
        };
        let opened = port_id(output_devices(), &device).and_then(|id| MidiPortSender::connect(&id));
        match opened {
            Ok(sender) => {
                let (sender, sent) = LoggedMidiSink::new(sender);
                self.midi_sent = Some(sent);
                self.engine.set_midi_output(Some(Box::new(sender)));
            }
            Err(error) => self.notify(format!("MIDI output: {error}")),
        }
    }

    /// Whether a MIDI input is open and being listened to.
    pub fn midi_input_active(&self) -> bool {
        return self.midi_listener.is_some();
    }

    // open while MIDI and its note input are both on. A port that isn't there says so and stays
    // saved, for when it's plugged in
    fn connect_midi_input(&mut self) {
        self.midi_listener = None;
        // nothing is coming to let go of the notes that were down
        for (_, track) in std::mem::take(&mut self.midi_notes) {
            self.release_note(track);
        }
        let listening = self.midi.active && self.midi.note_input;
        let Some(device) = self.config.midi.input.clone().filter(|_| listening) else {
            return;
        };
        let wake = self.midi_waker.clone();
        let opened =
            port_id(input_devices(), &device).and_then(|id| MidiPortListener::connect(&id, wake));
        match opened {
            Ok(listener) => self.midi_listener = Some(listener),
            Err(error) => self.notify(format!("MIDI input: {error}")),
        }
    }

    /// Called from MIDI's own thread as each message comes in, so the window's event loop can
    /// call [`take_midi`](Self::take_midi) straight away instead of at the next frame.
    pub fn set_midi_waker(&mut self, wake: MidiWaker) {
        self.midi_waker = Some(wake);
        // one that's open already was opened without it
        if self.midi_listener.is_some() {
            self.connect_midi_input();
        }
    }

    /// Plays, and writes in edit mode, what the MIDI keyboard sent since the last time.
    pub fn take_midi(&mut self) {
        let messages: Vec<Vec<u8>> = self
            .midi_listener
            .iter()
            .flat_map(|listener| listener.messages())
            .collect();
        for bytes in messages {
            self.take_midi_message(&bytes);
        }
    }

    /// Waits until `deadline`, taking what the MIDI keyboard sends as it comes rather than at
    /// the next frame. Without a MIDI input it only sleeps.
    pub fn wait_for_midi(&mut self, deadline: Instant) {
        while Instant::now() < deadline {
            let Some(listener) = &self.midi_listener else {
                std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
                return;
            };
            let Some(bytes) = listener.next_before(deadline) else {
                return;
            };
            self.take_midi_message(&bytes);
        }
    }

    fn take_midi_message(&mut self, bytes: &[u8]) {
        if let Some(line) = describe("in", bytes) {
            self.debug(line);
        }
        if let Some(event) = MidiNoteEvent::parse(bytes) {
            self.handle_midi(event);
        }
    }

    fn handle_midi(&mut self, event: MidiNoteEvent) {
        match event {
            MidiNoteEvent::NoteOn { note, .. } => self.midi_note_on(note),
            MidiNoteEvent::NoteOff { note, .. } => self.midi_note_off(note),
        }
    }

    /// A MIDI key going down plays like a typed note, and is written to the block in edit mode.
    pub fn midi_note_on(&mut self, midi_note: u8) {
        let Some(value) = octamed_note(midi_note) else {
            return;
        };
        let note = OctamedicNote { value };
        let cursor = self.cursor;
        self.play_note(cursor.track, note);
        // a track plays one note at a time, so a key still down there no longer has a note to let
        // go of. otherwise it would cut this one off when it comes up
        self.midi_notes
            .retain(|&(held, track)| held != midi_note && track != cursor.track);
        self.midi_notes.push((midi_note, cursor.track));
        let writes = cursor.edit_mode && cursor.column == 0;
        if !writes || self.main_mode != MainMode::BlockEditor {
            return;
        }
        self.enter_note(cursor.track, cursor.line, note);
        if self.play_on_note && !self.is_playing() {
            self.start(PlayStart::Block);
        }
        self.advance_after_note();
    }

    /// A MIDI key coming up lets go of its note.
    pub fn midi_note_off(&mut self, midi_note: u8) {
        let Some(index) = self
            .midi_notes
            .iter()
            .position(|&(held, _)| held == midi_note)
        else {
            return;
        };
        let (_, track) = self.midi_notes.remove(index);
        self.release_note(track);
    }

    /// The device the sample editor records from, `None` for the system's default. Nothing has
    /// it open, so it's only opened when something records.
    pub fn input_device(&self) -> Option<&str> {
        return self.config.input.device.as_deref();
    }

    pub fn set_input_device(&mut self, device: Option<String>) {
        if device != self.config.input.device {
            self.config_mut().input.device = device;
        }
    }

    /// In decibels.
    pub fn input_gain(&self) -> f32 {
        return self.config.input.gain;
    }

    pub fn set_input_gain(&mut self, gain: f32) {
        if gain != self.config.input.gain {
            self.config_mut().input.gain = gain;
        }
    }

    pub fn hears_input(&self) -> bool {
        return self.config.input.hear;
    }

    pub fn set_hears_input(&mut self, hear: bool) {
        if hear != self.config.input.hear {
            self.config_mut().input.hear = hear;
        }
    }

    pub fn input_channel(&self) -> SampleChannel {
        return self.config.input.channel;
    }

    pub fn set_input_channel(&mut self, channel: SampleChannel) {
        if channel != self.config.input.channel {
            self.config_mut().input.channel = channel;
        }
    }

    pub fn sampling(&self) -> Option<SamplingMode> {
        let sampling = self.sampling.as_ref()?;
        return Some(match &sampling.purpose {
            SamplingPurpose::Monitor => SamplingMode::Monitor,
            SamplingPurpose::Record { recorder: None, .. } => SamplingMode::ReadyToRecord,
            SamplingPurpose::Record { .. } => SamplingMode::Recording,
        });
    }

    /// How long RECORD takes to fill the buffer, the buffer's length over the rate.
    pub fn record_seconds(&self) -> Option<f64> {
        let SamplingPurpose::Record { rate, length, .. } = self.sampling.as_ref()?.purpose else {
            return None;
        };
        return Some(length as f64 / rate.max(1) as f64);
    }

    pub fn start_monitoring(&mut self) {
        self.start_sampling(SamplingPurpose::Monitor);
    }

    /// Shows the input until the left mouse button starts recording `length` samples at `rate`.
    pub fn start_recording(&mut self, rate: u32, length: usize) {
        self.start_sampling(SamplingPurpose::Record {
            rate,
            length,
            recorder: None,
        });
    }

    // says why if the input can't be opened
    fn start_sampling(&mut self, purpose: SamplingPurpose) {
        // closed first, the device might not open twice
        self.sampling = None;
        let passthrough = self
            .hears_input()
            .then(|| self.engine.passthrough().clone());
        let settings = InputSettings::new(self.input_channel(), self.input_gain());
        match AudioInput::open(self.input_device(), settings, passthrough) {
            Ok(input) => self.sampling = Some(Sampling { input, purpose }),
            Err(error) => self.notify(format!("NO INPUT: {error}")),
        }
    }

    #[cfg(test)]
    pub fn start_sampling_without_input(&mut self, mode: SamplingMode) {
        let purpose = match mode {
            SamplingMode::Monitor => SamplingPurpose::Monitor,
            SamplingMode::ReadyToRecord | SamplingMode::Recording => SamplingPurpose::Record {
                rate: 8000,
                length: 4,
                recorder: (mode == SamplingMode::Recording).then(|| Recorder::new(0, 8000, 4)),
            },
        };
        let input = AudioInput::disconnected();
        self.sampling = Some(Sampling { input, purpose });
    }

    pub fn stop_sampling(&mut self) {
        self.sampling = None;
    }

    /// Like OctaMED: any button stops MONITOR. Ready to record, the left one starts it and the
    /// right one gives up; recording, the right one stops it early.
    pub fn sampling_click(&mut self, button: MouseButton) {
        let Some(sampling) = &mut self.sampling else {
            return;
        };
        let SamplingPurpose::Record {
            rate,
            length,
            recorder,
        } = &mut sampling.purpose
        else {
            self.stop_sampling();
            return;
        };
        match (recorder.is_some(), button) {
            (false, MouseButton::Left) => {
                // what came in before the click isn't part of it
                sampling.input.take(&mut Vec::new());
                *recorder = Some(Recorder::new(sampling.input.sample_rate(), *rate, *length));
            }
            (false, MouseButton::Right) => self.stop_sampling(),
            (true, MouseButton::Right) => self.finish_recording(),
            (true, MouseButton::Left) => {}
        }
    }

    /// What the input's sent since the last call, onto the end of `into`, and into the recording
    /// if there is one, which ends when the buffer's full.
    pub fn take_input(&mut self, into: &mut Vec<f32>) {
        let Some(sampling) = &mut self.sampling else {
            return;
        };
        let start = into.len();
        sampling.input.take(into);
        let recorder = match &mut sampling.purpose {
            SamplingPurpose::Record {
                recorder: Some(recorder),
                ..
            } => recorder,
            _ => return,
        };
        if recorder.record(&into[start..]) {
            self.finish_recording();
        }
    }

    fn finish_recording(&mut self) {
        let Some(Sampling {
            purpose:
                SamplingPurpose::Record {
                    recorder: Some(recorder),
                    ..
                },
            ..
        }) = self.sampling.take()
        else {
            return;
        };
        self.recorded = Some(recorder.into_recorded());
    }

    /// What's been recorded so far, while recording.
    pub fn recorded_so_far(&self) -> Option<&[i8]> {
        return match &self.sampling.as_ref()?.purpose {
            SamplingPurpose::Record {
                recorder: Some(recorder),
                ..
            } => Some(recorder.recorded()),
            _ => None,
        };
    }

    /// What the last recording got, once.
    pub fn take_recording(&mut self) -> Option<Vec<i8>> {
        return self.recorded.take();
    }

    /// Starts the engine on the given device without fallback.
    fn try_open_audio(&mut self, device: Option<&str>) -> Result<(), String> {
        let engine = match EngineHandle::spawn(self.config.video.clock(), device) {
            Ok(engine) => engine,
            Err(error) => {
                self.audio_failed = true;
                return Err(format!("NO AUDIO: {error}"));
            }
        };
        self.engine = engine;
        self.audio_failed = false;
        self.send_all_to_engine();
        for track in (0..SONG_TRACKS).filter(|&track| self.muted_tracks[track]) {
            self.engine.set_track_muted(track, true);
        }
        self.engine.set_mono(self.config.output.mono);
        self.engine
            .set_preview_volume(preview_volume(self.preview_gain()));
        self.engine.set_midi_offset(self.config.midi.offset_ms);
        self.engine.set_send_sync(self.midi.send_sync);
        self.engine.set_ext_sync(self.midi.ext_sync);
        self.connect_midi_output();
        self.engine_active_instrument = None;
        return Ok(());
    }

    /// Starts the engine again on `device`, or the default one with `None`, which stops playing.
    /// If that can't be opened it goes back to the one before. The same device again only opens
    /// if the last try failed, or if we were running on a fallback device.
    pub fn set_output_device(&mut self, device: Option<String>) {
        if device == self.config.output.device && !self.audio_failed && !self.using_fallback {
            return;
        }
        self.stop();
        // closed first, the new one could be the same hardware
        self.engine = EngineHandle::disconnected();
        let target = device.clone();
        let previous = std::mem::replace(&mut self.config_mut().output.device, device);
        if let Err(error) = self.try_open_audio(target.as_deref()) {
            if self.config.output.device != previous {
                self.config_mut().output.device = previous.clone();
                let _ = self.try_open_audio(previous.as_deref());
            }
            self.notify(error);
        } else {
            self.using_fallback = false;
        }
    }

    /// Starts the engine on the output device and sends it everything, or gives back why it
    /// can't. If a saved device can't be opened it falls back to the default device for this
    /// run, keeping the saved setting for when the device returns.
    pub fn open_audio(&mut self) -> Result<(), String> {
        let saved = self.config.output.device.clone();
        match self.try_open_audio(saved.as_deref()) {
            Ok(()) => {
                self.using_fallback = false;
                return Ok(());
            }
            Err(error) => {
                if saved.is_some() && self.try_open_audio(None).is_ok() {
                    self.using_fallback = true;
                    let name = saved.as_deref().unwrap_or("saved device");
                    return Err(format!("Couldn't open {name}, using default: {error}"));
                }
                self.using_fallback = false;
                return Err(error);
            }
        }
    }

    pub fn mono(&self) -> bool {
        return self.config.output.mono;
    }

    pub fn preview_gain(&self) -> f32 {
        return within_preview_range(self.config.output.preview_gain);
    }

    pub fn set_preview_gain(&mut self, gain: f32) {
        let gain = within_preview_range(gain);
        if gain != self.config.output.preview_gain {
            self.config_mut().output.preview_gain = gain;
        }
        self.engine.set_preview_volume(preview_volume(gain));
    }

    pub fn set_mono(&mut self, mono: bool) {
        self.config_mut().output.mono = mono;
        self.engine.set_mono(mono);
    }

    pub fn save_screen_filters(&mut self) {
        self.config_mut().filters = self.screen_filters.to_config();
    }

    pub fn save_config(&mut self) {
        let Some(path) = self.config_path.clone() else {
            return;
        };
        if let Err(error) = self.config.save_to_path(&path) {
            self.debug(format!("Couldn't save config: {error}"));
        }
    }

    pub fn active_meters(&self) -> Meters {
        if self.displays_off {
            return Meters {
                bars: false,
                vu: false,
                scopes: false,
            };
        }
        return self.meters;
    }

    pub fn start(&mut self, start: PlayStart) {
        self.queued_sequence_index = None;
        let line = self.cursor.line;
        match start {
            PlayStart::Song => self.play_song(0, 0),
            PlayStart::ContinueSong if self.on_empty_sequence_slot() => return,
            PlayStart::ContinueSong => self.play_song(self.active_sequence_index, line),
            PlayStart::Block => self.play_pattern(self.active_pattern, 0),
            PlayStart::ContinueBlock => self.play_pattern(self.active_pattern, line),
        }
        if matches!(start, PlayStart::Song | PlayStart::Block) {
            self.restart_timer();
        }
        self.started = Some(start);
    }

    pub fn started(&self) -> Option<PlayStart> {
        return self.started;
    }

    pub fn stop(&mut self) {
        self.engine.stop();
        self.started = None;
        self.queued_sequence_index = None;
    }

    // plays at `note`, without it going in the song
    pub fn preview(&self, instrument: &OctamedicInstrument, note: u8) {
        if let Some(sample) = instrument.sample() {
            self.engine
                .preview(sample.clone(), OctamedicNote { value: note });
        }
    }

    pub fn stop_preview(&self) {
        self.engine.stop_preview();
    }

    pub fn replace_instrument(&mut self, id: InstrumentId, instrument: OctamedicInstrument) {
        let Some(index) = id.index() else {
            return;
        };
        let Some(slot) = self.song_mut().instruments.get_mut(index) else {
            return;
        };
        *slot = Some(instrument.clone());
        self.engine.set_instrument(id, Some(instrument));
    }

    /// Every sample in the song at half level, what the split channel player wants.
    pub fn halve_samples(&mut self) {
        let halved: Vec<_> = (0..MAX_INSTRUMENTS)
            .filter_map(|index| {
                let instrument = self.song().instruments[index].as_ref()?;
                instrument.sample()?;
                return Some((InstrumentId(index as u8 + 1), instrument.halved()));
            })
            .collect();
        for (id, instrument) in halved {
            self.replace_instrument(id, instrument);
        }
    }

    /// Changes the active instrument, putting an empty one in its slot first if there isn't one.
    pub fn edit_active_instrument(&mut self, edit: impl FnOnce(&mut OctamedicInstrument)) {
        let id = self.active_instrument;
        let mut instrument = self
            .song()
            .instrument(id)
            .cloned()
            .unwrap_or_else(|| OctamedicInstrument::new(""));
        edit(&mut instrument);
        self.replace_instrument(id, instrument);
    }

    pub fn set_instrument(&mut self, instrument: u8) -> InstrumentId {
        self.active_instrument.0 = instrument.clamp(1, MAX_INSTRUMENT);
        return self.active_instrument;
    }

    /// Makes the last instrument with a sound active, or the first when none has one.
    pub fn last_filled_instrument(&mut self) -> InstrumentId {
        let last = self.song().instruments.iter().rposition(|slot| {
            slot.as_ref()
                .is_some_and(|instrument| !matches!(instrument.kind, InstrumentKind::Empty))
        });
        return self.set_instrument(last.map_or(1, |index| index as u8 + 1));
    }

    pub fn next_instrument(&mut self) -> InstrumentId {
        self.active_instrument.0 = self
            .active_instrument
            .0
            .saturating_add(1)
            .min(MAX_INSTRUMENT);
        return self.active_instrument;
    }

    /// Moves the active instrument by `delta`, stopping at the first and last.
    pub fn move_instrument(&mut self, delta: i32) -> InstrumentId {
        let instrument = (self.active_instrument.0 as i32 + delta).clamp(1, MAX_INSTRUMENT as i32);
        return self.set_instrument(instrument as u8);
    }

    pub fn prev_instrument(&mut self) -> InstrumentId {
        self.active_instrument.0 = self.active_instrument.0.saturating_sub(1).max(1);
        return self.active_instrument;
    }

    pub fn next_sequence(&mut self) -> PatternId {
        let slot = self.song().sequence().len();
        return self.go_to_sequence(self.active_sequence_index.saturating_add(1).min(slot));
    }

    pub fn prev_sequence(&mut self) -> PatternId {
        return self.set_sequence(self.active_sequence_index.saturating_sub(1));
    }

    pub fn on_empty_sequence_slot(&self) -> bool {
        return self.active_sequence_index >= self.song().sequence().len();
    }

    pub fn set_sequence(&mut self, index: usize) -> PatternId {
        let last = self.song().sequence().len().saturating_sub(1);
        return self.go_to_sequence(index.min(last));
    }

    fn go_to_sequence(&mut self, index: usize) -> PatternId {
        self.keep_sequence_index_inside(index);
        let Some(block) = self
            .song()
            .sequence()
            .get(self.active_sequence_index)
            .copied()
        else {
            if self.is_playing_song() {
                self.queued_at_block = self.engine.status().blocks_played();
                self.queued_sequence_index = Some(self.active_sequence_index);
                self.engine.queue_sequence_index(None);
            }
            return self.active_pattern;
        };
        if self.is_playing_song() {
            let playing = self.engine.status().sequence_index();
            let queued =
                (self.active_sequence_index != playing).then_some(self.active_sequence_index);
            self.queued_at_block = self.engine.status().blocks_played();
            self.queued_sequence_index = queued;
            self.engine.queue_sequence_index(queued);
        } else {
            self.select_block(block.0 as usize);
        }
        return block;
    }

    fn is_playing_song(&self) -> bool {
        return matches!(
            self.engine.status().play_mode(),
            PlayMode::Song | PlayMode::SongLoop
        );
    }

    // the queued position stays selected until the engine starts its next block, which is the one
    // after it
    fn follow_sequence(&mut self, playing: usize, blocks_played: usize) {
        match self.queued_sequence_index {
            Some(queued)
                if queued >= self.song().sequence().len()
                    || blocks_played == self.queued_at_block =>
            {
                self.keep_sequence_index_inside(queued)
            }
            _ => {
                self.queued_sequence_index = None;
                self.keep_sequence_index_inside(playing);
            }
        }
    }

    /// Lines the cursor moves after entering something, and with the arrows.
    pub fn move_down(&mut self) {
        let lines = self
            .active_pattern()
            .map_or(0, |pattern| pattern.line_count());
        self.cursor.move_lines(self.line_step() as isize, lines);
    }

    pub fn line_step(&self) -> usize {
        if self.space_enabled {
            return self.used_space_value();
        }
        return 1;
    }

    pub fn used_space_value(&self) -> usize {
        return self.space_value.max(1) as usize;
    }

    pub fn increase_space_value(&mut self) {
        self.space_value = (self.space_value + 1).min(MAX_SPACE_VALUE);
    }

    pub fn decrease_space_value(&mut self) {
        self.space_value = self.space_value.saturating_sub(1);
    }

    // both stop at the ends, like OctaMED, rather than making a block
    pub fn next_pattern(&mut self) {
        self.change_block(self.active_pattern.0 as usize + 1);
    }

    pub fn prev_pattern(&mut self) {
        self.change_block((self.active_pattern.0 as usize).saturating_sub(1));
    }

    /// Picks a block as the user. While playing, the new block takes over under the playhead.
    pub fn change_block(&mut self, index: usize) {
        let before = self.active_pattern;
        self.select_block(index);
        if self.active_pattern != before && self.is_playing() {
            self.move_playback(true);
        }
    }

    /// Moves playback to the cursor's line in the active block, without waiting for the block to
    /// end or cutting off the notes that are sounding.
    pub fn jump_playback(&mut self) {
        self.move_playback(false);
    }

    // a block change keeps the row and tick the engine is on, so the pending jump holds the row
    // the engine will report
    fn move_playback(&mut self, switch_block: bool) {
        let block = self.active_pattern;
        let row = if switch_block {
            let last = self
                .active_pattern()
                .map_or(0, |pattern| pattern.line_count().saturating_sub(1));
            self.engine.status().row().min(last)
        } else {
            self.cursor.line
        };
        let playing = self.engine.status().sequence_index();
        let sequence = self.song().sequence();
        let index = if sequence.get(playing) == Some(&block) {
            Some(playing)
        } else {
            sequence.iter().position(|&id| id == block)
        };
        let in_song = self.is_playing_song();
        match index {
            // a block outside the sequence can only be played on its own, which restarts
            None if in_song => {
                let started = self.playback_start_time;
                self.play_pattern(block, row);
                self.playback_start_time = started;
            }
            _ => {
                let index = index.unwrap_or(0);
                self.send_changes_to_engine();
                if in_song {
                    self.active_sequence_index = index;
                    self.queued_sequence_index = None;
                    self.engine.queue_sequence_index(None);
                }
                if switch_block {
                    self.engine.switch_block(index, block);
                } else {
                    self.engine.jump(index, block, row);
                }
            }
        }
        self.pending_jump = Some(PendingJump {
            at: Instant::now(),
            block: block.0 as usize,
            row,
        });
    }

    // the engine takes a moment to apply a jump, and following it meanwhile would undo it
    pub fn waiting_for_jump(&mut self, block: usize, row: usize) -> bool {
        let Some(jump) = self.pending_jump else {
            return false;
        };
        if jump.at.elapsed() >= JUMP_WAIT || (block, row) == (jump.block, jump.row) {
            self.pending_jump = None;
            return false;
        }
        return true;
    }

    pub fn select_block(&mut self, index: usize) {
        let last = self.song().patterns().len().saturating_sub(1);
        self.active_pattern = PatternId(index.min(last).min(u8::MAX as usize) as u8);
        self.clamp_cursor_to_active_pattern();
    }

    pub fn clamp_cursor_to_active_pattern(&mut self) {
        let (lines, tracks) = self.active_pattern().map_or((1, 1), |pattern| {
            (pattern.line_count(), pattern.track_count())
        });
        self.cursor.clamp(lines, tracks);
    }

    pub fn set_octave(&mut self, octave: u8) {
        self.current_octave = octave.clamp(1, MAX_OCTAVE);
    }

    pub fn set_tempo(&mut self, tempo: OctamedicTempo) {
        *self.song_mut().tempo_mut() = tempo;
        self.engine.set_tempo(tempo);
    }

    pub fn replace_pattern(&mut self, id: PatternId, pattern: OctamedicPattern) {
        let song = self.song_and_history().0;
        if song.replace_shared_pattern(id, Arc::new(pattern)).is_some() {
            self.changed_patterns.insert(id);
        }
    }

    pub fn set_block_name(&mut self, name: &str) {
        self.edit_pattern_untracked(|pattern| pattern.name = name.to_owned());
    }

    // for edits undo leaves alone, like the block's name
    pub fn edit_pattern_untracked(&mut self, edit: impl FnOnce(&mut OctamedicPattern)) {
        self.record_history();
        if let Some(pattern) = self.active_pattern_mut() {
            edit(pattern);
        }
        // undo can't take it back, so it's unsaved like any other change of that kind
        self.has_changes = true;
        let (song, history) = self.song_and_history();
        history.accept(song.patterns());
    }

    pub fn set_song_name(&mut self, name: &str) {
        self.song_mut().set_name(name);
    }

    pub fn set_track_volume(&mut self, track: usize, volume: u8) {
        let volume = volume.min(MAX_VOLUME);
        let current = self
            .song()
            .track_volumes
            .get(track)
            .map(|volume| volume.get());
        if current.is_none_or(|current| current == volume) {
            return;
        }
        self.song_mut().track_volumes[track].set(volume);
        self.engine.set_track_volume(track, volume);
    }

    pub fn set_master_volume(&mut self, volume: u8) {
        let volume = volume.min(MAX_VOLUME);
        if self.song().master_volume.get() == volume {
            return;
        }
        self.song_mut().master_volume.set(volume);
        self.engine.set_master_volume(volume);
    }

    pub fn set_volumes_hex(&mut self, hex: bool) {
        if self.song().flags.volumes_hex != hex {
            self.song_mut().flags.volumes_hex = hex;
            self.engine.set_volumes_hex(hex);
        }
    }

    /// Like `set_volumes_hex`, rewriting every volume command in the song so it still plays the
    /// same. What Shift-click on HEX or DEC does.
    pub fn convert_volumes_hex(&mut self, hex: bool) {
        if self.song().flags.volumes_hex == hex {
            return;
        }
        let changed = self.song_mut().convert_volume_commands(hex);
        self.changed_patterns.extend(changed);
        self.set_volumes_hex(hex);
        // an older step would put back a volume in the other format
        self.reset_history();
    }

    pub fn set_filter(&mut self, on: bool) {
        if self.song().flags.filter_on != on {
            self.song_mut().flags.filter_on = on;
        }
        self.engine.set_filter(on);
    }

    pub fn set_st_slides(&mut self, on: bool) {
        if self.song().flags.st_slides != on {
            self.song_mut().flags.st_slides = on;
        }
        self.engine.set_st_slides(on);
    }

    pub fn set_player_mode(&mut self, mode: PlayerMode) {
        if self.song().flags.player_mode != mode {
            self.song_mut().flags.player_mode = mode;
        }
        self.engine.set_player_mode(mode);
    }

    pub fn key_to_note(&self, key: char) -> Option<OctamedicNote> {
        let key = key.to_ascii_lowercase();
        let semitone = BOTTOM_OCTAVE_KEYS
            .iter()
            .position(|&k| k == key)
            .or_else(|| {
                TOP_OCTAVE_KEYS
                    .iter()
                    .position(|&k| k == key)
                    .map(|n| n + SEMITONES as usize)
            })? as u8;
        // note 1 is C-1
        return Some(OctamedicNote {
            value: 1 + semitone + SEMITONES * (self.current_octave - 1),
        });
    }

    pub fn play_note(&self, track: usize, note: OctamedicNote) {
        self.engine.play_note(track, note, self.active_instrument);
    }

    pub fn release_note(&self, track: usize) {
        self.engine.release_note(track);
    }

    // returns whether the cell changed
    pub fn edit_track(
        &mut self,
        line: usize,
        track: usize,
        edit: impl FnOnce(&mut OctamedicPatternTrack),
    ) -> bool {
        let Some(&previous) = self
            .active_pattern()
            .and_then(|pattern| pattern.track(line, track))
        else {
            return false;
        };
        let mut cell = previous;
        edit(&mut cell);
        if cell == previous {
            return false;
        }
        if let Some(slot) = self
            .active_pattern_mut()
            .and_then(|pattern| pattern.track_mut(line, track))
        {
            *slot = cell;
        }
        return true;
    }

    pub fn play_key(&self, track: usize, key: char) -> Option<OctamedicNote> {
        let note = self.key_to_note(key)?;
        self.play_note(track, note);
        return Some(note);
    }

    pub fn enter_key(&mut self, track: usize, line: usize, key: char) -> Option<OctamedicNote> {
        let note = self.play_key(track, key)?;
        self.enter_note(track, line, note);
        return Some(note);
    }

    /// Takes the cell at `line` out of `track`, the rest of the track closing the gap from below.
    pub fn pull_up(&mut self, line: usize, track: usize) {
        if let Some(pattern) = self.active_pattern_mut() {
            pattern.pull_track_up(line, track);
        }
    }

    /// Opens an empty cell at `line` in `track`, pushing the rest of the track down and off the end.
    pub fn push_down(&mut self, line: usize, track: usize) {
        if let Some(pattern) = self.active_pattern_mut() {
            pattern.push_track_down(line, track);
        }
    }

    /// INS.TRK: an empty track at the cursor's, the rightmost one dropping off.
    pub fn insert_track(&mut self) {
        let track = self.cursor.track;
        if let Some(pattern) = self.active_pattern_mut() {
            pattern.insert_track(track);
        }
    }

    /// DEL.TRK: the cursor's track goes, the ones right of it moving left.
    pub fn delete_track(&mut self) {
        let track = self.cursor.track;
        if let Some(pattern) = self.active_pattern_mut() {
            pattern.delete_track(track);
        }
    }

    pub fn enter_note(&mut self, track: usize, line: usize, note: OctamedicNote) {
        let instrument = self.active_instrument;
        self.edit_track(line, track, |cell| {
            cell.note = note;
            cell.instrument_id = instrument;
        });
    }

    pub fn enter_instrument(&mut self, track: usize, line: usize, instrument: InstrumentId) {
        if instrument.0 > MAX_INSTRUMENT {
            return;
        }
        self.edit_track(line, track, |cell| cell.instrument_id = instrument);
    }

    pub fn increment_sequence_pattern(&mut self) {
        if self.on_empty_sequence_slot() {
            self.write_empty_sequence_slot(PatternId::ZERO);
            return;
        }
        let active = self.active_sequence_index;
        let last = self.song().patterns().len().saturating_sub(1);
        let last = last.min(u8::MAX as usize) as u8;
        self.edit_sequence(|sequence| {
            if let Some(entry) = sequence.get_mut(active) {
                entry.0 = entry.0.saturating_add(1).min(last);
            }
        });
    }

    pub fn decrement_sequence_pattern(&mut self) {
        if self.on_empty_sequence_slot() {
            let len = self.song().sequence().len();
            if len > 1 {
                self.active_sequence_index = len - 1;
                self.edit_sequence(|sequence| {
                    sequence.pop();
                });
            }
            return;
        }
        let active = self.active_sequence_index;
        self.edit_sequence(|sequence| {
            if let Some(entry) = sequence.get_mut(active) {
                entry.0 = entry.0.saturating_sub(1);
            }
        });
    }

    // after the active entry, so there's a way to add to the end
    pub fn insert_sequence(&mut self, pattern: PatternId) {
        if self.on_empty_sequence_slot() {
            self.write_empty_sequence_slot(pattern);
            return;
        }
        let index = (self.active_sequence_index + 1).min(self.song().sequence().len());
        if self.song().sequence().len() >= MAX_SEQUENCE_ENTRIES {
            return;
        }
        self.active_sequence_index = index;
        self.edit_sequence(|sequence| sequence.insert(index, pattern));
    }

    fn write_empty_sequence_slot(&mut self, pattern: PatternId) {
        if self.song().sequence().len() >= MAX_SEQUENCE_ENTRIES {
            return;
        }
        let index = self.song().sequence().len();
        self.active_sequence_index = index;
        self.edit_sequence(|sequence| sequence.push(pattern));
    }

    // the last entry stays: OctaMED's sequence always plays something
    pub fn delete_sequence(&mut self, index: usize) {
        let len = self.song().sequence().len();
        if len > 1 && index == len - 1 && self.active_sequence_index == index {
            self.active_sequence_index = index - 1;
        }
        self.edit_sequence(|sequence| {
            if sequence.len() > 1 && index < sequence.len() {
                sequence.remove(index);
            }
        });
    }

    pub fn new_block(&mut self) {
        let pattern = self.blank_pattern_like_active();
        self.append_block(pattern);
    }

    pub fn new_default_block(&mut self) {
        let pattern = self.default_pattern();
        self.append_block(pattern);
    }

    pub fn new_block_here(&mut self) {
        let pattern = self.blank_pattern_like_active();
        self.insert_block_here(pattern);
    }

    pub fn new_default_block_here(&mut self) {
        let pattern = self.default_pattern();
        self.insert_block_here(pattern);
    }

    // 64 lines and 4 tracks, 8 for the split channel player
    fn default_pattern(&self) -> OctamedicPattern {
        let mut pattern = OctamedicPattern::new();
        if matches!(self.song().flags.player_mode, PlayerMode::Split { .. }) {
            pattern.set_track_count(8);
        }
        return pattern;
    }

    fn blank_pattern_like_active(&self) -> OctamedicPattern {
        let mut pattern = OctamedicPattern::new();
        if let Some(active) = self.active_pattern() {
            pattern.set_track_count(active.track_count());
            pattern.set_line_count(active.line_count());
        }
        return pattern;
    }

    fn append_block(&mut self, pattern: OctamedicPattern) {
        if self.song().patterns.len() >= MAX_PATTERNS {
            self.notify("Too many blocks");
            return;
        }
        let index = self.song().patterns.len();
        self.song_mut().insert_pattern(index, pattern);
        self.send_all_to_engine();
    }

    fn insert_block_here(&mut self, pattern: OctamedicPattern) {
        if self.song().patterns.len() >= MAX_PATTERNS {
            self.notify("Too many blocks");
            return;
        }
        let index = self.active_pattern.0 as usize;
        let id = self.song_mut().insert_pattern(index, pattern);
        self.active_pattern = id;
        self.range = None;
        self.cursor = EditCursor::default();
        self.send_all_to_engine();
    }

    // no confirmation, matching the real OctaMED
    pub fn delete_last_block(&mut self) {
        let last = self.song().patterns.len().saturating_sub(1);
        self.remove_block(last);
    }

    pub fn delete_this_block(&mut self) {
        self.remove_block(self.active_pattern.0 as usize);
    }

    fn remove_block(&mut self, index: usize) {
        if self.song().patterns.len() <= 1 {
            self.notify("Can't delete the only block");
            return;
        }
        self.song_mut().remove_pattern(index);
        self.range = None;
        let last = self.song().patterns.len().saturating_sub(1) as u8;
        self.active_pattern.0 = self.active_pattern.0.min(last);
        self.clamp_cursor_to_active_pattern();
        self.keep_sequence_index_inside(self.active_sequence_index);
        self.send_all_to_engine();
    }

    pub fn split_block(&mut self) {
        let line = self.cursor.line;
        let can_split = line > 0 && self.active_pattern().is_some_and(|p| p.line_count() > 1);
        if !can_split {
            self.notify("Nothing to split there");
            return;
        }
        if self.song().patterns.len() >= MAX_PATTERNS {
            self.notify("Too many blocks");
            return;
        }
        let index = self.active_pattern.0 as usize;
        let tail = self
            .active_pattern_mut()
            .expect("just checked it's there")
            .split_at(line);
        self.song_mut().insert_pattern(index + 1, tail);
        self.range = None;
        self.cursor.line = 0;
        self.send_all_to_engine();
    }

    pub fn join_block(&mut self) {
        let index = self.active_pattern.0 as usize;
        let Some(next) = self.song().patterns.get(index + 1).cloned() else {
            self.notify("No block after this one");
            return;
        };
        let joined = self
            .active_pattern_mut()
            .is_some_and(|active| active.join(&next));
        if !joined {
            self.notify("Too many lines");
            return;
        }
        // what played the block below now plays the two of them, like what played this one
        for id in self.song_mut().sequence_mut() {
            if id.0 as usize == index + 1 {
                id.0 = index as u8;
            }
        }
        self.song_mut().remove_pattern(index + 1);
        self.range = None;
        self.send_all_to_engine();
    }

    /// SLIDE: VOL, volume commands going evenly between the ones around the cursor in its track.
    pub fn slide_volume(&mut self) {
        let EditCursor { line, track, .. } = self.cursor;
        let hex = self.song().flags.volumes_hex;
        let id = self.active_pattern;
        let Some(pattern) = self.song_and_history().0.get_pattern_mut(id) else {
            return;
        };
        if pattern.slide_volume(line, track, hex) {
            self.changed_patterns.insert(id);
        }
    }

    pub fn cut_track(&mut self) {
        self.copy_track();
        let track = self.cursor.track;
        if let Some(pattern) = self.active_pattern_mut() {
            pattern.clear_track(track);
        }
        self.notify("Cut Track");
    }

    pub fn copy_track(&mut self) {
        let track = self.cursor.track;
        if let Some(pattern) = self.active_pattern() {
            self.clipboard.track = Some(pattern.copy_track(track));
        }
        self.notify("Copy Track");
    }

    pub fn paste_track(&mut self) {
        let Some(buffer) = self.clipboard.track.take() else {
            self.notify("Track buffer is empty");
            return;
        };
        let track = self.cursor.track;
        if let Some(pattern) = self.active_pattern_mut() {
            pattern.paste_track(track, &buffer);
        }
        self.clipboard.track = Some(buffer);
        self.notify("Paste Track");
    }

    pub fn swap_track(&mut self) {
        if self.clipboard.track.is_none() {
            self.notify("Track buffer is empty");
            return;
        }
        let track = self.cursor.track;
        let Some(current) = self
            .active_pattern()
            .map(|pattern| pattern.copy_track(track))
        else {
            return;
        };
        let buffer = self
            .clipboard
            .track
            .replace(current)
            .expect("checked above");
        if let Some(pattern) = self.active_pattern_mut() {
            pattern.paste_track(track, &buffer);
        }
    }

    pub fn cut_block(&mut self) {
        self.copy_block();
        if let Some(pattern) = self.active_pattern_mut() {
            pattern.clear();
        }
        self.notify("Cut Block");
    }

    pub fn copy_block(&mut self) {
        if let Some(pattern) = self.active_pattern() {
            let mut copy = pattern.clone();
            copy.name.clear();
            self.clipboard.block = Some(copy);
        }
        self.notify("Copy Block");
    }

    // the block takes the copied one's size too, so pasting into a new block makes an exact copy
    pub fn paste_block(&mut self) {
        let Some(buffer) = self.clipboard.block.as_ref() else {
            self.notify("Block buffer is empty");
            return;
        };
        let lines = buffer.lines.clone();
        if let Some(pattern) = self.active_pattern_mut() {
            pattern.lines = lines;
        }
        self.clamp_cursor_to_active_pattern();
        self.notify("Paste Block");
    }

    pub fn swap_block(&mut self) {
        let Some(mut buffer) = self.clipboard.block.take() else {
            self.notify("Block buffer is empty");
            return;
        };
        if let Some(pattern) = self.active_pattern_mut() {
            std::mem::swap(&mut pattern.lines, &mut buffer.lines);
        }
        self.clipboard.block = Some(buffer);
        self.clamp_cursor_to_active_pattern();
    }

    pub fn clear_pattern_clipboard(&mut self) {
        self.clipboard.clear_patterns();
    }

    /// The range, if it's in the block that's showing, kept inside the block if that's got
    /// smaller since.
    pub fn active_range(&self) -> Option<BlockRange> {
        let mut range = self
            .range
            .filter(|range| range.block == self.active_pattern)?;
        let pattern = self.active_pattern()?;
        let last = Cell {
            track: pattern.track_count().saturating_sub(1),
            line: pattern.line_count().saturating_sub(1),
        };
        for cell in [&mut range.anchor, &mut range.end] {
            cell.track = cell.track.min(last.track);
            cell.line = cell.line.min(last.line);
        }
        return Some(range);
    }

    pub fn start_range(&mut self, cell: Cell) {
        self.range = Some(BlockRange::at(self.active_pattern, cell));
    }

    /// Takes the range's far corner to `cell`, if it's in the active block.
    pub fn extend_range(&mut self, cell: Cell) {
        if let Some(range) = self
            .range
            .as_mut()
            .filter(|range| range.block == self.active_pattern)
        {
            range.end = cell;
        }
    }

    pub fn select_track_range(&mut self) {
        let lines = self
            .active_pattern()
            .map_or(1, |pattern| pattern.line_count());
        let track = self.cursor.track;
        let mut range = BlockRange::at(self.active_pattern, Cell { track, line: 0 });
        range.end.line = lines - 1;
        self.range = Some(range);
    }

    pub fn select_block_range(&mut self) {
        let (lines, tracks) = self.active_pattern().map_or((1, 1), |pattern| {
            (pattern.line_count(), pattern.track_count())
        });
        let mut range = BlockRange::at(self.active_pattern, Cell::default());
        range.end = Cell {
            track: tracks - 1,
            line: lines - 1,
        };
        self.range = Some(range);
    }

    pub fn cut_range(&mut self) {
        let Some(range) = self.range_or_notify() else {
            return;
        };
        if let Some(pattern) = self.active_pattern_mut() {
            let cut = pattern.copy_range(range.tracks(), range.lines());
            pattern.clear_range(range.tracks(), range.lines());
            self.clipboard.range = Some(cut);
        }
        self.notify("Cut Range");
    }

    pub fn copy_range(&mut self) {
        let Some(range) = self.range_or_notify() else {
            return;
        };
        if let Some(pattern) = self.active_pattern() {
            self.clipboard.range = Some(pattern.copy_range(range.tracks(), range.lines()));
        }
        self.notify("Copy Range");
    }

    pub fn paste_range(&mut self) {
        let track = self.cursor.track;
        self.paste_range_into(track);
    }

    /// PASTE SELECT: PASTE, but from the first track picked with SELECT: rather than the
    /// cursor's. Picking more than one is for the transpose panel.
    pub fn paste_select(&mut self) {
        let Some(track) = self.selected_tracks.iter().position(|&selected| selected) else {
            self.notify("No track selected");
            return;
        };
        self.paste_range_into(track);
    }

    fn paste_range_into(&mut self, track: usize) {
        let Some(buffer) = self.clipboard.range.take() else {
            self.notify("Range buffer is empty");
            return;
        };
        let line = self.cursor.line;
        if let Some(pattern) = self.active_pattern_mut() {
            pattern.paste_range(track, line, &buffer);
        }
        self.clipboard.range = Some(buffer);
        self.notify("Paste Range");
    }

    pub fn clear_range(&mut self) {
        let Some(range) = self.range_or_notify() else {
            return;
        };
        if let Some(pattern) = self.active_pattern_mut() {
            pattern.clear_range(range.tracks(), range.lines());
        }
    }

    pub fn cancel_range(&mut self) {
        self.range = None;
    }

    fn range_or_notify(&mut self) -> Option<BlockRange> {
        let range = self.active_range();
        if range.is_none() {
            self.notify("Please select range first.");
        }
        return range;
    }

    fn run_timer(&mut self, playing: bool) {
        match (playing, self.timer_resumed) {
            (true, None) => self.timer_resumed = Some(Instant::now()),
            (false, Some(at)) => {
                self.timer += at.elapsed();
                self.timer_resumed = None;
            }
            _ => {}
        }
    }

    fn keep_sequence_index_inside(&mut self, index: usize) {
        let slot = self.song().sequence().len();
        self.active_sequence_index = index.min(slot);
    }

    // the song without marking it changed, and the history beside it
    fn song_and_history(&mut self) -> (&mut OctamedicSong, &mut History) {
        let song = self
            .project
            .get_song_mut(self.active_song)
            .expect("the active song should exist");
        return (song, &mut self.history);
    }

    fn record_history(&mut self) {
        let (song, history) = self.song_and_history();
        history.record(song.patterns());
    }

    fn reset_history(&mut self) {
        let (song, history) = self.song_and_history();
        history.reset(song.patterns());
    }

    pub fn undo(&mut self) {
        self.step_history(true);
    }

    pub fn redo(&mut self) {
        self.step_history(false);
    }

    // the cursor goes to the first cell that changed
    fn step_history(&mut self, undo: bool) {
        self.record_history();
        let (can, nothing) = match undo {
            true => (self.history.can_undo(), "Nothing to undo"),
            false => (self.history.can_redo(), "Nothing to redo"),
        };
        if !can {
            self.notify(nothing);
            return;
        }
        let (song, history) = self.song_and_history();
        let jump = if undo {
            history.undo(song)
        } else {
            history.redo(song)
        };
        let jump = jump.expect("checked above");
        self.changed_patterns.extend(&jump.patterns);
        // playing follows the engine's block, which would take it straight back
        if self.is_playing() {
            return;
        }
        self.active_pattern = jump.patterns[0];
        if let Some(line) = jump.line {
            self.cursor.line = line;
        }
        if let Some(track) = jump.track {
            self.cursor.track = track;
        }
        self.clamp_cursor_to_active_pattern();
    }

    fn send_all_to_engine(&mut self) {
        self.changed_patterns.clear();
        self.sequence_changed = false;
        let song = self
            .project
            .get_song(self.active_song)
            .expect("the active song should exist");
        self.engine.load_song(song);
    }

    fn send_changes_to_engine(&mut self) {
        self.record_history();
        let song = self
            .project
            .get_song(self.active_song)
            .expect("the active song should exist");
        for id in self.changed_patterns.drain() {
            if let Some(pattern) = song.get_shared_pattern(&id) {
                self.engine.set_pattern(id, pattern);
            }
        }
        if self.sequence_changed {
            self.sequence_changed = false;
            self.engine.set_sequence(song.sequence().to_vec());
        }
        // it's set straight on the field in places, so it's caught here rather than at each
        if self.engine_active_instrument != Some(self.active_instrument) {
            self.engine_active_instrument = Some(self.active_instrument);
            self.engine.set_active_instrument(self.active_instrument);
        }
    }

    fn edit_sequence(&mut self, edit: impl FnOnce(&mut Vec<PatternId>)) {
        edit(self.song_mut().sequence_mut());
        self.go_to_sequence(self.active_sequence_index);
        self.sequence_changed = true;
    }

    pub fn clear_all(&mut self) {
        self.load_project(OctamedicProject::new());
    }

    /// The song cleared but its instruments kept, with the editor back at its start.
    pub fn clear_song(&mut self) {
        self.stop();
        self.song_mut().clear();
        self.last_song = None;
        self.range = None;
        self.active_pattern = PatternId(0);
        self.cursor = EditCursor::default();
        self.active_sequence_index = 0;
        self.send_all_to_engine();
        self.reset_history();
    }
}

#[cfg(test)]
mod tests {
    use octamedic_core::data::pattern::{DEFAULT_LINES, MAX_LINES};

    use super::*;
    use crate::{
        app::{prompt, screen_filters::FilterKind},
        framework::{event::Event, keys::KeyCode},
    };

    fn state() -> AppState {
        return AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
    }

    #[test]
    fn fullscreen_is_kept_in_the_config() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        assert!(!state.fullscreen());
        assert!(!state.take_fullscreen_toggle());
        state.toggle_fullscreen();
        assert!(state.take_fullscreen_toggle());
        assert!(!state.take_fullscreen_toggle());
        state.set_fullscreen(true);
        assert!(state.fullscreen());
        assert!(state.config().fullscreen);
    }

    #[test]
    fn any_button_stops_monitoring() {
        let mut state = state();
        state.start_sampling_without_input(SamplingMode::Monitor);
        state.sampling_click(MouseButton::Right);
        assert!(state.sampling().is_none());
        assert!(state.take_recording().is_none());
    }

    #[test]
    fn the_recording_takes_the_buffer_over_the_rate() {
        let mut state = state();
        assert_eq!(state.record_seconds(), None);
        // 4 samples at 8000 Hz
        state.start_sampling_without_input(SamplingMode::ReadyToRecord);
        assert_eq!(state.record_seconds(), Some(0.0005));
        state.start_sampling_without_input(SamplingMode::Monitor);
        assert_eq!(state.record_seconds(), None);
    }

    #[test]
    fn the_right_button_gives_up_before_recording() {
        let mut state = state();
        state.start_sampling_without_input(SamplingMode::ReadyToRecord);
        state.sampling_click(MouseButton::Right);
        assert!(state.sampling().is_none());
        assert!(state.take_recording().is_none());
    }

    #[test]
    fn the_left_button_records_and_the_right_stops_it() {
        let mut state = state();
        state.start_sampling_without_input(SamplingMode::ReadyToRecord);
        state.sampling_click(MouseButton::Left);
        assert_eq!(state.sampling(), Some(SamplingMode::Recording));
        // only the right button stops it
        state.sampling_click(MouseButton::Left);
        assert_eq!(state.sampling(), Some(SamplingMode::Recording));
        state.sampling_click(MouseButton::Right);
        assert!(state.sampling().is_none());
        assert_eq!(state.take_recording(), Some(Vec::new()));
        assert!(state.take_recording().is_none());
    }

    #[test]
    fn confirming_takes_a_closure() {
        let mut saved = state();
        let name = String::from("kept");
        saved.confirm_if_unsaved(move |state| state.set_song_name(&name));
        assert_eq!(saved.song().name(), "kept");

        let mut unsaved = state();
        unsaved.set_song_name("changed");
        let name = String::from("kept");
        unsaved.confirm_if_unsaved(move |state| state.set_song_name(&name));
        assert_eq!(unsaved.song().name(), "changed");
        let yes = Event::Key {
            key: KeyCode::Y,
            mods: KeyMods::NONE,
            repeat: false,
        };
        assert!(prompt::handle_event(&mut unsaved, &yes));
        assert_eq!(unsaved.song().name(), "kept");
    }

    #[test]
    fn palette_edits_reach_the_project_and_count_as_changes() {
        let mut state = state();
        assert!(state.is_saved());
        let original = state.palette.clone();
        state.set_palette_channel(Pen(4), Channel::Green, 9);
        assert_eq!(state.project().palette().get(4) >> 4 & 0xF, 9);
        assert!(!state.is_saved());
        state.mark_saved();
        state.set_palette(screen_palette(&OctamedColorPalette::DEFAULT));
        assert_eq!(state.project().palette(), OctamedColorPalette::DEFAULT);
        assert!(!state.is_saved());
        state.set_palette(original.clone());
        assert_eq!(screen_palette(&state.project().palette()), original);
    }

    #[test]
    fn loading_resets_the_song_state() {
        let mut state = state();
        state.set_song_name("old");
        state.toggle_track_mute(2);
        state.set_instrument(5);
        assert!(!state.is_saved());
        let mut project = OctamedicProject::new();
        project.get_song_mut(SongId(0)).unwrap().set_name("new");
        state.load_project(project);
        assert_eq!(state.song().name(), "new");
        assert!(state.is_saved());
        assert!(!state.is_track_muted(2));
        assert_eq!(state.active_instrument, InstrumentId(1));
    }

    #[test]
    fn clearing_the_song_keeps_its_instruments() {
        let mut state = state();
        state.set_song_name("old");
        let instrument = Some(OctamedicInstrument::new("kept"));
        state.song_mut().set_instrument(InstrumentId(1), instrument);
        state.song_mut().sequence_mut().push(PatternId(0));
        state.active_sequence_index = 1;
        state.clear_song();
        assert_eq!(state.song().name(), "");
        assert_eq!(state.song().sequence(), [PatternId(0)]);
        assert_eq!(state.active_sequence_index, 0);
        assert!(state.song().instrument(InstrumentId(1)).is_some());
    }

    #[test]
    fn clearing_all_drops_the_instruments_too() {
        let mut state = state();
        let instrument = Some(OctamedicInstrument::new("gone"));
        state.song_mut().set_instrument(InstrumentId(1), instrument);
        state.clear_all();
        assert!(state.song().instrument(InstrumentId(1)).is_none());
        assert!(state.is_saved());
    }

    #[test]
    fn loading_keeps_the_browser() {
        let mut state = state();
        state.browser.open(std::env::temp_dir()).unwrap();
        state.load_project(OctamedicProject::new());
        assert_eq!(state.browser.path(), std::env::temp_dir());
    }

    #[test]
    fn sequence_clamps() {
        let mut state = state();
        let last = state.song().sequence().len().saturating_sub(1);
        state.prev_sequence();
        assert_eq!(state.active_sequence_index, 0);
        state.set_sequence(last + 10);
        assert_eq!(state.active_sequence_index, last);
        state.next_sequence();
        assert_eq!(state.active_sequence_index, last + 1);
        state.next_sequence();
        assert_eq!(state.active_sequence_index, last + 1);
    }

    #[test]
    fn sequence_edits() {
        let mut state = state();
        state.insert_sequence(PatternId(0));
        assert_eq!(state.song().sequence(), [PatternId(0); 2]);
        assert_eq!(state.active_sequence_index, 1);
        assert!(state.sequence_changed);
        // only block 0 exists
        state.increment_sequence_pattern();
        assert_eq!(state.song().sequence()[1], PatternId(0));
        state.delete_sequence(1);
        assert_eq!(state.active_sequence_index, 0);
        state.delete_sequence(0);
        assert_eq!(state.song().sequence().len(), 1);
    }

    #[test]
    fn next_goes_to_the_empty_slot_but_end_does_not() {
        let mut state = state();
        state.set_sequence(usize::MAX);
        assert_eq!(state.active_sequence_index, 0);
        state.next_sequence();
        assert_eq!(state.active_sequence_index, 1);
        assert!(state.on_empty_sequence_slot());
        state.next_sequence();
        assert_eq!(state.active_sequence_index, 1);
        state.set_sequence(usize::MAX);
        assert_eq!(state.active_sequence_index, 0);
        state.next_sequence();
        state.prev_sequence();
        assert_eq!(state.active_sequence_index, 0);
    }

    #[test]
    fn plus_on_the_empty_slot_writes_block_zero() {
        let mut state = state();
        add_blocks(&mut state, 1);
        state.active_pattern = PatternId(1);
        state.next_sequence();
        state.increment_sequence_pattern();
        assert_eq!(state.song().sequence(), [PatternId(0), PatternId(0)]);
        assert_eq!(state.active_sequence_index, 1);
    }

    #[test]
    fn minus_on_the_empty_slot_deletes_the_previous_entry() {
        let mut state = state();
        state.insert_sequence(PatternId(0));
        state.next_sequence();
        assert!(state.on_empty_sequence_slot());
        state.decrement_sequence_pattern();
        assert_eq!(state.song().sequence(), [PatternId(0)]);
        assert_eq!(state.active_sequence_index, 1);
        assert!(state.on_empty_sequence_slot());
    }

    #[test]
    fn delete_on_the_empty_slot_does_nothing() {
        let mut state = state();
        state.insert_sequence(PatternId(0));
        state.next_sequence();
        state.delete_sequence(state.active_sequence_index);
        assert_eq!(state.song().sequence().len(), 2);
        assert!(state.on_empty_sequence_slot());
    }

    #[test]
    fn insert_on_the_empty_slot_writes_zero_or_the_current_block() {
        let mut state = state();
        add_blocks(&mut state, 1);
        state.next_sequence();
        state.insert_sequence(PatternId::ZERO);
        assert_eq!(state.song().sequence(), [PatternId(0), PatternId(0)]);
        assert_eq!(state.active_sequence_index, 1);
        state.next_sequence();
        state.active_pattern = PatternId(1);
        state.insert_sequence(state.active_pattern);
        assert_eq!(
            state.song().sequence(),
            [PatternId(0), PatternId(0), PatternId(1)]
        );
        assert_eq!(state.active_sequence_index, 2);
    }

    #[test]
    fn the_empty_slot_stays_selected_while_playing() {
        let mut state = state();
        state.play_song(0, 0);
        state.engine.status().set_play_mode(PlayMode::SongLoop);
        state.next_sequence();
        assert!(state.on_empty_sequence_slot());
        state.engine.status().count_block();
        state.follow_sequence(0, state.engine.status().blocks_played());
        assert!(state.on_empty_sequence_slot());
    }

    #[test]
    fn playing_from_the_empty_slot_does_nothing() {
        let mut state = state();
        state.next_sequence();
        state.start(PlayStart::ContinueSong);
        assert_eq!(state.started(), None);
    }

    fn add_blocks(state: &mut AppState, count: usize) {
        for _ in 0..count {
            let end = state.song().patterns().len();
            state
                .song_mut()
                .insert_pattern(end, OctamedicPattern::new());
        }
    }

    #[test]
    fn sequence_edit_selects_block() {
        let mut state = state();
        add_blocks(&mut state, 2);
        state.insert_sequence(PatternId(2));
        assert_eq!(state.active_pattern, PatternId(2));
        state.decrement_sequence_pattern();
        assert_eq!(state.active_pattern, PatternId(1));
        state.delete_sequence(1);
        assert_eq!(state.active_sequence_index, 0);
        assert_eq!(state.active_pattern, PatternId(0));
    }

    #[test]
    fn sequence_jump_selects_block() {
        let mut state = state();
        add_blocks(&mut state, 1);
        state.insert_sequence(PatternId(1));
        state.set_sequence(0);
        assert_eq!(state.active_pattern, PatternId(0));
        state.next_sequence();
        assert_eq!(state.active_pattern, PatternId(1));
        state.prev_sequence();
        assert_eq!(state.active_pattern, PatternId(0));
    }

    #[test]
    fn queued_sequence_stays_selected_until_the_engine_moves_on() {
        let mut state = state();
        add_blocks(&mut state, 3);
        state
            .song_mut()
            .sequence_mut()
            .splice(.., [PatternId(0), PatternId(1), PatternId(2), PatternId(3)]);
        state.play_song(0, 0);
        state.engine.status().set_play_mode(PlayMode::SongLoop);
        state.engine.status().set_position(0, 0, 0);
        state.set_sequence(2);
        assert_eq!(state.queued_sequence_index, Some(2));
        state.follow_sequence(0, state.engine.status().blocks_played());
        assert_eq!(state.active_sequence_index, 2);
        assert_eq!(state.queued_sequence_index, Some(2));

        state.engine.status().set_position(3, 3, 0);
        state.engine.status().count_block();
        state.follow_sequence(3, state.engine.status().blocks_played());
        assert_eq!(state.queued_sequence_index, None);
        assert_eq!(state.active_sequence_index, 3);
    }

    #[test]
    fn note_keys_octave() {
        let mut state = state();
        state.set_octave(1);
        assert_eq!(state.key_to_note('z').unwrap().value, 1);
        assert_eq!(state.key_to_note('q').unwrap().value, 13);
        state.set_octave(3);
        assert_eq!(state.key_to_note('Z').unwrap().value, 25);
        assert_eq!(state.key_to_note('i').unwrap().value, 49);
        assert!(state.key_to_note('p').is_none());
    }

    #[test]
    fn preview_gain_is_decibels_down_from_full_volume() {
        assert_eq!(preview_volume(0.0), 64);
        assert_eq!(preview_volume(-6.0), 32);
        assert_eq!(preview_volume(-20.0), 6);
        assert_eq!(preview_volume(-40.0), 1);
    }

    #[test]
    fn preview_gain_stays_in_its_range_and_is_saved() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        assert_eq!(state.preview_gain(), 0.0);
        state.set_preview_gain(-12.0);
        assert_eq!(state.preview_gain(), -12.0);
        assert!(state.config_changed());
        state.set_preview_gain(6.0);
        assert_eq!(state.preview_gain(), 0.0);
        state.set_preview_gain(-100.0);
        assert_eq!(state.preview_gain(), -40.0);
    }

    #[test]
    fn a_preview_gain_from_the_config_file_is_kept_in_range() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        for (written, shown) in [(-100.0, -40.0), (12.0, 0.0), (f32::NAN, 0.0)] {
            state.config_mut().output.preview_gain = written;
            assert_eq!(state.preview_gain(), shown);
        }
        // and a number that isn't one isn't written back
        state.set_preview_gain(f32::NAN);
        assert_eq!(state.config().output.preview_gain, 0.0);
    }

    #[test]
    fn debug_keeps_newest() {
        let mut state = state();
        for line in 0..MAX_DEBUG_LINES + 2 {
            state.debug(line.to_string());
        }
        assert_eq!(state.debug_lines().len(), MAX_DEBUG_LINES);
        assert_eq!(state.debug_lines().front().unwrap(), "2");
        assert_eq!(
            state.debug_lines().back().unwrap(),
            &(MAX_DEBUG_LINES + 1).to_string()
        );
    }

    #[test]
    fn remembers_last_editor() {
        let mut state = state();
        assert_eq!(state.last_editor(), MainMode::BlockEditor);
        state.set_modes(HeaderMode::Play, MainMode::NotationEditor);
        state.set_modes(HeaderMode::Files, MainMode::Files);
        assert_eq!(state.last_editor(), MainMode::NotationEditor);
    }

    #[test]
    fn instrument_range() {
        let mut state = state();
        assert_eq!(state.prev_instrument(), InstrumentId(1));
        state.active_instrument = InstrumentId(MAX_INSTRUMENT);
        assert_eq!(state.next_instrument(), InstrumentId(MAX_INSTRUMENT));
        assert_eq!(state.set_instrument(0), InstrumentId(1));
    }

    #[test]
    fn enter_note() {
        let mut state = state();
        state.active_instrument = InstrumentId(5);
        state.enter_note(1, 3, OctamedicNote { value: 13 });
        let cell = *state.active_pattern().unwrap().track(3, 1).unwrap();
        assert_eq!(cell.note.value, 13);
        assert_eq!(cell.instrument_id, InstrumentId(5));
        assert!(!state.is_saved());
    }

    fn note_at(state: &AppState, line: usize, track: usize) -> u8 {
        return state
            .active_pattern()
            .unwrap()
            .track(line, track)
            .unwrap()
            .note
            .value;
    }

    #[test]
    fn the_midi_offset_is_kept_within_its_limits_and_saved() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        assert_eq!(state.midi_offset(), 0);
        state.set_midi_offset(-25);
        assert_eq!(state.midi_offset(), -25);
        assert!(state.config_changed());
        state.set_midi_offset(5000);
        assert_eq!(state.midi_offset(), MAX_OFFSET_MS);
        state.set_midi_offset(-5000);
        assert_eq!(state.midi_offset(), -MAX_OFFSET_MS);
    }

    #[test]
    fn an_instrument_has_a_midi_channel_or_none() {
        let mut state = state();
        assert_eq!(state.midi_channel(), None);
        state.set_midi_channel(Some(5));
        assert_eq!(state.midi_channel(), Some(5));
        let instrument = state.song().instrument(InstrumentId(1)).unwrap();
        assert_eq!(instrument.midi.channel, Some(5));
        assert!(state.has_changes);
        state.set_instrument(2);
        assert_eq!(state.midi_channel(), None);
        state.set_midi_channel(Some(16));
        state.set_instrument(1);
        assert_eq!(state.midi_channel(), Some(5));
        state.set_midi_channel(None);
        assert_eq!(state.midi_channel(), None);
    }

    #[test]
    fn no_midi_on_an_instrument_that_isnt_there_makes_none() {
        let mut state = state();
        state.set_midi_channel(None);
        assert!(state.song().instrument(InstrumentId(1)).is_none());
        assert!(!state.has_changes);
        state.set_midi_channel(Some(17));
        state.set_midi_channel(Some(0));
        assert!(state.song().instrument(InstrumentId(1)).is_none());
    }

    #[test]
    fn a_midi_key_writes_its_note_in_edit_mode_and_moves_on() {
        let mut state = state();
        state.cursor.edit_mode = true;
        state.cursor.track = 1;
        state.midi_note_on(60);
        assert_eq!(note_at(&state, 0, 1), 25);
        let cell = *state.active_pattern().unwrap().track(0, 1).unwrap();
        assert_eq!(cell.instrument_id, state.active_instrument);
        assert_eq!(state.cursor.line, 1);
        state.midi_note_on(62);
        assert_eq!(note_at(&state, 1, 1), 27);
        assert_eq!(state.cursor.line, 2);
    }

    #[test]
    fn the_octave_keys_dont_move_a_midi_keyboard() {
        let mut state = state();
        state.cursor.edit_mode = true;
        state.set_octave(4);
        state.midi_note_on(36);
        assert_eq!(note_at(&state, 0, 0), 1);
    }

    #[test]
    fn a_midi_key_only_plays_outside_edit_mode() {
        let mut state = state();
        state.midi_note_on(60);
        assert_eq!(note_at(&state, 0, 0), 0);
        assert_eq!(state.cursor.line, 0);
        assert_eq!(state.midi_notes, [(60, 0)]);
    }

    #[test]
    fn a_midi_key_writes_nothing_where_digits_go_or_off_the_block_editor() {
        let mut state = state();
        state.cursor.edit_mode = true;
        state.cursor.column = 2;
        state.midi_note_on(60);
        assert_eq!(note_at(&state, 0, 0), 0);
        state.cursor.column = 0;
        state.set_modes(HeaderMode::Play, MainMode::Midi);
        state.midi_note_on(60);
        assert_eq!(note_at(&state, 0, 0), 0);
        assert_eq!(state.cursor.line, 0);
    }

    #[test]
    fn midi_keys_under_c_1_are_left_out() {
        let mut state = state();
        state.cursor.edit_mode = true;
        state.midi_note_on(35);
        state.midi_note_on(0);
        assert_eq!(note_at(&state, 0, 0), 0);
        assert!(state.midi_notes.is_empty());
        assert_eq!(state.cursor.line, 0);
    }

    #[test]
    fn letting_go_of_a_midi_key_forgets_the_note() {
        let mut state = state();
        state.cursor.track = 2;
        state.midi_note_on(60);
        state.cursor.track = 3;
        state.midi_note_on(64);
        state.midi_note_off(60);
        assert_eq!(state.midi_notes, [(64, 3)]);
        state.midi_note_off(70);
        state.midi_note_on(64);
        assert_eq!(state.midi_notes, [(64, 3)]);
        state.midi_note_off(64);
        assert!(state.midi_notes.is_empty());
    }

    #[test]
    fn a_midi_key_whose_track_a_later_one_took_has_nothing_to_let_go_of() {
        let mut state = state();
        // C, then E on the same track while C is still down
        state.midi_note_on(60);
        state.midi_note_on(64);
        assert_eq!(state.midi_notes, [(64, 0)]);
        // C coming up leaves E playing
        state.midi_note_off(60);
        assert_eq!(state.midi_notes, [(64, 0)]);
        // a key on another track is its own
        state.cursor.track = 1;
        state.midi_note_on(67);
        assert_eq!(state.midi_notes, [(64, 0), (67, 1)]);
        state.midi_note_off(64);
        assert_eq!(state.midi_notes, [(67, 1)]);
    }

    #[test]
    fn waiting_for_midi_without_an_input_sleeps_until_the_deadline() {
        let mut state = state();
        let deadline = Instant::now() + Duration::from_millis(20);
        state.wait_for_midi(deadline);
        assert!(Instant::now() >= deadline);
    }

    #[test]
    fn turning_midi_off_lets_go_of_the_notes_that_are_down() {
        let mut state = state();
        state.midi_note_on(60);
        state.cursor.track = 1;
        state.midi_note_on(64);
        assert_eq!(state.midi_notes.len(), 2);
        state.set_midi_active(false);
        assert!(state.midi_notes.is_empty());
        state.midi_note_on(60);
        state.set_midi_note_input(false);
        assert!(state.midi_notes.is_empty());
    }

    #[test]
    fn the_track_a_note_was_played_on_is_the_one_let_go_of() {
        let mut state = state();
        state.cursor.edit_mode = true;
        state.note_advance = NoteAdvance::TrackRight;
        state.midi_note_on(60);
        assert_eq!(state.cursor.track, 1);
        assert_eq!(state.midi_notes, [(60, 0)]);
    }

    #[test]
    fn enter_key_octave() {
        let mut state = state();
        state.set_octave(3);
        assert_eq!(state.enter_key(2, 4, 'x').unwrap().value, 27);
        let cell = *state.active_pattern().unwrap().track(4, 2).unwrap();
        assert_eq!(cell.note.value, 27);
        assert!(state.enter_key(2, 5, 'p').is_none());
        let cell = *state.active_pattern().unwrap().track(5, 2).unwrap();
        assert_eq!(cell.note.value, 0);
    }

    #[test]
    fn timer_runs_when_playing() {
        let mut state = state();
        state.update();
        assert_eq!(state.timer(), Duration::ZERO);
        state.run_timer(true);
        let played = state.timer();
        state.run_timer(false);
        let held = state.timer();
        assert!(held >= played);
        state.run_timer(false);
        assert_eq!(state.timer(), held);
        state.restart_timer();
        assert_eq!(state.timer(), Duration::ZERO);
    }

    #[test]
    fn playing_from_the_start_restarts_the_timer() {
        let mut state = state();
        state.timer = Duration::from_secs(60);
        state.start(PlayStart::ContinueBlock);
        assert!(state.timer() >= Duration::from_secs(60));
        for start in [PlayStart::Song, PlayStart::Block] {
            state.timer = Duration::from_secs(60);
            state.start(start);
            assert!(state.timer() < Duration::from_secs(1));
        }
    }

    #[test]
    fn noop_edit_stays_saved() {
        let mut state = state();
        assert!(!state.edit_track(0, 0, |_| {}));
        assert!(state.is_saved());
    }

    #[test]
    fn changing_block_while_playing_jumps_and_the_follow_keeps_it() {
        let mut state = state();
        add_blocks(&mut state, 2);
        state.play_pattern(PatternId(0), 0);
        state.engine.status().set_play_mode(PlayMode::PatternLoop);
        state.engine.status().set_position(0, 0, 5);
        state.cursor.line = 5;
        state.next_pattern();
        assert_eq!(state.active_pattern, PatternId(1));
        assert_eq!(state.cursor.line, 5);
        assert_eq!(
            state.pending_jump.map(|jump| (jump.block, jump.row)),
            Some((1, 5))
        );
        state.update();
        assert_eq!(state.active_pattern, PatternId(1));
        state.engine.status().set_position(0, 1, 5);
        state.update();
        assert!(state.pending_jump.is_none());
        state.engine.status().set_position(0, 2, 0);
        state.update();
        assert_eq!(state.active_pattern, PatternId(2));
    }

    #[test]
    fn changing_block_while_playing_keeps_the_engine_row() {
        let mut state = state();
        add_blocks(&mut state, 1);
        state.play_pattern(PatternId(0), 0);
        state.engine.status().set_play_mode(PlayMode::PatternLoop);
        state.engine.status().set_position(0, 0, 5);
        state.cursor.line = 2;
        state.next_pattern();
        assert_eq!(state.cursor.line, 2);
        assert_eq!(
            state.pending_jump.map(|jump| (jump.block, jump.row)),
            Some((1, 5))
        );
        state.jump_playback();
        assert_eq!(
            state.pending_jump.map(|jump| (jump.block, jump.row)),
            Some((1, 2))
        );
    }

    #[test]
    fn moving_a_row_while_playing_jumps_in_the_block() {
        let mut state = state();
        state.play_pattern(PatternId(0), 0);
        state.engine.status().set_play_mode(PlayMode::PatternLoop);
        state.cursor.line = 9;
        state.jump_playback();
        assert_eq!(
            state.pending_jump.map(|jump| (jump.block, jump.row)),
            Some((0, 9))
        );
        state.engine.status().set_position(0, 0, 2);
        state.update();
        assert_eq!(state.active_pattern, PatternId(0));
        assert!(state.waiting_for_jump(0, 2));
    }

    #[test]
    fn changing_block_while_stopped_doesnt_jump() {
        let mut state = state();
        add_blocks(&mut state, 1);
        state.next_pattern();
        assert_eq!(state.active_pattern, PatternId(1));
        assert!(state.pending_jump.is_none());
    }

    #[test]
    fn changing_block_in_a_song_goes_to_its_sequence_position() {
        let mut state = state();
        add_blocks(&mut state, 2);
        state.play_song(0, 0);
        state.engine.status().set_play_mode(PlayMode::SongLoop);
        state
            .song_mut()
            .sequence_mut()
            .splice(.., [PatternId(0), PatternId(2)]);
        state.select_block(2);
        state.jump_playback();
        assert_eq!(state.active_sequence_index, 1);
    }

    #[test]
    fn next_and_prev_block_stop_at_the_ends() {
        let mut state = state();
        state.next_pattern();
        assert_eq!(state.active_pattern, PatternId(0));
        assert_eq!(state.song().patterns().len(), 1);
        add_blocks(&mut state, 1);
        state.next_pattern();
        state.next_pattern();
        assert_eq!(state.active_pattern, PatternId(1));
        state.prev_pattern();
        state.prev_pattern();
        assert_eq!(state.active_pattern, PatternId(0));
    }

    #[test]
    fn new_block_only_creates_the_block() {
        let mut state = state();
        state.active_pattern_mut().unwrap().set_line_count(10);
        state.cursor.line = 4;
        state.new_block();
        assert_eq!(state.active_pattern, PatternId(0));
        assert_eq!(state.cursor.line, 4);
        assert_eq!(state.song().patterns.len(), 2);
        let new = state.song().patterns()[1].clone();
        assert_eq!(new.line_count(), 10);
        assert_eq!(state.song().sequence(), [PatternId(0)]);
    }

    #[test]
    fn new_default_block_only_creates_the_block() {
        let mut state = state();
        state.new_default_block();
        assert_eq!(state.active_pattern, PatternId(0));
        assert_eq!(state.song().patterns.len(), 2);
        assert_eq!(state.song().sequence(), [PatternId(0)]);
    }

    #[test]
    fn new_default_block_uses_octameds_defaults() {
        let mut state = state();
        state.active_pattern_mut().unwrap().set_line_count(10);
        state.new_default_block();
        assert_eq!(state.song().patterns()[1].line_count(), DEFAULT_LINES);
    }

    #[test]
    fn new_block_here_inserts_and_shifts_the_rest() {
        let mut state = state();
        state.new_block(); // block 1, so there's something after block 0
        state.active_pattern = PatternId(0);
        state.new_block_here();
        assert_eq!(state.active_pattern, PatternId(0));
        assert_eq!(state.song().patterns.len(), 3);
        assert_eq!(state.song().sequence(), [PatternId(1)]);
    }

    #[test]
    fn delete_last_and_delete_this_keep_one_block() {
        let mut state = state();
        state.delete_last_block();
        assert_eq!(state.song().patterns.len(), 1, "the only block stays");
        state.new_block();
        state.active_pattern = PatternId(0);
        state.delete_this_block();
        assert_eq!(state.song().patterns.len(), 1);
        assert_eq!(state.active_pattern, PatternId(0));
    }

    #[test]
    fn split_then_join_round_trips() {
        let mut state = state();
        state.cursor.line = 32;
        state.split_block();
        assert_eq!(state.song().patterns.len(), 2);
        assert_eq!(state.active_pattern().unwrap().line_count(), 32);
        // the split-off tail isn't added to the sequence either
        assert_eq!(state.song().sequence(), [PatternId(0)]);
        state.join_block();
        assert_eq!(state.song().patterns.len(), 1);
        assert_eq!(state.active_pattern().unwrap().line_count(), 64);
    }

    #[test]
    fn joining_keeps_the_sequence_on_the_joined_block() {
        let mut state = state();
        state.new_block();
        state.new_block();
        state
            .song_mut()
            .sequence_mut()
            .splice(.., [0, 1, 2].map(PatternId));
        state.active_pattern = PatternId(0);
        state.join_block();
        assert_eq!(state.song().sequence(), [0, 0, 1].map(PatternId));
    }

    #[test]
    fn blocks_are_capped_at_max_patterns() {
        let mut state = state();
        for _ in 0..MAX_PATTERNS + 5 {
            state.new_block();
        }
        assert_eq!(state.song().patterns.len(), MAX_PATTERNS);
        assert_eq!(state.notification.as_deref(), Some("Too many blocks"));
    }

    fn notes(state: &AppState, track: usize) -> Vec<u8> {
        return state
            .active_pattern()
            .unwrap()
            .lines
            .iter()
            .map(|line| line.tracks[track].note.value)
            .collect();
    }

    fn number_track(state: &mut AppState, track: usize, lines: usize) {
        let pattern = state.active_pattern_mut().unwrap();
        pattern.set_line_count(lines);
        for (index, line) in pattern.lines.iter_mut().enumerate() {
            line.tracks[track].note.value = index as u8 + 1;
        }
    }

    #[test]
    fn cutting_and_pasting_a_track() {
        let mut state = state();
        number_track(&mut state, 0, 3);
        state.cut_track();
        assert_eq!(notes(&state, 0), [0, 0, 0]);
        state.cursor.track = 2;
        state.paste_track();
        assert_eq!(notes(&state, 2), [1, 2, 3]);
        // the buffer stays for pasting again
        state.cursor.track = 3;
        state.paste_track();
        assert_eq!(notes(&state, 3), [1, 2, 3]);
    }

    #[test]
    fn swapping_a_track_with_the_buffer() {
        let mut state = state();
        number_track(&mut state, 0, 3);
        state.copy_track();
        state.cursor.track = 1;
        state.swap_track();
        assert_eq!(notes(&state, 1), [1, 2, 3]);
        // the buffer now holds the empty track 1
        state.cursor.track = 0;
        state.paste_track();
        assert_eq!(notes(&state, 0), [0, 0, 0]);
    }

    #[test]
    fn pasting_a_block_into_a_new_one_makes_a_twin() {
        let mut state = state();
        number_track(&mut state, 0, 3);
        state.copy_block();
        state.new_default_block();
        state.cursor.line = 40;
        state.paste_block();
        assert_eq!(notes(&state, 0), [1, 2, 3]);
        assert_eq!(state.cursor.line, 2);
    }

    #[test]
    fn cutting_and_swapping_blocks() {
        let mut state = state();
        number_track(&mut state, 0, 3);
        state.cut_block();
        assert_eq!(notes(&state, 0), [0, 0, 0]);
        number_track(&mut state, 1, 5);
        state.swap_block();
        assert_eq!(state.active_pattern().unwrap().line_count(), 3);
        assert_eq!(notes(&state, 0), [1, 2, 3]);
        state.swap_block();
        assert_eq!(notes(&state, 1), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn pasting_with_an_empty_buffer_says_so() {
        let mut state = state();
        state.copy_track();
        state.copy_block();
        state.clear_pattern_clipboard();
        state.paste_track();
        assert_eq!(state.notification.as_deref(), Some("Track buffer is empty"));
        state.paste_block();
        assert_eq!(state.notification.as_deref(), Some("Block buffer is empty"));
    }

    #[test]
    fn undo_puts_back_what_a_frame_changed() {
        let mut state = state();
        number_track(&mut state, 0, 8);
        state.update();
        // cut is a copy and a clear in one frame, so one step
        state.cursor = EditCursor {
            track: 0,
            line: 5,
            ..EditCursor::default()
        };
        state.cut_track();
        state.update();
        state.cursor.line = 0;
        state.undo();
        assert_eq!(notes(&state, 0), [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!((state.cursor.line, state.cursor.track), (0, 0));
        state.redo();
        assert_eq!(notes(&state, 0), [0; 8]);
        state.undo();
        state.undo();
        assert_eq!(state.active_pattern().unwrap().line_count(), 64);
        state.undo();
        assert_eq!(state.notification.as_deref(), Some("Nothing to undo"));
        while state.history.can_redo() {
            state.redo();
        }
        state.redo();
        assert_eq!(state.notification.as_deref(), Some("Nothing to redo"));
    }

    #[test]
    fn undo_goes_to_the_block_it_changed() {
        let mut state = state();
        state.new_block();
        state.update();
        state.active_pattern = PatternId(0);
        state.cursor.line = 3;
        state.cursor.track = 2;
        state.enter_note(2, 3, OctamedicNote { value: 13 });
        state.update();
        state.active_pattern = PatternId(1);
        state.cursor = EditCursor::default();
        state.undo();
        assert_eq!(state.active_pattern, PatternId(0));
        assert_eq!((state.cursor.line, state.cursor.track), (3, 2));
    }

    #[test]
    fn undoing_back_to_the_save_is_saved() {
        let mut state = state();
        assert!(state.is_saved());
        state.enter_note(0, 0, OctamedicNote { value: 13 });
        assert!(!state.is_saved());
        state.update();
        state.undo();
        state.update();
        assert!(state.is_saved());
        state.redo();
        state.mark_saved();
        state.update();
        assert!(state.is_saved());
        state.undo();
        state.update();
        assert!(!state.is_saved());
        // undo can't take back the tempo, so that stays unsaved
        state.redo();
        state.set_tempo(OctamedicTempo::new());
        state.update();
        assert!(!state.is_saved());
    }

    #[test]
    fn a_renamed_block_is_unsaved() {
        let mut state = state();
        state.set_block_name("intro");
        state.update();
        assert!(!state.is_saved());
        state.undo();
        assert_eq!(state.notification.as_deref(), Some("Nothing to undo"));
    }

    #[test]
    fn undo_while_playing_stays_on_the_playing_block() {
        let mut state = state();
        add_blocks(&mut state, 1);
        state.update();
        state.enter_note(0, 3, OctamedicNote { value: 13 });
        state.update();
        state.active_pattern = PatternId(1);
        state.engine.status().set_play_mode(PlayMode::Pattern);
        state.undo();
        assert_eq!(state.active_pattern, PatternId(1));
        assert_eq!(state.cursor.line, 0);
        state.engine.status().set_play_mode(PlayMode::Paused);
        state.redo();
        assert_eq!((state.active_pattern, state.cursor.line), (PatternId(0), 3));
    }

    #[test]
    fn a_new_block_clears_the_history_but_playing_doesnt() {
        let mut state = state();
        number_track(&mut state, 0, 4);
        state.update();
        state.play_song(0, 0);
        state.update();
        state.undo();
        assert_eq!(notes(&state, 0).len(), 64);
        state.redo();
        state.new_block();
        state.update();
        state.undo();
        assert_eq!(state.notification.as_deref(), Some("Nothing to undo"));
    }

    #[test]
    fn track_and_block_buffers_are_separate() {
        let mut state = state();
        number_track(&mut state, 0, 3);
        state.copy_block();
        state.cursor.track = 1;
        state.copy_track();
        // a copied track doesn't end up as the whole block
        state.swap_block();
        let pattern = state.active_pattern().unwrap();
        assert_eq!((pattern.line_count(), pattern.track_count()), (3, 4));
        assert_eq!(notes(&state, 0), [1, 2, 3]);
        // and the block copy didn't replace the track buffer
        state.cursor.track = 2;
        state.paste_track();
        assert_eq!(notes(&state, 2), [0, 0, 0]);
    }

    #[test]
    fn joining_past_max_lines_is_declined() {
        let mut state = state();
        state
            .active_pattern_mut()
            .unwrap()
            .set_line_count(MAX_LINES);
        state.new_block();
        state.active_pattern = PatternId(0);
        state.join_block();
        assert_eq!(state.song().patterns.len(), 2);
        assert_eq!(state.active_pattern().unwrap().line_count(), MAX_LINES);
        assert_eq!(state.notification.as_deref(), Some("Too many lines"));
    }

    #[test]
    fn deleting_a_block_drops_it_from_the_sequence() {
        let mut state = state();
        state.new_block();
        state.new_block();
        state
            .song_mut()
            .sequence_mut()
            .splice(.., [0, 1, 2].map(PatternId));
        state.active_pattern = PatternId(1);
        state.delete_this_block();
        assert_eq!(state.song().sequence(), [0, 1].map(PatternId));
    }

    #[test]
    fn startup_errors() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        state.report_startup_errors(Vec::new());
        assert_eq!(state.notification, None);
        state.report_startup_errors(vec!["NO AUDIO".to_owned()]);
        assert_eq!(state.notification.as_deref(), Some("NO AUDIO"));
        state.report_startup_errors(vec!["first".to_owned(), "second".to_owned()]);
        assert_eq!(state.notification.as_deref(), Some(MULTIPLE_ERRORS));
        let lines: Vec<&str> = state.debug_lines().iter().map(String::as_str).collect();
        assert_eq!(lines, ["NO AUDIO", "first", "second"]);
    }

    #[test]
    fn config_mut_marks_changed() {
        let mut state = state();
        assert!(!state.config_changed());
        state.config_mut().video = VideoStandard::Ntsc;
        assert!(state.config_changed());
        assert_eq!(state.video(), VideoStandard::Ntsc);
    }

    #[test]
    fn screen_filters_go_in_the_config_and_come_back() {
        let mut state = state();
        state.screen_filters.add(FilterKind::Curvature);
        state.save_screen_filters();
        assert!(state.config_changed());
        assert_eq!(state.config().filters[0].kind, "curvature");
        let restarted = AppState::with_config(
            OctamedicProject::new(),
            EngineHandle::disconnected(),
            state.config().clone(),
            None,
        );
        assert!(restarted.screen_filters.is_active());
    }

    #[test]
    fn update_saves_config_when_changed() {
        let folder =
            std::env::temp_dir().join(format!("octamedic-state-config-{}", std::process::id()));
        let path = folder.join("config.toml");
        let mut state = state();
        state.set_config_path(Some(path.clone()));

        state.set_video(VideoStandard::Ntsc);
        assert!(state.config_changed());
        state.update();
        assert!(!state.config_changed());
        let (loaded, _) = Config::load_from_path(&path);
        assert_eq!(loaded.video, VideoStandard::Ntsc);

        state.config_mut().output.device = Some("DAC".to_owned());
        state.update();
        let (loaded, _) = Config::load_from_path(&path);
        assert_eq!(loaded.output.device.as_deref(), Some("DAC"));

        state.set_mono(true);
        state.update();
        let (loaded, _) = Config::load_from_path(&path);
        assert!(loaded.output.mono);

        let _ = std::fs::remove_dir_all(&folder);
    }

    // cpal's WASAPI backend crashes with an access violation when no audio endpoint service
    // is running (e.g. in headless Windows CI)
    #[test]
    #[cfg(not(windows))]
    fn open_audio_falls_back_when_saved_device_fails() {
        let mut state = state();
        state.config_mut().output.device = Some("non-existent-device-12345".to_owned());
        let result = state.open_audio();
        assert_eq!(state.output_device(), Some("non-existent-device-12345"));
        let err = result.expect_err("saved device is non-existent");
        if state.using_fallback() {
            assert!(!state.audio_failed());
            assert!(err.contains("Couldn't open non-existent-device-12345, using default"));
        } else {
            assert!(state.audio_failed());
            assert!(err.contains("NO AUDIO"));
        }
    }
    // track t, line l holds note 10 * t + l + 1
    fn grid(state: &mut AppState, lines: usize) {
        let pattern = state.active_pattern_mut().unwrap();
        pattern.set_line_count(lines);
        for (l, line) in pattern.lines.iter_mut().enumerate() {
            for (t, cell) in line.tracks.iter_mut().enumerate() {
                cell.note.value = (10 * t + l + 1) as u8;
            }
        }
    }

    fn range(state: &mut AppState, from: (usize, usize), to: (usize, usize)) {
        let cell = |(track, line)| Cell { track, line };
        state.start_range(cell(from));
        state.extend_range(cell(to));
    }

    #[test]
    fn range_cut_and_paste() {
        let mut state = state();
        grid(&mut state, 4);
        range(&mut state, (1, 2), (0, 1));
        state.cut_range();
        assert_eq!(notes(&state, 0), [1, 0, 0, 4]);
        assert_eq!(notes(&state, 1), [11, 0, 0, 14]);
        state.cursor = EditCursor {
            track: 2,
            line: 3,
            ..EditCursor::default()
        };
        state.paste_range();
        assert_eq!(notes(&state, 2), [21, 22, 23, 2]);
        assert_eq!(notes(&state, 3), [31, 32, 33, 12]);
    }

    #[test]
    fn paste_select_goes_to_the_first_selected_track() {
        let mut state = state();
        grid(&mut state, 2);
        range(&mut state, (0, 0), (1, 1));
        state.copy_range();
        state.active_pattern_mut().unwrap().clear();
        state.selected_tracks = [false; SELECTABLE_TRACKS];
        state.paste_select();
        assert_eq!(state.notification.as_deref(), Some("No track selected"));
        state.selected_tracks[1] = true;
        state.selected_tracks[3] = true;
        state.paste_select();
        assert_eq!(notes(&state, 0), [0, 0]);
        assert_eq!(notes(&state, 1), [1, 2]);
        assert_eq!(notes(&state, 2), [11, 12]);
        assert_eq!(notes(&state, 3), [0, 0]);
    }

    #[test]
    fn select_track_and_block() {
        let mut state = state();
        grid(&mut state, 5);
        state.cursor.track = 2;
        state.select_track_range();
        let range = state.active_range().unwrap();
        assert_eq!((range.tracks(), range.lines()), (2..3, 0..5));
        state.select_block_range();
        let range = state.active_range().unwrap();
        assert_eq!((range.tracks(), range.lines()), (0..4, 0..5));
        state.clear_range();
        assert_eq!(notes(&state, 3), [0; 5]);
        state.cancel_range();
        assert_eq!(state.active_range(), None);
    }

    #[test]
    fn a_range_stays_with_its_block() {
        let mut state = state();
        grid(&mut state, 2);
        range(&mut state, (0, 0), (0, 1));
        state.active_pattern = PatternId(1);
        assert_eq!(state.active_range(), None);
        state.copy_range();
        assert_eq!(
            state.notification.as_deref(),
            Some("Please select range first.")
        );
        state.extend_range(Cell { track: 1, line: 0 });
        assert_eq!(state.active_range(), None);
        state.active_pattern = PatternId(0);
        state.new_block_here();
        assert_eq!(state.range, None);
    }

    #[test]
    fn the_range_buffer_goes_with_del_buff() {
        let mut state = state();
        state.select_block_range();
        state.copy_range();
        state.clear_pattern_clipboard();
        state.paste_range();
        assert_eq!(state.notification.as_deref(), Some("Range buffer is empty"));
    }

    #[test]
    fn a_range_fits_a_smaller_block() {
        let mut state = state();
        state.select_block_range();
        state.active_pattern_mut().unwrap().set_line_count(10);
        assert_eq!(state.active_range().unwrap().lines(), 0..10);
    }

    #[test]
    fn default_blocks_have_eight_tracks_in_split_mode() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        state.new_default_block();
        assert_eq!(state.song().patterns()[1].track_count(), 4);
        state.set_player_mode(PlayerMode::Split {
            channels: 6,
            hq: false,
        });
        state.new_default_block();
        assert_eq!(state.song().patterns()[2].track_count(), 8);
        state.new_default_block_here();
        assert_eq!(state.active_pattern().unwrap().track_count(), 8);
        // NEW copies the active block instead
        state.active_pattern_mut().unwrap().set_track_count(5);
        state.new_block();
        assert_eq!(state.active_pattern().unwrap().track_count(), 5);
    }
}
