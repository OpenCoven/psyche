//! Recheck demand over declared Psyche dependencies only.
//!
//! This reads an owner-selected, already authorized manifest, never a client query.
//! The producer must pin visibility and current revisions before issuing the manifest.
//! No dependency outside it is loaded. No result implies a complete source graph,
//! ongoing freshness, an execution grant, or an observed regression.
use psyche_core::{
    contracts::{CanonicalDocument, SchemaKind, graph::NodeState},
    digest::{Sha256Digest, digest},
    id::RecordId,
};
use psyche_store::Store;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

// Charge each visible document its worst-case canonical size independently of
// hidden dependencies. This bounds work without a size oracle for those links.
const NODE_LIMIT: usize = 128 * 1024 * 1024 / psyche_core::contracts::MAX_DOCUMENT_BYTES;
const EDGE_LIMIT: usize = 8192;

/// A version in the trusted manifest. Only the owner can select visible records.
#[derive(Clone, Debug)]
pub struct Revision {
    /// Canonical identity.
    pub id: RecordId,
    /// Required version, never a lower bound.
    pub version: u64,
}

/// Current authorized graph projection. Restrict every node to one exact familiar.
pub struct Manifest<'a> {
    /// The selected graph.
    pub graph: Revision,
    /// Accountable principal.
    pub principal: &'a str,
    /// Policy at selection.
    pub policy: &'a str,
    /// Exact identity snapshot.
    pub familiar: &'a RecordId,
    /// Only these revisions may be read.
    pub visible: &'a [Revision],
    /// Explicitly visible (dependency, dependent) relationships. An empty
    /// selection follows no edges, even when both endpoints are readable.
    pub links: &'a [(RecordId, RecordId)],
}

/// Why the item appears in the recheck list. Ordering is intentional.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    /// A currently waiting decision.
    Decision,
    /// Explicit demand from the owner.
    Requested,
    /// Historical dependency only. Do not automatically regenerate it.
    Inspect,
}

/// A known affected node with a shortest deterministic explanation.
#[derive(Debug, PartialEq, Eq)]
pub struct Affected {
    /// Affected work.
    pub node: RecordId,
    /// One preceding visible declared dependency, absent for a corrected root.
    pub via: Option<RecordId>,
    /// Demand priority. This never authorizes execution.
    pub priority: Priority,
}

/// Total or partial traversal of the visible declarations. Recorded reads and
/// inferred edges are always outside the coverage of this result.
#[derive(Debug, PartialEq, Eq)]
pub struct Impact {
    /// Priority order with canonical ID as the tie breaker.
    pub affected: Vec<Affected>,
    /// At least one visible branch exceeded the requested depth.
    pub depth_limited: bool,
}

/// No partial output on stale, unauthorized, malformed or excessive input.
#[derive(Debug, PartialEq, Eq)]
pub struct Unavailable;

/// Resolve only the named canonical records. The caller can page the immutable
/// result with slice::chunks without reopening a different revision between pages.
pub fn declared_impact(
    store: &Store,
    view: &Manifest<'_>,
    corrected: &[RecordId],
    requested: &[RecordId],
    max_depth: u16,
) -> Result<Impact, Unavailable> {
    if view.visible.len() > NODE_LIMIT
        || view.links.len() > EDGE_LIMIT
        || corrected.is_empty()
        || corrected.len() > NODE_LIMIT
        || requested.len() > NODE_LIMIT
    {
        return Err(Unavailable);
    }
    let Some(CanonicalDocument::Graph(graph)) = store
        .load(SchemaKind::Graph, &view.graph.id)
        .map_err(|_| Unavailable)?
    else {
        return Err(Unavailable);
    };
    if graph.owner_principal_id != view.principal
        || graph.version != view.graph.version
        || graph.policy_revision != view.policy
    {
        return Err(Unavailable);
    }
    let permitted: BTreeSet<_> = view.visible.iter().map(|p| p.id.as_str()).collect();
    if permitted.len() != view.visible.len() {
        return Err(Unavailable);
    }
    let mut required = BTreeMap::<&str, BTreeSet<&str>>::new();
    let mut children = BTreeMap::<&str, BTreeSet<&str>>::new();
    for (from, to) in view.links {
        let (source, target) = (from.as_str(), to.as_str());
        if !permitted.contains(source)
            || !permitted.contains(target)
            || !required.entry(target).or_default().insert(source)
        {
            return Err(Unavailable);
        }
        children.entry(source).or_default().insert(target);
    }
    // Retain only projected state. Drop each decoded record before reading
    // the next, even for a node with many duplicate or hidden dependencies.
    let mut nodes = BTreeMap::new();
    for pin in view.visible {
        let Some(CanonicalDocument::GraphNode(node)) = store
            .load(SchemaKind::GraphNode, &pin.id)
            .map_err(|_| Unavailable)?
        else {
            return Err(Unavailable);
        };
        if node.graph_id != graph.graph_id
            || &node.familiar_snapshot_id != view.familiar
            || node.version != pin.version
        {
            return Err(Unavailable);
        }
        if let Some(mut expected) = required.remove(pin.id.as_str()) {
            for dep in &node.dependencies {
                expected.remove(dep.as_str());
            }
            if !expected.is_empty() {
                return Err(Unavailable);
            }
        }
        nodes.insert(pin.id.as_str(), (node.node_id, node.state));
    }
    let roots: BTreeSet<_> = corrected.iter().map(RecordId::as_str).collect();
    let demand: BTreeSet<_> = requested.iter().map(RecordId::as_str).collect();
    if roots.union(&demand).any(|id| !nodes.contains_key(id)) {
        return Err(Unavailable);
    }
    let mut queue = VecDeque::new();
    let mut seen = BTreeSet::new();
    for id in roots {
        seen.insert(id);
        queue.push_back((id, None, 0u16));
    }
    let mut affected = Vec::new();
    let mut depth_limited = false;
    while let Some((id, via, depth)) = queue.pop_front() {
        let (node_id, state) = &nodes[id];
        let priority = if *state == NodeState::WaitingApproval {
            Priority::Decision
        } else if demand.contains(id) {
            Priority::Requested
        } else {
            Priority::Inspect
        };
        affected.push(Affected {
            node: node_id.clone(),
            via,
            priority,
        });
        if let Some(next) = children.get(id) {
            for &child in next {
                if seen.contains(child) {
                    continue;
                }
                if depth == max_depth {
                    depth_limited = true;
                    continue;
                }
                seen.insert(child);
                queue.push_back((child, Some(node_id.clone()), depth + 1));
            }
        }
    }
    affected.sort_by(|a, b| (a.priority, a.node.as_str()).cmp(&(b.priority, b.node.as_str())));
    Ok(Impact {
        affected,
        depth_limited,
    })
}

/// An owner-authorized input association for one corrected source revision.
/// Only a trusted capture owner can attest that this evidence represents an
/// input read. Equality of file contents alone cannot establish that relation.
pub struct InputPin<'a> {
    /// Exact retained evidence selected by the capture owner.
    pub evidence: &'a RecordId,
    /// Commitment to the complete canonical evidence including its producer.
    pub record: &'a Sha256Digest,
    /// Attempt which consumed the corrected input.
    pub attempt: &'a RecordId,
    /// Visible consuming node.
    pub node: &'a RecordId,
}

/// Join an authorized capture to its immutable evidence and the original
/// snapshot bytes. The caller must use the returned ID within the same view.
/// This operation cannot discover unrecorded reads or search by content.
pub fn captured_root(
    store: &Store,
    view: &Manifest<'_>,
    pin: &InputPin<'_>,
    original: &[u8],
) -> Result<RecordId, Unavailable> {
    if original.len() > psyche_core::contracts::MAX_DOCUMENT_BYTES {
        return Err(Unavailable);
    }
    // Validate the projection and root before accessing its pinned evidence.
    declared_impact(store, view, std::slice::from_ref(pin.node), &[], 0)?;
    let Some(CanonicalDocument::Evidence(e)) = store
        .load(SchemaKind::Evidence, pin.evidence)
        .map_err(|_| Unavailable)?
    else {
        return Err(Unavailable);
    };
    if &e.attempt_id != pin.attempt
        || &e.node_id != pin.node
        || e.size != original.len() as u64
        || e.content_digest != Sha256Digest::from_raw_bytes(original)
        || &digest(&e).map_err(|_| Unavailable)? != pin.record
    {
        return Err(Unavailable);
    }
    Ok(e.node_id)
}

impl std::fmt::Debug for Manifest<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Manifest").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for InputPin<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InputPin").finish_non_exhaustive()
    }
}
