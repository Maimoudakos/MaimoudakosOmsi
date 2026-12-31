//! A clock of the frames a game draws, kept near the clock on the wall.
//!
//! The moment a frame gets to its LAN stage is some milliseconds after the frame's own, more
//! or less as the stages before it took long or not. What is stamped or drawn by the wall
//! clock there trembles by as much; by this one it goes on as evenly as the frames do.

/// How much of its distance to the wall clock is made up in a frame.
const PULL: f64 = 0.05;
/// Farther off than this (ms; a pause, a frame longer than the step the game takes), the
/// wall clock is taken.
const FAR: f64 = 250.0;

#[derive(Debug, Clone, Copy, Default)]
pub struct FrameClock {
    ms: Option<f64>,
}

impl FrameClock {
    pub fn at(ms: f64) -> Self {
        FrameClock { ms: Some(ms) }
    }

    /// The frame's moment (ms): `dt` seconds after the last one's, the wall clock at `wall`.
    /// It never goes back.
    pub fn step(&mut self, dt: f32, wall: f64) -> f64 {
        let ms = match self.ms {
            Some(prev) => {
                let c = prev + dt as f64 * 1000.0;
                if wall - c > FAR {
                    wall
                } else if c - wall > FAR {
                    // (ahead of the wall, it waits)
                    prev
                } else {
                    (c + (wall - c) * PULL).max(prev)
                }
            }
            None => wall,
        };
        self.ms = Some(ms);
        ms
    }

    pub fn now(&self) -> Option<f64> {
        self.ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_on_with_the_frames_and_stays_by_the_wall() {
        let mut c = FrameClock::default();
        let (dt, mut last) = (1.0 / 60.0f32, None::<f64>);
        for k in 0..600 {
            // (half of the frames get there 8 ms late)
            let wall = k as f64 * 1000.0 / 60.0 + 8.0 * (k / 3 % 2) as f64;
            let ms = c.step(dt, wall);
            assert!((ms - wall).abs() < 9.0, "{k}: {ms} by {wall}");
            if let Some(last) = last {
                assert!(
                    (ms - last - 1000.0 / 60.0).abs() < 0.5,
                    "{k}: {}",
                    ms - last
                );
            }
            last = Some(ms);
        }
        // a pause: the wall's again; and never back
        let then = c.now().unwrap();
        assert_eq!(c.step(dt, then + 5000.0), then + 5000.0);
        assert!(c.step(dt, then) >= then + 5000.0);
    }
}
