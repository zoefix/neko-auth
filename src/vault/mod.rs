//! The vault: unlocking, the in-memory session, and every read and write.

pub mod record;
mod row;
pub mod schema;
mod state;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use rusqlite::{Connection, TransactionBehavior};
use zeroize::Zeroizing;

use crate::crypto::{self, Column, Credentials, KdfParams, VaultKeys, FORMAT_VERSION, SALT_LEN};
use crate::moment::Moment;
use crate::otp::uri::OtpAuth;
use crate::otp::{now, OtpKind, OtpParams};
use crate::{i18n, text};
use row::Row;
use schema::{VaultMeta, SCHEMA_VERSION};
use state::State;

pub type Id = [u8; 16];

/// One account's metadata. Deliberately does **not** carry the shared secret:
/// the session caches names so search is instant, and re-reads and re-decrypts
/// the seed for each code, discarding it immediately afterwards.
#[derive(Debug, Clone)]
pub struct Account {
    pub uuid: Id,
    pub issuer: Option<String>,
    pub label: String,
    pub params: OtpParams,
    pub created_at: u64,
    pub updated_at: u64,
    pub notes: Option<String>,
    /// Whether everything but the name is unreadable, `params` included, so
    /// that there is no telling what codes to make.
    pub damaged: bool,
}

impl Account {
    /// How the account is shown and referred to on the command line.
    pub fn display(&self) -> String {
        shown_name(self.issuer.as_deref(), &self.label)
    }

    /// Case-insensitive substring match over issuer, label, and both combined.
    pub fn matches(&self, needle: &str) -> bool {
        if needle.is_empty() {
            return true;
        }
        let needle = needle.to_lowercase();
        self.display().to_lowercase().contains(&needle)
            || self.label.to_lowercase().contains(&needle)
            || self
                .issuer
                .as_deref()
                .is_some_and(|i| i.to_lowercase().contains(&needle))
    }

    fn sort_key(&self) -> (String, String) {
        (
            self.issuer.clone().unwrap_or_default().to_lowercase(),
            self.label.to_lowercase(),
        )
    }
}

// ---------------------------------------------------------------------------
// Session
// ---------------------------------------------------------------------------

/// Live key material, plus the idle clock that erases it.
pub struct Session {
    keys: Option<VaultKeys>,
    last_activity: Moment,
    idle_timeout: Option<Duration>,
}

pub type SharedSession = Arc<Mutex<Session>>;

impl Session {
    fn new(idle_timeout: Option<Duration>) -> SharedSession {
        Arc::new(Mutex::new(Session {
            keys: None,
            last_activity: Moment::now(),
            idle_timeout,
        }))
    }

    pub fn is_unlocked(&self) -> bool {
        self.keys.is_some()
    }

    /// Drops the keys. `VaultKeys` erases itself on drop.
    pub fn lock(&mut self) {
        self.keys = None;
    }

    fn expired(&self) -> bool {
        self.keys.is_some()
            && self
                .idle_timeout
                .is_some_and(|t| self.last_activity.elapsed() >= t)
    }
}

/// Starts the idle watchdog. It holds only a weak reference, so it stops on its
/// own once the vault is dropped.
///
/// Locking happens here rather than in whatever is reading the keyboard, so
/// that the keys go on time even if that is busy, stuck, or blocked in a read
/// that nothing can cancel.
fn spawn_idle_watchdog(session: &SharedSession) {
    let weak: Weak<Mutex<Session>> = Arc::downgrade(session);
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        let Some(shared) = weak.upgrade() else { return };
        let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
        if guard.expired() {
            guard.lock();
        }
    });
}

// ---------------------------------------------------------------------------
// Vault
// ---------------------------------------------------------------------------

pub struct Vault {
    conn: Connection,
    /// The header as this window last saw or wrote it.
    meta: VaultMeta,
    /// What the vault was in when it was found not to be as it was left. It
    /// was opened all the same, so this is what there is to build upon.
    tolerated: Option<State>,
    path: PathBuf,
    session: SharedSession,
    /// False when the filesystem refused write-ahead logging, which is the
    /// signature of a vault sitting in a cloud-sync or network folder.
    pub wal_active: bool,
}

// Hand-written, never derived: the session reachable from here holds live key
// material, and a derived Debug would print it into any panic message.
impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vault")
            .field("path", &self.path)
            .field("unlocked", &self.is_unlocked())
            .field("keys", &"<redacted>")
            .finish()
    }
}

impl Vault {
    /// Whether there is a vault at `path`, or anything else that is not to be
    /// written over. What is left of an attempt to make one that was cut short
    /// does not count.
    pub fn exists(path: &Path) -> bool {
        let is_blank = || schema::open(path).and_then(|conn| schema::is_blank(&conn));
        path.try_exists().unwrap_or(true) && !is_blank().unwrap_or(false)
    }

    /// Creates a new vault. Fails if one already exists at `path`.
    pub fn create(path: &Path, credentials: &Credentials, kdf: KdfParams) -> Result<Self> {
        let taken = || anyhow!("{}", i18n::init_already_exists(&path.display().to_string()));
        if Vault::exists(path) {
            return Err(taken());
        }
        crate::paths::make_room_for(path)?;

        // The slow part comes first, and the rest is all or nothing, so that
        // whoever gives up waiting leaves nothing behind.
        let salt = crypto::random_bytes::<SALT_LEN>()?;
        let kek = crypto::derive_kek(credentials, &salt, kdf)?;
        let keys = VaultKeys::generate()?;
        let mut meta = VaultMeta {
            format_version: FORMAT_VERSION,
            schema_version: SCHEMA_VERSION,
            kdf,
            salt: salt.to_vec(),
            dek_generation: 0,
            wrapped_dek: Vec::new(),
            vault_serial: 1,
            vault_mac: Vec::new(),
        };
        meta.wrapped_dek = crypto::wrap_dek(&kek, &meta.aad(), &keys)?;
        meta.vault_mac = state::sign(&meta, &[], &keys);

        let mut conn = schema::open(path)?;
        let wal_active = schema::enable_wal(&conn)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !schema::is_blank(&tx)? {
            return Err(taken());
        }
        schema::create_schema(&tx)?;
        meta.insert(&tx)?;
        tx.commit()?;
        restrict_all(path);

        let vault = Vault::new(conn, meta, path, None, wal_active);
        vault.session().keys = Some(keys);
        Ok(vault)
    }

    /// Opens an existing vault. The returned vault is locked.
    pub fn open(path: &Path, idle_timeout: Option<Duration>) -> Result<Self> {
        if !Vault::exists(path) {
            bail!("{}", i18n::no_vault_here(&path.display().to_string()));
        }
        let conn = schema::open(path)?;
        if !schema::is_initialized(&conn)? {
            bail!("{}", i18n::not_a_vault(&path.display().to_string()));
        }
        schema::validate_schema(&conn)?;
        let wal_active = schema::enable_wal(&conn).map_err(schema::in_words)?;
        let meta = VaultMeta::load(&conn)?;
        Ok(Vault::new(conn, meta, path, idle_timeout, wal_active))
    }

    fn new(
        conn: Connection,
        meta: VaultMeta,
        path: &Path,
        idle_timeout: Option<Duration>,
        wal_active: bool,
    ) -> Vault {
        let session = Session::new(idle_timeout);
        spawn_idle_watchdog(&session);
        Vault {
            conn,
            meta,
            tolerated: None,
            path: path.to_path_buf(),
            session,
            wal_active,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn kdf_params(&self) -> KdfParams {
        self.meta.kdf
    }

    pub fn is_unlocked(&self) -> bool {
        self.session().is_unlocked()
    }

    pub fn lock(&self) {
        self.session().lock();
    }

    /// Changes how long the vault may be left alone. `None` never locks it.
    pub fn set_idle_timeout(&self, idle_timeout: Option<Duration>) {
        self.session().idle_timeout = idle_timeout;
    }

    /// Records activity, so the idle watchdog measures real idleness.
    pub fn touch(&self) {
        self.session().last_activity = Moment::now();
    }

    fn session(&self) -> MutexGuard<'_, Session> {
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Verifies the credentials by unwrapping the DEK.
    ///
    /// There is no separate verifier anywhere in the vault. Wrong credentials
    /// produce a wrong KEK, which fails the AEAD tag, so the cost of a guess is
    /// exactly one Argon2id evaluation. Storing any cheaper check — a hash of
    /// the password or of the email, say — would make the whole KDF decorative,
    /// and a stored email hash would hand away half the secret outright.
    pub fn unlock(&mut self, credentials: &Credentials) -> Result<()> {
        let (keys, state) = loop {
            let meta = VaultMeta::load(&self.conn)?;
            let kek = crypto::derive_kek(credentials, &meta.salt, meta.kdf)?;
            let keys = crypto::unwrap_dek(&kek, &meta.aad(), &meta.wrapped_dek);

            // That took a while, in which another window may have saved
            // something, or even changed the password.
            let tx = self.conn.unchecked_transaction()?;
            if VaultMeta::load(&tx)?.wrapped_dek == meta.wrapped_dek {
                let keys = keys.map_err(|_| WrongLogin)?;
                let state = State::read(&tx, &keys)?;
                break (keys, state);
            }
        };

        let as_left = state.follows(&self.meta);
        self.meta = state.meta.clone();
        self.tolerated = (!as_left).then_some(state);
        let mut session = self.session();
        session.keys = Some(keys);
        session.last_activity = Moment::now();
        drop(session);

        if !as_left {
            // Not fatal: individual accounts still decrypt, and refusing to
            // open would strand the user. But this is how row deletion and
            // file rollback surface, so it must be loud.
            bail!(VaultIntegrityWarning);
        }
        Ok(())
    }

    // -- reads --------------------------------------------------------------

    /// Decrypts every account's metadata. Secrets are not touched.
    pub fn list(&self) -> Result<Vec<Account>> {
        let guard = self.keys()?;
        let keys = guard.keys.as_ref().expect("checked by keys()");
        let rows = Row::all(&self.conn)?;
        let mut accounts: Vec<Account> = rows.iter().filter_map(|row| row.account(keys)).collect();

        // Sorted here rather than in SQL: an order-preserving plaintext column
        // would leak the alphabetical ordering of issuer names, which combined
        // with a guess at the likely set of services is a strong inference
        // channel. At vault sizes, sorting in memory is free.
        accounts.sort_by_key(Account::sort_key);
        Ok(accounts)
    }

    /// Decrypts one account's seed. The caller must let the result drop
    /// promptly; it erases itself.
    pub fn secret_of(&self, account: &Account) -> Result<Zeroizing<Vec<u8>>> {
        let guard = self.keys()?;
        let keys = guard.keys.as_ref().expect("checked by keys()");
        let secret = row_of(&self.conn, account)?.secret(keys);
        // It is no use without the parameters that belong to it.
        secret
            .filter(|_| !account.damaged)
            .ok_or_else(|| corrupt(account))
    }

    /// Decrypts every account, secrets included.
    ///
    /// This is the one operation that holds every seed in memory at once,
    /// which is unavoidable for a backup. The buffers erase themselves on
    /// drop, so the caller should not keep the result around.
    pub fn export_entries(&self) -> Result<Contents> {
        let guard = self.keys()?;
        let keys = guard.keys.as_ref().expect("checked by keys()");
        let rows = Row::all(&self.conn)?;
        let mut accounts: Vec<_> = rows
            .iter()
            .filter_map(|row| Some((row.account(keys)?, row.secret(keys))))
            .collect();
        accounts.sort_by_key(|(account, _)| account.sort_key());

        let mut contents = Contents::default();
        for (account, secret) in accounts {
            match secret.filter(|_| !account.damaged) {
                Some(secret) => contents.entries.push(OtpAuth {
                    issuer: account.issuer,
                    account: account.label,
                    secret,
                    params: account.params,
                }),
                None => contents.damaged.push(account.display()),
            }
        }
        Ok(contents)
    }

    // -- writes -------------------------------------------------------------

    /// Stores a new account. Returns its id.
    pub fn add(&mut self, entry: &OtpAuth, notes: Option<String>) -> Result<Id> {
        self.write(|tx, keys, meta| Row::insert(tx, keys, meta.dek_generation, entry, notes))
    }

    /// Stores new accounts: all of them or, if anything goes wrong, none.
    pub fn add_all(&mut self, entries: &[&OtpAuth]) -> Result<()> {
        self.write(|tx, keys, meta| {
            for entry in entries {
                Row::insert(tx, keys, meta.dek_generation, entry, None)?;
            }
            Ok(())
        })
    }

    pub fn delete(&mut self, account: &Account) -> Result<()> {
        let uuid = account.uuid;
        self.write(|tx, _, _| {
            let n = tx.execute("DELETE FROM accounts WHERE uuid = ?1", [&uuid[..]])?;
            if n == 0 {
                bail!("{}", i18n::no_such_account());
            }
            Ok(())
        })
    }

    pub fn rename(
        &mut self,
        account: &Account,
        issuer: Option<String>,
        label: String,
    ) -> Result<()> {
        self.write(|tx, keys, _| {
            // Read again, since another window may have used the counter.
            let row = row_of(tx, account)?;
            let mut record = row.record(keys).ok_or_else(|| corrupt(account))?;
            record.updated_at = now();
            let issuer = issuer.unwrap_or_default();
            row.put(tx, keys, Column::Issuer, issuer.as_bytes())?;
            row.put(tx, keys, Column::Label, label.as_bytes())?;
            row.put(tx, keys, Column::Params, &record.encode())
        })
    }

    /// Returns the counter to make the next code with, and moves it on for
    /// good. Both at once, so that no two windows ever get the same one, and
    /// before there is a code: one that was seen but not recorded would leave
    /// the account out of step with the site.
    pub fn take_counter(&mut self, account: &Account) -> Result<u64> {
        self.write(|tx, keys, _| {
            let row = row_of(tx, account)?;
            let mut record = row.record(keys).ok_or_else(|| corrupt(account))?;
            let OtpKind::Hotp { counter } = &mut record.params.kind else {
                bail!("{}", i18n::not_time_based(&account.display()));
            };
            let taken = *counter;
            *counter = taken.saturating_add(1);
            record.updated_at = now();
            row.put(tx, keys, Column::Params, &record.encode())?;
            Ok(taken)
        })
    }

    /// Re-wraps the DEK under a key derived from the new credentials.
    ///
    /// Only the 32-byte wrapped key changes, in a single transaction. Nothing
    /// else in the vault is rewritten, so a password change cannot be left
    /// half-applied.
    pub fn change_password(&mut self, new_credentials: &Credentials, kdf: KdfParams) -> Result<()> {
        let salt = crypto::random_bytes::<SALT_LEN>()?;
        let kek = crypto::derive_kek(new_credentials, &salt, kdf)?;
        self.write(|_, keys, next| {
            next.kdf = kdf;
            next.salt = salt.to_vec();
            next.wrapped_dek = crypto::wrap_dek(&kek, &next.aad(), keys)?;
            Ok(())
        })
    }

    /// Runs a mutation, then advances the serial and rewrites the integrity MAC
    /// inside the same transaction, so data and its metadata commit together.
    ///
    /// It builds upon what is in the file, which another window may have
    /// changed: putting back the header remembered here would quietly bring a
    /// retired password back to life. But it has to add up. Whatever nobody
    /// with the keys can have written must not be signed as if they had.
    fn write<T>(
        &mut self,
        body: impl FnOnce(&rusqlite::Transaction<'_>, &VaultKeys, &mut VaultMeta) -> Result<T>,
    ) -> Result<T> {
        let out = self.commit(body).map_err(schema::in_words)?;
        restrict_all(&self.path);
        Ok(out)
    }

    fn commit<T>(
        &mut self,
        body: impl FnOnce(&rusqlite::Transaction<'_>, &VaultKeys, &mut VaultMeta) -> Result<T>,
    ) -> Result<T> {
        let Vault {
            conn,
            meta,
            tolerated,
            session,
            ..
        } = self;
        let guard = session.lock().unwrap_or_else(|e| e.into_inner());
        let keys = guard
            .keys
            .as_ref()
            .ok_or_else(|| anyhow!("{}", i18n::locked_error()))?;

        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let state = State::read(&tx, keys)?;
        if !state.follows(meta) && tolerated.as_ref() != Some(&state) {
            bail!("{}", i18n::vault_changed_behind());
        }
        let mut next = state.meta;
        let out = body(&tx, keys, &mut next)?;

        next.vault_serial = (next.vault_serial + 1).min(i64::MAX as u64);
        next.vault_mac = state::sign(&next, &Row::all(&tx)?, keys);
        next.update(&tx)?;
        tx.commit()?;

        *meta = next;
        *tolerated = None;
        Ok(out)
    }

    fn keys(&self) -> Result<MutexGuard<'_, Session>> {
        let guard = self.session();
        if guard.keys.is_none() {
            bail!("{}", i18n::locked_error());
        }
        Ok(guard)
    }

    /// Folds the WAL back in and tightens permissions. Called on clean exit.
    pub fn close(&self) {
        let _ = schema::checkpoint(&self.conn);
        restrict_all(&self.path);
    }

    // -- diagnostics --------------------------------------------------------

    /// Structural check, integrity check, and a per-account decryption probe.
    ///
    /// Per-row encryption is what makes this possible: a damaged row is named
    /// and every other account keeps working. With whole-file encryption, one
    /// bad page can make the entire vault unopenable.
    pub fn doctor(&self) -> Result<DoctorReport> {
        let guard = self.keys()?;
        let keys = guard.keys.as_ref().expect("checked by keys()");

        // All about one moment, whatever other windows are doing.
        let tx = self.conn.unchecked_transaction()?;
        let sqlite_integrity = tx.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        let rows = Row::all(&tx)?;
        let state = State::new(VaultMeta::load(&tx)?, &rows, keys);
        let damaged =
            rows.iter()
                .filter(|row| !row.is_sound(keys))
                .map(|row| match row.account(keys) {
                    // Exactly as it is called everywhere else.
                    Some(account) => account.display(),
                    None => i18n::nameless_account(),
                });

        Ok(DoctorReport {
            sqlite_integrity,
            mac_ok: state.follows(&self.meta) && self.tolerated.as_ref() != Some(&state),
            accounts: rows.len(),
            damaged: damaged.collect(),
            wal_active: self.wal_active,
            permission_warning: crate::paths::permission_warning(&self.path),
        })
    }
}

/// Everything there is to back up.
#[derive(Default)]
pub struct Contents {
    pub entries: Vec<OtpAuth>,
    /// The names of those that cannot be, since they are damaged.
    pub damaged: Vec<String>,
}

#[derive(Debug)]
pub struct DoctorReport {
    pub sqlite_integrity: String,
    pub mac_ok: bool,
    pub accounts: usize,
    pub damaged: Vec<String>,
    pub wal_active: bool,
    pub permission_warning: Option<String>,
}

impl DoctorReport {
    pub fn is_healthy(&self) -> bool {
        self.sqlite_integrity == "ok" && self.mac_ok && self.damaged.is_empty()
    }
}

/// Raised when the email or password does not open the vault.
///
/// One message for both. The tag check genuinely cannot tell them apart, and
/// guessing on the user's behalf would be a lie.
#[derive(Debug)]
pub struct WrongLogin;

impl std::fmt::Display for WrongLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&i18n::unlock_failed_pair())
    }
}

impl std::error::Error for WrongLogin {}

/// Raised when the vault is open, but is not the way it was left. Its own type
/// so callers can present it as a warning rather than a failed unlock.
#[derive(Debug)]
pub struct VaultIntegrityWarning;

impl std::fmt::Display for VaultIntegrityWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&i18n::integrity_warning())
    }
}

impl std::error::Error for VaultIntegrityWarning {}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// An account as it is in the file now.
fn row_of(conn: &Connection, account: &Account) -> Result<Row> {
    Row::find(conn, &account.uuid)?
        .ok_or_else(|| anyhow!("{}", i18n::no_such_account_named(&account.display())))
}

/// Both halves of a name, without anything that is not meant to be read.
pub fn shown_name(issuer: Option<&str>, label: &str) -> String {
    let name = match (issuer, label) {
        (Some(issuer), "") => issuer.to_string(),
        (Some(issuer), label) => format!("{issuer} ({label})"),
        (None, label) => label.to_string(),
    };
    text::clean(&name).into_owned()
}

fn corrupt(account: &Account) -> anyhow::Error {
    anyhow!("{}", i18n::account_integrity_failed(&account.display()))
}

/// Restricts the database and the sidecars SQLite creates beside it.
///
/// SQLite creates `-wal` and `-shm` using the process umask rather than the
/// main file's mode, so they need tightening separately even after `umask`
/// has been set.
fn restrict_all(path: &Path) {
    let _ = crate::paths::restrict_file(path);
    for sidecar in crate::paths::sidecar_paths(path) {
        let _ = crate::paths::restrict_file(&sidecar);
    }
}
