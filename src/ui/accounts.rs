//! Accounts and their codes.

use std::io;

use super::table::table;
use super::{printer, put};
use crate::otp::{self, OtpKind};
use crate::tui::print::{Listed, Shown};
use crate::{i18n, text};

/// Several of them, as many to a row as there is room for.
pub fn listing(listed: &[Listed<'_>], now: u64) {
    let count = i18n::account_count(listed.len());
    let aside = shared_period(listed).map(|period| {
        let left = otp::seconds_remaining(now, period);
        i18n::refreshes_in(left)
    });
    if let Some(printer) = printer(&io::stdout()) {
        let aside = aside.unwrap_or_default();
        put(&printer.cards(listed, now, &count, &aside));
        return;
    }

    let rows: Vec<Vec<String>> = listed
        .iter()
        .map(|entry| {
            let account = entry.account;
            let shown = |name: &str| text::clean(name).into_owned();
            let issuer = account.issuer.as_deref().map(shown);
            vec![
                issuer.unwrap_or_else(i18n::none_placeholder),
                shown(&account.label),
                digits(entry),
            ]
        })
        .collect();
    let headers = [
        i18n::column_issuer(),
        i18n::column_account(),
        i18n::column_code(),
    ];
    let total = match aside {
        Some(aside) => format!("{count} · {aside}"),
        None => count,
    };
    put(&format!("{}{total}\n", table(&headers, &rows)));
}

/// The code, or something in its place that nobody could take for one.
fn digits(entry: &Listed<'_>) -> String {
    let instead = |mark: &str| mark.repeat(entry.account.params.digits as usize);
    match entry.code {
        Shown::Digits(digits) => digits.to_string(),
        Shown::Covered => instead("•"),
        Shown::Damaged => instead("?"),
    }
}

/// The time step of every code here, if it is the same one. With several, a
/// single countdown would be wrong for some of them.
fn shared_period(listed: &[Listed<'_>]) -> Option<u32> {
    let mut periods =
        listed
            .iter()
            .filter_map(|entry| match (entry.code, entry.account.params.kind) {
                (Shown::Digits(_), OtpKind::Totp { period }) => Some(period),
                _ => None,
            });
    let first = periods.next()?;
    periods.all(|period| period == first).then_some(first)
}

/// One account and its code.
pub fn code(entry: &Listed<'_>, now: u64) {
    if let Some(printer) = printer(&io::stdout()) {
        put(&printer.card(entry, now));
        return;
    }
    let aside = match entry.account.params.kind {
        OtpKind::Totp { period } => {
            let left = otp::seconds_remaining(now, period);
            format!(
                "{} {}",
                countdown(left, period, 12),
                i18n::seconds_left(left)
            )
        }
        OtpKind::Hotp { counter } => i18n::counter_is(counter),
    };
    let (name, code) = (entry.account.display(), digits(entry));
    put(&format!("{name}\n  {code}   {aside}\n"));
}

/// How much of the time step is left, as a bar.
fn countdown(left: u32, period: u32, width: usize) -> String {
    let filled = (left as usize * width)
        .div_ceil(period.max(1) as usize)
        .min(width);
    format!("{}{}", "█".repeat(filled), "░".repeat(width - filled))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::otp::OtpParams;
    use crate::vault::Account;

    #[test]
    fn the_bar_empties_as_the_step_expires() {
        assert_eq!(countdown(30, 30, 10), "██████████");
        assert_eq!(countdown(15, 30, 10), "█████░░░░░");
        assert_eq!(countdown(0, 30, 10), "░░░░░░░░░░");
        // A partial step still shows at least one block, so "about to expire"
        // never looks the same as "expired".
        assert_eq!(countdown(1, 30, 10), "█░░░░░░░░░");
    }

    #[test]
    fn one_countdown_is_given_only_if_it_holds_for_every_code() {
        let account = |kind| Account {
            uuid: [0; 16],
            issuer: None,
            label: String::new(),
            params: OtpParams {
                kind,
                ..OtpParams::default()
            },
            created_at: 0,
            updated_at: 0,
            notes: None,
            damaged: false,
        };
        let shared = |kinds: &[OtpKind]| {
            let accounts: Vec<Account> = kinds.iter().map(|kind| account(*kind)).collect();
            let listed: Vec<Listed<'_>> = accounts
                .iter()
                .map(|account| Listed {
                    account,
                    code: match account.params.kind {
                        OtpKind::Totp { .. } => Shown::Digits("482913"),
                        OtpKind::Hotp { .. } => Shown::Covered,
                    },
                })
                .collect();
            shared_period(&listed)
        };
        let (half, whole) = (OtpKind::Totp { period: 30 }, OtpKind::Totp { period: 60 });
        let counter = OtpKind::Hotp { counter: 1 };
        assert_eq!(shared(&[half, half, counter]), Some(30));
        assert_eq!(shared(&[half, whole]), None);
        assert_eq!(shared(&[counter]), None);
    }
}
