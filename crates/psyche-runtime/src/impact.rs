//! Read-only projection of affected orchestration work from owner-visible declared dependencies.
//!
//! Psyche owns declared orchestration dependencies (`GraphNode.dependencies`) and the demand for
//! rechecking downstream work. `OpenCoven/coven#1952` owns recorded source corrections,
//! privacy-scoped ancestry and authoritative current revisions. This consumer cannot infer a
//! recorded read from a declaration, cannot make a permission decision for a client, and never
//! certifies current verification. It adds no daemon route, persistence authority, wire kind,
//! worker admission, background job or schema migration.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::path::Path;

use psyche_core::contracts::graph::NodeState;
use psyche_core::contracts::{CanonicalDocument, GraphNode, RecordKind, SchemaKind};
use psyche_core::id::RecordId;
use psyche_store::{Store, StoreError};

/// Maximum number of distinct visible graph nodes accepted in one request.
pub const MAX_VISIBLE_NODES: usize = 128;

/// Maximum number of directed visible dependency edges (declared plus optional captured copies)
/// accepted in one request.
pub const MAX_EDGES: usize = 8_192;

/// Maximum number of stored transitions authenticated across all visible nodes in one request.
pub const MAX_TRANSITIONS: usize = 8_192;

/// Maximum traversal depth accepted in one request.
pub const MAX_DEPTH: u32 = 128;

/// Uniform scope statement emitted on every projection so callers never infer hidden nodes.
pub const VISIBLE_DECLARED_SCOPE: &str = "visible_declared_dependencies_only";

/// Exact owner-supplied bounds verified against stored canonical records before traversal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    /// Canonical task graph identifier (`grf_`).
    pub graph_id: RecordId,
    /// Expected `Graph.owner_principal_id` and `IdentitySnapshot.principal_id`.
    pub owner_principal_id: String,
    /// Expected `IdentitySnapshot.familiar_id` for every visible node.
    pub familiar_id: String,
    /// Expected `Graph.policy_revision`.
    pub policy_revision: String,
    /// Expected `Graph.version`.
    pub graph_version: u64,
    /// Expected `IdentitySnapshot.revision` for every visible node.
    pub familiar_revision: u64,
}

/// Optional owner-supplied captured-copy dependency edge (`upstream -> downstream`).
///
/// A captured copy is explicitly labeled in explanations and never upgrades a declared
/// dependency into proof of a recorded read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedEdge {
    /// Upstream visible node identifier (`nod_`).
    pub upstream: RecordId,
    /// Downstream visible node identifier (`nod_`).
    pub downstream: RecordId,
}

/// Complete bounded request for identifying downstream orchestration work to recheck.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// Exact graph, principal, familiar and revision bounds enforced before traversal.
    pub scope: Scope,
    /// Owner-visible canonical graph nodes (`nod_`). Nodes outside this set are never read.
    pub visible_nodes: Vec<RecordId>,
    /// Explicitly affected root nodes (`nod_`), each of which must belong to `visible_nodes`.
    pub affected_roots: Vec<RecordId>,
    /// Visible nodes with explicit recheck demand ordered ahead of historical dependents.
    pub requested_work: Vec<RecordId>,
    /// Optional owner-supplied captured-copy dependencies between visible nodes.
    pub captured_edges: Vec<CapturedEdge>,
    /// Inclusive hop bound (`1..=MAX_DEPTH`).
    pub max_depth: u32,
}

/// Priority tier for ordering affected downstream work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    /// Node currently holds a pending decision (`waiting_approval`, `awaiting_verification`,
    /// or `escalation_required`).
    PendingDecision,
    /// Node is explicitly named in `Request::requested_work` and is not a pending decision.
    RequestedWork,
    /// Other reachable downstream visible dependent.
    HistoricalDependent,
}

/// Provenance of one directed step in a shortest explanation path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeBasis {
    /// Edge declared in `GraphNode.dependencies`.
    Declared,
    /// Edge supplied explicitly by the owner as a captured copy.
    CapturedCopy,
}

/// One directed dependency hop from an upstream node to a downstream dependent.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Step {
    /// Upstream visible node (`nod_`).
    pub from: RecordId,
    /// Downstream visible node (`nod_`).
    pub to: RecordId,
    /// Whether the hop came from a canonical declaration or an owner-supplied captured copy.
    pub basis: EdgeBasis,
}

/// One reachable downstream visible node needing recheck.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AffectedNode {
    /// Canonical node identifier (`nod_`).
    pub node_id: RecordId,
    /// Effective node state from the latest authenticated transition or initial `GraphNode.state`.
    pub state: NodeState,
    /// Recheck priority tier.
    pub priority: Priority,
    /// Shortest hop distance from any affected root (`1..=max_depth`).
    pub distance: u32,
    /// Lexicographically smallest shortest explanation path from an affected root to `node_id`.
    pub shortest_path: Vec<Step>,
    /// All affected roots that reach `node_id` within `max_depth` through visible edges,
    /// in canonical ID order.
    pub contributing_roots: Vec<RecordId>,
}

/// Uniform coverage and non-certification statement carried by every projection.
///
/// The fields depend only on the caller's visible set and traversal bound. Restricted or hidden
/// nodes outside `visible_nodes` are never read and cannot alter any field here.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Coverage {
    /// Always [`VISIBLE_DECLARED_SCOPE`].
    pub scope: &'static str,
    /// True iff at least one visible edge from a node at `max_depth` leads to an unreached
    /// visible node.
    pub depth_limited: bool,
    /// Always true until `OpenCoven/coven#1952` supplies authoritative recorded ancestry and
    /// freshness guarantees.
    pub missing_capture_evidence: bool,
    /// Always false: a bounded visible projection never certifies current verification.
    pub certifies_current_verification: bool,
}

/// Deterministic, read-only projection of affected downstream work.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Projection {
    /// Graph identifier verified against the stored `Graph` record.
    pub graph_id: RecordId,
    /// Affected roots in canonical ID order.
    pub affected_roots: Vec<RecordId>,
    /// Reachable downstream visible dependents ordered by `(priority, distance, node_id)`.
    pub affected: Vec<AffectedNode>,
    /// Uniform non-certification and visibility coverage statement.
    pub coverage: Coverage,
}

/// Fail-closed refusals returned without mutating stored state.
///
/// Missing records and out-of-scope records both return [`Refusal::ScopeMismatch`] so callers
/// cannot distinguish absent paths from restricted paths.
#[derive(Debug)]
pub enum Refusal {
    /// Request shape, bounds, duplicates, record kinds, or edge budget failed validation.
    InvalidInput,
    /// Stored graph, node, or identity snapshot failed graph, principal, familiar, or revision
    /// scope verification, or was absent from the store.
    ScopeMismatch,
    /// Store does not exist, uses an unsupported schema version (`< 2`), exceeds transition
    /// history bounds, or holds an unrecognized transition state.
    HistoryUnavailable,
    /// Underlying SQLite or stored-record integrity failure.
    Store(StoreError),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput => f.write_str("invalid impact request or bound exceeded"),
            Self::ScopeMismatch => {
                f.write_str("graph, principal, familiar, or revision scope mismatch")
            }
            Self::HistoryUnavailable => {
                f.write_str("retained store history is unavailable or exceeds bounds")
            }
            Self::Store(error) => write!(f, "store read failed: {error}"),
        }
    }
}

impl std::error::Error for Refusal {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Store(error) => Some(error),
            Self::InvalidInput | Self::ScopeMismatch | Self::HistoryUnavailable => None,
        }
    }
}

impl From<StoreError> for Refusal {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

/// Inspect an existing durable store in one read-only snapshot without creating or migrating it.
pub fn inspect_affected(store_path: &Path, request: &Request) -> Result<Projection, Refusal> {
    validate_request_shape(request)?;
    let Some(result) = Store::inspect_existing(store_path, |store| {
        identify_affected_validated(store, request)
    })?
    else {
        return Err(Refusal::HistoryUnavailable);
    };
    result
}

/// Identify affected downstream orchestration work from an already-open store without writing.
pub fn identify_affected(store: &Store, request: &Request) -> Result<Projection, Refusal> {
    validate_request_shape(request)?;
    identify_affected_validated(store, request)
}

fn validate_request_shape(request: &Request) -> Result<(), Refusal> {
    let scope = &request.scope;
    if scope.graph_id.kind() != RecordKind::Graph
        || scope.owner_principal_id.is_empty()
        || scope.familiar_id.is_empty()
        || scope.policy_revision.is_empty()
        || scope.graph_version == 0
        || scope.familiar_revision == 0
    {
        return Err(Refusal::InvalidInput);
    }
    if request.max_depth == 0 || request.max_depth > MAX_DEPTH {
        return Err(Refusal::InvalidInput);
    }
    if request.visible_nodes.is_empty() || request.visible_nodes.len() > MAX_VISIBLE_NODES {
        return Err(Refusal::InvalidInput);
    }
    if request.affected_roots.is_empty() || request.affected_roots.len() > MAX_VISIBLE_NODES {
        return Err(Refusal::InvalidInput);
    }
    if request.requested_work.len() > MAX_VISIBLE_NODES {
        return Err(Refusal::InvalidInput);
    }

    let mut visible = BTreeSet::new();
    for id in &request.visible_nodes {
        if id.kind() != RecordKind::GraphNode || !visible.insert(id.as_str()) {
            return Err(Refusal::InvalidInput);
        }
    }

    let mut roots = BTreeSet::new();
    for id in &request.affected_roots {
        if id.kind() != RecordKind::GraphNode
            || !visible.contains(id.as_str())
            || !roots.insert(id.as_str())
        {
            return Err(Refusal::InvalidInput);
        }
    }

    let mut requested = BTreeSet::new();
    for id in &request.requested_work {
        if id.kind() != RecordKind::GraphNode
            || !visible.contains(id.as_str())
            || !requested.insert(id.as_str())
        {
            return Err(Refusal::InvalidInput);
        }
    }

    if request.captured_edges.len() > MAX_EDGES {
        return Err(Refusal::InvalidInput);
    }
    let mut captured_pairs = BTreeSet::new();
    for edge in &request.captured_edges {
        if edge.upstream.kind() != RecordKind::GraphNode
            || edge.downstream.kind() != RecordKind::GraphNode
            || !visible.contains(edge.upstream.as_str())
            || !visible.contains(edge.downstream.as_str())
            || !captured_pairs.insert((edge.upstream.as_str(), edge.downstream.as_str()))
        {
            return Err(Refusal::InvalidInput);
        }
    }

    Ok(())
}

fn identify_affected_validated(store: &Store, request: &Request) -> Result<Projection, Refusal> {
    if store.schema_version()? < 2 {
        return Err(Refusal::HistoryUnavailable);
    }

    let scope = &request.scope;
    let Some(CanonicalDocument::Graph(graph)) = store.load(SchemaKind::Graph, &scope.graph_id)?
    else {
        return Err(Refusal::ScopeMismatch);
    };
    if graph.owner_principal_id != scope.owner_principal_id
        || graph.policy_revision != scope.policy_revision
        || graph.version != scope.graph_version
    {
        return Err(Refusal::ScopeMismatch);
    }

    // Build canonical visible node order (BTreeMap keyed by RecordId string).
    let mut visible_ids: BTreeMap<String, RecordId> = BTreeMap::new();
    for id in &request.visible_nodes {
        visible_ids.insert(id.as_str().to_owned(), id.clone());
    }

    // Authenticate every visible node, its IdentitySnapshot, and its bounded transition history
    // BEFORE following any dependency edge. Never query any record outside `visible_nodes`.
    let mut loaded_nodes: BTreeMap<String, GraphNode> = BTreeMap::new();
    let mut effective_states: BTreeMap<String, NodeState> = BTreeMap::new();
    let mut total_transitions = 0usize;

    for (key, id) in &visible_ids {
        let Some(CanonicalDocument::GraphNode(node)) = store.load(SchemaKind::GraphNode, id)?
        else {
            return Err(Refusal::ScopeMismatch);
        };
        if node.graph_id != scope.graph_id {
            return Err(Refusal::ScopeMismatch);
        }

        let Some(CanonicalDocument::IdentitySnapshot(snapshot)) =
            store.load(SchemaKind::IdentitySnapshot, &node.familiar_snapshot_id)?
        else {
            return Err(Refusal::ScopeMismatch);
        };
        if snapshot.principal_id != scope.owner_principal_id
            || snapshot.familiar_id != scope.familiar_id
            || snapshot.revision != scope.familiar_revision
        {
            return Err(Refusal::ScopeMismatch);
        }

        let history = store.transitions(id)?;
        total_transitions = total_transitions
            .checked_add(history.len())
            .ok_or(Refusal::HistoryUnavailable)?;
        if total_transitions > MAX_TRANSITIONS {
            return Err(Refusal::HistoryUnavailable);
        }

        let state = if let Some(last) = history.last() {
            parse_node_state(&last.to_state).ok_or(Refusal::HistoryUnavailable)?
        } else {
            node.state
        };

        effective_states.insert(key.clone(), state);
        loaded_nodes.insert(key.clone(), node);
    }

    // Assemble visible directed edges (upstream -> downstream).
    // Dependencies pointing outside `visible_ids` are ignored identically whether absent or hidden.
    let mut outgoing_map: BTreeMap<String, BTreeMap<String, EdgeBasis>> = BTreeMap::new();
    let mut visible_edge_count = 0usize;

    for (downstream_key, node) in &loaded_nodes {
        for upstream_id in &node.dependencies {
            let upstream_key = upstream_id.as_str();
            if !visible_ids.contains_key(upstream_key) {
                continue;
            }
            visible_edge_count = visible_edge_count
                .checked_add(1)
                .ok_or(Refusal::InvalidInput)?;
            if visible_edge_count > MAX_EDGES {
                return Err(Refusal::InvalidInput);
            }
            outgoing_map
                .entry(upstream_key.to_owned())
                .or_default()
                .insert(downstream_key.clone(), EdgeBasis::Declared);
        }
    }

    for edge in &request.captured_edges {
        visible_edge_count = visible_edge_count
            .checked_add(1)
            .ok_or(Refusal::InvalidInput)?;
        if visible_edge_count > MAX_EDGES {
            return Err(Refusal::InvalidInput);
        }
        // Never overwrite an already-declared canonical dependency with a captured copy.
        outgoing_map
            .entry(edge.upstream.as_str().to_owned())
            .or_default()
            .entry(edge.downstream.as_str().to_owned())
            .or_insert(EdgeBasis::CapturedCopy);
    }

    let mut sorted_roots: Vec<RecordId> = request.affected_roots.clone();
    sorted_roots.sort_unstable_by(|a, b| a.as_str().cmp(b.as_str()));
    let root_keys: BTreeSet<String> = sorted_roots
        .iter()
        .map(|id| id.as_str().to_owned())
        .collect();
    let requested_keys: BTreeSet<String> = request
        .requested_work
        .iter()
        .map(|id| id.as_str().to_owned())
        .collect();

    // Per-root bounded BFS to collect every contributing root within `max_depth`.
    let mut contributing_by_node: BTreeMap<String, Vec<RecordId>> = BTreeMap::new();
    for root in &sorted_roots {
        let reachable = bounded_bfs_from(root.as_str(), request.max_depth, &outgoing_map);
        for (node_key, dist) in reachable {
            if dist >= 1 && !root_keys.contains(&node_key) {
                contributing_by_node
                    .entry(node_key)
                    .or_default()
                    .push(root.clone());
            }
        }
    }

    // Layered multi-source shortest-path DP for exact lexicographically smallest shortest path.
    // Path comparison key: (origin_root, [(to_id, basis), ...]) guarantees total determinism.
    #[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct PathKey {
        origin: String,
        hops: Vec<(String, EdgeBasis)>,
    }

    let mut best_dist: BTreeMap<String, u32> = BTreeMap::new();
    let mut best_key: BTreeMap<String, PathKey> = BTreeMap::new();
    let mut best_steps: BTreeMap<String, Vec<Step>> = BTreeMap::new();
    let mut frontier: Vec<String> = Vec::with_capacity(sorted_roots.len());

    for root in &sorted_roots {
        let key = root.as_str().to_owned();
        best_dist.insert(key.clone(), 0);
        best_key.insert(
            key.clone(),
            PathKey {
                origin: key.clone(),
                hops: Vec::new(),
            },
        );
        best_steps.insert(key.clone(), Vec::new());
        frontier.push(key);
    }

    for depth in 0..request.max_depth {
        let next_depth = depth + 1;
        let mut next_frontier_set = BTreeSet::new();
        for u in &frontier {
            let Some(u_key) = best_key.get(u).cloned() else {
                continue;
            };
            let Some(u_steps) = best_steps.get(u).cloned() else {
                continue;
            };
            let Some(u_id) = visible_ids.get(u) else {
                continue;
            };
            let Some(neighbors) = outgoing_map.get(u) else {
                continue;
            };
            for (v, &basis) in neighbors {
                if let Some(&existing) = best_dist.get(v)
                    && existing < next_depth
                {
                    continue;
                }
                let Some(v_id) = visible_ids.get(v) else {
                    continue;
                };
                let mut candidate_key = u_key.clone();
                candidate_key.hops.push((v.clone(), basis));
                let should_update = match best_key.get(v) {
                    None => true,
                    Some(current) => candidate_key < *current,
                };
                if should_update {
                    let mut candidate_steps = u_steps.clone();
                    candidate_steps.push(Step {
                        from: u_id.clone(),
                        to: v_id.clone(),
                        basis,
                    });
                    best_dist.insert(v.clone(), next_depth);
                    best_key.insert(v.clone(), candidate_key);
                    best_steps.insert(v.clone(), candidate_steps);
                }
                next_frontier_set.insert(v.clone());
            }
        }
        frontier = next_frontier_set.into_iter().collect();
        if frontier.is_empty() {
            break;
        }
    }

    // Check whether any visible edge from the final frontier at `max_depth` leads to an
    // unreached visible node.
    let mut depth_limited = false;
    for u in &frontier {
        if best_dist.get(u) == Some(&request.max_depth)
            && let Some(neighbors) = outgoing_map.get(u)
            && neighbors.keys().any(|v| !best_dist.contains_key(v))
        {
            depth_limited = true;
            break;
        }
    }

    let mut affected = Vec::new();
    for (node_key, &distance) in &best_dist {
        if distance == 0 || root_keys.contains(node_key) {
            continue;
        }
        let Some(node_id) = visible_ids.get(node_key).cloned() else {
            continue;
        };
        let Some(&state) = effective_states.get(node_key) else {
            continue;
        };
        let Some(shortest_path) = best_steps.get(node_key).cloned() else {
            continue;
        };
        let contributing_roots = contributing_by_node.remove(node_key).unwrap_or_default();
        let priority = classify_priority(state, requested_keys.contains(node_key));
        affected.push(AffectedNode {
            node_id,
            state,
            priority,
            distance,
            shortest_path,
            contributing_roots,
        });
    }

    affected.sort_unstable_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then_with(|| a.distance.cmp(&b.distance))
            .then_with(|| a.node_id.as_str().cmp(b.node_id.as_str()))
    });

    Ok(Projection {
        graph_id: scope.graph_id.clone(),
        affected_roots: sorted_roots,
        affected,
        coverage: Coverage {
            scope: VISIBLE_DECLARED_SCOPE,
            depth_limited,
            missing_capture_evidence: true,
            certifies_current_verification: false,
        },
    })
}

fn bounded_bfs_from(
    root: &str,
    max_depth: u32,
    outgoing: &BTreeMap<String, BTreeMap<String, EdgeBasis>>,
) -> BTreeMap<String, u32> {
    let mut distances = BTreeMap::new();
    let mut queue = VecDeque::new();
    distances.insert(root.to_owned(), 0);
    queue.push_back(root.to_owned());

    while let Some(current) = queue.pop_front() {
        let Some(&dist) = distances.get(&current) else {
            continue;
        };
        if dist >= max_depth {
            continue;
        }
        if let Some(neighbors) = outgoing.get(&current) {
            for next in neighbors.keys() {
                if !distances.contains_key(next) {
                    distances.insert(next.clone(), dist + 1);
                    queue.push_back(next.clone());
                }
            }
        }
    }

    distances
}

fn classify_priority(state: NodeState, is_requested: bool) -> Priority {
    if matches!(
        state,
        NodeState::WaitingApproval
            | NodeState::AwaitingVerification
            | NodeState::EscalationRequired
    ) {
        Priority::PendingDecision
    } else if is_requested {
        Priority::RequestedWork
    } else {
        Priority::HistoricalDependent
    }
}

fn parse_node_state(raw: &str) -> Option<NodeState> {
    serde_json::from_value(serde_json::Value::String(raw.to_owned())).ok()
}
