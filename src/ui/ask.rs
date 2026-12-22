//! Asking for something to be typed, and saying what for. Reading it is up to
//! `secrets`.

use std::io::{self, IsTerminal, Write};

use super::{printer, safe};
use crate::tui::form::Tone;
use crate::tui::print::Printer;

/// Where to ask: on the terminal, even if the answer to the whole command is
/// on its way into a file.
fn ask_on(write: impl FnOnce(&mut dyn Write, Option<Printer>) -> io::Result<()>) -> io::Result<()> {
    let mut out = io::stdout();
    if out.is_terminal() {
        let printer = printer(&out);
        write(&mut out, printer)?;
        return out.flush();
    }
    let mut out = io::stderr();
    let printer = printer(&out);
    write(&mut out, printer)?;
    out.flush()
}

/// Says something before a question, in the same place as the question. If that
/// fails, so will asking, which is where it gets reported.
fn lead_in(sign: &str, tone: Tone, words: &str) {
    let words = safe(words);
    let _ = ask_on(|out, printer| match printer {
        Some(printer) => out.write_all(printer.remark(sign, tone, &words).as_bytes()),
        None => writeln!(out, "{words}"),
    });
}

/// What the next question is about. Nobody should have to answer without having
/// seen it.
pub fn brief(message: &str) {
    lead_in("", Tone::Plain, message);
}

/// Something to take to heart before going on.
pub fn heed(message: &str) {
    lead_in("!", Tone::Heed, message);
}

/// The heading of one part of what a command asks for.
pub fn section(message: &str) {
    let _ = ask_on(|out, printer| match printer {
        Some(printer) => out.write_all(printer.section(message).as_bytes()),
        None => writeln!(out, "{message}"),
    });
}

/// Shows what is wanted, and leaves the cursor behind it.
pub fn prompt(words: &str) -> io::Result<()> {
    let words = safe(words);
    ask_on(|out, printer| match printer {
        Some(printer) => out.write_all(printer.prompt(&words).as_bytes()),
        None => out.write_all(words.as_bytes()),
    })
}

/// The same, for something that needs a decision. `hint` says how to answer.
pub fn question(words: &str, hint: &str) -> io::Result<()> {
    let words = safe(words);
    ask_on(|out, printer| match printer {
        Some(printer) => out.write_all(printer.question(&words, hint).as_bytes()),
        None if hint.is_empty() => out.write_all(words.as_bytes()),
        None => write!(out, "{words} {hint} "),
    })
}

/// Ends the line that something was typed on without being shown.
pub fn end_prompt() -> io::Result<()> {
    ask_on(|out, _| writeln!(out))
}
