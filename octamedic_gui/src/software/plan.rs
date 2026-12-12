use std::num::NonZeroU32;

use rustuition::screen::Viewport;

/// softbuffer's pixels are 0x00RRGGBB.
fn pack(pixel: [u8; 3]) -> u32 {
    let [red, green, blue] = pixel.map(u32::from);
    return red << 16 | green << 8 | blue;
}

/// Where each window pixel of the viewport gets its colour from, nearest neighbour. Worked out
/// once per window, viewport or frame size, not every frame.
#[derive(Debug, PartialEq)]
pub(super) struct Scaler {
    window: [usize; 2],
    source: [usize; 2],
    viewport: [f32; 4],
    // the viewport's top left in the window, after rounding and clipping to it
    left: usize,
    top: usize,
    // for each window column and row inside the viewport, the frame's
    columns: Vec<usize>,
    rows: Vec<usize>,
}

impl Scaler {
    pub(super) fn new(viewport: Viewport, source: [usize; 2], window: [usize; 2]) -> Self {
        let Viewport { x, y, w, h } = viewport;
        let (left, columns) = Self::axis(x, w, source[0], window[0]);
        let (top, rows) = Self::axis(y, h, source[1], window[1]);
        return Self {
            window,
            source,
            viewport: [x, y, w, h],
            left,
            top,
            columns,
            rows,
        };
    }

    pub(super) fn fits(&self, viewport: Viewport, source: [usize; 2], window: [usize; 2]) -> bool {
        let Viewport { x, y, w, h } = viewport;
        return self.window == window && self.source == source && self.viewport == [x, y, w, h];
    }

    // the window pixels from `start` that are mostly inside `start..start + length`, and the
    // source pixel under the middle of each
    fn axis(start: f32, length: f32, source: usize, window: usize) -> (usize, Vec<usize>) {
        if source == 0 || !(length > 0.0) {
            return (0, Vec::new());
        }
        let first = start.round().clamp(0.0, window as f32) as usize;
        let end = (start + length).round().clamp(0.0, window as f32) as usize;
        let indices = (first..end)
            .map(|pixel| {
                let across = (pixel as f32 + 0.5 - start) / length;
                return ((across * source as f32) as usize).min(source - 1);
            })
            .collect();
        return (first, indices);
    }

    /// Fills `buffer`, the window's pixels, with black and the frame scaled into the viewport.
    pub(super) fn draw(&self, frame: &[[u8; 3]], buffer: &mut [u32]) {
        buffer.fill(0);
        self.draw_rows(frame, buffer, 0, self.rows.len());
    }

    /// Writes only the `regions` from [`bands`](Self::bands), leaving the rest of `buffer` as it was.
    pub(super) fn draw_regions(
        &self,
        frame: &[[u8; 3]],
        buffer: &mut [u32],
        regions: &[DamageRegion],
    ) {
        for region in regions {
            self.draw_rows(frame, buffer, region.y - self.top, region.height);
        }
    }

    /// The viewport as a region, or none when nothing of it is inside the window.
    fn viewport_region(&self) -> Option<DamageRegion> {
        if self.columns.is_empty() || self.rows.is_empty() {
            return None;
        }
        return Some(DamageRegion {
            x: self.left,
            y: self.top,
            width: self.columns.len(),
            height: self.rows.len(),
        });
    }

    /// The window regions to rewrite when the source rows marked in `changed` differ, with
    /// neighbouring rows merged into one region.
    fn bands(&self, changed: &[bool]) -> Vec<DamageRegion> {
        let mut regions: Vec<DamageRegion> = Vec::new();
        if self.columns.is_empty() {
            return regions;
        }
        for (index, &source_row) in self.rows.iter().enumerate() {
            if !changed.get(source_row).copied().unwrap_or(true) {
                continue;
            }
            let y = self.top + index;
            match regions.last_mut() {
                Some(last) if last.y + last.height == y => last.height += 1,
                _ => regions.push(DamageRegion {
                    x: self.left,
                    y,
                    width: self.columns.len(),
                    height: 1,
                }),
            }
        }
        return regions;
    }

    // `count` viewport rows from `first`
    fn draw_rows(&self, frame: &[[u8; 3]], buffer: &mut [u32], first: usize, count: usize) {
        let width = self.window[0];
        if self.columns.is_empty() || buffer.len() < width * self.window[1] {
            return;
        }
        for index in first..first + count {
            let source_row = self.rows[index];
            let start = (self.top + index) * width + self.left;
            let end = start + self.columns.len();
            if index > 0 && self.rows[index - 1] == source_row {
                // the row above is already right, written now or kept from the last frame
                let (above, here) = buffer.split_at_mut(start);
                let count = self.columns.len();
                here[..count].copy_from_slice(&above[start - width..][..count]);
                continue;
            }
            let row = &frame[source_row * self.source[0]..][..self.source[0]];
            for (target, &column) in buffer[start..end].iter_mut().zip(&self.columns) {
                *target = pack(row[column]);
            }
        }
    }
}

/// A rectangle of window pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DamageRegion {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

impl DamageRegion {
    pub(super) fn damage(&self) -> Option<softbuffer::Rect> {
        return Some(softbuffer::Rect {
            x: u32::try_from(self.x).ok()?,
            y: u32::try_from(self.y).ok()?,
            width: NonZeroU32::new(u32::try_from(self.width).ok()?)?,
            height: NonZeroU32::new(u32::try_from(self.height).ok()?)?,
        });
    }
}

/// Which rows of `current` differ from `previous`, or none when they can't be compared.
pub(super) fn changed_rows(
    current: &[[u8; 3]],
    previous: &[[u8; 3]],
    width: usize,
) -> Option<Vec<bool>> {
    if width == 0 || current.len() != previous.len() {
        return None;
    }
    let rows = current
        .chunks_exact(width)
        .zip(previous.chunks_exact(width));
    return Some(rows.map(|(now, before)| now != before).collect());
}

/// What to do with a painted frame.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PresentPlan {
    /// Nothing changed, so the window already shows it.
    Skip,
    /// Clear and write the whole window, present all of it.
    Full,
    /// Write and present only these regions; the rest of the buffer has to be the last frame.
    Bands(Vec<DamageRegion>),
}

impl PresentPlan {
    /// A buffer that isn't the last one presented has older pixels than the bands assume. softbuffer
    /// calls the last one age 1; the older ones would need the changes of several frames.
    pub(super) fn for_age(self, age: u8) -> PresentPlan {
        return match self {
            PresentPlan::Bands(_) if age != 1 => PresentPlan::Full,
            plan => plan,
        };
    }

    /// How many window rows get written, for the bands.
    pub(super) fn rows(&self) -> u32 {
        return match self {
            PresentPlan::Bands(regions) => regions.iter().map(|region| region.height as u32).sum(),
            _ => 0,
        };
    }
}

/// Whether the window still shows the last painted frame, laid out like the next one.
#[derive(Default)]
pub(super) struct PresentedFrame {
    valid: bool,
}

impl PresentedFrame {
    /// After anything that can leave the window's pixels lost or different: a resize, an expose,
    /// a failed present.
    pub(super) fn forget(&mut self) {
        self.valid = false;
    }

    pub(super) fn remember(&mut self) {
        self.valid = true;
    }

    /// `changed` is the source rows that differ from the last frame, none when that isn't known
    /// (the filters are on). `same_layout` is whether `scaler` is the one the last frame used.
    pub(super) fn plan(
        &self,
        scaler: &Scaler,
        same_layout: bool,
        changed: Option<&[bool]>,
    ) -> PresentPlan {
        if !self.valid || !same_layout {
            return PresentPlan::Full;
        }
        let Some(changed) = changed else {
            return match scaler.viewport_region() {
                Some(viewport) => PresentPlan::Bands(vec![viewport]),
                None => PresentPlan::Full,
            };
        };
        let bands = scaler.bands(changed);
        if bands.is_empty() {
            return PresentPlan::Skip;
        }
        return PresentPlan::Bands(bands);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const WHITE: [u8; 3] = [255, 255, 255];

    fn draw(
        viewport: Viewport,
        source: [usize; 2],
        window: [usize; 2],
        frame: &[[u8; 3]],
    ) -> Vec<u32> {
        let mut buffer = vec![0xdead_beef; window[0] * window[1]];
        Scaler::new(viewport, source, window).draw(frame, &mut buffer);
        return buffer;
    }

    fn view(x: f32, y: f32, w: f32, h: f32) -> Viewport {
        return Viewport { x, y, w, h };
    }

    fn region(y: usize, height: usize, x: usize, width: usize) -> DamageRegion {
        return DamageRegion {
            x,
            y,
            width,
            height,
        };
    }

    fn ready() -> PresentedFrame {
        let mut shown = PresentedFrame::default();
        shown.remember();
        return shown;
    }

    #[test]
    fn unchanged_rows_give_no_bands() {
        let scaler = Scaler::new(view(0.0, 0.0, 4.0, 4.0), [4, 4], [4, 4]);
        assert!(scaler.bands(&[false; 4]).is_empty());
    }

    #[test]
    fn one_changed_row_is_one_band() {
        let scaler = Scaler::new(view(1.0, 1.0, 4.0, 4.0), [4, 4], [6, 6]);
        let bands = scaler.bands(&[false, false, true, false]);
        assert_eq!(bands, vec![region(3, 1, 1, 4)]);
    }

    #[test]
    fn neighbouring_rows_merge_and_gaps_split() {
        let scaler = Scaler::new(view(0.0, 0.0, 3.0, 6.0), [3, 6], [3, 6]);
        let bands = scaler.bands(&[true, true, false, true, false, true]);
        assert_eq!(
            bands,
            vec![region(0, 2, 0, 3), region(3, 1, 0, 3), region(5, 1, 0, 3)]
        );
    }

    #[test]
    fn a_scaled_row_covers_all_its_window_rows() {
        let scaler = Scaler::new(view(0.0, 0.0, 2.0, 6.0), [2, 2], [2, 8]);
        let bands = scaler.bands(&[false, true]);
        assert_eq!(bands, vec![region(3, 3, 0, 2)]);
    }

    #[test]
    fn bands_stop_at_the_window_edge() {
        let scaler = Scaler::new(view(-1.0, 2.0, 6.0, 6.0), [3, 3], [4, 5]);
        let bands = scaler.bands(&[true; 3]);
        assert_eq!(bands, vec![region(2, 3, 0, 4)]);
        let rect = bands[0].damage().unwrap();
        assert_eq!((rect.x, rect.y), (0, 2));
        assert_eq!((rect.width.get(), rect.height.get()), (4, 3));
    }

    #[test]
    fn drawing_bands_only_touches_them() {
        let source = [2, 2];
        let frame = [RED, RED, GREEN, GREEN];
        let scaler = Scaler::new(view(0.0, 0.0, 2.0, 4.0), source, [2, 4]);
        let mut buffer = vec![0xdead_beef; 8];
        let bands = scaler.bands(&[false, true]);
        scaler.draw_regions(&frame, &mut buffer, &bands);
        let green = pack(GREEN);
        assert_eq!(
            buffer,
            [
                0xdead_beef,
                0xdead_beef,
                0xdead_beef,
                0xdead_beef,
                green,
                green,
                green,
                green
            ]
        );
    }

    #[test]
    fn changed_rows_compare_row_by_row() {
        let before = [RED, RED, GREEN, GREEN, BLUE, BLUE];
        let mut after = before;
        after[3] = WHITE;
        assert_eq!(
            changed_rows(&after, &before, 2),
            Some(vec![false, true, false])
        );
        assert_eq!(changed_rows(&before, &before, 2), Some(vec![false; 3]));
        assert_eq!(changed_rows(&before[..4], &before, 2), None);
        assert_eq!(changed_rows(&before, &before, 0), None);
    }

    #[test]
    fn an_unchanged_frame_is_skipped() {
        let scaler = Scaler::new(view(0.0, 0.0, 4.0, 4.0), [4, 4], [4, 4]);
        let plan = ready().plan(&scaler, true, Some(&[false; 4]));
        assert_eq!(plan, PresentPlan::Skip);
    }

    #[test]
    fn nothing_is_skipped_until_something_was_shown() {
        let scaler = Scaler::new(view(0.0, 0.0, 4.0, 4.0), [4, 4], [4, 4]);
        let mut shown = PresentedFrame::default();
        assert_eq!(
            shown.plan(&scaler, true, Some(&[false; 4])),
            PresentPlan::Full
        );
        shown.remember();
        assert_eq!(
            shown.plan(&scaler, true, Some(&[false; 4])),
            PresentPlan::Skip
        );
        // a resize, expose or focus change
        shown.forget();
        assert_eq!(
            shown.plan(&scaler, true, Some(&[false; 4])),
            PresentPlan::Full
        );
    }

    #[test]
    fn a_new_layout_is_never_skipped() {
        let scaler = Scaler::new(view(0.0, 0.0, 4.0, 4.0), [4, 4], [4, 4]);
        assert_eq!(
            ready().plan(&scaler, false, Some(&[false; 4])),
            PresentPlan::Full
        );
    }

    #[test]
    fn filtered_frames_are_never_skipped() {
        let scaler = Scaler::new(view(1.0, 1.0, 4.0, 4.0), [4, 4], [6, 6]);
        let plan = ready().plan(&scaler, true, None);
        assert_eq!(plan, PresentPlan::Bands(vec![region(1, 4, 1, 4)]));
    }

    #[test]
    fn only_the_last_presented_buffer_can_be_patched() {
        let bands = || PresentPlan::Bands(vec![region(0, 1, 0, 1)]);
        assert_eq!(bands().for_age(1), bands());
        assert_eq!(bands().for_age(0), PresentPlan::Full);
        assert_eq!(bands().for_age(2), PresentPlan::Full);
        assert_eq!(PresentPlan::Skip.for_age(0), PresentPlan::Skip);
    }

    #[test]
    fn colours_pack_as_red_green_blue() {
        assert_eq!(pack(RED), 0x00ff_0000);
        assert_eq!(pack(GREEN), 0x0000_ff00);
        assert_eq!(pack(BLUE), 0x0000_00ff);
        assert_eq!(pack([0x12, 0x34, 0x56]), 0x0012_3456);
        assert_eq!(pack([0; 3]), 0);
    }

    #[test]
    fn one_to_one_is_a_copy() {
        let frame = [RED, GREEN, BLUE, WHITE, WHITE, BLUE];
        let buffer = draw(view(0.0, 0.0, 3.0, 2.0), [3, 2], [3, 2], &frame);
        assert_eq!(buffer, frame.map(pack));
    }

    #[test]
    fn double_size_repeats_every_pixel() {
        let frame = [RED, GREEN, BLUE, WHITE];
        let buffer = draw(view(0.0, 0.0, 4.0, 4.0), [2, 2], [4, 4], &frame);
        let [r, g, b, w] = frame.map(pack);
        let expected = [[r, r, g, g], [r, r, g, g], [b, b, w, w], [b, b, w, w]];
        assert_eq!(buffer, expected.concat());
    }

    #[test]
    fn the_bars_around_the_viewport_are_black() {
        let frame = [RED, GREEN];
        let buffer = draw(view(1.0, 1.0, 4.0, 2.0), [2, 1], [6, 4], &frame);
        let [r, g] = frame.map(pack);
        let expected = [
            [0, 0, 0, 0, 0, 0],
            [0, r, r, g, g, 0],
            [0, r, r, g, g, 0],
            [0, 0, 0, 0, 0, 0],
        ];
        assert_eq!(buffer, expected.concat());
    }

    #[test]
    fn a_fractional_scale_picks_the_pixel_under_each_middle() {
        let frame = [RED, GREEN, BLUE];
        let buffer = draw(view(0.0, 0.0, 5.0, 1.0), [3, 1], [5, 1], &frame);
        let [r, g, b] = frame.map(pack);
        assert_eq!(buffer, [r, r, g, b, b]);
        // and across rows
        let tall = [RED, GREEN, BLUE];
        let buffer = draw(view(0.0, 0.0, 1.0, 5.0), [1, 3], [1, 5], &tall);
        assert_eq!(buffer, [r, r, g, b, b]);
    }

    #[test]
    fn a_viewport_off_the_edge_is_cut_off() {
        let frame = [RED, GREEN, BLUE, WHITE];
        let buffer = draw(view(-2.0, 0.0, 8.0, 1.0), [4, 1], [4, 1], &frame);
        let [_, g, b, _] = frame.map(pack);
        assert_eq!(buffer, [g, g, b, b]);
        let buffer = draw(view(2.0, 0.0, 8.0, 1.0), [4, 1], [4, 1], &frame);
        let r = pack(RED);
        assert_eq!(buffer, [0, 0, r, r]);
    }

    #[test]
    fn an_empty_viewport_draws_only_black() {
        let frame = [RED; 4];
        assert_eq!(
            draw(view(0.0, 0.0, 0.0, 0.0), [2, 2], [3, 3], &frame),
            [0; 9]
        );
        assert_eq!(
            draw(view(0.0, 0.0, f32::NAN, 2.0), [2, 2], [3, 3], &frame),
            [0; 9]
        );
        assert_eq!(
            draw(view(5.0, 5.0, 2.0, 2.0), [2, 2], [3, 3], &frame),
            [0; 9]
        );
    }

    #[test]
    fn the_scaler_is_kept_while_nothing_changes() {
        let scaler = Scaler::new(view(0.0, 4.0, 640.0, 512.0), [640, 256], [640, 520]);
        assert!(scaler.fits(view(0.0, 4.0, 640.0, 512.0), [640, 256], [640, 520]));
        assert!(!scaler.fits(view(0.0, 4.0, 640.0, 512.0), [640, 256], [641, 520]));
        assert!(!scaler.fits(view(0.0, 4.0, 640.0, 512.0), [1280, 512], [640, 520]));
        assert!(!scaler.fits(view(0.0, 5.0, 640.0, 512.0), [640, 256], [640, 520]));
    }
}
