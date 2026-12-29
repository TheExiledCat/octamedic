use std::{
    array,
    fmt::{self, Write},
    ops::Range,
};

use mmd::utility::note::SEMITONES_PER_OCTAVE;
use octamedic_core::{
    amiga::paula::SCOPE_CHANNELS,
    data::{
        instrument::InstrumentId,
        note::OctamedicNote,
        pattern::{OctamedicPattern, OctamedicPatternTrack},
        track_count::TrackCount,
    },
};
use octamedic_util::base32;
use rustuition::{
    clickable::{Click, Clickable},
    event::MouseButton,
    font::Font,
    gadget::Gadget,
    painter::{CHAR_HEIGHT, CHAR_WIDTH, Painter, Pen},
    rect::{Point, Rect},
};

use crate::{
    app::{
        block_range::Cell,
        cursor::EditCursor,
        fonts, pens,
        state::{AppState, PlayStart},
    },
    framework::{
        event::Event,
        keymap::{AMIGA, Action, Key, KeyActions, Keymap},
        keys::{KeyCode, KeyMods},
        widgets::audio_view::{Oscilloscope, VuMeter},
    },
};

// measured off OctaMED's 4-track view, in font pixels. a sample per pixel, 2 in from the track
// edge. scopes hang off the highlighted line, meters off the middle of the editor
const SCOPE_OFFSET: i32 = 2;
const SCOPE_SAMPLES: usize = 42;

// edges and all
const METER_WIDTH: i32 = 24;

// 3 digits and a space
const LINE_NUMBER_CHARS: i32 = 4;

const NOTE_CHARS: i32 = 3;
const HOLD_TEXT: &str = "-|-";
// note, instrument, command and value
const TRACK_TEXT_CHARS: usize = 9;
// puts in a hold like Enter does
const HOLD_KEY: char = 'a';
const NUMBER_KEYS: [KeyCode; 10] = [
    KeyCode::Key0,
    KeyCode::Key1,
    KeyCode::Key2,
    KeyCode::Key3,
    KeyCode::Key4,
    KeyCode::Key5,
    KeyCode::Key6,
    KeyCode::Key7,
    KeyCode::Key8,
    KeyCode::Key9,
];
const ALT_DIGIT_ADD: u32 = 10;
// the command's first digit, after the note and the instrument
const FIRST_COMMAND_COLUMN: usize = 2;

// track numbers end over the instrument's first digit
const TRACK_NUMBER_END: i32 = NOTE_CHARS + 1;

// blocks with up to this many tracks use the 4 channel editor font, up to MEDIUM_FONT_TRACKS Topaz
// and more a small one
const EDITOR_FONT_TRACKS: usize = 4;
const MEDIUM_FONT_TRACKS: usize = 8;

const QUARTERS: usize = 4;

// octaves past 9 are written as letters
const OCTAVE_RADIX: u32 = 36;

// as in `C#1 10C20`
const TRACK_CHARS: i32 = 9;

const NOTE_NAMES: [&str; SEMITONES_PER_OCTAVE as usize] = [
    "C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditorAction {
    Up,
    Down,
    Left,
    Right,
    FirstLine,
    SecondQuarter,
    Middle,
    LastQuarter,
    LastLine,
    TrackLeft,
    TrackRight,
    // no note, just the instrument, which keeps a held note going
    Hold,
    Highlight,
    // the note and instrument, or the command digit under the cursor
    DeleteNote,
    DeleteCell,
    // in the cursor's track, the rest of it moving up into the gap or down out of the way
    DeleteSpace,
    InsertSpace,
    // the BLOCK panel's DEL.TRK and INS.TRK
    DeleteTrack,
    InsertTrack,
    // the BLOCK panel's TRK: and BLK: buttons
    CutTrack,
    CopyTrack,
    PasteTrack,
    CutBlock,
    CopyBlock,
    PasteBlock,
    CutRange,
    CopyRange,
    PasteRange,
    // SLIDE: VOL
    VolumeSlide,
    Undo,
    Redo,
    HoldChord,
}

impl Action for EditorAction {}

pub struct BlockEditor {
    keys: Keymap<EditorAction>,
    oscilloscopes: [Oscilloscope; SCOPE_CHANNELS],
    ink: ScopeInk,
    meters: [VuMeter; SCOPE_CHANNELS],
    clickable: Clickable,
    area: Rect,
    dragging_range: bool,
}

impl BlockEditor {
    pub fn new() -> Self {
        use EditorAction::*;
        let keys = Keymap::new("editor")
            .bind(Key::plain(KeyCode::Up), Up, "Up")
            .bind(Key::plain(KeyCode::Down), Down, "Down")
            .bind(Key::plain(KeyCode::Left), Left, "Left")
            .bind(Key::plain(KeyCode::Right), Right, "Right")
            .bind(Key::plain(KeyCode::F6), FirstLine, "First line")
            .bind(Key::plain(KeyCode::F7), SecondQuarter, "2nd quarter")
            .bind(Key::plain(KeyCode::F8), Middle, "Middle")
            .bind(Key::plain(KeyCode::F9), LastQuarter, "Last quarter")
            .bind(Key::plain(KeyCode::F10), LastLine, "Last line")
            .bind(Key::alt(KeyCode::Left), TrackLeft, "Track left")
            .bind(Key::alt(KeyCode::Right), TrackRight, "Track right")
            .bind(Key::plain(KeyCode::Return), Hold, "Hold")
            .bind(Key::plain(KeyCode::NumpadEnter), Hold, "Hold")
            .bind(Key::plain(KeyCode::Tab), Highlight, "Highlight")
            .bind(Key::plain(KeyCode::Delete), DeleteNote, "Del note")
            .bind(Key::shift(KeyCode::Delete), DeleteCell, "Del note+cmd")
            .bind(Key::plain(KeyCode::Back), DeleteSpace, "Del space")
            .bind(Key::shift(KeyCode::Back), InsertSpace, "Ins space")
            .bind(Key::alt(KeyCode::Back), DeleteTrack, "Del track")
            .bind(
                Key::new(KeyCode::Back, KeyMods::SHIFT | KeyMods::ALT),
                InsertTrack,
                "Ins track",
            )
            .bind(Key::amiga(KeyCode::X), CutTrack, "Cut track")
            .bind(Key::amiga(KeyCode::C), CopyTrack, "Copy track")
            .bind(Key::amiga(KeyCode::V), PasteTrack, "Paste track")
            .bind(
                Key::new(KeyCode::X, AMIGA | KeyMods::SHIFT),
                CutBlock,
                "Cut block",
            )
            .bind(
                Key::new(KeyCode::C, AMIGA | KeyMods::SHIFT),
                CopyBlock,
                "Copy block",
            )
            .bind(
                Key::new(KeyCode::V, AMIGA | KeyMods::SHIFT),
                PasteBlock,
                "Paste block",
            )
            .bind(Key::amiga(KeyCode::O), VolumeSlide, "Volume slide")
            .bind(Key::shift(KeyCode::Return), HoldChord, "Hold chord")
            .bind(Key::shift(KeyCode::NumpadEnter), HoldChord, "Hold chord")
            .bind(Key::ctrl(KeyCode::X), CutRange, "Cut range")
            .bind(Key::ctrl(KeyCode::C), CopyRange, "Copy range")
            .bind(Key::ctrl(KeyCode::V), PasteRange, "Paste range")
            .bind(Key::ctrl(KeyCode::Z), Undo, "Undo")
            .bind(Key::ctrl(KeyCode::Y), Redo, "Redo")
            .bind(
                Key::new(KeyCode::Z, KeyMods::CTRL | KeyMods::SHIFT),
                Redo,
                "Redo",
            );
        return Self {
            keys,
            oscilloscopes: array::from_fn(|_| Oscilloscope::new(SCOPE_SAMPLES)),
            ink: ScopeInk::default(),
            meters: array::from_fn(|_| VuMeter::default()),
            clickable: Clickable::default(),
            area: Rect::default(),
            dragging_range: false,
        };
    }

    fn click(&mut self, state: &mut AppState, event: &Event) -> bool {
        if event.button() == Some(MouseButton::Right) {
            return false;
        }
        let click = self.clickable.handle(event);
        if let Click::Clicked {
            pos: Point { x, .. },
            ..
        } = click
        {
            let layout = state
                .active_pattern()
                .map(|pattern| Layout::new(self.area, pattern.track_count()));
            if let Some(index) = layout.and_then(|layout| layout.track_at(x)) {
                state.toggle_track_mute(index);
            }
        }
        return click.handled();
    }

    fn drag_range(&mut self, state: &mut AppState, event: &Event) -> bool {
        match *event {
            Event::MouseDown {
                pos,
                button: MouseButton::Right,
            } => {
                let Some(cell) = self.cell_at(state, pos, false) else {
                    return false;
                };
                self.dragging_range = true;
                state.start_range(cell);
                return true;
            }
            Event::MouseMove { pos } if self.dragging_range => {
                // the button was let go where the release didn't reach the editor
                self.dragging_range = state.right_button_held;
                if let Some(cell) = self
                    .cell_at(state, pos, true)
                    .filter(|_| self.dragging_range)
                {
                    state.extend_range(cell);
                }
                return false;
            }
            Event::MouseUp {
                pos,
                button: MouseButton::Right,
            } if self.dragging_range => {
                self.dragging_range = false;
                if let Some(cell) = self.cell_at(state, pos, true) {
                    state.extend_range(cell);
                }
                return true;
            }
            _ => return false,
        }
    }

    // the cell under `pos`. With `nearest`, the closest one when it's off the tracks or the
    // block, since a drag can go past them
    fn cell_at(&self, state: &AppState, pos: Point, nearest: bool) -> Option<Cell> {
        let pattern = state.active_pattern()?;
        let layout = Layout::new(self.area, pattern.track_count());
        let row = (pos.y - self.area.y).div_euclid(CHAR_HEIGHT);
        let line = state.cursor.line as i32 + row - center_row(self.area);
        let column = layout.column_at(pos.x) - LINE_NUMBER_CHARS;
        let index = column.div_euclid(TRACK_CHARS);
        let last_line = pattern.line_count() as i32 - 1;
        let last_index = layout.tracks as i32 - 1;
        let on_a_cell = self.area.contains(pos)
            && (0..=last_index).contains(&index)
            && (0..=last_line).contains(&line);
        if !on_a_cell && !nearest {
            return None;
        }
        return Some(Cell {
            track: index.clamp(0, last_index) as usize,
            line: line.clamp(0, last_line) as usize,
        });
    }

    // OctaMED fills the range's cells red, which mixes the text over it to rose
    fn render_range(
        &self,
        state: &AppState,
        pattern: &OctamedicPattern,
        layout: &Layout,
        area: Rect,
        highlighted: &[bool],
        painter: &mut Painter,
    ) {
        let Some(range) = state.active_range() else {
            return;
        };
        let tracks = range.tracks();
        let (first, end) = (tracks.start, tracks.end.min(layout.tracks));
        if first >= end {
            return;
        }
        let x = layout.track_x(first);
        let width = layout.track_x(end) - x;
        for row in 0..area.h / CHAR_HEIGHT {
            let line = line_at(state.cursor.line, row, area);
            if !line.is_some_and(|line| range.lines().contains(&line)) {
                continue;
            }
            let (fill, text) = if highlighted[row as usize] {
                (pens::highlight(pens::RED), pens::highlight(pens::ROSE))
            } else {
                (pens::RED, pens::ROSE)
            };
            let rect = Rect::new(x, row_rect(area, row).y, width, CHAR_HEIGHT);
            painter.fill(rect, fill);
            painter.clipped(rect, |painter| {
                self.render_row(pattern, state.cursor.line, row, layout, area, text, painter);
            });
        }
    }

    fn render_line(
        &self,
        pattern: &OctamedicPattern,
        line: usize,
        layout: &Layout,
        y: i32,
        pen: Pen,
        painter: &mut Painter,
    ) {
        let text = |painter: &mut Painter, column: i32, text: &str| {
            layout.text(painter, column, y, text, pen);
        };
        let mut number = StackText::<20>::new();
        let _ = write!(number, "{line:03}");
        text(painter, 0, number.as_str());
        let cells = pattern.lines[line].tracks.iter();
        for (index, cell) in cells.take(layout.tracks).enumerate() {
            let mut cell_text = StackText::<TRACK_TEXT_CHARS>::new();
            let _ = write_track_text(&mut cell_text, cell);
            text(painter, layout.track_column(index), cell_text.as_str());
        }
    }

    // drawn over the top two rows, whatever lines are there, in plain Topaz at every size: its 1 is a
    // stem with a flag, not the interface font's with a base
    fn render_labels(
        &self,
        pattern: &OctamedicPattern,
        layout: &Layout,
        y: i32,
        painter: &mut Painter,
    ) {
        let mut label = |text: String, end_column: i32, y: i32| {
            let end = layout.column_x(end_column);
            let x = end - Font::TOPAZ.width(&text);
            painter.text_in_font(x, y, &text, pens::PINK, Font::TOPAZ);
        };
        for index in 0..layout.tracks {
            label(
                format!("{index:X}"),
                layout.track_column(index) + TRACK_NUMBER_END,
                y,
            );
        }
        // two digits are stacked, the first one level with the track numbers
        let count = TrackCount::holding(pattern.track_count())
            .tracks()
            .to_string();
        let rows = count.len() as i32;
        for (row, digit) in count.chars().enumerate() {
            let y = y + (row as i32 + 2 - rows) * CHAR_HEIGHT;
            label(digit.to_string(), LINE_NUMBER_CHARS, y);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_row(
        &self,
        pattern: &OctamedicPattern,
        cursor_line: usize,
        row: i32,
        layout: &Layout,
        area: Rect,
        pen: Pen,
        painter: &mut Painter,
    ) {
        let line = cursor_line as isize + (row - center_row(area)) as isize;
        let Ok(line) = usize::try_from(line) else {
            return;
        };
        if line < pattern.line_count() {
            let y = area.y + row * CHAR_HEIGHT;
            self.render_line(pattern, line, layout, y, pen, painter);
        }
    }

    // kept clear of the field's text: a line above and below the band, the right side just past
    // the field
    fn cursor_box(&self, cursor: &EditCursor, layout: &Layout, band: Rect) -> Option<CursorBox> {
        let index = cursor.track;
        let (offset, width) = match cursor.column {
            0 => (0, NOTE_CHARS),
            digit => (NOTE_CHARS + digit as i32, 1),
        };
        let column = layout.track_column(index) + offset;
        let x = layout.column_x(column);
        let width = layout.column_x(column + width) - x;
        return Some(CursorBox {
            top: Rect::new(x, band.y - 1, width + 1, 1),
            bottom: Rect::new(x, band.bottom(), width + 1, 1),
            sides: [
                Rect::new(x, band.y, 1, band.h),
                Rect::new(x + width, band.y, 1, band.h),
            ],
        });
    }

    // OctaMED does the cursor by setting the red bitplane, so its colour depends on what's under
    // it. faked here by redrawing the text under each part in the matching colour
    fn render_cursor(
        &self,
        pattern: &OctamedicPattern,
        cursor_line: usize,
        parts: CursorBox,
        layout: &Layout,
        area: Rect,
        painter: &mut Painter,
    ) {
        let lines = [
            (parts.top, center_row(area) - 1, pens::ROSE),
            (parts.bottom, center_row(area) + 1, pens::ROSE),
        ];
        for (rect, row, text) in lines {
            painter.fill(rect, pens::RED);
            painter.clipped(rect, |painter| {
                self.render_row(pattern, cursor_line, row, layout, area, text, painter);
            });
        }
        for side in parts.sides {
            painter.fill(side, pens::PINK);
            painter.clipped(side, |painter| {
                let pen = pens::BLUSH;
                self.render_row(
                    pattern,
                    cursor_line,
                    center_row(area),
                    layout,
                    area,
                    pen,
                    painter,
                );
            });
        }
    }

    // only Paula's four hardware channels, the first four tracks, have scopes and meters. The
    // scopes stay where they are for 4 tracks, over whichever tracks that is, and the meters
    // follow their tracks, both as big as ever
    fn render_scopes(
        &mut self,
        state: &AppState,
        pattern: &OctamedicPattern,
        layout: &Layout,
        area: Rect,
        painter: &mut Painter,
    ) {
        let scopes = state.is_playing() && state.active_meters().scopes;
        if scopes {
            self.collect_scope_ink(state.cursor.line, pattern, layout, area);
        }
        for index in 0..layout.tracks.min(SCOPE_CHANNELS) {
            if scopes {
                self.paint_scope(index, layout, area, painter);
            }
            if state.active_meters().vu {
                self.meters[index].render(state, meter_area(layout, area, index), painter);
            }
        }
    }

    // the text under the scopes is the same for every run on a row, so its ink is worked out once
    // a frame instead of once per run
    fn collect_scope_ink(
        &mut self,
        cursor_line: usize,
        pattern: &OctamedicPattern,
        layout: &Layout,
        area: Rect,
    ) {
        let reached = (0..layout.tracks.min(SCOPE_CHANNELS)).map(|index| {
            let scope = scope_area(area, index);
            return layout.tracks_under(scope.x, scope.right());
        });
        let first = reached
            .clone()
            .map(|tracks| tracks.start)
            .min()
            .unwrap_or(0);
        let end = reached.map(|tracks| tracks.end).max().unwrap_or(0);
        let tracks = first..end.max(first);
        let top = scope_area(area, 0).y;
        let rows = (top - area.y) / CHAR_HEIGHT..(area.h - 1) / CHAR_HEIGHT + 1;
        self.ink
            .collect(cursor_line, pattern, layout, area, rows, tracks);
    }

    fn paint_scope(&self, index: usize, layout: &Layout, area: Rect, painter: &mut Painter) {
        let scope = scope_area(area, index);
        for run in self.oscilloscopes[index].runs(scope) {
            painter.fill(run, pens::PINK);
            let row = (run.y - area.y) / CHAR_HEIGHT;
            let text_line = ((run.y - area.y) % CHAR_HEIGHT) as usize;
            for under in layout.tracks_under(run.x, run.right()) {
                blend_ink(self.ink.spans(row, under, text_line), run, painter);
            }
        }
    }
}

impl KeyActions for BlockEditor {
    type Action = EditorAction;

    fn keymap(&self) -> &Keymap<EditorAction> {
        return &self.keys;
    }

    fn perform(&mut self, action: EditorAction, state: &mut AppState) {
        use EditorAction::*;
        let (lines, tracks) = state.active_pattern().map_or((0, 0), |pattern| {
            (pattern.line_count(), pattern.track_count())
        });
        let (snap, step) = (state.space_enabled, state.used_space_value());
        let line_before = state.cursor.line;
        let cursor = &mut state.cursor;
        match action {
            Up if snap => cursor.snap_lines(false, step, lines),
            Down if snap => cursor.snap_lines(true, step, lines),
            Up => cursor.move_lines(-1, lines),
            Down => cursor.move_lines(1, lines),
            Left => cursor.move_columns(-1, tracks),
            Right => cursor.move_columns(1, tracks),
            FirstLine => cursor.set_line(0, lines),
            SecondQuarter => cursor.set_line(lines / QUARTERS, lines),
            Middle => cursor.set_line(lines / 2, lines),
            LastQuarter => cursor.set_line(lines * (QUARTERS - 1) / QUARTERS, lines),
            LastLine => cursor.set_line(lines.saturating_sub(1), lines),
            TrackLeft => cursor.move_tracks(-1, tracks),
            TrackRight => cursor.move_tracks(1, tracks),
            Hold => enter_hold(state),
            Highlight => state.toggle_highlight(state.cursor.line),
            DeleteNote => delete(state, false),
            DeleteCell => delete(state, true),
            DeleteSpace | InsertSpace => {
                let EditCursor {
                    line,
                    track,
                    edit_mode,
                    ..
                } = *cursor;
                if !edit_mode {
                    return;
                }
                if action == DeleteSpace {
                    state.pull_up(line, track);
                } else {
                    state.push_down(line, track);
                }
            }
            // like the buttons, these don't need edit mode
            DeleteTrack => state.delete_track(),
            InsertTrack => state.insert_track(),
            CutTrack => state.cut_track(),
            CopyTrack => state.copy_track(),
            PasteTrack => state.paste_track(),
            CutBlock => state.cut_block(),
            CopyBlock => state.copy_block(),
            PasteBlock => state.paste_block(),
            CutRange => state.cut_range(),
            CopyRange => state.copy_range(),
            PasteRange => state.paste_range(),
            VolumeSlide => state.slide_volume(),
            Undo => state.undo(),
            Redo => state.redo(),
            HoldChord => state.hold_last_chord(),
        }
        let moved_line = matches!(
            action,
            Up | Down | FirstLine | SecondQuarter | Middle | LastQuarter | LastLine
        );
        if moved_line && state.cursor.line != line_before {
            if state.is_playing() {
                state.jump_playback();
            } else if state.play_on_move {
                state.play_line(state.cursor.line);
            }
        }
    }

    fn describe(action: EditorAction) -> &'static str {
        use EditorAction::*;
        return match action {
            Up => "Up one line",
            Down => "Down one line",
            Left => "Left one space",
            Right => "Right one space",
            FirstLine => "Go to the first line of the block",
            SecondQuarter => "Go to the second quarter of the block",
            Middle => "Go to the middle of the block",
            LastQuarter => "Go to the last quarter of the block",
            LastLine => "Go to the last line of the block",
            TrackLeft => "One track left",
            TrackRight => "One track right",
            Hold => "Enter a hold: no note, just the instrument",
            Highlight => "Highlight the line, or take its highlight off",
            DeleteNote => "Delete the note, or the digit under the cursor",
            DeleteCell => "Delete the note and its command",
            DeleteSpace => "Delete the note and close the gap in its track",
            InsertSpace => "Insert a space in the track",
            DeleteTrack => "Delete the track, like DEL.TRK",
            InsertTrack => "Insert a track, like INS.TRK",
            CutTrack => "Cut the track into the track buffer",
            CopyTrack => "Copy the track into the track buffer",
            PasteTrack => "Overwrite the track with the track buffer",
            CutBlock => "Cut the block into the block buffer",
            CopyBlock => "Copy the block into the block buffer",
            PasteBlock => "Replace the block with the block buffer",
            CutRange => "Cut the range into the range buffer",
            CopyRange => "Copy the range into the range buffer",
            PasteRange => "Paste the range buffer at the cursor",
            VolumeSlide => "Slide the volume between the volume commands around the cursor",
            Undo => "Undo the last change to the blocks",
            HoldChord => "Enter holds on every track of the last chord",
            Redo => "Redo the last change undone",
        };
    }
}

impl Gadget<AppState, Event> for BlockEditor {
    fn update(&mut self, state: &mut AppState) {
        if !state.is_playing() {
            self.meters = array::from_fn(|_| VuMeter::default());
            return;
        }
        if state.displays_off {
            return;
        }
        // the engine's line and block are read apart, so the line can be from the block before
        let lines = state
            .active_pattern()
            .map_or(1, |pattern| pattern.line_count());
        let status = state.engine.status();
        let (block, row) = (status.pattern(), status.row());
        if !state.waiting_for_jump(block, row) {
            state.cursor.line = row.min(lines.saturating_sub(1));
        }
        let scopes = state.engine.status().scopes();
        for channel in 0..SCOPE_CHANNELS {
            let samples = scopes.read(channel);
            self.oscilloscopes[channel].show(&samples);
            let peak = samples.iter().map(|sample| sample.unsigned_abs()).max();
            self.meters[channel].set(peak.unwrap_or(0));
        }
    }

    fn handle_event(&mut self, state: &mut AppState, event: &Event) -> bool {
        if self.drag_range(state, event) || self.dispatch(state, event) || self.click(state, event)
        {
            return true;
        }
        if let Some(digit) = alt_digit(event) {
            let cursor = state.cursor;
            let command_column = cursor.column >= FIRST_COMMAND_COLUMN;
            return cursor.edit_mode && command_column && enter_digit(state, digit);
        }
        let Event::Text {
            character,
            mods,
            repeat,
        } = *event
        else {
            return false;
        };
        // shortcuts type characters too
        if mods.intersects(KeyMods::CTRL | KeyMods::ALT | KeyMods::LOGO) {
            return false;
        }
        if character == ' ' && mods.is_empty() && state.space_bar_deletes() {
            delete(state, false);
            return true;
        }
        if state.chord_mode && !character.eq_ignore_ascii_case(&HOLD_KEY) {
            return type_chord_key(state, character, repeat);
        }
        return enter_key(state, character);
    }

    fn render(&mut self, state: &AppState, area: Rect, painter: &mut Painter) {
        self.area = area;
        self.clickable.set_area(area);
        painter.fill(area, Pen::BACKGROUND);
        let Some(pattern) = state.active_pattern() else {
            return;
        };
        let cursor = state.cursor;
        let layout = Layout::new(area, pattern.track_count());
        let center_y = area.y + center_row(area) * CHAR_HEIGHT;
        let band = active_band(area, center_y);
        painter.fill(band, Pen::SHADOW);
        let rows = area.h / CHAR_HEIGHT;
        let highlighted: Vec<bool> = (0..rows)
            .map(|row| {
                let line = line_at(cursor.line, row, area);
                line.and_then(|line| pattern.lines.get(line))
                    .is_some_and(|line| line.highlighted)
            })
            .collect();
        for row in 0..rows {
            let center = row == center_row(area);
            let pen = if center { Pen::FILL } else { Pen::SHINE };
            let pen = if highlighted[row as usize] {
                if center {
                    painter.fill(band, pens::highlight(Pen::SHADOW));
                } else {
                    painter.fill(row_rect(area, row), pens::highlight(Pen::BACKGROUND));
                }
                pens::highlight(pen)
            } else {
                pen
            };
            self.render_row(pattern, cursor.line, row, &layout, area, pen, painter);
        }
        self.render_range(state, pattern, &layout, area, &highlighted, painter);
        let width = layout.pixel();
        for track in 1..layout.tracks {
            let x = layout.track_x(track) - 1;
            painter.fill(Rect::new(x, area.y, width, area.h), pens::PINK);
            for row in (0..rows).filter(|&row| highlighted[row as usize]) {
                let rect = row_rect(area, row);
                painter.fill(
                    Rect::new(x, rect.y, width, rect.h),
                    pens::highlight(pens::PINK),
                );
            }
            // OctaMED draws the band by flipping a bitplane, which turns the pink red
            let pen = if highlighted[center_row(area) as usize] {
                pens::highlight(pens::RED)
            } else {
                pens::RED
            };
            painter.fill(Rect::new(x, band.y, width, band.h), pen);
        }
        self.render_labels(pattern, &layout, area.y, painter);
        self.render_scopes(state, pattern, &layout, area, painter);
        if let Some(parts) = self.cursor_box(&cursor, &layout, band) {
            self.render_cursor(pattern, cursor.line, parts, &layout, area, painter);
        }
    }
}

#[derive(Clone, Copy)]
struct CursorBox {
    top: Rect,
    bottom: Rect,
    sides: [Rect; 2],
}

fn row_rect(area: Rect, row: i32) -> Rect {
    return Rect::new(area.x, area.y + row * CHAR_HEIGHT, area.w, CHAR_HEIGHT);
}

fn line_at(cursor_line: usize, row: i32, area: Rect) -> Option<usize> {
    return usize::try_from(cursor_line as isize + (row - center_row(area)) as isize).ok();
}

fn center_row(area: Rect) -> i32 {
    return area.h / CHAR_HEIGHT / 2;
}

fn active_band(area: Rect, center_y: i32) -> Rect {
    return Rect::new(area.x, center_y - 1, area.w, CHAR_HEIGHT + 1);
}

// the font gets smaller as there are more tracks, so that they all fit: characters are 16, 8 or 4
// pixels wide
struct Layout {
    x: i32,
    font: Font,
    // a character cell
    glyph_width: i32,
    tracks: usize,
}

impl Layout {
    fn new(area: Rect, track_count: usize) -> Self {
        let font = if track_count <= EDITOR_FONT_TRACKS {
            fonts::EDITOR
        } else if track_count <= MEDIUM_FONT_TRACKS {
            fonts::EDITOR_MEDIUM
        } else {
            fonts::EDITOR_SMALL
        };
        return Self {
            x: area.x,
            font,
            glyph_width: font.advance('0'),
            tracks: track_count,
        };
    }

    // the tracks any part of `x..end` is over
    fn tracks_under(&self, x: i32, end: i32) -> std::ops::Range<usize> {
        let track = |x: i32| (self.column_at(x) - LINE_NUMBER_CHARS).div_euclid(TRACK_CHARS);
        let first = track(x).max(0) as usize;
        let end = (track(end - 1) + 1).clamp(0, self.tracks as i32) as usize;
        return first.min(end)..end;
    }

    // how far into its track a meter starts, read off OctaMED's 4 and 16 track screens. Topaz is in
    // between, which is a guess
    fn meter_offset(&self) -> i32 {
        return match self.glyph_width {
            16 => 88,
            8 => 41,
            _ => 18,
        };
    }

    // one pixel of the editor font, at least one on screen
    fn pixel(&self) -> i32 {
        return (self.glyph_width / CHAR_WIDTH).max(1);
    }

    fn column_x(&self, column: i32) -> i32 {
        return self.x + column * self.glyph_width;
    }

    fn column_at(&self, x: i32) -> i32 {
        return (x - self.x).div_euclid(self.glyph_width);
    }

    fn text(&self, painter: &mut Painter, column: i32, y: i32, text: &str, pen: Pen) {
        painter.text_in_font(self.column_x(column), y, text, pen, self.font);
    }

    // `(start, length)` of the ink on `line`, on the screen
    fn ink<'a>(
        &self,
        column: i32,
        text: &'a str,
        line: usize,
    ) -> impl Iterator<Item = (i32, i32)> + 'a {
        let x = self.column_x(column);
        return (self.font.ink(text, line)).map(move |(start, width)| (x + start, width));
    }

    fn track_column(&self, track: usize) -> i32 {
        return LINE_NUMBER_CHARS + track as i32 * TRACK_CHARS;
    }

    fn track_x(&self, track: usize) -> i32 {
        return self.column_x(self.track_column(track));
    }

    fn track_at(&self, x: i32) -> Option<usize> {
        let column = self.column_at(x) - LINE_NUMBER_CHARS;
        let track = usize::try_from(column / TRACK_CHARS).ok()?;
        return (column >= 0 && track < self.tracks).then_some(track);
    }
}

// in edit mode a note key also writes the note and moves down by the space value, and so does a
// digit in the instrument, command and value columns
fn enter_key(state: &mut AppState, key: char) -> bool {
    let cursor = state.cursor;
    if cursor.column != 0 {
        return cursor.edit_mode && enter_digit(state, key);
    }
    if !cursor.edit_mode {
        return state.play_key(cursor.track, key).is_some();
    }
    if key.eq_ignore_ascii_case(&HOLD_KEY) {
        enter_hold(state);
        return true;
    }
    if state.enter_key(cursor.track, cursor.line, key).is_none() {
        return false;
    }
    if state.play_on_note && !state.is_playing() {
        state.start(PlayStart::Block);
    }
    state.advance_after_note();
    return true;
}

fn type_chord_key(state: &mut AppState, key: char, repeat: bool) -> bool {
    let cursor = state.cursor;
    if cursor.column != 0 {
        return cursor.edit_mode && enter_digit(state, key);
    }
    // a held key's repeats aren't more notes
    if repeat {
        return state.key_to_note(key).is_some();
    }
    if !cursor.edit_mode {
        return state.play_chord_key(key);
    }
    if !state.enter_chord_key(key) {
        return false;
    }
    if state.play_on_note && !state.is_playing() {
        state.start(PlayStart::Block);
    }
    return true;
}

// Del clears the note and instrument, on the instrument column just the instrument and on a
// command column just that digit; with shift the whole cell. Then down by the space value, like
// entering something
fn delete(state: &mut AppState, whole_cell: bool) {
    let cursor = state.cursor;
    if !cursor.edit_mode {
        return;
    }
    state.edit_track(cursor.line, cursor.track, |cell| {
        if whole_cell {
            *cell = OctamedicPatternTrack::new();
        } else if cursor.column == 0 {
            cell.note = OctamedicNote::new();
            cell.instrument_id = InstrumentId(0);
        } else if let Some(cleared) = type_digit(*cell, cursor.column, '0') {
            *cell = cleared;
        }
    });
    if !whole_cell && cursor.column >= FIRST_COMMAND_COLUMN {
        state.advance_after_digit();
    } else {
        state.advance_after_note();
    }
}

fn enter_hold(state: &mut AppState) {
    let cursor = state.cursor;
    if !cursor.edit_mode || cursor.column != 0 {
        return;
    }
    state.enter_note(cursor.track, cursor.line, OctamedicNote { value: 0 });
    state.advance_after_note();
}

// Alt and a number key types 10 more, so A to F go in from the number row like OctaMED
fn alt_digit(event: &Event) -> Option<char> {
    let Event::Key { key, mods, .. } = *event else {
        return None;
    };
    if mods != KeyMods::ALT {
        return None;
    }
    let number = NUMBER_KEYS.iter().position(|&code| code == key)? as u32;
    return char::from_digit(number + ALT_DIGIT_ADD, 16);
}

fn enter_digit(state: &mut AppState, key: char) -> bool {
    let cursor = state.cursor;
    let Some(&cell) = state
        .active_pattern()
        .and_then(|pattern| pattern.track(cursor.line, cursor.track))
    else {
        return false;
    };
    let Some(typed) = type_digit(cell, cursor.column, key) else {
        return false;
    };
    state.edit_track(cursor.line, cursor.track, |cell| *cell = typed);
    if cursor.column >= FIRST_COMMAND_COLUMN {
        state.advance_after_digit();
    } else {
        state.advance_after_note();
    }
    return true;
}

// the instrument's right base 32 digit, then the command's and the value's two hex digits each.
// like OctaMED the instrument's left digit can't be typed, so typing gives 0 to V and higher ones
// come from entering a note with that instrument selected. None if `key` isn't a digit there
fn type_digit(
    mut cell: OctamedicPatternTrack,
    column: usize,
    key: char,
) -> Option<OctamedicPatternTrack> {
    match column {
        1 => cell.instrument_id = InstrumentId(base32::digit_value(key)? as u8),
        2..=5 => {
            let digit = key.to_digit(16)? as u8;
            let high = column % 2 == 0;
            let byte = match column {
                2 | 3 => &mut cell.command_id.0,
                _ => &mut cell.command_value,
            };
            *byte = if high {
                digit << 4 | *byte & 0x0F
            } else {
                *byte & 0xF0 | digit
            };
        }
        _ => return None,
    }
    return Some(cell);
}

pub fn note_text(note: u8) -> String {
    let mut text = String::new();
    let _ = write_note(&mut text, note);
    return text;
}

fn write_note(out: &mut impl Write, note: u8) -> fmt::Result {
    if note == 0 {
        return out.write_str("---");
    }
    let index = note as usize - 1;
    let semitones = SEMITONES_PER_OCTAVE as usize;
    let octave = std::char::from_digit((index / semitones + 1) as u32, OCTAVE_RADIX).unwrap_or('?');
    out.write_str(NOTE_NAMES[index % semitones])?;
    return out.write_char(octave.to_ascii_uppercase());
}

// where it goes for 4 tracks, whatever the block has
fn scope_area(area: Rect, index: usize) -> Rect {
    let wide = Layout::new(area, EDITOR_FONT_TRACKS);
    let x = wide.track_x(index) + SCOPE_OFFSET * wide.pixel();
    let top = active_band(area, area.y + center_row(area) * CHAR_HEIGHT).y;
    let width = SCOPE_SAMPLES as i32 * wide.pixel();
    return Rect::new(x, top, width, area.y + area.h - top);
}

fn meter_area(layout: &Layout, area: Rect, index: usize) -> Rect {
    let x = layout.track_x(index) + layout.meter_offset();
    let top = area.h / 2;
    return Rect::new(x, area.y + top, METER_WIDTH, area.h - top);
}

// None if `y` is above or below the block
fn cell_at(
    pattern: &OctamedicPattern,
    cursor_line: usize,
    area: Rect,
    y: i32,
    track: usize,
) -> Option<&OctamedicPatternTrack> {
    let row = (y - area.y) / CHAR_HEIGHT;
    let line = usize::try_from(cursor_line as isize + (row - center_row(area)) as isize).ok()?;
    return pattern.lines.get(line)?.tracks.get(track);
}

// OctaMED ORs the scope bitplanes into the screen, dots over text go the paler pink like the
// cursor
fn blend_ink(ink: &[(i32, i32)], run: Rect, painter: &mut Painter) {
    for &(start, width) in ink {
        let left = start.max(run.x);
        let right = (start + width).min(run.x + run.w);
        if left < right {
            painter.fill(Rect::new(left, run.y, right - left, run.h), pens::BLUSH);
        }
    }
}

// no note but an instrument is a hold, which keeps the note before going
fn write_track_text(out: &mut impl Write, cell: &OctamedicPatternTrack) -> fmt::Result {
    if cell.note.value == 0 && cell.instrument_id.0 != 0 {
        out.write_str(HOLD_TEXT)?;
    } else {
        write_note(out, cell.note.value)?;
    }
    let instrument = cell.instrument_id.0 as u32;
    let base = base32::BASE as u32;
    out.write_char(if instrument < base {
        ' '
    } else {
        base32::digit(instrument / base)
    })?;
    out.write_char(base32::digit(instrument))?;
    return write!(out, "{:02X}{:02X}", cell.command_id.0, cell.command_value);
}

// text on the stack, for what's drawn in bulk every frame
struct StackText<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> StackText<N> {
    fn new() -> Self {
        return Self {
            bytes: [0; N],
            len: 0,
        };
    }

    fn as_str(&self) -> &str {
        return std::str::from_utf8(&self.bytes[..self.len]).unwrap_or_default();
    }
}

impl<const N: usize> Write for StackText<N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        if end > N {
            return Err(fmt::Error);
        }
        self.bytes[self.len..end].copy_from_slice(text.as_bytes());
        self.len = end;
        return Ok(());
    }
}

// the ink of every cell a scope can reach, one glyph line at a time
#[derive(Default)]
struct ScopeInk {
    first_row: i32,
    first_track: usize,
    tracks: usize,
    spans: Vec<(i32, i32)>,
    // into `spans`, by row, then track, then glyph line
    ranges: Vec<Range<usize>>,
}

impl ScopeInk {
    fn collect(
        &mut self,
        cursor_line: usize,
        pattern: &OctamedicPattern,
        layout: &Layout,
        area: Rect,
        rows: Range<i32>,
        tracks: Range<usize>,
    ) {
        self.spans.clear();
        self.ranges.clear();
        self.first_row = rows.start;
        self.first_track = tracks.start;
        self.tracks = tracks.end.saturating_sub(tracks.start);
        if self.tracks == 0 {
            return;
        }
        for row in rows {
            let y = area.y + row * CHAR_HEIGHT;
            for track in tracks.clone() {
                let mut text = StackText::<TRACK_TEXT_CHARS>::new();
                let cell = cell_at(pattern, cursor_line, area, y, track);
                if let Some(cell) = cell {
                    let _ = write_track_text(&mut text, cell);
                }
                let column = layout.track_column(track);
                for line in 0..CHAR_HEIGHT as usize {
                    let start = self.spans.len();
                    self.spans.extend(layout.ink(column, text.as_str(), line));
                    self.ranges.push(start..self.spans.len());
                }
            }
        }
    }

    fn spans(&self, row: i32, track: usize, line: usize) -> &[(i32, i32)] {
        let Some(track) = track
            .checked_sub(self.first_track)
            .filter(|&t| t < self.tracks)
        else {
            return &[];
        };
        let Ok(row) = usize::try_from(row - self.first_row) else {
            return &[];
        };
        let index = (row * self.tracks + track) * CHAR_HEIGHT as usize + line;
        return match self.ranges.get(index) {
            Some(range) => &self.spans[range.clone()],
            None => &[],
        };
    }
}

#[cfg(test)]
mod tests {
    use octamedic_config::DEFAULT_VIDEO;
    use octamedic_core::{
        data::{
            command::{CommandId, SET_VOLUME},
            instrument::InstrumentId,
            note::OctamedicNote,
            project::OctamedicProject,
        },
        engine::handle::EngineHandle,
    };
    use rustuition::target::{Framebuffer, RenderTarget, Rgba};

    use super::*;
    use crate::{
        app::{screen, state::screen_palette},
        framework::keys::KeyMods,
    };

    fn state() -> AppState {
        return AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
    }

    // the allocating versions the drawing used to call
    fn note_column_text(cell: &OctamedicPatternTrack) -> String {
        if cell.note.value == 0 && cell.instrument_id.0 != 0 {
            return HOLD_TEXT.to_owned();
        }
        return note_text(cell.note.value);
    }

    fn instrument_text(instrument: u8) -> String {
        return base32::format(instrument as u32, 2, ' ');
    }

    fn track_text(cell: &OctamedicPatternTrack) -> String {
        return format!(
            "{}{}{:02X}{:02X}",
            note_column_text(cell),
            instrument_text(cell.instrument_id.0),
            cell.command_id.0,
            cell.command_value
        );
    }

    fn written(cell: &OctamedicPatternTrack) -> String {
        let mut text = StackText::<TRACK_TEXT_CHARS>::new();
        write_track_text(&mut text, cell).unwrap();
        return text.as_str().to_owned();
    }

    #[test]
    fn written_cell_text_matches_the_formatted() {
        let notes = (0..=u8::MAX).filter(|&note| note <= 96 || note == u8::MAX);
        let instruments = [0, 1, 9, 10, 31, 32, 33, 100, 255];
        let commands = [(0, 0), (0x0C, 0x34), (0x0F, 0xFF), (0xFF, 0x01)];
        for note in notes {
            for instrument in instruments {
                for (command_id, command_value) in commands {
                    let cell = OctamedicPatternTrack {
                        note: OctamedicNote { value: note },
                        instrument_id: InstrumentId(instrument),
                        command_id: CommandId(command_id),
                        command_value,
                    };
                    assert_eq!(written(&cell), track_text(&cell), "{cell:?}");
                }
            }
        }
        assert_eq!(written(&OctamedicPatternTrack::new()), "--- 00000");
    }

    #[test]
    fn line_numbers_are_padded_to_three() {
        let mut number = StackText::<20>::new();
        write!(number, "{:03}", 7).unwrap();
        assert_eq!(number.as_str(), "007");
    }

    // what render_scopes did per run: format and collect the ink again for every track under it
    fn paint_scope_per_run(
        scope: &Oscilloscope,
        index: usize,
        cursor_line: usize,
        pattern: &OctamedicPattern,
        layout: &Layout,
        area: Rect,
        painter: &mut Painter,
    ) {
        for run in scope.runs(scope_area(area, index)) {
            painter.fill(run, pens::PINK);
            let text_line = ((run.y - area.y) % CHAR_HEIGHT) as usize;
            for under in layout.tracks_under(run.x, run.right()) {
                let Some(cell) = super::cell_at(pattern, cursor_line, area, run.y, under) else {
                    continue;
                };
                let column = layout.track_column(under);
                let text = track_text(cell);
                let ink: Vec<(i32, i32)> = layout.ink(column, &text, text_line).collect();
                for (start, width) in ink {
                    let left = start.max(run.x);
                    let right = (start + width).min(run.x + run.w);
                    if left < right {
                        let rect = Rect::new(left, run.y, right - left, run.h);
                        painter.fill(rect, pens::BLUSH);
                    }
                }
            }
        }
    }

    #[test]
    fn scopes_paint_the_same_pixels_as_per_run_formatting() {
        let area = Rect::new(0, 77, 640, 120);
        for tracks in [4, 8] {
            let mut state = state();
            for track in 0..tracks {
                for line in 0..20 {
                    let note = (line * 5 + track * 3) as u8 % 40;
                    state.edit_track(line, track, |cell| *cell = filled(note));
                }
            }
            state.cursor.line = 3;
            let pattern = state.active_pattern().unwrap().clone();
            let layout = Layout::new(area, pattern.track_count());
            let mut editor = BlockEditor::new();
            for (channel, scope) in editor.oscilloscopes.iter_mut().enumerate() {
                let wave: Vec<i8> = (0..200)
                    .map(|i| ((i * (channel as i32 + 3) * 7) % 256 - 128) as i8)
                    .collect();
                scope.show(&wave);
            }

            let mut expected = Framebuffer::new(640, 256);
            let mut actual = Framebuffer::new(640, 256);
            let mut empty = Framebuffer::new(640, 256);
            let mut painter = Painter::new(&mut expected, &state.palette);
            for index in 0..layout.tracks.min(SCOPE_CHANNELS) {
                let scope = &editor.oscilloscopes[index];
                paint_scope_per_run(scope, index, 3, &pattern, &layout, area, &mut painter);
            }
            let mut painter = Painter::new(&mut actual, &state.palette);
            editor.collect_scope_ink(3, &pattern, &layout, area);
            for index in 0..layout.tracks.min(SCOPE_CHANNELS) {
                editor.paint_scope(index, &layout, area, &mut painter);
            }
            assert_ne!(
                expected.pixels(),
                empty.pixels(),
                "{tracks} tracks painted nothing"
            );
            let blush = Painter::new(&mut empty, &state.palette).color(pens::BLUSH);
            let blush = [blush.r, blush.g, blush.b];
            assert!(
                expected.pixels().contains(&blush),
                "{tracks} tracks: no text blended"
            );
            assert!(
                expected.pixels() == actual.pixels(),
                "{tracks} tracks differ"
            );
        }
    }

    #[derive(Default)]
    struct Fills(Vec<Rect>);

    impl RenderTarget for Fills {
        fn fill(&mut self, rect: Rect, _color: Rgba) {
            self.0.push(rect);
        }

        fn get_clip(&self) -> Rect {
            return screen(DEFAULT_VIDEO).rect();
        }

        fn set_clip(&mut self, _rect: Rect) -> bool {
            return true;
        }
    }

    #[test]
    fn scope_meter_positions() {
        let area = Rect::new(0, 77, 640, 120);
        let layout = Layout::new(area, 4);
        // two pixels a sample, starting 4 pixels into the track, from the highlighted line down
        assert_eq!(scope_area(area, 0), Rect::new(68, 132, 84, 65));
        // 88 pixels in, from the editor's middle down
        assert_eq!(meter_area(&layout, area, 1), Rect::new(296, 137, 24, 60));
    }

    #[test]
    fn silent_meter_bottom() {
        let (mut editor, state) = (BlockEditor::new(), state());
        let area = Rect::new(0, 77, 640, 120);
        let layout = Layout::new(area, 4);
        let mut fills = Fills::default();
        let mut painter = Painter::new(&mut fills, &state.palette);
        let pattern = state.active_pattern().unwrap().clone();
        editor.render_scopes(&state, &pattern, &layout, area, &mut painter);
        assert!(
            fills.0.contains(&Rect::new(156, 196, 16, 1)),
            "{:?}",
            fills.0
        );
    }

    #[test]
    fn right_drag_makes_a_range() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        let area = Rect::new(0, 77, 640, 120);
        let mut fills = Fills::default();
        editor.render(&state, area, &mut Painter::new(&mut fills, &state.palette));
        // 16px chars, the tracks 9 apart after the line numbers' 4, and line 0 on the middle row
        let at = |track: i32, line: i32| Point::new(64 + 144 * track + 10, 77 + 8 * (7 + line) + 4);
        let right = MouseButton::Right;
        let line_numbers = Event::MouseDown {
            pos: Point::new(10, 133),
            button: right,
        };
        assert!(!editor.handle_event(&mut state, &line_numbers));
        let press = Event::MouseDown {
            pos: at(1, 2),
            button: right,
        };
        assert!(editor.handle_event(&mut state, &press));
        state.right_button_held = true;
        let moved = Event::MouseMove { pos: at(2, 4) };
        assert!(!editor.handle_event(&mut state, &moved));
        let release = Event::MouseUp {
            pos: at(2, 4),
            button: right,
        };
        assert!(editor.handle_event(&mut state, &release));
        let range = state.active_range().unwrap();
        assert_eq!((range.tracks(), range.lines()), (1..3, 2..5));

        let mut fills = Fills::default();
        editor.render(&state, area, &mut Painter::new(&mut fills, &state.palette));
        let first_row = Rect::new(64 + 144, 77 + 8 * 9, 2 * 144, 8);
        assert!(fills.0.contains(&first_row), "{:?}", fills.0);
    }

    #[test]
    fn a_drag_let_go_elsewhere_stops() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        let area = Rect::new(0, 77, 640, 120);
        let mut fills = Fills::default();
        editor.render(&state, area, &mut Painter::new(&mut fills, &state.palette));
        let press = Event::MouseDown {
            pos: Point::new(74, 133),
            button: MouseButton::Right,
        };
        editor.handle_event(&mut state, &press);
        // let go where the editor didn't hear it
        let moved = Event::MouseMove {
            pos: Point::new(400, 180),
        };
        editor.handle_event(&mut state, &moved);
        let range = state.active_range().unwrap();
        assert_eq!((range.tracks(), range.lines()), (0..1, 0..1));
        assert!(!editor.dragging_range);
    }

    // read off OctaMED's 16 track screen, while it played
    #[test]
    fn scopes_and_meters_for_12_and_16_tracks() {
        let area = Rect::new(0, 77, 640, 120);
        for count in [12, 16] {
            let layout = Layout::new(area, count);
            // 4 scopes where they go for 4 tracks, 144 apart
            let scopes: Vec<i32> = (0..4).map(|index| scope_area(area, index).x).collect();
            assert_eq!(scopes, [68, 212, 356, 500], "{count}");
            // a meter in each of the first tracks, 36 apart, 24 wide
            let meters: Vec<Rect> = (0..4)
                .map(|index| meter_area(&layout, area, index))
                .collect();
            let at: Vec<i32> = meters.iter().map(|meter| meter.x).collect();
            assert_eq!(at, [34, 70, 106, 142], "{count}");
            assert!(meters.iter().all(|meter| meter.w == 24), "{count}");
        }
    }

    #[test]
    fn scopes_blend_with_every_track_they_are_over() {
        let layout = Layout::new(Rect::new(0, 77, 640, 120), 16);
        let scope = scope_area(Rect::new(0, 77, 640, 120), 0);
        // 68 to 152 is over the second track through the fourth
        assert_eq!(layout.tracks_under(scope.x, scope.right()), 1..4);
        assert_eq!(layout.tracks_under(0, 10), 0..0);
        let wide = Layout::new(Rect::new(0, 77, 640, 120), 4);
        assert_eq!(wide.tracks_under(68, 152), 0..1);
    }

    // OctaMED's track numbers are Topaz, so the 1 has a flag and no base
    #[test]
    fn track_numbers_are_topaz() {
        let state = state();
        let area = Rect::new(0, 77, 640, 120);
        let pattern = state.active_pattern().unwrap().clone();
        for count in [4, 16] {
            let layout = Layout::new(area, count);
            let mut fills = Fills::default();
            let mut painter = Painter::new(&mut fills, &state.palette);
            BlockEditor::new().render_labels(&pattern, &layout, 0, &mut painter);
            // the last line of track 1's number, where a base would be wider than the stem
            let end = layout.column_x(layout.track_column(1) + TRACK_NUMBER_END);
            let base: Vec<&Rect> = fills
                .0
                .iter()
                .filter(|fill| fill.y == 6 && fill.x >= end - 8 && fill.right() <= end)
                .collect();
            assert_eq!(base.len(), 1, "{count}: {:?}", fills.0);
            assert_eq!(base[0].w, 2, "{count}");
        }
    }

    #[test]
    fn e2_hides_meters() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        state.meters.vu = false;
        let area = Rect::new(0, 77, 640, 120);
        let layout = Layout::new(area, 4);
        let mut fills = Fills::default();
        let mut painter = Painter::new(&mut fills, &state.palette);
        let pattern = state.active_pattern().unwrap().clone();
        editor.render_scopes(&state, &pattern, &layout, area, &mut painter);
        assert!(fills.0.is_empty(), "{:?}", fills.0);
    }

    #[test]
    fn scope_blends_with_text() {
        let mut fills = Fills::default();
        let palette = screen_palette(&OctamedicProject::new().palette());
        let mut painter = Painter::new(&mut fills, &palette);
        let layout = Layout::new(Rect::new(0, 0, 640, 100), 4);
        let ink: Vec<(i32, i32)> = fonts::EDITOR.ink("0", 0).collect();
        let spans: Vec<(i32, i32)> = layout.ink(0, "0", 0).collect();
        blend_ink(&spans, Rect::new(0, 50, 16, 1), &mut painter);
        let expected: Vec<Rect> = ink.iter().map(|&(x, w)| Rect::new(x, 50, w, 1)).collect();
        assert!(!expected.is_empty());
        assert_eq!(fills.0, expected);
    }

    fn press(editor: &mut BlockEditor, state: &mut AppState, key: KeyCode, mods: KeyMods) {
        let event = Event::Key {
            key,
            mods,
            repeat: false,
        };
        assert!(editor.handle_event(state, &event), "{key:?} {mods:?}");
    }

    #[test]
    fn fkeys_jump() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        // the default block has 64 lines
        let keys = [
            (KeyCode::F7, 16),
            (KeyCode::F8, 32),
            (KeyCode::F9, 48),
            (KeyCode::F10, 63),
            (KeyCode::F6, 0),
        ];
        for (key, line) in keys {
            press(&mut editor, &mut state, key, KeyMods::NONE);
            assert_eq!(state.cursor.line, line, "{key:?}");
        }
    }

    #[test]
    fn space_moves_by_the_space_value() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        state.space_value = 4;
        press(&mut editor, &mut state, KeyCode::Down, KeyMods::NONE);
        assert_eq!(state.cursor.line, 1);
        state.space_enabled = true;
        press(&mut editor, &mut state, KeyCode::Down, KeyMods::NONE);
        assert_eq!(state.cursor.line, 4);
        press(&mut editor, &mut state, KeyCode::Down, KeyMods::NONE);
        assert_eq!(state.cursor.line, 8);
        press(&mut editor, &mut state, KeyCode::Up, KeyMods::NONE);
        assert_eq!(state.cursor.line, 4);
        state.cursor.line = 1;
        state.cursor.edit_mode = true;
        editor.handle_event(&mut state, &Event::text('z'));
        assert_eq!(state.cursor.line, 5);
        // never 0, even if it's been set that way
        state.space_value = 0;
        assert_eq!(state.line_step(), 1);
    }

    #[test]
    fn notes_need_edit_mode() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        assert!(editor.handle_event(&mut state, &Event::text('z')));
        assert!(state.is_saved());
        state.cursor.edit_mode = true;
        state.space_value = 2;
        state.space_enabled = true;
        assert!(editor.handle_event(&mut state, &Event::text('z')));
        let cell = *state.active_pattern().unwrap().track(0, 0).unwrap();
        // z is C on the bottom row, octave 1 to start with
        assert_eq!(cell.note.value, 1);
        assert_eq!(state.cursor.line, 2);
        state.cursor.column = 1;
        assert!(!editor.handle_event(&mut state, &Event::text('z')));
    }

    #[test]
    fn digits_go_where_the_cursor_is() {
        let cell = OctamedicPatternTrack::new();
        let typed = |cell, column, key| type_digit(cell, column, key).unwrap();
        let cell = typed(cell, 1, 'v');
        assert_eq!(cell.instrument_id, InstrumentId(31));
        let cell = typed(cell, 2, 'c');
        let cell = typed(cell, 5, '7');
        assert_eq!(
            (cell.command_id, cell.command_value),
            (CommandId(0xC0), 0x07)
        );
        let cell = typed(cell, 3, 'F');
        let cell = typed(cell, 4, '4');
        assert_eq!(
            (cell.command_id, cell.command_value),
            (CommandId(0xCF), 0x47)
        );
        // an instrument without a note is a hold
        assert_eq!(track_text(&cell), "-|- VCF47");
    }

    #[test]
    fn digits_that_dont_fit() {
        let mut cell = OctamedicPatternTrack::new();
        // 0 to 9 and A to V for the instrument
        assert!(type_digit(cell, 1, 'w').is_none());
        // typing replaces a higher instrument
        cell.instrument_id = InstrumentId(40);
        let typed = type_digit(cell, 1, '3').unwrap();
        assert_eq!(typed.instrument_id, InstrumentId(3));
        assert!(type_digit(cell, 2, 'g').is_none());
        assert!(type_digit(cell, 6, '1').is_none());
        assert!(type_digit(cell, 0, '1').is_none());
    }

    #[test]
    fn tab_highlights_the_line() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        state.cursor.line = 3;
        press(&mut editor, &mut state, KeyCode::Tab, KeyMods::NONE);
        assert!(state.active_pattern().unwrap().lines[3].highlighted);
        assert!(!state.is_saved());
        press(&mut editor, &mut state, KeyCode::Tab, KeyMods::NONE);
        assert!(!state.active_pattern().unwrap().lines[3].highlighted);
        assert_eq!(pens::highlight(Pen::BACKGROUND), Pen::SHINE);
        assert_eq!(pens::highlight(pens::PINK), pens::BLUSH);
    }

    #[test]
    fn alt_numbers_type_a_to_f() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        state.cursor.edit_mode = true;
        state.cursor.column = 2;
        press(&mut editor, &mut state, KeyCode::Key3, KeyMods::ALT);
        let cell = *state.active_pattern().unwrap().track(0, 0).unwrap();
        assert_eq!(cell.command_id, CommandId(0xD0));
        // past F there's no digit, and the instrument column doesn't take it
        let alt = |key| Event::Key {
            key,
            mods: KeyMods::ALT,
            repeat: false,
        };
        state.cursor.column = 3;
        assert!(!editor.handle_event(&mut state, &alt(KeyCode::Key7)));
        state.cursor.column = 1;
        assert!(!editor.handle_event(&mut state, &alt(KeyCode::Key1)));
    }

    #[test]
    fn typing_commands_in_edit_mode() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        state.cursor.column = 2;
        assert!(!editor.handle_event(&mut state, &Event::text('9')));
        state.cursor.edit_mode = true;
        assert!(editor.handle_event(&mut state, &Event::text('9')));
        let cell = *state.active_pattern().unwrap().track(0, 0).unwrap();
        assert_eq!(cell.command_id, CommandId(0x90));
        assert_eq!(state.cursor.line, 1);
        assert!(!state.is_saved());
    }

    #[test]
    fn enter_puts_in_a_hold() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        state.set_instrument(5);
        press(&mut editor, &mut state, KeyCode::Return, KeyMods::NONE);
        assert!(state.is_saved());
        state.cursor.edit_mode = true;
        press(&mut editor, &mut state, KeyCode::Return, KeyMods::NONE);
        let cell = *state.active_pattern().unwrap().track(0, 0).unwrap();
        assert_eq!((cell.note.value, cell.instrument_id), (0, InstrumentId(5)));
        assert_eq!(track_text(&cell), "-|- 50000");
        assert_eq!(state.cursor.line, 1);
        // A does it too
        assert!(editor.handle_event(&mut state, &Event::text('A')));
        assert_eq!(state.cursor.line, 2);
        // only in the note column
        state.cursor.column = 2;
        press(&mut editor, &mut state, KeyCode::Return, KeyMods::NONE);
        assert_eq!(state.cursor.line, 2);
    }

    #[test]
    fn typing_an_instrument_alone_makes_a_hold() {
        let cell = type_digit(OctamedicPatternTrack::new(), 1, '3').unwrap();
        assert_eq!(track_text(&cell), "-|- 30000");
        assert_eq!(track_text(&OctamedicPatternTrack::new()), "--- 00000");
    }

    #[test]
    fn play_on_note_starts_block() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        state.play_on_note = true;
        editor.handle_event(&mut state, &Event::text('z'));
        assert_eq!(state.started(), None);
        state.cursor.edit_mode = true;
        editor.handle_event(&mut state, &Event::text('z'));
        assert_eq!(state.started(), Some(PlayStart::Block));
    }

    #[test]
    fn held_keys() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        state.cursor.edit_mode = true;
        let held = Event::Text {
            character: 'z',
            mods: KeyMods::NONE,
            repeat: true,
        };
        // repeats like a new press, like OctaMED
        assert!(editor.handle_event(&mut state, &held));
        assert!(editor.handle_event(&mut state, &held));
        assert_eq!(state.cursor.line, 2);
        let pattern = state.active_pattern().unwrap();
        assert_eq!(pattern.track(1, 0).unwrap().note.value, 1);
        let with_super = Event::Text {
            character: 'z',
            mods: KeyMods::LOGO,
            repeat: false,
        };
        assert!(!editor.handle_event(&mut state, &with_super));
        state.cursor.column = 1;
        assert!(!editor.handle_event(&mut state, &held));
    }

    #[test]
    fn typing_a_chord() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        state.chord_mode = true;
        state.cursor.edit_mode = true;
        let mut type_key = |state: &mut AppState, character, repeat| {
            let event = Event::Text {
                character,
                mods: KeyMods::NONE,
                repeat,
            };
            return editor.handle_event(state, &event);
        };
        assert!(type_key(&mut state, 'q', false));
        assert!(type_key(&mut state, 'q', true));
        assert!(type_key(&mut state, 'e', false));
        state.end_chord();
        let notes = |state: &AppState, line: usize| {
            let tracks = &state.active_pattern().unwrap().lines[line].tracks;
            return tracks
                .iter()
                .map(|cell| cell.note.value)
                .collect::<Vec<_>>();
        };
        let [c, e] = ['q', 'e'].map(|key| state.key_to_note(key).unwrap().value);
        assert_eq!(notes(&state, 0), [c, e, 0, 0]);
        state.cursor = EditCursor {
            edit_mode: true,
            line: 3,
            ..EditCursor::default()
        };
        press(&mut editor, &mut state, KeyCode::Return, KeyMods::SHIFT);
        assert_eq!(notes(&state, 3), [0; 4]);
        let instrument = state.active_instrument;
        let held = &state.active_pattern().unwrap().lines[3].tracks;
        assert!(
            held[..2]
                .iter()
                .all(|cell| cell.instrument_id == instrument)
        );
    }

    #[test]
    fn entering_follows_the_advance() {
        use crate::app::advance::{CommandAdvance, NoteAdvance};
        let (mut editor, mut state) = (BlockEditor::new(), state());
        state.cursor.edit_mode = true;
        state.note_advance = NoteAdvance::TrackRight;
        assert!(editor.handle_event(&mut state, &Event::text('z')));
        assert_eq!((state.cursor.line, state.cursor.track), (0, 1));
        state.cursor.column = 2;
        state.command_advance = Some(CommandAdvance::Right);
        assert!(editor.handle_event(&mut state, &Event::text('1')));
        assert_eq!((state.cursor.track, state.cursor.column), (1, 3));
    }

    #[test]
    fn space_deletes_with_space_del() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        state.cursor.edit_mode = true;
        state.enter_note(0, 0, OctamedicNote { value: 13 });
        assert!(!editor.handle_event(&mut state, &Event::text(' ')));
        state.space_deletes = true;
        assert!(editor.handle_event(&mut state, &Event::text(' ')));
        let pattern = state.active_pattern().unwrap();
        assert_eq!(pattern.lines[0].tracks[0].note.value, 0);
        assert_eq!(state.cursor.line, 1);
        state.cursor.edit_mode = false;
        assert!(!editor.handle_event(&mut state, &Event::text(' ')));
        assert!(!state.space_bar_deletes());
    }

    #[test]
    fn ctrl_c_x_and_v_do_the_range_commands() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        state.enter_note(0, 0, OctamedicNote { value: 13 });
        state.update();
        let note = |state: &AppState, track: usize| {
            state.active_pattern().unwrap().lines[0].tracks[track]
                .note
                .value
        };
        press(&mut editor, &mut state, KeyCode::C, KeyMods::CTRL);
        assert_eq!(
            state.notification.as_deref(),
            Some("Please select range first.")
        );
        state.select_block_range();
        press(&mut editor, &mut state, KeyCode::C, KeyMods::CTRL);
        assert_eq!(state.notification.as_deref(), Some("Copy Range"));
        state.cursor.track = 1;
        press(&mut editor, &mut state, KeyCode::V, KeyMods::CTRL);
        assert_eq!(state.notification.as_deref(), Some("Paste Range"));
        assert_eq!(note(&state, 1), 13);
        press(&mut editor, &mut state, KeyCode::X, KeyMods::CTRL);
        assert_eq!(state.notification.as_deref(), Some("Cut Range"));
        assert_eq!(note(&state, 0), 0);
    }

    #[test]
    fn ctrl_z_and_ctrl_y_undo_and_redo() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        state.enter_note(0, 0, OctamedicNote { value: 13 });
        state.update();
        let note = |state: &AppState| state.active_pattern().unwrap().lines[0].tracks[0].note;
        press(&mut editor, &mut state, KeyCode::Z, KeyMods::CTRL);
        assert_eq!(note(&state).value, 0);
        press(&mut editor, &mut state, KeyCode::Y, KeyMods::CTRL);
        assert_eq!(note(&state).value, 13);
        press(&mut editor, &mut state, KeyCode::Z, KeyMods::CTRL);
        press(
            &mut editor,
            &mut state,
            KeyCode::Z,
            KeyMods::CTRL | KeyMods::SHIFT,
        );
        assert_eq!(note(&state).value, 13);
    }

    #[test]
    fn arrows_wrap() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        press(&mut editor, &mut state, KeyCode::Up, KeyMods::NONE);
        assert_eq!(state.cursor.line, 63);
        press(&mut editor, &mut state, KeyCode::Left, KeyMods::NONE);
        assert_eq!((state.cursor.track, state.cursor.column), (3, 5));
        press(&mut editor, &mut state, KeyCode::Right, KeyMods::ALT);
        assert_eq!((state.cursor.track, state.cursor.column), (0, 5));
    }

    #[test]
    fn note_names() {
        assert_eq!(note_text(0), "---");
        assert_eq!(note_text(1), "C-1");
        assert_eq!(note_text(14), "C#2");
        assert_eq!(note_text(36), "B-3");
    }

    #[test]
    fn instrument_base32() {
        assert_eq!(instrument_text(0), " 0");
        assert_eq!(instrument_text(9), " 9");
        assert_eq!(instrument_text(10), " A");
        assert_eq!(instrument_text(31), " V");
        assert_eq!(instrument_text(32), "10");
        assert_eq!(instrument_text(63), "1V");
    }

    #[test]
    fn cell_width() {
        let cell = OctamedicPatternTrack {
            note: OctamedicNote { value: 14 },
            instrument_id: InstrumentId(1),
            command_id: CommandId(0x0C),
            command_value: 0x20,
        };
        assert_eq!(track_text(&cell), "C#2 10C20");
        assert_eq!(track_text(&OctamedicPatternTrack::new()), "--- 00000");
    }

    fn mouse_down(x: i32, button: MouseButton) -> Event {
        return Event::MouseDown {
            pos: Point::new(x, 100),
            button,
        };
    }

    #[test]
    fn track_under_pointer() {
        let layout = Layout::new(Rect::new(0, 77, 640, 120), 4);
        assert_eq!(layout.track_at(layout.x), None);
        assert_eq!(layout.track_at(layout.track_x(0)), Some(0));
        assert_eq!(layout.track_at(layout.track_x(1) - 1), Some(0));
        assert_eq!(layout.track_at(layout.track_x(3) + 5), Some(3));
        assert_eq!(layout.track_at(layout.track_x(4)), None);
    }

    #[test]
    fn click_toggles_mute() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        editor.area = Rect::new(0, 77, 640, 120);
        editor.clickable.set_area(editor.area);
        let x = Layout::new(editor.area, 4).track_x(2) + 3;
        assert!(editor.handle_event(&mut state, &mouse_down(x, MouseButton::Left)));
        assert!(state.is_track_muted(2));
        assert!(!state.is_track_muted(1));
        editor.handle_event(
            &mut state,
            &Event::MouseUp {
                pos: Point::new(x, 100),
                button: MouseButton::Left,
            },
        );
        editor.handle_event(&mut state, &mouse_down(x, MouseButton::Left));
        assert!(!state.is_track_muted(2));
    }

    #[test]
    fn right_click_left_alone() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        editor.area = Rect::new(0, 77, 640, 120);
        editor.clickable.set_area(editor.area);
        let x = Layout::new(editor.area, 4).track_x(0);
        assert!(!editor.handle_event(&mut state, &mouse_down(x, MouseButton::Right)));
        assert!(!state.is_track_muted(0));
    }

    fn cell_at(state: &AppState, line: usize, track: usize) -> OctamedicPatternTrack {
        return *state.active_pattern().unwrap().track(line, track).unwrap();
    }

    fn filled(note: u8) -> OctamedicPatternTrack {
        return OctamedicPatternTrack {
            note: OctamedicNote { value: note },
            instrument_id: InstrumentId(2),
            command_id: CommandId(0x0C),
            command_value: 0x34,
        };
    }

    // lines 0 to 3 of track 0 hold notes 1 to 4, all with an instrument and a command
    fn filled_state() -> AppState {
        let mut state = state();
        for line in 0..4 {
            state.edit_track(line, 0, |cell| *cell = filled(line as u8 + 1));
        }
        state.cursor.edit_mode = true;
        return state;
    }

    #[test]
    fn del_clears_the_note_or_a_digit() {
        let (mut editor, mut state) = (BlockEditor::new(), filled_state());
        press(&mut editor, &mut state, KeyCode::Delete, KeyMods::NONE);
        let cleared = OctamedicPatternTrack {
            note: OctamedicNote::new(),
            instrument_id: InstrumentId(0),
            ..filled(1)
        };
        assert_eq!(cell_at(&state, 0, 0), cleared);
        assert_eq!(state.cursor.line, 1, "down like entering a note");
        // on the instrument column only the instrument goes
        state.cursor.column = 1;
        press(&mut editor, &mut state, KeyCode::Delete, KeyMods::NONE);
        assert_eq!(cell_at(&state, 1, 0).instrument_id, InstrumentId(0));
        assert_eq!(cell_at(&state, 1, 0).note.value, 2);
        // on the value's low digit only that digit goes
        state.cursor.column = 5;
        press(&mut editor, &mut state, KeyCode::Delete, KeyMods::NONE);
        assert_eq!(cell_at(&state, 2, 0).command_value, 0x30);
        assert_eq!(cell_at(&state, 2, 0).note.value, 3);
        // shift takes the whole cell, whichever column
        press(&mut editor, &mut state, KeyCode::Delete, KeyMods::SHIFT);
        assert_eq!(cell_at(&state, 3, 0), OctamedicPatternTrack::new());
    }

    #[test]
    fn backspace_closes_and_opens_gaps_in_the_track() {
        let (mut editor, mut state) = (BlockEditor::new(), filled_state());
        state.edit_track(2, 1, |cell| *cell = filled(9));
        state.cursor.line = 1;
        press(&mut editor, &mut state, KeyCode::Back, KeyMods::NONE);
        let notes = |state: &AppState| {
            return (0..4)
                .map(|line| cell_at(state, line, 0).note.value)
                .collect::<Vec<_>>();
        };
        assert_eq!(notes(&state), [1, 3, 4, 0]);
        assert_eq!(cell_at(&state, 2, 1), filled(9), "other tracks stay put");
        assert_eq!(state.cursor.line, 1);
        press(&mut editor, &mut state, KeyCode::Back, KeyMods::SHIFT);
        assert_eq!(notes(&state), [1, 0, 3, 4]);
        assert_eq!(state.active_pattern().unwrap().line_count(), 64);
    }

    #[test]
    fn deleting_needs_edit_mode() {
        let (mut editor, mut state) = (BlockEditor::new(), filled_state());
        state.cursor.edit_mode = false;
        for (key, mods) in [
            (KeyCode::Delete, KeyMods::NONE),
            (KeyCode::Delete, KeyMods::SHIFT),
            (KeyCode::Back, KeyMods::NONE),
            (KeyCode::Back, KeyMods::SHIFT),
        ] {
            press(&mut editor, &mut state, key, mods);
        }
        assert_eq!(cell_at(&state, 0, 0), filled(1));
        assert_eq!(state.cursor.line, 0);
    }

    #[test]
    fn alt_backspace_deletes_and_inserts_tracks() {
        let (mut editor, mut state) = (BlockEditor::new(), filled_state());
        state.cursor.edit_mode = false;
        press(
            &mut editor,
            &mut state,
            KeyCode::Back,
            KeyMods::SHIFT | KeyMods::ALT,
        );
        assert_eq!(cell_at(&state, 0, 0), OctamedicPatternTrack::new());
        assert_eq!(cell_at(&state, 0, 1), filled(1));
        press(&mut editor, &mut state, KeyCode::Back, KeyMods::ALT);
        assert_eq!(cell_at(&state, 0, 0), filled(1));
        assert_eq!(state.active_pattern().unwrap().track_count(), 4);
    }

    #[test]
    fn amiga_o_slides_the_volume() {
        let (mut editor, mut state) = (BlockEditor::new(), state());
        for (line, argument) in [(0, 0x60), (4, 0x20)] {
            let cell = &mut state.active_pattern_mut().unwrap().lines[line].tracks[0];
            cell.command_id = CommandId(SET_VOLUME);
            cell.command_value = argument;
        }
        state.cursor.line = 2;
        press(&mut editor, &mut state, KeyCode::O, AMIGA);
        // decimal 60 down to 20 over 4 lines
        let arguments: Vec<u8> = (0..=4)
            .map(|line| cell_at(&state, line, 0).command_value)
            .collect();
        assert_eq!(arguments, [0x60, 0x50, 0x40, 0x30, 0x20]);
    }

    // the ink of `text` in `layout`, one string a line, as `.` and `#` like the font files
    fn picture(layout: &Layout, text: &str) -> Vec<String> {
        return (0..CHAR_HEIGHT as usize)
            .map(|line| {
                let mut row = vec!['.'; layout.glyph_width as usize * text.len()];
                for (start, width) in layout.ink(0, text, line) {
                    (start..start + width).for_each(|x| row[x as usize] = '#');
                }
                return row.into_iter().collect();
            })
            .collect();
    }

    #[test]
    fn the_font_shrinks_with_the_tracks() {
        let area = Rect::new(0, 0, 640, 200);
        for (count, font, cell) in [
            (4, fonts::EDITOR, 16),
            (8, fonts::EDITOR_MEDIUM, 8),
            (12, fonts::EDITOR_SMALL, 4),
            (16, fonts::EDITOR_SMALL, 4),
        ] {
            let layout = Layout::new(area, count);
            assert_eq!((layout.font, layout.glyph_width), (font, cell), "{count}");
            assert_eq!(layout.tracks, count, "{count}");
            let end = layout.track_x(count);
            assert!(end <= area.w, "{count}: {end}");
            assert_eq!(layout.track_at(end - 1), Some(count - 1), "{count}");
            assert_eq!(layout.track_at(layout.track_x(count - 1)), Some(count - 1));
            for column in 0..60 {
                assert_eq!(layout.column_at(layout.column_x(column)), column);
                assert_eq!(layout.column_at(layout.column_x(column + 1) - 1), column);
            }
        }
    }

    // read off OctaMED's 8 track screen
    #[test]
    fn eight_tracks_are_plain_topaz_with_a_short_dash() {
        let layout = Layout::new(Rect::new(0, 0, 640, 200), 8);
        assert_eq!(
            picture(&layout, "0"),
            [
                "..####..", ".##..##.", ".##.###.", ".######.", ".###.##.", ".##..##.", "..####..",
                "........"
            ]
        );
        assert_eq!(picture(&layout, "-")[3], ".######.");
        assert!(layout.ink(0, "---", 3).eq([(1, 6), (9, 6), (17, 6)]));
    }

    // read off OctaMED's 16 track screen
    #[test]
    fn sixteen_tracks_are_the_small_font() {
        let layout = Layout::new(Rect::new(0, 0, 640, 200), 16);
        let rows = |text: &str| picture(&layout, text);
        assert_eq!(
            rows("0"),
            [
                "....", "..#.", ".#.#", ".#.#", ".#.#", ".#.#", "..#.", "...."
            ]
        );
        assert_eq!(
            rows("1"),
            [
                "....", "..#.", ".##.", "..#.", "..#.", "..#.", ".###", "...."
            ]
        );
        assert_eq!(
            rows("2"),
            [
                "....", ".##.", "...#", "...#", "..#.", ".#..", ".###", "...."
            ]
        );
        assert_eq!(
            rows("3"),
            [
                "....", ".##.", "...#", ".##.", "...#", "...#", ".##.", "...."
            ]
        );
        assert_eq!(
            rows("4"),
            [
                "....", ".#.#", ".#.#", ".###", "...#", "...#", "...#", "...."
            ]
        );
        assert_eq!(
            rows("C"),
            [
                "....", "..##", ".#..", ".#..", ".#..", ".#..", "..##", "...."
            ]
        );
        assert_eq!(rows("-")[3], ".###");
        assert!(layout.ink(0, "---", 3).eq([(1, 3), (5, 3), (9, 3)]));
    }

    #[test]
    fn the_small_font_has_everything_a_cell_prints() {
        let font = fonts::EDITOR_SMALL;
        let base32 = "0123456789ABCDEFGHIJKLMNOPQRSTUV";
        for c in base32.chars().chain("WXYZ#-|".chars()) {
            assert!(font.glyph(c).is_some_and(|glyph| glyph.ink() != 0), "{c}");
            assert_eq!(font.advance(c), 4, "{c}");
        }
        assert_eq!(font.advance(' '), 4);
    }

    #[test]
    fn dashes_stay_apart_in_every_track_count() {
        for count in [4, 8, 12, 16] {
            let layout = Layout::new(Rect::new(0, 0, 640, 200), count);
            let dashes: Vec<(i32, i32)> = layout.ink(0, "---", 3).collect();
            assert_eq!(dashes.len(), 3, "{count}: {dashes:?}");
            for pair in dashes.windows(2) {
                assert!(pair[0].0 + pair[0].1 < pair[1].0, "{count}: {dashes:?}");
            }
        }
    }
}
