//! #87 item C: graph and node transitions follow the experimental table
//! compiled from `profiles/task-lane-projection/projection.v1.json`, and
//! evidence-gated edges cite a stored record that shows what they need.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};

use psyche_core::contracts::approval::ApprovalDecision;
use psyche_core::contracts::execution::{AdoptionState, CancellationState};
use psyche_core::contracts::graph::{GraphState, NodeState};
use psyche_core::contracts::{
    ApprovalResponse, CanonicalDocument, Evidence, ExecutionBinding, Graph, GraphNode, RecordKind,
    Recovery, SchemaKind, Verdict, decode_document,
};
use psyche_core::digest::digest;
use psyche_core::id::RecordId;
use psyche_store::{
    AdmissionDenial, Store, StoreError, Transition, TransitionDenial, TransitionFinding,
};
use rusqlite::{Connection, params};
use time::OffsetDateTime;

fn vector<T>(name: &str, pick: impl FnOnce(CanonicalDocument) -> Option<T>) -> T {
    let bytes = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../psyche-core/tests/fixtures/vectors")
            .join(name),
    )
    .unwrap();
    pick(decode_document(&bytes).unwrap()).unwrap()
}

fn at(value: &str) -> OffsetDateTime {
    OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339).unwrap()
}

fn id(kind: RecordKind, n: u8) -> RecordId {
    RecordId::parse(
        kind,
        &format!("{}01J000000000000000000000{n:02}", kind.prefix()),
    )
    .unwrap()
}

const TASK: u8 = 1;
const OTHER_TASK: u8 = 2;

fn graph(n: u8, state: GraphState) -> Graph {
    Graph {
        graph_id: id(RecordKind::Graph, n),
        state,
        ..vector("psyche.graph.v1.json", |d| match d {
            CanonicalDocument::Graph(g) => Some(g),
            _ => None,
        })
    }
}

fn node(n: u8, graph: u8) -> GraphNode {
    GraphNode {
        node_id: id(RecordKind::GraphNode, n),
        graph_id: id(RecordKind::Graph, graph),
        dependencies: Vec::new(),
        state: NodeState::Proposed,
        ..vector("psyche.graph_node.v1.json", |d| match d {
            CanonicalDocument::GraphNode(g) => Some(g),
            _ => None,
        })
    }
}

fn base_binding() -> ExecutionBinding {
    vector("psyche.execution_binding.v1.json", |d| match d {
        CanonicalDocument::ExecutionBinding(b) => Some(b),
        _ => None,
    })
}

/// Revision 1 of an attempt with no cancellation and no terminal state.
fn binding(attempt: u8, adoption_state: AdoptionState) -> ExecutionBinding {
    ExecutionBinding {
        attempt_id: id(RecordKind::Attempt, attempt),
        revision: 1,
        previous_revision_digest: None,
        adoption_state,
        cancellation_state: CancellationState::NotRequested,
        termination_request: None,
        termination_reason_code: None,
        cancellation_acknowledgement: None,
        cancellation_unresolved: None,
        terminal_state: None,
        ..base_binding()
    }
}

/// Revision 1 of an adopted attempt whose termination Coven acknowledged.
fn acknowledged_binding(attempt: u8) -> ExecutionBinding {
    ExecutionBinding {
        attempt_id: id(RecordKind::Attempt, attempt),
        revision: 1,
        previous_revision_digest: None,
        adoption_state: AdoptionState::Adopted,
        terminal_state: None,
        ..base_binding()
    }
}

fn next_revision(previous: &ExecutionBinding) -> ExecutionBinding {
    let mut next = previous.clone();
    next.revision += 1;
    next.previous_revision_digest = Some(digest(previous).unwrap());
    next.revision_created_at += time::Duration::seconds(1);
    next
}

fn evidence(n: u8, node: u8, attempt: u8) -> Evidence {
    Evidence {
        evidence_id: id(RecordKind::Evidence, n),
        node_id: id(RecordKind::GraphNode, node),
        attempt_id: id(RecordKind::Attempt, attempt),
        ..vector("psyche.evidence.v1.json", |d| match d {
            CanonicalDocument::Evidence(e) => Some(e),
            _ => None,
        })
    }
}

fn verdict(n: u8, node: u8, outcome: &str) -> Verdict {
    Verdict {
        verdict_id: id(RecordKind::Verdict, n),
        node_id: id(RecordKind::GraphNode, node),
        outcome: outcome.to_owned(),
        ..vector("psyche.verdict.v1.json", |d| match d {
            CanonicalDocument::Verdict(v) => Some(v),
            _ => None,
        })
    }
}

fn response(n: u8, node: u8, decision: ApprovalDecision) -> ApprovalResponse {
    ApprovalResponse {
        approval_response_id: id(RecordKind::ApprovalResponse, n),
        node_id: id(RecordKind::GraphNode, node),
        decision,
        ..vector("psyche.approval_response.v1.json", |d| match d {
            CanonicalDocument::ApprovalResponse(r) => Some(r),
            _ => None,
        })
    }
}

fn recovery(n: u8, attempt: u8) -> Recovery {
    Recovery {
        recovery_id: id(RecordKind::Recovery, n),
        attempt_id: id(RecordKind::Attempt, attempt),
        ..vector("psyche.recovery.v1.json", |d| match d {
            CanonicalDocument::Recovery(r) => Some(r),
            _ => None,
        })
    }
}

fn database() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("private").join("psyche.sqlite3");
    (root, path)
}

fn put(store: &mut Store, document: CanonicalDocument) {
    store.insert(&document).unwrap();
}

fn kind_of(record: &RecordId) -> SchemaKind {
    match record.kind() {
        RecordKind::Graph => SchemaKind::Graph,
        RecordKind::GraphNode => SchemaKind::GraphNode,
        RecordKind::Attempt => SchemaKind::ExecutionBinding,
        other => panic!("{other:?}"),
    }
}

/// The record's next transition to `to`, citing `cited` when given.
fn next(store: &Store, record: &RecordId, to: &str, cited: Option<RecordId>) -> Transition {
    let history = store.transitions(record).unwrap();
    let version = history.len() as u64 + 1;
    let transition = Transition::new(
        kind_of(record),
        record.clone(),
        version,
        history.last().map(|last| last.to_state.clone()),
        to.to_owned(),
        at("2026-08-05T12:00:00Z") + time::Duration::seconds(version as i64),
    )
    .unwrap();
    match cited {
        Some(cited) => transition.with_evidence(cited).unwrap(),
        None => transition,
    }
}

fn advance(store: &mut Store, record: &RecordId, to: &str, cited: Option<RecordId>) {
    let transition = next(store, record, to, cited);
    store.append_transition(&transition).unwrap();
}

fn walk(store: &mut Store, record: &RecordId, states: &[&str]) {
    for state in states {
        advance(store, record, state, None);
    }
}

fn refused(
    store: &mut Store,
    record: &RecordId,
    to: &str,
    cited: Option<RecordId>,
) -> AdmissionDenial {
    let transition = next(store, record, to, cited);
    let before = store.count_transitions().unwrap();
    let denial = match store.append_transition(&transition) {
        Err(StoreError::AdmissionDenied {
            kind,
            record_id,
            reason,
        }) => {
            assert_eq!(kind, transition.kind);
            assert_eq!(record_id, transition.record_id);
            reason
        }
        other => panic!("{to}: expected a denial, got {other:?}"),
    };
    assert_eq!(
        store.count_transitions().unwrap(),
        before,
        "a refusal wrote"
    );
    denial
}

const fn rule(denial: TransitionDenial) -> AdmissionDenial {
    AdmissionDenial::Transition(denial)
}

fn graph_id(n: u8) -> RecordId {
    id(RecordKind::Graph, n)
}

fn node_id(n: u8) -> RecordId {
    id(RecordKind::GraphNode, n)
}

fn evd(n: u8) -> RecordId {
    id(RecordKind::Evidence, n)
}

/// A store with the task graph (draft) and node 11 (proposed) on it.
fn seeded() -> (Store, tempfile::TempDir, PathBuf) {
    let (root, path) = database();
    let mut store = Store::open(&path).unwrap();
    put(
        &mut store,
        CanonicalDocument::Graph(graph(TASK, GraphState::Draft)),
    );
    put(&mut store, CanonicalDocument::GraphNode(node(11, TASK)));
    (store, root, path)
}

const TO_RESERVED: [&str; 4] = ["proposed", "admitted", "ready", "reserved"];

fn dispatch(store: &mut Store, lane: &RecordId, planning: &[&str], citation: u8) {
    walk(store, lane, planning);
    advance(store, lane, "dispatching", Some(evd(citation)));
}

fn observe_adoption(store: &mut Store, attempt: u8, state: AdoptionState) -> ExecutionBinding {
    let previous = store
        .execution_binding_revisions(&id(RecordKind::Attempt, attempt))
        .unwrap()
        .pop()
        .unwrap();
    let mut observed = next_revision(&previous);
    observed.adoption_state = state;
    put(store, CanonicalDocument::ExecutionBinding(observed.clone()));
    observed
}

#[test]
fn lane_and_task_reach_verified_and_completed_across_restart() {
    let (mut store, _root, path) = seeded();
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(21, AdoptionState::NotSubmitted)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(31, 11, 21)),
    );
    put(
        &mut store,
        CanonicalDocument::Verdict(verdict(41, 11, "pass")),
    );
    walk(
        &mut store,
        &graph_id(TASK),
        &["draft", "admitted", "running"],
    );
    dispatch(&mut store, &node_id(11), &TO_RESERVED, 31);
    observe_adoption(&mut store, 21, AdoptionState::Adopted);
    advance(&mut store, &node_id(11), "adopted", Some(evd(31)));
    drop(store);

    let mut store = Store::open(&path).unwrap();
    walk(
        &mut store,
        &node_id(11),
        &["running", "candidate", "awaiting_verification"],
    );
    advance(
        &mut store,
        &node_id(11),
        "verified",
        Some(id(RecordKind::Verdict, 41)),
    );
    advance(&mut store, &graph_id(TASK), "completed", None);
    drop(store);

    let store = Store::open(&path).unwrap();
    let lane = store.transitions(&node_id(11)).unwrap();
    assert_eq!(lane.len(), 10);
    assert_eq!(lane[5].evidence_record_id, Some(evd(31)));
    assert_eq!(
        lane[9].evidence_record_id,
        Some(id(RecordKind::Verdict, 41))
    );
    assert!(lane[..4].iter().all(|t| t.evidence_record_id.is_none()));
    assert_eq!(lane[4].evidence_record_id, Some(evd(31)));
    let task = store.transitions(&graph_id(TASK)).unwrap();
    assert_eq!(task.last().unwrap().to_state, "completed");
    assert_eq!(store.audit_transitions().unwrap(), Vec::new());
}

#[test]
fn first_transition_enters_the_stored_records_initial_state() {
    let (mut store, _root, _path) = seeded();
    // Not the initial state.
    assert_eq!(
        refused(&mut store, &node_id(11), "admitted", None),
        rule(TransitionDenial::InitialState)
    );
    assert_eq!(
        refused(&mut store, &graph_id(TASK), "running", None),
        rule(TransitionDenial::InitialState)
    );
    // The record is not stored.
    assert_eq!(
        refused(&mut store, &node_id(12), "proposed", None),
        AdmissionDenial::ReferenceMissing
    );
    // The stored record is in another state.
    let mut admitted = node(13, TASK);
    admitted.state = NodeState::Admitted;
    put(&mut store, CanonicalDocument::GraphNode(admitted));
    assert_eq!(
        refused(&mut store, &node_id(13), "proposed", None),
        rule(TransitionDenial::RecordStateMismatch)
    );
    put(
        &mut store,
        CanonicalDocument::Graph(graph(OTHER_TASK, GraphState::Admitted)),
    );
    assert_eq!(
        refused(&mut store, &graph_id(OTHER_TASK), "draft", None),
        rule(TransitionDenial::RecordStateMismatch)
    );
    // The initial edge cites nothing.
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(31, 11, 21)),
    );
    assert_eq!(
        refused(&mut store, &node_id(11), "proposed", Some(evd(31))),
        rule(TransitionDenial::EvidenceUnexpected)
    );
    assert_eq!(store.count_transitions().unwrap(), 0);
    advance(&mut store, &node_id(11), "proposed", None);
}

#[test]
fn unlisted_edges_and_misplaced_citations_are_refused() {
    let (mut store, _root, _path) = seeded();
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(21, AdoptionState::NotSubmitted)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(31, 11, 21)),
    );
    put(
        &mut store,
        CanonicalDocument::Verdict(verdict(41, 11, "pass")),
    );
    advance(&mut store, &node_id(11), "proposed", None);
    for skipped in ["running", "dispatching", "verified", "cancelled", "made_up"] {
        assert_eq!(
            refused(&mut store, &node_id(11), skipped, None),
            rule(TransitionDenial::EdgeUnlisted),
            "{skipped}"
        );
    }
    // An edge without evidence takes no citation.
    assert_eq!(
        refused(&mut store, &node_id(11), "admitted", Some(evd(31))),
        rule(TransitionDenial::EvidenceUnexpected)
    );
    dispatch(&mut store, &node_id(11), &TO_RESERVED[1..], 31);
    observe_adoption(&mut store, 21, AdoptionState::Adopted);
    // An evidence-gated edge needs a citation of the right kind.
    assert_eq!(
        refused(&mut store, &node_id(11), "adopted", None),
        rule(TransitionDenial::EvidenceMissing)
    );
    assert_eq!(
        refused(
            &mut store,
            &node_id(11),
            "adopted",
            Some(id(RecordKind::Verdict, 41))
        ),
        rule(TransitionDenial::EvidenceKind)
    );
    // `completed` is judged from the graph's nodes and cites nothing.
    walk(
        &mut store,
        &graph_id(TASK),
        &["draft", "admitted", "running"],
    );
    assert_eq!(
        refused(&mut store, &graph_id(TASK), "completed", Some(evd(31))),
        rule(TransitionDenial::EvidenceUnexpected)
    );
    // Kinds outside the table keep their behaviour and cite nothing.
    let attempt = id(RecordKind::Attempt, 21);
    assert_eq!(
        refused(&mut store, &attempt, "admitted", Some(evd(31))),
        rule(TransitionDenial::EvidenceUnexpected)
    );
    walk(&mut store, &attempt, &["admitted", "anything"]);
}

#[test]
fn attempt_backed_edges_read_the_cited_attempts_latest_binding() {
    let (mut store, _root, _path) = seeded();
    put(&mut store, CanonicalDocument::GraphNode(node(12, TASK)));
    let submitted = binding(21, AdoptionState::NotSubmitted);
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(submitted.clone()),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(31, 11, 21)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(32, 12, 21)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(33, 11, 29)),
    );
    dispatch(&mut store, &node_id(11), &TO_RESERVED, 31);

    // The cited evidence is not stored.
    assert_eq!(
        refused(&mut store, &node_id(11), "adopted", Some(evd(39))),
        AdmissionDenial::ReferenceMissing
    );
    // The evidence is about another node.
    assert_eq!(
        refused(&mut store, &node_id(11), "adopted", Some(evd(32))),
        rule(TransitionDenial::EvidenceScope)
    );
    // This record names a different attempt from the dispatch.
    assert_eq!(
        refused(&mut store, &node_id(11), "adopted", Some(evd(33))),
        rule(TransitionDenial::EvidenceScope)
    );
    // The binding does not show adoption, or non-adoption.
    assert_eq!(
        refused(&mut store, &node_id(11), "adopted", Some(evd(31))),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    assert_eq!(
        refused(
            &mut store,
            &node_id(11),
            "proven_not_adopted",
            Some(evd(31))
        ),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    // Once the attempt's latest revision shows adoption, the edge holds.
    let mut adopted = next_revision(&submitted);
    adopted.adoption_state = AdoptionState::Adopted;
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(adopted.clone()),
    );
    advance(&mut store, &node_id(11), "adopted", Some(evd(31)));
    walk(&mut store, &node_id(11), &["running"]);
    // No terminal state yet.
    assert_eq!(
        refused(&mut store, &node_id(11), "failed", Some(evd(31))),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    let mut terminal = next_revision(&adopted);
    terminal.terminal_state = Some("failed".to_owned());
    put(&mut store, CanonicalDocument::ExecutionBinding(terminal));
    advance(&mut store, &node_id(11), "failed", Some(evd(31)));
}

#[test]
fn cancellation_needs_a_coven_acknowledgement_on_the_lanes_attempt() {
    let (mut store, _root, _path) = seeded();
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(21, AdoptionState::NotSubmitted)),
    );
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(acknowledged_binding(22)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(31, 11, 21)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(32, 11, 22)),
    );
    dispatch(&mut store, &node_id(11), &TO_RESERVED, 31);
    observe_adoption(&mut store, 21, AdoptionState::Adopted);
    advance(&mut store, &node_id(11), "adopted", Some(evd(31)));
    walk(&mut store, &node_id(11), &["cancelling"]);
    // Attempt 21 was not acknowledged.
    assert_eq!(
        refused(&mut store, &node_id(11), "cancelled", Some(evd(31))),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    // Attempt 22 was, but the lane runs attempt 21.
    assert_eq!(
        refused(&mut store, &node_id(11), "cancelled", Some(evd(32))),
        rule(TransitionDenial::EvidenceScope)
    );
    // An unknown termination stays unknown until it is acknowledged.
    walk(&mut store, &node_id(11), &["termination_unknown"]);
    assert_eq!(
        refused(&mut store, &node_id(11), "cancelled", None),
        rule(TransitionDenial::EvidenceMissing)
    );
    assert_eq!(
        refused(&mut store, &node_id(11), "cancelled", Some(evd(31))),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
}

#[test]
fn fresh_admission_needs_an_unused_unsubmitted_attempt_and_moves_the_lane_to_it() {
    let (mut store, _root, _path) = seeded();
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(21, AdoptionState::NotSubmitted)),
    );
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(22, AdoptionState::Submitting)),
    );
    let fresh = binding(23, AdoptionState::NotSubmitted);
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(fresh.clone()),
    );
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(24, AdoptionState::Adopted)),
    );
    for (evidence_n, attempt) in [(31, 21), (32, 22), (33, 23), (34, 24)] {
        put(
            &mut store,
            CanonicalDocument::Evidence(evidence(evidence_n, 11, attempt)),
        );
    }
    dispatch(&mut store, &node_id(11), &TO_RESERVED, 31);
    observe_adoption(&mut store, 21, AdoptionState::ProvenNotAdopted);
    advance(
        &mut store,
        &node_id(11),
        "proven_not_adopted",
        Some(evd(31)),
    );
    // The proven-not-adopted attempt cannot be admitted again.
    assert_eq!(
        refused(&mut store, &node_id(11), "admitted", Some(evd(31))),
        rule(TransitionDenial::AttemptNotFresh)
    );
    // A fresh admission needs an attempt that was never submitted.
    assert_eq!(
        refused(&mut store, &node_id(11), "admitted", None),
        rule(TransitionDenial::EvidenceMissing)
    );
    assert_eq!(
        refused(&mut store, &node_id(11), "admitted", Some(evd(32))),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    advance(&mut store, &node_id(11), "admitted", Some(evd(33)));
    dispatch(&mut store, &node_id(11), &TO_RESERVED[2..], 33);
    // The lane now runs attempt 23; another attempt's adoption does not count.
    assert_eq!(
        refused(&mut store, &node_id(11), "adopted", Some(evd(34))),
        rule(TransitionDenial::EvidenceScope)
    );
    assert_eq!(
        refused(&mut store, &node_id(11), "adopted", Some(evd(33))),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    let mut adopted = next_revision(&fresh);
    adopted.adoption_state = AdoptionState::Adopted;
    put(&mut store, CanonicalDocument::ExecutionBinding(adopted));
    advance(&mut store, &node_id(11), "adopted", Some(evd(33)));
    // Recovery must first establish the old disposition.
    walk(&mut store, &node_id(11), &["recovery_required"]);
    assert_eq!(
        refused(&mut store, &node_id(11), "admitted", Some(evd(33))),
        rule(TransitionDenial::EdgeUnlisted)
    );
}

#[test]
fn verdict_and_approval_content_gate_their_edges() {
    let (mut store, _root, _path) = seeded();
    put(&mut store, CanonicalDocument::GraphNode(node(12, TASK)));
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(21, AdoptionState::NotSubmitted)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(31, 11, 21)),
    );
    put(
        &mut store,
        CanonicalDocument::Verdict(verdict(41, 11, "allow")),
    );
    put(
        &mut store,
        CanonicalDocument::Verdict(verdict(42, 11, "pass")),
    );
    put(
        &mut store,
        CanonicalDocument::Verdict(verdict(43, 12, "pass")),
    );
    put(
        &mut store,
        CanonicalDocument::Verdict(verdict(44, 11, "fail")),
    );
    put(
        &mut store,
        CanonicalDocument::ApprovalResponse(response(51, 11, ApprovalDecision::Denied)),
    );
    put(
        &mut store,
        CanonicalDocument::ApprovalResponse(response(52, 12, ApprovalDecision::Approved)),
    );
    put(
        &mut store,
        CanonicalDocument::ApprovalResponse(response(53, 11, ApprovalDecision::Approved)),
    );
    dispatch(&mut store, &node_id(11), &TO_RESERVED, 31);
    observe_adoption(&mut store, 21, AdoptionState::Adopted);
    advance(&mut store, &node_id(11), "adopted", Some(evd(31)));
    walk(&mut store, &node_id(11), &["running", "waiting_approval"]);
    let aps = |n| Some(id(RecordKind::ApprovalResponse, n));
    assert_eq!(
        refused(&mut store, &node_id(11), "running", aps(51)),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    assert_eq!(
        refused(&mut store, &node_id(11), "running", aps(52)),
        rule(TransitionDenial::EvidenceScope)
    );
    let lanes = [node_id(11), node_id(12)];
    assert_eq!(
        store.waiting_approval_nodes(&lanes).unwrap(),
        Some(vec![node_id(11)])
    );
    advance(&mut store, &node_id(11), "running", aps(53));
    assert_eq!(
        store.waiting_approval_nodes(&lanes).unwrap(),
        Some(Vec::new())
    );
    walk(
        &mut store,
        &node_id(11),
        &["candidate", "awaiting_verification"],
    );
    let vrd = |n| Some(id(RecordKind::Verdict, n));
    // Only an exact `pass` verifies; a `pass` cannot fail the lane.
    assert_eq!(
        refused(&mut store, &node_id(11), "verified", vrd(41)),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    assert_eq!(
        refused(&mut store, &node_id(11), "verified", vrd(43)),
        rule(TransitionDenial::EvidenceScope)
    );
    assert_eq!(
        refused(&mut store, &node_id(11), "failed", vrd(42)),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    assert_eq!(
        refused(&mut store, &node_id(11), "failed", vrd(44)),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    record_terminal(&mut store, 21);
    advance(&mut store, &node_id(11), "failed", vrd(44));
}

#[test]
fn graph_edges_cite_records_of_their_own_nodes() {
    let (mut store, _root, _path) = seeded();
    put(&mut store, CanonicalDocument::GraphNode(node(12, TASK)));
    put(
        &mut store,
        CanonicalDocument::Graph(graph(OTHER_TASK, GraphState::Draft)),
    );
    put(
        &mut store,
        CanonicalDocument::GraphNode(node(15, OTHER_TASK)),
    );
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(21, AdoptionState::NotSubmitted)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(31, 11, 21)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(35, 15, 25)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(36, 19, 21)),
    );
    put(&mut store, CanonicalDocument::Recovery(recovery(61, 25)));
    put(&mut store, CanonicalDocument::Recovery(recovery(62, 21)));
    put(
        &mut store,
        CanonicalDocument::Verdict(verdict(41, 11, "pass")),
    );
    let task = graph_id(TASK);
    walk(&mut store, &task, &["draft", "admitted", "running"]);

    // `completed` needs every node verified: neither node is yet.
    assert_eq!(
        refused(&mut store, &task, "completed", None),
        rule(TransitionDenial::NodesUnverified)
    );
    walk(&mut store, &task, &["waiting_evidence"]);
    assert_eq!(
        refused(&mut store, &task, "running", Some(evd(35))),
        rule(TransitionDenial::EvidenceScope)
    );
    // Evidence on a node that is not stored.
    assert_eq!(
        refused(&mut store, &task, "running", Some(evd(36))),
        AdmissionDenial::ReferenceMissing
    );
    advance(&mut store, &task, "running", Some(evd(31)));
    walk(&mut store, &task, &["recovery_required"]);
    // Attempt 25 is linked only to the other task's node.
    assert_eq!(
        refused(
            &mut store,
            &task,
            "running",
            Some(id(RecordKind::Recovery, 61))
        ),
        rule(TransitionDenial::EvidenceScope)
    );
    let recovered = Some(id(RecordKind::Recovery, 62));
    assert_eq!(
        refused(&mut store, &task, "running", recovered.clone()),
        rule(TransitionDenial::EvidenceScope)
    );
    dispatch(&mut store, &node_id(11), &TO_RESERVED, 31);
    assert_eq!(
        refused(&mut store, &task, "running", recovered.clone()),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    observe_adoption(&mut store, 21, AdoptionState::Adopted);
    let mut pending = recovery(63, 21);
    pending.reconciliation_count = 0;
    put(&mut store, CanonicalDocument::Recovery(pending));
    assert_eq!(
        refused(
            &mut store,
            &task,
            "running",
            Some(id(RecordKind::Recovery, 63))
        ),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    advance(&mut store, &task, "running", recovered);

    // One of two nodes verified is not enough.
    advance(&mut store, &node_id(11), "adopted", Some(evd(31)));
    walk(
        &mut store,
        &node_id(11),
        &["running", "candidate", "awaiting_verification"],
    );
    advance(
        &mut store,
        &node_id(11),
        "verified",
        Some(id(RecordKind::Verdict, 41)),
    );
    assert_eq!(
        refused(&mut store, &task, "completed", None),
        rule(TransitionDenial::NodesUnverified)
    );
    // A graph with no nodes cannot complete either.
    let empty = graph_id(3);
    put(
        &mut store,
        CanonicalDocument::Graph(graph(3, GraphState::Draft)),
    );
    walk(&mut store, &empty, &["draft", "admitted", "running"]);
    assert_eq!(
        refused(&mut store, &empty, "completed", None),
        rule(TransitionDenial::NodesUnverified)
    );
}

#[test]
fn replay_is_idempotent_after_the_binding_moves_on_and_a_changed_replay_conflicts() {
    let (mut store, _root, _path) = seeded();
    let first = binding(21, AdoptionState::NotSubmitted);
    put(&mut store, CanonicalDocument::ExecutionBinding(first));
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(22, AdoptionState::Adopted)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(31, 11, 21)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(32, 11, 22)),
    );
    dispatch(&mut store, &node_id(11), &TO_RESERVED, 31);
    let adopted = observe_adoption(&mut store, 21, AdoptionState::Adopted);
    let transition = next(&store, &node_id(11), "adopted", Some(evd(31)));
    store.append_transition(&transition).unwrap();

    // The attempt moves on; the stored transition replays unchanged.
    let mut terminal = next_revision(&adopted);
    terminal.terminal_state = Some("failed".to_owned());
    put(&mut store, CanonicalDocument::ExecutionBinding(terminal));
    store.append_transition(&transition).unwrap();
    assert_eq!(store.transitions(&node_id(11)).unwrap().len(), 6);

    // The same version with another citation is a conflict, not a replay.
    let changed = Transition::new(
        transition.kind,
        transition.record_id.clone(),
        transition.record_version,
        transition.from_state.clone(),
        transition.to_state.clone(),
        transition.created_at,
    )
    .unwrap()
    .with_evidence(evd(32))
    .unwrap();
    assert!(matches!(
        store.append_transition(&changed),
        Err(StoreError::TransitionConflict { .. })
    ));
    assert_eq!(store.transitions(&node_id(11)).unwrap().len(), 6);
}

#[test]
fn concurrent_writers_record_one_successor() {
    let (mut store, _root, path) = seeded();
    walk(&mut store, &node_id(11), &["proposed"]);
    let candidates = [
        next(&store, &node_id(11), "admitted", None),
        next(&store, &node_id(11), "rejected", None),
    ];
    drop(store);
    let barrier = Arc::new(Barrier::new(2));
    let workers: Vec<_> = candidates
        .into_iter()
        .map(|transition| {
            let path = path.clone();
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                let mut store = Store::open(&path).unwrap();
                barrier.wait();
                store.append_transition(&transition)
            })
        })
        .collect();
    let outcomes: Vec<_> = workers.into_iter().map(|w| w.join().unwrap()).collect();
    assert_eq!(
        outcomes.iter().filter(|o| o.is_ok()).count(),
        1,
        "{outcomes:?}"
    );
    assert!(
        outcomes
            .iter()
            .any(|o| matches!(o, Err(StoreError::TransitionConflict { .. }))),
        "{outcomes:?}"
    );
    let store = Store::open(&path).unwrap();
    assert_eq!(store.transitions(&node_id(11)).unwrap().len(), 2);
}

#[test]
fn evidence_is_bound_into_the_digest_and_a_rewritten_citation_is_corruption() {
    let (mut store, _root, path) = seeded();
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(21, AdoptionState::NotSubmitted)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(31, 11, 21)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(32, 11, 21)),
    );
    dispatch(&mut store, &node_id(11), &TO_RESERVED, 31);
    observe_adoption(&mut store, 21, AdoptionState::Adopted);
    let plain = next(&store, &node_id(11), "adopted", None);
    let cited = plain.clone().with_evidence(evd(31)).unwrap();
    let other = plain.clone().with_evidence(evd(32)).unwrap();
    assert_ne!(plain.transition_digest, cited.transition_digest);
    assert_ne!(cited.transition_digest, other.transition_digest);
    store.append_transition(&cited).unwrap();
    drop(store);

    for rewrite in [Some(evd(32).as_str().to_owned()), None] {
        let connection = Connection::open(&path).unwrap();
        connection
            .execute(
                "UPDATE transitions SET evidence_record_id = ?1 WHERE record_version = 6",
                params![rewrite],
            )
            .unwrap();
        drop(connection);
        let store = Store::open(&path).unwrap();
        assert!(matches!(
            store.transitions(&node_id(11)),
            Err(StoreError::DatabaseCorruption)
        ));
    }
}

/// Appends rows the rules would refuse, as an older build could have.
fn write_unchecked(path: &Path, transition: &Transition) {
    let connection = Connection::open(path).unwrap();
    connection
        .execute(
            "INSERT INTO transitions (kind, record_id, from_state, to_state, record_version,
                transition_digest, created_at, evidence_record_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                match transition.kind {
                    SchemaKind::Graph => "graph",
                    SchemaKind::GraphNode => "graph_node",
                    other => panic!("{other:?}"),
                },
                transition.record_id.as_str(),
                transition.from_state,
                transition.to_state,
                transition.record_version as i64,
                transition.transition_digest.as_str(),
                transition
                    .created_at
                    .format(&time::format_description::well_known::Rfc3339)
                    .unwrap(),
                transition.evidence_record_id.as_ref().map(RecordId::as_str),
            ],
        )
        .unwrap();
}

fn raw(record: &RecordId, version: u64, from: Option<&str>, to: &str) -> Transition {
    Transition::new(
        kind_of(record),
        record.clone(),
        version,
        from.map(str::to_owned),
        to.to_owned(),
        at("2026-08-05T12:00:00Z") + time::Duration::seconds(version as i64),
    )
    .unwrap()
}

#[test]
fn audit_reports_stored_history_that_breaks_the_table_and_changes_nothing() {
    let (store, _root, path) = seeded();
    drop(store);
    let task = graph_id(TASK);
    let lane = node_id(11);
    write_unchecked(&path, &raw(&task, 1, None, "admitted"));
    write_unchecked(&path, &raw(&lane, 1, None, "proposed"));
    write_unchecked(&path, &raw(&lane, 2, Some("proposed"), "dispatching"));
    write_unchecked(&path, &raw(&lane, 3, Some("dispatching"), "adopted"));
    write_unchecked(
        &path,
        &raw(&lane, 4, Some("adopted"), "running")
            .with_evidence(evd(31))
            .unwrap(),
    );
    // A node that was never stored.
    write_unchecked(&path, &raw(&node_id(19), 1, None, "proposed"));

    let store = Store::open(&path).unwrap();
    let before = store.count_transitions().unwrap();
    let finding = |record_id: &RecordId, version, denial| TransitionFinding {
        kind: kind_of(record_id),
        record_id: record_id.clone(),
        record_version: version,
        reason: denial,
    };
    assert_eq!(
        store.audit_transitions().unwrap(),
        vec![
            finding(&task, 1, rule(TransitionDenial::InitialState)),
            finding(&lane, 2, rule(TransitionDenial::EdgeUnlisted)),
            finding(&lane, 3, rule(TransitionDenial::EvidenceMissing)),
            finding(&lane, 4, rule(TransitionDenial::EvidenceUnexpected)),
            finding(&node_id(19), 1, AdmissionDenial::ReferenceMissing),
        ]
    );
    assert_eq!(store.count_transitions().unwrap(), before);
    assert_eq!(store.transitions(&lane).unwrap().len(), 4);
}

#[test]
fn denial_codes_are_closed_and_distinct() {
    let codes = [
        TransitionDenial::InitialState,
        TransitionDenial::RecordStateMismatch,
        TransitionDenial::EdgeUnlisted,
        TransitionDenial::EvidenceMissing,
        TransitionDenial::EvidenceUnexpected,
        TransitionDenial::EvidenceKind,
        TransitionDenial::EvidenceScope,
        TransitionDenial::EvidenceUnsatisfied,
        TransitionDenial::AttemptNotFresh,
        TransitionDenial::NodesUnverified,
    ]
    .map(|denial| rule(denial).as_str());
    let unique: std::collections::BTreeSet<_> = codes.iter().collect();
    assert_eq!(unique.len(), codes.len());
    assert!(codes.iter().all(|code| code.starts_with("transition_")));
}

#[test]
fn an_unattributable_attempt_stays_blocked_in_recovery() {
    let (mut store, _root, _path) = seeded();
    let lane = node_id(11);
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(21, AdoptionState::ProvenNotAdopted)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(31, 11, 21)),
    );
    walk(&mut store, &lane, &TO_RESERVED);
    let legacy = next(&store, &lane, "dispatching", None);
    write_unchecked(&_path, &legacy);
    walk(&mut store, &lane, &["adoption_unknown"]);
    assert_eq!(
        refused(&mut store, &lane, "proven_not_adopted", Some(evd(31))),
        rule(TransitionDenial::EvidenceScope)
    );
    walk(&mut store, &lane, &["recovery_required"]);
    assert_eq!(
        refused(&mut store, &lane, "proven_not_adopted", Some(evd(31))),
        rule(TransitionDenial::EvidenceScope)
    );
    assert_eq!(
        refused(&mut store, &lane, "admitted", Some(evd(31))),
        rule(TransitionDenial::EdgeUnlisted)
    );
}

#[test]
fn node_recovery_requires_the_current_attempts_terminal_evidence_to_fail() {
    let (mut store, _root, _path) = seeded();
    let lane = node_id(11);
    let first = binding(21, AdoptionState::NotSubmitted);
    put(&mut store, CanonicalDocument::ExecutionBinding(first));
    let mut other = binding(22, AdoptionState::Adopted);
    other.terminal_state = Some("failed".to_owned());
    put(&mut store, CanonicalDocument::ExecutionBinding(other));
    for (n, attempt) in [(31, 21), (32, 22)] {
        put(
            &mut store,
            CanonicalDocument::Evidence(evidence(n, 11, attempt)),
        );
    }
    dispatch(&mut store, &lane, &TO_RESERVED, 31);
    let current = observe_adoption(&mut store, 21, AdoptionState::Adopted);
    advance(&mut store, &lane, "adopted", Some(evd(31)));
    walk(&mut store, &lane, &["recovery_required"]);
    assert_eq!(
        refused(&mut store, &lane, "failed", None),
        rule(TransitionDenial::EvidenceMissing)
    );
    assert_eq!(
        refused(&mut store, &lane, "failed", Some(evd(32))),
        rule(TransitionDenial::EvidenceScope)
    );
    assert_eq!(
        refused(&mut store, &lane, "failed", Some(evd(31))),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    let mut terminal = next_revision(&current);
    terminal.terminal_state = Some("failed".to_owned());
    put(&mut store, CanonicalDocument::ExecutionBinding(terminal));
    advance(&mut store, &lane, "failed", Some(evd(31)));
}

#[test]
fn recovery_proves_the_bound_previous_attempt_before_admitting_a_fresh_one() {
    let (mut store, _root, path) = seeded();
    let lane = node_id(11);
    let prior = binding(22, AdoptionState::NotSubmitted);
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(21, AdoptionState::NotSubmitted)),
    );
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(prior.clone()),
    );
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(23, AdoptionState::NotSubmitted)),
    );
    for (n, attempt) in [(31, 21), (32, 22), (33, 23)] {
        put(
            &mut store,
            CanonicalDocument::Evidence(evidence(n, 11, attempt)),
        );
    }
    dispatch(&mut store, &lane, &TO_RESERVED, 31);
    observe_adoption(&mut store, 21, AdoptionState::ProvenNotAdopted);
    advance(&mut store, &lane, "proven_not_adopted", Some(evd(31)));
    advance(&mut store, &lane, "admitted", Some(evd(32)));
    dispatch(&mut store, &lane, &TO_RESERVED[2..], 32);
    walk(
        &mut store,
        &lane,
        &["adoption_unknown", "recovery_required"],
    );
    drop(store);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        refused(&mut store, &lane, "proven_not_adopted", Some(evd(31))),
        rule(TransitionDenial::EvidenceScope)
    );
    assert_eq!(
        refused(&mut store, &lane, "proven_not_adopted", Some(evd(32))),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    let mut resolved = next_revision(&prior);
    resolved.adoption_state = AdoptionState::ProvenNotAdopted;
    put(&mut store, CanonicalDocument::ExecutionBinding(resolved));
    advance(&mut store, &lane, "proven_not_adopted", Some(evd(32)));
    assert_eq!(
        refused(&mut store, &lane, "admitted", Some(evd(32))),
        rule(TransitionDenial::AttemptNotFresh)
    );
    advance(&mut store, &lane, "admitted", Some(evd(33)));
}

#[test]
fn dispatch_requires_an_exclusive_canonical_attempt_on_that_lane() {
    let (mut store, _root, path) = seeded();
    let lane = node_id(11);
    walk(
        &mut store,
        &lane,
        &["proposed", "admitted", "ready", "reserved"],
    );
    assert_eq!(
        refused(&mut store, &lane, "dispatching", None),
        rule(TransitionDenial::EvidenceMissing)
    );
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(21, AdoptionState::NotSubmitted)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(31, 11, 21)),
    );
    advance(&mut store, &lane, "dispatching", Some(evd(31)));
    drop(store);
    let mut store = Store::open(&path).unwrap();
    put(&mut store, CanonicalDocument::GraphNode(node(12, TASK)));
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(32, 12, 21)),
    );
    let second = node_id(12);
    walk(
        &mut store,
        &second,
        &["proposed", "admitted", "ready", "reserved"],
    );
    assert_eq!(
        refused(&mut store, &second, "dispatching", Some(evd(32))),
        rule(TransitionDenial::AttemptNotFresh)
    );
}

/// Damage to a dispatched lane must not release its attempt to another lane.
#[test]
fn a_damaged_lane_cannot_release_its_attempt_to_another_lane() {
    for damage in [
        "UPDATE transitions SET evidence_record_id = NULL
         WHERE record_id = ?1 AND to_state = 'dispatching' AND ?2 IS NOT NULL",
        "UPDATE transitions SET evidence_record_id = ?2
         WHERE record_id = ?1 AND to_state = 'dispatching'",
    ] {
        let (mut store, _root, path) = seeded();
        put(&mut store, CanonicalDocument::GraphNode(node(12, TASK)));
        for attempt in [21, 22] {
            put(
                &mut store,
                CanonicalDocument::ExecutionBinding(binding(attempt, AdoptionState::NotSubmitted)),
            );
        }
        for (citation, lane, attempt) in [(31, 11, 21), (33, 11, 22), (32, 12, 21)] {
            put(
                &mut store,
                CanonicalDocument::Evidence(evidence(citation, lane, attempt)),
            );
        }
        dispatch(&mut store, &node_id(11), &TO_RESERVED, 31);
        walk(&mut store, &node_id(12), &TO_RESERVED);
        let proposal = next(&store, &node_id(12), "dispatching", Some(evd(32)));
        let before = store.count_transitions().unwrap();
        drop(store);

        let connection = Connection::open(&path).unwrap();
        let changed = connection
            .execute(damage, params![node_id(11).as_str(), evd(33).as_str()])
            .unwrap();
        assert_eq!(changed, 1);
        drop(connection);

        let mut store = Store::open(&path).unwrap();
        assert!(
            matches!(
                store.append_transition(&proposal),
                Err(StoreError::DatabaseCorruption)
            ),
            "{damage}"
        );
        assert_eq!(store.count_transitions().unwrap(), before);
    }
}

#[test]
fn a_task_without_a_dispatched_lane_can_fail_in_recovery_but_cannot_cancel() {
    let (_root, path) = database();
    let mut store = Store::open(&path).unwrap();
    put(
        &mut store,
        CanonicalDocument::Graph(graph(TASK, GraphState::Draft)),
    );
    let task = graph_id(TASK);
    walk(
        &mut store,
        &task,
        &["draft", "admitted", "running", "recovery_required"],
    );
    assert_eq!(
        refused(&mut store, &task, "cancelled", None),
        rule(TransitionDenial::EvidenceMissing)
    );
    drop(store);
    let mut store = Store::open(&path).unwrap();
    advance(&mut store, &task, "failed", None);
    assert_eq!(store.count_transitions().unwrap(), 5);
}

#[test]
fn adoption_history_cannot_be_used_to_prove_nonadoption_later() {
    let (mut store, _root, path) = seeded();
    let lane = node_id(11);
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(21, AdoptionState::NotSubmitted)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(31, 11, 21)),
    );
    dispatch(&mut store, &lane, &TO_RESERVED, 31);
    observe_adoption(&mut store, 21, AdoptionState::Adopted);
    advance(&mut store, &lane, "adopted", Some(evd(31)));
    walk(&mut store, &lane, &["recovery_required"]);
    observe_adoption(&mut store, 21, AdoptionState::ProvenNotAdopted);
    drop(store);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        refused(&mut store, &lane, "proven_not_adopted", Some(evd(31))),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    assert_eq!(
        store
            .execution_binding_revisions(&id(RecordKind::Attempt, 21))
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn a_later_contradiction_blocks_a_renewed_dispatch() {
    let (mut store, _root, path) = seeded();
    let lane = node_id(11);
    for (n, attempt) in [(31, 21), (32, 22)] {
        put(
            &mut store,
            CanonicalDocument::ExecutionBinding(binding(attempt, AdoptionState::NotSubmitted)),
        );
        put(
            &mut store,
            CanonicalDocument::Evidence(evidence(n, 11, attempt)),
        );
    }
    dispatch(&mut store, &lane, &TO_RESERVED, 31);
    observe_adoption(&mut store, 21, AdoptionState::ProvenNotAdopted);
    advance(&mut store, &lane, "proven_not_adopted", Some(evd(31)));
    advance(&mut store, &lane, "admitted", Some(evd(32)));
    observe_adoption(&mut store, 21, AdoptionState::Adopted);
    walk(&mut store, &lane, &["ready", "reserved"]);
    drop(store);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        refused(&mut store, &lane, "dispatching", Some(evd(32))),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
}

#[test]
fn concurrent_lanes_can_claim_a_fresh_attempt_only_once() {
    let (mut store, _root, path) = seeded();
    put(&mut store, CanonicalDocument::GraphNode(node(12, TASK)));
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(23, AdoptionState::NotSubmitted)),
    );
    for (node, attempt, old, fresh) in [(11, 21, 31, 33), (12, 22, 32, 34)] {
        put(
            &mut store,
            CanonicalDocument::ExecutionBinding(binding(attempt, AdoptionState::NotSubmitted)),
        );
        put(
            &mut store,
            CanonicalDocument::Evidence(evidence(old, node, attempt)),
        );
        put(
            &mut store,
            CanonicalDocument::Evidence(evidence(fresh, node, 23)),
        );
        dispatch(&mut store, &node_id(node), &TO_RESERVED, old);
        observe_adoption(&mut store, attempt, AdoptionState::ProvenNotAdopted);
        advance(
            &mut store,
            &node_id(node),
            "proven_not_adopted",
            Some(evd(old)),
        );
    }
    let proposals = [(11, 33), (12, 34)]
        .map(|(lane, evidence)| next(&store, &node_id(lane), "admitted", Some(evd(evidence))));
    let count = store.count_transitions().unwrap();
    drop(store);
    let gate = Arc::new(Barrier::new(2));
    let workers: Vec<_> = proposals
        .into_iter()
        .map(|proposal| {
            let path = path.clone();
            let gate = Arc::clone(&gate);
            std::thread::spawn(move || {
                let mut store = Store::open(&path).unwrap();
                gate.wait();
                store.append_transition(&proposal)
            })
        })
        .collect();
    let outcomes: Vec<_> = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .collect();
    assert_eq!(outcomes.iter().filter(|o| o.is_ok()).count(), 1);
    assert!(outcomes.iter().any(|o| matches!(
        o,
        Err(StoreError::AdmissionDenied {
            reason: AdmissionDenial::Transition(TransitionDenial::AttemptNotFresh),
            ..
        })
    )));
    assert_eq!(
        Store::open(&path).unwrap().count_transitions().unwrap(),
        count + 1
    );
}

#[test]
fn cancellation_in_recovery_requires_the_bound_attempts_acknowledgement_after_restart() {
    let (mut store, _root, path) = seeded();
    let lane = node_id(11);
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(21, AdoptionState::NotSubmitted)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(31, 11, 21)),
    );
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(acknowledged_binding(22)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(32, 11, 22)),
    );
    dispatch(&mut store, &lane, &TO_RESERVED, 31);
    observe_adoption(&mut store, 21, AdoptionState::Adopted);
    advance(&mut store, &lane, "adopted", Some(evd(31)));
    walk(
        &mut store,
        &lane,
        &["cancelling", "termination_unknown", "recovery_required"],
    );
    drop(store);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        refused(&mut store, &lane, "cancelled", Some(evd(32))),
        rule(TransitionDenial::EvidenceScope)
    );
    assert_eq!(
        refused(&mut store, &lane, "cancelled", Some(evd(31))),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    record_acknowledgement(&mut store, 21);
    advance(&mut store, &lane, "cancelled", Some(evd(31)));
    let task = graph_id(TASK);
    walk(
        &mut store,
        &task,
        &["draft", "admitted", "running", "cancelling"],
    );
    advance(&mut store, &task, "cancelled", Some(evd(31)));
}

#[test]
fn planned_lane_evidence_cannot_cancel_a_task_before_dispatch() {
    let (mut store, _root, path) = seeded();
    let task = graph_id(TASK);
    let lane = node_id(11);
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(acknowledged_binding(21)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(31, 11, 21)),
    );
    walk(&mut store, &lane, &TO_RESERVED);
    walk(
        &mut store,
        &task,
        &["draft", "admitted", "running", "cancelling"],
    );
    drop(store);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        refused(&mut store, &task, "cancelled", Some(evd(31))),
        rule(TransitionDenial::EvidenceScope)
    );
    walk(&mut store, &task, &["recovery_required", "failed"]);
}

fn dispatch_with_evidence(store: &mut Store, lane: u8, attempt: u8, citation: u8) {
    put(
        store,
        CanonicalDocument::ExecutionBinding(binding(attempt, AdoptionState::NotSubmitted)),
    );
    put(
        store,
        CanonicalDocument::Evidence(evidence(citation, lane, attempt)),
    );
    dispatch(store, &node_id(lane), &TO_RESERVED, citation);
}

fn record_terminal(store: &mut Store, attempt: u8) {
    let previous = store
        .execution_binding_revisions(&id(RecordKind::Attempt, attempt))
        .unwrap()
        .pop()
        .unwrap();
    let mut terminal = next_revision(&previous);
    terminal.terminal_state = Some("failed".to_owned());
    put(store, CanonicalDocument::ExecutionBinding(terminal));
}

fn record_termination_request(store: &mut Store, attempt: u8) -> ExecutionBinding {
    let prior = store
        .execution_binding_revisions(&id(RecordKind::Attempt, attempt))
        .unwrap()
        .pop()
        .unwrap();
    let mut requested = acknowledged_binding(attempt);
    requested.cancellation_state = CancellationState::TerminationRequested;
    requested.cancellation_acknowledgement = None;
    requested.revision = prior.revision + 1;
    requested.previous_revision_digest = Some(digest(&prior).unwrap());
    requested.revision_created_at = prior.revision_created_at + time::Duration::seconds(1);
    put(
        store,
        CanonicalDocument::ExecutionBinding(requested.clone()),
    );
    requested
}

fn record_acknowledgement(store: &mut Store, attempt: u8) {
    let requested = record_termination_request(store, attempt);
    finish_acknowledgement(store, attempt, &requested);
}

fn finish_acknowledgement(store: &mut Store, attempt: u8, requested: &ExecutionBinding) {
    let mut acknowledged = acknowledged_binding(attempt);
    acknowledged.revision = requested.revision + 1;
    acknowledged.previous_revision_digest = Some(digest(requested).unwrap());
    acknowledged.revision_created_at = requested.revision_created_at + time::Duration::seconds(1);
    put(store, CanonicalDocument::ExecutionBinding(acknowledged));
}

#[test]
fn historically_adopted_lanes_need_a_terminal_fact_on_all_failure_routes() {
    for next_states in [
        &["waiting_approval"][..],
        &["escalation_required"][..],
        &["candidate", "awaiting_verification"][..],
    ] {
        let (mut store, _root, path) = seeded();
        let lane = node_id(11);
        dispatch_with_evidence(&mut store, 11, 21, 31);
        observe_adoption(&mut store, 21, AdoptionState::Adopted);
        advance(&mut store, &lane, "adopted", Some(evd(31)));
        walk(&mut store, &lane, &["running"]);
        walk(&mut store, &lane, next_states);
        let citation = if next_states.last() == Some(&"awaiting_verification") {
            put(
                &mut store,
                CanonicalDocument::Verdict(verdict(41, 11, "fail")),
            );
            Some(id(RecordKind::Verdict, 41))
        } else {
            None
        };
        drop(store);
        let mut store = Store::open(&path).unwrap();
        assert_eq!(
            refused(&mut store, &lane, "failed", citation.clone()),
            rule(TransitionDenial::EvidenceUnsatisfied)
        );
        record_terminal(&mut store, 21);
        advance(&mut store, &lane, "failed", citation);
    }
}

#[test]
fn task_failure_and_cancellation_account_for_every_dispatched_child_after_reopen() {
    for target in ["failed", "cancelled"] {
        let (mut store, _root, path) = seeded();
        put(&mut store, CanonicalDocument::GraphNode(node(12, TASK)));
        dispatch_with_evidence(&mut store, 11, 21, 31);
        dispatch_with_evidence(&mut store, 12, 22, 32);
        for (lane, attempt, citation) in [(11, 21, 31), (12, 22, 32)] {
            observe_adoption(&mut store, attempt, AdoptionState::Adopted);
            advance(&mut store, &node_id(lane), "adopted", Some(evd(citation)));
        }
        let task = graph_id(TASK);
        walk(
            &mut store,
            &task,
            &["draft", "admitted", "running", "recovery_required"],
        );
        let citation = if target == "cancelled" {
            record_acknowledgement(&mut store, 21);
            Some(evd(31))
        } else {
            record_terminal(&mut store, 21);
            None
        };
        drop(store);
        let mut store = Store::open(&path).unwrap();
        assert_eq!(
            refused(&mut store, &task, target, citation.clone()),
            rule(TransitionDenial::EvidenceUnsatisfied)
        );
        if target == "cancelled" {
            record_acknowledgement(&mut store, 22);
        } else {
            record_terminal(&mut store, 22);
        }
        advance(&mut store, &task, target, citation);
    }
}

#[test]
fn a_task_cannot_gain_a_dispatched_child_after_its_terminal_decision() {
    let (mut store, _root, path) = seeded();
    let task = graph_id(TASK);
    let lane = node_id(11);
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(21, AdoptionState::NotSubmitted)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(31, 11, 21)),
    );
    walk(&mut store, &lane, &TO_RESERVED);
    walk(
        &mut store,
        &task,
        &[
            "draft",
            "admitted",
            "running",
            "recovery_required",
            "failed",
        ],
    );
    drop(store);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        refused(&mut store, &lane, "dispatching", Some(evd(31))),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
}

#[test]
fn concurrent_first_dispatch_and_terminal_task_decision_cannot_both_commit() {
    let (mut store, _root, path) = seeded();
    let task = graph_id(TASK);
    let lane = node_id(11);
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(21, AdoptionState::NotSubmitted)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(31, 11, 21)),
    );
    walk(&mut store, &lane, &TO_RESERVED);
    walk(
        &mut store,
        &task,
        &["draft", "admitted", "running", "recovery_required"],
    );
    let proposals = [
        next(&store, &task, "failed", None),
        next(&store, &lane, "dispatching", Some(evd(31))),
    ];
    let before = store.count_transitions().unwrap();
    drop(store);
    let gate = Arc::new(Barrier::new(2));
    let workers = proposals.map(|proposal| {
        let gate = Arc::clone(&gate);
        let path = path.clone();
        std::thread::spawn(move || {
            let mut store = Store::open(&path).unwrap();
            gate.wait();
            store.append_transition(&proposal)
        })
    });
    let [left, right] = workers.map(|worker| worker.join().unwrap());
    assert_ne!(left.is_ok(), right.is_ok());
    assert!(matches!(
        left.err().or_else(|| right.err()),
        Some(StoreError::AdmissionDenied {
            reason: AdmissionDenial::Transition(TransitionDenial::EvidenceUnsatisfied),
            ..
        })
    ));
    let reopened = Store::open(&path).unwrap();
    assert_eq!(reopened.count_transitions().unwrap(), before + 1);
    assert!(reopened.audit_transitions().unwrap().is_empty());
}

#[test]
fn historical_execution_without_its_dispatch_identity_stays_unresolved_for_task_or_lane_failure() {
    let (mut store, _root, path) = seeded();
    let lane = node_id(11);
    let legacy = raw(&lane, 1, None, "waiting_approval");
    write_unchecked(&path, &legacy);
    let task = graph_id(TASK);
    walk(
        &mut store,
        &task,
        &["draft", "admitted", "running", "recovery_required"],
    );
    assert_eq!(
        refused(&mut store, &lane, "failed", None),
        rule(TransitionDenial::EvidenceScope)
    );
    assert_eq!(
        refused(&mut store, &task, "failed", None),
        rule(TransitionDenial::EvidenceScope)
    );
}

#[test]
fn reconciliation_uses_the_current_dispatched_attempt_and_a_resolved_observation() {
    let (mut store, _root, path) = seeded();
    let lane = node_id(11);
    let task = graph_id(TASK);
    dispatch_with_evidence(&mut store, 11, 21, 31);
    observe_adoption(&mut store, 21, AdoptionState::ProvenNotAdopted);
    advance(&mut store, &lane, "proven_not_adopted", Some(evd(31)));
    put(
        &mut store,
        CanonicalDocument::ExecutionBinding(binding(22, AdoptionState::NotSubmitted)),
    );
    put(
        &mut store,
        CanonicalDocument::Evidence(evidence(32, 11, 22)),
    );
    advance(&mut store, &lane, "admitted", Some(evd(32)));
    walk(&mut store, &lane, &["ready", "reserved"]);
    put(&mut store, CanonicalDocument::Recovery(recovery(61, 21)));
    put(&mut store, CanonicalDocument::Recovery(recovery(62, 22)));
    walk(
        &mut store,
        &task,
        &["draft", "admitted", "running", "recovery_required"],
    );
    let old = Some(id(RecordKind::Recovery, 61));
    let new = Some(id(RecordKind::Recovery, 62));
    assert_eq!(
        refused(&mut store, &task, "running", old),
        rule(TransitionDenial::EvidenceScope)
    );
    assert_eq!(
        refused(&mut store, &task, "running", new.clone()),
        rule(TransitionDenial::EvidenceScope)
    );
    advance(&mut store, &lane, "dispatching", Some(evd(32)));
    observe_adoption(&mut store, 22, AdoptionState::Adopted);
    let pending = record_termination_request(&mut store, 22);
    drop(store);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        refused(&mut store, &task, "running", new.clone()),
        rule(TransitionDenial::EvidenceUnsatisfied)
    );
    finish_acknowledgement(&mut store, 22, &pending);
    advance(&mut store, &task, "running", new);
}

#[test]
fn waiting_set_tracks_retained_lane_transitions_across_snapshot_and_reopen() {
    let (mut writer, _root, path) = seeded();
    let lane = node_id(11);
    let selected = std::slice::from_ref(&lane);
    let pending = |s: &Store| s.waiting_approval_nodes(selected).unwrap().unwrap();
    assert!(pending(&writer).is_empty());
    dispatch_with_evidence(&mut writer, 11, 21, 31);
    observe_adoption(&mut writer, 21, AdoptionState::Adopted);
    advance(&mut writer, &lane, "adopted", Some(evd(31)));
    walk(&mut writer, &lane, &["running", "waiting_approval"]);
    drop(writer);
    let mut writer = Store::open(&path).unwrap();
    let initial = writer
        .load_canonical_bytes(SchemaKind::GraphNode, &lane)
        .unwrap();
    assert_eq!(pending(&writer), vec![lane.clone()]);
    Store::inspect_existing(&path, |reader| {
        assert!(pending(reader).contains(&lane));
        advance(&mut writer, &lane, "cancelling", None);
        assert!(pending(&writer).is_empty());
        assert!(pending(reader).contains(&lane));
    })
    .unwrap()
    .unwrap();
    drop(writer);
    Store::inspect_existing(&path, |reader| {
        assert!(pending(reader).is_empty());
        assert_eq!(
            reader
                .load_canonical_bytes(SchemaKind::GraphNode, &lane)
                .unwrap(),
            initial
        );
        assert_eq!(reader.count_transitions().unwrap(), 9);
        assert!(reader.audit_transitions().unwrap().is_empty());
    })
    .unwrap()
    .unwrap();
}

#[test]
fn waiting_set_refuses_incomplete_history_without_consulting_other_nodes() {
    let (mut store, _root, path) = seeded();
    let mut waiting = node(12, TASK);
    waiting.state = NodeState::WaitingApproval;
    put(&mut store, CanonicalDocument::GraphNode(waiting));
    drop(store);
    // Simulate a legacy transition that does not start at proposed.
    write_unchecked(&path, &raw(&node_id(11), 1, None, "waiting_approval"));
    Store::inspect_existing(&path, |reader| {
        assert!(
            reader
                .waiting_approval_nodes(&[node_id(12)])
                .unwrap()
                .unwrap()
                .contains(&node_id(12))
        );
        assert!(
            reader
                .waiting_approval_nodes(&[node_id(12), node_id(11)])
                .unwrap()
                .is_none()
        );
        assert!(
            reader
                .waiting_approval_nodes(&[node_id(12), node_id(99)])
                .unwrap()
                .is_none()
        );
        assert!(
            reader
                .waiting_approval_nodes(&vec![node_id(12); 129])
                .unwrap()
                .is_none()
        );
        assert_eq!(reader.count_transitions().unwrap(), 1);
    })
    .unwrap()
    .unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute(
        "UPDATE transitions SET to_state='failed' WHERE record_id=?1",
        [node_id(11).as_str()],
    )
    .unwrap();
    drop(db);
    Store::inspect_existing(&path, |reader| {
        assert_eq!(
            reader.waiting_approval_nodes(&[node_id(12)]).unwrap(),
            Some(vec![node_id(12)])
        );
        assert!(matches!(
            reader.waiting_approval_nodes(&[node_id(11), node_id(12)]),
            Err(StoreError::DatabaseCorruption)
        ));
        assert_eq!(reader.count_transitions().unwrap(), 1);
    })
    .unwrap()
    .unwrap();
}

#[test]
fn waiting_set_refuses_aggregate_history_over_the_bound() {
    let (mut store, _root, path) = seeded();
    put(&mut store, CanonicalDocument::GraphNode(node(12, TASK)));
    drop(store);
    let mut db = Connection::open(&path).unwrap();
    let tx = db.transaction().unwrap();
    // Fixture rows carry the canonical digests. Use a single fixture insert
    // transaction to avoid quadratic replay while arranging this boundary.
    let mut last = None;
    for version in 1..=8192 {
        let to = match version {
            1 => "proposed",
            2 => "admitted",
            v if v % 2 == 1 => "ready",
            _ => "blocked",
        };
        let t = raw(&node_id(11), version, last, to);
        tx.execute(
            "INSERT INTO transitions (kind, record_id, from_state, to_state,
             record_version, transition_digest, created_at, evidence_record_id)
             VALUES ('graph_node', ?1, ?2, ?3, ?4, ?5, ?6, NULL)",
            params![
                t.record_id.as_str(),
                t.from_state,
                t.to_state,
                t.record_version as i64,
                t.transition_digest.as_str(),
                t.created_at
                    .format(&time::format_description::well_known::Rfc3339)
                    .unwrap()
            ],
        )
        .unwrap();
        last = Some(to);
    }
    tx.commit().unwrap();
    let selected = [node_id(11), node_id(12)];
    Store::inspect_existing(&path, |r| {
        assert_eq!(r.count_transitions().unwrap(), 8192);
        assert!(r.audit_transitions().unwrap().is_empty());
        assert!(
            r.waiting_approval_nodes(&selected)
                .unwrap()
                .unwrap()
                .is_empty()
        );
    })
    .unwrap()
    .unwrap();
    write_unchecked(&path, &raw(&node_id(12), 1, None, "proposed"));
    Store::inspect_existing(&path, |r| {
        assert_eq!(r.count_transitions().unwrap(), 8193);
        assert!(r.audit_transitions().unwrap().is_empty());
        assert!(r.waiting_approval_nodes(&selected).unwrap().is_none());
        assert!(
            r.waiting_approval_nodes(&[node_id(12)])
                .unwrap()
                .unwrap()
                .is_empty()
        );
    })
    .unwrap()
    .unwrap();
}

#[test]
fn waiting_set_checks_all_inputs_and_returns_only_ordered_decisions() {
    let (root, path) = database();
    let mut store = Store::open(&path).unwrap();
    let mut ids = Vec::new();
    let mut expected = Vec::new();
    for n in 1..=129 {
        let mut record = node(11, TASK);
        record.node_id = RecordId::parse_any(&format!("nod_{n:026}")).unwrap();
        if n % 3 == 0 {
            record.state = NodeState::WaitingApproval;
            if n <= 128 {
                expected.push(record.node_id.clone());
            }
        }
        ids.push(record.node_id.clone());
        put(&mut store, CanonicalDocument::GraphNode(record));
    }
    assert_eq!(expected.len(), 42);
    let mut selected = ids[..128].to_vec();
    selected.reverse();
    assert_eq!(
        store.waiting_approval_nodes(&selected).unwrap(),
        Some(expected)
    );
    assert!(store.waiting_approval_nodes(&ids).unwrap().is_none());
    assert!(
        store
            .waiting_approval_nodes(&[ids[10].clone(), ids[10].clone()])
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .waiting_approval_nodes(&[graph_id(TASK)])
            .unwrap()
            .is_none()
    );
    assert_eq!(store.waiting_approval_nodes(&[]).unwrap(), Some(Vec::new()));
    assert_eq!(store.count_transitions().unwrap(), 0);
    assert_eq!(store.total_record_count().unwrap(), 129);
    drop(store);
    drop(root);
}

#[test]
fn waiting_set_refuses_v1_without_migrating_the_reader() {
    let (_root, path) = database();
    let dir = path.parent().unwrap();
    psyche_store::prepare_data_dir(dir).unwrap();
    let path = tempfile::NamedTempFile::new_in(dir)
        .unwrap()
        .into_temp_path();
    let db = Connection::open(&path).unwrap();
    db.execute_batch(include_str!("fixtures/v1.sql")).unwrap();
    let mut lane = node(11, TASK);
    lane.state = NodeState::WaitingApproval;
    let record = CanonicalDocument::GraphNode(lane);
    let bytes = psyche_core::digest::canonical_bytes(&record).unwrap();
    db.execute(
        "INSERT INTO canonical_records VALUES ('graph_node',?1,?2,?3,?4,'2026-08-05T12:00:00Z')",
        params![
            node_id(11).as_str(),
            record.schema_version().to_string(),
            digest(&record).unwrap().as_str(),
            bytes
        ],
    )
    .unwrap();
    drop(db);
    let before = std::fs::read(&path).unwrap();
    Store::inspect_existing(&path, |reader| {
        assert_eq!(reader.schema_version().unwrap(), 1);
        assert_eq!(
            reader
                .load_canonical_bytes(SchemaKind::GraphNode, &node_id(11))
                .unwrap(),
            Some(bytes)
        );
        assert!(
            reader
                .waiting_approval_nodes(&[node_id(11)])
                .unwrap()
                .is_none()
        );
    })
    .unwrap()
    .unwrap();
    assert_eq!(before, std::fs::read(&path).unwrap());
    let migrated = Store::open(&path).unwrap();
    assert_eq!(
        migrated.waiting_approval_nodes(&[node_id(11)]).unwrap(),
        Some(vec![node_id(11)])
    );
}
