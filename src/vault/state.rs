//! What the vault as a whole holds at one moment, and whether anyone but us has
//! had a hand in it.

use anyhow::Result;
use hmac::{Hmac, Mac};
use rusqlite::Transaction;
use sha2::Sha256;

use super::row::Row;
use super::schema::VaultMeta;
use crate::crypto::VaultKeys;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    pub meta: VaultMeta,
    /// What the signature has to be for that header and those accounts.
    signature: Vec<u8>,
}

impl State {
    pub fn new(meta: VaultMeta, rows: &[Row], keys: &VaultKeys) -> State {
        State {
            signature: sign(&meta, rows, keys),
            meta,
        }
    }

    /// Reads everything within one transaction. Otherwise the header and the
    /// accounts might be from before and after something that another window
    /// saved, which looks just like tampering.
    pub fn read(tx: &Transaction<'_>, keys: &VaultKeys) -> Result<State> {
        Ok(State::new(VaultMeta::load(tx)?, &Row::all(tx)?, keys))
    }

    /// Whether only someone with the keys can have left it like this, and later
    /// than `known`. An older copy put in its place has a good signature, too.
    pub fn follows(&self, known: &VaultMeta) -> bool {
        self.signature == self.meta.vault_mac && self.meta.vault_serial >= known.vault_serial
    }
}

/// The signature over the whole vault.
///
/// Every field is bound to its row, but that says nothing about *which* rows
/// should exist. This covers the whole set plus a serial that only ever goes
/// up, so a deleted row, an inserted row, or an older header spliced back in is
/// caught.
///
/// It does not catch a rollback to a genuinely older *complete* state unless a
/// window was open at the time — that would need state kept outside the file —
/// and the README says so.
pub fn sign(meta: &VaultMeta, rows: &[Row], keys: &VaultKeys) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(keys.meta_key().raw())
        .expect("HMAC accepts any key length");

    // Length-prefixed, for the same reason as the AAD encoding: plain
    // concatenation would let an attacker shift a boundary without changing
    // the input.
    let mut part = |bytes: &[u8]| {
        mac.update(&(bytes.len() as u32).to_le_bytes());
        mac.update(bytes);
    };

    part(b"neko-auth/vault-mac/v1");
    part(&[meta.format_version]);
    part(&meta.schema_version.to_le_bytes());
    part(meta.kdf.algorithm_id().as_bytes());
    part(&meta.kdf.m_cost().to_le_bytes());
    part(&meta.kdf.t_cost().to_le_bytes());
    part(&meta.kdf.p_cost().to_le_bytes());
    part(&meta.salt);
    part(&meta.dek_generation.to_le_bytes());
    part(&meta.vault_serial.to_le_bytes());
    part(&(rows.len() as u32).to_le_bytes());

    let mut sorted: Vec<&Row> = rows.iter().collect();
    sorted.sort_by_key(|row| row.raw_id());
    for row in sorted {
        part(row.raw_id());
        part(&row.digest());
    }

    mac.finalize().into_bytes().to_vec()
}
