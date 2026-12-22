//! The full-screen panel, driven the way a person would: through a terminal.
//!
//! `NEKO_AUTH_HOME` keeps these away from any real vault, and pretending to be
//! on the far end of an SSH connection keeps them away from the clipboard: the
//! code is then handed to the terminal, which here is the test.

#![cfg(all(unix, feature = "clipboard"))]

use std::ffi::OsStr;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, ExitStatus};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use neko_auth::otp::uri::OtpAuth;
use neko_auth::otp::{self, now};
use rustix::event::{poll, PollFd, PollFlags};
use rustix::fs::{Mode, OFlags};
use rustix::io::FdFlags;
use rustix::process::{ioctl_tiocsctty, kill_process, setsid, Pid, Signal};
use rustix::pty::{grantpt, openpt, ptsname, unlockpt, OpenptFlags};
use rustix::termios::{tcsetwinsize, Winsize};
use signal_hook::consts::SIGHUP;
use tempfile::TempDir;

const EMAIL: &str = "zoe@example.com";
const PASSWORD: &str = "correct-horse-battery";
const ACCOUNTS: &str = "\
otpauth://totp/GitHub:zoe%40example.com?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=GitHub
otpauth://totp/GitLab:ops%40example.com?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP&issuer=GitLab
";

const COLUMNS: usize = 80;
const ROWS: usize = 24;
/// Unoptimised, checking a password takes seconds.
const PATIENCE: Duration = Duration::from_secs(60);

fn vault() -> TempDir {
    let home = tempfile::tempdir().unwrap();
    let list = home.path().join("accounts.txt");
    std::fs::write(&list, ACCOUNTS).unwrap();
    elsewhere(
        home.path(),
        &["init", "--kdf-profile", "interactive"],
        &format!("{EMAIL}\n{PASSWORD}\n{PASSWORD}\n"),
    );
    elsewhere(
        home.path(),
        &["import", "file", list.to_str().unwrap()],
        &format!("{EMAIL}\n{PASSWORD}\n"),
    );
    configure(home.path(), "");
    home
}

fn configure(home: &Path, more: &str) {
    let config = format!("animations = false\n{more}\n");
    std::fs::write(home.join("config.toml"), config).unwrap();
}

/// Runs a one-shot command, the way another window would.
fn elsewhere(home: &Path, args: &[&str], typed: &str) {
    let mut command = assert_cmd::Command::cargo_bin("neko-auth").unwrap();
    command.env("NEKO_AUTH_HOME", home).args(args);
    command.write_stdin(typed).assert().success();
}

/// The code of an account at a given time, worked out without the program.
fn code(name: &str, at: u64) -> String {
    let uri = ACCOUNTS.lines().find(|line| line.contains(name)).unwrap();
    let entry = OtpAuth::parse(uri).unwrap();
    let code = otp::generate(&entry.secret, &entry.params, at).unwrap();
    code.as_str().to_string()
}

/// A terminal with the panel running in it. It understands just enough of what
/// it is sent to know what is on the screen.
struct Terminal {
    program: Child,
    /// `None` once the window has been closed.
    keyboard: Option<File>,
    reader: Option<JoinHandle<()>>,
    closing: Arc<AtomicBool>,
    output: Receiver<Vec<u8>>,
    /// Everything the program has written, and how much of it is on screen.
    written: Vec<u8>,
    shown: usize,
    screen: Vec<Vec<char>>,
    cursor: (usize, usize),
}

impl Terminal {
    fn open(home: &Path) -> Terminal {
        Terminal::run(home, &[])
    }

    fn run(home: &Path, args: &[&str]) -> Terminal {
        // A window is only closed once nobody has this end of it any more, so no
        // other program may be started before it is marked as private.
        static OPENING: Mutex<()> = Mutex::new(());
        let opening = OPENING.lock().unwrap_or_else(|e| e.into_inner());
        let ours = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        rustix::io::fcntl_setfd(&ours, FdFlags::CLOEXEC).unwrap();
        grantpt(&ours).unwrap();
        unlockpt(&ours).unwrap();
        let name = ptsname(&ours, Vec::new()).unwrap();
        let name = Path::new(OsStr::from_bytes(name.as_bytes()));
        let theirs = rustix::fs::open(name, OFlags::RDWR | OFlags::NOCTTY, Mode::empty()).unwrap();
        let size = Winsize {
            ws_row: ROWS as u16,
            ws_col: COLUMNS as u16,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        tcsetwinsize(&theirs, size).unwrap();

        let mut command = Command::new(env!("CARGO_BIN_EXE_neko-auth"));
        command
            .args(args)
            .env("NEKO_AUTH_HOME", home)
            .env("TERM", "xterm-256color")
            .env("LANG", "en_US.UTF-8")
            .env("SSH_CONNECTION", "192.0.2.1 1 192.0.2.2 22")
            .env_remove("LC_ALL")
            .env_remove("LC_MESSAGES")
            .env_remove("DISPLAY")
            .stdin(theirs.try_clone().unwrap())
            .stdout(theirs.try_clone().unwrap())
            .stderr(theirs);
        // SAFETY: only makes system calls that are allowed between `fork` and
        // `exec`. They keep the program away from the terminal, if any, that
        // the tests themselves run in.
        unsafe {
            command.pre_exec(|| {
                setsid()?;
                ioctl_tiocsctty(rustix::stdio::stdin())?;
                Ok(())
            });
        }
        let program = command.spawn().unwrap();
        drop(opening);
        // Closes our copies of its side, so that its end is the end of the
        // output as well.
        drop(command);

        let keyboard = File::from(ours);
        let mut reader = keyboard.try_clone().unwrap();
        let (sender, output) = mpsc::channel();
        let closing = Arc::new(AtomicBool::new(false));
        let closed = closing.clone();
        let reader = std::thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            while !closed.load(Ordering::Relaxed) {
                let mut waiting = [PollFd::new(&reader, PollFlags::IN)];
                if poll(&mut waiting, 20) == Ok(0) {
                    continue;
                }
                match reader.read(&mut buffer) {
                    Ok(count @ 1..) if sender.send(buffer[..count].to_vec()).is_ok() => {}
                    _ => break,
                }
            }
        });
        Terminal {
            program,
            keyboard: Some(keyboard),
            reader: Some(reader),
            closing,
            output,
            written: Vec::new(),
            shown: 0,
            screen: vec![vec![' '; COLUMNS]; ROWS],
            cursor: (0, 0),
        }
    }

    fn unlocked(home: &Path) -> Terminal {
        let mut terminal = Terminal::open(home);
        terminal.wait_for("Password");
        terminal.press(EMAIL);
        terminal.press("\r");
        terminal.press(PASSWORD);
        terminal.press("\r");
        terminal.wait_for("GitLab");
        terminal
    }

    // -- the user ----------------------------------------------------------

    fn press(&mut self, keys: &str) {
        let keyboard = self.keyboard.as_mut().unwrap();
        keyboard.write_all(keys.as_bytes()).unwrap();
    }

    /// Types something and then presses Enter, which nobody does all at once.
    fn enter(&mut self, words: &str) {
        self.press(words);
        std::thread::sleep(Duration::from_millis(150));
        self.press("\r");
    }

    fn click(&mut self, place: (usize, usize)) {
        self.press(&click(place));
    }

    /// Closes the window with the program still in it.
    fn close(&mut self) {
        self.closing.store(true, Ordering::Relaxed);
        self.reader.take().unwrap().join().unwrap();
        self.keyboard = None;
    }

    /// Waits until `words` are on the screen, and says where.
    fn wait_for(&mut self, words: &str) -> (usize, usize) {
        self.wait(words, |terminal| terminal.find(words))
    }

    /// The digits in the bottom line of the card whose top line is at `place`.
    fn digits(&self, (x, y): (usize, usize)) -> String {
        let line = self.screen[y + 2][x..].iter();
        let line = line.take_while(|c| c.is_ascii_digit() || **c == ' ');
        line.filter(|c| **c != ' ').take(6).collect()
    }

    /// What the terminal has been asked to copy, the latest last.
    fn copied(&self) -> Vec<String> {
        let written = String::from_utf8_lossy(&self.written);
        let requests = written.split("\x1b]52;c;").skip(1);
        let encoded = requests.filter_map(|rest| rest.split_once('\x07'));
        encoded
            .map(|(encoded, _)| data_encoding::BASE64.decode(encoded.as_bytes()).unwrap())
            .map(|text| String::from_utf8(text).unwrap())
            .collect()
    }

    /// Waits for something else to be copied, and checks that it is the code of
    /// this account.
    fn wait_for_copy_of(&mut self, name: &str, already: usize, since: u64) {
        let copied = self.wait("a copy", |terminal| {
            terminal.copied().into_iter().nth(already)
        });
        // The thirty seconds may have been over in between.
        let codes = [code(name, since), code(name, now())];
        assert!(codes.contains(&copied), "{copied} is not of {name}");
    }

    fn wait_for_end(&mut self) -> ExitStatus {
        let status = self.wait("the end", |terminal| terminal.program.try_wait().unwrap());
        // Its last words may still be on their way.
        while let Ok(more) = self.output.recv_timeout(Duration::from_secs(5)) {
            self.written.extend(more);
        }
        status
    }

    // -- the screen --------------------------------------------------------

    fn wait<T>(&mut self, what: &str, mut look: impl FnMut(&mut Terminal) -> Option<T>) -> T {
        let started = Instant::now();
        loop {
            while let Ok(more) = self.output.try_recv() {
                self.written.extend(more);
            }
            self.catch_up();
            if let Some(found) = look(self) {
                return found;
            }
            assert!(
                started.elapsed() < PATIENCE,
                "never saw {what}:\n{}",
                self.text()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn text(&self) -> String {
        let lines = self.screen.iter().map(|line| line.iter().collect());
        lines.collect::<Vec<String>>().join("\n")
    }

    fn find(&self, words: &str) -> Option<(usize, usize)> {
        let words: Vec<char> = words.chars().collect();
        self.screen.iter().enumerate().find_map(|(y, line)| {
            let x = line.windows(words.len()).position(|seen| seen == words)?;
            Some((x, y))
        })
    }

    /// Puts on the screen whatever has been written since.
    fn catch_up(&mut self) {
        while let Some(length) = next(&self.written[self.shown..]) {
            let piece = self.written[self.shown..self.shown + length].to_vec();
            self.shown += length;
            let piece = String::from_utf8(piece).unwrap();
            if let Some(sequence) = piece.strip_prefix("\x1b[") {
                self.obey(sequence);
            } else if !piece.starts_with(|c: char| c.is_control()) {
                let (x, y) = self.cursor;
                if let Some(cell) = self.screen.get_mut(y).and_then(|line| line.get_mut(x)) {
                    *cell = piece.chars().next().unwrap();
                }
                self.cursor.0 += 1;
            }
        }
    }

    fn obey(&mut self, sequence: &str) {
        if sequence == "c" {
            self.answer();
        } else if let Some(place) = sequence.strip_suffix('H') {
            let mut numbers = place.split(';').map(|n| n.parse().unwrap_or(1));
            let mut next = || numbers.next().unwrap_or(1) - 1;
            let row = next();
            self.cursor = (next(), row);
        } else if sequence == "2J" {
            self.screen = vec![vec![' '; COLUMNS]; ROWS];
        }
    }
}

impl Terminal {
    /// Says what kind of terminal it is, a little at a time, the way it may
    /// arrive over a network.
    fn answer(&mut self) {
        let Some(keyboard) = &mut self.keyboard else {
            return;
        };
        for piece in "\x1b[?62;22c".as_bytes().chunks(1) {
            let _ = keyboard.write_all(piece);
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

/// What a terminal sends for a click.
fn click((x, y): (usize, usize)) -> String {
    let (column, row) = (x + 1, y + 1);
    format!("\x1b[<0;{column};{row}M\x1b[<0;{column};{row}m")
}

/// How long the first character or escape sequence is, once it is complete.
fn next(written: &[u8]) -> Option<usize> {
    match written {
        [0x1b, b'[', rest @ ..] => {
            let end = rest.iter().position(|byte| (0x40..=0x7e).contains(byte))?;
            Some(end + 3)
        }
        [0x1b, b']', rest @ ..] => {
            let bell = rest.iter().position(|byte| *byte == 0x07).map(|at| at + 3);
            let other = rest.windows(2).position(|pair| pair == b"\x1b\\");
            match (bell, other.map(|at| at + 4)) {
                (Some(bell), Some(other)) => Some(bell.min(other)),
                (bell, other) => bell.or(other),
            }
        }
        [0x1b, _, ..] => Some(2),
        [0x1b] | [] => None,
        [first, ..] => {
            let length = match first {
                0x00..=0x7f => 1,
                0xc0..=0xdf => 2,
                0xe0..=0xef => 3,
                _ => 4,
            };
            (written.len() >= length).then_some(length)
        }
    }
}

#[test]
fn clicking_a_card_copies_the_code_on_it() {
    let home = vault();
    let mut terminal = Terminal::unlocked(home.path());
    for (already, name) in ["GitHub", "GitLab"].into_iter().enumerate() {
        let card = terminal.wait_for(name);
        let since = now();
        let shown = terminal.digits(card);
        assert!(
            [since, since - 1].iter().any(|at| code(name, *at) == shown),
            "{}",
            terminal.text()
        );
        terminal.click(card);
        terminal.wait_for_copy_of(name, already, since);
    }
}

#[test]
fn searching_and_enter_copy_a_code_and_locking_hides_them_all() {
    let home = vault();
    let mut terminal = Terminal::unlocked(home.path());
    terminal.press("gitl");
    terminal.wait("only GitLab", |terminal| {
        let gone = terminal.find("GitHub").is_none();
        (gone && terminal.find("GitLab").is_some()).then_some(())
    });
    let since = now();
    terminal.press("\r");
    terminal.wait_for_copy_of("GitLab", 0, since);

    terminal.press("\x15");
    terminal.enter("/lock");
    terminal.wait_for("Password");
    assert_eq!(terminal.find("GitLab"), None, "{}", terminal.text());
}

#[test]
fn a_click_means_the_card_that_was_there_to_be_seen() {
    let home = vault();
    let mut terminal = Terminal::unlocked(home.path());
    let (first, second) = (terminal.wait_for("GitHub"), terminal.wait_for("GitLab"));
    let login = format!("{EMAIL}\n{PASSWORD}\n");
    elsewhere(home.path(), &["rm", "GitHub"], &format!("{login}y\n"));

    // Now that GitHub is gone, GitLab belongs in its place. The click that
    // brings the window to the front comes too soon for anyone to have seen
    // that.
    let since = now();
    terminal.press(&format!("\x1b[I{}", click(second)));
    terminal.wait_for_copy_of("GitLab", 0, since);
    terminal.wait("GitLab in the place of GitHub", |terminal| {
        (terminal.find("GitLab") == Some(first)).then_some(())
    });
}

#[test]
fn an_account_deleted_elsewhere_leaves_nothing_to_click() {
    let home = vault();
    let mut terminal = Terminal::unlocked(home.path());
    let (first, second) = (terminal.wait_for("GitHub"), terminal.wait_for("GitLab"));
    let login = format!("{EMAIL}\n{PASSWORD}\n");
    elsewhere(home.path(), &["rm", "GitLab"], &format!("{login}y\n"));

    // What could be seen when it was clicked is what is copied, but the panel
    // does not keep quiet about the account being gone.
    let since = now();
    terminal.press(&format!("\x1b[I{}", click(second)));
    terminal.wait_for_copy_of("GitLab", 0, since);
    terminal.wait_for("No longer in the vault: GitLab");
    terminal.wait("the card to go", |terminal| {
        terminal.find("ops@example.com").is_none().then_some(())
    });

    let since = now();
    terminal.click(second);
    terminal.click(first);
    terminal.wait_for_copy_of("GitHub", 1, since);
    assert_eq!(terminal.copied().len(), 2);
}

#[test]
fn what_changed_behind_a_dialog_shows_once_it_is_closed() {
    let home = vault();
    let mut terminal = Terminal::unlocked(home.path());
    terminal.press("?");
    terminal.wait_for("Help");
    let login = format!("{EMAIL}\n{PASSWORD}\n");
    elsewhere(home.path(), &["rm", "GitLab"], &format!("{login}y\n"));

    terminal.press("\x1b[I");
    std::thread::sleep(Duration::from_millis(150));
    terminal.press("\x1b");
    terminal.wait_for("1 account ");
    terminal.wait_for("GitHub");
    assert_eq!(terminal.find("GitLab"), None, "{}", terminal.text());
}

#[test]
fn what_is_pasted_is_not_carried_out() {
    let home = vault();
    let mut terminal = Terminal::unlocked(home.path());
    // Without the marks that tell a paste from typing, as on Windows.
    terminal.press("/rm github\ry\r");
    terminal.wait_for("/rm github");
    terminal.press("\x1b");
    terminal.wait_for("type to search");
    terminal.wait_for("GitHub");

    let login = format!("{EMAIL}\n{PASSWORD}\n");
    elsewhere(home.path(), &["get", "GitHub"], &login);
}

#[test]
fn half_an_escape_sequence_does_not_keep_the_vault_open() {
    let home = vault();
    configure(home.path(), "idle_lock_seconds = 2");
    let mut terminal = Terminal::unlocked(home.path());
    terminal.press("\x1b[");
    terminal.wait_for("Password");
}

#[test]
fn half_a_paste_does_not_keep_the_program_from_ending() {
    let home = vault();
    let mut terminal = Terminal::unlocked(home.path());
    terminal.press("\x1b[200~and then nothing");
    std::thread::sleep(Duration::from_millis(300));
    kill_process(Pid::from_child(&terminal.program), Signal::Term).unwrap();
    let status = terminal.wait_for_end();
    assert!(status.success(), "had to be stopped: {status}");
}

#[test]
fn closing_the_window_ends_the_program() {
    let home = vault();
    let mut terminals = [(); 3].map(|()| Terminal::unlocked(home.path()));
    let [idle, asking, busy] = &mut terminals;
    asking.enter("/add");
    asking.wait_for("Add account");
    busy.enter("/lock");
    busy.wait_for("Password");
    busy.enter(EMAIL);
    busy.enter(PASSWORD);
    busy.wait_for("unlocking");

    idle.close();
    asking.close();
    busy.close();
    for terminal in [idle, asking] {
        let status = terminal.wait_for_end();
        assert!(status.success(), "crashed: {status}");
    }
    // Checking a password cannot be cut short. A computer with so much else to
    // do that it takes longer than the program is prepared to wait for has it
    // end the way the system meant it to.
    let status = busy.wait_for_end();
    let in_time = status.success();
    assert!(
        in_time || status.signal() == Some(SIGHUP),
        "crashed: {status}"
    );
}

#[test]
fn over_ssh_a_single_code_is_copied_by_the_terminal() {
    let home = vault();
    let mut terminal = Terminal::run(home.path(), &["get", "GitHub", "--copy"]);
    terminal.wait_for("Email:");
    terminal.press(&format!("{EMAIL}\r"));
    terminal.wait_for("password:");
    let since = now();
    terminal.press(&format!("{PASSWORD}\r"));
    terminal.wait_for_copy_of("GitHub", 0, since);
    terminal.wait("a word about clearing it", |terminal| {
        let written = String::from_utf8_lossy(&terminal.written);
        written.contains("won't be cleared").then_some(())
    });
    assert!(terminal.wait_for_end().success());
}

#[test]
fn leaving_puts_the_terminal_back_as_it_was() {
    let home = vault();
    let mut terminal = Terminal::unlocked(home.path());
    terminal.press("\x1b");
    terminal.wait_for("Press Esc again");
    terminal.press("\x1b");
    assert!(terminal.wait_for_end().success());

    let written = String::from_utf8_lossy(&terminal.written).into_owned();
    for (on, off) in [
        ("\x1b[?1049h", "\x1b[?1049l"),
        ("\x1b[?1000h", "\x1b[?1000l"),
        ("\x1b[?2004h", "\x1b[?2004l"),
    ] {
        let last = |sequence| written.rfind(sequence).expect(sequence);
        assert!(last(on) < last(off), "{on:?} was never undone");
    }
}
