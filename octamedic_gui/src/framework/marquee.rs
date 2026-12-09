use std::time::{Duration, Instant};

/// Slides content that's too wide for its viewport: waits, scrolls to the end, waits again, then
/// snaps back to the start."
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

    /// How far left to draw the content.
    pub fn offset(&self, viewport_width: i32, content_width: i32) -> i32 {
        return self.offset_after(viewport_width, content_width, self.started.elapsed());
    }

    pub fn offset_after(&self, viewport_width: i32, content_width: i32, elapsed: Duration) -> i32 {
        let overflow = (content_width - viewport_width).max(0) as f64;
        if overflow == 0.0 {
            return 0;
        }
        let speed = self.pixels_per_second as f64;
        let pause = self.pause.as_secs_f64();
        let cycle = 2.0 * pause + overflow / speed;
        let moved = (elapsed.as_secs_f64() % cycle - pause).max(0.0) * speed;
        return moved.min(overflow) as i32;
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
        // 80 pixels over at 40 a second: a cycle is 1 + 2 + 1 seconds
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
