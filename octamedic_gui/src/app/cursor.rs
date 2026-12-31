// the note, the instrument's right digit (its left one can't be typed, so the cursor skips it),
// then two digits each for the command and value
pub const TRACK_COLUMNS: usize = 6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditCursor {
    pub edit_mode: bool,
    pub line: usize,
    pub track: usize,
    pub column: usize,
}

impl EditCursor {
    pub fn move_lines(&mut self, delta: isize, lines: usize) {
        if lines > 0 {
            self.line = wrap(self.line, delta, lines);
        }
    }

    pub fn snap_lines(&mut self, down: bool, step: usize, lines: usize) {
        if lines == 0 {
            return;
        }
        let step = step.max(1);
        let last = (lines - 1) / step * step;
        self.line = if down {
            let next = (self.line / step + 1) * step;
            if next >= lines { 0 } else { next }
        } else if self.line % step == 0 {
            if self.line == 0 {
                last
            } else {
                self.line - step
            }
        } else {
            self.line / step * step
        };
    }

    pub fn set_line(&mut self, line: usize, lines: usize) {
        self.line = line.min(lines.saturating_sub(1));
    }

    pub fn move_columns(&mut self, delta: isize, tracks: usize) {
        if tracks == 0 {
            return;
        }
        let position = self.track * TRACK_COLUMNS + self.column;
        let position = wrap(position, delta, tracks * TRACK_COLUMNS);
        self.track = position / TRACK_COLUMNS;
        self.column = position % TRACK_COLUMNS;
    }

    pub fn move_tracks(&mut self, delta: isize, tracks: usize) {
        if tracks > 0 {
            self.track = wrap(self.track, delta, tracks);
            self.column = 0;
        }
    }

    pub fn clamp(&mut self, lines: usize, tracks: usize) {
        self.line = self.line.min(lines.saturating_sub(1));
        self.track = self.track.min(tracks.saturating_sub(1));
    }
}

fn wrap(value: usize, delta: isize, count: usize) -> usize {
    return (value as isize + delta).rem_euclid(count as isize) as usize;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: usize, track: usize, column: usize) -> EditCursor {
        return EditCursor {
            line,
            track,
            column,
            edit_mode: false,
        };
    }

    #[test]
    fn snapping_goes_to_the_next_multiple() {
        let mut cursor = at(5, 0, 0);
        cursor.snap_lines(true, 4, 64);
        assert_eq!(cursor.line, 8);
        cursor.snap_lines(true, 4, 64);
        assert_eq!(cursor.line, 12);
        cursor.snap_lines(false, 4, 64);
        assert_eq!(cursor.line, 8);
        cursor.line = 5;
        cursor.snap_lines(false, 4, 64);
        assert_eq!(cursor.line, 4);
    }

    #[test]
    fn snapping_wraps_at_the_ends() {
        let mut cursor = at(0, 0, 0);
        cursor.snap_lines(false, 4, 10);
        assert_eq!(cursor.line, 8);
        cursor.snap_lines(true, 4, 10);
        assert_eq!(cursor.line, 0);
        cursor.snap_lines(true, 0, 10);
        assert_eq!(cursor.line, 1);
    }

    #[test]
    fn lines_wrap() {
        let mut cursor = at(0, 0, 0);
        cursor.move_lines(-1, 64);
        assert_eq!(cursor.line, 63);
        cursor.move_lines(1, 64);
        assert_eq!(cursor.line, 0);
    }

    #[test]
    fn columns_wrap() {
        let mut cursor = at(0, 0, TRACK_COLUMNS - 1);
        cursor.move_columns(1, 4);
        assert_eq!(cursor, at(0, 1, 0));
        cursor = at(0, 0, 0);
        cursor.move_columns(-1, 4);
        assert_eq!(cursor, at(0, 3, TRACK_COLUMNS - 1));
    }

    #[test]
    fn tracks_go_to_the_note_column() {
        let mut cursor = at(0, 3, 2);
        cursor.move_tracks(1, 4);
        assert_eq!(cursor, at(0, 0, 0));
    }

    #[test]
    fn line_past_end() {
        let mut cursor = at(0, 0, 0);
        cursor.set_line(100, 64);
        assert_eq!(cursor.line, 63);
    }

    #[test]
    fn empty_block() {
        let mut cursor = at(3, 1, 2);
        cursor.move_lines(1, 0);
        cursor.move_columns(1, 0);
        cursor.move_tracks(1, 0);
        assert_eq!(cursor, at(3, 1, 2));
    }
}
