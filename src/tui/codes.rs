//! The codes on screen.
//!
//! Each is worked out once per time step and kept until it expires, so a vault
//! with a hundred accounts costs one decryption per account per period rather
//! than one per frame. Only codes are kept, never the seeds behind them, and
//! locking drops those too.

use std::collections::HashMap;
use std::ops::Range;
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use crate::ops;
use crate::otp::{self, OtpKind};
use crate::vault::{Account, Vault};

/// How long a counter-based code stays on its card after being used.
const SPENT_FOR: Duration = Duration::from_secs(60);

/// How long to leave an account that would not decrypt before trying again.
const BROKEN_FOR: u64 = 30;

type Id = [u8; 16];

enum Entry {
    Live {
        digits: Zeroizing<String>,
        /// The time step it belongs to.
        valid: Range<u64>,
        since: Instant,
    },
    Spent {
        digits: Zeroizing<String>,
        since: Instant,
    },
    Broken {
        valid: Range<u64>,
    },
}

/// What a card has to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading<'a> {
    Live {
        digits: &'a str,
        left: u32,
        age: Duration,
    },
    /// Counter-based, and waiting to be asked: showing a code is not using it,
    /// but copying one is, and that moves the counter on.
    Sealed { counter: u64 },
    /// Counter-based, just used. The counter is the *next* one.
    Spent { digits: &'a str, counter: u64 },
    /// The secret will not decrypt.
    Broken,
}

#[derive(Default)]
pub struct Codes {
    entries: HashMap<Id, Entry>,
}

impl Codes {
    /// Works out whatever has expired. Damaged accounts are marked, not fatal:
    /// one bad row must not hide the codes of all the others. Returns whether
    /// there is one that was not known about.
    pub fn refresh<'a>(
        &mut self,
        vault: &Vault,
        accounts: impl Iterator<Item = &'a Account>,
        now: u64,
    ) -> bool {
        let mut news = false;
        for account in accounts {
            let stale = match self.entries.get(&account.uuid) {
                None => true,
                // Not only once it is over: the clock can be set back, too.
                Some(Entry::Live { valid, .. } | Entry::Broken { valid }) => !valid.contains(&now),
                Some(Entry::Spent { since, .. }) => since.elapsed() >= SPENT_FOR,
            };
            if !stale {
                continue;
            }
            let before = self.entries.remove(&account.uuid);
            if let OtpKind::Totp { period } = account.params.kind {
                let entry = match ops::code(vault, account, now) {
                    Ok(digits) => {
                        let end = now + u64::from(otp::seconds_remaining(now, period));
                        Entry::Live {
                            digits,
                            valid: end.saturating_sub(period.into())..end,
                            since: Instant::now(),
                        }
                    }
                    Err(_) => {
                        news |= !matches!(before, Some(Entry::Broken { .. }));
                        Entry::Broken {
                            valid: now..now + BROKEN_FOR,
                        }
                    }
                };
                self.entries.insert(account.uuid, entry);
            }
        }
        news
    }

    pub fn read(&self, account: &Account, now: u64) -> Reading<'_> {
        match (self.entries.get(&account.uuid), account.params.kind) {
            (Some(Entry::Live { digits, since, .. }), OtpKind::Totp { period }) => Reading::Live {
                digits,
                left: otp::seconds_remaining(now, period),
                age: since.elapsed(),
            },
            (Some(Entry::Spent { digits, .. }), OtpKind::Hotp { counter }) => {
                Reading::Spent { digits, counter }
            }
            (None, OtpKind::Hotp { counter }) => Reading::Sealed { counter },
            _ => Reading::Broken,
        }
    }

    /// Keeps a counter-based code visible for a while after its counter moved.
    pub fn spent(&mut self, account: &Account, digits: Zeroizing<String>) {
        let since = Instant::now();
        self.entries
            .insert(account.uuid, Entry::Spent { digits, since });
    }

    /// Drops the codes of accounts that are no longer there.
    pub fn keep_only(&mut self, accounts: &[Account]) {
        self.entries
            .retain(|id, _| accounts.iter().any(|account| account.uuid == *id));
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// `123 456`: split in the middle, which is how people read them aloud, and
/// `123 4567` like a telephone number.
pub fn grouped(digits: &str) -> String {
    let middle = digits.len() / 2;
    match digits.split_at_checked(middle) {
        Some((first, second)) if !first.is_empty() => format!("{first} {second}"),
        _ => digits.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_are_split_for_reading() {
        assert_eq!(grouped("123456"), "123 456");
        assert_eq!(grouped("12345678"), "1234 5678");
        assert_eq!(grouped("1234567"), "123 4567");
        assert_eq!(grouped("?"), "?");
        assert_eq!(grouped(""), "");
    }
}
