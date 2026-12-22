//! Taking the terminal over, and giving it back the way it was.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(unix)]
use std::{sync::mpsc, thread, time::Duration};

use anyhow::{Context, Result};
use crossterm::cursor::{Hide, SetCursorStyle, Show};
use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, Event,
};
#[cfg(any(unix, test))]
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen};

use super::theme::Rgb;
use crate::i18n;

/// Terminals ignore questions they do not understand, but every one of them
/// answers this one. Once that has arrived, no other answer is coming.
#[cfg(unix)]
const ARE_YOU_THERE: &str = "\x1b[c";

/// How long a terminal may take to answer.
#[cfg(unix)]
const PATIENCE: Duration = Duration::from_millis(900);

static TAKEN: AtomicBool = AtomicBool::new(false);

/// Holds the terminal in full-screen mode for as long as it lives.
///
/// Everything drawn goes to the alternate screen, so leaving takes the account
/// list with it: which services someone has accounts with has no business
/// sitting in a scrollback anyone can later scroll through.
pub struct Takeover {
    /// Whether this terminal is known to answer questions.
    answers: bool,
}

impl Takeover {
    pub fn begin() -> Result<Takeover> {
        terminal::enable_raw_mode().with_context(i18n::err_raw_mode)?;
        TAKEN.store(true, Ordering::SeqCst);
        let takeover = Takeover { answers: false };

        let mut out = io::stdout();
        execute!(out, EnterAlternateScreen, Clear(ClearType::All), Hide)?;
        // One at a time: a console that lacks one reports an error, and none
        // of them is worth refusing to start over.
        let _ = execute!(out, EnableMouseCapture);
        // On Windows, crossterm would make keys of the marks around a paste.
        if cfg!(not(windows)) {
            let _ = execute!(out, EnableBracketedPaste);
        }
        let _ = execute!(out, EnableFocusChange);
        let _ = execute!(out, SetCursorStyle::SteadyBar);
        Ok(takeover)
    }

    /// Asks the terminal for its background colour.
    ///
    /// Reads the terminal directly, so this has to happen before anything else
    /// starts consuming events.
    pub fn ask_background(&mut self) -> Answer {
        let mut answer = ask();
        self.answers = !answer.owed;
        if answer.background.is_none() {
            answer.background = std::env::var("COLORFGBG")
                .ok()
                .and_then(|value| from_colorfgbg(&value));
        }
        answer
    }
}

impl Drop for Takeover {
    fn drop(&mut self) {
        if self.answers && TAKEN.load(Ordering::SeqCst) {
            settle();
        }
        restore();
    }
}

/// Stops the terminal from reporting, and waits until it has. What it sent in
/// the meantime would otherwise turn up on the command line, which over a slow
/// connection a click on the way out always did.
#[cfg(unix)]
fn settle() {
    let told = execute!(
        io::stdout(),
        DisableFocusChange,
        DisableBracketedPaste,
        DisableMouseCapture
    );
    if told.is_err() {
        return;
    }
    // Whoever reads the keys may still be waiting for the rest of a sequence,
    // and get the answer instead. Reading would then go on for ever.
    let (done, finished) = mpsc::channel();
    let asking = thread::Builder::new().spawn(move || {
        exchange(ARE_YOU_THERE);
        let _ = done.send(());
    });
    if asking.is_ok() {
        let _ = finished.recv_timeout(PATIENCE);
    }
}

#[cfg(not(unix))]
fn settle() {}

/// Undoes [`Takeover::begin`]. Does nothing if there is nothing to undo, so
/// the panic hook can call it without knowing.
pub fn restore() {
    if !TAKEN.swap(false, Ordering::SeqCst) {
        return;
    }
    let mut out = io::stdout();
    let _ = execute!(out, DisableFocusChange);
    let _ = execute!(out, DisableBracketedPaste);
    let _ = execute!(out, DisableMouseCapture);
    let _ = execute!(out, SetCursorStyle::DefaultUserShape);
    // Wiped before leaving: some terminals keep the alternate screen's last
    // contents around, and it was showing live codes.
    let _ = execute!(out, Clear(ClearType::All), LeaveAlternateScreen, Show);
    let _ = terminal::disable_raw_mode();
}

/// What came back from asking the terminal about itself.
#[derive(Default)]
pub struct Answer {
    pub background: Option<Rgb>,
    /// Keys pressed before the program was ready for them, in order.
    pub typed: Vec<Event>,
    /// Whether it was asked but has not said everything it is going to.
    pub owed: bool,
}

#[cfg(unix)]
fn ask() -> Answer {
    let (answer, finished) = sort(&exchange(&format!("\x1b]11;?\x1b\\{ARE_YOU_THERE}")));
    Answer {
        owed: !finished,
        ..answer
    }
}

#[cfg(not(unix))]
fn ask() -> Answer {
    Answer::default()
}

/// Sends `question`, which has to end in [`ARE_YOU_THERE`], and returns
/// everything that comes in until that is answered. Among it may be what
/// someone is typing, such as a password.
#[cfg(unix)]
fn exchange(question: &str) -> zeroize::Zeroizing<Vec<u8>> {
    use rustix::event::{poll, PollFd, PollFlags};
    use std::io::Write;
    use std::os::fd::AsFd;
    use std::time::Instant;
    use zeroize::Zeroizing;

    let mut received = Zeroizing::new(Vec::with_capacity(4096));
    let mut chunk = Zeroizing::new([0u8; 256]);
    let mut out = io::stdout();
    let sent = out.write_all(question.as_bytes());
    if sent.and_then(|()| out.flush()).is_err() {
        return received;
    }

    let stdin = io::stdin();
    let started = Instant::now();
    while !sort(&received).1 {
        let left = PATIENCE.saturating_sub(started.elapsed());
        let mut waiting = [PollFd::new(&stdin, PollFlags::IN)];
        match poll(&mut waiting, left.as_millis() as i32) {
            Ok(0) => break,
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => break,
        }
        match rustix::io::read(stdin.as_fd(), &mut chunk[..]) {
            Ok(0) | Err(_) => break,
            Ok(count) => received.extend_from_slice(&chunk[..count]),
        }
    }
    received
}

/// Separates the terminal's replies from anything the user was already typing.
/// The flag is set once the final reply has arrived.
#[cfg(any(unix, test))]
fn sort(bytes: &[u8]) -> (Answer, bool) {
    let mut answer = Answer::default();
    let mut finished = false;
    let mut rest = bytes;

    while let Some((&first, after)) = rest.split_first() {
        if first != 0x1b {
            let (event, used) = keystroke(rest);
            answer.typed.extend(event);
            rest = &rest[used..];
            continue;
        }
        match after.first() {
            Some(b']') => {
                let body = &after[1..];
                let Some(end) = body.iter().position(|b| matches!(b, 0x07 | 0x1b)) else {
                    break;
                };
                if let Some(colour) = body[..end].strip_prefix(b"11;") {
                    answer.background = parse_colour(colour);
                }
                let terminator = if body[end] == 0x07 { 1 } else { 2 };
                rest = body.get(end + terminator..).unwrap_or_default();
            }
            Some(b'[') => {
                let body = &after[1..];
                let Some(end) = body.iter().position(|b| (0x40..=0x7e).contains(b)) else {
                    break;
                };
                finished |= body[end] == b'c' && body.first() == Some(&b'?');
                rest = &body[end + 1..];
            }
            Some(_) => rest = &after[1..],
            None => break,
        }
    }
    (answer, finished)
}

/// Whether there is something to read right now.
#[cfg(unix)]
pub fn has_input() -> bool {
    use rustix::event::{poll, PollFd, PollFlags};
    let stdin = io::stdin();
    let mut waiting = [PollFd::new(&stdin, PollFlags::IN)];
    poll(&mut waiting, 0).is_ok_and(|ready| ready > 0)
}

/// Reads what is there without crossterm.
#[cfg(unix)]
pub fn read_input() -> Vec<Event> {
    use std::os::fd::AsFd;
    let mut bytes = zeroize::Zeroizing::new([0u8; 1024]);
    let count = rustix::io::read(io::stdin().as_fd(), &mut bytes[..]).unwrap_or(0);
    decode(&bytes[..count])
}

/// The events in raw input, as far as they are of any consequence.
#[cfg(any(unix, test))]
fn decode(bytes: &[u8]) -> Vec<Event> {
    let mut events = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let (event, used) = match rest {
            [0x1b, b'[', body @ ..] => {
                let end = body.iter().position(|b| (0x40..=0x7e).contains(b));
                let end = end.map_or(body.len(), |at| at + 1);
                (sequence(&body[..end]), 2 + end)
            }
            [0x1b, ..] => (Some(Event::Key(KeyCode::Esc.into())), 1),
            _ => keystroke(rest),
        };
        events.extend(event);
        rest = &rest[used..];
    }
    events
}

/// What comes after `ESC [`.
#[cfg(any(unix, test))]
fn sequence(body: &[u8]) -> Option<Event> {
    let code = match body {
        b"A" => KeyCode::Up,
        b"B" => KeyCode::Down,
        b"C" => KeyCode::Right,
        b"D" => KeyCode::Left,
        b"H" => KeyCode::Home,
        b"F" => KeyCode::End,
        b"Z" => KeyCode::BackTab,
        b"3~" => KeyCode::Delete,
        b"I" => return Some(Event::FocusGained),
        b"O" => return Some(Event::FocusLost),
        _ => return None,
    };
    Some(Event::Key(code.into()))
}

/// Decodes one key from raw bytes, and says how many it took.
#[cfg(any(unix, test))]
fn keystroke(bytes: &[u8]) -> (Option<Event>, usize) {
    let key = |code| Some(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
    match bytes[0] {
        b'\r' | b'\n' => (key(KeyCode::Enter), 1),
        b'\t' => (key(KeyCode::Tab), 1),
        0x7f | 0x08 => (key(KeyCode::Backspace), 1),
        0x00..=0x1f => (None, 1),
        _ => {
            let length = (1..=bytes.len().min(4)).find_map(|length| {
                let text = std::str::from_utf8(&bytes[..length]).ok()?;
                Some((text.chars().next()?, length))
            });
            match length {
                Some((c, length)) => (key(KeyCode::Char(c)), length),
                None => (None, 1),
            }
        }
    }
}

/// `rgb:1e1e/1e1e/2e2e`, with one to four digits a channel, or `#1e1e2e`.
#[cfg(any(unix, test))]
fn parse_colour(bytes: &[u8]) -> Option<Rgb> {
    let text = std::str::from_utf8(bytes).ok()?;
    let channel = |digits: &str| {
        let value = u32::from_str_radix(digits, 16).ok()?;
        let most = 16u32.checked_pow(digits.len() as u32)?.checked_sub(1)?;
        (digits.len() <= 4 && most > 0).then(|| (value * 255 / most) as u8)
    };

    if let Some(hex) = text.strip_prefix('#') {
        let third = hex.len() / 3;
        if hex.len() % 3 != 0 || !hex.is_ascii() {
            return None;
        }
        return Some(Rgb(
            channel(&hex[..third])?,
            channel(&hex[third..2 * third])?,
            channel(&hex[2 * third..])?,
        ));
    }

    let (_, channels) = text.split_once(':')?;
    let mut channels = channels.split('/').map(channel);
    Some(Rgb(channels.next()??, channels.next()??, channels.next()??))
}

/// `15;0`: foreground and background as palette indices, set by rxvt, Konsole
/// and others that predate asking.
fn from_colorfgbg(value: &str) -> Option<Rgb> {
    match value.rsplit(';').next()?.parse::<u8>().ok()? {
        0..=6 | 8 => Some(Rgb::BLACK),
        7 | 9..=15 => Some(Rgb::WHITE),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(answer: &Answer) -> String {
        answer
            .typed
            .iter()
            .map(|event| match event {
                Event::Key(KeyEvent { code, .. }) => match code {
                    KeyCode::Char(c) => *c,
                    KeyCode::Enter => '⏎',
                    KeyCode::Tab => '⇥',
                    KeyCode::Backspace => '⌫',
                    other => panic!("unexpected {other:?}"),
                },
                other => panic!("unexpected {other:?}"),
            })
            .collect()
    }

    #[test]
    fn the_background_is_read_in_every_shape_terminals_send_it() {
        for reply in [
            &b"\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\\x1b[?62;4c"[..],
            b"\x1b]11;rgb:1e/1e/2e\x07\x1b[?1;2c",
            b"\x1b]11;rgba:1e1e/1e1e/2e2e/ffff\x07\x1b[?6c",
            b"\x1b]11;#1e1e2e\x07\x1b[?6c",
        ] {
            let (answer, finished) = sort(reply);
            assert!(finished);
            assert_eq!(answer.background, Some(Rgb(0x1e, 0x1e, 0x2e)));
            assert!(answer.typed.is_empty());
        }
    }

    #[test]
    fn a_terminal_that_does_not_know_still_finishes_the_wait() {
        let (answer, finished) = sort(b"\x1b[?62;4c");
        assert!(finished);
        assert_eq!(answer.background, None);
        // Half a reply is not a reply.
        assert!(!sort(b"\x1b]11;rgb:1e1e/1e").1);
        assert!(!sort(b"\x1b[?62").1);
        assert!(!sort(b"").1);
    }

    #[test]
    fn whatever_was_typed_early_is_kept_in_order() {
        let (answer, finished) = sort("zo\x1b]11;rgb:0/0/0\x07é\x1b[?6c公\t\x7f\r".as_bytes());
        assert!(finished);
        assert_eq!(answer.background, Some(Rgb::BLACK));
        assert_eq!(typed(&answer), "zoé公⇥⌫⏎");
    }

    #[test]
    fn keys_can_be_read_without_help() {
        let key = |code: KeyCode| Event::Key(code.into());
        for (bytes, events) in [
            (&b"\x1b"[..], vec![key(KeyCode::Esc)]),
            (b"a\x1b", vec![key(KeyCode::Char('a')), key(KeyCode::Esc)]),
            (b"\x1b[I\x1b[A", vec![Event::FocusGained, key(KeyCode::Up)]),
            (
                b"\x1b[3~\r",
                vec![key(KeyCode::Delete), key(KeyCode::Enter)],
            ),
            // The mouse, which says more of the same as soon as it moves.
            (b"\x1b[<35;10;5Mx", vec![key(KeyCode::Char('x'))]),
            (b"\x1b[<35;1", vec![]),
            (b"\xff\x00", vec![]),
        ] {
            assert_eq!(decode(bytes), events, "{bytes:?}");
        }
    }

    #[test]
    fn nonsense_is_survived() {
        for reply in [
            &b"\x1b]11;rgb:zz/zz/zz\x07\x1b[?6c"[..],
            b"\x1b]11;\x07",
            b"\x1b]11;#12345\x07",
            b"\x1b",
            b"\xff\xfe\x1b[?6c",
            b"\x1b]11;rgb:1/2\x1b",
        ] {
            assert_eq!(sort(reply).0.background, None);
        }
    }

    #[test]
    fn the_older_convention_is_understood_too() {
        assert_eq!(from_colorfgbg("15;0"), Some(Rgb::BLACK));
        assert_eq!(from_colorfgbg("0;default;15"), Some(Rgb::WHITE));
        assert_eq!(from_colorfgbg("nonsense"), None);
    }
}
