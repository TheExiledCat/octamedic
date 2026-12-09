use std::time::{Duration, Instant};

/// Slides text that's too long for its space: waits, scrolls to the end, waits again, and snaps
/// back to the start. Starts from the beginning again on `restart`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marquee {
    pub pause: Duration,
    pub pixels_per_second: u32,
    pub started: Instant,
}

impl Default for Marquee {
    fn default() -> Self {
        return Self {
            pause: Duration::from_secs(1),
            pixels_per_second: 40,
            started: Instant::now(),
        };
    }
}

impl Marquee {
    pub fn restart(&mut self) {
        self.started = Instant::now();
    }

    /// How far left to draw content `content_width` wide in a viewport `viewport_width` wide.
    pub fn offset(&self, viewport_width: i32, content_width: i32) -> i32 {
        return self.offset_after(viewport_width, content_width, self.started.elapsed());
    }

    pub fn offset_after(&self, viewport_width: i32, content_width: i32, elapsed: Duration) -> i32 {
        let overflow = content_width - viewport_width;
        if overflow <= 0 {
            return 0;
        }
        let scrolling = Duration::from_secs_f64(overflow as f64 / self.pixels_per_second as f64);
        let cycle = self.pause * 2 + scrolling;
        let into_cycle = Duration::from_secs_f64(elapsed.as_secs_f64() % cycle.as_secs_f64());
        let Some(moved) = into_cycle.checked_sub(self.pause) else {
            return 0;
        };
        let moved = (moved.as_secs_f64() * self.pixels_per_second as f64) as i32;
        return moved.min(overflow);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: f64) -> Duration {
        return Duration::from_secs_f64(seconds);
    }

    #[test]
    fn text_that_fits_stays_put() {
        let marquee = Marquee::default();
        assert_eq!(marquee.offset_after(100, 100, at(5.0)), 0);
        assert_eq!(marquee.offset_after(100, 40, at(5.0)), 0);
    }

    #[test]
    fn it_waits_scrolls_waits_and_snaps_back() {
        let marquee = Marquee::default();
        // 80 pixels too wide at 40 a second takes 2 seconds, so a cycle is 1 + 2 + 1
        assert_eq!(marquee.offset_after(100, 180, at(0.0)), 0);
        assert_eq!(marquee.offset_after(100, 180, at(0.9)), 0);
        assert_eq!(marquee.offset_after(100, 180, at(2.0)), 40);
        assert_eq!(marquee.offset_after(100, 180, at(3.0)), 80);
        assert_eq!(marquee.offset_after(100, 180, at(3.9)), 80);
        assert_eq!(marquee.offset_after(100, 180, at(4.1)), 0);
        assert_eq!(marquee.offset_after(100, 180, at(5.0)), 0);
        assert_eq!(marquee.offset_after(100, 180, at(6.0)), 40);
    }
}
