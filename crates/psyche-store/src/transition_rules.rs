//! Experimental graph and node transition rules (#87 item C).
//!
//! `append_transition` checks every `psyche.graph.v1` and
//! `psyche.graph_node.v1` transition against the table compiled from
//! `profiles/task-lane-projection/projection.v1.json`. Edges that need
//! evidence cite one stored record through `evidence_record_id`. The rules
//! apply to new writes only; `Store::audit_transitions` reports stored
//! history that breaks the structural rules and repairs nothing.

use std::collections::HashSet;

use psyche_core::contracts::approval::ApprovalDecision;
use psyche_core::contracts::execution::{AdoptionState, CancellationState, ExecutionBinding};
use psyche_core::contracts::transition_table::{
    RetainedCheck, TransitionEvidence, initial_state, retained_check, transition_edge,
};
use psyche_core::contracts::{CanonicalDocument, SchemaKind};
use psyche_core::id::RecordId;
use rusqlite::{Connection, params};

use crate::admission::AdmissionDenial;
use crate::transitions::{Transition, authenticated_history};
use crate::{Store, StoreError, execution_bindings, records};

/// Why a graph or node transition is refused.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionDenial {
    /// Version 1 does not enter the kind's initial state.
    InitialState,
    /// Version 1's state differs from the stored record's own `state`.
    RecordStateMismatch,
    /// The table does not list the edge.
    EdgeUnlisted,
    /// The edge needs an evidence record and none is cited.
    EvidenceMissing,
    /// A record is cited where the edge (or kind) takes none.
    EvidenceUnexpected,
    /// The cited record is not the kind the edge needs.
    EvidenceKind,
    /// The cited record belongs to another node, graph or attempt.
    EvidenceScope,
    /// The cited record does not show what the edge needs.
    EvidenceUnsatisfied,
    /// A fresh admission cites an attempt this node already used.
    AttemptNotFresh,
    /// Not every node of the graph is verified.
    NodesUnverified,
}

impl TransitionDenial {
    /// The wire spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InitialState => "transition_initial_state",
            Self::RecordStateMismatch => "transition_record_state_mismatch",
            Self::EdgeUnlisted => "transition_edge_unlisted",
            Self::EvidenceMissing => "transition_evidence_missing",
            Self::EvidenceUnexpected => "transition_evidence_unexpected",
            Self::EvidenceKind => "transition_evidence_kind",
            Self::EvidenceScope => "transition_evidence_scope",
            Self::EvidenceUnsatisfied => "transition_evidence_unsatisfied",
            Self::AttemptNotFresh => "transition_attempt_not_fresh",
            Self::NodesUnverified => "transition_nodes_unverified",
        }
    }
}

/// One stored transition that the structural rules refuse today.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionFinding {
    /// Kind of the transitioned record.
    pub kind: SchemaKind,
    /// Identity of the transitioned record.
    pub record_id: RecordId,
    /// Version of the refused transition.
    pub record_version: u64,
    /// The refusal a new write would return.
    pub reason: AdmissionDenial,
}

/// The outer error is a storage failure; the inner one is a refusal.
type Checked<T> = Result<Result<T, AdmissionDenial>, StoreError>;

const fn deny<T>(denial: TransitionDenial) -> Checked<T> {
    Ok(Err(AdmissionDenial::Transition(denial)))
}

/// The record kind an evidence name cites; `None` when it cites nothing.
const fn cited_kind(evidence: TransitionEvidence) -> Option<SchemaKind> {
    match evidence {
        TransitionEvidence::ApprovalResponse => Some(SchemaKind::ApprovalResponse),
        TransitionEvidence::Verdict => Some(SchemaKind::Verdict),
        TransitionEvidence::Reconciliation => Some(SchemaKind::Recovery),
        TransitionEvidence::VerifiedNodes => None,
        TransitionEvidence::Evidence
        | TransitionEvidence::CovenAdoption
        | TransitionEvidence::CovenNonAdoptionProof
        | TransitionEvidence::CovenTerminalState
        | TransitionEvidence::CancellationAcknowledgement
        | TransitionEvidence::DispatchAttempt
        | TransitionEvidence::FreshAdmission => Some(SchemaKind::Evidence),
    }
}

/// Node edges backed by a Coven fact about the node's attempt.
const fn attempt_backed(evidence: TransitionEvidence) -> bool {
    matches!(
        evidence,
        TransitionEvidence::CovenAdoption
            | TransitionEvidence::CovenNonAdoptionProof
            | TransitionEvidence::CovenTerminalState
            | TransitionEvidence::CancellationAcknowledgement
            | TransitionEvidence::DispatchAttempt
            | TransitionEvidence::FreshAdmission
    )
}

/// The edge's evidence name for a stored transition after version 1.
fn edge_evidence(transition: &Transition, previous: &Transition) -> Option<TransitionEvidence> {
    transition_edge(transition.kind, &previous.to_state, &transition.to_state)
        .and_then(|edge| edge.evidence)
}

fn state_name<T: serde::Serialize>(state: &T) -> Result<String, StoreError> {
    serde_json::to_value(state)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .ok_or(StoreError::DatabaseCorruption)
}

/// Rules that depend only on immutable records: the initial state, the
/// record's own state, the edge, and whether and what kind of record is
/// cited. Returns the edge's evidence name.
fn check_structure(
    connection: &Connection,
    transition: &Transition,
    previous: Option<&Transition>,
) -> Checked<Option<TransitionEvidence>> {
    let Some(initial) = initial_state(transition.kind) else {
        // Kinds outside the table keep their v1 behaviour and cite nothing.
        if transition.evidence_record_id.is_some() {
            return deny(TransitionDenial::EvidenceUnexpected);
        }
        return Ok(Ok(None));
    };
    let requirement = match previous {
        None => {
            if transition.to_state != initial {
                return deny(TransitionDenial::InitialState);
            }
            let Some(document) =
                records::load_document(connection, transition.kind, &transition.record_id)?
            else {
                return Ok(Err(AdmissionDenial::ReferenceMissing));
            };
            let state = match &document {
                CanonicalDocument::Graph(graph) => state_name(&graph.state)?,
                CanonicalDocument::GraphNode(node) => state_name(&node.state)?,
                _ => return Err(StoreError::DatabaseCorruption),
            };
            if state != transition.to_state {
                return deny(TransitionDenial::RecordStateMismatch);
            }
            None
        }
        Some(previous) => {
            match transition_edge(transition.kind, &previous.to_state, &transition.to_state) {
                None => return deny(TransitionDenial::EdgeUnlisted),
                Some(edge) => edge.evidence,
            }
        }
    };
    let cited = requirement.and_then(cited_kind);
    match (cited, &transition.evidence_record_id) {
        (None, Some(_)) => deny(TransitionDenial::EvidenceUnexpected),
        (Some(_), None) => deny(TransitionDenial::EvidenceMissing),
        (Some(kind), Some(id)) if records::schema_kind_for_id(id) != kind => {
            deny(TransitionDenial::EvidenceKind)
        }
        _ => Ok(Ok(requirement)),
    }
}

/// Every write-time rule for one transition, given the record's stored
/// history. The caller holds the write transaction.
pub(crate) fn check_transition(
    connection: &Connection,
    transition: &Transition,
    history: &[Transition],
) -> Checked<()> {
    let requirement = match check_structure(connection, transition, history.last())? {
        Ok(requirement) => requirement,
        Err(denial) => return Ok(Err(denial)),
    };
    let cited = match requirement {
        None => Ok(Ok(())),
        Some(TransitionEvidence::VerifiedNodes) => graph_nodes_verified(connection, transition),
        Some(evidence) => check_evidence(connection, transition, history, evidence),
    }?;
    if let Err(denial) = cited {
        return Ok(Err(denial));
    }
    let Some(previous) = history.last() else {
        return Ok(Ok(()));
    };
    match retained_check(transition.kind, &previous.to_state, &transition.to_state) {
        Some(RetainedCheck::AdoptedAttemptTerminal) => {
            adopted_attempt_terminal(connection, history)
        }
        Some(RetainedCheck::TaskOpenForDispatch) => task_open_for_dispatch(connection, transition),
        Some(
            RetainedCheck::DispatchedAttemptsDisposed
            | RetainedCheck::DispatchedAttemptsAcknowledged,
        ) => task_attempt_dispositions(connection, transition),
        // Reconciliation is checked against the typed recovery and the binding together.
        Some(RetainedCheck::CompletedReconciliation) | None => Ok(Ok(())),
    }
}

fn check_evidence(
    connection: &Connection,
    transition: &Transition,
    history: &[Transition],
    evidence: TransitionEvidence,
) -> Checked<()> {
    let (Some(kind), Some(cited)) = (cited_kind(evidence), &transition.evidence_record_id) else {
        return deny(TransitionDenial::EvidenceMissing);
    };
    let Some(document) = records::load_document(connection, kind, cited)? else {
        return Ok(Err(AdmissionDenial::ReferenceMissing));
    };
    let scope = match &document {
        CanonicalDocument::Evidence(record) => Some(&record.node_id),
        CanonicalDocument::ApprovalResponse(record) => Some(&record.node_id),
        CanonicalDocument::Verdict(record) => Some(&record.node_id),
        CanonicalDocument::Recovery(_) => None,
        _ => return Err(StoreError::DatabaseCorruption),
    };
    if let Some(node_id) = scope {
        match in_scope(connection, transition, node_id)? {
            Ok(()) => {}
            Err(denial) => return Ok(Err(denial)),
        }
    }
    match (&document, evidence) {
        (CanonicalDocument::ApprovalResponse(response), _) => {
            satisfied(response.decision == ApprovalDecision::Approved)
        }
        (CanonicalDocument::Verdict(verdict), _) => {
            // `verified` needs a passing verdict; `failed` needs one that is not.
            let pass = verdict.outcome == "pass";
            satisfied(pass == (transition.to_state == "verified"))
        }
        (CanonicalDocument::Recovery(recovery), _) => {
            reconciled_task_attempt(connection, &transition.record_id, recovery)
        }
        (CanonicalDocument::Evidence(_), TransitionEvidence::Evidence) => Ok(Ok(())),
        (CanonicalDocument::Evidence(record), evidence) => {
            if transition.kind == SchemaKind::Graph
                && evidence == TransitionEvidence::CancellationAcknowledgement
            {
                let lane_history =
                    authenticated_history(connection, SchemaKind::GraphNode, &record.node_id)?;
                let attempts = node_attempts(connection, &lane_history)?;
                if attempts.unbound_dispatch
                    || attempts.current.as_ref() != Some(&record.attempt_id)
                    || !attempts.dispatched.contains(&record.attempt_id)
                {
                    return deny(TransitionDenial::EvidenceScope);
                }
            }
            check_attempt(
                connection,
                transition,
                history,
                evidence,
                &record.attempt_id,
            )
        }
        _ => Err(StoreError::DatabaseCorruption),
    }
}

const fn satisfied(condition: bool) -> Checked<()> {
    if condition {
        Ok(Ok(()))
    } else {
        deny(TransitionDenial::EvidenceUnsatisfied)
    }
}

/// A node transition must cite a record of that node; a graph transition
/// must cite a record of one of the graph's nodes.
fn in_scope(connection: &Connection, transition: &Transition, node_id: &RecordId) -> Checked<()> {
    match transition.kind {
        SchemaKind::GraphNode if *node_id == transition.record_id => Ok(Ok(())),
        SchemaKind::GraphNode => deny(TransitionDenial::EvidenceScope),
        _ => node_in_graph(connection, node_id, &transition.record_id),
    }
}

fn node_in_graph(connection: &Connection, node_id: &RecordId, graph_id: &RecordId) -> Checked<()> {
    match records::load_document(connection, SchemaKind::GraphNode, node_id)? {
        None => Ok(Err(AdmissionDenial::ReferenceMissing)),
        Some(CanonicalDocument::GraphNode(node)) if node.graph_id == *graph_id => Ok(Ok(())),
        Some(CanonicalDocument::GraphNode(_)) => deny(TransitionDenial::EvidenceScope),
        Some(_) => Err(StoreError::DatabaseCorruption),
    }
}

/// The recovery record counts a reconciliation and its current dispatched attempt
/// has an authenticated disposition. Free-form operator text grants nothing.
fn reconciled_task_attempt(
    connection: &Connection,
    task: &RecordId,
    recovery: &psyche_core::contracts::Recovery,
) -> Checked<()> {
    for document in records::documents_in_storage_order(connection, SchemaKind::GraphNode)? {
        let CanonicalDocument::GraphNode(node) = document else {
            return Err(StoreError::DatabaseCorruption);
        };
        if node.graph_id != *task {
            continue;
        }
        let history = authenticated_history(connection, SchemaKind::GraphNode, &node.node_id)?;
        let claims = node_attempts(connection, &history)?;
        if claims.unbound_dispatch
            || claims.current.as_ref() != Some(&recovery.attempt_id)
            || !claims.dispatched.contains(&recovery.attempt_id)
        {
            continue;
        }
        let revisions = execution_bindings::revisions(connection, &recovery.attempt_id)?;
        let Some(binding) = revisions.last() else {
            return Ok(Err(AdmissionDenial::ReferenceMissing));
        };
        return satisfied(
            recovery.reconciliation_count > 0
                && ((binding.adoption_state == AdoptionState::Adopted
                    && binding.cancellation_state == CancellationState::NotRequested)
                    || proven_non_adoption(&revisions)
                    || binding.terminal_state.is_some()
                    || acknowledgement(binding)),
        );
    }
    deny(TransitionDenial::EvidenceScope)
}

/// Require the terminal fact even when the same edge separately cites a verdict.
fn adopted_attempt_terminal(connection: &Connection, history: &[Transition]) -> Checked<()> {
    let claims = node_attempts(connection, history)?;
    if claims.unbound_dispatch {
        return deny(TransitionDenial::EvidenceScope);
    }
    for attempt in claims.dispatched {
        let revisions = execution_bindings::revisions(connection, &attempt)?;
        let Some(binding) = revisions.last() else {
            return Ok(Err(AdmissionDenial::ReferenceMissing));
        };
        if revisions
            .iter()
            .any(|revision| revision.adoption_state == AdoptionState::Adopted)
            && binding.terminal_state.is_none()
        {
            return deny(TransitionDenial::EvidenceUnsatisfied);
        }
    }
    Ok(Ok(()))
}

fn acknowledgement(binding: &ExecutionBinding) -> bool {
    matches!(
        binding.cancellation_state,
        CancellationState::AcknowledgedTerminated | CancellationState::AcknowledgedAlreadyTerminal
    )
}

/// Check the task in the same transaction as first or renewed dispatch.
fn task_open_for_dispatch(connection: &Connection, transition: &Transition) -> Checked<()> {
    let Some(CanonicalDocument::GraphNode(node)) =
        records::load_document(connection, SchemaKind::GraphNode, &transition.record_id)?
    else {
        return Ok(Err(AdmissionDenial::ReferenceMissing));
    };
    let Some(CanonicalDocument::Graph(task)) =
        records::load_document(connection, SchemaKind::Graph, &node.graph_id)?
    else {
        return Ok(Err(AdmissionDenial::ReferenceMissing));
    };
    let history = authenticated_history(connection, SchemaKind::Graph, &task.graph_id)?;
    let stored_state = state_name(&task.state)?;
    let state = history
        .last()
        .map_or(stored_state.as_str(), |last| last.to_state.as_str());
    satisfied(!matches!(state, "failed" | "cancelled"))
}

/// Terminal task decisions cover every retained dispatch on every owned lane.
fn task_attempt_dispositions(connection: &Connection, transition: &Transition) -> Checked<()> {
    let cancelling = transition.to_state == "cancelled";
    let mut any = false;
    for document in records::documents_in_storage_order(connection, SchemaKind::GraphNode)? {
        let CanonicalDocument::GraphNode(node) = document else {
            return Err(StoreError::DatabaseCorruption);
        };
        if node.graph_id != transition.record_id {
            continue;
        }
        let history = authenticated_history(connection, SchemaKind::GraphNode, &node.node_id)?;
        let claims = node_attempts(connection, &history)?;
        if claims.unbound_dispatch {
            return deny(TransitionDenial::EvidenceScope);
        }
        for attempt in claims.dispatched {
            any = true;
            let revisions = execution_bindings::revisions(connection, &attempt)?;
            let Some(binding) = revisions.last() else {
                return Ok(Err(AdmissionDenial::ReferenceMissing));
            };
            if !(proven_non_adoption(&revisions)
                || acknowledgement(binding)
                || (!cancelling && binding.terminal_state.is_some()))
            {
                return deny(TransitionDenial::EvidenceUnsatisfied);
            }
        }
    }
    satisfied(any || (!cancelling && transition.from_state.as_deref() == Some("recovery_required")))
}

/// Authenticated evidence from a lane. A response or later observation never
/// establishes which attempt an earlier dispatch actually used.
#[derive(Default)]
struct LaneAttempts {
    current: Option<RecordId>,
    claimed: HashSet<RecordId>,
    dispatched: HashSet<RecordId>,
    non_adoptions: HashSet<RecordId>,
    unbound_dispatch: bool,
}

/// Execution-only node states imply that a dispatch took place, including
/// when an older store starts its retained history partway through execution.
fn implies_dispatch(state: &str) -> bool {
    matches!(
        state,
        "dispatching"
            | "adopted"
            | "adoption_unknown"
            | "proven_not_adopted"
            | "running"
            | "waiting_approval"
            | "candidate"
            | "awaiting_verification"
            | "escalation_required"
            | "cancelling"
            | "termination_unknown"
            | "recovery_required"
            | "verified"
            | "failed"
    )
}

fn node_attempts(
    connection: &Connection,
    history: &[Transition],
) -> Result<LaneAttempts, StoreError> {
    let mut attempts = LaneAttempts {
        unbound_dispatch: history
            .first()
            .is_some_and(|item| implies_dispatch(&item.to_state)),
        ..LaneAttempts::default()
    };
    for pair in history.windows(2) {
        let (previous, transition) = (&pair[0], &pair[1]);
        let requirement = edge_evidence(transition, previous);
        if transition.to_state != "dispatching"
            && implies_dispatch(&transition.to_state)
            && !attempts
                .current
                .as_ref()
                .is_some_and(|attempt| attempts.dispatched.contains(attempt))
        {
            attempts.unbound_dispatch = true;
        }

        if transition.to_state == "dispatching"
            && (requirement != Some(TransitionEvidence::DispatchAttempt)
                || transition.evidence_record_id.is_none())
        {
            attempts.unbound_dispatch = true;
        }
        let Some(requirement) = requirement else {
            continue;
        };
        if !attempt_backed(requirement) {
            continue;
        }
        let Some(id) = &transition.evidence_record_id else {
            // A historical v1 transition has no evidence column. Retain that
            // fact rather than introducing an identity after the effect.
            continue;
        };
        let Some(CanonicalDocument::Evidence(record)) =
            records::load_document(connection, SchemaKind::Evidence, id)?
        else {
            return Err(StoreError::DatabaseCorruption);
        };
        if record.node_id != transition.record_id {
            return Err(StoreError::DatabaseCorruption);
        }
        let id = record.attempt_id;
        if matches!(
            requirement,
            TransitionEvidence::FreshAdmission | TransitionEvidence::DispatchAttempt
        ) {
            attempts.current = Some(id.clone());
        }
        if requirement == TransitionEvidence::DispatchAttempt {
            attempts.dispatched.insert(id.clone());
        }
        if requirement == TransitionEvidence::CovenNonAdoptionProof {
            attempts.non_adoptions.insert(id.clone());
        }
        attempts.claimed.insert(id);
    }
    Ok(attempts)
}

fn claimed_by_another_lane(
    connection: &Connection,
    lane: &RecordId,
    attempt: &RecordId,
) -> Result<bool, StoreError> {
    // append_transition holds the immediate writer transaction for this query
    // and the subsequent insert. Concurrent writers cannot claim the same attempt.
    // Uncited lanes are authenticated too: a removed citation must not hide a lane.
    let mut stmt = connection.prepare(
        "SELECT DISTINCT record_id FROM transitions WHERE kind = ?1 AND record_id <> ?2",
    )?;
    let owners = stmt.query_map(
        params![records::kind_key(SchemaKind::GraphNode), lane.as_str()],
        |row| row.get::<_, String>(0),
    )?;
    for owner in owners {
        let id = RecordId::parse_any(&owner?).map_err(|_| StoreError::DatabaseCorruption)?;
        let history = authenticated_history(connection, SchemaKind::GraphNode, &id)?;
        if node_attempts(connection, &history)?
            .claimed
            .contains(attempt)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn proven_non_adoption(history: &[ExecutionBinding]) -> bool {
    history
        .last()
        .is_some_and(|latest| latest.adoption_state == AdoptionState::ProvenNotAdopted)
        && history
            .iter()
            .all(|revision| revision.adoption_state != AdoptionState::Adopted)
}

fn check_claim(
    connection: &Connection,
    lane: &RecordId,
    attempts: &LaneAttempts,
    evidence: TransitionEvidence,
    id: &RecordId,
) -> Checked<()> {
    let already_used = if evidence == TransitionEvidence::FreshAdmission {
        attempts.claimed.contains(id)
    } else {
        attempts.dispatched.contains(id)
    };
    if already_used || claimed_by_another_lane(connection, lane, id)? {
        return deny(TransitionDenial::AttemptNotFresh);
    }
    for old in &attempts.non_adoptions {
        if !proven_non_adoption(&execution_bindings::revisions(connection, old)?) {
            return deny(TransitionDenial::EvidenceUnsatisfied);
        }
    }
    Ok(Ok(()))
}

fn check_attempt(
    connection: &Connection,
    transition: &Transition,
    history: &[Transition],
    evidence: TransitionEvidence,
    attempt_id: &RecordId,
) -> Checked<()> {
    if transition.kind == SchemaKind::GraphNode {
        let attempts = node_attempts(connection, history)?;
        let first_dispatch =
            evidence == TransitionEvidence::DispatchAttempt && attempts.current.is_none();
        if attempts.unbound_dispatch || (!first_dispatch && attempts.current.is_none()) {
            return deny(TransitionDenial::EvidenceScope);
        }
        if evidence != TransitionEvidence::FreshAdmission
            && attempts.current.as_ref().is_some_and(|id| id != attempt_id)
        {
            return deny(TransitionDenial::EvidenceScope);
        }
        if matches!(
            evidence,
            TransitionEvidence::FreshAdmission | TransitionEvidence::DispatchAttempt
        ) && let Err(reason) = check_claim(
            connection,
            &transition.record_id,
            &attempts,
            evidence,
            attempt_id,
        )? {
            return Ok(Err(reason));
        }
    }
    let revisions = execution_bindings::revisions(connection, attempt_id)?;
    let Some(binding) = revisions.last() else {
        return Ok(Err(AdmissionDenial::ReferenceMissing));
    };
    satisfied(match evidence {
        TransitionEvidence::CovenAdoption => binding.adoption_state == AdoptionState::Adopted,
        TransitionEvidence::CovenNonAdoptionProof => proven_non_adoption(&revisions),
        TransitionEvidence::CovenTerminalState => binding.terminal_state.is_some(),
        TransitionEvidence::CancellationAcknowledgement => acknowledgement(binding),
        TransitionEvidence::DispatchAttempt | TransitionEvidence::FreshAdmission => {
            revisions.iter().all(|revision| {
                revision.adoption_state == AdoptionState::NotSubmitted
                    && revision.cancellation_state == CancellationState::NotRequested
                    && revision.terminal_state.is_none()
            })
        }
        _ => false,
    })
}

/// `completed` needs at least one node, and every node of the graph to have
/// reached `verified` as its latest transition.
fn graph_nodes_verified(connection: &Connection, transition: &Transition) -> Checked<()> {
    let mut any = false;
    for document in records::documents_in_storage_order(connection, SchemaKind::GraphNode)? {
        let CanonicalDocument::GraphNode(node) = document else {
            return Err(StoreError::DatabaseCorruption);
        };
        if node.graph_id != transition.record_id {
            continue;
        }
        any = true;
        let history = authenticated_history(connection, SchemaKind::GraphNode, &node.node_id)?;
        if history.last().map(|last| last.to_state.as_str()) != Some("verified") {
            return deny(TransitionDenial::NodesUnverified);
        }
    }
    if any {
        Ok(Ok(()))
    } else {
        deny(TransitionDenial::NodesUnverified)
    }
}

impl Store {
    /// Lists stored graph and node transitions that the structural rules
    /// (initial state, record state, edge, evidence presence and kind)
    /// refuse today, oldest record first. Read-only: it changes and repairs
    /// nothing. Evidence content is judged only at write time, because the
    /// binding state it reads may have moved on since.
    pub fn audit_transitions(&self) -> Result<Vec<TransitionFinding>, StoreError> {
        let mut statement = self.connection.prepare(
            "
            SELECT kind, record_id
            FROM transitions
            WHERE kind IN (?1, ?2)
            GROUP BY kind, record_id
            ORDER BY MIN(sequence)
            ",
        )?;
        let subjects = statement
            .query_map(
                params![
                    records::kind_key(SchemaKind::Graph),
                    records::kind_key(SchemaKind::GraphNode)
                ],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut findings = Vec::new();
        for (kind, record_id) in subjects {
            let kind = records::parse_kind_key(&kind)?;
            let record_id =
                RecordId::parse_any(&record_id).map_err(|_| StoreError::DatabaseCorruption)?;
            let history = authenticated_history(&self.connection, kind, &record_id)?;
            for (index, transition) in history.iter().enumerate() {
                let previous = index.checked_sub(1).map(|previous| &history[previous]);
                if let Err(reason) = check_structure(&self.connection, transition, previous)? {
                    findings.push(TransitionFinding {
                        kind,
                        record_id: record_id.clone(),
                        record_version: transition.record_version,
                        reason,
                    });
                }
            }
        }
        Ok(findings)
    }
}

/// Identify waiting decisions only among the caller's already visible nodes.
/// A missing node, excessive history or unsupported legacy history yields no
/// result. The caller holds a snapshot for both the history bound and replay.
fn waiting_in_snapshot(
    connection: &Connection,
    nodes: &[RecordId],
) -> Result<Option<Vec<RecordId>>, StoreError> {
    use psyche_core::contracts::graph::NodeState;

    if nodes.len() > 128 {
        return Ok(None);
    }
    let mut seen = HashSet::new();
    if nodes
        .iter()
        .any(|id| id.kind() != psyche_core::contracts::RecordKind::GraphNode || !seen.insert(id))
    {
        return Ok(None);
    }
    // A read-only inspection can open v1 without migrating it. Migration 2
    // adds the evidence column required by authenticated_history.
    let version: u32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version < 2 {
        return Ok(None);
    }
    let mut remaining = 8192usize;
    let mut waiting = Vec::new();
    for id in nodes {
        // Probe before decoding. Keep the probe and the authenticated read in
        // the same snapshot so a concurrent append cannot evade the bound.
        let too_many: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM transitions
                WHERE kind = ?1 AND record_id = ?2
                ORDER BY record_version ASC LIMIT 1 OFFSET ?3)",
            params![
                records::kind_key(SchemaKind::GraphNode),
                id.as_str(),
                remaining as i64
            ],
            |row| row.get(0),
        )?;
        if too_many {
            return Ok(None);
        }
        let history = authenticated_history(connection, SchemaKind::GraphNode, id)?;
        remaining -= history.len();
        for (index, entry) in history.iter().enumerate() {
            let previous = index.checked_sub(1).map(|p| &history[p]);
            if check_structure(connection, entry, previous)?.is_err() {
                return Ok(None);
            }
        }
        // Versioned documents are immutable. An admitted transition, when
        // present, supersedes the initial status for this read only.
        let pending = if let Some(last) = history.last() {
            last.to_state == "waiting_approval"
        } else {
            let Some(CanonicalDocument::GraphNode(node)) =
                records::load_document(connection, SchemaKind::GraphNode, id)?
            else {
                return Ok(None);
            };
            node.state == NodeState::WaitingApproval
        };
        if pending {
            waiting.push(id.clone());
        }
    }
    waiting.sort_unstable_by(|a, b| a.as_str().cmp(b.as_str()));
    Ok(Some(waiting))
}

impl Store {
    /// Read the waiting subset in canonical ID order in one snapshot. The
    /// caller authorizes the selected lanes before calling. The result
    /// describes retained status only and grants no work.
    ///
    /// Supply at most 128 distinct node IDs covering at most 8,192 stored
    /// transitions in total. A missing node, invalid selection, excessive
    /// history, v1 store or incompatible legacy transition returns `None`.
    /// Storage and integrity errors propagate. No partial result is returned.
    /// Validation covers the selected records, digests and transition structure.
    /// It does not follow citations or reconstruct dispatch authority.
    pub fn waiting_approval_nodes(
        &self,
        visible: &[RecordId],
    ) -> Result<Option<Vec<RecordId>>, StoreError> {
        if !self.connection.is_autocommit() {
            return waiting_in_snapshot(&self.connection, visible);
        }
        let tx = self.connection.unchecked_transaction()?;
        let pending = waiting_in_snapshot(&tx, visible)?;
        tx.commit()?;
        Ok(pending)
    }
}
