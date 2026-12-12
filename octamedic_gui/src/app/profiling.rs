use std::{
    fs, io,
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use octamedic_core::amiga::clock::VideoStandard;
use rustuition::{
    painter::Painter,
    profiler::{
        FRAME_PHASE_COUNT, FrameOutcome, FramePhase, FrameTimings, Profiler, ReportHeader,
        SegmentKey, Stopwatch,
    },
    rect::Rect,
};

use crate::app::profile_overlay::{OverlayInfo, ProfileOverlay, RecentFrames};

pub const PROFILE_FILE_NAME: &str = "profile.txt";

/// What splits the profile into segments.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ProfilerConditions {
    /// Physical pixels.
    pub window: (u32, u32),
    pub video: VideoStandard,
    /// A bit for each kind of screen filter that's switched on.
    pub filters: u32,
    /// The live overlay is shown, which costs paint time of its own.
    pub overlay: bool,
}

pub struct Profiling {
    profiler: Profiler,
    renderer: String,
    session_start: Instant,
    conditions: ProfilerConditions,
    frame_start: Instant,
    // the start of the last frame that ended, so a frame that was begun twice or never ended
    // doesn't leave a short interval behind
    previous_start: Option<Instant>,
    frame_open: bool,
    interval: Duration,
    phases: [Duration; FRAME_PHASE_COUNT],
    stopwatch: Stopwatch,
    outcome: FrameOutcome,
    // allocated up front but only filled while the overlay is shown
    window: RecentFrames,
    overlay: ProfileOverlay,
}

impl Profiling {
    pub fn new(renderer: &str, conditions: ProfilerConditions) -> Self {
        let now = Instant::now();
        return Self {
            profiler: Profiler::new(segment_key(renderer, conditions)),
            renderer: renderer.to_owned(),
            session_start: now,
            conditions,
            frame_start: now,
            previous_start: None,
            frame_open: false,
            interval: Duration::ZERO,
            phases: [Duration::ZERO; FRAME_PHASE_COUNT],
            stopwatch: Stopwatch::start(),
            outcome: FrameOutcome::Full,
            window: RecentFrames::new(),
            overlay: ProfileOverlay::default(),
        };
    }

    /// A frame that's still open from before is dropped.
    pub fn begin_frame(&mut self, conditions: ProfilerConditions) {
        if conditions != self.conditions {
            if conditions.overlay && !self.conditions.overlay {
                self.window.clear();
                self.overlay.reset();
            }
            self.conditions = conditions;
            self.profiler
                .set_segment(segment_key(&self.renderer, conditions));
        }
        let now = Instant::now();
        self.interval = self
            .previous_start
            .map_or(Duration::ZERO, |previous| now.duration_since(previous));
        self.frame_start = now;
        self.frame_open = true;
        if conditions.overlay {
            let info = OverlayInfo {
                renderer: &self.renderer,
                window: conditions.window,
                target_fps: conditions.video.clock().frame_rate,
            };
            self.overlay.refresh(now, &info, &mut self.window);
        }
        self.phases = [Duration::ZERO; FRAME_PHASE_COUNT];
        self.stopwatch = Stopwatch::start();
        self.outcome = FrameOutcome::Full;
    }

    pub fn set_outcome(&mut self, outcome: FrameOutcome) {
        self.outcome = outcome;
    }

    /// Adds the time since the last lap, or the start of the frame, to `phase`.
    pub fn lap(&mut self, phase: FramePhase) {
        self.phases[phase as usize] += self.stopwatch.lap();
    }

    pub fn end_frame(&mut self, now: Instant, late: bool) {
        if !self.frame_open {
            return;
        }
        self.frame_open = false;
        self.previous_start = Some(self.frame_start);
        let frame = FrameTimings {
            interval: self.interval,
            work: now.saturating_duration_since(self.frame_start),
            phases: self.phases,
            outcome: self.outcome,
            late,
        };
        if self.conditions.overlay {
            self.window.push(&frame);
        }
        self.profiler.record(&frame);
    }

    pub fn render_overlay(&self, area: Rect, painter: &mut Painter) {
        if self.conditions.overlay {
            self.overlay.render(area, painter);
        }
    }

    pub fn report(&self) -> String {
        return self.profiler.report(&ReportHeader {
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            date: utc_date(SystemTime::now()),
            session_length: self.session_start.elapsed(),
            os: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            renderer: self.renderer.clone(),
        });
    }
}

fn segment_key(renderer: &str, conditions: ProfilerConditions) -> SegmentKey {
    return SegmentKey {
        window: conditions.window,
        video: conditions.video.to_string(),
        renderer: renderer.to_owned(),
        filters: crate::app::screen_filters::filter_names(conditions.filters),
        overlay: conditions.overlay,
    };
}

// through a temporary file, so a crash halfway never leaves a broken profile.txt
pub fn write_report(folder: &Path, text: &str) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let temporary = folder.join(format!("{PROFILE_FILE_NAME}.tmp"));
    fs::write(&temporary, text)?;
    return fs::rename(&temporary, folder.join(PROFILE_FILE_NAME));
}

// UTC, since there's no time zone database here and the label says so
fn utc_date(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    let (year, month, day) = civil_from_days(days as i64);
    return format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rest / 3600,
        rest / 60 % 60
    );
}

// days since 1970-01-01 to a date in the Gregorian calendar
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    return (year, month, day);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let folder =
            std::env::temp_dir().join(format!("octamedic-profile-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        return folder;
    }

    #[test]
    fn the_report_is_written_whole_and_the_temporary_file_is_gone() {
        let folder = folder("write");
        write_report(&folder, "first").unwrap();
        write_report(&folder, "second").unwrap();
        assert_eq!(
            fs::read_to_string(folder.join(PROFILE_FILE_NAME)).unwrap(),
            "second"
        );
        assert!(!folder.join("profile.txt.tmp").exists());
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn writing_fails_when_the_folder_cant_be_made() {
        let folder = folder("blocked");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("in-the-way");
        fs::write(&file, "").unwrap();
        assert!(write_report(&file.join("inside"), "text").is_err());
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn dates_come_out_in_utc() {
        let at = |seconds| utc_date(UNIX_EPOCH + Duration::from_secs(seconds));
        assert_eq!(at(0), "1970-01-01 00:00 UTC");
        assert_eq!(at(951_782_400 + 86_399), "2000-02-29 23:59 UTC");
        assert_eq!(at(1_797_000_000), "2026-12-11 14:40 UTC");
    }

    #[test]
    fn a_frame_begun_twice_is_one_frame_with_the_full_interval() {
        let conditions = ProfilerConditions {
            window: (1280, 1024),
            video: VideoStandard::Pal,
            filters: 0,
            overlay: false,
        };
        let mut profiling = Profiling::new("software", conditions);
        profiling.begin_frame(conditions);
        profiling.end_frame(Instant::now(), false);
        std::thread::sleep(Duration::from_millis(30));
        profiling.begin_frame(conditions);
        profiling.lap(FramePhase::Update);
        profiling.begin_frame(conditions);
        assert_eq!(profiling.phases, [Duration::ZERO; FRAME_PHASE_COUNT]);
        assert!(profiling.interval >= Duration::from_millis(30));
        profiling.end_frame(Instant::now(), false);
        profiling.end_frame(Instant::now(), false);
        assert!(profiling.report().contains("warm-up 2)"));
    }

    #[test]
    fn segments_still_in_warm_up_are_left_out_of_the_report() {
        let conditions = ProfilerConditions {
            window: (1280, 1024),
            video: VideoStandard::Pal,
            filters: 0,
            overlay: false,
        };
        let mut profiling = Profiling::new("software", conditions);
        profiling.begin_frame(conditions);
        profiling.lap(FramePhase::Update);
        profiling.end_frame(Instant::now(), false);
        let wider = ProfilerConditions {
            window: (1920, 1080),
            ..conditions
        };
        profiling.begin_frame(wider);
        profiling.end_frame(Instant::now(), false);
        let report = profiling.report();
        assert!(report.contains("== Total"));
        assert!(report.contains("warm-up 2)"));
        assert!(!report.contains("1920x1080"));
        assert!(report.contains("Renderer:       software"));
    }
}
