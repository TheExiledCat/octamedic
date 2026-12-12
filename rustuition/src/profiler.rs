//! Frame timing statistics in fixed memory, grouped into segments (window size, renderer and so
//! on), and a plain-text report of them. Times are measured by the caller and passed in.

use std::{
    fmt::Write,
    time::{Duration, Instant},
};

/// Histograms have 10 µs buckets up to 100 ms and an overflow bucket after that, about 40 KB each.
const BUCKET_NANOS: u64 = 10_000;
const BUCKET_COUNT: usize = 10_000;
/// Frames in the first second after a segment starts aren't counted in the statistics.
const WARM_UP: Duration = Duration::from_secs(1);
pub const FRAME_PHASE_COUNT: usize = 5;

#[derive(Clone)]
pub struct Histogram {
    // the last one is the overflow bucket, 100 ms and up
    buckets: Vec<u32>,
    count: u64,
    sum: u64,
    overflow_sum: u64,
    min: u64,
    max: u64,
}

impl Histogram {
    pub fn new() -> Self {
        return Self {
            buckets: vec![0; BUCKET_COUNT + 1],
            count: 0,
            sum: 0,
            overflow_sum: 0,
            min: u64::MAX,
            max: 0,
        };
    }

    pub fn record(&mut self, value: Duration) {
        let nanos = value.as_nanos().min(u64::MAX as u128) as u64;
        let index = ((nanos / BUCKET_NANOS) as usize).min(BUCKET_COUNT);
        self.buckets[index] = self.buckets[index].saturating_add(1);
        if index == BUCKET_COUNT {
            self.overflow_sum = self.overflow_sum.saturating_add(nanos);
        }
        self.count += 1;
        self.sum = self.sum.saturating_add(nanos);
        self.min = self.min.min(nanos);
        self.max = self.max.max(nanos);
    }

    /// Empties it, keeping the memory.
    pub fn clear(&mut self) {
        self.buckets.fill(0);
        self.count = 0;
        self.sum = 0;
        self.overflow_sum = 0;
        self.min = u64::MAX;
        self.max = 0;
    }

    pub fn count(&self) -> u64 {
        return self.count;
    }

    /// Zero when empty.
    pub fn min(&self) -> Duration {
        if self.count == 0 {
            return Duration::ZERO;
        }
        return Duration::from_nanos(self.min);
    }

    pub fn max(&self) -> Duration {
        return Duration::from_nanos(self.max);
    }

    /// A value standing for everything in a bucket: its lower edge, kept inside what was really
    /// seen, so values that are whole multiples of 10 µs come back exactly.
    fn bucket_value(&self, index: usize) -> u64 {
        if index >= BUCKET_COUNT {
            return self.max;
        }
        return (index as u64 * BUCKET_NANOS).clamp(self.min, self.max);
    }
}

pub fn mean(histogram: &Histogram) -> Duration {
    if histogram.count == 0 {
        return Duration::ZERO;
    }
    return Duration::from_nanos(histogram.sum / histogram.count);
}

/// The value at `fraction` (0.5 is the median) of the sorted values, to within one bucket. Values
/// in the overflow bucket come back as the maximum.
pub fn percentile(histogram: &Histogram, fraction: f64) -> Duration {
    if histogram.count == 0 {
        return Duration::ZERO;
    }
    let rank = ((histogram.count as f64 * fraction).ceil() as u64).clamp(1, histogram.count);
    let mut seen = 0u64;
    for (index, &in_bucket) in histogram.buckets.iter().enumerate() {
        seen += in_bucket as u64;
        if seen >= rank {
            return Duration::from_nanos(histogram.bucket_value(index));
        }
    }
    return histogram.max();
}

/// Frames per second for a frame interval, zero for an interval of zero.
pub fn fps(interval: Duration) -> f64 {
    if interval.is_zero() {
        return 0.0;
    }
    return 1.0 / interval.as_secs_f64();
}

/// Frames divided by the time they took.
pub fn average_fps(intervals: &Histogram) -> f64 {
    if intervals.sum == 0 {
        return 0.0;
    }
    return intervals.count as f64 / Duration::from_nanos(intervals.sum).as_secs_f64();
}

/// The average FPS over the slowest `fraction` of the frames (0.01 for the "1% low", at least one
/// frame): how many frames that is, divided by the time they took. Times inside a bucket are
/// approximated to the 10 µs of the bucket, and the overflow bucket is exact.
pub fn low_fps(intervals: &Histogram, fraction: f64) -> f64 {
    if intervals.count == 0 {
        return 0.0;
    }
    let wanted = ((intervals.count as f64 * fraction).ceil() as u64).clamp(1, intervals.count);
    let mut left = wanted;
    let mut nanos = 0u64;
    for index in (0..=BUCKET_COUNT).rev() {
        let in_bucket = intervals.buckets[index] as u64;
        if in_bucket == 0 {
            continue;
        }
        let taken = in_bucket.min(left);
        if index == BUCKET_COUNT {
            // the exact times are only known as a sum, so a partial take gets its share of it
            nanos += (intervals.overflow_sum as f64 * taken as f64 / in_bucket as f64) as u64;
        } else {
            nanos += taken * intervals.bucket_value(index);
        }
        left -= taken;
        if left == 0 {
            break;
        }
    }
    if nanos == 0 {
        return 0.0;
    }
    return wanted as f64 / Duration::from_nanos(nanos).as_secs_f64();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FramePhase {
    Update,
    Paint,
    Filters,
    Scale,
    Present,
}

impl FramePhase {
    pub const ALL: [FramePhase; FRAME_PHASE_COUNT] = [
        FramePhase::Update,
        FramePhase::Paint,
        FramePhase::Filters,
        FramePhase::Scale,
        FramePhase::Present,
    ];

    pub fn name(self) -> &'static str {
        return match self {
            FramePhase::Update => "update",
            FramePhase::Paint => "paint",
            FramePhase::Filters => "filters",
            FramePhase::Scale => "scale",
            FramePhase::Present => "present",
        };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameOutcome {
    Full,
    /// How many window rows were presented.
    Damaged(u32),
    Skipped,
}

/// One frame as the runner measured it. Phases a runner doesn't have stay zero.
#[derive(Clone, Copy, Debug)]
pub struct FrameTimings {
    /// From the previous frame's start to this one's.
    pub interval: Duration,
    pub work: Duration,
    /// Indexed by `FramePhase as usize`.
    pub phases: [Duration; FRAME_PHASE_COUNT],
    pub outcome: FrameOutcome,
    /// The work took longer than the frame period.
    pub late: bool,
}

/// What a segment is made of. Frames with equal keys share a segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmentKey {
    /// Window size in physical pixels.
    pub window: (u32, u32),
    pub video: String,
    pub renderer: String,
    pub filters: String,
    pub overlay: bool,
}

impl SegmentKey {
    fn title(&self) -> String {
        let mut title = format!(
            "{}x{}, {}, {}, filters: {}",
            self.window.0, self.window.1, self.video, self.renderer, self.filters
        );
        if self.overlay {
            title.push_str(", overlay shown");
        }
        return title;
    }
}

/// Everything measured for the whole session or one segment.
#[derive(Clone)]
pub struct SegmentStats {
    pub interval: Histogram,
    pub work: Histogram,
    pub phases: [Histogram; FRAME_PHASE_COUNT],
    pub full: u64,
    pub damaged: u64,
    pub damaged_rows: u64,
    pub skipped: u64,
    pub late: u64,
}

impl SegmentStats {
    fn new() -> Self {
        return Self {
            interval: Histogram::new(),
            work: Histogram::new(),
            phases: std::array::from_fn(|_| Histogram::new()),
            full: 0,
            damaged: 0,
            damaged_rows: 0,
            skipped: 0,
            late: 0,
        };
    }

    fn record(&mut self, frame: &FrameTimings) {
        self.interval.record(frame.interval);
        self.work.record(frame.work);
        for (histogram, &time) in self.phases.iter_mut().zip(&frame.phases) {
            histogram.record(time);
        }
        match frame.outcome {
            FrameOutcome::Full => self.full += 1,
            FrameOutcome::Damaged(rows) => {
                self.damaged += 1;
                self.damaged_rows += rows as u64;
            }
            FrameOutcome::Skipped => self.skipped += 1,
        }
        if frame.late {
            self.late += 1;
        }
    }

    /// Frames in the statistics, warm-up not included.
    pub fn frames(&self) -> u64 {
        return self.full + self.damaged + self.skipped;
    }
}

struct Segment {
    key: SegmentKey,
    /// Only there once the warm-up is over, so that sizes passed through while dragging a window
    /// edge don't each cost a set of histograms.
    stats: Option<SegmentStats>,
    /// All frame intervals, warm-up included.
    elapsed: Duration,
    warm_up_frames: u64,
    warm_up_left: Duration,
}

impl Segment {
    fn new(key: SegmentKey) -> Self {
        return Self {
            key,
            stats: None,
            elapsed: Duration::ZERO,
            warm_up_frames: 0,
            warm_up_left: WARM_UP,
        };
    }
}

pub struct Profiler {
    total: SegmentStats,
    total_elapsed: Duration,
    total_warm_up: u64,
    segments: Vec<Segment>,
    current: usize,
}

impl Profiler {
    pub fn new(key: SegmentKey) -> Self {
        return Self {
            total: SegmentStats::new(),
            total_elapsed: Duration::ZERO,
            total_warm_up: 0,
            segments: vec![Segment::new(key)],
            current: 0,
        };
    }

    /// Call when any part of the key may have changed. The same key as now does nothing, one seen
    /// before continues that segment, and either way a change starts a new warm-up.
    pub fn set_segment(&mut self, key: SegmentKey) {
        if self.segments[self.current].key == key {
            return;
        }
        self.current = match self.segments.iter().position(|segment| segment.key == key) {
            Some(index) => index,
            None => {
                self.segments.push(Segment::new(key));
                self.segments.len() - 1
            }
        };
        self.segments[self.current].warm_up_left = WARM_UP;
    }

    /// Allocates the segment's histograms on the first frame after its warm-up, and not otherwise.
    pub fn record(&mut self, frame: &FrameTimings) {
        let segment = &mut self.segments[self.current];
        segment.elapsed += frame.interval;
        self.total_elapsed += frame.interval;
        if !segment.warm_up_left.is_zero() {
            segment.warm_up_left = segment.warm_up_left.saturating_sub(frame.interval);
            segment.warm_up_frames += 1;
            self.total_warm_up += 1;
            return;
        }
        segment
            .stats
            .get_or_insert_with(SegmentStats::new)
            .record(frame);
        self.total.record(frame);
    }

    #[cfg(test)]
    fn total(&self) -> &SegmentStats {
        return &self.total;
    }

    /// The segments that got past their warm-up, in the order they were first used.
    #[cfg(test)]
    fn reported(&self) -> Vec<(&SegmentKey, &SegmentStats)> {
        return self
            .segments
            .iter()
            .filter_map(|segment| segment.stats.as_ref().map(|stats| (&segment.key, stats)))
            .collect();
    }

    pub fn report(&self, header: &ReportHeader) -> String {
        let mut text = String::new();
        let _ = writeln!(text, "OctaMEDIC profile");
        let _ = writeln!(text, "App version:    {}", header.app_version);
        let _ = writeln!(
            text,
            "Date:           {} (session length {})",
            header.date,
            clock(header.session_length)
        );
        let _ = writeln!(text, "OS:             {}", header.os);
        let _ = writeln!(text, "Renderer:       {}", header.renderer);
        let _ = writeln!(text);
        write_section(
            &mut text,
            &format!("Total ({})", clock(self.total_elapsed)),
            &self.total,
            self.total_warm_up,
        );
        for segment in &self.segments {
            if let Some(stats) = &segment.stats {
                let title = format!("{} ({})", segment.key.title(), clock(segment.elapsed));
                write_section(&mut text, &title, stats, segment.warm_up_frames);
            }
        }
        let _ = writeln!(text);
        let _ = writeln!(
            text,
            "Notes: the first second after a start or change isn't counted (warm-up)."
        );
        let _ = writeln!(
            text,
            "Low FPS is the average FPS over the slowest 1% (0.1%) of frames: their count divided by their time."
        );
        let _ = writeln!(
            text,
            "Percentiles are accurate to 10 µs. Present is CPU time only, GPU time isn't included."
        );
        return text;
    }
}

/// What the report says about the session as a whole, all supplied by the caller.
pub struct ReportHeader {
    pub app_version: String,
    pub date: String,
    pub session_length: Duration,
    pub os: String,
    pub renderer: String,
}

/// Times `Instant` based phases: each [`lap`](Stopwatch::lap) is the time since the last one.
pub struct Stopwatch {
    last: Instant,
}

impl Stopwatch {
    pub fn start() -> Self {
        return Self {
            last: Instant::now(),
        };
    }

    pub fn lap(&mut self) -> Duration {
        let now = Instant::now();
        let lap = now.duration_since(self.last);
        self.last = now;
        return lap;
    }
}

fn clock(duration: Duration) -> String {
    let seconds = duration.as_secs();
    return format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    );
}

/// 126845 as "126 845".
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            text.push(' ');
        }
        text.push(digit);
    }
    return text;
}

fn ms(duration: Duration) -> String {
    return format!("{:>6.2} ms", duration.as_secs_f64() * 1000.0);
}

fn timing_line(histogram: &Histogram) -> String {
    return format!(
        "average {}, median {}, 99% {}, max {}",
        ms(mean(histogram)),
        ms(percentile(histogram, 0.5)),
        ms(percentile(histogram, 0.99)),
        ms(histogram.max())
    );
}

fn write_section(text: &mut String, title: &str, stats: &SegmentStats, warm_up: u64) {
    let _ = writeln!(text, "== {title} ==");
    let frames = stats.frames();
    let mut counts = format!(
        "{} (presented {}, damaged {}",
        grouped(frames),
        grouped(stats.full),
        grouped(stats.damaged)
    );
    if stats.damaged > 0 {
        let _ = write!(
            counts,
            ", average {} rows",
            stats.damaged_rows / stats.damaged
        );
    }
    let _ = write!(
        counts,
        ", skipped {}, warm-up {})",
        grouped(stats.skipped),
        grouped(warm_up)
    );
    let _ = writeln!(text, "Frames:         {counts}");
    if frames == 0 {
        let _ = writeln!(text, "No frames outside warm-up.");
        let _ = writeln!(text);
        return;
    }
    let _ = writeln!(
        text,
        "Late frames:    {} ({:.2}%)",
        grouped(stats.late),
        stats.late as f64 * 100.0 / frames as f64
    );
    let intervals = &stats.interval;
    let _ = writeln!(
        text,
        "FPS:            average {:.1}, 1% low {:.1}, 0.1% low {:.1}, highest {:.1}, lowest {:.1}",
        average_fps(intervals),
        low_fps(intervals, 0.01),
        low_fps(intervals, 0.001),
        fps(intervals.min()),
        fps(intervals.max())
    );
    let _ = writeln!(
        text,
        "FrameTimings interval: median {}, 99% {}, 99.9% {}",
        ms(percentile(intervals, 0.5)).trim_start(),
        ms(percentile(intervals, 0.99)).trim_start(),
        ms(percentile(intervals, 0.999)).trim_start()
    );
    let _ = writeln!(text, "Work time:      {}", timing_line(&stats.work));
    for phase in FramePhase::ALL {
        let _ = writeln!(
            text,
            "  {:<13} {}",
            phase.name(),
            timing_line(&stats.phases[phase as usize])
        );
    }
    let _ = writeln!(text);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn micros(value: u64) -> Duration {
        return Duration::from_micros(value);
    }

    fn millis(value: u64) -> Duration {
        return Duration::from_millis(value);
    }

    fn filled(values: &[(Duration, u32)]) -> Histogram {
        let mut histogram = Histogram::new();
        for &(value, times) in values {
            for _ in 0..times {
                histogram.record(value);
            }
        }
        return histogram;
    }

    fn close(left: f64, right: f64) -> bool {
        return (left - right).abs() < 0.01;
    }

    #[test]
    fn all_equal_frames() {
        let histogram = filled(&[(millis(20), 1000)]);
        assert_eq!(percentile(&histogram, 0.5), millis(20));
        assert_eq!(percentile(&histogram, 0.999), millis(20));
        assert!(close(average_fps(&histogram), 50.0));
        assert!(close(low_fps(&histogram, 0.01), 50.0));
        assert!(close(low_fps(&histogram, 0.001), 50.0));
    }

    #[test]
    fn one_slow_frame_among_many() {
        let histogram = filled(&[(millis(10), 999), (millis(50), 1)]);
        assert_eq!(percentile(&histogram, 0.5), millis(10));
        assert_eq!(percentile(&histogram, 0.99), millis(10));
        assert_eq!(percentile(&histogram, 1.0), millis(50));
        // 10 frames: the slow one and nine normal ones, 140 ms
        assert!(close(low_fps(&histogram, 0.01), 10.0 / 0.14));
        // just the slow one
        assert!(close(low_fps(&histogram, 0.001), 20.0));
    }

    #[test]
    fn two_levels() {
        let histogram = filled(&[(millis(10), 90), (millis(30), 10)]);
        assert_eq!(percentile(&histogram, 0.5), millis(10));
        assert_eq!(percentile(&histogram, 0.9), millis(10));
        assert_eq!(percentile(&histogram, 0.91), millis(30));
        assert!(close(low_fps(&histogram, 0.1), 1000.0 / 30.0));
        // 20 frames: ten at 30 ms and ten at 10 ms
        assert!(close(low_fps(&histogram, 0.2), 20.0 / 0.4));
    }

    #[test]
    fn percentiles_are_within_a_bucket() {
        let histogram = filled(&[(micros(16_667), 100)]);
        let median = percentile(&histogram, 0.5);
        assert!(median.abs_diff(micros(16_667)) <= micros(10));
    }

    #[test]
    fn histogram_edges() {
        let mut histogram = Histogram::new();
        histogram.record(Duration::ZERO);
        histogram.record(micros(9));
        histogram.record(micros(10));
        histogram.record(micros(99_999));
        histogram.record(millis(100));
        histogram.record(millis(250));
        assert_eq!(histogram.buckets[0], 2);
        assert_eq!(histogram.buckets[1], 1);
        assert_eq!(histogram.buckets[BUCKET_COUNT - 1], 1);
        assert_eq!(histogram.buckets[BUCKET_COUNT], 2);
        assert_eq!(histogram.count(), 6);
        assert_eq!(histogram.min(), Duration::ZERO);
        assert_eq!(histogram.max(), millis(250));
        assert_eq!(
            histogram.sum,
            (micros(9 + 10 + 99_999) + millis(350)).as_nanos() as u64
        );
        assert_eq!(percentile(&histogram, 1.0), millis(250));
    }

    #[test]
    fn overflow_counts_in_the_lows() {
        let histogram = filled(&[(millis(10), 99), (millis(500), 1)]);
        assert!(close(low_fps(&histogram, 0.001), 2.0));
    }

    #[test]
    fn empty_histogram_is_zero() {
        let histogram = Histogram::new();
        assert_eq!(percentile(&histogram, 0.5), Duration::ZERO);
        assert_eq!(mean(&histogram), Duration::ZERO);
        assert_eq!(low_fps(&histogram, 0.01), 0.0);
        assert_eq!(histogram.min(), Duration::ZERO);
    }

    fn key(width: u32, overlay: bool) -> SegmentKey {
        return SegmentKey {
            window: (width, 1080),
            video: "PAL".to_string(),
            renderer: "software".to_string(),
            filters: "none".to_string(),
            overlay,
        };
    }

    fn frame(interval: Duration, outcome: FrameOutcome) -> FrameTimings {
        return FrameTimings {
            interval,
            work: millis(4),
            phases: [
                micros(200),
                millis(2),
                Duration::ZERO,
                millis(1),
                micros(800),
            ],
            outcome,
            late: false,
        };
    }

    // enough 20 ms frames to get through the warm-up of one segment
    fn warm_up(profiler: &mut Profiler) {
        for _ in 0..50 {
            profiler.record(&frame(millis(20), FrameOutcome::Full));
        }
    }

    #[test]
    fn warm_up_isnt_counted() {
        let mut profiler = Profiler::new(key(1920, false));
        warm_up(&mut profiler);
        assert_eq!(profiler.total_warm_up, 50);
        assert_eq!(profiler.total().frames(), 0);
        profiler.record(&frame(millis(20), FrameOutcome::Full));
        assert_eq!(profiler.total().frames(), 1);
        assert_eq!(profiler.total().interval.count(), 1);
        assert_eq!(profiler.total_elapsed, millis(1020));
    }

    #[test]
    fn size_change_starts_a_segment_and_going_back_continues_it() {
        let mut profiler = Profiler::new(key(1920, false));
        warm_up(&mut profiler);
        profiler.record(&frame(millis(20), FrameOutcome::Full));
        profiler.set_segment(key(1280, false));
        warm_up(&mut profiler);
        profiler.record(&frame(millis(20), FrameOutcome::Full));
        profiler.record(&frame(millis(20), FrameOutcome::Full));
        profiler.set_segment(key(1280, false));
        profiler.set_segment(key(1920, false));
        warm_up(&mut profiler);
        profiler.record(&frame(millis(20), FrameOutcome::Skipped));
        let segments = profiler.reported();
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].0.window.0, 1920);
        assert_eq!(segments[0].1.frames(), 2);
        assert_eq!(profiler.segments[0].warm_up_frames, 100);
        assert_eq!(segments[1].1.frames(), 2);
        assert_eq!(profiler.total().frames(), 4);
    }

    #[test]
    fn overlay_makes_its_own_segment() {
        let mut profiler = Profiler::new(key(1920, false));
        profiler.set_segment(key(1920, true));
        assert_eq!(profiler.segments.len(), 2);
    }

    #[test]
    fn sizes_passed_through_while_dragging_allocate_nothing() {
        let mut profiler = Profiler::new(key(1920, false));
        warm_up(&mut profiler);
        profiler.record(&frame(millis(20), FrameOutcome::Full));
        for width in 1000..1100 {
            profiler.set_segment(key(width, false));
            for _ in 0..3 {
                profiler.record(&frame(millis(20), FrameOutcome::Full));
            }
        }
        assert_eq!(profiler.segments.len(), 101);
        assert_eq!(profiler.reported().len(), 1);
        assert_eq!(profiler.total().frames(), 1);
        assert_eq!(profiler.total_warm_up, 50 + 300);
        let header = ReportHeader {
            app_version: String::new(),
            date: String::new(),
            session_length: Duration::ZERO,
            os: String::new(),
            renderer: String::new(),
        };
        let report = profiler.report(&header);
        assert!(!report.contains("No frames outside warm-up"));
        assert!(!report.contains("1050x1080"));
        assert!(report.contains("warm-up 350"));
    }

    #[test]
    fn a_segment_seen_again_adds_to_what_it_has() {
        let mut profiler = Profiler::new(key(1920, false));
        warm_up(&mut profiler);
        profiler.record(&frame(millis(20), FrameOutcome::Full));
        profiler.set_segment(key(1280, false));
        profiler.record(&frame(millis(20), FrameOutcome::Full));
        profiler.set_segment(key(1920, false));
        profiler.record(&frame(millis(20), FrameOutcome::Full));
        assert_eq!(profiler.reported().len(), 1);
        assert_eq!(profiler.reported()[0].1.frames(), 1);
        for _ in 0..49 {
            profiler.record(&frame(millis(20), FrameOutcome::Full));
        }
        profiler.record(&frame(millis(20), FrameOutcome::Full));
        assert_eq!(profiler.reported()[0].1.frames(), 2);
        assert_eq!(profiler.segments[0].warm_up_frames, 100);
    }

    #[test]
    fn counts_outcomes_and_late_frames() {
        let mut profiler = Profiler::new(key(1920, false));
        warm_up(&mut profiler);
        profiler.record(&frame(millis(20), FrameOutcome::Damaged(100)));
        profiler.record(&frame(millis(20), FrameOutcome::Damaged(300)));
        let mut late = frame(millis(30), FrameOutcome::Skipped);
        late.late = true;
        profiler.record(&late);
        let total = profiler.total();
        assert_eq!((total.full, total.damaged, total.skipped), (0, 2, 1));
        assert_eq!(total.damaged_rows, 400);
        assert_eq!(total.late, 1);
    }

    #[test]
    fn report_golden() {
        let mut profiler = Profiler::new(key(1920, false));
        warm_up(&mut profiler);
        for _ in 0..98 {
            profiler.record(&frame(millis(20), FrameOutcome::Full));
        }
        profiler.record(&frame(millis(20), FrameOutcome::Damaged(240)));
        let mut slow = frame(millis(40), FrameOutcome::Skipped);
        slow.work = millis(30);
        slow.late = true;
        profiler.record(&slow);
        let header = ReportHeader {
            app_version: "0.1.0".to_string(),
            date: "2026-12-12 10:00".to_string(),
            session_length: Duration::from_secs(3725),
            os: "linux x86_64".to_string(),
            renderer: "software".to_string(),
        };
        let section = "\
Frames:         100 (presented 98, damaged 1, average 240 rows, skipped 1, warm-up 50)
Late frames:    1 (1.00%)
FPS:            average 49.5, 1% low 25.0, 0.1% low 25.0, highest 50.0, lowest 25.0
FrameTimings interval: median 20.00 ms, 99% 20.00 ms, 99.9% 40.00 ms
Work time:      average   4.26 ms, median   4.00 ms, 99%   4.00 ms, max  30.00 ms
  update        average   0.20 ms, median   0.20 ms, 99%   0.20 ms, max   0.20 ms
  paint         average   2.00 ms, median   2.00 ms, 99%   2.00 ms, max   2.00 ms
  filters       average   0.00 ms, median   0.00 ms, 99%   0.00 ms, max   0.00 ms
  scale         average   1.00 ms, median   1.00 ms, 99%   1.00 ms, max   1.00 ms
  present       average   0.80 ms, median   0.80 ms, 99%   0.80 ms, max   0.80 ms

";
        let expected = format!(
            "\
OctaMEDIC profile
App version:    0.1.0
Date:           2026-12-12 10:00 (session length 01:02:05)
OS:             linux x86_64
Renderer:       software

== Total (00:00:03) ==
{section}== 1920x1080, PAL, software, filters: none (00:00:03) ==
{section}
Notes: the first second after a start or change isn't counted (warm-up).
Low FPS is the average FPS over the slowest 1% (0.1%) of frames: their count divided by their time.
Percentiles are accurate to 10 µs. Present is CPU time only, GPU time isn't included.
"
        );
        assert_eq!(profiler.report(&header), expected);
    }

    #[test]
    fn grouping_digits() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1 000");
        assert_eq!(grouped(126_845), "126 845");
    }

    /// `cargo test --release -p rustuition -- --ignored --nocapture profiler`
    #[test]
    #[ignore]
    fn benchmark_record() {
        const FRAMES: u32 = 1_000_000;
        let mut profiler = Profiler::new(key(1920, false));
        let start = Instant::now();
        for index in 0..FRAMES {
            let wobble = micros((index % 97) as u64 * 20);
            let outcome = match index % 3 {
                0 => FrameOutcome::Full,
                1 => FrameOutcome::Damaged(index % 1080),
                _ => FrameOutcome::Skipped,
            };
            profiler.record(&std::hint::black_box(FrameTimings {
                interval: millis(16) + wobble,
                work: millis(3) + wobble,
                phases: [
                    micros(200),
                    millis(1) + wobble,
                    micros(300),
                    micros(900),
                    micros(400),
                ],
                outcome,
                late: index % 500 == 0,
            }));
        }
        let per_frame = start.elapsed().as_nanos() as f64 / FRAMES as f64;
        println!("profiler record: {per_frame:.1} ns per frame");
        assert_eq!(
            profiler.total_warm_up + profiler.total().frames(),
            FRAMES as u64
        );
    }
}
