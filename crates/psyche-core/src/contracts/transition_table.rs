//! Experimental graph and node transition table (#87 item C).
//!
//! Generated from `profiles/task-lane-projection/projection.v1.json`;
//! `crates/psyche-core/tests/task_lane_projection.rs` keeps the two equal.
//! It names which state may follow which for `psyche.graph.v1` (task) and
//! `psyche.graph_node.v1` (lane) records, and the evidence an edge needs.
//! The store enforces it on transitions of those two kinds. It grants
//! nothing by itself and is not a stable contract.

use crate::contracts::SchemaKind;

/// The closed evidence vocabulary an edge may require.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransitionEvidence {
    /// An approved response to the node's approval request.
    ApprovalResponse,
    /// Coven acknowledged the termination of the node's attempt.
    CancellationAcknowledgement,
    /// Coven adopted the node's attempt.
    CovenAdoption,
    /// Coven proved the node's attempt was not adopted.
    CovenNonAdoptionProof,
    /// Coven reported a terminal state for the node's attempt.
    CovenTerminalState,
    /// A node binds its exclusive, unsubmitted attempt before dispatch.
    DispatchAttempt,
    /// Evidence was recorded for the graph.
    Evidence,
    /// A new, not yet submitted attempt was admitted for the node.
    FreshAdmission,
    /// A recovery record reconciled the graph.
    Reconciliation,
    /// A verdict was recorded for the node.
    Verdict,
    /// Every node of the graph is verified.
    VerifiedNodes,
}

impl TransitionEvidence {
    /// Every evidence name, in declaration order.
    pub const ALL: [TransitionEvidence; 11] = [
        TransitionEvidence::ApprovalResponse,
        TransitionEvidence::CancellationAcknowledgement,
        TransitionEvidence::CovenAdoption,
        TransitionEvidence::CovenNonAdoptionProof,
        TransitionEvidence::CovenTerminalState,
        TransitionEvidence::DispatchAttempt,
        TransitionEvidence::Evidence,
        TransitionEvidence::FreshAdmission,
        TransitionEvidence::Reconciliation,
        TransitionEvidence::Verdict,
        TransitionEvidence::VerifiedNodes,
    ];

    /// The spelling used in the projection profile.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ApprovalResponse => "approval_response",
            Self::CancellationAcknowledgement => "cancellation_acknowledgement",
            Self::CovenAdoption => "coven_adoption",
            Self::CovenNonAdoptionProof => "coven_non_adoption_proof",
            Self::CovenTerminalState => "coven_terminal_state",
            Self::DispatchAttempt => "dispatch_attempt",
            Self::Evidence => "evidence",
            Self::FreshAdmission => "fresh_admission",
            Self::Reconciliation => "reconciliation",
            Self::Verdict => "verdict",
            Self::VerifiedNodes => "verified_nodes",
        }
    }
}

/// One permitted transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransitionEdge {
    /// State before the transition.
    pub from: &'static str,
    /// State after the transition.
    pub to: &'static str,
    /// Evidence the transition must cite, if any.
    pub evidence: Option<TransitionEvidence>,
}

const fn edge(
    from: &'static str,
    to: &'static str,
    evidence: Option<TransitionEvidence>,
) -> TransitionEdge {
    TransitionEdge { from, to, evidence }
}

use TransitionEvidence as E;

/// Every permitted `psyche.graph.v1` transition.
pub const GRAPH_EDGES: [TransitionEdge; 23] = [
    edge("draft", "admitted", None),
    edge("draft", "rejected", None),
    edge("admitted", "running", None),
    edge("admitted", "cancelling", None),
    edge("running", "waiting_approval", None),
    edge("running", "waiting_evidence", None),
    edge("running", "cancelling", None),
    edge("running", "completed", Some(E::VerifiedNodes)),
    edge("running", "failed", None),
    edge("running", "recovery_required", None),
    edge("waiting_approval", "running", Some(E::ApprovalResponse)),
    edge("waiting_approval", "cancelling", None),
    edge("waiting_approval", "failed", None),
    edge("waiting_approval", "recovery_required", None),
    edge("waiting_evidence", "running", Some(E::Evidence)),
    edge("waiting_evidence", "cancelling", None),
    edge("waiting_evidence", "failed", None),
    edge("waiting_evidence", "recovery_required", None),
    edge(
        "cancelling",
        "cancelled",
        Some(E::CancellationAcknowledgement),
    ),
    edge("cancelling", "recovery_required", None),
    edge("recovery_required", "running", Some(E::Reconciliation)),
    edge("recovery_required", "failed", None),
    edge(
        "recovery_required",
        "cancelled",
        Some(E::CancellationAcknowledgement),
    ),
];

/// Every permitted `psyche.graph_node.v1` transition.
pub const NODE_EDGES: [TransitionEdge; 51] = [
    edge("proposed", "admitted", None),
    edge("proposed", "rejected", None),
    edge("admitted", "blocked", None),
    edge("admitted", "ready", None),
    edge("admitted", "skipped", None),
    edge("admitted", "cancelled", None),
    edge("blocked", "ready", None),
    edge("blocked", "skipped", None),
    edge("blocked", "cancelled", None),
    edge("ready", "reserved", None),
    edge("ready", "blocked", None),
    edge("ready", "cancelled", None),
    edge("reserved", "dispatching", Some(E::DispatchAttempt)),
    edge("reserved", "ready", None),
    edge("reserved", "cancelled", None),
    edge("dispatching", "adopted", Some(E::CovenAdoption)),
    edge("dispatching", "adoption_unknown", None),
    edge(
        "dispatching",
        "proven_not_adopted",
        Some(E::CovenNonAdoptionProof),
    ),
    edge("adoption_unknown", "adopted", Some(E::CovenAdoption)),
    edge(
        "adoption_unknown",
        "proven_not_adopted",
        Some(E::CovenNonAdoptionProof),
    ),
    edge("adoption_unknown", "recovery_required", None),
    edge("proven_not_adopted", "admitted", Some(E::FreshAdmission)),
    edge("proven_not_adopted", "failed", None),
    edge("proven_not_adopted", "cancelled", None),
    edge("adopted", "running", None),
    edge("adopted", "cancelling", None),
    edge("adopted", "recovery_required", None),
    edge("running", "waiting_approval", None),
    edge("running", "candidate", None),
    edge("running", "escalation_required", None),
    edge("running", "cancelling", None),
    edge("running", "failed", Some(E::CovenTerminalState)),
    edge("running", "recovery_required", None),
    edge("waiting_approval", "running", Some(E::ApprovalResponse)),
    edge("waiting_approval", "cancelling", None),
    edge("waiting_approval", "failed", None),
    edge("candidate", "awaiting_verification", None),
    edge("candidate", "cancelling", None),
    edge("awaiting_verification", "verified", Some(E::Verdict)),
    edge("awaiting_verification", "escalation_required", None),
    edge("awaiting_verification", "failed", Some(E::Verdict)),
    edge("escalation_required", "awaiting_verification", None),
    edge("escalation_required", "failed", None),
    edge("escalation_required", "cancelling", None),
    edge(
        "cancelling",
        "cancelled",
        Some(E::CancellationAcknowledgement),
    ),
    edge("cancelling", "termination_unknown", None),
    edge(
        "termination_unknown",
        "cancelled",
        Some(E::CancellationAcknowledgement),
    ),
    edge("termination_unknown", "recovery_required", None),
    edge(
        "recovery_required",
        "proven_not_adopted",
        Some(E::CovenNonAdoptionProof),
    ),
    edge("recovery_required", "failed", Some(E::CovenTerminalState)),
    edge(
        "recovery_required",
        "cancelled",
        Some(E::CancellationAcknowledgement),
    ),
];

/// The state a kind's first transition must enter, for the two kinds the
/// table covers.
pub const fn initial_state(kind: SchemaKind) -> Option<&'static str> {
    match kind {
        SchemaKind::Graph => Some("draft"),
        SchemaKind::GraphNode => Some("proposed"),
        _ => None,
    }
}

/// The permitted edge from `from` to `to`, or `None` when the table does not
/// list it. Always `None` for kinds the table does not cover.
pub fn transition_edge(kind: SchemaKind, from: &str, to: &str) -> Option<TransitionEdge> {
    let edges: &[TransitionEdge] = match kind {
        SchemaKind::Graph => &GRAPH_EDGES,
        SchemaKind::GraphNode => &NODE_EDGES,
        _ => return None,
    };
    edges
        .iter()
        .copied()
        .find(|edge| edge.from == from && edge.to == to)
}

/// Conditions on retained history that supplement an edge's evidence citation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetainedCheck {
    /// A previously adopted lane can fail only with its attempt's terminal state.
    AdoptedAttemptTerminal,
    /// A failed or cancelled task cannot start another dispatched attempt.
    TaskOpenForDispatch,
    /// Every dispatched child must have a definitive disposition before task failure.
    DispatchedAttemptsDisposed,
    /// Executed children must have a cancellation acknowledgement before task cancellation.
    DispatchedAttemptsAcknowledged,
    /// Recovery needs a completed reconciliation on the task's current dispatched attempt.
    CompletedReconciliation,
}

impl RetainedCheck {
    /// The profile spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AdoptedAttemptTerminal => "adopted_attempt_terminal",
            Self::TaskOpenForDispatch => "task_open_for_dispatch",
            Self::DispatchedAttemptsDisposed => "dispatched_attempts_disposed",
            Self::DispatchedAttemptsAcknowledged => "dispatched_attempts_acknowledged",
            Self::CompletedReconciliation => "completed_reconciliation",
        }
    }
}

/// The retained history required by a permitted edge, in addition to any cited record.
pub fn retained_check(kind: SchemaKind, from: &str, to: &str) -> Option<RetainedCheck> {
    match (kind, from, to) {
        (SchemaKind::GraphNode, _, "failed") => Some(RetainedCheck::AdoptedAttemptTerminal),
        (SchemaKind::GraphNode, _, "dispatching") => Some(RetainedCheck::TaskOpenForDispatch),
        (SchemaKind::Graph, _, "failed") => Some(RetainedCheck::DispatchedAttemptsDisposed),
        (SchemaKind::Graph, _, "cancelled") => Some(RetainedCheck::DispatchedAttemptsAcknowledged),
        (SchemaKind::Graph, "recovery_required", "running") => {
            Some(RetainedCheck::CompletedReconciliation)
        }
        _ => None,
    }
}
