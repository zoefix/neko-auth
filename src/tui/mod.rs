//! The full-screen panel: every code in view, each a press away from being
//! copied.

mod board;
mod canvas;
mod card;
mod cat;
mod chrome;
mod clip;
mod codes;
mod command;
mod door;
mod events;
mod flows;
pub(crate) mod form;
mod grid;
mod input;
mod menu;
mod motion;
mod parse;
pub(crate) mod print;
mod screen;
mod stage;
mod stop;
pub mod term;
mod theme;

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Position, Rect};
use zeroize::Zeroizing;

use crate::app::App;
use crate::config::Config;
use crate::moment::Moment;
use crate::otp::{self, OtpKind};
use crate::vault::{Account, Vault};
use crate::{i18n, ops, paths, text};

use board::{Board, Scene, Step};
use canvas::{inset, lead, Canvas, Target};
use cat::Eyes;
use chrome::{Clock, Hint, Layout, Toast, SMALLEST};
use clip::Clip;
use codes::{Codes, Reading};
use command::{Command, Line};
use door::{Door, Entry};
use events::is_activity;
use flows::new_account;
use form::{Form, Room, Tone};
use input::Input;
use menu::Menu;
use motion::Glide;
use screen::{Screen, FRAME};
use stage::Stage;

pub use theme::Appearance;

/// How far the cards recede behind a dialog.
const BEHIND: f32 = 0.66;

/// How long to leave the cards as they are once the window has the focus. The
/// click that brought it to the front may still be on its way, and is meant for
/// what was there to be seen.
const FIRST_LOOK: Duration = Duration::from_millis(250);

/// What the panel needs to begin.
pub struct Start {
    pub vault_path: PathBuf,
    pub config: Config,
    pub config_path: PathBuf,
    /// Something to search for straight away.
    pub search: String,
}

/// Whether there is a terminal here that the panel could be drawn on.
pub fn is_possible() -> bool {
    use std::io::IsTerminal;
    let dumb = std::env::var_os("TERM").is_some_and(|term| term == "dumb");
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal() && !dumb
}

/// Runs the panel until the person leaves.
pub fn run(start: Start) -> Result<()> {
    let config = start.config;
    let mut screen = Screen::open(config.appearance(), config.animations)?;
    let mut clip = Clip::new(config.clipboard_timeout());

    let vault = if Vault::exists(&start.vault_path) {
        Vault::open(&start.vault_path, config.idle_timeout())?
    } else {
        let mut door = Door::new(&mut screen, &mut clip);
        let Some(vault) = door::welcome(&mut door, &start.vault_path, &config)? else {
            return Ok(());
        };
        vault.set_idle_timeout(config.idle_timeout());
        config.save(&start.config_path)?;
        vault
    };

    let mut panel = Panel {
        screen,
        clip,
        app: App {
            vault,
            config,
            config_path: start.config_path,
        },
        board: Board::new(),
        codes: Codes::default(),
        line: Input::new(&start.search),
        popup: None,
        toast: None,
        hover: None,
        behind: Glide::default(),
        moving: false,
        drawn: Instant::now(),
        stirred: Moment::now(),
        leaving: None,
        look_again: None,
        trouble: None,
        layout: None,
        entered: false,
        locked_by_hand: false,
        done: false,
    };
    let result = panel.live();
    panel.close();
    result
}

enum Popup {
    /// Follows what is typed after the slash.
    Commands(Menu),
    /// What can be done with the chosen account.
    Actions(Menu),
}

pub struct Panel {
    screen: Screen,
    clip: Clip,
    app: App,
    board: Board,
    codes: Codes,
    /// What is typed at the bottom: a search, or a command after a slash.
    line: Input,
    popup: Option<Popup>,
    toast: Option<Toast>,
    hover: Option<Target>,
    /// How far the cards have receded, on their way there or back.
    behind: Glide,
    /// Whether anything in the last frame was still on its way somewhere.
    moving: bool,
    drawn: Instant,
    /// When someone was last known to be there.
    stirred: Moment,
    /// What says how to leave, once that has been asked for. Asking again while
    /// it is there means it.
    leaving: Option<Toast>,
    /// When to see whether another window has changed anything.
    look_again: Option<Instant>,
    /// Why the accounts cannot be read, if they cannot.
    trouble: Option<String>,
    /// Where everything went in the last frame. `None` if the window was too
    /// small to show anything.
    layout: Option<Layout>,
    /// Whether the vault has been open at all since the start.
    entered: bool,
    locked_by_hand: bool,
    done: bool,
}

impl Panel {
    fn live(&mut self) -> Result<()> {
        if self.app.vault.is_unlocked() {
            self.enter();
        }
        while !self.done && !self.screen.should_stop() {
            if !self.app.vault.is_unlocked() {
                if !self.let_in()? {
                    break;
                }
                continue;
            }
            self.pass_time();
            self.draw();
            self.listen()?;
        }
        Ok(())
    }

    /// Leaves nothing behind but what was just copied, and that only for as
    /// long as it was going to be there anyway.
    fn close(&mut self) {
        self.clip.leave();
        self.app.vault.lock();
        self.app.vault.close();
    }

    // -- coming in ---------------------------------------------------------

    /// Shows the way in until the vault is open. `false` if the person left.
    fn let_in(&mut self) -> Result<bool> {
        self.screen.events.set_wary(false);
        let by_hand = std::mem::take(&mut self.locked_by_hand);
        let reason = (self.entered && !by_hand)
            .then(|| flows::idle_reason(self.app.config.idle_lock_seconds));
        if self.entered {
            self.forget();
        }

        let mut door = Door::new(&mut self.screen, &mut self.clip);
        let hide_email = self.app.config.hide_email;
        match door::unlock(&mut door, &mut self.app.vault, hide_email, reason)? {
            Entry::Left => Ok(false),
            Entry::Open => {
                self.enter();
                Ok(true)
            }
            Entry::Suspicious => {
                self.enter();
                self.raise_suspicion()?;
                Ok(true)
            }
        }
    }

    fn enter(&mut self) {
        self.entered = true;
        self.screen.events.set_wary(true);
        self.stir();
        self.reload();
        self.board.open();
        self.sync_line();
        self.warn_about_file();
    }

    /// Drops everything that says what is in the vault.
    fn forget(&mut self) {
        self.board.clear();
        self.codes.clear();
        self.line.clear();
        self.popup = None;
        self.toast = None;
        self.hover = None;
        self.leaving = None;
        self.look_again = None;
        self.trouble = None;
    }

    fn warn_about_file(&mut self) {
        let vault = &self.app.vault;
        let warning = paths::close_to_others(vault.path())
            .or_else(|| paths::permission_warning(vault.path()))
            .or_else(|| (!vault.wal_active).then(i18n::wal_warning_startup));
        if let Some(warning) = warning {
            self.say(Tone::Heed, warning);
        }
    }

    pub fn reload(&mut self) {
        self.look_again = None;
        match self.app.vault.list() {
            Ok(accounts) => {
                self.trouble = None;
                self.codes.keep_only(&accounts);
                if let Some(gone) = self.board.set_accounts(accounts) {
                    self.say(Tone::Heed, account_gone(&gone));
                }
            }
            Err(error) => {
                let trouble = format!("{error:#}");
                self.say(Tone::Danger, trouble.as_str());
                self.trouble = Some(trouble);
            }
        }
    }

    /// An account as it is in the vault now, which another window may have
    /// changed since the cards were drawn.
    pub fn fresh(&mut self, account: &Account) -> Result<Account> {
        self.reload();
        let mut accounts = self.board.accounts().iter();
        accounts
            .find(|candidate| candidate.uuid == account.uuid)
            .cloned()
            .with_context(|| account_gone(account))
    }

    pub fn say(&mut self, tone: Tone, words: impl Into<String>) {
        self.toast = Some(Toast::new(tone, words));
    }

    // -- time --------------------------------------------------------------

    fn pass_time(&mut self) {
        if self.clip.tick() {
            self.say(Tone::Quiet, i18n::clipboard_cleared());
        }
        for toast in [&mut self.toast, &mut self.leaving] {
            toast.take_if(|toast| toast.is_over());
        }
        if self.look_again.is_some_and(|at| at <= Instant::now()) {
            self.reload();
        }
        self.refresh();

        let elapsed = self.drawn.elapsed();
        self.drawn = Instant::now();
        let hovered = match self.hover {
            Some(Target::Card(id)) => Some(id),
            _ => None,
        };
        let motion = self.screen.motion;
        self.moving = self
            .board
            .advance(elapsed, hovered, self.clip.just_copied(), motion);
        self.moving |= self.recede(0.0, elapsed);
        let mut toasts = [&self.toast, &self.leaving].into_iter().flatten();
        self.moving |= toasts.any(Toast::is_moving);
    }

    /// Works out whatever codes have run out.
    fn refresh(&mut self) {
        let now = otp::now();
        let shown = self.board.shown();
        if self.codes.refresh(&self.app.vault, shown, now) {
            // Something no longer decrypts. Most likely that is because
            // another window has deleted it.
            self.reload();
        }
    }

    fn recede(&mut self, goal: f32, elapsed: Duration) -> bool {
        const PACE: Duration = Duration::from_millis(50);
        if !self.screen.motion {
            self.behind = Glide::at(goal);
        }
        self.behind.approach(goal, elapsed, PACE)
    }

    fn until_next_frame(&self) -> Duration {
        const CLOCK: Duration = Duration::from_millis(125);
        let next_second = until_next_second();
        if self.look_again.is_some() {
            FIRST_LOOK
        } else if !self.screen.events.is_watched() || !self.screen.motion {
            next_second
        } else if self.moving {
            FRAME
        } else {
            next_second.min(CLOCK)
        }
    }

    /// How long until the vault locks itself, once that is worth mentioning.
    fn locks_in(&self) -> Option<u64> {
        let timeout = self.app.config.idle_timeout()?;
        let left = timeout.saturating_sub(self.stirred.elapsed()).as_secs();
        (left < 60 && self.stirred.elapsed() > Duration::from_secs(10)).then_some(left)
    }

    // -- listening ---------------------------------------------------------

    fn listen(&mut self) -> Result<()> {
        let mut wait = self.until_next_frame();
        while let Some(event) = self.screen.next_event(wait)? {
            wait = Duration::ZERO;
            if is_activity(&event) {
                self.stir();
            }
            if let Err(error) = self.respond(event) {
                self.say(Tone::Danger, format!("{error:#}"));
            }
            if self.done || !self.app.vault.is_unlocked() {
                break;
            }
        }
        Ok(())
    }

    fn respond(&mut self, event: Event) -> Result<()> {
        match event {
            Event::Key(key) => return self.press(key),
            Event::Paste(text) => return self.paste(&Zeroizing::new(text)),
            Event::Mouse(mouse) => return self.point(mouse),
            Event::FocusGained => self.refocused(),
            Event::FocusLost | Event::Resize(..) => self.hover = None,
        }
        Ok(())
    }

    fn press(&mut self, key: KeyEvent) -> Result<()> {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                self.back_out("Esc");
                return Ok(());
            }
            KeyCode::Char('c') if control => {
                self.back_out("Ctrl+C");
                return Ok(());
            }
            KeyCode::Char('d') if control => {
                self.back_out("Ctrl+D");
                return Ok(());
            }
            KeyCode::Char('l') if control => return self.screen.repaint(),
            _ => {}
        }
        self.move_on();
        if self.layout.is_none() {
            return Ok(());
        }

        match &mut self.popup {
            Some(Popup::Commands(menu)) => match key.code {
                KeyCode::Up | KeyCode::BackTab => {
                    menu.step(false);
                    return Ok(());
                }
                KeyCode::Down => {
                    menu.step(true);
                    return Ok(());
                }
                KeyCode::Tab => {
                    if let Some(name) = menu.completion() {
                        let completed = format!("{name} ");
                        self.line.set(&completed);
                        self.sync_line();
                    }
                    return Ok(());
                }
                KeyCode::Enter => return self.pick(),
                _ => {}
            },
            Some(Popup::Actions(menu)) => {
                match key.code {
                    KeyCode::Up | KeyCode::BackTab => menu.step(false),
                    KeyCode::Down | KeyCode::Tab => menu.step(true),
                    KeyCode::Enter | KeyCode::Char(' ') => return self.pick(),
                    KeyCode::F(2) | KeyCode::Delete => {
                        self.popup = None;
                        return self.press(key);
                    }
                    _ => self.popup = None,
                }
                return Ok(());
            }
            None => {}
        }

        let empty = self.line.is_empty() || self.line.is_spent();
        match key.code {
            KeyCode::Enter => return self.enter_line(),
            KeyCode::Char(' ') if empty => return self.copy_chosen(),
            KeyCode::Char('?') if empty => return self.help(),
            KeyCode::F(1) => return self.help(),
            KeyCode::F(2) => return self.run(Command::Rename, ""),
            KeyCode::Delete if empty => return self.run(Command::Delete, ""),
            KeyCode::Tab => self.open_actions(),
            KeyCode::Left => self.board.step(Step::Left),
            KeyCode::Right => self.board.step(Step::Right),
            KeyCode::Up => self.board.step(Step::Up),
            KeyCode::Down => self.board.step(Step::Down),
            KeyCode::PageUp => self.board.step(Step::PageUp),
            KeyCode::PageDown => self.board.step(Step::PageDown),
            KeyCode::Home => self.board.step(Step::First),
            KeyCode::End => self.board.step(Step::Last),
            _ => {
                if self.line.press(&key) {
                    self.sync_line();
                }
            }
        }
        Ok(())
    }

    /// Takes away what the person can be taken to have seen, now that they are
    /// doing something else.
    fn move_on(&mut self) {
        self.leaving = None;
        self.toast.take_if(|toast| toast.is_old_news());
    }

    /// Undoes the most recent thing, and when there is nothing left to undo,
    /// offers to leave.
    fn back_out(&mut self, key: &str) {
        if let Some(Popup::Actions(_)) = self.popup {
            self.popup = None;
        } else if !self.line.is_empty() {
            self.line.clear();
            self.sync_line();
        } else if self.leaving.is_some() {
            self.done = true;
        } else {
            let again = i18n::press_again(key);
            self.leaving = Some(Toast::new(Tone::Quiet, again));
        }
    }

    fn paste(&mut self, pasted: &str) -> Result<()> {
        if self.layout.is_none() || pasted.trim().is_empty() {
            return Ok(());
        }
        self.move_on();
        self.popup = None;
        if let Some(source) = parse::dropped(pasted) {
            self.line.clear();
            self.sync_line();
            return self.take_in(source);
        }
        let adding = match command::read(self.line.as_str()) {
            Line::Ordered { name, .. } => command::named(name) == Some(Command::Add),
            _ => false,
        };
        if adding && parse::is_key(pasted) {
            return self.run(Command::Add, pasted);
        }
        self.line.insert(pasted);
        self.sync_line();
        self.take_key().unwrap_or(Ok(()))
    }

    /// A key that no account answers to was not meant as a search, and should
    /// not stay there for everyone to read.
    fn take_key(&mut self) -> Option<Result<()>> {
        let typed = self.line.as_str();
        let is_new = self.board.shown_count() == 0 && parse::is_key(typed);
        is_new.then(|| {
            let key = Zeroizing::new(self.line.as_str().to_string());
            self.run(Command::Add, &key)
        })
    }

    fn point(&mut self, mouse: MouseEvent) -> Result<()> {
        let target = self
            .screen
            .last()
            .and_then(|canvas| canvas.hit(mouse.column, mouse.row));
        self.hover = target;
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => return self.click(target),
            MouseEventKind::Down(MouseButton::Right) => {
                if let (None, Some(Target::Card(id))) = (&self.popup, target) {
                    if self.board.choose_id(&id) {
                        self.open_actions();
                    }
                }
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let down = mouse.kind == MouseEventKind::ScrollDown;
                match &mut self.popup {
                    Some(Popup::Commands(menu) | Popup::Actions(menu)) => menu.step(down),
                    None => self.board.scroll_by(if down { 2 } else { -2 }),
                }
            }
            _ => {
                if let (
                    Some(Popup::Commands(menu) | Popup::Actions(menu)),
                    Some(Target::Item(command)),
                ) = (&mut self.popup, target)
                {
                    menu.choose(command);
                }
            }
        }
        Ok(())
    }

    fn click(&mut self, target: Option<Target>) -> Result<()> {
        // Which may be the second Esc.
        if let Some(Target::Key(code, modifiers)) = target {
            return self.press(KeyEvent::new(code, modifiers));
        }
        self.move_on();
        match (&mut self.popup, target) {
            (Some(Popup::Commands(menu) | Popup::Actions(menu)), Some(Target::Item(command))) => {
                if menu.choose(command) {
                    self.run(command, "")
                } else {
                    Ok(())
                }
            }
            (Some(_), Some(Target::Inert)) => Ok(()),
            // Pressing anywhere else closes a menu, and does only that.
            (Some(_), _) => {
                self.popup = None;
                self.line.clear();
                self.sync_line();
                Ok(())
            }
            (None, Some(Target::Card(id))) => self.copy_card(&id),
            (None, Some(Target::Run(command))) => self.run(command, ""),
            (None, Some(Target::Toast)) => {
                self.toast = None;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    // -- the line at the bottom --------------------------------------------

    /// Brings the cards and the menu into step with what has been typed.
    fn sync_line(&mut self) {
        let typed = self.line.as_str();
        self.board.search(command::search_in(typed));
        match command::read(typed) {
            Line::Naming(name) => {
                let account = self.board.chosen().map(shown_short);
                let menu = Menu::commands(name, account.as_deref());
                self.popup = (!menu.is_empty()).then_some(Popup::Commands(menu));
            }
            _ => {
                if matches!(self.popup, Some(Popup::Commands(_))) {
                    self.popup = None;
                }
            }
        }
    }

    fn enter_line(&mut self) -> Result<()> {
        let typed = Zeroizing::new(self.line.as_str().to_string());
        // A file dropped on a terminal that types it out instead of pasting
        // it looks just like a command: it begins with a slash.
        if let Some(source) = parse::dropped(&typed) {
            self.line.clear();
            self.sync_line();
            return self.take_in(source);
        }
        let (name, rest) = match command::read(&typed) {
            Line::Search(_) => return self.take_key().unwrap_or_else(|| self.copy_chosen()),
            Line::Naming(name) => (name, ""),
            Line::Ordered { name, rest } => (name, rest),
        };
        match command::named(name) {
            Some(command) => self.run(command, rest),
            None if name.contains('/') => bail!("{}", i18n::source_not_found()),
            None => bail!("{}", i18n::usage_unknown_command(name)),
        }
    }

    /// Does what is chosen in the menu.
    fn pick(&mut self) -> Result<()> {
        // A name typed out in full means itself, whatever else mentions it.
        if let Line::Naming(name) = command::read(self.line.as_str()) {
            if let Some(command) = command::named(name) {
                return self.run(command, "");
            }
        }
        let chosen = match &self.popup {
            Some(Popup::Commands(menu) | Popup::Actions(menu)) => menu.chosen(),
            None => None,
        };
        match chosen {
            Some(command) => self.run(command, ""),
            None => Ok(()),
        }
    }

    fn open_actions(&mut self) {
        if self.board.chosen().is_none() {
            self.board.choose_nearest();
        }
        self.board.reveal_chosen();
        if let Some(account) = self.board.chosen() {
            let reading = self.codes.read(account, otp::now());
            let menu = Menu::actions(&shown_short(account), reading);
            self.popup = Some(Popup::Actions(menu));
        }
    }

    /// `rest` is whatever was typed after the command's name.
    fn run(&mut self, command: Command, rest: &str) -> Result<()> {
        // Chosen while the search was still on; clearing the line brings the
        // others back around it.
        let account = self.board.chosen().cloned();
        let on_account = |panel: &mut Panel| match &account {
            Some(account) => panel.fresh(account),
            None if !rest.is_empty() => bail!("{}", i18n::nothing_matches(rest)),
            None if panel.board.total() == 0 => bail!("{}", i18n::vault_is_empty()),
            None => {
                panel.board.choose_nearest();
                bail!("{}", i18n::no_such_account())
            }
        };
        self.popup = None;
        self.line.clear();
        self.sync_line();

        match command {
            Command::Copy => {
                let account = on_account(self)?;
                self.copy(&account)
            }
            Command::Next => {
                let account = on_account(self)?;
                let digits = self.use_counter(&account)?;
                self.put_on_clipboard(&account, &digits)
            }
            Command::Search => {
                self.line.set(rest);
                self.sync_line();
                Ok(())
            }
            Command::Details => {
                let account = on_account(self)?;
                self.show_account(&account)
            }
            Command::Rename => {
                let account = on_account(self)?;
                self.rename_account(&account)
            }
            Command::Delete => {
                let account = on_account(self)?;
                self.delete_account(&account)
            }
            Command::Reveal => {
                let account = on_account(self)?;
                self.reveal_account(&account)
            }
            Command::Add => self.add_account(new_account(rest)),
            Command::Import => {
                let (kind, from) = first_word(rest);
                let named = matches!(kind, "uri" | "qr" | "file");
                self.import_accounts(if named { from } else { rest })
            }
            Command::Export => {
                let (kind, to) = first_word(rest);
                let (plain, to) = match kind {
                    "plain" | "plaintext" => (true, to),
                    "encrypted" => (false, to),
                    _ => (parse::is_text(&parse::path(rest)), rest),
                };
                self.export_accounts(plain, Some(to).filter(|to| !to.is_empty()))
            }
            Command::Restore => {
                let path = (!rest.is_empty()).then(|| parse::path(rest));
                self.restore_backup(path.as_deref())
            }
            Command::Settings => match first_word(rest) {
                ("", _) => self.settings("theme"),
                (key, _) if self.app.config.get(key).is_none() => {
                    bail!("{}", i18n::unknown_setting(key))
                }
                (key, "") => {
                    let value = i18n::value_value();
                    bail!("{}", i18n::usage(&format!("/config {key} <{value}>")))
                }
                (key, value) => {
                    self.change_setting(key, value)?;
                    let now = self.app.config.get(key).unwrap_or_default();
                    // In backticks, since it is not a sentence.
                    let saved = i18n::setting_saved(key, &now);
                    self.say(Tone::Good, format!("`{saved}`"));
                    Ok(())
                }
            },
            Command::Language if rest.is_empty() => self.settings("language"),
            Command::Language => {
                self.change_setting("language", rest)?;
                self.say(Tone::Good, i18n::language_switched());
                Ok(())
            }
            Command::Password => self.change_password(),
            Command::Checkup => self.check_up(),
            Command::Lock => {
                self.locked_by_hand = true;
                self.app.vault.lock();
                Ok(())
            }
            Command::Help => self.help(),
            Command::Leave => {
                self.done = true;
                Ok(())
            }
            Command::Retired => {
                self.say(Tone::Quiet, i18n::update_removed());
                Ok(())
            }
        }
    }

    // -- copying -----------------------------------------------------------

    fn copy_chosen(&mut self) -> Result<()> {
        self.board.reveal_chosen();
        match self.board.chosen().cloned() {
            Some(account) => self.copy(&account),
            None => {
                self.board.choose_nearest();
                Ok(())
            }
        }
    }

    /// Copies the code on a card that was pressed, which may have made room for
    /// others since.
    fn copy_card(&mut self, id: &[u8; 16]) -> Result<()> {
        let mut accounts = self.board.accounts().iter();
        let Some(account) = accounts.find(|account| account.uuid == *id).cloned() else {
            bail!("{}", i18n::no_such_account());
        };
        self.board.choose_id(id);
        self.copy(&account)
    }

    /// Copies the code on the card. What is copied is always what can be seen
    /// there, including a counter-based code that has only just been used up:
    /// pressing twice must not quietly use up another.
    fn copy(&mut self, account: &Account) -> Result<()> {
        let now = otp::now();
        if matches!(account.params.kind, OtpKind::Totp { .. }) {
            let one = std::iter::once(account);
            self.codes.refresh(&self.app.vault, one, now);
        }
        let digits = match self.codes.read(account, now) {
            Reading::Live { digits, .. } | Reading::Spent { digits, .. } => {
                Zeroizing::new(digits.to_string())
            }
            Reading::Sealed { .. } => self.use_counter(account)?,
            Reading::Broken => {
                self.fresh(account)?;
                bail!("{}", i18n::card_damaged_about())
            }
        };
        self.put_on_clipboard(account, &digits)
    }

    fn put_on_clipboard(&mut self, account: &Account, digits: &str) -> Result<()> {
        let name = short_name(account);
        self.clip
            .copy(&mut self.screen, Some(account.uuid), name, digits)?;
        self.toast = None;
        // Found and copied: the next thing typed is the next search.
        self.line.spend();
        Ok(())
    }

    /// Uses up a counter-based code, and leaves it on its card for a while.
    fn use_counter(&mut self, account: &Account) -> Result<Zeroizing<String>> {
        let account = self.fresh(account)?;
        if ops::code(&self.app.vault, &account, otp::now()).is_err() {
            bail!("{}", i18n::card_damaged_about());
        }
        let (_, digits) = ops::use_counter(&mut self.app.vault, &account)?;
        self.codes.spent(&account, digits.clone());
        self.reload();
        Ok(digits)
    }

    // -- drawing -----------------------------------------------------------

    fn draw(&mut self) {
        let mut canvas = self.screen.canvas();
        self.paint(&mut canvas);
        if let Some(layout) = &self.layout {
            self.paint_hints(&mut canvas, layout.hints);
        }
        let behind = self.behind.get();
        if behind > 0.0 {
            let everything = canvas.area();
            canvas.sink(everything, behind);
        }
        self.screen.show(canvas);
    }

    fn paint(&mut self, canvas: &mut Canvas) {
        let area = canvas.area();
        self.layout = Layout::of(area);
        let Some(layout) = self.layout else {
            paint_too_small(canvas);
            return;
        };

        let now = since_epoch();
        let clock = Clock::of(self.board.accounts(), now);
        chrome::header(canvas, layout.header, &self.count(), clock);
        chrome::clock(canvas, layout.clock, clock);

        if self.board.shown_count() == 0 {
            self.paint_nothing(canvas, layout.cards);
        } else {
            self.board.arrange(layout.cards);
            let scene = Scene {
                codes: &self.codes,
                now: now.as_secs(),
                motion: self.screen.motion,
            };
            self.board.draw(canvas, layout.cards, &scene);
        }
        self.paint_popup(canvas, &layout);
        self.paint_line(canvas, &layout);
    }

    fn count(&self) -> String {
        let (shown, total) = (self.board.shown_count(), self.board.total());
        if shown == total {
            i18n::account_count(total)
        } else {
            i18n::shown_of(shown, total)
        }
    }

    /// Opens a menu over the cards, which recede to let it be read. The one it
    /// is about stays as it is.
    fn paint_popup(&mut self, canvas: &mut Canvas, layout: &Layout) {
        const ASIDE: f32 = 0.55;
        let about = self
            .board
            .chosen()
            .and_then(|account| canvas.place_of(Target::Card(account.uuid)));
        let above_line = Rect {
            height: layout.line.y - layout.header.y,
            ..layout.header
        };
        // The mark beside the cards says how far down they go.
        let cards = Rect {
            width: above_line.width + 1,
            ..above_line
        };
        match &mut self.popup {
            Some(Popup::Commands(menu)) => {
                canvas.sink(cards, ASIDE);
                menu.draw_above(canvas, above_line);
            }
            Some(Popup::Actions(menu)) => {
                let Some(about) = about else { return };
                for part in around(cards, about) {
                    canvas.sink(part, ASIDE);
                }
                menu.draw_beside(canvas, above_line, about);
            }
            None => {}
        }
    }

    fn paint_line(&mut self, canvas: &mut Canvas, layout: &Layout) {
        let theme = canvas.theme;
        let line = layout.line;
        let typed = text::width(self.line.as_str()) as u16;

        canvas.print(line.x, line.y, "›", theme.gold());
        let x = line.x + 2;
        let room = line.width.saturating_sub(2);

        // Whatever is typed comes first; news gets what is left, within reason.
        let taken = if self.line.is_secret() { 14 } else { typed + 3 };
        let free = room.saturating_sub(taken).max(room / 4);
        let mut used = 0;
        if let Some(toast) = self.leaving.as_ref().or(self.toast.as_ref()) {
            toast.draw(canvas, layout.cards, line, free, self.screen.motion);
            if let Some(place) = canvas.place_of(Target::Toast).filter(|p| p.y == line.y) {
                used = place.width + 2;
            }
        }
        if used == 0 {
            if let Some(status) = self.clip.status() {
                used = chrome::clipboard(canvas, line, free, status) + 2;
            }
        }

        let width = room.saturating_sub(used);
        let hint = if self.board.total() == 0 {
            i18n::line_hint_empty()
        } else {
            i18n::line_hint()
        };
        if self.line.is_empty() && text::width(&hint) <= width.into() {
            canvas.print(x, line.y, &hint, theme.faint());
        }
        self.line.draw(canvas, x, line.y, width, true);
    }

    fn paint_hints(&self, canvas: &mut Canvas, area: Rect) {
        let enter = |label| Hint::new("Enter", label, KeyCode::Enter);
        let escape = |label| Hint::new("Esc", label, KeyCode::Esc);
        let hints = match &self.popup {
            Some(Popup::Commands(_)) => vec![
                enter(i18n::hint_run()),
                Hint::plain("↑↓", i18n::hint_choose()),
                Hint::new("Tab", i18n::hint_complete(), KeyCode::Tab),
                escape(i18n::hint_close()),
            ],
            Some(Popup::Actions(_)) => vec![
                enter(i18n::hint_run()),
                Hint::plain("↑↓", i18n::hint_choose()),
                escape(i18n::hint_close()),
            ],
            None if parse::is_link(self.line.as_str()) => {
                vec![enter(i18n::hint_import()), escape(i18n::hint_clear())]
            }
            None => match command::read(self.line.as_str()) {
                Line::Ordered { name, .. } | Line::Naming(name) => {
                    // A file that was dropped may have been typed out, too.
                    let does = match command::named(name) {
                        Some(_) => Some(i18n::hint_run()),
                        None if name.contains('/') => Some(i18n::hint_import()),
                        None => None,
                    };
                    let run = does.map(enter).into_iter();
                    run.chain([escape(i18n::hint_clear())]).collect()
                }
                Line::Search("") => {
                    let about_one = [
                        enter(i18n::hint_copy()),
                        Hint::new("Tab", i18n::hint_more(), KeyCode::Tab),
                    ];
                    let always = [
                        Hint::new("/", i18n::hint_commands(), KeyCode::Char('/')),
                        Hint::new("?", i18n::hint_help(), KeyCode::Char('?')),
                        escape(i18n::hint_leave()),
                    ];
                    let has_any = self.board.total() > 0;
                    let about_one = about_one.into_iter().filter(|_| has_any);
                    about_one.chain(always).collect()
                }
                Line::Search(_) if self.board.shown_count() == 0 => {
                    vec![escape(i18n::hint_clear())]
                }
                Line::Search(_) => vec![
                    enter(i18n::hint_copy()),
                    Hint::plain("↑↓←→", i18n::hint_choose()),
                    Hint::new("Tab", i18n::hint_more(), KeyCode::Tab),
                    escape(i18n::hint_clear()),
                ],
            },
        };
        self.paint_these(canvas, area, &hints, self.hover);
    }

    fn paint_these(&self, canvas: &mut Canvas, area: Rect, hints: &[Hint], hover: Option<Target>) {
        let locking = self.locks_in().map(i18n::locks_in);
        chrome::hints(canvas, area, hints, hover, locking.as_deref());
    }

    /// An empty vault, or a search that found nothing.
    fn paint_nothing(&self, canvas: &mut Canvas, area: Rect) {
        let theme = canvas.theme;
        if let Some(trouble) = &self.trouble {
            let lines = text::wrap_balanced(trouble, usize::from(area.width).min(56));
            let top = area.y + lead(area.height.saturating_sub(lines.len() as u16));
            for (y, line) in (top..).zip(&lines) {
                canvas.print_centered(area, y, line, theme.coral());
            }
            return;
        }
        let empty = self.board.total() == 0;
        let (title, about) = if empty {
            (i18n::empty_title(), i18n::empty_about())
        } else {
            let search = text::clean(command::search_in(self.line.as_str())).into_owned();
            (
                i18n::nothing_matches(&search),
                i18n::nothing_matches_about(),
            )
        };
        let about = text::wrap_balanced(&about, usize::from(area.width).min(56));
        let words = 1 + about.len() as u16 + if empty { 3 } else { 0 };
        let with_cat = area.height > words + cat::HEIGHT + 1;
        let height = words + if with_cat { cat::HEIGHT + 1 } else { 0 };

        let mut y = area.y + lead(area.height.saturating_sub(height));
        if with_cat {
            let eyes = if empty {
                Eyes::AHEAD
            } else {
                Eyes::Open { across: 0, down: 1 }
            };
            let eyes = if self.screen.motion {
                eyes.blinking(since_epoch())
            } else {
                eyes
            };
            cat::draw_centered(canvas, Rect { y, ..area }, eyes);
            y += cat::HEIGHT + 1;
        }
        canvas.print_centered(area, y, &title, theme.strong());
        for line in &about {
            y += 1;
            canvas.print_centered(area, y, line, theme.dim());
        }
        if empty {
            self.paint_first_steps(canvas, area, y + 2);
        }
    }

    fn paint_first_steps(&self, canvas: &mut Canvas, area: Rect, y: u16) {
        let theme = canvas.theme;
        let steps = [
            (Command::Add, "/add", i18n::do_add()),
            (Command::Import, "/import", i18n::do_import()),
        ];
        let widest = |of: fn(&(Command, &str, String)) -> usize| {
            steps.iter().map(of).max().unwrap_or(0) as u16
        };
        let names = widest(|(_, name, _)| text::width(name));
        let width = names + 2 + widest(|(_, _, about)| text::width(about));
        for (row, (command, name, about)) in steps.iter().enumerate() {
            let y = y + row as u16;
            let x = area.x + area.width.saturating_sub(width) / 2;
            let target = Target::Run(*command);
            let lit = self.hover == Some(target);
            canvas.print(x, y, name, theme.gold());
            let style = if lit { theme.text() } else { theme.dim() };
            let end = canvas.print(x + names + 2, y, about, style);
            canvas.target(Rect::new(x, y, end - x, 1), target);
        }
    }
}

impl Stage for Panel {
    fn screen(&mut self) -> &mut Screen {
        &mut self.screen
    }

    fn backdrop(&mut self, canvas: &mut Canvas) -> Room {
        let elapsed = self.drawn.elapsed();
        self.drawn = Instant::now();
        self.recede(BEHIND, elapsed);
        let (copied, motion) = (self.clip.just_copied(), self.screen.motion);
        self.board.advance(elapsed, None, copied, motion);
        self.refresh();

        self.leaving = None;
        let (popup, toast) = (self.popup.take(), self.toast.take());
        self.paint(canvas);
        (self.popup, self.toast) = (popup, toast);

        let everything = canvas.area();
        canvas.sink(everything, self.behind.get());
        canvas.cursor = None::<Position>;

        let whole = inset(everything, 1, 0);
        // Between the clock and the line at the bottom.
        let best = self.layout.map_or(whole, |layout| {
            let y = layout.clock.bottom();
            let height = layout.line.y - y;
            Rect { y, height, ..whole }
        });
        Room {
            whole,
            best,
            headroom: 0,
        }
    }

    fn finish(&mut self, canvas: &mut Canvas, dialog: Rect, form: &Form, hover: Option<Target>) {
        let hints = self.layout.map(|layout| layout.hints);
        if let Some(area) = hints.filter(|area| dialog.bottom() <= area.y) {
            self.paint_these(canvas, area, &form.hints(), hover);
        }
    }

    fn carry_on(&mut self) -> bool {
        self.clip.tick();
        !self.screen.should_stop() && self.app.vault.is_unlocked()
    }

    fn until_next(&self) -> Duration {
        until_next_second()
    }

    fn stir(&mut self) {
        self.stirred = Moment::now();
        self.app.vault.touch();
    }

    fn refocused(&mut self) {
        self.look_again = Some(Instant::now() + FIRST_LOOK);
    }
}

fn paint_too_small(canvas: &mut Canvas) {
    let area = canvas.area();
    let words = format!(
        "{}\n{}",
        i18n::window_too_small(),
        i18n::window_needs(SMALLEST.0, SMALLEST.1)
    );
    let lines = text::wrap_prose(&words, area.width.into());
    let top = area.y + area.height.saturating_sub(lines.len() as u16) / 2;
    for (y, line) in (top..).zip(&lines) {
        let style = canvas.theme.dim();
        canvas.print_centered(area, y, line, style);
    }
}

fn since_epoch() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

fn until_next_second() -> Duration {
    let into = u64::from(since_epoch().subsec_millis());
    Duration::from_millis(1001 - into)
}

fn account_gone(account: &Account) -> String {
    i18n::account_gone(&account.display())
}

/// What to call an account where there is little room: the service, which is
/// what people look for, unless there is none.
fn short_name(account: &Account) -> &str {
    account.issuer.as_deref().unwrap_or(&account.label)
}

/// The same, fit to be put on screen.
fn shown_short(account: &Account) -> String {
    text::clean(short_name(account)).into_owned()
}

fn first_word(text: &str) -> (&str, &str) {
    match text.split_once(char::is_whitespace) {
        Some((first, rest)) => (first, rest.trim_start()),
        None => (text, ""),
    }
}

/// The four parts of `area` that are not `hole`.
fn around(area: Rect, hole: Rect) -> [Rect; 4] {
    let hole = hole.intersection(area);
    [
        Rect {
            height: hole.y.saturating_sub(area.y),
            ..area
        },
        Rect {
            y: hole.bottom(),
            height: area.bottom().saturating_sub(hole.bottom()),
            ..area
        },
        Rect {
            width: hole.x.saturating_sub(area.x),
            ..Rect { x: area.x, ..hole }
        },
        Rect {
            x: hole.right(),
            width: area.right().saturating_sub(hole.right()),
            ..hole
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hole_and_what_surrounds_it_make_up_the_whole() {
        let area = Rect::new(2, 1, 20, 10);
        let hole = Rect::new(6, 4, 5, 3);
        let mut covered = vec![0; 40 * 20];
        for part in around(area, hole).into_iter().chain([hole]) {
            for at in part.positions() {
                covered[usize::from(at.y) * 40 + usize::from(at.x)] += 1;
            }
        }
        for at in Rect::new(0, 0, 40, 20).positions() {
            let expected = i32::from(area.contains(at));
            let count = covered[usize::from(at.y) * 40 + usize::from(at.x)];
            assert_eq!(count, expected, "{at:?}");
        }
    }

    #[test]
    fn arguments_are_taken_one_word_at_a_time() {
        assert_eq!(first_word("encrypted  ~/a b"), ("encrypted", "~/a b"));
        assert_eq!(first_word("ja"), ("ja", ""));
        assert_eq!(first_word(""), ("", ""));
    }
}
