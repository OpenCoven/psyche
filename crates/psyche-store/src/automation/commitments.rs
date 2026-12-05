//! Positive, append-only commitments in the original reservation database.
//! Ordinary homes stay at version 1 until the first protected request.
use super::{Error, Result};
use psyche_core::digest::Sha256Digest;
use rusqlite::{Connection, Transaction, params};

pub(super) const TABLE: &str = "CREATE TABLE protected_commitments (execution TEXT NOT NULL REFERENCES reservations(execution), phase INTEGER NOT NULL CHECK(phase BETWEEN 1 AND 3), digest TEXT NOT NULL, PRIMARY KEY(execution,phase)) STRICT";

/// Immutable commitments for an opted-in graph, in admission order.
#[derive(Debug, PartialEq, Eq)]
pub struct Commitment {
    /// Digest of the complete, signed pending packet.
    pub pending: Sha256Digest,
    /// Digest of the complete, signed approval.
    pub applied: Option<Sha256Digest>,
    terminal: Option<Sha256Digest>,
}

impl Commitment {
    pub(super) fn check_terminal(&self, receipt: Option<&[u8]>) -> Result<()> {
        if self.terminal != receipt.map(Sha256Digest::from_raw_bytes) {
            return Err(Error::Storage);
        }
        Ok(())
    }
}

pub(super) fn load(db: &Connection, execution: &str) -> Result<Option<Commitment>> {
    if db.pragma_query_value::<u32, _>(None, "user_version", |r| r.get(0))? == 1 {
        return Ok(None);
    }
    let mut stmt = db.prepare(
        "SELECT phase,digest FROM protected_commitments WHERE execution=? ORDER BY phase",
    )?;
    let mut rows = stmt.query([execution])?;
    let mut values = Vec::new();
    while let Some(row) = rows.next()? {
        let phase: i64 = row.get(0)?;
        if phase != i64::try_from(values.len() + 1).map_err(|_| Error::Storage)? || phase > 3 {
            return Err(Error::Storage);
        }
        let value: String = row.get(1)?;
        values.push(Sha256Digest::parse(&value).map_err(|_| Error::Storage)?);
    }
    let mut values = values.into_iter();
    Ok(values.next().map(|pending| Commitment {
        pending,
        applied: values.next(),
        terminal: values.next(),
    }))
}

pub(super) fn append(
    tx: &Transaction<'_>,
    execution: &str,
    phase: u8,
    packet: &[u8],
) -> Result<()> {
    if tx.pragma_query_value::<u32, _>(None, "user_version", |r| r.get(0))? == 1 {
        if phase != 1 {
            return Err(Error::Storage);
        }
        tx.execute(TABLE, [])?;
        tx.pragma_update(None, "user_version", 2)?;
        super::validate(tx, super::LEDGER)?;
    }
    let digest = Sha256Digest::from_raw_bytes(packet);
    tx.execute(
        "INSERT INTO protected_commitments(execution,phase,digest) VALUES(?,?,?)",
        params![execution, phase, digest.as_str()],
    )?;
    Ok(())
}
