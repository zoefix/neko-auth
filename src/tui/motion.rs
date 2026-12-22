//! Movement.
//!
//! Small and brief: enough for the eye to follow what changed, never enough to
//! wait for. With `animations = false` everything arrives at once.

use std::time::Duration;

/// Fast at first, then settling. Takes and returns 0 to 1.
pub fn ease_out(progress: f32) -> f32 {
    1.0 - (1.0 - progress.clamp(0.0, 1.0)).powi(3)
}

/// How far through `length` a movement that began `elapsed` ago is.
pub fn progress(elapsed: Duration, length: Duration) -> f32 {
    (elapsed.as_secs_f32() / length.as_secs_f32()).clamp(0.0, 1.0)
}

/// How far to push something sideways while it shakes its head.
pub fn shake(elapsed: Duration) -> i16 {
    const LENGTH: Duration = Duration::from_millis(360);
    let through = progress(elapsed, LENGTH);
    if through >= 1.0 {
        return 0;
    }
    let swing = (through * std::f32::consts::TAU * 3.0).sin();
    (swing * 2.4 * (1.0 - through)).round() as i16
}

/// A value that glides towards wherever it is told to go.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Glide {
    now: f32,
}

impl Glide {
    pub fn at(value: f32) -> Glide {
        Glide { now: value }
    }

    pub fn get(self) -> f32 {
        self.now
    }

    /// Moves towards `goal`. Returns whether there is further to go.
    ///
    /// `pace` is the time taken to cover about two thirds of the distance.
    pub fn approach(&mut self, goal: f32, elapsed: Duration, pace: Duration) -> bool {
        let gap = goal - self.now;
        if gap.abs() < 0.01 {
            self.now = goal;
            return false;
        }
        self.now += gap * (1.0 - (-elapsed.as_secs_f32() / pace.as_secs_f32()).exp());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACE: Duration = Duration::from_millis(60);
    const FRAME: Duration = Duration::from_millis(16);

    #[test]
    fn a_glide_arrives_and_then_stops_asking_for_frames() {
        let mut glide = Glide::at(0.0);
        let mut frames = 0;
        while glide.approach(1.0, FRAME, PACE) {
            assert!((0.0..=1.0).contains(&glide.get()), "it never overshoots");
            frames += 1;
            assert!(frames < 100, "it has to settle");
        }
        assert_eq!(glide.get(), 1.0);
        assert!(!glide.approach(1.0, FRAME, PACE));
    }

    #[test]
    fn a_long_pause_between_frames_does_not_overshoot() {
        let mut glide = Glide::at(0.0);
        glide.approach(10.0, Duration::from_secs(60), PACE);
        assert!(glide.get() <= 10.0);
    }

    #[test]
    fn a_shake_ends_where_it_began() {
        assert_eq!(shake(Duration::ZERO), 0);
        assert_eq!(shake(Duration::from_secs(1)), 0);
        let moved = (0..360).any(|ms| shake(Duration::from_millis(ms)) != 0);
        assert!(moved);
    }
}
