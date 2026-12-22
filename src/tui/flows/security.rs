//! The lock on the vault, and its state of repair.

use anyhow::{bail, Result};

use super::Panel;
use crate::crypto::Credentials;
use crate::tui::door::{new_credentials, read_new_credentials, remember_email};
use crate::tui::form::{Field, Form, Tone};
use crate::tui::stage::ask;
use crate::{i18n, ops};

impl Panel {
    pub fn change_password(&mut self) -> Result<()> {
        let hide = self.app.config.hide_email;
        let email = if hide {
            Field::secret("email", i18n::label_current_email())
        } else {
            Field::text("email", i18n::label_current_email(), "")
        };
        // Asked for again: an unattended unlocked terminal should not be
        // enough to lock the owner out of their own vault.
        let password = Field::secret("password", i18n::label_current_password());
        let mut form = Form::new(i18n::password_title())
            .field(email.needed(i18n::email_needed()))
            .field(password.needed(i18n::password_needed()));
        for field in new_credentials(hide, false) {
            form = form.field(field);
        }
        let mut form = form
            .note(Tone::Quiet, i18n::backups_keep_own_password())
            .submit(i18n::button_change());

        let mut new_email = None;
        let changed = ask(self, &mut form, |panel, form| {
            let current = Credentials::new(form.value("email"), form.password("password"));
            // The new ones first: finding out about a typo in them should not
            // have to wait for the slow check of the old.
            let new = read_new_credentials(form, hide, Some(&current))?;
            let kdf = panel.app.config.kdf()?;

            let Panel { screen, app, .. } = panel;
            let vault = &mut app.vault;
            let path = vault.path().to_path_buf();
            if !screen.during(&i18n::checking(), || ops::opens(&path, &current))?? {
                form.set("password", "");
                form.focus_on("password");
                bail!("{}", i18n::current_password_wrong());
            }
            screen.during(&i18n::changing(), || vault.change_password(&new, kdf))??;
            new_email = (new.email() != current.email()).then(|| new.email().to_string());
            Ok(())
        })?;
        if let Some(email) = new_email {
            ask(self, &mut remember_email(&email), |_, _| Ok(()))?;
        }
        if changed {
            self.say(Tone::Good, i18n::credentials_changed());
        }
        Ok(())
    }

    /// The vault opened, but it is not the one that was last closed.
    pub fn raise_suspicion(&mut self) -> Result<()> {
        let mut form = Form::new(i18n::notice_title())
            .note(Tone::Danger, i18n::vault_not_as_left())
            .cancel(i18n::button_noted())
            .submit(i18n::button_check());
        if ask(self, &mut form, |_, _| Ok(()))? {
            self.check_up()?;
        }
        Ok(())
    }

    pub fn check_up(&mut self) -> Result<()> {
        let report = self.app.vault.doctor()?;
        let state = |ok: bool, good: String, bad: String| {
            if ok {
                (good, Tone::Good)
            } else {
                (bad, Tone::Danger)
            }
        };
        let sound = report.sqlite_integrity == "ok";
        let (sqlite, sqlite_tone) = state(
            sound,
            i18n::status_ok(),
            crate::text::clean(&report.sqlite_integrity).into_owned(),
        );
        let (mac, mac_tone) = state(report.mac_ok, i18n::status_ok(), i18n::status_mismatch());
        let (wal, wal_tone) = if report.wal_active {
            (i18n::status_active(), Tone::Good)
        } else {
            (i18n::status_unavailable(), Tone::Heed)
        };

        let mut form = Form::new(i18n::checkup_title())
            .fact(
                i18n::doctor_file(),
                ops::tidy_path(self.app.vault.path()),
                Tone::Plain,
            )
            .fact(
                i18n::doctor_accounts(),
                report.accounts.to_string(),
                Tone::Plain,
            )
            .fact(i18n::doctor_sqlite(), sqlite, sqlite_tone)
            .fact(i18n::doctor_signature(), mac, mac_tone)
            .fact(i18n::doctor_wal(), wal, wal_tone);

        if !report.mac_ok {
            form = form.note(Tone::Danger, i18n::doctor_mac_warning());
        }
        if !report.wal_active {
            form = form.note(Tone::Heed, i18n::wal_warning());
        }
        if let Some(message) = &report.permission_warning {
            form = form.note(Tone::Heed, message.as_str());
        }
        if report.damaged.is_empty() {
            form = form.note(Tone::Good, i18n::all_accounts_decrypt());
        } else {
            let count = i18n::account_count(report.damaged.len());
            let names: Vec<_> = report
                .damaged
                .iter()
                .map(|name| format!("\n· {name}"))
                .collect();
            form = form
                .note(
                    Tone::Danger,
                    format!(
                        "{}{}",
                        i18n::accounts_failed_to_decrypt(&count),
                        names.concat()
                    ),
                )
                .note(Tone::Quiet, i18n::restore_damaged_from_backup());
        }
        let mut form = form.cancel(i18n::button_close());
        ask(self, &mut form, |_, _| Ok(())).map(drop)
    }
}
