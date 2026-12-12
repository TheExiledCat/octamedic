use std::time::{Duration, Instant};

use rustuition::{
    painter::{CHAR_HEIGHT, CHAR_WIDTH, Painter, Pen},
    profiler::{self, FRAME_PHASE_COUNT, FrameOutcome, FramePhase, FrameTimings, Histogram},
    rect::Rect,
};

/// About ten seconds at 60 Hz.
const WINDOW_FRAMES: usize = 600;
/// How often the numbers change, so the overlay's pixels hold still in between and unchanged
/// frames can still be skipped.
const REFRESH: Duration = Duration::from_millis(500);

/// The fractions of the slowest frames for the "1% low" and "0.1% low" lines.
const LOW: f64 = 0.01;
const LOWEST: f64 = 0.001;
const SECOND: Duration = Duration::from_secs(1);

const LINES: usize = 7;
const LINE_CHARS: i32 = 24;
const PADDING: i32 = 4;
const BOX_WIDTH: i32 = LINE_CHARS * CHAR_WIDTH + PADDING * 2;
const BOX_HEIGHT: i32 = LINES as i32 * CHAR_HEIGHT + PADDING;

const EMPTY_FRAME: FrameTimings = FrameTimings {
    interval: Duration::ZERO,
    work: Duration::ZERO,
    phases: [Duration::ZERO; FRAME_PHASE_COUNT],
    outcome: FrameOutcome::Full,
    late: false,
};

/// The last few hundred frames, in a ring that's allocated once.
pub struct RecentFrames {
    frames: Vec<FrameTimings>,
    next: usize,
    len: usize,
    intervals: Histogram,
    work: Histogram,
}

#[derive(Clone, Debug, PartialEq)]
struct WindowStats {
    fps_last_second: f64,
    average_fps: f64,
    low_fps: f64,
    lowest_fps: f64,
    work_average: Duration,
    work_max: Duration,
    biggest_phase: FramePhase,
    biggest_phase_average: Duration,
    skipped: u32,
    damaged: u32,
    late: u32,
}

impl RecentFrames {
    pub fn new() -> Self {
        return Self {
            frames: vec![EMPTY_FRAME; WINDOW_FRAMES],
            next: 0,
            len: 0,
            intervals: Histogram::new(),
            work: Histogram::new(),
        };
    }

    pub fn push(&mut self, frame: &FrameTimings) {
        self.frames[self.next] = *frame;
        self.next = (self.next + 1) % WINDOW_FRAMES;
        self.len = (self.len + 1).min(WINDOW_FRAMES);
    }

    pub fn clear(&mut self) {
        self.next = 0;
        self.len = 0;
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        return self.len;
    }

    // oldest first
    fn frames(&self) -> impl DoubleEndedIterator<Item = &FrameTimings> {
        return oldest_first(&self.frames, self.next, self.len);
    }

    fn stats(&mut self) -> WindowStats {
        self.intervals.clear();
        self.work.clear();
        let mut phases = [Duration::ZERO; FRAME_PHASE_COUNT];
        let (mut skipped, mut damaged, mut late) = (0, 0, 0);
        for frame in oldest_first(&self.frames, self.next, self.len) {
            // the first frame has no frame before it to measure from
            if !frame.interval.is_zero() {
                self.intervals.record(frame.interval);
            }
            self.work.record(frame.work);
            for (total, phase) in phases.iter_mut().zip(frame.phases) {
                *total += phase;
            }
            match frame.outcome {
                FrameOutcome::Skipped => skipped += 1,
                FrameOutcome::Damaged(_) => damaged += 1,
                FrameOutcome::Full => {}
            }
            late += u32::from(frame.late);
        }
        let mut biggest = FramePhase::Update;
        for phase in FramePhase::ALL {
            if phases[phase as usize] > phases[biggest as usize] {
                biggest = phase;
            }
        }
        return WindowStats {
            fps_last_second: self.fps_last_second(),
            average_fps: profiler::average_fps(&self.intervals),
            low_fps: profiler::low_fps(&self.intervals, LOW),
            lowest_fps: profiler::low_fps(&self.intervals, LOWEST),
            work_average: profiler::mean(&self.work),
            work_max: self.work.max(),
            biggest_phase: biggest,
            biggest_phase_average: phases[biggest as usize] / self.len.max(1) as u32,
            skipped,
            damaged,
            late,
        };
    }

    fn fps_last_second(&self) -> f64 {
        let (mut frames, mut time) = (0u32, Duration::ZERO);
        for frame in self
            .frames()
            .rev()
            .filter(|frame| !frame.interval.is_zero())
        {
            frames += 1;
            time += frame.interval;
            if time >= SECOND {
                break;
            }
        }
        if time.is_zero() {
            return 0.0;
        }
        return frames as f64 / time.as_secs_f64();
    }
}

fn oldest_first(
    frames: &[FrameTimings],
    next: usize,
    len: usize,
) -> impl DoubleEndedIterator<Item = &FrameTimings> {
    let start = (next + WINDOW_FRAMES - len) % WINDOW_FRAMES;
    return (0..len).map(move |at| &frames[(start + at) % WINDOW_FRAMES]);
}

pub struct OverlayInfo<'a> {
    pub renderer: &'a str,
    /// Physical pixels.
    pub window: (u32, u32),
    pub target_fps: u32,
}

fn lines(info: &OverlayInfo, stats: &WindowStats) -> [String; LINES] {
    let milliseconds = |time: Duration| time.as_secs_f64() * 1000.0;
    return [
        format!("{} {}x{}", info.renderer, info.window.0, info.window.1),
        format!("fps {:.1} of {}", stats.fps_last_second, info.target_fps),
        format!("10s avg {:.1}", stats.average_fps),
        format!("{}% low {:.1}", LOW * 100.0, stats.low_fps),
        format!("{}% low {:.1}", LOWEST * 100.0, stats.lowest_fps),
        format!(
            "work {:.1}/{:.1}ms {} {:.1}",
            milliseconds(stats.work_average),
            milliseconds(stats.work_max),
            stats.biggest_phase.name(),
            milliseconds(stats.biggest_phase_average),
        ),
        format!(
            "skip {} dmg {} late {}",
            stats.skipped, stats.damaged, stats.late
        ),
    ];
}

/// The box at the bottom right of `area`, over the graphs and the info line, which is the least
/// that's needed on screen.
fn box_rect(area: Rect) -> Rect {
    let width = BOX_WIDTH.min(area.w);
    let height = BOX_HEIGHT.min(area.h);
    return Rect::new(area.right() - width, area.bottom() - height, width, height);
}

#[derive(Default)]
pub struct ProfileOverlay {
    lines: Vec<String>,
    refreshed: Option<Instant>,
}

impl ProfileOverlay {
    /// Forgets the numbers, so the next refresh is at once.
    pub fn reset(&mut self) {
        self.lines.clear();
        self.refreshed = None;
    }

    /// New numbers if `REFRESH` has gone by since the last. True when it did.
    pub fn refresh(&mut self, now: Instant, info: &OverlayInfo, window: &mut RecentFrames) -> bool {
        let due = self
            .refreshed
            .is_none_or(|at| now.saturating_duration_since(at) >= REFRESH);
        if !due {
            return false;
        }
        self.refreshed = Some(now);
        self.lines = lines(info, &window.stats()).into();
        return true;
    }

    pub fn render(&self, area: Rect, painter: &mut Painter) {
        let rect = box_rect(area);
        painter.clipped(rect, |painter| {
            painter.fill(rect, Pen::BACKGROUND);
            painter.outline(rect, Pen::SHINE);
            for (row, line) in self.lines.iter().enumerate() {
                let y = rect.y + PADDING / 2 + row as i32 * CHAR_HEIGHT;
                painter.text(rect.x + PADDING, y, line, Pen::SHINE);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use octamedic_core::{data::project::OctamedicProject, engine::handle::EngineHandle};
    use rustuition::target::{Framebuffer, Rgba};

    use super::*;
    use crate::app::state::AppState;

    fn frame(interval_ms: u64, work_ms: u64, outcome: FrameOutcome, late: bool) -> FrameTimings {
        let mut phases = [Duration::ZERO; FRAME_PHASE_COUNT];
        phases[FramePhase::Paint as usize] = Duration::from_millis(work_ms);
        return FrameTimings {
            interval: Duration::from_millis(interval_ms),
            work: Duration::from_millis(work_ms),
            phases,
            outcome,
            late,
        };
    }

    fn steady(frames: usize) -> RecentFrames {
        let mut window = RecentFrames::new();
        for _ in 0..frames {
            window.push(&frame(20, 2, FrameOutcome::Full, false));
        }
        return window;
    }

    #[test]
    fn a_steady_window_has_equal_numbers() {
        let stats = steady(100).stats();
        assert!((stats.fps_last_second - 50.0).abs() < 0.01);
        assert!((stats.average_fps - 50.0).abs() < 0.01);
        assert!((stats.low_fps - 50.0).abs() < 0.01);
        assert!((stats.lowest_fps - 50.0).abs() < 0.01);
        assert_eq!(stats.work_average, Duration::from_millis(2));
        assert_eq!(stats.biggest_phase, FramePhase::Paint);
        assert_eq!(stats.biggest_phase_average, Duration::from_millis(2));
    }

    #[test]
    fn one_slow_frame_pulls_the_lows_down_but_not_the_average() {
        let mut window = steady(99);
        window.push(&frame(100, 40, FrameOutcome::Full, true));
        let stats = window.stats();
        assert!((stats.low_fps - 10.0).abs() < 0.1);
        assert!((stats.lowest_fps - 10.0).abs() < 0.1);
        assert!(stats.average_fps > 45.0);
        assert_eq!(stats.work_max, Duration::from_millis(40));
        assert_eq!(stats.late, 1);
    }

    #[test]
    fn the_window_only_keeps_the_newest_frames() {
        let mut window = RecentFrames::new();
        for _ in 0..WINDOW_FRAMES {
            window.push(&frame(100, 5, FrameOutcome::Skipped, true));
        }
        for _ in 0..WINDOW_FRAMES {
            window.push(&frame(20, 2, FrameOutcome::Damaged(8), false));
        }
        assert_eq!(window.len(), WINDOW_FRAMES);
        let stats = window.stats();
        assert_eq!((stats.skipped, stats.late), (0, 0));
        assert_eq!(stats.damaged, WINDOW_FRAMES as u32);
        assert!((stats.average_fps - 50.0).abs() < 0.01);
    }

    #[test]
    fn the_last_second_is_just_that() {
        let mut window = steady(300);
        for _ in 0..25 {
            window.push(&frame(40, 2, FrameOutcome::Full, false));
        }
        // the 25 slow frames make exactly one second
        assert!((window.stats().fps_last_second - 25.0).abs() < 0.01);
    }

    #[test]
    fn an_empty_window_is_all_zero() {
        let stats = RecentFrames::new().stats();
        assert_eq!(stats.fps_last_second, 0.0);
        assert_eq!(stats.average_fps, 0.0);
        assert_eq!(stats.work_max, Duration::ZERO);
    }

    #[test]
    fn the_text_for_fixed_numbers() {
        let stats = WindowStats {
            fps_last_second: 49.96,
            average_fps: 50.0,
            low_fps: 41.234,
            lowest_fps: 12.0,
            work_average: Duration::from_micros(1_260),
            work_max: Duration::from_micros(8_900),
            biggest_phase: FramePhase::Scale,
            biggest_phase_average: Duration::from_micros(700),
            skipped: 301,
            damaged: 12,
            late: 3,
        };
        let info = OverlayInfo {
            renderer: "software",
            window: (1280, 1024),
            target_fps: 50,
        };
        assert_eq!(
            lines(&info, &stats),
            [
                "software 1280x1024",
                "fps 50.0 of 50",
                "10s avg 50.0",
                "1% low 41.2",
                "0.1% low 12.0",
                "work 1.3/8.9ms scale 0.7",
                "skip 301 dmg 12 late 3",
            ]
        );
    }

    #[test]
    fn the_numbers_only_change_every_half_second() {
        let info = OverlayInfo {
            renderer: "software",
            window: (640, 256),
            target_fps: 50,
        };
        let mut window = steady(10);
        let mut overlay = ProfileOverlay::default();
        let start = Instant::now();
        assert!(overlay.refresh(start, &info, &mut window));
        let first = overlay.lines.clone();
        window.push(&frame(500, 2, FrameOutcome::Full, true));
        assert!(!overlay.refresh(start + Duration::from_millis(499), &info, &mut window));
        assert_eq!(overlay.lines, first);
        assert!(overlay.refresh(start + Duration::from_millis(500), &info, &mut window));
        assert_ne!(overlay.lines, first);
        overlay.reset();
        assert!(overlay.refresh(start + Duration::from_millis(501), &info, &mut window));
    }

    #[test]
    fn the_box_stays_in_the_corner() {
        let area = Rect::new(0, 0, 640, 256);
        let rect = box_rect(area);
        assert_eq!((rect.right(), rect.bottom()), (640, 256));
        assert!(rect.w < area.w && rect.h < area.h);
        let tiny = Rect::new(0, 0, 40, 20);
        assert_eq!(box_rect(tiny), tiny);
    }

    #[test]
    fn painting_stays_inside_the_box() {
        let area = Rect::new(0, 0, 640, 256);
        let palette = AppState::new(OctamedicProject::new(), EngineHandle::disconnected()).palette;
        let backdrop = Rgba::rgb(10, 20, 30);
        let mut without = Framebuffer::new(640, 256);
        without.clear(backdrop);
        let mut with = Framebuffer::new(640, 256);
        with.clear(backdrop);

        let info = OverlayInfo {
            renderer: "software",
            window: (1280, 1024),
            target_fps: 50,
        };
        let mut overlay = ProfileOverlay::default();
        overlay.refresh(Instant::now(), &info, &mut steady(50));
        overlay.render(area, &mut Painter::new(&mut with, &palette));

        let rect = box_rect(area);
        let mut changed_inside = false;
        for y in 0..256 {
            for x in 0..640 {
                let differs = with.pixel(x, y) != without.pixel(x, y);
                let inside = x >= rect.x && x < rect.right() && y >= rect.y && y < rect.bottom();
                assert!(inside || !differs, "pixel {x},{y} changed outside the box");
                changed_inside |= differs && inside;
            }
        }
        assert!(changed_inside);
    }
}
