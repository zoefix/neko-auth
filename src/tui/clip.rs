//! What has been copied, and for how much longer it will be there.

use std::time::Duration;

use anyhow::Result;

use super::screen::Screen;
#[cfg(feature = "clipboard")]
use crate::clipboard::{self, Guard, Held};
use crate::moment::Moment;

type Id = [u8; 16];

/// How long a card says that it has just been copied.
const AFTERGLOW: Duration = Duration::from_millis(1600);

/// How long the line at the bottom does, unless there is something to count
/// down to.
const NEWS: Duration = Duration::from_secs(6);

/// How often to look whether something else has been copied since.
#[cfg(feature = "clipboard")]
const GLANCE: Duration = Duration::from_millis(500);

struct Copied {
    id: Option<Id>,
    name: String,
    at: Moment,
    /// How long it may stay, if there is any limit to it.
    timeout: Option<Duration>,
    /// `None` when the copy lives on another machine, out of reach.
    #[cfg(feature = "clipboard")]
    held: Option<Held>,
    /// Whoever clears it if this process does not get to.
    #[cfg(feature = "clipboard")]
    guard: Option<Guard>,
    #[cfg(feature = "clipboard")]
    glanced: Moment,
    /// Kept for as long as it is on the clipboard, for handing it over.
    #[cfg(feature = "clipboard")]
    text: zeroize::Zeroizing<String>,
}

impl Copied {
    fn left(&self) -> Option<Duration> {
        self.timeout
            .map(|timeout| timeout.saturating_sub(self.at.elapsed()))
    }
}

/// What there is to say about the clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status<'a> {
    /// Cleared after this many seconds.
    Clearing { name: &'a str, left: u64 },
    /// There until something else is copied.
    Staying { name: &'a str },
    /// Sent to a terminal on another machine, which will not clear it.
    #[cfg(feature = "clipboard")]
    Sent { name: &'a str },
}

pub struct Clip {
    timeout: Option<Duration>,
    copied: Option<Copied>,
}

impl Clip {
    pub fn new(timeout: Option<Duration>) -> Clip {
        Clip {
            timeout,
            copied: None,
        }
    }

    pub fn set_timeout(&mut self, timeout: Option<Duration>) {
        self.timeout = timeout;
    }

    #[cfg(feature = "clipboard")]
    pub fn copy(
        &mut self,
        screen: &mut Screen,
        id: Option<Id>,
        name: &str,
        text: &str,
    ) -> Result<()> {
        // A text console has no clipboard, but the terminal drawing it may
        // have.
        let held = if clipboard::is_remote() {
            None
        } else {
            Held::copy(text).ok()
        };
        if held.is_none() {
            screen.write_raw(&clipboard::terminal_sequence(text))?;
        }

        let timeout = self.timeout.filter(|_| held.is_some());
        // The guard comes a little later: this panel clears up itself, and
        // says so.
        let guard = held
            .as_ref()
            .zip(timeout)
            .and_then(|(held, timeout)| held.guard(timeout.saturating_add(Duration::from_secs(1))));
        let now = Moment::now();
        self.copied = Some(Copied {
            id,
            name: name.to_string(),
            at: now,
            timeout,
            held,
            guard,
            glanced: now,
            text: zeroize::Zeroizing::new(text.to_string()),
        });
        Ok(())
    }

    #[cfg(not(feature = "clipboard"))]
    pub fn copy(&mut self, _: &mut Screen, _: Option<Id>, _: &str, _: &str) -> Result<()> {
        anyhow::bail!("{}", crate::i18n::no_clipboard_support())
    }

    /// Clears the clipboard once its time is up, and forgets about it if
    /// something else has been copied in the meantime. Returns whether it was
    /// just cleared.
    pub fn tick(&mut self) -> bool {
        #[cfg(feature = "clipboard")]
        if let Some(copied) = &mut self.copied {
            if copied.left() == Some(Duration::ZERO) {
                let held = self.copied.take().and_then(|copied| copied.held);
                return held.is_some_and(Held::clear);
            }
            if copied.glanced.elapsed() >= GLANCE {
                copied.glanced = Moment::now();
                if copied.held.as_mut().is_some_and(Held::is_replaced) {
                    self.copied = None;
                }
            }
        }
        false
    }

    pub fn status(&self) -> Option<Status<'_>> {
        let copied = self.copied.as_ref()?;
        let name = copied.name.as_str();
        if let Some(left) = copied.left() {
            let left = left.as_millis().div_ceil(1000) as u64;
            return Some(Status::Clearing { name, left });
        }
        if copied.at.elapsed() >= NEWS {
            return None;
        }
        #[cfg(feature = "clipboard")]
        if copied.held.is_none() {
            return Some(Status::Sent { name });
        }
        Some(Status::Staying { name })
    }

    /// The account copied a moment ago.
    pub fn just_copied(&self) -> Option<&Id> {
        self.copied
            .as_ref()
            .filter(|copied| copied.at.elapsed() < AFTERGLOW)
            .and_then(|copied| copied.id.as_ref())
    }

    /// Called on the way out. A code copied a moment ago is most likely about
    /// to be pasted, so it is left with someone who will clear it later.
    pub fn leave(&mut self) {
        #[cfg(feature = "clipboard")]
        if let Some(copied) = self.copied.take() {
            if copied.guard.as_ref().is_some_and(Guard::is_on_duty) {
                return;
            }
            let left = copied.left();
            let Some(mut held) = copied.held else { return };
            if held.is_replaced() || (left.is_none() && clipboard::STAYS) {
                return;
            }
            if clipboard::hand_over(&copied.text, left).is_err() {
                held.clear();
            }
        }
    }
}

/// However the panel ends, even if that is by a mistake in this program.
impl Drop for Clip {
    fn drop(&mut self) {
        self.leave();
    }
}
