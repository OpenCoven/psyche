//! Offline owner interaction candidate. Use a dedicated adjunct, never the live database.
//! The signed packets are supporting evidence for canonical rows, never dispatch tokens.
#![allow(missing_docs)]
pub mod effects;
pub mod explanation;
pub mod signer;
use crate::{Store, StoreError, admission, records};
use ed25519_dalek::{Signature, VerifyingKey};
use psyche_core::{
    contracts::{
        Approval, ApprovalConsumption, ApprovalResponse, CanonicalDocument as Doc,
        RecordKind as Kind, SchemaKind as Schema, SchemaVersion, approval::ApprovalDecision,
    },
    digest::{Sha256Digest as Hash, canonical_bytes, digest},
    id::RecordId,
};
use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::path::Path;
use time::OffsetDateTime;

pub const PROFILE: &str = admission::OWNER_PROFILE;
const CAPACITY: u16 = 32;
const LIMIT: usize = 8192;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub objective: Hash,
    pub intent: RecordId,
    pub graph: RecordId,
    pub lane: RecordId,
    pub initiator: String,
    pub owner: String,
    pub producer: String,
    pub native_approval: Hash,
    pub execution: Hash,
    pub attempt: RecordId,
    pub action: Hash,
    pub project: Hash,
    pub revision: Hash,
    pub measurement: Hash,
    pub independent_review: Hash,
    pub scope: Hash,
    pub authority_revision: Hash,
    pub expires: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Fact {
    Request {
        proposal: Box<Proposal>,
    },
    Answer {
        request: Hash,
        owner: String,
        decision: ApprovalDecision,
    },
    Acknowledge {
        answer: Hash,
    },
    Consume {
        answer: Hash,
        attempt: RecordId,
        action: Hash,
    },
    Revoke {
        request: Hash,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Packet {
    pub profile: String,
    pub approval: RecordId,
    pub at: i64,
    pub fact: Fact,
    /// Signatures in the profile's fixed role order. No in-band trust anchors.
    pub signatures: Vec<Vec<u8>>,
}

/// Provisioned offline by the verifier, never deserialized from the wire.
/// The original bindings survive withdrawal of current eligibility.
#[derive(Debug)]
pub struct Pins {
    pub identity: VerifyingKey,
    pub threads: VerifyingKey,
    pub coven: VerifyingKey,
    pub measurement: VerifyingKey,
    pub reviewer: VerifyingKey,
    pub owner: String,
    pub producer: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denial {
    Unsupported,
    Malformed,
    Unauthenticated,
    WrongContext,
    Conflict,
    Stale,
    /// Signed later than the local clock. Nothing was written. The same bytes
    /// become admissible once the clock reaches the signed time.
    NotYetValid,
    Missing,
    Corrupt,
    Policy,
    SignerTimeout,
    SignerUnavailable,
    Unavailable,
}
type Result<T> = std::result::Result<T, Denial>;
impl From<StoreError> for Denial {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::AdmissionDenied { .. } => Self::Policy,
            StoreError::UnsupportedDatabaseVersion { .. } => Self::Unsupported,
            StoreError::RecordConflict { .. } => Self::Conflict,
            StoreError::DatabaseCorruption => Self::Corrupt,
            _ => Self::Unavailable,
        }
    }
}
impl From<rusqlite::Error> for Denial {
    fn from(_: rusqlite::Error) -> Self {
        Self::Unavailable
    }
}

fn bytes<T: Serialize>(v: &T) -> Result<Vec<u8>> {
    canonical_bytes(v).map_err(|_| Denial::Malformed)
}
fn hash<T: Serialize>(v: &T) -> Result<Hash> {
    digest(v).map_err(|_| Denial::Malformed)
}
fn time(at: i64) -> Result<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp(at).map_err(|_| Denial::Malformed)
}
fn version(kind: Schema) -> SchemaVersion {
    SchemaVersion { kind, major: 1 }
}
fn named(kind: Kind, producer: &str, reference: &Hash) -> Result<RecordId> {
    let h = hash(&(PROFILE, kind.prefix(), producer, reference))?;
    let n = u128::from_str_radix(&h.as_str()[7..39], 16).map_err(|_| Denial::Malformed)?;
    RecordId::parse(kind, &format!("{}{}", kind.prefix(), ulid::Ulid::from(n)))
        .map_err(|_| Denial::Malformed)
}
impl Proposal {
    pub fn approval(&self) -> Result<RecordId> {
        named(Kind::Approval, &self.producer, &self.native_approval)
    }
    fn check(&self, pins: &Pins, id: &RecordId) -> Result<()> {
        for (kind, key) in [
            (Kind::Intent, &self.intent),
            (Kind::Graph, &self.graph),
            (Kind::GraphNode, &self.lane),
            (Kind::Attempt, &self.attempt),
        ] {
            RecordId::parse(kind, key.as_str()).map_err(|_| Denial::WrongContext)?;
        }
        principal(&self.initiator)?;
        if self.owner != pins.owner
            || self.producer != pins.producer
            || self.owner == self.producer
            || &self.approval()? != id
            || self.measurement == self.independent_review
        {
            return Err(Denial::WrongContext);
        }
        Ok(())
    }
}
fn principal(value: &str) -> Result<()> {
    if !(1..=96).contains(&value.len())
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b":._-".contains(&b))
    {
        return Err(Denial::Malformed);
    }

    Ok(())
}

impl Pins {
    fn checked_roles(&self) -> Result<[(&'static str, VerifyingKey); 5]> {
        principal(&self.owner)?;
        principal(&self.producer)?;
        if self.owner == self.producer {
            return Err(Denial::WrongContext);
        }
        let roles = [
            ("identity", self.identity),
            ("threads", self.threads),
            ("coven", self.coven),
            ("measurement_passed", self.measurement),
            ("independent_passed", self.reviewer),
        ];
        for (i, (_, key)) in roles.iter().enumerate() {
            if key.is_weak() || roles[..i].iter().any(|(_, k)| k == key) {
                return Err(Denial::Unauthenticated);
            }
        }
        Ok(roles)
    }
}

impl Packet {
    pub fn signing_bytes(&self, role: &str) -> Result<Vec<u8>> {
        bytes(&(&self.profile, role, &self.approval, self.at, &self.fact))
    }
    pub fn decode(raw: &[u8], pins: &Pins) -> Result<Self> {
        if raw.len() > LIMIT {
            return Err(Denial::Malformed);
        }
        let p: Self = serde_json::from_slice(raw).map_err(|_| Denial::Malformed)?;
        if p.profile != PROFILE {
            return Err(Denial::Unsupported);
        }
        if bytes(&p)? != raw {
            return Err(Denial::Malformed);
        }
        let roles = pins.checked_roles()?;
        let required: &[usize] = match &p.fact {
            Fact::Request { proposal } => {
                proposal.check(pins, &p.approval)?;
                &[0, 1, 2, 3, 4]
            }
            Fact::Answer { owner, .. } if owner != &pins.owner => return Err(Denial::WrongContext),
            Fact::Answer { .. } | Fact::Acknowledge { .. } => &[1],
            Fact::Consume { .. } => &[1, 2],
            Fact::Revoke { .. } => &[2],
        };
        if required.len() != p.signatures.len() {
            return Err(Denial::Unauthenticated);
        }
        for (&i, sig) in required.iter().zip(&p.signatures) {
            let (role, key) = roles[i];
            let sig = Signature::from_slice(sig).map_err(|_| Denial::Unauthenticated)?;
            key.verify_strict(&p.signing_bytes(role)?, &sig)
                .map_err(|_| Denial::Unauthenticated)?;
        }
        time(p.at)?;
        Ok(p)
    }
}

/// Immutable evidence references. No effect or settlement can be inferred.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Recovery {
    pub profile: String,
    pub approval: RecordId,
    pub proposal: Proposal,
    pub request: Hash,
    pub decision: Option<ApprovalDecision>,
    pub answer: Option<Hash>,
    pub acknowledged: Option<Hash>,
    pub consumed: Option<Hash>,
    pub consumption_proof: Option<(Hash, i64)>,
    pub answer_proof: Option<Hash>,
    pub revoked: Option<Hash>,
    pub effect: Unknown,
    pub receipt: Unknown,
    pub settlement: Unknown,
    pub authorized_actions: [String; 0],
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Unknown {
    Unknown,
}

#[derive(Default)]
struct History {
    events: Vec<explanation::Event>,
    view: Option<Recovery>,
    // Acknowledgement and use are independent children of the same answer.
    prerequisite_at: Option<i64>,
    latest_challenge: Option<i64>,
    documents: Vec<Doc>,
}
impl History {
    fn apply(&mut self, p: &Packet) -> Result<()> {
        let reference = hash(p)?;
        // Compare a signed event with its causal parent, never with an
        // unrelated sibling. Revocation can only narrow future eligibility.
        if !matches!(p.fact, Fact::Revoke { .. })
            && self.prerequisite_at.is_some_and(|at| p.at < at)
        {
            return Err(Denial::Stale);
        }
        if matches!(p.fact, Fact::Request { .. } | Fact::Answer { .. }) {
            self.prerequisite_at = Some(p.at);
        }
        if let Fact::Request { proposal: q } = &p.fact {
            if self.view.is_some() {
                return Err(Denial::Conflict);
            }
            if p.at >= q.expires {
                return Err(Denial::Stale);
            }
            self.documents.push(Doc::Approval(Approval {
                schema_version: version(Schema::Approval),
                approval_id: p.approval.clone(),
                node_id: q.lane.clone(),
                requester_principal_id: q.initiator.clone(),
                decision: None,
                expires_at: time(q.expires)?,
            }));
            self.view = Some(Recovery {
                profile: PROFILE.into(),
                approval: p.approval.clone(),
                proposal: *q.clone(),
                request: reference,
                decision: None,
                answer: None,
                acknowledged: None,
                consumed: None,
                consumption_proof: None,
                answer_proof: None,
                revoked: None,
                effect: Unknown::Unknown,
                receipt: Unknown::Unknown,
                settlement: Unknown::Unknown,
                authorized_actions: [],
            });
            return Ok(());
        }
        let v = self.view.as_mut().ok_or(Denial::Missing)?;
        let q = &v.proposal;
        let response_id = named(Kind::ApprovalResponse, &q.producer, &q.native_approval)?;
        match &p.fact {
            Fact::Answer {
                request,
                owner,
                decision,
            } => {
                if request != &v.request || owner != &q.owner {
                    return Err(Denial::WrongContext);
                }
                if v.answer.is_some() {
                    return Err(Denial::Conflict);
                }
                if v.revoked.is_some()
                    || (p.at >= q.expires) != (*decision == ApprovalDecision::Expired)
                {
                    return Err(Denial::Stale);
                }
                self.documents.push(Doc::ApprovalResponse(ApprovalResponse {
                    schema_version: version(Schema::ApprovalResponse),
                    approval_response_id: response_id,
                    approval_id: v.approval.clone(),
                    node_id: q.lane.clone(),
                    responder_principal_id: owner.clone(),
                    decision: *decision,
                    approved_action_digest: q.action.clone(),
                    scope_digest: q.scope.clone(),
                    authority_evidence_digest: reference.clone(),
                    responded_at: time(p.at)?,
                }));
                v.answer = Some(reference);
                v.decision = Some(*decision);
            }
            Fact::Consume {
                answer,
                attempt,
                action,
            } => {
                if v.answer.as_ref() != Some(answer) || attempt != &q.attempt || action != &q.action
                {
                    return Err(Denial::WrongContext);
                }
                if v.decision != Some(ApprovalDecision::Approved)
                    || v.revoked.is_some()
                    || p.at >= q.expires
                {
                    return Err(Denial::Stale);
                }
                if v.consumed.is_some() {
                    return Err(Denial::Conflict);
                }
                self.documents
                    .push(Doc::ApprovalConsumption(ApprovalConsumption {
                        schema_version: version(Schema::ApprovalConsumption),
                        approval_consumption_id: named(
                            Kind::ApprovalConsumption,
                            &q.producer,
                            &q.native_approval,
                        )?,
                        approval_response_id: response_id,
                        approval_id: v.approval.clone(),
                        attempt_id: attempt.clone(),
                        consumed_action_digest: action.clone(),
                        consumed_at: time(p.at)?,
                    }));
                v.consumed = Some(reference);
            }
            Fact::Acknowledge { answer } => {
                if v.answer.as_ref() != Some(answer) {
                    return Err(Denial::WrongContext);
                }
                if v.acknowledged.is_some() {
                    return Err(Denial::Conflict);
                }
                v.acknowledged = Some(reference);
            }
            Fact::Revoke { request } => {
                if request != &v.request {
                    return Err(Denial::WrongContext);
                }
                if v.revoked.is_some() {
                    return Err(Denial::Conflict);
                }
                v.revoked = Some(reference);
            }
            Fact::Request { .. } => return Err(Denial::Conflict),
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    packet: Packet,
    committed: i64,
    nonce: String,
    current: Vec<Vec<u8>>,
}
fn needs_current(f: &Fact) -> bool {
    !matches!(
        f,
        Fact::Revoke { .. }
            | Fact::Acknowledge { .. }
            | Fact::Answer {
                decision: ApprovalDecision::Expired,
                ..
            }
    )
}
impl Evidence {
    fn challenge(&self, request: &Hash) -> Result<Vec<u8>> {
        bytes(&(
            PROFILE,
            "current",
            request,
            hash(&self.packet)?,
            self.committed,
            &self.nonce,
        ))
    }
    fn verify(&self, v: &mut Recovery, pins: &Pins) -> Result<()> {
        if self.committed < self.packet.at {
            return Err(Denial::Stale);
        }
        if needs_current(&self.packet.fact) {
            if self.committed >= v.proposal.expires || self.current.len() != 2 {
                return Err(Denial::Stale);
            }
            let msg = self.challenge(&v.request)?;
            for (k, s) in [pins.threads, pins.coven].iter().zip(&self.current) {
                k.verify_strict(
                    &msg,
                    &Signature::from_slice(s).map_err(|_| Denial::Unauthenticated)?,
                )
                .map_err(|_| Denial::Unauthenticated)?;
            }
        } else if !self.current.is_empty() {
            return Err(Denial::Corrupt);
        }
        match self.packet.fact {
            Fact::Consume { .. } => v.consumption_proof = Some((hash(self)?, self.committed)),
            Fact::Answer { .. } => v.answer_proof = Some(hash(self)?),
            _ => {}
        }
        Ok(())
    }
}
fn history(db: &Connection, id: &RecordId, pins: &Pins) -> Result<History> {
    let mut state = History::default();
    let mut stmt = db.prepare(
        "SELECT CASE WHEN length(public_details_json)<=12288 THEN public_details_json END, created_at, sequence
         FROM audit_events WHERE event_code=? AND correlation_id=? ORDER BY sequence LIMIT 6",
    )?;
    let mut rows = stmt.query(params![PROFILE, id.as_str()])?;
    while let Some(row) = rows.next()? {
        let raw: Vec<u8> = row.get::<_, Option<_>>(0)?.ok_or(Denial::Corrupt)?;
        let evidence: Evidence = serde_json::from_slice(&raw).map_err(|_| Denial::Corrupt)?;
        let created: String = row.get(1)?;
        let timestamp =
            OffsetDateTime::parse(&created, &time::format_description::well_known::Rfc3339)
                .map_err(|_| Denial::Corrupt)?;
        if timestamp.unix_timestamp() != evidence.committed
            || evidence.nonce.len() != 64
            || !evidence
                .nonce
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'A'..=b'F'))
            || bytes(&evidence)? != raw
        {
            return Err(Denial::Corrupt);
        }
        let p = Packet::decode(&bytes(&evidence.packet)?, pins)?;
        if &p.approval != id {
            return Err(Denial::Corrupt);
        }
        // These are authenticated persisted rows, not a new submission.
        // A second answer or an impossible order is a broken history.
        state.apply(&p).map_err(|_| Denial::Corrupt)?;
        evidence.verify(state.view.as_mut().ok_or(Denial::Corrupt)?, pins)?;
        state
            .events
            .push(explanation::Event::verified(row.get(2)?, &evidence, &raw)?);
        // Historical readers retain verified facts even across an old clock
        // rollback. Only a fresh eligibility check must meet the high water.
        if needs_current(&p.fact) {
            state.latest_challenge = Some(
                state
                    .latest_challenge
                    .map_or(evidence.committed, |last| last.max(evidence.committed)),
            );
        }
    }
    for doc in &state.documents {
        let key = doc.persistable_record_id().ok_or(Denial::Corrupt)?;
        let found = records::load_document(db, doc.schema_version().kind, key)?;
        if found.as_ref() != Some(doc) {
            return Err(Denial::Corrupt);
        }
    }
    Ok(state)
}

fn domain(pins: &Pins) -> Result<Hash> {
    hash(&(
        admission::OWNER_STORE,
        &pins.owner,
        &pins.producer,
        [
            pins.identity,
            pins.threads,
            pins.coven,
            pins.measurement,
            pins.reviewer,
        ]
        .map(|k| k.to_bytes()),
    ))
}

/// Create a new, dedicated adjunct. Never mark an existing database, even an empty one.
/// An interrupted initialization leaves an unusable file for explicit inspection.
pub fn initialize(path: &Path, pins: &Pins) -> Result<()> {
    initialize_inner(path, pins, |_| {})
}

#[cfg(feature = "test-fault-injection")]
#[doc(hidden)]
pub fn interrupted_initialize(path: &Path, pins: &Pins, point: &str) -> Result<()> {
    initialize_inner(path, pins, |stage| {
        if point == stage {
            std::process::exit(88)
        }
    })
}

fn initialize_inner(path: &Path, pins: &Pins, checkpoint: impl Fn(&str)) -> Result<()> {
    pins.checked_roles()?;
    let (_, state) = crate::connection::prepare(path)?;
    if state != crate::connection::DatabaseFileState::Created {
        return Err(Denial::Conflict);
    }
    checkpoint("created");
    let mut store = Store::open(path)?;
    checkpoint("migrated");
    let tx = store
        .connection
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    if tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM audit_events UNION ALL SELECT 1 FROM canonical_records)",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Denial::Conflict);
    }
    let created = OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|_| Denial::Unavailable)?;
    tx.execute(
        "INSERT INTO audit_events(event_code,correlation_id,public_details_json,created_at)
         VALUES(?,?,?,?)",
        params![
            admission::OWNER_STORE,
            domain(pins)?.as_str(),
            b"{}".as_slice(),
            created
        ],
    )?;
    checkpoint("marked");
    tx.commit()?;
    checkpoint("initialized");
    Ok(())
}

// Match all canonical approval rows against a bounded inventory, including
// responses and consumptions whose parent request has disappeared. Full
// document/signature verification remains in history() for each returned ID.
fn match_documents(
    db: &Connection,
    mut expected: std::collections::BTreeSet<(String, String)>,
) -> Result<()> {
    let mut stmt=db.prepare(
        "SELECT kind, CASE WHEN length(canonical_json)<=8192 THEN
             CASE WHEN json_valid(CAST(canonical_json AS TEXT)) THEN
               json_extract(CAST(canonical_json AS TEXT),'$.approval_id')
             END END
         FROM canonical_records WHERE kind IN ('approval','approval_response','approval_consumption')
         LIMIT ?"
    )?;
    let mut rows = stmt.query([3 * CAPACITY + 1])?;
    while let Some(row) = rows.next()? {
        let kind: String = row.get(0)?;
        let approval: String = row.get(1).map_err(|_| Denial::Corrupt)?;
        if !expected.remove(&(kind, approval)) {
            return Err(Denial::Corrupt);
        }
    }
    if !expected.is_empty() {
        return Err(Denial::Corrupt);
    }
    Ok(())
}

// A removed trailing revocation has no matching canonical document. Check
// SQLite's transactional high water as well as the retained event routing.
// This cannot distinguish a consistent old backup from the latest database.
fn check_log(db: &Connection, pins: &Pins, allow_legacy: bool) -> Result<()> {
    pins.checked_roles()?;
    const MAX_EVENTS: u16 = 1 + 5 * CAPACITY;
    let mut stmt = db.prepare(
        "SELECT sequence, event_code=?1, event_code=?4,
           CASE WHEN event_code=?1 AND correlation_id=?2 AND public_details_json=?3 THEN 'marker'
                WHEN event_code=?4 AND length(public_details_json)<=12288 THEN
                  CASE WHEN json_valid(CAST(public_details_json AS TEXT)) THEN
                    CASE WHEN correlation_id=json_extract(CAST(public_details_json AS TEXT),'$.packet.approval')
                         THEN json_extract(CAST(public_details_json AS TEXT),'$.packet.fact.kind')
                    END
                  END
           END, CASE WHEN length(correlation_id)<=96 THEN correlation_id END
         FROM audit_events ORDER BY sequence LIMIT ?5",
    )?;
    let mut rows = stmt.query(params![
        admission::OWNER_STORE,
        domain(pins)?.as_str(),
        b"{}".as_slice(),
        PROFILE,
        MAX_EVENTS + 1
    ])?;
    let mut count = 0;
    let mut requests = std::collections::BTreeSet::new();
    let mut expected = std::collections::BTreeSet::new();
    while let Some(row) = rows.next()? {
        count += 1;
        if count > MAX_EVENTS || row.get::<_, i64>(0)? != i64::from(count) {
            return Err(Denial::Corrupt);
        }
        let marker: bool = row.get(1)?;
        let profile: bool = row.get(2)?;
        let fact: Option<String> = row.get(3).map_err(|_| Denial::Corrupt)?;
        if count == 1 && marker {
            if fact.as_deref() != Some("marker") {
                return Err(Denial::Unsupported);
            }
            continue;
        }
        if count == 1 && (!allow_legacy || !profile) {
            return Err(Denial::Unsupported);
        }
        let approval: String = row.get(4).map_err(|_| Denial::Corrupt)?;
        let kind = match fact.as_deref() {
            Some("request") => {
                if !requests.insert(approval.clone()) || requests.len() > usize::from(CAPACITY) {
                    return Err(Denial::Corrupt);
                }
                "approval"
            }
            _ if !requests.contains(&approval) => return Err(Denial::Corrupt),
            Some("answer") => "approval_response",
            Some("consume") => "approval_consumption",
            Some("acknowledge" | "revoke") => continue,
            _ => return Err(Denial::Corrupt),
        };
        if !expected.insert((kind.to_owned(), approval)) {
            return Err(Denial::Corrupt);
        }
    }
    let (entries, last): (i64, Option<i64>) = db.query_row(
        "SELECT count(*),max(seq) FROM sqlite_sequence WHERE name='audit_events'",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if count == 0 && entries == 0 {
        return Err(Denial::Unsupported);
    }
    if entries != 1 || last != Some(i64::from(count)) {
        return Err(Denial::Corrupt);
    }
    match_documents(db, expected)
}

fn read_history(path: &Path, id: &RecordId, pins: &Pins) -> Result<History> {
    Store::inspect_existing(path, |s| {
        check_log(&s.connection, pins, true)?;
        history(&s.connection, id, pins)
    })?
    .ok_or(Denial::Missing)?
}

pub fn recover(path: &Path, id: &RecordId, pins: &Pins) -> Result<Recovery> {
    read_history(path, id, pins)?.view.ok_or(Denial::Missing)
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub original: Hash,
    pub replay: bool,
    pub recovery: Recovery,
}

/// Obtain independent Threads and Coven current eligibility signatures under the write lock.
/// Absence fails closed for new consent and consumption. Replays need only historical pins.
pub fn admit(
    path: &Path,
    raw: &[u8],
    pins: &Pins,
    current: impl FnOnce(&[u8]) -> Result<Vec<Vec<u8>>>,
) -> Result<Outcome> {
    admit_inner(path, raw, pins, current, |_| {}, OffsetDateTime::now_utc)
}

#[cfg(feature = "test-fault-injection")]
#[doc(hidden)]
pub fn interrupted(
    path: &Path,
    raw: &[u8],
    pins: &Pins,
    current: impl FnOnce(&[u8]) -> Result<Vec<Vec<u8>>>,
    point: &str,
) -> Result<Outcome> {
    admit_inner(
        path,
        raw,
        pins,
        current,
        |stage| {
            if stage == point {
                std::process::exit(86)
            }
        },
        OffsetDateTime::now_utc,
    )
}

#[cfg(feature = "test-fault-injection")]
#[doc(hidden)]
pub fn test_clock(
    path: &Path,
    raw: &[u8],
    pins: &Pins,
    current: impl FnOnce(&[u8]) -> Result<Vec<Vec<u8>>>,
    clock: impl Fn() -> OffsetDateTime,
) -> Result<Outcome> {
    admit_inner(path, raw, pins, current, |_| {}, clock)
}

fn admit_inner(
    path: &Path,
    raw: &[u8],
    pins: &Pins,
    current: impl FnOnce(&[u8]) -> Result<Vec<Vec<u8>>>,
    checkpoint: impl Fn(&str),
    clock: impl Fn() -> OffsetDateTime,
) -> Result<Outcome> {
    checkpoint("before_auth");
    let p = Packet::decode(raw, pins)?;
    checkpoint("authenticated");
    Store::inspect_existing(path, |s| check_log(&s.connection, pins, false))?
        .ok_or(Denial::Missing)??;
    let mut store = Store::open(path)?;
    checkpoint("before_lock");
    let tx = store
        .connection
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    checkpoint("locked");
    check_log(&tx, pins, false)?;
    let mut state = history(&tx, &p.approval, pins)?;
    let original = hash(&p)?;
    if let Some(v) = &state.view {
        if [
            Some(&v.request),
            v.answer.as_ref(),
            v.acknowledged.as_ref(),
            v.consumed.as_ref(),
            v.revoked.as_ref(),
        ]
        .contains(&Some(&original))
        {
            return Ok(Outcome {
                original,
                replay: true,
                recovery: v.clone(),
            });
        }
        if matches!(p.fact, Fact::Answer { .. }) && v.answer.is_some() {
            return Err(Denial::Conflict);
        }
    }
    if state.view.is_none() && matches!(p.fact, Fact::Request { .. }) {
        let count: u16 = tx.query_row(
            "SELECT count(*) FROM (SELECT 1 FROM canonical_records WHERE kind='approval' LIMIT ?)",
            [CAPACITY],
            |r| r.get(0),
        )?;
        if count >= CAPACITY {
            return Err(Denial::Unsupported);
        }
    }
    let before = state.documents.len();
    state.apply(&p)?;
    let mut recovery = state.view.ok_or(Denial::Missing)?;
    let now = clock();
    if p.at > now.unix_timestamp() {
        return Err(Denial::NotYetValid);
    }
    let mut evidence = Evidence {
        packet: p.clone(),
        committed: now.unix_timestamp(),
        nonce: tx.query_row("SELECT hex(randomblob(32))", [], |r| r.get(0))?,
        current: vec![],
    };
    if needs_current(&p.fact) {
        if state
            .latest_challenge
            .is_some_and(|at| evidence.committed < at)
        {
            return Err(Denial::Stale);
        }
        evidence.current = current(&evidence.challenge(&recovery.request)?)?;
    }
    evidence.verify(&mut recovery, pins)?;
    if needs_current(&p.fact) {
        let finished = clock();
        if finished < now || finished.unix_timestamp() >= recovery.proposal.expires {
            return Err(Denial::Stale);
        }
    }
    if let Some(doc) = state.documents.get(before) {
        match doc {
            Doc::ApprovalConsumption(c) => {
                admission::admit_approval_consumption_in_transaction(&tx, c)?;
            }
            _ => {
                records::insert_canonical_in_transaction(&tx, doc)?;
            }
        }
    }
    checkpoint("canonical");
    tx.execute("INSERT INTO audit_events(event_code,correlation_id,public_details_json,created_at) VALUES(?,?,?,?)",
        params![PROFILE,p.approval.as_str(),bytes(&evidence)?,now.format(&time::format_description::well_known::Rfc3339).map_err(|_|Denial::Unavailable)?])?;
    checkpoint("evidence");
    tx.commit()?;
    checkpoint("committed");
    Ok(Outcome {
        original,
        replay: false,
        recovery,
    })
}

/// Offline rediscovery over a dedicated owner adjunct. The Threads adapter
/// must authenticate a fresh session before signing this one-read challenge.
/// Fail closed on mixed trust domains and overflow. No cursor or live IPC.
pub fn discover(
    path: &Path,
    pins: &Pins,
    authenticate: impl FnOnce(&[u8]) -> Result<Vec<u8>>,
) -> Result<Vec<Recovery>> {
    pins.checked_roles()?;
    Store::inspect_existing(path,|s| {
        let db=&s.connection;
        let nonce:String=db.query_row("SELECT hex(randomblob(32))",[],|r|r.get(0))?;
        let challenge=bytes(&(PROFILE,"discover",&pins.owner,&pins.producer,nonce))?;
        let sig=authenticate(&challenge)?;
        pins.threads.verify_strict(&challenge,&Signature::from_slice(&sig).map_err(|_|Denial::Unauthenticated)?).map_err(|_|Denial::Unauthenticated)?;
        check_log(db,pins,true)?;
        let mut statement=db.prepare("SELECT record_id FROM canonical_records WHERE kind='approval' ORDER BY record_id LIMIT ?")?;
        let mut rows=statement.query([CAPACITY+1])?;
        let mut views=Vec::new();
        while let Some(row)=rows.next()?{
            if views.len()==usize::from(CAPACITY){return Err(Denial::Unsupported)}
            let id=RecordId::parse(Kind::Approval,&row.get::<_,String>(0)?).map_err(|_|Denial::Corrupt)?;
            views.push(history(db,&id,pins)?.view.ok_or(Denial::Corrupt)?);
        }
        let count:i64=db.query_row("SELECT count(DISTINCT correlation_id) FROM audit_events WHERE event_code=?",[PROFILE],|r|r.get(0))?;
        if usize::try_from(count).ok()!=Some(views.len()){return Err(Denial::Corrupt)}
        Ok(views)
    })?.ok_or(Denial::Missing)?
}
