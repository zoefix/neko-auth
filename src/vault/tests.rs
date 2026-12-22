//! What the vault promises, on its own and with several windows at it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use secrecy::SecretString;

use super::*;
use crate::otp::Algorithm;

/// Deliberately far below any real setting: these tests exercise the vault
/// logic, not the KDF, and 256 MiB per unlock would make them unusable.
fn fast_kdf() -> KdfParams {
    KdfParams::new(32, 1, 4).unwrap()
}

fn creds(email: &str, password: &str) -> Credentials {
    Credentials::new(email, SecretString::from(password.to_string()))
}

/// The fixture's credentials.
fn zoe() -> Credentials {
    creds("zoe@example.com", "hunter2")
}

struct Fixture {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

impl Fixture {
    fn new() -> (Self, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.db");
        let vault = Vault::create(&path, &zoe(), fast_kdf()).unwrap();
        (Fixture { _dir: dir, path }, vault)
    }

    fn reopen(&self, credentials: &Credentials) -> Result<Vault> {
        let mut v = Vault::open(&self.path, None)?;
        v.unlock(credentials)?;
        Ok(v)
    }

    /// Opens it whatever has been done to it, and says whether it is as it was
    /// left.
    fn reopen_anyway(&self) -> (Vault, bool) {
        let mut vault = Vault::open(&self.path, None).unwrap();
        match vault.unlock(&zoe()) {
            Err(error) if error.is::<VaultIntegrityWarning>() => (vault, false),
            result => {
                result.unwrap();
                (vault, true)
            }
        }
    }

    /// Does something to the file that this program had nothing to do with.
    fn meddle(&self, sql: &str) {
        let conn = Connection::open(&self.path).unwrap();
        assert!(conn.execute(sql, []).unwrap() > 0, "{sql}");
    }
}

fn entry(issuer: &str, account: &str) -> OtpAuth {
    OtpAuth {
        issuer: Some(issuer.to_string()),
        account: account.to_string(),
        secret: Zeroizing::new(b"12345678901234567890".to_vec()),
        params: OtpParams::default(),
    }
}

fn counted(issuer: &str, counter: u64) -> OtpAuth {
    let mut entry = entry(issuer, "me");
    entry.params.kind = OtpKind::Hotp { counter };
    entry
}

/// An account as this window finds it now.
fn find(vault: &Vault, issuer: &str) -> Account {
    let mut accounts = vault.list().unwrap().into_iter();
    accounts
        .find(|a| a.issuer.as_deref() == Some(issuer))
        .unwrap()
}

fn counter_of(vault: &Vault, issuer: &str) -> u64 {
    match find(vault, issuer).params.kind {
        OtpKind::Hotp { counter } => counter,
        kind => panic!("{kind:?}"),
    }
}

#[test]
fn accounts_survive_a_lock_and_unlock_cycle() {
    let (fx, mut vault) = Fixture::new();
    vault
        .add(&entry("GitHub", "zoe@example.com"), None)
        .unwrap();
    vault.add(&entry("AWS", "root"), None).unwrap();
    vault.close();
    drop(vault);

    let reopened = fx.reopen(&zoe()).unwrap();
    let accounts = reopened.list().unwrap();
    assert_eq!(accounts.len(), 2);
    // Sorted by issuer, case-insensitively, in memory.
    assert_eq!(accounts[0].issuer.as_deref(), Some("AWS"));
    assert_eq!(accounts[1].label, "zoe@example.com");

    // The seed survives, and produces the RFC 6238 vector for this seed.
    let secret = reopened.secret_of(&accounts[1]).unwrap();
    let code = crate::otp::totp(&secret, 59, 30, Algorithm::Sha1, 8).unwrap();
    assert_eq!(code.as_str(), "94287082");
}

#[test]
fn the_wrong_password_is_refused() {
    let (fx, vault) = Fixture::new();
    drop(vault);

    let err = fx
        .reopen(&creds("zoe@example.com", "hunter3"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("wrong"), "{err}");

    // The message must not hint at which half was wrong, nor echo either.
    assert!(!err.contains("hunter"));
    assert!(!err.contains("zoe@example.com"));
}

#[test]
fn a_locked_vault_refuses_reads() {
    let (_fx, mut vault) = Fixture::new();
    vault.add(&entry("GitHub", "me"), None).unwrap();

    vault.lock();
    assert!(!vault.is_unlocked());
    assert!(vault.list().unwrap_err().to_string().contains("locked"));
    assert!(vault.add(&entry("AWS", "root"), None).is_err());

    vault.unlock(&zoe()).unwrap();
    assert_eq!(vault.list().unwrap().len(), 1);
}

#[test]
fn changing_the_password_retires_the_old_one_and_keeps_the_data() {
    let (fx, mut vault) = Fixture::new();
    vault.add(&entry("GitHub", "me"), None).unwrap();
    vault
        .change_password(&creds("zoe@example.com", "new-passphrase"), fast_kdf())
        .unwrap();
    vault.close();
    drop(vault);

    assert!(fx.reopen(&zoe()).is_err());

    let reopened = fx
        .reopen(&creds("zoe@example.com", "new-passphrase"))
        .unwrap();
    let accounts = reopened.list().unwrap();
    assert_eq!(accounts.len(), 1);
    // The data key is unchanged, so previously sealed rows still open.
    assert_eq!(
        reopened.secret_of(&accounts[0]).unwrap().as_slice(),
        b"12345678901234567890"
    );
}

#[test]
fn deleting_a_row_behind_our_back_is_detected() {
    // Per-row AAD cannot notice a missing row: the remaining rows are all
    // individually valid. The vault-wide MAC is what catches it.
    let (fx, mut vault) = Fixture::new();
    vault.add(&entry("GitHub", "me"), None).unwrap();
    vault.add(&entry("AWS", "root"), None).unwrap();
    vault.close();
    drop(vault);

    let conn = rusqlite::Connection::open(&fx.path).unwrap();
    // `accounts` is WITHOUT ROWID, so delete by the primary key.
    conn.execute(
        "DELETE FROM accounts WHERE uuid = (SELECT uuid FROM accounts LIMIT 1)",
        [],
    )
    .unwrap();
    drop(conn);

    let mut vault = Vault::open(&fx.path, None).unwrap();
    let err = vault.unlock(&zoe()).unwrap_err();
    assert!(
        err.downcast_ref::<VaultIntegrityWarning>().is_some(),
        "{err}"
    );

    // The warning must not lock the user out of what remains.
    assert!(vault.is_unlocked());
    assert_eq!(vault.list().unwrap().len(), 1);
    assert!(!vault.doctor().unwrap().mac_ok);
}

#[test]
fn rolling_the_file_back_to_an_earlier_state_is_detected() {
    let (fx, mut vault) = Fixture::new();
    vault.add(&entry("GitHub", "me"), None).unwrap();
    vault.close();
    let old_serial = vault.meta.vault_serial;
    let old_mac = vault.meta.vault_mac.clone();

    vault.add(&entry("AWS", "root"), None).unwrap();
    vault.close();
    drop(vault);

    // Splice the earlier header back in, keeping the newer rows.
    let conn = rusqlite::Connection::open(&fx.path).unwrap();
    conn.execute(
        "UPDATE vault_meta SET vault_serial = ?1, vault_mac = ?2",
        rusqlite::params![old_serial as i64, old_mac],
    )
    .unwrap();
    drop(conn);

    let mut vault = Vault::open(&fx.path, None).unwrap();
    assert!(vault
        .unlock(&zoe())
        .unwrap_err()
        .downcast_ref::<VaultIntegrityWarning>()
        .is_some());
}

#[test]
fn swapping_ciphertext_between_two_accounts_is_caught_per_row() {
    // The scenario the AAD exists for: reading "AWS" must never print the
    // code belonging to "GitHub".
    let (fx, mut vault) = Fixture::new();
    let mut github = entry("GitHub", "me");
    github.secret = Zeroizing::new(b"github-seed-bytes".to_vec());
    let mut aws = entry("AWS", "root");
    aws.secret = Zeroizing::new(b"aws-seed-bytes!!!".to_vec());
    vault.add(&github, None).unwrap();
    vault.add(&aws, None).unwrap();
    vault.close();
    drop(vault);

    let conn = rusqlite::Connection::open(&fx.path).unwrap();
    let stolen: Vec<u8> = conn
        .query_row("SELECT ct_secret FROM accounts LIMIT 1", [], |r| r.get(0))
        .unwrap();
    conn.execute(
        "UPDATE accounts SET ct_secret = ?1 WHERE uuid != (SELECT uuid FROM accounts LIMIT 1)",
        [&stolen],
    )
    .unwrap();
    drop(conn);

    let mut vault = Vault::open(&fx.path, None).unwrap();
    let _ = vault.unlock(&zoe());
    let accounts = vault.list().unwrap();

    // Exactly one account now carries a secret that does not belong to it,
    // and it must refuse to decrypt rather than produce a wrong code.
    let failures = accounts
        .iter()
        .filter(|a| vault.secret_of(a).is_err())
        .count();
    assert_eq!(failures, 1);

    let report = vault.doctor().unwrap();
    assert_eq!(report.damaged.len(), 1);
    assert!(!report.is_healthy());
}

#[test]
fn a_password_changed_in_another_window_stays_changed() {
    let (fx, mut vault) = Fixture::new();
    let new = creds("zoe@example.com", "new-passphrase");
    fx.reopen(&zoe())
        .unwrap()
        .change_password(&new, fast_kdf())
        .unwrap();

    // This window still remembers the old header, and must not write it
    // back along with the account.
    vault.add(&entry("GitHub", "me"), None).unwrap();
    vault.lock();
    assert!(vault.unlock(&zoe()).is_err());
    vault.unlock(&new).unwrap();
    drop(vault);

    assert!(fx.reopen(&zoe()).is_err());
    assert_eq!(fx.reopen(&new).unwrap().list().unwrap().len(), 1);
}

#[test]
fn an_account_added_in_another_window_is_not_taken_for_tampering() {
    let (fx, mut vault) = Fixture::new();
    let mut other = fx.reopen(&zoe()).unwrap();
    other.add(&entry("GitHub", "me"), None).unwrap();

    assert!(vault.doctor().unwrap().mac_ok);
    vault.lock();
    vault.unlock(&zoe()).unwrap();
    vault.add(&entry("AWS", "root"), None).unwrap();
    assert_eq!(other.list().unwrap().len(), 2);
    assert!(other.doctor().unwrap().mac_ok);
}

#[test]
fn a_header_nobody_with_the_keys_wrote_is_not_built_upon() {
    let (fx, mut vault) = Fixture::new();
    fx.meddle("UPDATE vault_meta SET vault_serial = 99");
    let err = vault.add(&entry("GitHub", "me"), None).unwrap_err();
    assert!(err.to_string().contains("nothing was saved"), "{err}");
    assert!(vault.list().unwrap().is_empty());
}

#[test]
fn hotp_counters_advance_and_persist() {
    let (fx, mut vault) = Fixture::new();
    vault.add(&counted("Bank", 0), None).unwrap();
    let account = find(&vault, "Bank");
    assert_eq!(vault.take_counter(&account).unwrap(), 0);
    assert_eq!(vault.take_counter(&account).unwrap(), 1);
    vault.close();
    drop(vault);
    assert_eq!(counter_of(&fx.reopen(&zoe()).unwrap(), "Bank"), 2);
}

#[test]
fn renaming_preserves_the_secret_and_the_creation_time() {
    let (_fx, mut vault) = Fixture::new();
    vault.add(&entry("Old", "name"), None).unwrap();
    let before = vault.list().unwrap().remove(0);

    vault
        .rename(&before, Some("New".into()), "handle".into())
        .unwrap();

    let after = vault.list().unwrap().remove(0);
    assert_eq!(after.issuer.as_deref(), Some("New"));
    assert_eq!(after.label, "handle");
    assert_eq!(after.created_at, before.created_at);
    assert_eq!(
        vault.secret_of(&after).unwrap().as_slice(),
        b"12345678901234567890"
    );
}

#[test]
fn deletion_removes_the_account_and_keeps_the_vault_valid() {
    let (fx, mut vault) = Fixture::new();
    vault.add(&entry("GitHub", "me"), None).unwrap();
    vault.add(&entry("AWS", "root"), None).unwrap();
    let victim = vault.list().unwrap().remove(0);
    vault.delete(&victim).unwrap();
    vault.close();
    drop(vault);

    // Our own delete rewrites the MAC, so reopening must be clean.
    let vault = fx.reopen(&zoe()).unwrap();
    assert_eq!(vault.list().unwrap().len(), 1);
    assert!(vault.doctor().unwrap().is_healthy());
}

#[test]
fn several_accounts_are_stored_together_or_not_at_all() {
    let (_fixture, mut vault) = Fixture::new();
    let (one, two) = (entry("GitHub", "me"), entry("AWS", "root"));
    let mut broken = entry("Broken", "x");
    broken.params.digits = 99;
    assert!(vault.add_all(&[&one, &two, &broken]).is_err());
    assert!(vault.list().unwrap().is_empty());
    vault.add_all(&[&one, &two]).unwrap();
    assert_eq!(vault.list().unwrap().len(), 2);
}

#[test]
fn matching_finds_accounts_by_issuer_or_label() {
    let a = Account {
        uuid: [0; 16],
        issuer: Some("GitHub".into()),
        label: "zoe@example.com".into(),
        params: OtpParams::default(),
        created_at: 0,
        updated_at: 0,
        notes: None,
        damaged: false,
    };
    assert!(a.matches("github"));
    assert!(a.matches("GITHUB"));
    assert!(a.matches("zoe"));
    assert!(a.matches("example.com"));
    assert!(a.matches(""));
    assert!(!a.matches("gitlab"));
}

#[test]
fn the_idle_watchdog_erases_the_keys() {
    let (_fx, vault) = Fixture::new();
    vault.set_idle_timeout(Some(Duration::from_millis(1)));
    // The watchdog ticks once a second.
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!vault.is_unlocked());
    assert!(vault.list().unwrap_err().to_string().contains("locked"));
}

#[cfg(unix)]
#[test]
fn the_vault_and_its_sidecars_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let (fx, mut vault) = Fixture::new();
    vault.add(&entry("GitHub", "me"), None).unwrap();

    let mut checked = 0;
    for path in std::iter::once(fx.path.clone()).chain(crate::paths::sidecar_paths(&fx.path)) {
        if path.exists() {
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{} is mode {mode:04o}", path.display());
            checked += 1;
        }
    }
    assert!(checked >= 1);
}

// -- several windows -------------------------------------------------------

/// Small, and the same every time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }
}

#[test]
fn windows_taking_turns_agree_with_each_other() {
    for seed in [7919, 15838] {
        let (fx, first) = Fixture::new();
        let another = || fx.reopen(&zoe()).unwrap();
        let mut windows = [first, another(), another()];
        let mut expected: BTreeMap<String, u64> = BTreeMap::new();
        let mut login = zoe();
        let mut dice = Dice(seed);

        for step in 0..120 {
            let window = &mut windows[dice.roll(3)];
            let accounts = window.list().unwrap();
            let account = match accounts.len() {
                0 => None,
                count => Some(&accounts[dice.roll(count)]),
            };
            let name = account.and_then(|a| a.issuer.clone()).unwrap_or_default();
            match (dice.roll(10), account) {
                (0..=2, Some(account)) => {
                    let taken = window.take_counter(account).unwrap();
                    assert_eq!(expected.insert(name, taken + 1), Some(taken));
                }
                (3, Some(account)) => {
                    window.delete(account).unwrap();
                    expected.remove(&name);
                }
                (4, Some(account)) => {
                    let new = format!("renamed-{step}");
                    let issuer = Some(new.clone());
                    window.rename(account, issuer, "me".into()).unwrap();
                    let counter = expected.remove(&name).unwrap();
                    expected.insert(new, counter);
                }
                (5, _) => {
                    login = creds("zoe@example.com", &format!("password-{step}"));
                    window.change_password(&login, fast_kdf()).unwrap();
                }
                (6, _) => {
                    window.lock();
                    window.unlock(&login).unwrap();
                }
                _ => {
                    let new = format!("added-{step}");
                    window.add(&counted(&new, 0), None).unwrap();
                    expected.insert(new, 0);
                }
            }
            assert!(window.doctor().unwrap().is_healthy(), "{seed}: {step}");
        }

        for window in windows.iter().chain([&fx.reopen(&login).unwrap()]) {
            let accounts = window.list().unwrap().into_iter();
            let names = accounts.map(|account| account.issuer.unwrap());
            let found = names.map(|name| (name.clone(), counter_of(window, &name)));
            assert_eq!(found.collect::<BTreeMap<_, _>>(), expected);
        }
    }
}

#[test]
fn what_several_windows_add_at_once_all_arrives() {
    let (fx, vault) = Fixture::new();
    std::thread::scope(|scope| {
        for window in 0..4 {
            let fx = &fx;
            scope.spawn(move || {
                let mut vault = fx.reopen(&zoe()).unwrap();
                for n in 0..12 {
                    let name = format!("{window}-{n}");
                    vault.add(&entry(&name, "me"), None).unwrap();
                }
            });
        }
    });
    assert_eq!(vault.list().unwrap().len(), 48);
    assert!(fx.reopen(&zoe()).unwrap().doctor().unwrap().is_healthy());
}

#[test]
fn saving_in_one_window_is_no_tampering_to_another() {
    let (fx, mut busy) = Fixture::new();
    // Slow enough for the other window to save something in the meantime.
    let kdf = KdfParams::new(4096, 1, 4).unwrap();
    busy.change_password(&zoe(), kdf).unwrap();

    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                let id = busy.add(&entry("GitHub", "me"), None).unwrap();
                let added = busy.list().unwrap().into_iter().find(|a| a.uuid == id);
                busy.delete(&added.unwrap()).unwrap();
            }
        });
        let (mut unlocked, mut alarms) = (0, 0);
        for _ in 0..6 {
            let (vault, as_left) = fx.reopen_anyway();
            unlocked += usize::from(as_left);
            alarms += (0..100).filter(|_| !vault.doctor().unwrap().mac_ok).count();
        }
        // Before anything else, or a failure would never end.
        done.store(true, Ordering::Relaxed);
        assert_eq!((unlocked, alarms), (6, 0));
    });
}

#[test]
fn a_password_changed_while_unlocking_is_the_one_that_counts() {
    let (fx, vault) = Fixture::new();
    let new = creds("zoe@example.com", "new-passphrase");
    std::thread::scope(|scope| {
        let unlocking = scope.spawn(|| {
            let mut vault = Vault::open(&fx.path, None).unwrap();
            loop {
                if let Err(error) = vault.unlock(&zoe()) {
                    return error;
                }
            }
        });
        let mut vault = vault;
        vault.change_password(&new, fast_kdf()).unwrap();
        let error = unlocking.join().unwrap();
        assert!(error.is::<WrongLogin>(), "{error:#}");
    });
    assert!(fx.reopen(&new).unwrap().doctor().unwrap().is_healthy());
}

#[test]
fn no_two_windows_get_the_same_counter() {
    let (fx, mut mine) = Fixture::new();
    mine.add(&counted("Bank", 7), None).unwrap();
    let mut theirs = fx.reopen(&zoe()).unwrap();
    // Neither has looked again since.
    let (seen, also_seen) = (find(&mine, "Bank"), find(&theirs, "Bank"));
    assert_eq!(mine.take_counter(&seen).unwrap(), 7);
    assert_eq!(theirs.take_counter(&also_seen).unwrap(), 8);
    assert_eq!(counter_of(&mine, "Bank"), 9);
}

#[test]
fn a_new_name_does_not_turn_the_counter_back() {
    let (fx, mut mine) = Fixture::new();
    mine.add(&counted("Bank", 7), None).unwrap();
    let seen = find(&mine, "Bank");
    let mut theirs = fx.reopen(&zoe()).unwrap();
    theirs.take_counter(&seen).unwrap();
    theirs.take_counter(&seen).unwrap();
    mine.rename(&seen, Some("My Bank".into()), "me".into())
        .unwrap();
    assert_eq!(counter_of(&mine, "My Bank"), 9);
}

#[test]
fn nothing_can_be_done_to_an_account_deleted_elsewhere() {
    let (fx, mut mine) = Fixture::new();
    mine.add(&counted("Bank", 7), None).unwrap();
    let seen = find(&mine, "Bank");
    fx.reopen(&zoe()).unwrap().delete(&seen).unwrap();

    for result in [
        mine.rename(&seen, None, "me".into()),
        mine.take_counter(&seen).map(drop),
        mine.delete(&seen),
        mine.secret_of(&seen).map(drop),
    ] {
        let error = result.unwrap_err().to_string();
        assert!(error.contains("no such account"), "{error}");
    }
    assert!(mine.doctor().unwrap().is_healthy());
}

// -- a file that others have been at ----------------------------------------

#[test]
fn an_open_window_does_not_sign_for_what_it_never_saw() {
    let (fx, mut vault) = Fixture::new();
    vault.add(&entry("GitHub", "me"), None).unwrap();
    vault.add(&entry("AWS", "root"), None).unwrap();
    fx.meddle("DELETE FROM accounts WHERE uuid = (SELECT uuid FROM accounts LIMIT 1)");

    assert!(!vault.doctor().unwrap().mac_ok);
    assert!(vault.add(&entry("GitLab", "me"), None).is_err());
    // Whoever opens it next still gets to know.
    assert!(!fx.reopen_anyway().1);
}

#[test]
fn an_older_copy_is_noticed_by_a_window_that_was_open() {
    let (fx, mut vault) = Fixture::new();
    vault.close();
    let older = std::fs::read(&fx.path).unwrap();
    vault.add(&entry("GitHub", "me"), None).unwrap();
    vault.close();

    // As another program would put it back: row by row, all of it genuine.
    let copy = fx.path.with_file_name("older.db");
    std::fs::write(&copy, older).unwrap();
    let conn = Connection::open(&fx.path).unwrap();
    conn.execute("ATTACH ?1 AS older", [copy.to_str().unwrap()])
        .unwrap();
    conn.execute_batch(
        "BEGIN;
         DELETE FROM accounts; DELETE FROM vault_meta;
         INSERT INTO vault_meta SELECT * FROM older.vault_meta;
         COMMIT;",
    )
    .unwrap();

    assert!(vault.add(&entry("AWS", "root"), None).is_err());
    vault.lock();
    let error = vault.unlock(&zoe()).unwrap_err();
    assert!(error.is::<VaultIntegrityWarning>(), "{error:#}");
    assert!(!vault.doctor().unwrap().mac_ok);
}

#[test]
fn what_somebody_was_warned_about_can_be_built_upon() {
    let (fx, mut vault) = Fixture::new();
    vault.add(&entry("GitHub", "me"), None).unwrap();
    vault.add(&entry("AWS", "root"), None).unwrap();
    drop(vault);
    fx.meddle("DELETE FROM accounts WHERE uuid = (SELECT uuid FROM accounts LIMIT 1)");

    let (mut vault, as_left) = fx.reopen_anyway();
    assert!(!as_left);
    // They have not been warned about this, though.
    fx.meddle("UPDATE vault_meta SET vault_serial = vault_serial + 1");
    assert!(vault.add(&entry("GitLab", "me"), None).is_err());

    let (mut vault, _) = fx.reopen_anyway();
    vault.add(&entry("GitLab", "me"), None).unwrap();
    assert!(vault.doctor().unwrap().is_healthy());
    let (vault, as_left) = fx.reopen_anyway();
    assert!(as_left);
    assert_eq!(vault.list().unwrap().len(), 2);
}

#[test]
fn a_damaged_field_costs_no_more_than_its_own_account() {
    // The number is not even of the right type.
    for (damage, exported) in [
        ("ct_issuer = zeroblob(60)", 3),
        ("ct_label = 5", 3),
        ("ct_secret = zeroblob(60)", 2),
        ("ct_params = zeroblob(60)", 2),
        ("dek_generation = 'x'", 2),
    ] {
        let (fx, mut vault) = Fixture::new();
        for name in ["AWS", "GitHub", "GitLab"] {
            vault.add(&entry(name, "me"), None).unwrap();
        }
        let victim = find(&vault, "GitHub").uuid;
        drop(vault);
        let id: String = victim.iter().map(|b| format!("{b:02x}")).collect();
        fx.meddle(&format!(
            "UPDATE accounts SET {damage} WHERE uuid = x'{id}'"
        ));

        let (mut vault, as_left) = fx.reopen_anyway();
        assert!(!as_left, "{damage}");
        let accounts = vault.list().unwrap();
        assert_eq!(accounts.len(), 3, "{damage}");
        let damaged = accounts.iter().find(|a| a.uuid == victim).unwrap();
        assert!(!damaged.display().is_empty(), "{damage}");
        for account in accounts.iter().filter(|a| a.uuid != victim) {
            assert!(vault.secret_of(account).is_ok(), "{damage}");
        }

        let report = vault.doctor().unwrap();
        assert_eq!(report.damaged, [damaged.display()], "{damage}");
        let contents = vault.export_entries().unwrap();
        assert_eq!(contents.entries.len(), exported, "{damage}");
        assert_eq!(contents.damaged.len(), 3 - exported, "{damage}");
        assert_eq!(vault.secret_of(damaged).is_ok(), exported == 3, "{damage}");

        vault.delete(damaged).unwrap();
        assert!(vault.doctor().unwrap().is_healthy(), "{damage}");
    }
}

#[test]
fn an_account_without_a_proper_id_is_still_reported() {
    let (fx, mut vault) = Fixture::new();
    vault.add(&entry("AWS", "root"), None).unwrap();
    vault.add(&entry("GitHub", "me"), None).unwrap();
    drop(vault);
    fx.meddle("UPDATE accounts SET uuid = 'x' WHERE uuid = (SELECT max(uuid) FROM accounts)");

    let (vault, _) = fx.reopen_anyway();
    assert_eq!(vault.list().unwrap().len(), 1);
    let report = vault.doctor().unwrap();
    assert_eq!(report.accounts, 2);
    assert_eq!(report.damaged, [i18n::nameless_account()]);
}

// -- making one ------------------------------------------------------------

#[test]
fn an_attempt_that_was_cut_short_is_not_in_the_way() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.db");
    assert!(!Vault::exists(&path));

    std::fs::write(&path, "").unwrap();
    assert!(!Vault::exists(&path));
    // This is how far older versions got before they asked for the password.
    schema::create_schema(&schema::open(&path).unwrap()).unwrap();
    assert!(!Vault::exists(&path));
    let error = Vault::open(&path, None).unwrap_err().to_string();
    assert!(error.contains("no vault at"), "{error}");

    let vault = Vault::create(&path, &zoe(), fast_kdf()).unwrap();
    assert!(Vault::exists(&path));
    assert!(vault.doctor().unwrap().is_healthy());
}

#[test]
fn nothing_that_might_matter_is_written_over() {
    let (fx, vault) = Fixture::new();
    let folder = fx.path.parent().unwrap();
    let text = folder.join("notes.txt");
    std::fs::write(&text, "nothing to do with any of this").unwrap();
    let other = folder.join("other.db");
    let conn = Connection::open(&other).unwrap();
    conn.execute_batch("CREATE TABLE mine (x);").unwrap();

    for path in [vault.path(), &text, &other, folder] {
        assert!(Vault::exists(path), "{}", path.display());
        let error = Vault::create(path, &zoe(), fast_kdf()).unwrap_err();
        assert!(error.to_string().contains("already exists"), "{error:#}");
    }
    let kept = std::fs::read_to_string(&text).unwrap();
    assert_eq!(kept, "nothing to do with any of this");
}

#[test]
fn a_save_that_has_to_wait_too_long_says_who_is_in_the_way() {
    let (fx, mut vault) = Fixture::new();
    let other = Connection::open(&fx.path).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    vault.conn.busy_timeout(Duration::ZERO).unwrap();
    let error = vault.add(&entry("GitHub", "me"), None).unwrap_err();
    assert!(error.to_string().contains("another window"), "{error:#}");

    other.execute_batch("ROLLBACK").unwrap();
    vault.add(&entry("GitHub", "me"), None).unwrap();
}
