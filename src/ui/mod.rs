//! What the one-shot commands print.
//!
//! To somebody at a terminal, they look like the panel. To anything else — a
//! pipe, a file, a terminal that can do no better — they are plain lines with
//! nothing in them that would have to be stripped out again.

mod accounts;
mod ask;
mod console;
mod help;
mod table;
mod wait;

use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

pub use accounts::{code, listing};
pub use ask::{brief, end_prompt, heed, prompt, question, section};
pub use console::{use_utf8_console, ConsoleGuard};
pub use help::{help, usage, Page, Section};
use table::{columns, table};
pub use wait::during;

use crate::tui::form::{Form, Tone};
use crate::tui::print::Printer;
use crate::tui::Appearance;
use crate::{i18n, ops, text};

static APPEARANCE: OnceLock<Appearance> = OnceLock::new();
static MOTION: AtomicBool = AtomicBool::new(true);

/// Settles how things are to look, as soon as the settings are known.
pub fn dress(appearance: Appearance, motion: bool) {
    let _ = APPEARANCE.set(appearance);
    MOTION.store(motion, Ordering::Relaxed);
}

fn printer(stream: &impl IsTerminal) -> Option<Printer> {
    let dumb = std::env::var_os("TERM").is_some_and(|term| term == "dumb");
    if dumb || !stream.is_terminal() {
        return None;
    }
    let appearance = APPEARANCE.get().copied().unwrap_or_default();
    let width = match crossterm::terminal::size() {
        Ok((width, _)) if width > 0 => width,
        _ => 80,
    };
    Some(Printer::new(appearance, width))
}

/// Whether what is printed is going to be looked at.
pub fn is_seen() -> bool {
    printer(&io::stdout()).is_some()
}

/// Writes something out. Whoever was reading may have seen enough and left, as
/// `head` does, which is no reason to stop half way through a job.
fn put(text: &str) {
    let mut out = io::stdout();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => {
            panic!("could not write to the standard output: {error}")
        }
        _ => {}
    }
}

/// The same for what should not end up among the answers. If it cannot be
/// written, there is nowhere left to say so.
fn put_aside(text: &str) {
    let _ = io::stderr().write_all(text.as_bytes());
}

/// Messages have things from elsewhere inside. None of it may do anything to
/// the terminal but be read.
fn safe(message: &str) -> String {
    let lines: Vec<_> = message.lines().map(text::clean).collect();
    lines.join("\n")
}

/// A path: short for a person, whole for a program.
pub fn path(path: &Path) -> String {
    if is_seen() {
        text::clean(&ops::tidy_path(path)).into_owned()
    } else {
        path.display().to_string()
    }
}

// -- messages --------------------------------------------------------------

fn say(sign: &str, tone: Tone, plain: &str, message: &str) {
    let message = safe(message);
    match printer(&io::stdout()) {
        Some(printer) => put(&printer.remark(sign, tone, &message)),
        None => put(&format!("{plain}{message}\n")),
    }
}

fn complain(sign: &str, tone: Tone, label: &str, message: &str) {
    let message = safe(message);
    match printer(&io::stderr()) {
        Some(printer) => put_aside(&printer.remark(sign, tone, &message)),
        None => put_aside(&format!("{}\n", labelled(label, &message))),
    }
}

/// A label and what it is about. A full-width colon brings its own space.
fn labelled(label: &str, words: &str) -> String {
    let gap = if label.ends_with('：') { "" } else { " " };
    format!("{label}{gap}{words}")
}

/// Something to know, in no particular tone.
pub fn tell(message: &str) {
    say("", Tone::Plain, "", message);
}

/// Something that can be skipped.
pub fn note(message: &str) {
    say("·", Tone::Quiet, "", message);
}

pub fn success(message: &str) {
    say("✓", Tone::Good, "✓ ", message);
}

pub fn warn(message: &str) {
    complain("!", Tone::Heed, &i18n::label_warning(), message);
}

pub fn error(message: &str) {
    complain("✗", Tone::Danger, &i18n::label_error(), message);
}

/// How to go on after an error.
pub fn hint(message: &str) {
    match printer(&io::stderr()) {
        Some(printer) => put_aside(&printer.remark("·", Tone::Quiet, message)),
        None => put_aside(&format!("{message}\n")),
    }
}

/// One of the things a command has just added.
pub fn added(name: &str) {
    say("+", Tone::Good, "  + ", name);
}

/// One of the things that the last message was about.
pub fn item(name: &str) {
    say("  ·", Tone::Plain, "    ", name);
}

/// The heading of everything that follows.
pub fn heading(message: &str) {
    match printer(&io::stdout()) {
        Some(printer) => put(&printer.headline(message)),
        None => put(&format!("{message}\n")),
    }
}

/// Makes part of a message stand out, where it is going to be looked at.
pub fn stress(words: &str) -> String {
    if is_seen() && !words.contains('`') {
        format!("`{words}`")
    } else {
        words.to_string()
    }
}

/// A line exactly as it is, to be copied whole or read by another program.
pub fn raw(line: &str) {
    put(line);
    put("\n");
}

/// A blank line, where there is somebody to appreciate it.
pub fn gap() {
    if is_seen() {
        put("\n");
    }
}

/// The last word. The terminal may already be gone by now, closed along with
/// its window, which is no reason to crash on the way out.
pub fn farewell(message: &str) {
    let mut out = io::stdout();
    let line = match printer(&out) {
        Some(printer) => printer.farewell(message),
        None => format!("{message}\n"),
    };
    let _ = out.write_all(line.as_bytes());
}

// -- facts -----------------------------------------------------------------

/// Something known about the matter at hand.
pub struct Fact {
    pub label: String,
    pub value: String,
    pub tone: Tone,
}

impl Fact {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Fact {
        Fact {
            label: label.into(),
            value: value.into(),
            tone: Tone::Plain,
        }
    }

    pub fn tone(mut self, tone: Tone) -> Fact {
        self.tone = tone;
        self
    }
}

/// What is known about something. `headers` are for output that is not going
/// to be looked at, where they say what the columns are.
pub fn facts(title: &str, headers: Option<[String; 2]>, facts: &[Fact]) {
    let value = |fact: &Fact| text::clean(&fact.value).into_owned();
    if let Some(printer) = printer(&io::stdout()) {
        let sheet = facts.iter().fold(Form::new(title), |sheet, fact| {
            sheet.fact(fact.label.clone(), value(fact), fact.tone)
        });
        put(&printer.sheet(&sheet));
        return;
    }

    let rows: Vec<Vec<String>> = facts
        .iter()
        .map(|fact| vec![fact.label.clone(), value(fact)])
        .collect();
    let body = match headers {
        Some(headers) => table(&headers, &rows),
        None => {
            let lines = columns(rows.iter());
            lines.iter().map(|line| format!("  {line}\n")).collect()
        }
    };
    put(&format!("{title}\n{body}"));
}

/// Shows an email back exactly as it will have to be typed.
pub fn remember(email: &str) {
    let email = text::clean(email);
    match printer(&io::stdout()) {
        Some(printer) => put(&printer.remember(&email)),
        None => {
            let (label, advice) = (i18n::field_email(), i18n::init_remember_email());
            put(&format!("  {}\n{advice}\n", labelled(&label, &email)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_cannot_drive_the_terminal() {
        assert_eq!(safe("deleted Git\x1b[2JHub\x07"), "deleted Git[2JHub");
        // Line breaks of our own are kept.
        assert_eq!(safe("two matches:\n  a\n  b"), "two matches:\n  a\n  b");
    }
}
