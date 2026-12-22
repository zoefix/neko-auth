//! Something to look at while a password is being checked, which takes about a
//! second on purpose.

use std::io::{self, IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossterm::cursor::MoveToColumn;
use crossterm::event::{self, Event, KeyCode, KeyModifiers};
use crossterm::queue;
use crossterm::terminal::{Clear, ClearType};

use super::{printer, MOTION};
use crate::secrets::RawModeGuard;
use crate::tui::print::Printer;

/// Does something slow, saying so for as long as it takes.
pub fn during<T>(words: &str, work: impl FnOnce() -> T) -> T {
    let Some(printer) = printer(&io::stdout()) else {
        return work();
    };
    // Without this, whatever is typed in the meantime would be written over
    // the words, and taken for the answer to the next question.
    let quiet = io::stdin().is_terminal().then(RawModeGuard::enter);
    let listening = matches!(quiet, Some(Ok(_)));
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| keep_company(&printer, words, listening, &done));
        // Set even if the work panics, or the wait would never end.
        let _over = OnDrop(|| done.store(true, Ordering::Release));
        work()
    })
}

fn keep_company(printer: &Printer, words: &str, listening: bool, done: &AtomicBool) {
    const GLANCE: Duration = Duration::from_millis(15);
    const GLANCES_PER_FRAME: usize = 6;

    let still = !MOTION.load(Ordering::Relaxed);
    let mut out = io::stdout();
    let mut interrupted = false;
    for glance in 0.. {
        if glance % GLANCES_PER_FRAME == 0 && !(still && glance > 0) {
            let _ = queue!(out, MoveToColumn(0));
            let _ = out.write_all(printer.busy(glance / GLANCES_PER_FRAME, words).as_bytes());
            let _ = out.flush();
        }
        if !listening {
            std::thread::sleep(GLANCE);
        } else if event::poll(GLANCE).unwrap_or(false) {
            interrupted = matches!(event::read(), Ok(event) if is_interrupt(&event));
        }
        if interrupted || done.load(Ordering::Acquire) {
            break;
        }
    }
    // Meant for the work, if for anything, and not for the next question.
    while listening && event::poll(Duration::ZERO).unwrap_or(false) {
        interrupted |= matches!(event::read(), Ok(event) if is_interrupt(&event));
    }
    let _ = queue!(out, MoveToColumn(0), Clear(ClearType::CurrentLine));
    let _ = out.flush();
    if interrupted {
        // What the signal would have done, had the terminal still been sending
        // it. The vault is only ever changed in whole transactions.
        let _ = crossterm::terminal::disable_raw_mode();
        std::process::exit(130);
    }
}

fn is_interrupt(event: &Event) -> bool {
    matches!(event, Event::Key(key)
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
}

struct OnDrop<F: FnMut()>(F);

impl<F: FnMut()> Drop for OnDrop<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}
