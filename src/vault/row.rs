//! One account as it is in the file: every field sealed on its own, and any of
//! them possibly damaged.
//!
//! Nothing here fails over what a row has in it. That all the others go on
//! working when one is damaged is the whole practical payoff of encrypting
//! field by field.

use anyhow::{anyhow, Result};
use rusqlite::{Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::record::RecordParams;
use super::schema::SCHEMA_VERSION;
use super::{Account, Id};
use crate::crypto::{self, Aad, Column, Table, VaultKeys, FORMAT_VERSION};
use crate::otp::now;
use crate::otp::uri::OtpAuth;

/// `None` for something that is not even of the right type: SQLite takes
/// anything in any column.
type Field = Option<Vec<u8>>;

pub struct Row {
    id: Field,
    generation: Option<i64>,
    issuer: Field,
    label: Field,
    secret: Field,
    params: Field,
}

impl Row {
    /// Every account, in no particular order.
    pub fn all(conn: &Connection) -> Result<Vec<Row>> {
        let mut query = conn.prepare(
            "SELECT uuid, dek_generation, ct_issuer, ct_label, ct_secret, ct_params
             FROM accounts",
        )?;
        let rows = query.query_map([], Row::read)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn find(conn: &Connection, id: &Id) -> Result<Option<Row>> {
        let found = conn.query_row(
            "SELECT uuid, dek_generation, ct_issuer, ct_label, ct_secret, ct_params
             FROM accounts WHERE uuid = ?1",
            [&id[..]],
            Row::read,
        );
        Ok(found.optional()?)
    }

    fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
        let field = |column| {
            let value = row.get_ref(column)?;
            Ok::<Field, rusqlite::Error>(value.as_blob().ok().map(<[u8]>::to_vec))
        };
        Ok(Row {
            id: field(0)?,
            generation: row.get_ref(1)?.as_i64().ok(),
            issuer: field(2)?,
            label: field(3)?,
            secret: field(4)?,
            params: field(5)?,
        })
    }

    /// Stores a new account.
    pub fn insert(
        conn: &Connection,
        keys: &VaultKeys,
        generation: u32,
        entry: &OtpAuth,
        notes: Option<String>,
    ) -> Result<Id> {
        entry.params.validate().map_err(|e| anyhow!("{e}"))?;
        let id = crypto::random_bytes::<16>()?;
        let timestamp = now();
        let record = RecordParams {
            params: entry.params,
            created_at: timestamp,
            updated_at: timestamp,
            notes,
        };
        let issuer = entry.issuer.as_deref().unwrap_or_default();
        let sealed = |column, plain: &[u8]| seal(keys, &id, generation, column, plain);
        conn.execute(
            "INSERT INTO accounts (uuid, dek_generation, ct_issuer, ct_label, ct_secret, ct_params)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                &id[..],
                i64::from(generation),
                sealed(Column::Issuer, issuer.as_bytes())?,
                sealed(Column::Label, entry.account.as_bytes())?,
                sealed(Column::Secret, &entry.secret)?,
                sealed(Column::Params, &record.encode())?,
            ],
        )?;
        Ok(id)
    }

    /// Replaces one field in the file.
    pub fn put(
        &self,
        conn: &Connection,
        keys: &VaultKeys,
        column: Column,
        plain: &[u8],
    ) -> Result<()> {
        let query = match column {
            Column::Issuer => "UPDATE accounts SET ct_issuer = ?1 WHERE uuid = ?2",
            Column::Label => "UPDATE accounts SET ct_label = ?1 WHERE uuid = ?2",
            Column::Secret => "UPDATE accounts SET ct_secret = ?1 WHERE uuid = ?2",
            Column::Params => "UPDATE accounts SET ct_params = ?1 WHERE uuid = ?2",
        };
        if let (Some(id), Some(generation)) = (self.id(), self.generation()) {
            let sealed = seal(keys, &id, generation, column, plain)?;
            conn.execute(query, rusqlite::params![sealed, &id[..]])?;
        }
        Ok(())
    }

    /// What the signature over the vault covers of this row, along with its id.
    pub fn digest(&self) -> [u8; 32] {
        let generation = self.generation.map(i64::to_le_bytes);
        let mut hash = Sha256::new();
        for field in [
            generation.as_ref().map(|bytes| &bytes[..]),
            self.issuer.as_deref(),
            self.label.as_deref(),
            self.secret.as_deref(),
            self.params.as_deref(),
        ] {
            // Nothing that belongs there is anywhere near this long.
            let length = field.map_or(u32::MAX, |field| field.len() as u32);
            hash.update(length.to_le_bytes());
            hash.update(field.unwrap_or_default());
        }
        hash.finalize().into()
    }

    pub fn raw_id(&self) -> &[u8] {
        self.id.as_deref().unwrap_or_default()
    }

    fn id(&self) -> Option<Id> {
        self.id.as_deref()?.try_into().ok()
    }

    fn generation(&self) -> Option<u32> {
        self.generation
            .map(|g| u32::try_from(g).unwrap_or(u32::MAX))
    }

    /// Whatever there is to be known about the account. `None` if not even its
    /// id makes sense: nothing could be done about it then.
    pub fn account(&self, keys: &VaultKeys) -> Option<Account> {
        let uuid = self.id()?;
        let issuer = self.text(keys, Column::Issuer).filter(|i| !i.is_empty());
        let label = self.text(keys, Column::Label).unwrap_or_else(|| {
            // It has to go by some name.
            let id = || uuid[..4].iter().map(|b| format!("{b:02x}")).collect();
            issuer.as_ref().map_or_else(id, |_| String::new())
        });
        let record = self.record(keys);
        let damaged = record.is_none();
        let record = record.unwrap_or_default();
        Some(Account {
            uuid,
            issuer,
            label,
            params: record.params,
            created_at: record.created_at,
            updated_at: record.updated_at,
            notes: record.notes,
            damaged,
        })
    }

    pub fn record(&self, keys: &VaultKeys) -> Option<RecordParams> {
        RecordParams::decode(&self.open(keys, Column::Params)?).ok()
    }

    pub fn secret(&self, keys: &VaultKeys) -> Option<Zeroizing<Vec<u8>>> {
        self.open(keys, Column::Secret)
    }

    /// Whether every part of it can be read.
    pub fn is_sound(&self, keys: &VaultKeys) -> bool {
        self.text(keys, Column::Issuer).is_some()
            && self.text(keys, Column::Label).is_some()
            && self.secret(keys).is_some()
            && self.record(keys).is_some()
    }

    fn text(&self, keys: &VaultKeys, column: Column) -> Option<String> {
        String::from_utf8(self.open(keys, column)?.to_vec()).ok()
    }

    fn open(&self, keys: &VaultKeys, column: Column) -> Option<Zeroizing<Vec<u8>>> {
        let field = match column {
            Column::Issuer => &self.issuer,
            Column::Label => &self.label,
            Column::Secret => &self.secret,
            Column::Params => &self.params,
        };
        let aad = aad(&self.id()?, self.generation()?, column);
        crypto::open_field(keys.field_key(), &aad, field.as_deref()?).ok()
    }
}

fn seal(
    keys: &VaultKeys,
    id: &Id,
    generation: u32,
    column: Column,
    plain: &[u8],
) -> Result<Vec<u8>> {
    crypto::seal_field(keys.field_key(), &aad(id, generation, column), plain)
        .map_err(|e| anyhow!("{e}"))
}

/// Ties a field to its place, so that it does not open anywhere else.
fn aad(id: &Id, generation: u32, column: Column) -> Aad {
    Aad::field(
        FORMAT_VERSION,
        SCHEMA_VERSION,
        Table::Accounts,
        column,
        id,
        generation,
    )
}
