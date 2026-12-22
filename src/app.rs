//! The one-shot commands: ask what has to be asked, do it, say what came of it.

use std::collections::HashSet;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use secrecy::SecretString;

use crate::config::Config;
use crate::crypto::{Credentials, KdfParams};
use crate::export::{self, WrongBackupPassword};
use crate::otp::uri::OtpAuth;
use crate::otp::{self, OtpKind};
use crate::tui::form::Tone;
use crate::tui::print::{Listed, Shown};
use crate::ui::Fact;
use crate::vault::{Account, Contents, Vault, VaultIntegrityWarning};
use crate::{i18n, ops, paths, secrets, ui};

/// A failure that has already been explained to whoever caused it.
#[derive(Debug)]
pub struct Explained;

impl std::fmt::Display for Explained {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&i18n::cancelled())
    }
}

impl std::error::Error for Explained {}

pub struct App {
    pub vault: Vault,
    pub config: Config,
    pub config_path: PathBuf,
}

impl App {
    /// Creates a vault and takes the user through choosing a master password.
    pub fn init(vault_path: &Path, config: Config, kdf: KdfParams) -> Result<Vault> {
        if Vault::exists(vault_path) {
            bail!("{}", i18n::init_already_exists(&ui::path(vault_path)));
        }

        ui::heading(&i18n::init_heading());
        ui::note(&ui::path(vault_path));
        ui::gap();
        // The emphasised word is a separate entry rather than markup inside the
        // sentence, so each language can put the emphasis where it belongs.
        let only = i18n::init_only_word();
        ui::brief(&i18n::init_only_protection().replacen(&only, &ui::stress(&only), 1));
        ui::heed(&i18n::init_no_recovery());
        ui::gap();
        ui::brief(&i18n::init_email_note());
        ui::heed(&i18n::init_email_warning());
        ui::gap();
        ui::note(&i18n::init_kdf_note(
            kdf.memory_bytes() / (1024 * 1024),
            kdf.t_cost(),
        ));
        ui::gap();

        let credentials = secrets::prompt_new_credentials(config.hide_email)?;
        let vault = ui::during(&i18n::creating_vault(), || {
            Vault::create(vault_path, &credentials, kdf)
        })?;
        config.save(&crate::paths::config_path()?)?;

        ui::gap();
        ui::success(&i18n::init_done());
        if !vault.wal_active {
            ui::warn(&i18n::wal_warning_init());
        }

        // Show the address back, normalised, exactly as it will have to be
        // typed. It is not stored anywhere, so this is the only moment the
        // user can see what the vault will actually expect.
        ui::gap();
        ui::remember(credentials.email());
        Ok(vault)
    }

    /// Prompts for the master password until the vault opens. It may turn out
    /// not to be the vault that was last closed, which is for the caller to
    /// say.
    pub fn unlock_interactively(
        vault: &mut Vault,
        hide_email: bool,
    ) -> Result<Option<VaultIntegrityWarning>> {
        loop {
            let credentials = secrets::prompt_credentials(hide_email)?;
            match ui::during(&i18n::unlocking(), || vault.unlock(&credentials)) {
                Ok(()) => return Ok(None),
                // The password was right; the vault opened. This is a warning
                // about the file's contents, not a failed unlock.
                Err(e) if e.is::<VaultIntegrityWarning>() => {
                    return Ok(Some(VaultIntegrityWarning))
                }
                Err(e) => {
                    ui::error(&e.to_string());
                    if !secrets::confirm(&i18n::try_again())? {
                        return Err(anyhow::Error::new(Explained));
                    }
                }
            }
        }
    }

    /// Re-prompts if the vault has been locked by the idle watchdog.
    pub fn ensure_unlocked(&mut self) -> Result<()> {
        if self.vault.is_unlocked() {
            self.vault.touch();
            return Ok(());
        }
        ui::brief(&i18n::vault_is_locked());
        let hide_email = self.config.hide_email;
        if let Some(warning) = Self::unlock_interactively(&mut self.vault, hide_email)? {
            ui::warn(&warning.to_string());
        }
        Ok(())
    }

    // -- lookup -------------------------------------------------------------

    /// Finds the one account matching `needle`, or explains the ambiguity.
    pub fn resolve(&self, needle: &str) -> Result<Account> {
        let accounts = self.vault.list()?;
        let matches: Vec<Account> = accounts.into_iter().filter(|a| a.matches(needle)).collect();

        match matches.len() {
            0 => bail!("{}", i18n::no_account_matches(needle)),
            1 => Ok(matches.into_iter().next().unwrap()),
            _ => {
                // An exact, case-insensitive hit on the full display name wins
                // over the substring matches it is a prefix of.
                if let Some(exact) = matches
                    .iter()
                    .find(|a| a.display().eq_ignore_ascii_case(needle))
                {
                    return Ok(exact.clone());
                }
                let names: Vec<String> = matches
                    .iter()
                    .map(|a| format!("  {}", a.display()))
                    .collect();
                bail!(
                    "{}",
                    i18n::ambiguous_name(needle, matches.len(), &names.join("\n"))
                )
            }
        }
    }

    // -- commands -----------------------------------------------------------

    pub fn list(&mut self, pattern: Option<&str>) -> Result<()> {
        self.ensure_unlocked()?;
        let needle = pattern.unwrap_or("");
        let accounts: Vec<Account> = self
            .vault
            .list()?
            .into_iter()
            .filter(|a| a.matches(needle))
            .collect();

        if accounts.is_empty() {
            ui::tell(&if needle.is_empty() {
                i18n::no_accounts_yet()
            } else {
                i18n::no_accounts_match()
            });
            return Ok(());
        }

        // One damaged account must not take the codes of all the others with
        // it.
        let now = otp::now();
        let codes: Vec<_> = accounts
            .iter()
            .map(|account| ops::code(&self.vault, account, now).ok())
            .collect();
        let listed: Vec<Listed<'_>> = accounts
            .iter()
            .zip(&codes)
            .map(|(account, code)| Listed {
                account,
                code: match (code, account.params.kind) {
                    (None, _) => Shown::Damaged,
                    (Some(_), OtpKind::Hotp { .. }) => Shown::Covered,
                    (Some(code), OtpKind::Totp { .. }) => Shown::Digits(code),
                },
            })
            .collect();
        ui::listing(&listed, now);

        if codes.iter().any(Option::is_none) {
            ui::warn(&i18n::some_codes_unreadable());
        }
        if listed.iter().any(|entry| entry.code == Shown::Covered) {
            ui::hint(&i18n::some_codes_covered());
        }
        Ok(())
    }

    pub fn get(&mut self, needle: &str, copy: bool) -> Result<()> {
        self.ensure_unlocked()?;
        let mut account = self.resolve(needle)?;
        let now = otp::now();
        let code = match account.params.kind {
            OtpKind::Totp { .. } => ops::code(&self.vault, &account, now)?,
            OtpKind::Hotp { .. } => {
                let (counter, code) = ops::use_counter(&mut self.vault, &account)?;
                account.params.kind = OtpKind::Hotp { counter };
                code
            }
        };
        let shown = Listed {
            account: &account,
            code: Shown::Digits(&code),
        };
        ui::code(&shown, now);
        if let OtpKind::Hotp { counter } = account.params.kind {
            ui::note(&i18n::counter_advanced(counter.saturating_add(1)));
        }

        if copy {
            self.copy_code(&code)?;
        }
        Ok(())
    }

    #[cfg(feature = "clipboard")]
    fn copy_code(&self, code: &str) -> Result<()> {
        use crate::clipboard;

        // The clipboard of this machine is no use to anyone who is elsewhere.
        if clipboard::is_remote() {
            clipboard::copy_by_terminal(code).with_context(i18n::err_clipboard_unavailable)?;
            ui::success(&i18n::copied_by_terminal());
            return Ok(());
        }

        let timeout = self.config.clipboard_timeout();
        let mut waited = false;
        clipboard::copy_and_leave(code, timeout, |left| {
            ui::success(&i18n::copied_clears_in(left.as_secs()));
            waited = true;
        })?;
        if !waited {
            ui::success(&match timeout {
                Some(left) => i18n::copied_clears_in(left.as_secs()),
                None => i18n::copied(),
            });
        }
        Ok(())
    }

    #[cfg(not(feature = "clipboard"))]
    fn copy_code(&self, _code: &str) -> Result<()> {
        bail!("{}", i18n::no_clipboard_support())
    }

    /// Adds one account, prompting for whatever was not supplied.
    ///
    /// The secret is read with echo off and never accepted as a command-line
    /// argument: `argv` is visible to other processes through `ps`, and a
    /// non-interactive invocation would also leave it in the shell history.
    pub fn add(&mut self) -> Result<()> {
        self.ensure_unlocked()?;

        ui::brief(&i18n::add_intro());
        let input = secrets::prompt_password(&i18n::prompt_secret_or_uri())?;
        let entry = self.build_entry(&input)?;

        self.store(std::slice::from_ref(&entry))
    }

    fn build_entry(&self, input: &SecretString) -> Result<OtpAuth> {
        use secrecy::ExposeSecret;
        let text = input.expose_secret().trim();
        if text.is_empty() {
            bail!("{}", i18n::nothing_entered());
        }

        if otp::uri::after_scheme(text, otp::uri::SCHEME).is_some() {
            let mut entry = OtpAuth::parse(text)?;
            if ops::format_name(&entry).is_empty() {
                (entry.issuer, entry.account) = ask_for_a_name()?;
            }
            return Ok(entry);
        }

        // A plain Base32 secret. Plenty of sites offer only this, with no QR
        // code, so the rest of the parameters are asked for with the standard
        // defaults pre-filled. Checked first, before anyone answers them all.
        otp::uri::decode_base32(text)?;

        let (issuer, label) = ask_for_a_name()?;
        let digits = prompt_number(i18n::prompt_digits, 6)?;
        let period = prompt_number(i18n::prompt_period, 30)?;
        let algorithm_text = secrets::prompt_line(&i18n::prompt_algorithm())?;
        let algorithm = if algorithm_text.is_empty() {
            otp::Algorithm::Sha1
        } else {
            otp::Algorithm::parse(&algorithm_text)
                .with_context(|| i18n::unknown_algorithm(&algorithm_text))?
        };

        let issuer = issuer.unwrap_or_default();
        ops::manual_entry(text, &issuer, &label, algorithm, digits, period)
    }

    pub fn import_uri(&mut self, uri: Option<&str>) -> Result<()> {
        self.ensure_unlocked()?;
        let text = match uri {
            Some(u) => u.to_string(),
            None => {
                use secrecy::ExposeSecret;
                secrets::prompt_password(&i18n::prompt_uri())?
                    .expose_secret()
                    .to_string()
            }
        };
        let entries = crate::import::collect(&[text])?;
        self.store(&entries)
    }

    #[cfg(feature = "qr")]
    pub fn import_qr(&mut self, paths: &[PathBuf]) -> Result<()> {
        self.ensure_unlocked()?;
        if paths.is_empty() {
            bail!("{}", i18n::give_an_image());
        }
        let decoded = ui::during(&i18n::reading_images(), || {
            crate::import::qr::decode_files(paths)
        })?;
        ui::note(&i18n::read_qr_codes(decoded.len(), paths.len()));
        let entries = crate::import::collect(&decoded)?;
        self.store(&entries)
    }

    #[cfg(not(feature = "qr"))]
    pub fn import_qr(&mut self, _paths: &[PathBuf]) -> Result<()> {
        bail!("{}", i18n::no_qr_support())
    }

    pub fn import_file(&mut self, path: &Path) -> Result<()> {
        self.ensure_unlocked()?;
        let entries = crate::import::read_file(path)?;
        self.store(&entries)
    }

    /// Stores parsed entries, skipping duplicates unless the user insists.
    fn store(&mut self, entries: &[OtpAuth]) -> Result<()> {
        if entries.is_empty() {
            bail!("{}", i18n::nothing_to_import());
        }

        let existing = self.vault.list()?;
        let mut seen = HashSet::new();
        let mut wanted = Vec::new();
        for entry in entries {
            let is_first = seen.insert((&entry.issuer, &entry.account));
            let name = ops::format_name(entry);
            let objection = if ops::is_duplicate(&existing, entry) {
                Some(i18n::already_in_vault(&name))
            } else {
                (!is_first).then(|| i18n::listed_twice(&name))
            };
            if let Some(objection) = objection {
                ui::warn(&objection);
                if !secrets::confirm(&i18n::add_anyway())? {
                    continue;
                }
            }
            wanted.push(entry);
        }

        if wanted.is_empty() {
            ui::tell(&i18n::nothing_added());
            return Ok(());
        }
        // Only once everything has been decided, so that whoever gives up half
        // way through is left with what they had.
        self.vault.add_all(&wanted)?;
        for entry in &wanted {
            ui::added(&ops::format_name(entry));
        }
        ui::success(&i18n::added_accounts(wanted.len()));
        ui::note(&i18n::back_up_reminder());
        Ok(())
    }

    pub fn remove(&mut self, needle: &str) -> Result<()> {
        self.ensure_unlocked()?;
        let account = self.resolve(needle)?;
        let name = account.display();
        ui::brief(&i18n::about_to_delete(&ui::stress(&name)));
        ui::warn(&i18n::delete_lockout_warning());
        if !secrets::confirm(&i18n::delete_confirm())? {
            ui::tell(&i18n::cancelled());
            return Ok(());
        }
        self.vault.delete(&account)?;
        ui::success(&i18n::deleted(&name));
        Ok(())
    }

    pub fn rename(&mut self, needle: &str) -> Result<()> {
        self.ensure_unlocked()?;
        let account = self.resolve(needle)?;
        if account.damaged {
            bail!("{}", i18n::account_integrity_failed(&account.display()));
        }
        ui::brief(&i18n::rename_intro(&ui::stress(&account.display())));

        let issuer_input = secrets::prompt_line(&i18n::prompt_issuer_default(
            account.issuer.as_deref().unwrap_or("-"),
        ))?;
        let label_input = secrets::prompt_line(&i18n::prompt_account_default(&account.label))?;

        let issuer = if issuer_input.is_empty() {
            account.issuer.clone()
        } else {
            Some(issuer_input)
        };
        let label = if label_input.is_empty() {
            account.label.clone()
        } else {
            label_input
        };

        self.vault.rename(&account, issuer, label)?;
        ui::success(&i18n::renamed());
        Ok(())
    }

    pub fn show(&mut self, needle: &str) -> Result<()> {
        self.ensure_unlocked()?;
        let account = self.resolve(needle)?;
        let or_dash = |text: Option<&String>| text.cloned().unwrap_or_else(i18n::none_placeholder);
        let mut facts = vec![
            Fact::new(i18n::field_issuer(), or_dash(account.issuer.as_ref())),
            Fact::new(i18n::field_account(), account.label.as_str()),
        ];
        if !account.damaged {
            let params = ops::describe_params(&account.params);
            facts.extend([
                Fact::new(i18n::field_type(), params),
                Fact::new(i18n::field_created(), ops::format_time(account.created_at)),
                Fact::new(i18n::field_updated(), ops::format_time(account.updated_at)),
                Fact::new(i18n::field_notes(), or_dash(account.notes.as_ref())),
            ]);
        }
        let headers = [i18n::column_field(), i18n::column_value()];
        ui::facts(&account.display(), Some(headers), &facts);
        if account.damaged {
            ui::warn(&i18n::account_integrity_failed(&account.display()));
        } else {
            ui::note(&i18n::secret_not_shown());
        }
        Ok(())
    }

    /// Prints the account's `otpauth://` URI, secret included.
    pub fn reveal(&mut self, needle: &str) -> Result<()> {
        self.ensure_unlocked()?;
        let account = self.resolve(needle)?;
        // Nobody should have to insist on something that cannot be done.
        self.vault.secret_of(&account)?;

        ui::warn(&i18n::reveal_warning(&account.display()));
        // The word typed to confirm stays "REVEAL" in every language: it is a
        // fixed token, and a translated one would be a new way to mistype an
        // irreversible action.
        if !secrets::confirm_typed("REVEAL")? {
            ui::tell(&i18n::cancelled());
            return Ok(());
        }

        let secret = self.vault.secret_of(&account)?;
        let entry = OtpAuth {
            issuer: account.issuer.clone(),
            account: account.label.clone(),
            secret,
            params: account.params,
        };
        ui::gap();
        ui::raw(entry.to_uri().as_str());
        Ok(())
    }

    /// Everything there is to export, unless it is about to be written over
    /// the very thing it comes from.
    fn contents_for(&self, path: &Path) -> Result<Contents> {
        if paths::is_vault(path, self.vault.path()) {
            bail!("{}", i18n::export_over_vault());
        }
        let contents = self.vault.export_entries()?;
        if let Some(objection) = ops::nothing_in(&contents) {
            bail!("{objection}");
        }
        Ok(contents)
    }

    /// What came of an export, down to whatever could not be part of it.
    fn say_exported(&self, contents: &Contents, path: &Path) {
        let count = i18n::account_count(contents.entries.len());
        ui::success(&i18n::wrote_to(&count, &ui::path(path)));
        if let Some(names) = ops::left_out(contents) {
            ui::warn(&names);
        }
    }

    /// Has the email and password entered again, and sees to it that they are
    /// the right ones.
    fn ask_again(&self) -> Result<Credentials> {
        let credentials = secrets::prompt_credentials(self.config.hide_email)?;
        let path = self.vault.path();
        if !ui::during(&i18n::checking(), || ops::opens(path, &credentials))? {
            bail!("{}", i18n::current_password_wrong());
        }
        Ok(credentials)
    }

    pub fn export_encrypted(&mut self, path: &Path, reuse_password: bool) -> Result<()> {
        self.ensure_unlocked()?;
        let contents = self.contents_for(path)?;

        let password = if reuse_password {
            ui::brief(&i18n::backup_uses_master_password());
            // The backup is keyed on exactly what the user already has to
            // know, and a slip of the finger here would make one that nobody
            // can open.
            export::password_from_credentials(&self.ask_again()?)
        } else {
            ui::brief(&i18n::choose_backup_password());
            secrets::prompt_new_password(&i18n::prompt_backup_password())?
        };

        let kdf = self.config.kdf()?;
        ui::during(&i18n::writing_backup(), || {
            export::write_encrypted(path, &contents.entries, &password, kdf)
        })?;
        self.say_exported(&contents, path);
        ui::note(&i18n::keep_backup_elsewhere());
        Ok(())
    }

    pub fn export_plain(&mut self, path: &Path) -> Result<()> {
        self.ensure_unlocked()?;
        let contents = self.contents_for(path)?;

        ui::warn(&i18n::plaintext_export_warning(
            &i18n::secret_count(contents.entries.len()),
            &ui::path(path),
        ));
        // The word typed to confirm stays "YES" in every language: it is a
        // fixed token, and translating it would add a new way to mistype an
        // irreversible action.
        ui::brief(&i18n::plaintext_export_purpose());
        if !secrets::confirm_typed("YES")? {
            ui::tell(&i18n::cancelled());
            return Ok(());
        }

        export::write_plaintext(path, &contents.entries)?;
        self.say_exported(&contents, path);
        ui::warn(&i18n::delete_export_now());
        Ok(())
    }

    pub fn restore(&mut self, path: &Path) -> Result<()> {
        self.ensure_unlocked()?;
        let password = secrets::prompt_password(&i18n::prompt_backup_password())?;
        let entries = match read_backup(path, &password) {
            Err(error) if error.is::<WrongBackupPassword>() => {
                self.read_with_login(path, password)?.ok_or(error)?
            }
            result => result?,
        };
        ui::note(&i18n::accounts_in_file(
            &i18n::account_count(entries.len()),
            &ui::path(path),
        ));
        self.store(&entries)
    }

    /// Tries again for a backup made with `--same-password`, which is keyed on
    /// the email as well. `None` if the person knows of no such thing.
    fn read_with_login(&self, path: &Path, password: SecretString) -> Result<Option<Vec<OtpAuth>>> {
        ui::brief(&i18n::backup_may_need_email());
        let email = match secrets::prompt_email(self.config.hide_email) {
            // Somebody would rather stop. A script has just run out of answers.
            Err(error) if io::stdin().is_terminal() => return Err(error),
            answer => answer.unwrap_or_default(),
        };
        if email.trim().is_empty() {
            return Ok(None);
        }
        let login = Credentials::new(&email, password);
        read_backup(path, &export::password_from_credentials(&login)).map(Some)
    }

    pub fn change_password(&mut self) -> Result<()> {
        self.ensure_unlocked()?;

        // Re-authenticate: an unattended unlocked terminal should not be enough
        // to lock the owner out of their own vault.
        ui::section(&i18n::prompt_current_credentials());
        self.ask_again()?;

        ui::gap();
        ui::section(&i18n::prompt_new_credentials());
        let new = secrets::prompt_new_credentials(self.config.hide_email)?;
        let kdf = self.config.kdf()?;
        ui::during(&i18n::changing(), || self.vault.change_password(&new, kdf))?;
        ui::gap();
        ui::success(&i18n::credentials_changed());
        ui::note(&i18n::backups_keep_own_password());
        Ok(())
    }

    pub fn doctor(&mut self) -> Result<()> {
        self.ensure_unlocked()?;
        let report = self.vault.doctor()?;

        let state = |fine: bool, good: String, bad: String| match fine {
            true => (good, Tone::Good),
            false => (bad, Tone::Danger),
        };
        let sound = report.sqlite_integrity == "ok";
        let (sqlite, sqlite_tone) = state(sound, i18n::status_ok(), report.sqlite_integrity);
        let (mac, mac_tone) = state(report.mac_ok, i18n::status_ok(), i18n::status_mismatch());
        let (wal, wal_tone) = match report.wal_active {
            true => (i18n::status_active(), Tone::Good),
            false => (i18n::status_unavailable(), Tone::Heed),
        };
        ui::facts(
            &i18n::doctor_heading(),
            None,
            &[
                Fact::new(i18n::doctor_file(), ui::path(self.vault.path())),
                Fact::new(i18n::doctor_accounts(), report.accounts.to_string()),
                Fact::new(i18n::doctor_sqlite(), sqlite).tone(sqlite_tone),
                Fact::new(i18n::doctor_signature(), mac).tone(mac_tone),
                Fact::new(i18n::doctor_wal(), wal).tone(wal_tone),
            ],
        );

        if !report.mac_ok {
            ui::warn(&i18n::doctor_mac_warning());
        }
        if !report.wal_active {
            ui::warn(&i18n::wal_warning());
        }
        if let Some(message) = &report.permission_warning {
            ui::warn(message);
        }
        if report.damaged.is_empty() {
            ui::success(&i18n::all_accounts_decrypt());
        } else {
            let count = i18n::account_count(report.damaged.len());
            ui::error(&i18n::accounts_failed_to_decrypt(&count));
            for name in &report.damaged {
                ui::item(name);
            }
            ui::note(&i18n::restore_damaged_from_backup());
        }
        Ok(())
    }
}

/// The service and the account. Either will do, but there has to be something
/// to find it by.
fn ask_for_a_name() -> Result<(Option<String>, String)> {
    let issuer = secrets::prompt_line(&i18n::prompt_issuer_example())?;
    let label = secrets::prompt_line(&i18n::prompt_account_example())?;
    if issuer.is_empty() && label.is_empty() {
        bail!("{}", i18n::name_needed());
    }
    Ok(((!issuer.is_empty()).then_some(issuer), label))
}

/// Shows the settings, or one of them, or changes it. None of that is any of
/// the vault's business, so nobody has to unlock it first.
pub fn configure(
    config: &Config,
    path: &Path,
    key: Option<&str>,
    value: Option<&str>,
) -> Result<()> {
    let Some(key) = key else {
        let entries = config.entries().into_iter();
        let facts: Vec<Fact> = entries.map(|(key, now)| Fact::new(key, now)).collect();
        let headers = [i18n::column_setting(), i18n::column_value()];
        ui::facts(&i18n::settings_title(), Some(headers), &facts);
        ui::note(&ui::path(path));
        return Ok(());
    };
    let Some(value) = value else {
        let now = config.get(key);
        let now = now.with_context(|| i18n::unknown_setting(key))?;
        ui::tell(&i18n::setting_saved(key, &now));
        return Ok(());
    };
    let config = Config::change(path, key, value)?;
    if key == "language" {
        // So that the confirmation is in the language just chosen.
        i18n::set_current(config.language());
    }
    let now = config.get(key).unwrap_or_default();
    ui::success(&i18n::setting_saved(key, &now));
    Ok(())
}

fn read_backup(path: &Path, password: &SecretString) -> Result<Vec<OtpAuth>> {
    ui::during(&i18n::reading_backup(), || {
        export::read_encrypted(path, password)
    })
}

fn prompt_number(prompt: fn(u32) -> String, default: u32) -> Result<u32> {
    let text = secrets::prompt_line(&prompt(default))?;
    if text.is_empty() {
        return Ok(default);
    }
    text.parse().with_context(|| i18n::not_a_number(&text))
}
