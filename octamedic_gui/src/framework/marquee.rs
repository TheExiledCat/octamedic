use std::time::Duration;

/// Slides text that's too long for its space: waits, scrolls to the end, waits again, and snaps
/// back to the start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marquee {
    pub pause: Duration,
    pub pixels_per_second: u32,
}

impl Default for Marquee {
    fn default() -> Self {
        return Self {
            pause: Duration::from_secs(1),
            pixels_per_second: 40,
        };
    }
}

impl Marquee {
    /// How far left to draw the text, `elapsed` after it began, when `overflow` pixels don't fit.
    pub fn offset(&self, overflow: i32, elapsed: Duration) -> i32 {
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
        assert_eq!(marquee.offset(0, at(5.0)), 0);
        assert_eq!(marquee.offset(-3, at(5.0)), 0);
    }

    #[test]
    fn it_waits_scrolls_waits_and_snaps_back() {
        let marquee = Marquee::default();
        // 80 pixels at 40 a second takes 2 seconds, so a cycle is 1 + 2 + 1
        assert_eq!(marquee.offset(80, at(0.0)), 0);
        assert_eq!(marquee.offset(80, at(0.9)), 0);
        assert_eq!(marquee.offset(80, at(2.0)), 40);
        assert_eq!(marquee.offset(80, at(3.0)), 80);
        assert_eq!(marquee.offset(80, at(3.9)), 80);
        assert_eq!(marquee.offset(80, at(4.1)), 0);
        assert_eq!(marquee.offset(80, at(5.0)), 0);
        assert_eq!(marquee.offset(80, at(6.0)), 40);
    }
}
