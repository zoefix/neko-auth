//! Adding, changing, and looking at one account.

use anyhow::{bail, Result};
use zeroize::Zeroizing;

use super::Panel;
use crate::otp::uri::{OtpAuth, UriError};
use crate::otp::{self, Algorithm, OtpKind};
use crate::text::in_fours;
use crate::tui::codes::grouped;
use crate::tui::form::{Field, Form, Tone};
use crate::tui::stage::{ask, ask_live};
use crate::tui::{parse, short_name};
use crate::vault::Account;
use crate::{i18n, import, ops};

const DIGITS: [u32; 3] = [6, 7, 8];
const PERIODS: [u32; 3] = [15, 30, 60];
const USUAL_PERIOD: usize = 1;
const ALGORITHMS: [Algorithm; 3] = [Algorithm::Sha1, Algorithm::Sha256, Algorithm::Sha512];

/// The fields that hardly anyone has to touch.
const EXTRAS: [&str; 3] = ["digits", "period", "algorithm"];

/// The dialog for adding an account. `text` is what there already is of it: a
/// link or a key.
pub fn new_account(text: &str) -> Form {
    let extra = |id, label, options, at| Field::choice(id, label, options, at).hidden();
    let mut form = Form::new(i18n::add_title())
        .field(
            Field::secret("secret", i18n::label_secret())
                .placeholder(i18n::eg_secret())
                .about(i18n::about_secret())
                .needed(i18n::key_needed())
                .showable(),
        )
        .field(Field::text("issuer", i18n::label_issuer(), "").placeholder("GitHub"))
        .field(Field::text("account", i18n::label_account(), "").placeholder("you@example.com"))
        .field(Field::tick(
            "more",
            i18n::label_more(),
            false,
            i18n::about_more(),
        ))
        .field(extra(
            "digits",
            i18n::label_digits(),
            DIGITS.iter().map(u32::to_string).collect(),
            0,
        ))
        .field(extra(
            "period",
            i18n::label_period(),
            PERIODS.iter().map(|p| i18n::seconds_left(*p)).collect(),
            USUAL_PERIOD,
        ))
        .field(extra(
            "algorithm",
            i18n::label_algorithm(),
            ALGORITHMS.iter().map(|a| a.as_str().to_string()).collect(),
            0,
        ))
        .fact_as("preview", i18n::label_preview(), "", Tone::Quiet)
        .submit(i18n::button_add());

    form.set("secret", text);
    secret_changed(&mut form);
    // There is nothing left to do about a key that already works.
    if read_entry(&form).is_ok() {
        form.focus_on("issuer");
    }
    form
}

impl Panel {
    pub fn add_account(&mut self, mut form: Form) -> Result<()> {
        let mut batch = None;
        let mut added = None;
        let mut warned = String::new();
        ask_live(
            self,
            &mut form,
            |_, form, edited| {
                match edited {
                    Some("secret") => secret_changed(form),
                    Some("more") => {
                        let shown = form.is_ticked("more");
                        EXTRAS.iter().for_each(|id| form.show(id, shown));
                    }
                    _ => {}
                }
                preview(form);
                Ok(())
            },
            |panel, form| {
                if let Some(links) = links_of_several(form.value("secret")) {
                    batch = Some(import::collect(&links)?);
                    return Ok(());
                }
                let entry = read_entry(form).inspect_err(|_| form.focus_on("secret"))?;
                let name = ops::format_name(&entry);
                if name.is_empty() {
                    form.focus_on("issuer");
                    bail!("{}", i18n::name_needed());
                }
                if ops::is_duplicate(panel.board.accounts(), &entry) && warned != name {
                    warned = name.clone();
                    bail!("{}", i18n::duplicate_again(&name));
                }
                added = Some((panel.app.vault.add(&entry, None)?, name));
                Ok(())
            },
        )?;

        if let Some(entries) = batch {
            return self.review(entries, None);
        }
        if let Some((id, name)) = added {
            self.reload();
            self.line.clear();
            self.sync_line();
            self.board.choose_id(&id);
            self.say_added(1, i18n::added_named(&name));
        }
        Ok(())
    }

    /// Confirms that `count` accounts are in. The very first ones are the time
    /// to bring up backups: there is something to lose from here on.
    pub fn say_added(&mut self, count: usize, words: String) {
        if self.board.total() == count {
            self.say(Tone::Good, format!("{words}\n{}", i18n::backup_reminder()));
        } else {
            self.say(Tone::Good, words);
        }
    }

    pub fn rename_account(&mut self, account: &Account) -> Result<()> {
        if account.damaged {
            bail!("{}", i18n::card_damaged_about());
        }
        let issuer = account.issuer.as_deref().unwrap_or("");
        let field = |id, label, now: &str| Field::text(id, label, now).placeholder(now);
        let mut form = Form::new(i18n::rename_title())
            .field(field("issuer", i18n::label_issuer(), issuer))
            .field(field("account", i18n::label_account(), &account.label))
            .submit(i18n::button_save());

        let saved = ask(self, &mut form, |panel, form| {
            let (issuer, label) = (form.value("issuer"), form.value("account"));
            if issuer.is_empty() && label.is_empty() {
                bail!("{}", i18n::name_needed());
            }
            let issuer = (!issuer.is_empty()).then(|| issuer.to_string());
            let account = panel.fresh(account)?;
            panel.app.vault.rename(&account, issuer, label.to_string())
        })?;
        if saved {
            self.reload();
            self.say(Tone::Good, i18n::renamed());
        }
        Ok(())
    }

    pub fn delete_account(&mut self, account: &Account) -> Result<()> {
        let mut form = Form::new(i18n::delete_title())
            .note(Tone::Heed, format!("`{}`", account.display()))
            .note(Tone::Danger, i18n::delete_lockout_warning())
            .submit(i18n::button_delete())
            .danger();
        let deleted = ask(self, &mut form, |panel, _| {
            let account = panel.fresh(account)?;
            panel.app.vault.delete(&account)
        })?;
        if deleted {
            self.reload();
            self.board.choose_nearest();
            self.say(Tone::Good, i18n::deleted(&account.display()));
        }
        Ok(())
    }

    pub fn show_account(&mut self, account: &Account) -> Result<()> {
        let dash = i18n::none_placeholder();
        let shown = |text: Option<&str>| {
            let text = text.filter(|text| !text.is_empty()).unwrap_or(&dash);
            crate::text::clean(text).into_owned()
        };
        let params = &account.params;
        let kind = match params.kind {
            OtpKind::Totp { period } => i18n::changes_every(period),
            OtpKind::Hotp { counter } => i18n::counter_at(counter),
        };

        let mut form = Form::new(i18n::details_title())
            .fact(
                i18n::label_issuer(),
                shown(account.issuer.as_deref()),
                Tone::Plain,
            )
            .fact(
                i18n::label_account(),
                shown(Some(&account.label)),
                Tone::Plain,
            );
        form = if account.damaged {
            form.note(Tone::Danger, i18n::card_damaged_about())
        } else {
            form.fact(i18n::label_kind(), kind, Tone::Plain)
                .fact(i18n::label_digits(), params.digits.to_string(), Tone::Plain)
                .fact(
                    i18n::label_algorithm(),
                    params.algorithm.as_str(),
                    Tone::Plain,
                )
                .fact(
                    i18n::label_created(),
                    ops::format_time(account.created_at),
                    Tone::Plain,
                )
                .fact(
                    i18n::label_updated(),
                    ops::format_time(account.updated_at),
                    Tone::Plain,
                )
        };
        if let Some(notes) = &account.notes {
            form = form.fact(i18n::label_notes(), shown(Some(notes)), Tone::Plain);
        }
        let mut form = form.cancel(i18n::button_close());
        ask(self, &mut form, |_, _| Ok(())).map(drop)
    }

    /// Shows an account's secret, once the person has typed that they mean it.
    pub fn reveal_account(&mut self, account: &Account) -> Result<()> {
        // Nobody should have to insist on something that cannot be done.
        self.app.vault.secret_of(account)?;

        // The word stays the same in every language: it is a fixed token, and
        // a translated one would be a new way to mistype an irreversible act.
        const WORD: &str = "REVEAL";
        let mut form = Form::new(i18n::reveal_title())
            .note(Tone::Heed, format!("`{}`", account.display()))
            .note(Tone::Danger, i18n::reveal_careful())
            .field(Field::text("word", i18n::label_type_word(WORD), ""))
            .submit(i18n::button_reveal())
            .danger();

        let mut entry = None;
        ask(self, &mut form, |panel, form| {
            if form.value("word") != WORD {
                bail!("{}", i18n::type_exactly(WORD));
            }
            entry = Some(OtpAuth {
                issuer: account.issuer.clone(),
                account: account.label.clone(),
                secret: panel.app.vault.secret_of(account)?,
                params: account.params,
            });
            Ok(())
        })?;
        let Some(entry) = entry else {
            return Ok(());
        };

        let secret = Zeroizing::new(data_encoding::BASE32_NOPAD.encode(&entry.secret));
        let link = entry.to_uri();
        // Enter closes it, as it does anything else that is only to be read.
        let mut form = Form::new(account.display())
            .fact(i18n::label_secret(), in_fours(&secret), Tone::Heed)
            .fact(i18n::label_link(), link.as_str(), Tone::Plain)
            .note(Tone::Quiet, i18n::reveal_careful())
            .submit(i18n::button_copy_link())
            .alternative(i18n::button_copy_key())
            .cancel(i18n::button_close())
            .hesitant();
        let copied = ask(self, &mut form, |panel, form| {
            let name = short_name(account);
            let (what, text) = if form.took_alternative() {
                (i18n::the_key_of(name), &secret)
            } else {
                (i18n::the_link_of(name), &link)
            };
            panel.clip.copy(&mut panel.screen, None, &what, text)
        })?;
        if copied {
            self.toast = None;
        }
        Ok(())
    }
}

/// The links in what was entered, if it takes more than one dialog of this kind
/// to deal with them.
fn links_of_several(text: &str) -> Option<Vec<Zeroizing<String>>> {
    let links = parse::links(text)?;
    (!links.is_for_one()).then_some(links.found)
}

/// A link already says everything there is to say about the account.
fn secret_changed(form: &mut Form) {
    let value = form.value("secret");
    let linked = parse::is_link(value);
    if let Ok(entry) = OtpAuth::parse(value) {
        form.set("issuer", entry.issuer.as_deref().unwrap_or(""));
        form.set("account", &entry.account);
    }
    form.show("more", !linked);
    let extras = !linked && form.is_ticked("more");
    EXTRAS.iter().for_each(|id| form.show(id, extras));
}

fn read_entry(form: &Form) -> Result<OtpAuth> {
    let secret = form.value("secret");
    let (issuer, account) = (form.value("issuer"), form.value("account"));
    if parse::is_link(secret) {
        let mut entry = OtpAuth::parse(secret)?;
        entry.issuer = (!issuer.is_empty()).then(|| issuer.to_string());
        entry.account = account.to_string();
        return Ok(entry);
    }
    ops::manual_entry(
        secret,
        issuer,
        account,
        ALGORITHMS[form.chosen("algorithm")],
        DIGITS[form.chosen("digits")],
        PERIODS[form.chosen("period")],
    )
}

/// Shows the code this secret produces, so that it can be compared with what
/// the site expects before anything is saved.
fn preview(form: &mut Form) {
    let value = form.value("secret");
    let (words, tone) = if value.is_empty() {
        (i18n::preview_waiting(), Tone::Quiet)
    } else if let Some(links) = links_of_several(value) {
        match import::collect(&links) {
            Ok(entries) => (i18n::account_count(entries.len()), Tone::Good),
            Err(_) => (i18n::preview_invalid(), Tone::Quiet),
        }
    } else {
        match read_entry(form).map(|entry| code_now(&entry)) {
            Ok(Some(code)) => (code, Tone::Heed),
            Err(error) => match error.downcast_ref::<UriError>() {
                Some(UriError::NotInSecret(c)) => {
                    (i18n::preview_strange(&c.to_string()), Tone::Danger)
                }
                _ => (i18n::preview_invalid(), Tone::Quiet),
            },
            Ok(None) => (i18n::preview_invalid(), Tone::Quiet),
        }
    };
    form.set_fact("preview", words, tone);
}

fn code_now(entry: &OtpAuth) -> Option<String> {
    let now = otp::now();
    let code = otp::generate(&entry.secret, &entry.params, now).ok()?;
    let aside = match entry.params.kind {
        OtpKind::Totp { period } => i18n::seconds_left(otp::seconds_remaining(now, period)),
        OtpKind::Hotp { counter } => format!("#{counter}"),
    };
    Some(format!("{}   {aside}", grouped(code.as_str())))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: &str = "otpauth://totp/GitHub:zoe?secret=GEZDGNBVGY3TQOJQ&digits=8";

    #[test]
    fn a_google_export_is_not_a_single_account() {
        let several = |text: &str| links_of_several(text).map_or(0, |links| links.len());
        assert_eq!(several("otpauth-migration://offline?data=x"), 1);
        assert_eq!(several(&format!("{LINK} {LINK}")), 2);
        assert_eq!(several(LINK), 0);
        assert_eq!(several("GEZDGNBVGY3TQOJQ"), 0);
    }

    #[test]
    fn a_link_fills_in_the_names_and_a_key_leaves_them_to_be_asked_for() {
        let form = new_account(LINK);
        assert_eq!(form.value("issuer"), "GitHub");
        assert_eq!(form.value("account"), "zoe");
        assert_eq!(read_entry(&form).unwrap().params.digits, 8);

        let form = new_account("gezd gnbv gy3t qojq");
        let entry = read_entry(&form).unwrap();
        assert_eq!(&entry.secret[..], b"1234567890");
        assert_eq!(entry.params, otp::OtpParams::default());
        assert_eq!(form.value("issuer"), "");
    }

    #[test]
    fn the_preview_says_what_is_the_matter_with_a_key() {
        let shown = |text: &str| {
            let mut form = new_account(text);
            preview(&mut form);
            form.fact_of("preview").to_string()
        };
        assert_eq!(shown(""), i18n::preview_waiting());
        assert_eq!(shown("GEZ"), i18n::preview_invalid());
        assert_eq!(shown("GEZD1"), i18n::preview_strange("1"));
        assert!(shown("GEZDGNBVGY3TQOJQ").contains(' '));
        assert_eq!(shown(&format!("{LINK} {LINK}")), i18n::account_count(2));
    }
}
