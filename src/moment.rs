//! Points in time that a sleeping computer does not hold up.
//!
//! On macOS and Linux, `Instant` stands still while the computer sleeps. Timed
//! by that, a laptop closed for the night would open with the vault still
//! unlocked and a code still on the clipboard.

use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Moment(Duration);

impl Moment {
    pub fn now() -> Moment {
        Moment(reading())
    }

    pub fn elapsed(self) -> Duration {
        reading().saturating_sub(self.0)
    }
}

#[cfg(unix)]
fn reading() -> Duration {
    use rustix::time::{clock_gettime, ClockId};

    #[cfg(any(target_os = "linux", target_os = "android"))]
    const CLOCK: ClockId = ClockId::Boottime;
    // On Apple's systems, this is the one that goes on through sleep.
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    const CLOCK: ClockId = ClockId::Monotonic;

    let time = clock_gettime(CLOCK);
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

/// Here `Instant` counts sleep already.
#[cfg(not(unix))]
fn reading() -> Duration {
    use std::sync::OnceLock;
    use std::time::Instant;

    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_moves_forward_at_the_usual_pace() {
        let start = Moment::now();
        std::thread::sleep(Duration::from_millis(30));
        assert!(start.elapsed() >= Duration::from_millis(30));
        assert!(start.elapsed() < Duration::from_secs(20));
        assert!(Moment::now() > start);
    }
}
