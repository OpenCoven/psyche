//! Approval and fixture evidence for a protected continuation of a retained worker pair.
use super::{Error, Result};
use crate::{Store, Transition, admission, connection, migrations, records, transitions};
use psyche_core::{
    contracts::{
        Approval, ApprovalConsumption, ApprovalResponse, CanonicalDocument as Doc, Evidence, Graph,
        GraphNode, RecordKind, SchemaKind, SchemaVersion,
        approval::ApprovalDecision,
        graph::{GraphState, NodeState},
    },
    digest::Sha256Digest,
    id::RecordId,
};
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use std::path::Path;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const DB: &str = "automation-protected-step.sqlite3";
const PENDING: &str = "protected_step_pending";
const APPLIED: &str = "protected_step_applied";
const MARKER: &[u8] = b"psyche protected fixture marker v1";

/// Original producer request and the atomically consumed signed answer, if any.
#[derive(Debug, PartialEq, Eq)]
pub struct Record {
    /// Canonical signed pending request.
    pub pending: Vec<u8>,
    /// Canonical signed approval.
    pub applied: Option<Vec<u8>>,
    /// Signed reservation which excludes closure even before approval delivery.
    pub issuance: Option<Vec<u8>>,
    /// Signed no-effect outcome, mutually exclusive with issuance and application.
    pub closed: Option<Vec<u8>>,
}

/// Authenticated bindings of one protected continuation.
#[derive(Debug)]
pub struct Identity<'a> {
    /// Producer trust namespace.
    pub producer: &'a str,
    /// This request uses the explicitly negotiated closure profile.
    pub close_enabled: bool,
    /// Original signed idempotency key.
    pub invocation: &'a str,
    /// Original signed attempt.
    pub attempt: &'a str,
    /// Retained pair execution.
    pub graph: &'a str,
    /// Retained verifier assignment.
    pub lane: &'a str,
    /// Protected step identity.
    pub step: &'a str,
    /// Immutable owner request.
    pub approval: &'a str,
    /// Exact action to authorize.
    pub request_digest: &'a str,
    /// Exact operation scope.
    pub scope_digest: &'a str,
    /// Signed request creation time.
    pub issued: OffsetDateTime,
    /// Signed request expiry.
    pub expires: OffsetDateTime,
}

/// The answer to the retained pending request.
#[derive(Debug)]
pub struct Decision<'a> {
    /// Immutable owner decision.
    pub reference: &'a str,
    /// Canonical producer attestation.
    pub packet: &'a [u8],
    /// Signed decision time.
    pub issued: OffsetDateTime,
}

struct LocalIds {
    graph: RecordId,
    node: RecordId,
    attempt: RecordId,
    approval: RecordId,
    marker: RecordId,
}

fn named(kind: RecordKind, fields: &[&str]) -> Result<RecordId> {
    let encoding = serde_json::to_vec(&("psyche.protected-step.id.v1", kind.prefix(), fields))
        .map_err(|_| Error::Storage)?;
    let hash = Sha256Digest::from_raw_bytes(&encoding);
    let hex = hash
        .as_str()
        .strip_prefix("sha256:")
        .ok_or(Error::Storage)?;
    let bits = u128::from_str_radix(&hex[..32], 16).map_err(|_| Error::Storage)?;
    RecordId::parse(
        kind,
        &format!("{}{}", kind.prefix(), ulid::Ulid::from(bits)),
    )
    .map_err(|_| Error::Storage)
}

impl Identity<'_> {
    fn ids(&self) -> Result<LocalIds> {
        Ok(LocalIds {
            graph: named(RecordKind::Graph, &[self.producer, self.graph])?,
            node: named(
                RecordKind::GraphNode,
                &[self.producer, self.graph, self.lane],
            )?,
            attempt: named(RecordKind::Attempt, &[self.producer, self.attempt])?,
            approval: named(RecordKind::Approval, &[self.producer, self.approval])?,
            marker: named(
                RecordKind::Evidence,
                &[self.producer, self.graph, self.lane, self.step],
            )?,
        })
    }
}

fn version(kind: SchemaKind) -> SchemaVersion {
    SchemaVersion { kind, major: 1 }
}

fn packet(db: &Connection, graph: &str, code: &str) -> Result<Option<Vec<u8>>> {
    let mut stmt=db.prepare("SELECT public_details_json FROM audit_events WHERE correlation_id=? AND event_code=? LIMIT 2")?;
    let mut rows = stmt.query(params![graph, code])?;
    let value = rows.next()?.map(|r| r.get(0)).transpose()?;
    if rows.next()?.is_some() {
        return Err(Error::Storage);
    }
    Ok(value)
}

fn find(db: &Connection, graph: &str) -> Result<Option<Record>> {
    let pending = packet(db, graph, PENDING)?;
    let applied = packet(db, graph, APPLIED)?;
    let issuance = packet(db, graph, "protected_step_issuance")?;
    let closed = packet(db, graph, "protected_step_closed")?;
    if closed.is_some() && (issuance.is_some() || applied.is_some()) {
        return Err(Error::Storage);
    }
    match pending {
        Some(pending) => Ok(Some(Record {
            pending,
            applied,
            issuance,
            closed,
        })),
        None if applied.is_none() && issuance.is_none() && closed.is_none() => Ok(None),
        None => Err(Error::Storage),
    }
}

fn read<T>(dir: &Path, absent: T, f: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
    let Some(mut db) = connection::open_existing_reader(&dir.join(DB))? else {
        return Ok(absent);
    };
    let tx = db.transaction()?;
    migrations::validate_current_schema(&tx)?;
    let result = f(&tx)?;
    tx.commit()?;
    Ok(result)
}

/// Recovers the original signed request. Reading an absent store creates no files.
pub fn lookup(dir: &Path, graph: &str) -> Result<Option<Record>> {
    read(dir, None, |tx| find(tx, graph))
}

/// Verifies the complete parent/adjunct relationship. A missing or older adjunct cannot
/// turn an opted-in pair into an ordinary one, or expose a consumed request as pending.
pub fn bound_lookup(
    dir: &Path,
    graph: &str,
    parent: Option<&super::commitments::Commitment>,
) -> Result<Option<Record>> {
    let record = lookup(dir, graph)?;
    match (&record, parent) {
        (None, None) => {}
        (Some(r), Some(c))
            if c.pending == Sha256Digest::from_raw_bytes(&r.pending)
                && c.applied == r.applied.as_deref().map(Sha256Digest::from_raw_bytes)
                && c.fence.as_ref().map(|(k, d)| (k.as_str(), d.clone()))
                    == r.issuance
                        .as_deref()
                        .map(|p| ("issuance", p))
                        .or_else(|| r.closed.as_deref().map(|p| ("close", p)))
                        .map(|(k, p)| (k, Sha256Digest::from_raw_bytes(p))) => {}
        _ => return Err(Error::Storage),
    }
    Ok(record)
}

/// Reopens canonical graph and lane transitions, consumption and independent fixture bytes.
pub fn observe(
    dir: &Path,
    id: &Identity<'_>,
    approved: Option<&Decision<'_>>,
) -> Result<Option<OffsetDateTime>> {
    read(dir, None, |tx| {
        observe_in_transaction(tx, id, approved).map(Some)
    })?
    .ok_or(Error::Storage)
}

fn observe_in_transaction(
    tx: &Transaction<'_>,
    id: &Identity<'_>,
    approved: Option<&Decision<'_>>,
) -> Result<Option<OffsetDateTime>> {
    let ids = id.ids()?;
    let graph = transitions::authenticated_history(tx, SchemaKind::Graph, &ids.graph)?;
    let node = transitions::authenticated_history(tx, SchemaKind::GraphNode, &ids.node)?;
    let marker = packet(tx, ids.marker.as_str(), "protected_fixture_append")?;
    let evidence = records::load_document(tx, SchemaKind::Evidence, &ids.marker)?;
    let Some(Doc::Approval(request)) =
        records::load_document(tx, SchemaKind::Approval, &ids.approval)?
    else {
        return Err(Error::Storage);
    };
    if request.node_id != ids.node
        || request.expires_at != id.expires
        || request.requester_principal_id != id.producer
    {
        return Err(Error::Storage);
    }
    let consumed_id = named(RecordKind::ApprovalConsumption, &[id.producer, id.approval])?;
    let consumption = records::load_document(tx, SchemaKind::ApprovalConsumption, &consumed_id)?;
    let (graph_state, node_state, consumed_at) = if let Some(answer) = approved {
        let response_id = named(
            RecordKind::ApprovalResponse,
            &[id.producer, answer.reference],
        )?;
        let Some(Doc::ApprovalResponse(response)) =
            records::load_document(tx, SchemaKind::ApprovalResponse, &response_id)?
        else {
            return Err(Error::Storage);
        };
        let Some(Doc::ApprovalConsumption(consumed)) = consumption else {
            return Err(Error::Storage);
        };
        let Some(Doc::Evidence(evidence)) = evidence else {
            return Err(Error::Storage);
        };
        psyche_core::contracts::approval::verify_approval_consumption(
            &request,
            &response,
            &consumed,
            &[],
        )
        .map_err(|_| Error::Storage)?;
        if response.scope_digest.as_str().strip_prefix("sha256:") != Some(id.scope_digest)
            || response
                .approved_action_digest
                .as_str()
                .strip_prefix("sha256:")
                != Some(id.request_digest)
            || response.authority_evidence_digest != Sha256Digest::from_raw_bytes(answer.packet)
            || response.responded_at != answer.issued
            || response.responder_principal_id != id.producer
            || consumed.attempt_id != ids.attempt
            || evidence.node_id != ids.node
            || evidence.attempt_id != ids.attempt
            || evidence.content_digest != Sha256Digest::from_raw_bytes(MARKER)
            || evidence.created_at != consumed.consumed_at
            || marker.as_deref() != Some(MARKER)
            || graph.last().and_then(|t| t.evidence_record_id.as_ref()) != Some(&response_id)
        {
            return Err(Error::Storage);
        }
        ("running", "ready", Some(consumed.consumed_at))
    } else {
        if marker.is_some() || evidence.is_some() || consumption.is_some() {
            return Err(Error::Storage);
        }
        if packet(tx, id.graph, "protected_step_closed")?.is_some() {
            let time = graph.last().ok_or(Error::Storage)?.created_at;
            if node.last().map(|t| t.created_at) != Some(time) {
                return Err(Error::Storage);
            }
            ("failed", "skipped", Some(time))
        } else {
            ("waiting_approval", "blocked", None)
        }
    };
    if graph.last().map(|t| t.to_state.as_str()) != Some(graph_state)
        || node.last().map(|t| t.to_state.as_str()) != Some(node_state)
    {
        return Err(Error::Storage);
    }
    Ok(consumed_at)
}

/// Counts fixture bytes in the protected target independently of authorization records.
pub fn count(dir: &Path) -> Result<u64> {
    read(dir, 0, |tx| {
        let (total, matching): (i64, i64) = tx.query_row(
            "SELECT count(*), count(CASE WHEN public_details_json = ? THEN 1 END)
             FROM audit_events WHERE event_code = 'protected_fixture_append'",
            [MARKER],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        if total != matching {
            return Err(Error::Storage);
        }
        u64::try_from(total).map_err(|_| Error::Storage)
    })
}

fn append(tx: &Transaction<'_>, doc: Doc) -> Result<()> {
    records::insert_canonical_in_transaction(tx, &doc)?;
    Ok(())
}

fn transition(
    tx: &Transaction<'_>,
    id: &RecordId,
    ver: u64,
    from: Option<&str>,
    to: &str,
    at: OffsetDateTime,
    evidence: Option<&RecordId>,
) -> Result<()> {
    let kind = records::schema_kind_for_id(id);
    let mut t = Transition::new(
        kind,
        id.clone(),
        ver,
        from.map(str::to_owned),
        to.to_owned(),
        at,
    )
    .map_err(|_| Error::Storage)?;
    if let Some(e) = evidence {
        t = t.with_evidence(e.clone()).map_err(|_| Error::Storage)?;
    }
    transitions::append_in_transaction(tx, &t)?;
    Ok(())
}

fn pending(tx: &Transaction<'_>, id: &Identity<'_>, keys: &LocalIds) -> Result<()> {
    let graph = Graph {
        schema_version: version(SchemaKind::Graph),
        graph_id: keys.graph.clone(),
        root_intent_id: named(RecordKind::Intent, &[id.producer, id.invocation])?,
        owner_principal_id: id.producer.to_owned(),
        policy_revision: if id.close_enabled {
            "psyche.automation.protected-step.v2"
        } else {
            "psyche.automation.protected-step.v1"
        }
        .into(),
        state: GraphState::Draft,
        version: 1,
    };
    let node = GraphNode {
        schema_version: version(SchemaKind::GraphNode),
        node_id: keys.node.clone(),
        graph_id: keys.graph.clone(),
        familiar_snapshot_id: named(RecordKind::IdentitySnapshot, &[id.producer, id.lane])?,
        dependencies: vec![],
        delegation_id: None,
        budget_id: named(RecordKind::Budget, &[id.producer, id.graph, id.step])?,
        required_evidence: vec!["protected_fixture_append".into()],
        state: NodeState::Proposed,
        version: 1,
    };
    let request = Approval {
        schema_version: version(SchemaKind::Approval),
        approval_id: keys.approval.clone(),
        node_id: keys.node.clone(),
        requester_principal_id: id.producer.to_owned(),
        decision: None,
        expires_at: id.expires,
    };
    append(tx, Doc::Graph(graph))?;
    append(tx, Doc::GraphNode(node))?;
    append(tx, Doc::Approval(request))?;
    for (record, states) in [
        (
            &keys.graph,
            &["draft", "admitted", "running", "waiting_approval"][..],
        ),
        (&keys.node, &["proposed", "admitted", "blocked"][..]),
    ] {
        let mut previous = None;
        for (i, state) in states.iter().enumerate() {
            transition(tx, record, (i + 1) as u64, previous, state, id.issued, None)?;
            previous = Some(*state);
        }
    }
    Ok(())
}

fn consume(
    tx: &Transaction<'_>,
    id: &Identity<'_>,
    keys: &LocalIds,
    d: &Decision<'_>,
    now: OffsetDateTime,
) -> Result<()> {
    let action = Sha256Digest::parse(&format!("sha256:{}", id.request_digest))
        .map_err(|_| Error::Conflict)?;
    let response_id = named(RecordKind::ApprovalResponse, &[id.producer, d.reference])?;
    let response = ApprovalResponse {
        schema_version: version(SchemaKind::ApprovalResponse),
        approval_response_id: response_id.clone(),
        approval_id: keys.approval.clone(),
        node_id: keys.node.clone(),
        responder_principal_id: id.producer.to_owned(),
        decision: ApprovalDecision::Approved,
        approved_action_digest: action.clone(),
        scope_digest: Sha256Digest::parse(&format!("sha256:{}", id.scope_digest))
            .map_err(|_| Error::Conflict)?,
        authority_evidence_digest: Sha256Digest::from_raw_bytes(d.packet),
        responded_at: d.issued,
    };
    append(tx, Doc::ApprovalResponse(response))?;
    let consumption = ApprovalConsumption {
        schema_version: version(SchemaKind::ApprovalConsumption),
        approval_consumption_id: named(
            RecordKind::ApprovalConsumption,
            &[id.producer, id.approval],
        )?,
        approval_response_id: response_id.clone(),
        approval_id: keys.approval.clone(),
        attempt_id: keys.attempt.clone(),
        consumed_action_digest: action,
        consumed_at: now,
    };
    admission::admit_approval_consumption_in_transaction(tx, &consumption)?;
    transition(
        tx,
        &keys.graph,
        5,
        Some("waiting_approval"),
        "running",
        now,
        Some(&response_id),
    )?;
    transition(tx, &keys.node, 4, Some("blocked"), "ready", now, None)?;
    // The fixture host writes actual, bounded bytes to its target. The evidence record
    // commits to those same bytes; independent observation reads the target itself.
    tx.execute(
        "INSERT INTO audit_events(event_code, correlation_id, public_details_json, created_at)
         VALUES ('protected_fixture_append', ?, ?, ?)",
        params![
            keys.marker.as_str(),
            MARKER,
            now.format(&Rfc3339).map_err(|_| Error::Storage)?
        ],
    )?;
    append(
        tx,
        Doc::Evidence(Evidence {
            schema_version: version(SchemaKind::Evidence),
            evidence_id: keys.marker.clone(),
            node_id: keys.node.clone(),
            attempt_id: keys.attempt.clone(),
            content_digest: Sha256Digest::from_raw_bytes(MARKER),
            producer: "psyche.protected-fixture-host.v1".into(),
            collection_method: "protected_fixture_append".into(),
            media_type: "text/plain".into(),
            size: MARKER.len() as u64,
            created_at: now,
            retention_policy: "retain_for_recovery".into(),
        }),
    )
}

/// One authenticated state transition in the protected fixture.
#[derive(Debug)]
pub enum Write<'a> {
    /// Enroll a pending continuation.
    Pending,
    /// Consume a signed approval and append fixture evidence.
    Approve(Decision<'a>),
    /// Commit a signed pre-issuance reservation.
    Reserve(&'a [u8]),
    /// Commit a signed terminal no-effect outcome.
    Close(&'a [u8]),
}

/// Atomically updates the adjunct and commits its positive parent fence before acknowledgement.
pub fn apply(
    dir: &Path,
    id: &Identity<'_>,
    original: &[u8],
    write: Write<'_>,
    fresh: impl FnOnce(OffsetDateTime) -> bool,
) -> Result<Record> {
    // Both paths lock the parent first. Settlement requires the complete parent/adjunct
    // relationship; a concurrent or interrupted transfer cannot authorize a terminal.
    let mut parent = super::writer(&dir.join("automation.sqlite3"), super::LEDGER)?;
    let parent_tx = parent.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let open: bool = parent_tx.query_row(
        "SELECT EXISTS (
             SELECT 1 FROM reservations r
             WHERE r.execution = ? AND r.producer = ? AND r.invocation = ? AND r.attempt = ?
               AND NOT EXISTS (SELECT 1 FROM terminals t WHERE t.execution = r.execution)
         )",
        params![id.graph, id.producer, id.invocation, id.attempt],
        |row| row.get(0),
    )?;
    if !open {
        return Err(Error::Conflict);
    }
    let commitment = super::commitments::load(&parent_tx, id.graph)?;
    let expected = bound_lookup(dir, id.graph, commitment.as_ref())?;
    let mut db = Store::open(&dir.join(DB))?;
    let tx = db
        .connection
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    let now = OffsetDateTime::now_utc();
    if !fresh(now) {
        return Err(Error::Expired);
    }
    let keys = id.ids()?;
    let existing = find(&tx, id.graph)?;
    if existing != expected {
        return Err(Error::Storage);
    }
    let (code, phase, packet) = match (&existing, write) {
        (None, Write::Pending) => {
            pending(&tx, id, &keys)?;
            (PENDING, Some(1), original)
        }
        (Some(r), Write::Pending) if r.pending == original => {
            return existing.ok_or(Error::Storage);
        }
        (Some(r), Write::Approve(d))
            if r.pending == original && r.applied.as_deref() == Some(d.packet) =>
        {
            return Err(Error::Consumed);
        }
        (Some(r), Write::Approve(d))
            if r.applied.is_none()
                && r.closed.is_none()
                && r.pending == original
                && (!id.close_enabled || r.issuance.is_some()) =>
        {
            consume(&tx, id, &keys, &d, now)?;
            (APPLIED, Some(2), d.packet)
        }
        (Some(r), Write::Reserve(bytes))
            if id.close_enabled
                && r.pending == original
                && r.closed.is_none()
                && r.issuance.is_none()
                && r.applied.is_none() =>
        {
            super::commitments::fence(&parent_tx, id.graph, "issuance", bytes)?;
            ("protected_step_issuance", None, bytes)
        }
        (Some(r), Write::Close(bytes))
            if id.close_enabled
                && r.pending == original
                && r.closed.is_none()
                && r.issuance.is_none()
                && r.applied.is_none() =>
        {
            if observe_in_transaction(&tx, id, None)?.is_some() {
                return Err(Error::Storage);
            }
            // The protected continuation ends with an unmet prerequisite. Its lane
            // never ran; the original authenticated pair's successful results are separate.
            transition(&tx, &keys.node, 4, Some("blocked"), "skipped", now, None)?;
            transition(
                &tx,
                &keys.graph,
                5,
                Some("waiting_approval"),
                "recovery_required",
                now,
                None,
            )?;
            transition(
                &tx,
                &keys.graph,
                6,
                Some("recovery_required"),
                "failed",
                now,
                None,
            )?;
            super::commitments::fence(&parent_tx, id.graph, "close", bytes)?;
            ("protected_step_closed", None, bytes)
        }
        _ => return Err(Error::Conflict),
    };
    let stamp = now.format(&Rfc3339).map_err(|_| Error::Storage)?;
    tx.execute(
        "INSERT INTO audit_events(event_code, correlation_id, public_details_json, created_at)
         VALUES (?, ?, ?, ?)",
        params![code, id.graph, packet, stamp],
    )?;
    let result = find(&tx, id.graph)?.ok_or(Error::Storage)?;
    // Publish the parent fence first. An interruption between commits produces a detectable
    // incomplete pair of stores and cannot authorize another fixture append.
    if let Some(phase) = phase {
        super::commitments::append(&parent_tx, id.graph, phase, packet)?;
    }
    parent_tx.commit()?;
    tx.commit()?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    // Exit with a live writer to exercise SQLite recovery after both protected bytes and
    // canonical consumption have been written, before either becomes committed.
    #[test]
    #[allow(
        clippy::unwrap_used,
        reason = "fixture construction and subprocess assertions"
    )]
    fn interrupted_fixture_append_rolls_back_consumption_and_graph() {
        const CHILD: &str = "PSYCHE_TEST_INTERRUPTED_FIXTURE_APPEND";
        const NAME: &str = "automation::protected::tests::interrupted_fixture_append_rolls_back_consumption_and_graph";
        let temp = tempfile::tempdir().unwrap();
        let child = std::env::var_os(CHILD);
        let private = temp.path().join("private");
        let dir = child.as_deref().map(Path::new).unwrap_or(&private);
        let issued = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
        let digest = "ac".repeat(32);
        let id = Identity {
            close_enabled: false,
            producer: "test:producer",
            invocation: "test:invocation",
            attempt: "test:attempt",
            graph: "test:graph",
            lane: "test:lane",
            step: "test:step",
            approval: "test:approval",
            request_digest: &digest,
            scope_digest: &digest,
            issued,
            expires: issued + time::Duration::hours(1),
        };
        let keys = id.ids().unwrap();
        let mut db = Store::open(&dir.join(DB)).unwrap();
        let tx = db
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        if child.is_some() {
            let decision = Decision {
                reference: "test:decision",
                packet: b"approved",
                issued,
            };
            consume(&tx, &id, &keys, &decision, issued).unwrap();
            std::process::exit(70)
        }
        pending(&tx, &id, &keys).unwrap();
        tx.commit().unwrap();
        drop(db);
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME])
            .env(CHILD, dir)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(70));
        assert!(observe(dir, &id, None).unwrap().is_none());
        assert_eq!(count(dir).unwrap(), 0);
    }
}
