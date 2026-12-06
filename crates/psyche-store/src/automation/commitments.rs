//! Positive, append-only commitments in the original reservation database.
//! Ordinary homes stay at version 1 until the first protected request.
use super::{Error, Result};
use psyche_core::digest::Sha256Digest;
use rusqlite::{Connection, Transaction, params};

pub(super) const TABLE: &str = "CREATE TABLE protected_commitments (execution TEXT NOT NULL REFERENCES reservations(execution), phase INTEGER NOT NULL CHECK(phase BETWEEN 1 AND 3), digest TEXT NOT NULL, PRIMARY KEY(execution,phase)) STRICT";

pub(super) const OUTCOMES: &str = "CREATE TABLE protected_outcomes (execution TEXT PRIMARY KEY NOT NULL REFERENCES reservations(execution), kind TEXT NOT NULL CHECK(kind IN ('issuance','close')), digest TEXT NOT NULL) STRICT";

/// Immutable commitments for an opted-in graph, in admission order.
#[derive(Debug, PartialEq, Eq)]
pub struct Commitment {
    /// Digest of the complete, signed pending packet.
    pub pending: Sha256Digest,
    /// Digest of the complete, signed approval.
    pub applied: Option<Sha256Digest>,
    /// Exclusive producer authorization branch (issuance reservation or no-effect closure).
    pub fence: Option<(String, Sha256Digest)>,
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
    let version: u32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version == 1 {
        return Ok(None);
    }
    let mut stmt = db.prepare(
        "SELECT phase,digest FROM protected_commitments WHERE execution=? ORDER BY phase",
    )?;
    let mut rows = stmt.query([execution])?;
    let mut phases = [None, None, None];
    while let Some(row) = rows.next()? {
        let phase = usize::from(row.get::<_, u8>(0)?);
        let digest: String = row.get(1)?;
        let slot = phases
            .get_mut(phase.checked_sub(1).ok_or(Error::Storage)?)
            .ok_or(Error::Storage)?;
        *slot = Some(Sha256Digest::parse(&digest).map_err(|_| Error::Storage)?);
    }
    let fence = if version == 3 {
        use rusqlite::OptionalExtension;
        let row: Option<(String, String)> = db
            .query_row(
                "SELECT kind,digest FROM protected_outcomes WHERE execution=?",
                [execution],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        row.map(|(kind, digest)| -> Result<_> {
            Ok((
                kind,
                Sha256Digest::parse(&digest).map_err(|_| Error::Storage)?,
            ))
        })
        .transpose()?
    } else {
        None
    };
    let [pending, applied, terminal] = phases;
    let Some(pending) = pending else {
        return if applied.is_none() && terminal.is_none() && fence.is_none() {
            Ok(None)
        } else {
            Err(Error::Storage)
        };
    };
    let closed = fence.as_ref().is_some_and(|(kind, _)| kind == "close");
    if (closed && applied.is_some()) || (terminal.is_some() && !closed && applied.is_none()) {
        return Err(Error::Storage);
    }
    Ok(Some(Commitment {
        pending,
        applied,
        terminal,
        fence,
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

pub(super) fn fence(tx: &Transaction<'_>, graph: &str, kind: &str, bytes: &[u8]) -> Result<()> {
    if tx.pragma_query_value::<u32, _>(None, "user_version", |r| r.get(0))? == 2 {
        tx.execute(OUTCOMES, [])?;
        tx.pragma_update(None, "user_version", 3)?;
        super::validate(tx, super::LEDGER)?;
    }
    tx.execute(
        "INSERT INTO protected_outcomes(execution,kind,digest) VALUES(?,?,?)",
        params![graph, kind, Sha256Digest::from_raw_bytes(bytes).as_str()],
    )?;
    Ok(())
}
