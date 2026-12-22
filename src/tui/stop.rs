//! Knowing when it is over.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Raised once the system has asked the program to end, or the terminal it was
/// drawing on is gone.
#[derive(Debug, Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn raise(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_raised(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// Closing the terminal window or logging out should still fold the
    /// vault's journal back in and leave the clipboard clean. But only if that
    /// takes no longer than it should: a program that is stuck has to end too.
    #[cfg(unix)]
    pub fn heed_signals(&self) {
        use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
        use signal_hook::iterator::Signals;
        use signal_hook::low_level::emulate_default_handler;
        use std::time::Duration;

        const PATIENCE: Duration = Duration::from_secs(5);
        const LAST_WORDS: Duration = Duration::from_millis(200);

        let Ok(mut signals) = Signals::new([SIGHUP, SIGINT, SIGTERM]) else {
            return;
        };
        let stop = self.clone();
        std::thread::spawn(move || {
            let Some(signal) = signals.forever().next() else {
                return;
            };
            stop.raise();
            std::thread::sleep(PATIENCE);
            // On another thread, because writing may be what is stuck.
            std::thread::spawn(super::term::restore);
            std::thread::sleep(LAST_WORDS);
            let _ = emulate_default_handler(signal);
        });
    }

    #[cfg(not(unix))]
    pub fn heed_signals(&self) {}
}
