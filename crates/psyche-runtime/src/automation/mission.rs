//! Read-only, owner-local recovery for a single proposed repair pair.
//! No new issuer, dispatch path, terminal writer or client permission.
use super::{Action, Packet, Trust, process, store};
use psyche_core::{
    contracts::{
        CanonicalDocument as Doc, RecordKind, SchemaKind as Kind,
        execution::{AdoptionState, CancellationState},
        strict_json,
    },
    digest::{Sha256Digest as Hash, digest},
    id::RecordId,
};
use psyche_store::{Store, StoreError, Transition};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

/// Owner-selected references, fixed before the first producer request.
/// The owner must retain the resulting commitment independently of the stores.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// Exact recovery profile.
    pub profile: String,
    /// Task identity (never the intent).
    pub graph: RecordId,
    /// Dispatching lane.
    pub implementer: RecordId,
    /// Dependent review lane.
    pub reviewer: RecordId,
    /// Local attempt for the single aggregate invocation.
    pub attempt: RecordId,
    /// Dispatch evidence citing the local attempt.
    pub citation: RecordId,
    /// Immutable authorized base.
    pub base: Hash,
    /// Measurement procedure commitment.
    pub verifier: Hash,
    /// Digest of ordered signed selections and enrollment.
    pub placement: Hash,
    /// Canonical original producer pin.
    pub producer_pin: Hash,
}

/// A failed inspection conveys no eligibility or negative proof of entry.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// No such canonical record.
    Missing,
    /// References or history disagree.
    Conflict,
    /// Unknown profile or lifecycle outside this reader.
    Unsupported,
    /// Storage unavailable or damaged.
    Unavailable,
    /// Producer authentication or host evidence failed.
    Unverified,
    /// Independently retained checkpoint no longer matches.
    Stale,
}
type Result<T> = std::result::Result<T, Refusal>;
impl From<StoreError> for Refusal {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::UnsupportedDatabaseVersion { .. } => Self::Unsupported,
            _ => Self::Unavailable,
        }
    }
}
fn require(ok: bool) -> Result<()> {
    if ok { Ok(()) } else { Err(Refusal::Conflict) }
}
fn hash<T: Serialize>(v: &T) -> Result<Hash> {
    digest(v).map_err(|_| Refusal::Conflict)
}

struct Snapshot {
    anchor: Hash,
    request: Hash,
    start: OffsetDateTime,
    end: OffsetDateTime,
    identities: [(String, Hash, Hash); 2],
    view: Value,
}

fn history(
    s: &Store,
    id: &RecordId,
    states: &[&str],
    citation: Option<&RecordId>,
) -> Result<Vec<Transition>> {
    if !s.within_history_limit(id, 32)? {
        return Err(Refusal::Unsupported);
    }
    let rows = s.transitions(id)?;
    require(rows.len() == states.len())?;
    for (row, state) in rows.iter().zip(states) {
        require(
            row.to_state == *state
                && row.evidence_record_id.as_ref() == citation.filter(|_| *state == "dispatching"),
        )?;
    }
    Ok(rows)
}

fn snapshot(s: &Store, p: &Plan) -> Result<Snapshot> {
    macro_rules! load {
        ($k:ident,$id:expr) => {{
            let Some(Doc::$k(v)) = s.load(Kind::$k, $id)? else {
                return Err(Refusal::Missing);
            };
            v
        }};
    }
    let task = load!(Graph, &p.graph);
    let intent = load!(Intent, &task.root_intent_id);
    let a = load!(GraphNode, &p.implementer);
    let b = load!(GraphNode, &p.reviewer);
    let d = load!(
        Delegation,
        b.delegation_id.as_ref().ok_or(Refusal::Missing)?
    );
    let budget = load!(Budget, &d.budget_id);
    let left = load!(IdentitySnapshot, &a.familiar_snapshot_id);
    let right = load!(IdentitySnapshot, &b.familiar_snapshot_id);
    require(
        task.owner_principal_id == intent.principal_id
            && task.state == psyche_core::contracts::graph::GraphState::Draft
            && a.state == psyche_core::contracts::graph::NodeState::Proposed
            && b.state == psyche_core::contracts::graph::NodeState::Proposed
            && task.version == 1
            && a.version == 1
            && b.version == 1
            && a.graph_id == p.graph
            && b.graph_id == p.graph
            && a.dependencies.is_empty()
            && a.delegation_id.is_none()
            && b.dependencies == [p.implementer.clone()]
            && d.parent_node_id == p.implementer
            && d.child_node_id == p.reviewer
            && budget.graph_id == p.graph
            && a.budget_id == budget.budget_id
            && b.budget_id == budget.budget_id
            && budget.resource_class == "review_pair"
            && budget.limit == 1
            && budget.reserved == 1
            && budget.consumed == 0
            && budget.released == 0
            && left.snapshot_id == intent.familiar_snapshot_id
            && left.familiar_id != right.familiar_id
            && left.identity_digest != right.identity_digest
            && left.principal_id == intent.principal_id
            && right.principal_id == intent.principal_id,
    )?;
    require(
        intent.digest
            == hash(&(
                &intent.requested_outcome,
                &intent.constraints,
                &intent.required_evidence,
            ))?
            && d.scope_digest == hash(&intent.constraints)?
            && d.evidence_scope_digest == hash(&intent.required_evidence)?
            && d.cancellation_policy == "cascade"
            && intent.required_evidence
                == ["measurement", "independent_review", "owner_acceptance"]
            && a.required_evidence == intent.required_evidence
            && b.required_evidence == intent.required_evidence
            && intent.constraints.len() == 5
            && intent.constraints.get("application") == Some(&json!(false))
            && intent.constraints.get("operation") == Some(&json!("propose-then-review"))
            && intent.constraints.get("base") == Some(&json!(p.base))
            && intent.constraints.get("verifier") == Some(&json!(p.verifier))
            && intent.constraints.get("placement") == Some(&json!(p.placement)),
    )?;
    if !s.within_history_limit(&p.attempt, 32)? {
        return Err(Refusal::Unsupported);
    }
    let bindings = s.execution_binding_revisions(&p.attempt)?;
    let first = bindings.first().ok_or(Refusal::Missing)?;
    require(
        first.familiar_snapshot_id == left.snapshot_id
            && first.project_id == intent.project_id
            && first.adoption_state == AdoptionState::NotSubmitted
            && first.cancellation_state == CancellationState::NotRequested
            && first.terminal_state.is_none()
            && first.coven_session_id.is_none()
            && first.request_created_at >= intent.created_at,
    )?;
    let citation = load!(Evidence, &p.citation);
    require(
        citation.node_id == p.implementer
            && citation.attempt_id == p.attempt
            && citation.content_digest == first.request_digest
            && citation.producer == "psyche"
            && citation.media_type == "application/json"
            && citation.created_at >= first.request_created_at
            && citation.created_at < first.request_valid_until
            && citation.collection_method == "psyche.mission.dispatch.v1"
            && first.coven_contract_version == "coven.psyche.role-catalog.v3",
    )?;
    let graph = history(s, &p.graph, &["draft", "admitted", "running"], None)?;
    let implementation = history(
        s,
        &p.implementer,
        &["proposed", "admitted", "ready", "reserved", "dispatching"],
        Some(&p.citation),
    )?;
    let review = history(s, &p.reviewer, &["proposed", "admitted", "blocked"], None)?;
    let canonical = hash(&(
        &intent, &task, &a, &b, &d, &budget, &left, &right, &citation, first,
    ))?;
    let anchor = hash(&(
        "psyche.mission.dispatch.v1",
        p,
        &canonical,
        &graph,
        &implementation,
        &review,
    ))?;
    let latest = bindings.last().ok_or(Refusal::Missing)?;
    // The v3 pair cannot attest a canonical adoption, cancellation or graph terminal.
    // Never blend a later uncorroborated disposition with the signed pair.
    if bindings.iter().skip(1).any(|b| {
        !matches!(
            b.adoption_state,
            AdoptionState::Submitting | AdoptionState::AdoptionUnknown
        ) || b.coven_session_id.is_some()
            || b.terminal_state.is_some()
            || b.cancellation_state != CancellationState::NotRequested
    }) {
        return Err(Refusal::Unsupported);
    }
    let objective = match intent.requested_outcome.as_str() {
        "Count covered integer units once across overlapping half-open intervals." => {
            Some("interval")
        }
        _ => None,
    };
    let view = json!({
        "profile":"psyche.mission.observation.v1","authority":"none","redispatch":false,
        "anchor":anchor,"records":canonical,"task":p.graph,"intent":intent.intent_id,
        "objective":objective,"objectiveDigest":Hash::from_raw_bytes(intent.requested_outcome.as_bytes()),
        "principal":intent.principal_id,"project":intent.project_id,
        "base":p.base,"verifier":p.verifier,"scope":d.scope_digest,
        "implementer":p.implementer,"reviewer":p.reviewer,"delegation":d.delegation_id,
        "familiarIds":[left.familiar_id,right.familiar_id],"attempt":p.attempt,
        "request":first.request_id,"requestDigest":first.request_digest,
        "dispatchEvidence":p.citation,"graphState":"running","laneStates":["dispatching","blocked"],
        "bindingRevision":latest.revision,"bindingDigest":hash(latest)?,
        "adoption":latest.adoption_state,"cancellation":latest.cancellation_state,
        "disposition":"indeterminate","independentReview":"unestablished",
        "ownerAcceptance":"unestablished","applicationAuthorized":false
    });
    Ok(Snapshot {
        anchor,
        request: first.request_digest.clone(),
        start: first.request_created_at,
        end: first.request_valid_until,
        identities: [
            (
                left.familiar_id,
                left.identity_digest,
                left.role_skill_digest,
            ),
            (
                right.familiar_id,
                right.identity_digest,
                right.role_skill_digest,
            ),
        ],
        view,
    })
}

/// Derive the pre-dispatch commitment. This does not grant or perform dispatch.
/// Use the exact string returned by [invocation] as the producer adoption key.
pub fn prepare(db: &Path, p: &Plan) -> Result<Hash> {
    let state = read(db, p)?;
    require(state.view["bindingRevision"] == 1)?;
    Ok(state.anchor)
}
fn read(db: &Path, p: &Plan) -> Result<Snapshot> {
    if p.profile != "psyche.mission.v1" {
        return Err(Refusal::Unsupported);
    }
    require(
        p.graph.kind() == RecordKind::Graph
            && p.implementer.kind() == RecordKind::GraphNode
            && p.reviewer.kind() == RecordKind::GraphNode
            && p.implementer != p.reviewer
            && p.citation.kind() == RecordKind::Evidence
            && p.attempt.kind() == RecordKind::Attempt,
    )?;
    Store::inspect_existing(db, |s| snapshot(s, p))?.ok_or(Refusal::Missing)?
}

/// Stable caller key, signed in both the binding and invocation by Coven.
pub fn invocation(anchor: &Hash) -> String {
    format!("psyche.mission.v1:{}", anchor.as_str())
}

fn check_packet(s: &Snapshot, p: &Plan, packet: &Packet) -> Result<()> {
    let raw = packet.bytes().map_err(|_| Refusal::Unverified)?;
    let value = strict_json(&raw).map_err(|_| Refusal::Unverified)?;
    let i = &value["invocation"];
    let selected = &i["familiarSelections"];
    let at = OffsetDateTime::parse(
        value["executionBinding"]["decisionTimestamp"]
            .as_str()
            .ok_or(Refusal::Conflict)?,
        &Rfc3339,
    )
    .map_err(|_| Refusal::Conflict)?;
    require(
        at >= s.start
            && at < s.end
            && packet.role_review().is_some()
            && i["profile"] == "coven.psyche.role-catalog.v3"
            && i["invocationKey"] == invocation(&s.anchor)
            && i["requestDigest"] == s.request.as_str()
            && hash(&(selected, &i["workerEnrollment"]))? == p.placement,
    )?;
    for (index, (id, identity, skill)) in s.identities.iter().enumerate() {
        let row = &selected[index];
        let snap = &row["snapshot"];
        let choice = &row["choice"];
        require(
            choice["role"] == ["implementer", "reviewer"][index]
                && snap["familiarId"] == *id
                && snap["identityDigest"] == identity.as_str()
                && snap["roles"].as_array().is_some_and(|roles| {
                    roles.iter().any(|r| {
                        r["id"] == choice["roleId"]
                            && r["roleSkillDigest"] == skill.as_str()
                            && r["active"] == true
                    })
                }),
        )?;
    }
    Ok(())
}

fn evidence(dir: &Path, trust: &Trust, p: &Plan, s: &Snapshot, producer: &str) -> Result<Value> {
    let key = invocation(&s.anchor);
    let Some(raw) =
        store::invocation_packet(dir, producer, &key).map_err(|_| Refusal::Unavailable)?
    else {
        return Ok(json!({"status":"unobserved"}));
    };
    let packet =
        Packet::verify(&raw, trust, OffsetDateTime::now_utc()).map_err(|_| Refusal::Unverified)?;
    check_packet(s, p, &packet)?;
    let (instance, signed, attempt) = packet.identity().map_err(|_| Refusal::Unverified)?;
    require(
        instance == producer
            && signed == key
            && packet
                .dispatch_identity()
                .map_err(|_| Refusal::Unverified)?
                .principal
                == s.view["principal"],
    )?;
    // Lookup validates the original permit, immutable assignment binding, both
    // lane outcomes and any terminal. Never call Adopt or Verify on this path.
    let report =
        process(dir, trust, None, &packet, Action::Lookup).map_err(|_| Refusal::Unverified)?;
    let pin = packet.pin_bytes().map_err(|_| Refusal::Unverified)?;
    let assoc = store::Association {
        producer,
        invocation: &key,
        attempt,
        packet: &raw,
        pin: &pin,
    };
    let reservation = store::lookup(dir, &assoc)
        .map_err(|_| Refusal::Conflict)?
        .ok_or(Refusal::Missing)?;
    require(
        Hash::from_raw_bytes(&reservation.original_pin) == p.producer_pin
            && report["executionId"] == reservation.execution,
    )?;
    if reservation.receipt.is_some() != (report["status"] == "verified") {
        return Err(Refusal::Unverified);
    }
    let admitted = packet.role_review().ok_or(Refusal::Conflict)?;
    store::lane::verify_claims(
        dir,
        &reservation.execution,
        store::lane::Admission {
            admitted: &admitted.assignments,
            catalog: &admitted.catalog,
        },
    )
    .map_err(|_| Refusal::Unverified)?;
    let mut out = json!({"status":report["status"],"producer":instance,"invocation":signed,
        "producerAttempt":attempt,"execution":reservation.execution,"packet":Hash::from_raw_bytes(&raw),
        "principal":packet.dispatch_identity().map_err(|_|Refusal::Unverified)?.principal,
        "placement":p.placement});
    if report["status"] == "verified" || report["status"] == "result_available" {
        let result = &report["result"];
        let workers = result["workers"].as_array().ok_or(Refusal::Conflict)?;
        out["workers"] = Value::Array(
            workers
                .iter()
                .map(|w| {
                    json!({
                        "role":w["role"],"entry":w["entryDigest"],
                        "assignment":w["assignmentDigest"],"outcome":w["outcome"]
                    })
                })
                .collect(),
        );
        out["proposal"] = result["workers"][0]["outputDigest"].clone();
        out["admitted"] = result["admittedDigest"].clone();
        out["reviewRule"] = json!("nonempty_signed_text");
    }
    if report["status"] == "indeterminate" {
        // Preserve independently observed entry even when the second worker never ran.
        // This is local evidence only. A missing acknowledgement proves no negative.
        let bound =
            store::role::lookup(dir, &reservation.execution).map_err(|_| Refusal::Unavailable)?;
        let mut partial = Vec::new();
        for role in ["implementer", "reviewer"] {
            let enrollment = super::canonical_bytes(admitted.lane(role).ok_or(Refusal::Conflict)?)
                .map_err(|_| Refusal::Conflict)?;
            let lane = store::lane::Lane {
                role,
                enrollment: &enrollment,
            };
            let evidence = store::lane::lookup(dir, &reservation.execution, &assoc, lane)
                .map_err(|_| Refusal::Unverified)?;
            if let Some(row) = evidence {
                require(
                    bound.is_some() && (role == "implementer" || out.get("proposal").is_some()),
                )?;
                let entry = row.entry.as_deref().map(|bytes| {
                    let frame=strict_json(bytes).map_err(|_|Refusal::Unverified)?;
                    let challenge=frame["challenge"].as_str().ok_or(Refusal::Unverified)?;
                    require(challenge.len()==32 && challenge.bytes().all(|c|c.is_ascii_hexdigit())
                        && frame==json!({"profile":"psyche.automation.worker-entry.v1","role":role,"challenge":challenge}))?;
                    hash(&frame)
                }).transpose()?;
                if let Some(bytes) = row.result {
                    // An incomplete pair can have only the first outcome. The
                    // signed text alone cannot stand in for a retained proposal.
                    require(role == "implementer")?;
                    let assignment = packet
                        .review_assignment_digest(&reservation.execution, role, None)
                        .map_err(|_| Refusal::Unverified)?;
                    let proposal = packet.proposal_digest().map_err(|_| Refusal::Unverified)?;
                    let result = strict_json(&bytes).map_err(|_| Refusal::Unverified)?;
                    require(
                        result
                            == json!({"profile":super::review_worker::OUTCOME_PROFILE,"role":role,
                        "outcome":"succeeded","assignmentDigest":assignment,"outputDigest":proposal,"entryDigest":entry}),
                    )?;
                    out["proposal"] = json!(proposal);
                    out["implementerAssignment"] = json!(assignment);
                }
                partial.push(json!({"role":role,"localEntryDigest":entry}));
            }
        }
        out["claims"] = json!(partial);
    }
    if let Some(receipt) = reservation.receipt {
        out["receipt"] = report["receiptId"].clone();
        out["receiptDigest"] = json!(Hash::from_raw_bytes(&receipt));
    }
    Ok(out)
}

/// Reconstruct from a trusted pre-dispatch anchor and independent trust set.
/// Checkpoint equality is for exact replay. A stale consumer must reconcile
/// against its external high-water mark before accepting a new observation.
/// A missing reservation never proves that an effect did not occur.
pub fn recover(
    db: &Path,
    dir: &Path,
    p: &Plan,
    anchor: &Hash,
    trust: &Trust,
    producer: &str,
    checkpoint: Option<&Hash>,
) -> Result<Value> {
    let mut state = read(db, p)?;
    require(state.anchor == *anchor)?;
    let observation = evidence(dir, trust, p, &state, producer)?;
    // The canonical snapshot spans the adjunct lookup. Detect movement without
    // holding locks across stores. All accepted facts are append-only.
    if read(db, p)?.view != state.view || evidence(dir, trust, p, &state, producer)? != observation
    {
        return Err(Refusal::Stale);
    }
    state.view["producerEvidence"] = observation;
    let current = hash(&state.view)?;
    if checkpoint.is_some_and(|prior| *prior != current) {
        return Err(Refusal::Stale);
    }
    state.view["checkpoint"] = json!(current);
    Ok(state.view)
}
