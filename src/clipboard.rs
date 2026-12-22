//! Copying a code to the system clipboard, and taking it back out again.
//!
//! The clipboard is a downgrade in security whichever way it is used: every
//! process running as this user can read it. What it buys is that the code is
//! not retyped by hand, and what this module adds is that it does not sit there
//! for the rest of the day, and that clipboard histories are asked not to keep
//! it.
//!
//! One platform difference drives the design. On X11 and Wayland the clipboard
//! contents belong to the *process that set them* and vanish when it exits, so
//! a program that copies and immediately returns leaves nothing to paste: when
//! neko-auth is about to end there, it has a small process of its own take the
//! code over ([`hand_over`]). On macOS and Windows they stay where they are,
//! and a program that has ended, or been ended, can no longer clear up after
//! itself: there, a small process stands by to do it ([`Held::guard`]).

use std::io::{self, IsTerminal, Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use zeroize::Zeroizing;

use crate::i18n;
use crate::moment::Moment;

/// The hidden subcommand that those processes run.
pub const HOLD: &str = "hold-clipboard";

/// Whether what was copied outlives whoever copied it.
pub const STAYS: bool = cfg!(any(target_os = "macos", windows));

/// Nothing this program copies is anywhere near as long.
const LONGEST: u64 = 64 * 1024;

/// Something this program put on the clipboard.
pub struct Held {
    clipboard: arboard::Clipboard,
    text: Zeroizing<String>,
    /// Where the system's count of changes stood just afterwards.
    change: Option<u64>,
}

impl Held {
    pub fn copy(text: &str) -> Result<Held> {
        let mut clipboard =
            arboard::Clipboard::new().with_context(i18n::err_clipboard_unavailable)?;
        set(&mut clipboard, text).with_context(i18n::err_clipboard_write)?;
        Ok(Held {
            clipboard,
            text: Zeroizing::new(text.to_string()),
            change: change_count(),
        })
    }

    /// Whether something else has been copied since.
    pub fn is_replaced(&mut self) -> bool {
        match (self.change, change_count()) {
            (Some(ours), Some(now)) => ours != now,
            _ => match self.clipboard.get_text() {
                Ok(current) => *Zeroizing::new(current) != *self.text,
                Err(_) => true,
            },
        }
    }

    /// Takes it off the clipboard, unless something else is there by now:
    /// wiping what someone copied a moment ago would be worse than useless.
    /// Returns whether it was taken off.
    pub fn clear(mut self) -> bool {
        !self.is_replaced() && self.clipboard.clear().is_ok()
    }

    /// Has a process of its own clear the clipboard after `timeout`, unless
    /// something else has been copied by then. It works even if this process
    /// is killed, or crashes.
    ///
    /// `None` if there is no telling what is on the clipboard without reading
    /// it, or if the process did not start.
    pub fn guard(&self, timeout: Duration) -> Option<Guard> {
        let change = self.change?;
        let mut child = helper()
            .ok()?
            .arg(whole_seconds(timeout))
            .arg(change.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .ok()?;
        Some(Guard(thread::spawn(move || {
            let _ = child.wait();
        })))
    }
}

/// A process that is going to clear the clipboard.
pub struct Guard(JoinHandle<()>);

impl Guard {
    pub fn is_on_duty(&self) -> bool {
        !self.0.is_finished()
    }
}

/// Copies text, asking clipboard managers and cloud clipboards to leave it be.
fn set(clipboard: &mut arboard::Clipboard, text: &str) -> Result<(), arboard::Error> {
    let set = clipboard.set();
    #[cfg(target_os = "macos")]
    let set = arboard::SetExtApple::exclude_from_history(set);
    #[cfg(windows)]
    let set = {
        use arboard::SetExtWindows;
        set.exclude_from_monitoring()
            .exclude_from_cloud()
            .exclude_from_history()
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let set = arboard::SetExtLinux::exclude_from_history(set);
    set.text(text)
}

/// A number the system changes whenever anything is copied, by anyone.
///
/// Preferred over reading the clipboard back, which on recent systems asks the
/// user for permission — and rightly, since what is there by then may be
/// somebody else's secret.
#[cfg(target_os = "macos")]
fn change_count() -> Option<u64> {
    let count = objc2_app_kit::NSPasteboard::generalPasteboard().changeCount();
    u64::try_from(count).ok()
}

#[cfg(windows)]
fn change_count() -> Option<u64> {
    // SAFETY: takes no arguments and cannot fail; it returns zero when this
    // window station has no clipboard to count.
    let count = unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() };
    (count != 0).then(|| u64::from(count))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn change_count() -> Option<u64> {
    None
}

/// This program again, with nothing to do but look after the clipboard.
fn helper() -> io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    command.arg(HOLD).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
        keep_streams();
    }
    Ok(command)
}

/// Sees to it that a helper is not handed this program's streams on top of its
/// own. A script that reads the output would not get to the end of it before
/// the helper is done.
#[cfg(windows)]
fn keep_streams() {
    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    for stream in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: takes a mark off a handle of this process, and fails if there
        // is no such handle.
        unsafe { SetHandleInformation(GetStdHandle(stream), HANDLE_FLAG_INHERIT, 0) };
    }
}

/// How a timeout is written on the helper's command line. Zero is for ever.
fn whole_seconds(timeout: Duration) -> String {
    timeout.as_secs().max(1).to_string()
}

/// Copies `text` from a process that outlives this one, and clears it after
/// `timeout`. Returns once it is ready to be pasted.
///
/// The text goes over a pipe. Command lines are visible to every process on
/// the machine.
pub fn hand_over(text: &str, timeout: Option<Duration>) -> Result<()> {
    const PATIENCE: Duration = Duration::from_secs(3);

    let mut child = helper()?
        .arg(timeout.map_or("0".to_string(), whole_seconds))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else {
        bail!("{}", i18n::err_clipboard_unavailable());
    };
    let sent = stdin.write_all(text.as_bytes());
    drop(stdin);

    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let _ = sender.send(stdout.read_exact(&mut [0u8; 1]).is_ok());
    });
    if sent.is_ok() && receiver.recv_timeout(PATIENCE) == Ok(true) {
        return Ok(());
    }
    let _ = child.kill();
    let _ = child.wait();
    bail!("{}", i18n::err_clipboard_unavailable())
}

/// The other end of [`hand_over`]: reads the text, copies it, says so, and
/// stays until it is time to clear it or something else has been copied.
pub fn hold(timeout: Option<Duration>) -> Result<()> {
    leave_session();

    let mut text = Zeroizing::new(String::new());
    io::stdin().take(LONGEST).read_to_string(&mut text)?;
    let mut held = Held::copy(&text)?;
    drop(text);

    let mut out = io::stdout();
    out.write_all(b"1")?;
    out.flush()?;

    if lasts(timeout.unwrap_or(Duration::MAX), || held.is_replaced()) {
        held.clear();
    }
    Ok(())
}

/// The other end of [`Held::guard`]. `change` is what the system's count of
/// changes has to be for the clipboard to be this program's to clear.
pub fn stand_guard(change: u64, timeout: Duration) -> Result<()> {
    leave_session();
    if lasts(timeout, || change_count() != Some(change)) {
        arboard::Clipboard::new()?.clear()?;
    }
    Ok(())
}

/// Out of the terminal's session, so that closing the window does not take
/// this process along before it has cleared up.
fn leave_session() {
    #[cfg(unix)]
    let _ = rustix::process::setsid();
}

/// Waits for the time to be up. `false` if something else has been copied
/// before that.
fn lasts(timeout: Duration, mut is_replaced: impl FnMut() -> bool) -> bool {
    const GLANCE: Duration = Duration::from_millis(400);
    let started = Moment::now();
    while !is_replaced() {
        let left = timeout.saturating_sub(started.elapsed());
        if left.is_zero() {
            return true;
        }
        thread::sleep(left.min(GLANCE));
    }
    false
}

/// Copies `text` for a command that is about to finish.
///
/// `waiting` is called only if this process has to stay to clear it up, which
/// is better explained before the wait than after it.
pub fn copy_and_leave(
    text: &str,
    timeout: Option<Duration>,
    waiting: impl FnOnce(Duration),
) -> Result<()> {
    if !STAYS && hand_over(text, timeout).is_ok() {
        return Ok(());
    }
    let mut held = Held::copy(text)?;
    let Some(timeout) = timeout else {
        return Ok(());
    };
    if held.guard(timeout).is_none() {
        waiting(timeout);
        if lasts(timeout, || held.is_replaced()) {
            held.clear();
        }
    }
    Ok(())
}

/// Whether the clipboard worth writing to is on another machine.
///
/// Over SSH the user's clipboard is where their terminal is. X11 forwarding is
/// the exception: there, the ordinary clipboard already reaches it.
pub fn is_remote() -> bool {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let forwarded = cfg!(all(unix, not(target_os = "macos"))) && set("DISPLAY");
    (set("SSH_CONNECTION") || set("SSH_TTY")) && !forwarded
}

/// The escape sequence that asks a terminal to copy `text` itself.
pub fn terminal_sequence(text: &str) -> Zeroizing<String> {
    let encoded = Zeroizing::new(data_encoding::BASE64.encode(text.as_bytes()));
    Zeroizing::new(format!("\x1b]52;c;{}\x07", *encoded))
}

/// Has the terminal copy `text`, wherever the output of this program goes.
pub fn copy_by_terminal(text: &str) -> io::Result<()> {
    let sequence = terminal_sequence(text);
    let send = |out: &mut dyn Write| {
        out.write_all(sequence.as_bytes())?;
        out.flush()
    };
    if io::stdout().is_terminal() {
        return send(&mut io::stdout());
    }
    if io::stderr().is_terminal() {
        return send(&mut io::stderr());
    }
    #[cfg(unix)]
    return send(&mut std::fs::File::options().write(true).open("/dev/tty")?);
    #[cfg(not(unix))]
    Err(io::ErrorKind::NotFound.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Nothing here touches the real clipboard: tests run on machines where
    // somebody is in the middle of copying something.

    #[test]
    fn terminals_are_asked_in_base64() {
        assert_eq!(*terminal_sequence("482913"), "\x1b]52;c;NDgyOTEz\x07");
    }

    #[test]
    fn a_code_is_cleared_when_its_time_is_up() {
        let started = Moment::now();
        assert!(lasts(Duration::from_millis(60), || false));
        assert!(started.elapsed() >= Duration::from_millis(60));
    }

    #[test]
    fn whatever_was_copied_since_is_left_alone() {
        let mut looks = 0;
        let replaced = || {
            looks += 1;
            looks > 1
        };
        // Not even a timeout nobody could wait for is too long to count with.
        assert!(!lasts(Duration::MAX, replaced));
        assert!(!lasts(Duration::ZERO, || true));
    }

    #[test]
    fn a_timeout_never_turns_into_for_ever() {
        assert_eq!(whole_seconds(Duration::from_millis(10)), "1");
        assert_eq!(whole_seconds(Duration::from_secs(15)), "15");
    }
}
