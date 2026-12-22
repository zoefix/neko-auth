//! What the one-shot commands and the full-screen panel have in common:
//! deciding and describing, without printing or asking anything.

use std::path::{Path, PathBuf};

use anyhow::Result;
use zeroize::Zeroizing;

use crate::crypto::Credentials;
use crate::i18n;
use crate::otp::uri::{self, OtpAuth};
use crate::otp::{self, Algorithm, OtpKind, OtpParams};
use crate::vault::{shown_name, Account, Contents, Vault, VaultIntegrityWarning, WrongLogin};

/// Whether credentials are the ones of a vault that is already open. Whatever
/// else goes wrong on the way says nothing about that, and is an error.
///
/// Goes through a second handle, so that a wrong answer leaves the open vault
/// exactly as it was.
pub fn opens(path: &Path, credentials: &Credentials) -> Result<bool> {
    let mut probe = Vault::open(path, None)?;
    match probe.unlock(credentials) {
        Ok(()) => Ok(true),
        // About what is in the file, not about who is asking.
        Err(error) if error.is::<VaultIntegrityWarning>() => Ok(true),
        Err(error) if error.is::<WrongLogin>() => Ok(false),
        Err(error) => Err(error),
    }
}

/// The current code of an account.
///
/// The secret is dropped here rather than handed on. A counter is left where
/// it is, since looking at a code is not using it.
pub fn code(vault: &Vault, account: &Account, now: u64) -> Result<Zeroizing<String>> {
    generate(&vault.secret_of(account)?, &account.params, now)
}

/// Uses up a counter-based code. Returns the counter it was made with, too.
///
/// The counter is moved on, and safely stored, before anyone gets to see the
/// code: one that was seen but not recorded would leave the account out of step
/// with the site.
pub fn use_counter(vault: &mut Vault, account: &Account) -> Result<(u64, Zeroizing<String>)> {
    let secret = vault.secret_of(account)?;
    let code = |counter| {
        let params = OtpParams {
            kind: OtpKind::Hotp { counter },
            ..account.params
        };
        generate(&secret, &params, 0)
    };
    // One that there is not going to be a code for is not to be used up.
    code(0)?;
    let counter = vault.take_counter(account)?;
    Ok((counter, code(counter)?))
}

fn generate(secret: &[u8], params: &OtpParams, now: u64) -> Result<Zeroizing<String>> {
    let code = otp::generate(secret, params, now)?;
    Ok(Zeroizing::new(code.as_str().to_string()))
}

/// Why there is nothing to export, if there is not.
pub fn nothing_in(contents: &Contents) -> Option<String> {
    match (contents.entries.as_slice(), contents.damaged.as_slice()) {
        ([], []) => Some(i18n::vault_is_empty()),
        ([], _) => Some(i18n::nothing_but_damage()),
        _ => None,
    }
}

/// Which accounts are missing from an export, if any are.
pub fn left_out(contents: &Contents) -> Option<String> {
    let names = contents.damaged.join(&i18n::between_items());
    (!names.is_empty()).then(|| i18n::export_left_out(&names))
}

/// Whether the vault already has an account of the same name.
pub fn is_duplicate(existing: &[Account], entry: &OtpAuth) -> bool {
    existing.iter().any(|account| {
        account.issuer.as_deref().unwrap_or("") == entry.issuer.as_deref().unwrap_or("")
            && account.label == entry.account
    })
}

/// The same as [`Account::display`], for something not stored yet.
pub fn format_name(entry: &OtpAuth) -> String {
    shown_name(entry.issuer.as_deref(), &entry.account)
}

/// An account given as a bare Base32 secret and answers to a few questions,
/// for the many sites that offer no QR code.
pub fn manual_entry(
    secret: &str,
    issuer: &str,
    account: &str,
    algorithm: Algorithm,
    digits: u32,
    period: u32,
) -> Result<OtpAuth> {
    let secret = uri::decode_base32(secret)?;
    let params = OtpParams {
        algorithm,
        digits,
        kind: OtpKind::Totp { period },
    };
    params.validate()?;
    Ok(OtpAuth {
        issuer: (!issuer.is_empty()).then(|| issuer.to_string()),
        account: account.to_string(),
        secret,
        params,
    })
}

/// `TOTP 6d/30s/SHA1`.
pub fn describe_params(params: &OtpParams) -> String {
    match params.kind {
        OtpKind::Totp { period } => format!(
            "TOTP {}d/{}s/{}",
            params.digits,
            period,
            params.algorithm.as_str()
        ),
        OtpKind::Hotp { counter } => format!(
            "HOTP {}d/{}/#{counter}",
            params.digits,
            params.algorithm.as_str()
        ),
    }
}

/// `2026-12-21 13:43`, where the person is.
pub fn format_time(unix: u64) -> String {
    let known = (unix > 0).then(|| local("%Y-%m-%d %H:%M", unix));
    known.flatten().unwrap_or_else(i18n::none_placeholder)
}

/// A moment by the clock on the wall. SQLite knows about time zones, so that
/// nothing else has to.
fn local(format: &str, unix: u64) -> Option<String> {
    let unix = i64::try_from(unix).ok()?;
    let db = rusqlite::Connection::open_in_memory().ok()?;
    let query = "SELECT strftime(?1, ?2, 'unixepoch', 'localtime')";
    db.query_row(query, (format, unix), |row| row.get(0)).ok()
}

/// Where a backup goes unless told otherwise.
pub fn default_backup_path(extension: &str) -> PathBuf {
    let day = local("%Y-%m-%d", otp::now()).unwrap_or_else(|| "backup".to_string());
    let name = format!("neko-auth-{day}.{extension}");
    dirs::home_dir().unwrap_or_default().join(name)
}

/// A path as people write it, with the home directory as `~`.
pub fn tidy_path(path: &Path) -> String {
    let shown = dirs::home_dir()
        .and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf))
        .filter(|rest| !rest.as_os_str().is_empty())
        .map(|rest| Path::new("~").join(rest));
    shown.as_deref().unwrap_or(path).display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::KdfParams;
    use secrecy::SecretString;

    #[test]
    fn parameters_are_described_compactly() {
        assert_eq!(describe_params(&OtpParams::default()), "TOTP 6d/30s/SHA1");
        assert_eq!(
            describe_params(&OtpParams {
                algorithm: Algorithm::Sha256,
                digits: 8,
                kind: OtpKind::Hotp { counter: 7 },
            }),
            "HOTP 8d/SHA256/#7"
        );
    }

    #[test]
    fn times_are_given_in_local_dates() {
        assert_eq!(format_time(0), "-");
        assert_eq!(format_time(u64::MAX), "-");
        // Half past ten in the evening in Greenwich, whatever it is here.
        let time = format_time(1_700_000_000);
        assert!(
            ["2023-11-14 ", "2023-11-15 "].contains(&&time[..11]),
            "{time}"
        );
        assert_eq!(time.len(), "2023-11-14 22:13".len());
    }

    #[test]
    fn a_backup_is_named_after_the_day() {
        let path = default_backup_path("nekobak");
        let name = path.file_name().unwrap().to_str().unwrap();
        let shape: String = name
            .chars()
            .map(|c| if c.is_ascii_digit() { '0' } else { c })
            .collect();
        assert_eq!(shape, "neko-auth-0000-00-00.nekobak");
    }

    #[test]
    fn a_bare_secret_becomes_an_account() {
        let entry = manual_entry(
            "gezd gnbv gy3t qojq",
            "GitHub",
            "zoe",
            Algorithm::Sha1,
            6,
            30,
        )
        .unwrap();
        assert_eq!(format_name(&entry), "GitHub (zoe)");
        assert_eq!(&entry.secret[..], b"1234567890");

        let refuse = |secret: &str, digits, period| {
            manual_entry(secret, "", "", Algorithm::Sha1, digits, period).is_err()
        };
        assert!(refuse("not base32!", 6, 30));
        assert!(refuse("", 6, 30));
        assert!(refuse("GEZDGNBVGY3TQOJQ", 2, 30));
        assert!(refuse("GEZDGNBVGY3TQOJQ", 6, 0));
    }

    fn login(password: &str) -> Credentials {
        Credentials::new("zoe@example.com", SecretString::from(password.to_string()))
    }

    fn vault_in(dir: &Path) -> Vault {
        let kdf = KdfParams::new(32, 1, 4).unwrap();
        Vault::create(&dir.join("vault.db"), &login("correct-horse"), kdf).unwrap()
    }

    #[test]
    fn asking_again_does_not_disturb_the_open_vault() {
        let dir = tempfile::tempdir().unwrap();
        let vault = vault_in(dir.path());
        assert!(opens(vault.path(), &login("correct-horse")).unwrap());
        assert!(!opens(vault.path(), &login("wrong-horse")).unwrap());
        assert!(vault.is_unlocked());
    }

    #[test]
    fn a_vault_that_cannot_be_read_is_not_a_wrong_password() {
        let dir = tempfile::tempdir().unwrap();
        assert!(opens(&dir.path().join("vault.db"), &login("correct-horse")).is_err());

        let vault = vault_in(dir.path());
        let conn = rusqlite::Connection::open(vault.path()).unwrap();
        conn.execute("UPDATE vault_meta SET format_version = 9", [])
            .unwrap();
        assert!(opens(vault.path(), &login("correct-horse")).is_err());
    }

    #[test]
    fn using_a_counter_gives_each_code_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = vault_in(dir.path());
        // The seed and the codes of RFC 4226, appendix D.
        let entry = OtpAuth {
            issuer: None,
            account: "bank".to_string(),
            secret: Zeroizing::new(b"12345678901234567890".to_vec()),
            params: OtpParams {
                kind: OtpKind::Hotp { counter: 1 },
                ..OtpParams::default()
            },
        };
        vault.add(&entry, None).unwrap();
        // The same all along, as a window that has not looked again has it.
        let account = vault.list().unwrap().remove(0);

        assert_eq!(code(&vault, &account, 0).unwrap().as_str(), "287082");
        for (counter, expected) in [(1, "287082"), (2, "359152"), (3, "969429")] {
            let (used, code) = use_counter(&mut vault, &account).unwrap();
            assert_eq!((used, code.as_str()), (counter, expected));
        }
        let now = vault.list().unwrap().remove(0).params.kind;
        assert_eq!(now, OtpKind::Hotp { counter: 4 });
    }

    #[test]
    fn a_counter_stays_put_if_there_is_no_code_to_show_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = vault_in(dir.path());
        let mut entry = manual_entry("GEZDGNBVGY3TQOJQ", "Bank", "", Algorithm::Sha1, 6, 30);
        entry.as_mut().unwrap().params.kind = OtpKind::Hotp { counter: 7 };
        vault.add(&entry.unwrap(), None).unwrap();
        let account = vault.list().unwrap().remove(0);

        let conn = rusqlite::Connection::open(vault.path()).unwrap();
        conn.execute("UPDATE accounts SET ct_secret = x'00'", [])
            .unwrap();
        assert!(use_counter(&mut vault, &account).is_err());
        let now = vault.list().unwrap().remove(0).params.kind;
        assert_eq!(now, OtpKind::Hotp { counter: 7 });
    }
}
