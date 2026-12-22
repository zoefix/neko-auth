//! The way in: unlocking a vault, or making the first one.

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use ratatui::layout::Rect;
use secrecy::{ExposeSecret, SecretString};
use zeroize::Zeroizing;

use super::canvas::{Canvas, Target};
use super::cat::{self, Eyes};
use super::clip::Clip;
use super::form::{Field, Form, Room, Tone};
use super::screen::Screen;
use super::stage::{ask, Stage};
use crate::config::Config;
use crate::crypto::{normalize_email, Credentials};
use crate::i18n;
use crate::secrets::MIN_PASSWORD_LEN;
use crate::vault::{Vault, VaultIntegrityWarning};

/// Rows of the cat that show above a dialog. The rest is behind it.
const PEERING: u16 = cat::HEIGHT - 1;

/// Without at least this many rows, the dialog needs them all to itself.
const ROOM_FOR_A_CAT: u16 = 20;

pub struct Door<'a> {
    pub screen: &'a mut Screen,
    pub clip: &'a mut Clip,
    opened: Instant,
    has_cat: bool,
}

impl<'a> Door<'a> {
    pub fn new(screen: &'a mut Screen, clip: &'a mut Clip) -> Door<'a> {
        Door {
            screen,
            clip,
            opened: Instant::now(),
            has_cat: false,
        }
    }
}

impl Stage for Door<'_> {
    fn screen(&mut self) -> &mut Screen {
        self.screen
    }

    fn backdrop(&mut self, canvas: &mut Canvas) -> Room {
        let whole = canvas.area();
        self.has_cat = whole.height >= ROOM_FOR_A_CAT;
        Room {
            whole,
            best: whole,
            headroom: if self.has_cat { PEERING } else { 0 },
        }
    }

    fn finish(&mut self, canvas: &mut Canvas, dialog: Rect, form: &Form, _: Option<Target>) {
        let area = canvas.area();
        if dialog.bottom() + 3 <= area.bottom() {
            let about = format!("neko-auth {}", env!("CARGO_PKG_VERSION"));
            let style = canvas.theme.faint();
            canvas.print_centered(area, area.bottom() - 2, &about, style);
        }
        if !self.has_cat || dialog.width < cat::WIDTH + 4 {
            return;
        }
        let x = dialog.x + (dialog.width - cat::WIDTH) / 2;
        let eyes = if form.is_private() {
            Eyes::Shut
        } else {
            // It follows what is being typed.
            let middle = i32::from(x + cat::WIDTH / 2);
            let across = canvas
                .cursor
                .map_or(0, |at| match i32::from(at.x) - middle {
                    ..=-7 => -1,
                    7.. => 1,
                    _ => 0,
                });
            let looking = Eyes::Open { across, down: 1 };
            if self.screen.motion {
                looking.blinking(self.opened.elapsed())
            } else {
                looking
            }
        };
        cat::draw(canvas, x, dialog.y - PEERING, PEERING, eyes);
    }

    fn carry_on(&mut self) -> bool {
        self.clip.tick();
        !self.screen.should_stop()
    }

    fn until_next(&self) -> Duration {
        if self.screen.motion {
            Duration::from_millis(110)
        } else {
            Duration::from_secs(1)
        }
    }
}

/// How unlocking went.
pub enum Entry {
    Open,
    /// Open, but the file is not quite as this program left it.
    Suspicious,
    /// The person left instead.
    Left,
}

/// Asks for the email and password until the vault opens.
pub fn unlock(
    door: &mut Door<'_>,
    vault: &mut Vault,
    hide_email: bool,
    reason: Option<String>,
) -> Result<Entry> {
    let mut form = Form::new("neko-auth").width(56);
    if let Some(reason) = reason {
        form = form.note(Tone::Quiet, reason);
    }
    let email = if hide_email {
        Field::secret("email", i18n::label_email())
    } else {
        Field::text("email", i18n::label_email(), "")
    };
    let mut form = form
        .field(
            email
                .placeholder(i18n::unlock_email_placeholder())
                .needed(i18n::email_needed()),
        )
        .field(Field::secret("password", i18n::label_password()).needed(i18n::password_needed()))
        .submit(i18n::button_unlock())
        .cancel(i18n::button_leave())
        .steady();

    let mut suspicious = false;
    let opened = ask(door, &mut form, |door, form| {
        let credentials = Credentials::new(form.value("email"), form.password("password"));
        let result = door
            .screen
            .during(&i18n::unlocking(), || vault.unlock(&credentials))?;
        match result {
            // The password was right and the vault is open. This is about
            // what is in the file, not about who is asking.
            Err(error) if error.downcast_ref::<VaultIntegrityWarning>().is_some() => {
                suspicious = true;
                Ok(())
            }
            Err(error) => {
                form.set("password", "");
                form.focus_on("password");
                Err(error)
            }
            Ok(()) => Ok(()),
        }
    })?;

    Ok(match (opened, suspicious) {
        (false, _) => Entry::Left,
        (true, false) => Entry::Open,
        (true, true) => Entry::Suspicious,
    })
}

/// Makes the first vault. `None` if the person left instead.
pub fn welcome(door: &mut Door<'_>, path: &Path, config: &Config) -> Result<Option<Vault>> {
    let kdf = config.kdf()?;
    let mut form = Form::new(i18n::welcome_title())
        .note(Tone::Plain, i18n::welcome_intro())
        .note(Tone::Heed, i18n::welcome_warning());
    for field in new_credentials(config.hide_email, true) {
        form = form.field(field);
    }
    let mut form = form
        .submit(i18n::button_create())
        .cancel(i18n::button_leave())
        .steady();

    let mut made = None;
    ask(door, &mut form, |door, form| {
        let credentials = read_new_credentials(form, config.hide_email, None)?;
        let vault = door.screen.during(&i18n::creating_vault(), || {
            Vault::create(path, &credentials, kdf)
        })??;
        made = Some((vault, credentials.email().to_string()));
        Ok(())
    })?;
    let Some((vault, email)) = made else {
        return Ok(None);
    };

    let mut form = remember_email(&email);
    if !vault.wal_active {
        form = form.note(Tone::Danger, i18n::wal_warning_init());
    }
    ask(door, &mut form, |_, _| Ok(()))?;
    Ok(Some(vault))
}

/// Shows an email back exactly as it will have to be typed. It is not stored
/// anywhere, so this is the only moment anyone can see what the vault will
/// actually expect.
pub fn remember_email(email: &str) -> Form {
    let mut form = Form::new(i18n::remember_title())
        .note(Tone::Plain, i18n::remember_note())
        .fact(i18n::label_email(), email, Tone::Heed);
    if !email.contains('@') {
        form = form.note(Tone::Heed, i18n::odd_email());
    }
    form.cancel(i18n::button_noted()).steady()
}

/// The fields for choosing an email and password, the first ones or new ones.
pub fn new_credentials(hide_email: bool, first: bool) -> Vec<Field> {
    let (email_label, password_label) = if first {
        (i18n::label_email(), i18n::label_password())
    } else {
        (i18n::label_new_email(), i18n::label_new_password())
    };
    let email = if hide_email {
        Field::secret("new-email", email_label)
    } else {
        Field::text("new-email", email_label, "")
    };
    let password = Field::secret("new-password", password_label).at_least(MIN_PASSWORD_LEN);
    let again = |id, first| Field::secret(id, i18n::label_again()).repeating(first);

    let mut fields = vec![if first {
        email
            .placeholder("you@example.com")
            .needed(i18n::email_needed())
    } else {
        email.placeholder(i18n::same_as_now())
    }];
    if hide_email {
        // Neither can be checked by eye, and one slip would make a vault that
        // cannot be opened.
        fields.push(again("new-email-again", "new-email"));
    }
    fields.push(if first {
        password.needed(i18n::password_needed())
    } else {
        password.placeholder(i18n::same_as_now())
    });
    fields.push(again("new-password-again", "new-password"));
    fields
}

/// Reads them back. Whatever was left empty stays as it is in `current`.
pub fn read_new_credentials(
    form: &mut Form,
    hide_email: bool,
    current: Option<&Credentials>,
) -> Result<Credentials> {
    let email = Zeroizing::new(form.value("new-email").to_string());
    if hide_email && normalize_email(&email) != normalize_email(form.value("new-email-again")) {
        form.set("new-email-again", "");
        form.focus_on("new-email-again");
        bail!("{}", i18n::email_mismatch());
    }
    let new_email = (!normalize_email(&email).is_empty()).then_some(email.as_str());
    let has_password = ["new-password", "new-password-again"]
        .iter()
        .any(|id| !form.password(id).expose_secret().is_empty());

    match (current, new_email) {
        (Some(current), new_email) if new_email.is_some() || has_password => {
            let password = has_password
                .then(|| read_new_password(form, "new-password", "new-password-again"))
                .transpose()?;
            Ok(current.changed(new_email, password))
        }
        (None, Some(email)) => {
            let password = read_new_password(form, "new-password", "new-password-again")?;
            Ok(Credentials::new(email, password))
        }
        _ => {
            form.focus_on("new-email");
            bail!("{}", i18n::nothing_to_change())
        }
    }
}

/// Reads a password that was typed twice, sending the person back to whichever
/// of the two needs another go.
pub fn read_new_password(form: &mut Form, first: &str, again: &str) -> Result<SecretString> {
    let password = form.password(first);
    if password.expose_secret().chars().count() < MIN_PASSWORD_LEN {
        form.focus_on(first);
        bail!("{}", i18n::password_too_short(MIN_PASSWORD_LEN));
    }
    if password.expose_secret() != form.password(again).expose_secret() {
        form.set(again, "");
        form.focus_on(again);
        bail!("{}", i18n::password_mismatch());
    }
    Ok(password)
}
