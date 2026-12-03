//! Experimental graph and node transition rules (#87 item C).
//!
//! `append_transition` checks every `psyche.graph.v1` and
//! `psyche.graph_node.v1` transition against the table compiled from
//! `profiles/task-lane-projection/projection.v1.json`. Edges that need
//! evidence cite one stored record through `evidence_record_id`. The rules
//! apply to new writes only; `Store::audit_transitions` reports stored
//! history that breaks the structural rules and repairs nothing.

use psyche_core::contracts::approval::ApprovalDecision;
use psyche_core::contracts::execution::{AdoptionState, CancellationState};
use psyche_core::contracts::transition_table::{
    TransitionEvidence, initial_state, transition_edge,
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
    match requirement {
        None => Ok(Ok(())),
        Some(TransitionEvidence::VerifiedNodes) => graph_nodes_verified(connection, transition),
        Some(evidence) => check_evidence(connection, transition, history, evidence),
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
            graph_attempt(connection, &transition.record_id, &recovery.attempt_id)
        }
        (CanonicalDocument::Evidence(_), TransitionEvidence::Evidence) => Ok(Ok(())),
        (CanonicalDocument::Evidence(record), evidence) => {
            check_attempt(connection, history, evidence, &record.attempt_id)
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

/// A recovery reconciles a graph only when its attempt is linked to one of
/// the graph's nodes by stored evidence.
fn graph_attempt(
    connection: &Connection,
    graph_id: &RecordId,
    attempt_id: &RecordId,
) -> Checked<()> {
    for document in records::documents_in_storage_order(connection, SchemaKind::Evidence)? {
        let CanonicalDocument::Evidence(evidence) = document else {
            return Err(StoreError::DatabaseCorruption);
        };
        if evidence.attempt_id == *attempt_id
            && node_in_graph(connection, &evidence.node_id, graph_id)?.is_ok()
        {
            return Ok(Ok(()));
        }
    }
    deny(TransitionDenial::EvidenceScope)
}

/// The attempts a node's history has cited, and the one it currently runs:
/// the attempt of its latest fresh admission, or else of its first
/// attempt-backed edge.
fn node_attempts(
    connection: &Connection,
    history: &[Transition],
) -> Result<(Vec<RecordId>, Option<RecordId>), StoreError> {
    let mut cited = Vec::new();
    let mut current = None;
    for (index, transition) in history.iter().enumerate().skip(1) {
        let (Some(evidence), Some(id)) = (
            edge_evidence(transition, &history[index - 1]),
            &transition.evidence_record_id,
        ) else {
            continue;
        };
        if !attempt_backed(evidence) {
            continue;
        }
        let Some(CanonicalDocument::Evidence(record)) =
            records::load_document(connection, SchemaKind::Evidence, id)?
        else {
            return Err(StoreError::DatabaseCorruption);
        };
        if evidence == TransitionEvidence::FreshAdmission || current.is_none() {
            current = Some(record.attempt_id.clone());
        }
        cited.push(record.attempt_id);
    }
    Ok((cited, current))
}

fn check_attempt(
    connection: &Connection,
    history: &[Transition],
    evidence: TransitionEvidence,
    attempt_id: &RecordId,
) -> Checked<()> {
    let (cited, current) = node_attempts(connection, history)?;
    // Indeterminate or recovering lanes cannot use a later record to invent the
    // identity of the attempt whose disposition is being proved.
    if current.is_none()
        && history.last().is_some_and(|last| {
            last.kind == SchemaKind::GraphNode
                && matches!(
                    last.to_state.as_str(),
                    "adoption_unknown" | "termination_unknown" | "recovery_required"
                )
        })
    {
        return deny(TransitionDenial::EvidenceScope);
    }
    if evidence == TransitionEvidence::FreshAdmission {
        if cited.contains(attempt_id) {
            return deny(TransitionDenial::AttemptNotFresh);
        }
    } else if current
        .as_ref()
        .is_some_and(|current| current != attempt_id)
    {
        return deny(TransitionDenial::EvidenceScope);
    }
    let Some(binding) = execution_bindings::revisions(connection, attempt_id)?.pop() else {
        return Ok(Err(AdmissionDenial::ReferenceMissing));
    };
    satisfied(match evidence {
        TransitionEvidence::CovenAdoption => binding.adoption_state == AdoptionState::Adopted,
        TransitionEvidence::CovenNonAdoptionProof => {
            binding.adoption_state == AdoptionState::ProvenNotAdopted
        }
        TransitionEvidence::CovenTerminalState => binding.terminal_state.is_some(),
        TransitionEvidence::CancellationAcknowledgement => matches!(
            binding.cancellation_state,
            CancellationState::AcknowledgedTerminated
                | CancellationState::AcknowledgedAlreadyTerminal
        ),
        TransitionEvidence::FreshAdmission => binding.adoption_state == AdoptionState::NotSubmitted,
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
