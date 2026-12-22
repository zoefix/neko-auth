//! Bringing accounts in, and taking copies out.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use secrecy::SecretString;

use super::account::new_account;
use super::Panel;
use crate::crypto::Credentials;
use crate::otp::uri::OtpAuth;
use crate::secrets::MIN_PASSWORD_LEN;
use crate::tui::door::read_new_password;
use crate::tui::form::{Field, Form, Tone};
use crate::tui::parse::{self, Source};
use crate::tui::stage::{ask, ask_live};
use crate::{export, i18n, import, ops, paths};

impl Panel {
    /// Imports from whatever `text` says, or asks.
    pub fn import_accounts(&mut self, text: &str) -> Result<()> {
        if text.is_empty() {
            return self.ask_where_from(import_form(""));
        }
        match parse::source(text) {
            Some(source) => self.take_in(source),
            None => {
                let mut form = import_form(text);
                form.fail(i18n::source_not_found());
                self.ask_where_from(form)
            }
        }
    }

    fn ask_where_from(&mut self, mut form: Form) -> Result<()> {
        let mut backup = None;
        let mut entries = Vec::new();
        let read = ask(self, &mut form, |panel, form| {
            match parse::source(form.value("from")) {
                Some(Source::Backup(path)) => backup = Some(path),
                Some(source) => entries = panel.read_source(source)?,
                None => bail!("{}", i18n::source_not_found()),
            }
            Ok(())
        })?;
        match backup {
            _ if !read => Ok(()),
            Some(path) => self.restore_backup(Some(&path)),
            None => self.review(entries, None),
        }
    }

    /// Imports something that was pasted or dropped onto the panel.
    pub fn take_in(&mut self, source: Source) -> Result<()> {
        let links = match source {
            Source::Backup(path) => return self.restore_backup(Some(&path)),
            Source::Links(links) => links,
            source => {
                let entries = self.read_source(source)?;
                return self.review(entries, None);
            }
        };
        match import::collect(&links.found) {
            Ok(entries) => self.review(entries, links.mended.then(i18n::link_was_mended)),
            // The text is gone from the clipboard as often as not, so it goes
            // where it can be put right, or have what is missing added to it.
            Err(error) => {
                let text = links.in_one_line();
                if links.is_for_one() {
                    let mut form = new_account(&text);
                    form.fail(format!("{error:#}"));
                    self.add_account(form)
                } else {
                    let mut form = import_form(&text);
                    form.fail(format!("{error:#}"));
                    self.ask_where_from(form)
                }
            }
        }
    }

    fn read_source(&mut self, source: Source) -> Result<Vec<OtpAuth>> {
        match source {
            Source::Links(links) => import::collect(&links.found),
            Source::List(path) => import::read_file(&path),
            #[cfg(feature = "qr")]
            Source::Images(paths) => self.screen.during(&i18n::reading_images(), || {
                import::collect(&import::qr::decode_files(&paths)?)
            })?,
            #[cfg(not(feature = "qr"))]
            Source::Images(_) => bail!("{}", i18n::no_qr_support()),
            Source::Backup(path) => bail!("{}", i18n::not_a_backup(&path.display().to_string())),
        }
    }

    /// Shows what was found and lets the person choose what to keep. `notice`
    /// is something they should know about it.
    pub fn review(&mut self, entries: Vec<OtpAuth>, notice: Option<String>) -> Result<()> {
        let heeding = |form: Form| match &notice {
            Some(notice) => form.note(Tone::Heed, notice.as_str()),
            None => form,
        };
        match entries.as_slice() {
            [] => bail!("{}", i18n::nothing_to_import()),
            // One on its own can still have its name put right.
            [entry] => return self.add_account(heeding(new_account(&entry.to_uri()))),
            _ => {}
        }

        let mut seen = HashSet::new();
        let asides: Vec<String> = entries
            .iter()
            .map(|entry| {
                let is_first = seen.insert((&entry.issuer, &entry.account));
                if ops::is_duplicate(self.board.accounts(), entry) {
                    i18n::already_here()
                } else if !is_first {
                    i18n::same_name_above()
                } else {
                    String::new()
                }
            })
            .collect();
        let is_new = |aside: &String| aside.is_empty();

        let found = i18n::account_count(entries.len());
        let words = if asides.iter().any(is_new) {
            i18n::found_accounts(&found)
        } else {
            i18n::all_here_already(&found)
        };
        let mut form =
            heeding(Form::new(i18n::import_title()).note(Tone::Plain, words)).field(Field::tick(
                "all",
                i18n::label_everything(),
                asides.iter().all(is_new),
                String::new(),
            ));
        for (entry, aside) in entries.iter().zip(asides) {
            let name = ops::format_name(entry);
            form = form.field(Field::tick("entry", name, is_new(&aside), aside));
        }
        let mut form = form.submit(i18n::button_import());

        let mut added = 0;
        ask_live(
            self,
            &mut form,
            |_, form, edited| {
                match edited {
                    Some("all") => {
                        let on = form.is_ticked("all");
                        form.tick_all("entry", on);
                    }
                    Some("entry") => {
                        let every = form.ticks("entry").iter().all(|on| *on);
                        form.tick_all("all", every);
                    }
                    _ => {}
                }
                Ok(())
            },
            |panel, form| {
                let wanted: Vec<&OtpAuth> = entries
                    .iter()
                    .zip(form.ticks("entry"))
                    .filter_map(|(entry, on)| on.then_some(entry))
                    .collect();
                if wanted.is_empty() {
                    bail!("{}", i18n::nothing_chosen());
                }
                let Panel { screen, app, .. } = panel;
                let vault = &mut app.vault;
                screen.during(&i18n::saving(), || vault.add_all(&wanted))??;
                added = wanted.len();
                Ok(())
            },
        )?;

        if added > 0 {
            self.reload();
            self.say_added(added, i18n::added_many(&i18n::account_count(added)));
        }
        Ok(())
    }

    pub fn export_accounts(&mut self, plain: bool, path: Option<&str>) -> Result<()> {
        if self.board.total() == 0 {
            bail!("{}", i18n::vault_is_empty());
        }
        const WORD: &str = "YES";

        let suggested = |plain: bool| {
            ops::tidy_path(&ops::default_backup_path(if plain {
                "txt"
            } else {
                "nekobak"
            }))
        };
        let mut form = Form::new(i18n::export_title())
            .field(Field::choice(
                "kind",
                i18n::label_format(),
                vec![i18n::format_encrypted(), i18n::format_plain()],
                usize::from(plain),
            ))
            .field(
                Field::text(
                    "path",
                    i18n::label_save_to(),
                    &path.map_or_else(|| suggested(plain), str::to_string),
                )
                .needed(i18n::path_needed())
                .by_its_end(),
            )
            .field(
                Field::choice(
                    "lock",
                    i18n::label_protect_with(),
                    vec![i18n::protect_own(), i18n::protect_same()],
                    0,
                )
                .about(i18n::about_protect()),
            )
            .field(
                Field::secret("backup", i18n::label_backup_password())
                    .needed(i18n::password_needed())
                    .at_least(MIN_PASSWORD_LEN),
            )
            .field(Field::secret("again", i18n::label_again()).repeating("backup"))
            .field(self.email_field())
            .field(
                Field::secret("password", i18n::label_password()).needed(i18n::password_needed()),
            )
            .field(Field::text("word", i18n::label_type_word(WORD), ""))
            .note_as("warning", Tone::Danger, i18n::plain_warning())
            .note_as("elsewhere", Tone::Quiet, i18n::keep_backup_elsewhere())
            .submit(i18n::button_export());
        export_fields(&mut form);
        if path.is_some() {
            form.focus_on(if plain { "word" } else { "backup" });
        }

        let mut warned = None;
        let mut written = None;
        ask_live(
            self,
            &mut form,
            |_, form, edited| {
                if edited == Some("kind") {
                    // Only a name nobody has touched is changed for them.
                    let plain = form.chosen("kind") == 1;
                    if form.value("path") == suggested(!plain) {
                        form.set("path", &suggested(plain));
                    }
                }
                if edited.is_some() {
                    export_fields(form);
                }
                Ok(())
            },
            |panel, form| {
                let plain = form.chosen("kind") == 1;
                let path = destination(form.value("path"), plain);
                if paths::is_vault(&path, panel.app.vault.path()) {
                    form.focus_on("path");
                    bail!("{}", i18n::export_over_vault());
                }
                let lock = read_lock(form, plain, WORD)?;
                if let Some(warning) = surprise(&path).filter(|_| warned.as_ref() != Some(&path)) {
                    warned = Some(path);
                    form.focus_on("path");
                    bail!("{warning}");
                }

                let kdf = panel.app.config.kdf()?;
                let vault = panel.app.vault.path().to_path_buf();
                let password = match lock {
                    Lock::None => None,
                    Lock::Password(password) => Some(password),
                    // A backup nobody can open is worse than none, so a slip
                    // of the finger has to be caught here.
                    Lock::Login(login) => {
                        let right = panel
                            .screen
                            .during(&i18n::checking(), || ops::opens(&vault, &login))??;
                        if !right {
                            form.set("password", "");
                            form.focus_on("password");
                            bail!("{}", i18n::current_password_wrong());
                        }
                        Some(export::password_from_credentials(&login))
                    }
                };
                let contents = panel.app.vault.export_entries()?;
                if let Some(objection) = ops::nothing_in(&contents) {
                    bail!("{objection}");
                }
                let entries = &contents.entries;
                panel
                    .screen
                    .during(&i18n::writing_backup(), || match &password {
                        Some(password) => export::write_encrypted(&path, entries, password, kdf),
                        None => export::write_plaintext(&path, entries),
                    })??;
                let count = i18n::account_count(entries.len());
                let done = i18n::wrote_to(&count, &ops::tidy_path(&path));
                written = Some((done, ops::left_out(&contents), plain));
                Ok(())
            },
        )?;

        if let Some((done, left_out, plain)) = written {
            let warning = plain.then(i18n::delete_export_now);
            let warnings: Vec<String> = left_out.into_iter().chain(warning).collect();
            let tone = if warnings.is_empty() {
                Tone::Good
            } else {
                Tone::Heed
            };
            self.say(tone, [vec![done], warnings].concat().join("\n"));
        }
        Ok(())
    }

    pub fn restore_backup(&mut self, path: Option<&Path>) -> Result<()> {
        let mut form = Form::new(i18n::restore_title())
            .field(
                Field::text(
                    "path",
                    i18n::label_backup_file(),
                    &path.map(ops::tidy_path).unwrap_or_default(),
                )
                .placeholder("~/neko-auth-2026-01-31.nekobak")
                .needed(i18n::backup_needed())
                .by_its_end(),
            )
            .field(Field::choice(
                "lock",
                i18n::label_opens_with(),
                vec![i18n::opens_own(), i18n::opens_same()],
                0,
            ))
            .field(self.email_field().hidden())
            .field(
                Field::secret("password", i18n::label_password()).needed(i18n::password_needed()),
            )
            .submit(i18n::button_restore());
        if path.is_some() {
            form.focus_on("password");
        }

        let mut entries = Vec::new();
        let read = ask_live(
            self,
            &mut form,
            |_, form, edited| {
                if edited == Some("lock") {
                    form.show("email", form.chosen("lock") == 1);
                }
                Ok(())
            },
            |panel, form| {
                let path = dropped_path(form.value("path"));
                if !path.is_file() {
                    form.focus_on("path");
                    bail!("{}", i18n::file_not_found());
                }
                let mut password = form.password("password");
                if form.chosen("lock") == 1 {
                    let login = Credentials::new(form.value("email"), password);
                    password = export::password_from_credentials(&login);
                }
                let read = panel.screen.during(&i18n::reading_backup(), || {
                    export::read_encrypted(&path, &password)
                })?;
                entries = read.inspect_err(|_| {
                    form.set("password", "");
                    form.focus_on("password");
                })?;
                Ok(())
            },
        )?;
        if read {
            self.review(entries, None)
        } else {
            Ok(())
        }
    }

    /// Asks for the email that the vault is locked with.
    fn email_field(&self) -> Field {
        let field = if self.app.config.hide_email {
            Field::secret("email", i18n::label_email())
        } else {
            Field::text("email", i18n::label_email(), "")
        };
        field.needed(i18n::email_needed())
    }
}

fn import_form(text: &str) -> Form {
    Form::new(i18n::import_title())
        .note(Tone::Plain, i18n::import_intro())
        .field(
            Field::text("from", i18n::label_from(), text)
                .placeholder(i18n::eg_from())
                .needed(i18n::source_needed())
                .by_its_end(),
        )
        .note(Tone::Quiet, i18n::import_google())
        .submit(i18n::button_continue())
}

/// What an export is to be locked with.
enum Lock {
    None,
    Password(SecretString),
    Login(Credentials),
}

/// Shows only the fields that the current choices call for.
fn export_fields(form: &mut Form) {
    let plain = form.chosen("kind") == 1;
    let same = form.chosen("lock") == 1;
    form.show("lock", !plain);
    for id in ["backup", "again"] {
        form.show(id, !plain && !same);
    }
    for id in ["email", "password"] {
        form.show(id, !plain && same);
    }
    for id in ["word", "warning"] {
        form.show(id, plain);
    }
    form.show("elsewhere", !plain);
}

fn read_lock(form: &mut Form, plain: bool, word: &str) -> Result<Lock> {
    if plain {
        if form.value("word") != word {
            form.focus_on("word");
            bail!("{}", i18n::type_exactly(word));
        }
        return Ok(Lock::None);
    }
    if form.chosen("lock") == 0 {
        return read_new_password(form, "backup", "again").map(Lock::Password);
    }
    let login = Credentials::new(form.value("email"), form.password("password"));
    Ok(Lock::Login(login))
}

/// A path that may have been dropped onto the window, and so be quoted or
/// escaped, or typed, and so contain spaces that mean nothing.
fn dropped_path(text: &str) -> PathBuf {
    let plain = parse::path(text);
    match parse::split(text).as_slice() {
        [word] if !plain.exists() => parse::path(word),
        _ => plain,
    }
}

/// What someone exporting to `path` may not have had in mind.
fn surprise(path: &Path) -> Option<String> {
    if path.exists() {
        return Some(i18n::overwrite_again(&ops::tidy_path(path)));
    }
    let folder = paths::parent(path);
    (!folder.exists()).then(|| i18n::folder_again(&ops::tidy_path(folder)))
}

fn destination(text: &str, plain: bool) -> PathBuf {
    let path = dropped_path(text);
    // Pointing at a folder is a perfectly clear thing to mean.
    if path.is_dir() {
        let name = ops::default_backup_path(if plain { "txt" } else { "nekobak" });
        return path.join(name.file_name().unwrap_or_default());
    }
    std::path::absolute(&path).unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_replaced_or_created_without_a_word() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(surprise(&dir.path().join("new.txt")), None);
        let there = dir.path().join("old.txt");
        std::fs::write(&there, "").unwrap();
        assert!(surprise(&there).unwrap().contains("old.txt"));
        let mistyped = surprise(&dir.path().join("Dekstop/new.txt")).unwrap();
        assert!(mistyped.contains("Dekstop"), "{mistyped}");
        assert!(!mistyped.contains("new.txt"), "{mistyped}");
    }

    #[test]
    fn a_folder_is_given_a_file_name() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().display().to_string();
        let path = destination(&folder, false);
        assert_eq!(path.parent(), Some(dir.path()));
        assert_eq!(path.extension().unwrap(), "nekobak");
        assert_eq!(destination(&folder, true).extension().unwrap(), "txt");
    }

    #[test]
    fn a_path_with_spaces_works_typed_or_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("my backup.nekobak");
        std::fs::write(&path, "").unwrap();
        assert_eq!(dropped_path(&path.display().to_string()), path);
        assert_eq!(dropped_path(&format!("\"{}\"", path.display())), path);
        #[cfg(unix)]
        assert_eq!(
            dropped_path(&path.display().to_string().replace(' ', "\\ ")),
            path
        );
    }
}
