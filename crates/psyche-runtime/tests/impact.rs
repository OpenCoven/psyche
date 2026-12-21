//! Integration, privacy, boundary, restart, and independent ground-truth tests for
//! `psyche_runtime::impact` (#173).
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use psyche_core::contracts::graph::{GraphState, NodeState};
use psyche_core::contracts::identity::IdentityProvenance;
use psyche_core::contracts::{
    CanonicalDocument, Graph, GraphNode, IdentitySnapshot, RecordKind, SchemaKind, SchemaVersion,
};
use psyche_core::digest::Sha256Digest;
use psyche_core::id::RecordId;
use psyche_runtime::impact::{
    CapturedEdge, EdgeBasis, MAX_DEPTH, MAX_EDGES, MAX_VISIBLE_NODES, Priority, Refusal, Request,
    Scope, VISIBLE_DECLARED_SCOPE, identify_affected, inspect_affected,
};
use psyche_store::{Store, Transition};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use time::OffsetDateTime;

fn ulid_id(kind: RecordKind, index: u32) -> RecordId {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut chars = [b'0'; 26];
    let mut n = index as u64 + 1;
    for pos in (0..26).rev() {
        chars[pos] = ALPHABET[(n & 31) as usize];
        n >>= 5;
    }
    let suffix = std::str::from_utf8(&chars).unwrap();
    RecordId::parse(kind, &format!("{}{}", kind.prefix(), suffix)).unwrap()
}

fn fixed_digest(byte: u8) -> Sha256Digest {
    let hex = format!("{:02x}", byte).repeat(32);
    Sha256Digest::parse(&format!("sha256:{hex}")).unwrap()
}

fn make_snapshot(
    snapshot_id: RecordId,
    principal_id: &str,
    familiar_id: &str,
    revision: u64,
) -> IdentitySnapshot {
    IdentitySnapshot {
        schema_version: SchemaVersion::parse("psyche.identity_snapshot.v1").unwrap(),
        snapshot_id,
        familiar_id: familiar_id.to_owned(),
        principal_id: principal_id.to_owned(),
        revision,
        declaration_digest: fixed_digest(1),
        identity_file_digest: fixed_digest(2),
        identity_digest: fixed_digest(3),
        soul_digest: fixed_digest(4),
        role_skill_digest: fixed_digest(5),
        provenance: IdentityProvenance {
            familiar_home_id: "home_primary".to_owned(),
            resolver_version: "1".to_owned(),
        },
        resolved_at: OffsetDateTime::UNIX_EPOCH,
    }
}

fn make_graph(
    graph_id: RecordId,
    root_intent_id: RecordId,
    owner_principal_id: &str,
    policy_revision: &str,
    version: u64,
) -> Graph {
    Graph {
        schema_version: SchemaVersion::parse("psyche.graph.v1").unwrap(),
        graph_id,
        root_intent_id,
        owner_principal_id: owner_principal_id.to_owned(),
        policy_revision: policy_revision.to_owned(),
        state: GraphState::Running,
        version,
    }
}

fn make_node(
    node_id: RecordId,
    graph_id: RecordId,
    familiar_snapshot_id: RecordId,
    dependencies: Vec<RecordId>,
    state: NodeState,
) -> GraphNode {
    GraphNode {
        schema_version: SchemaVersion::parse("psyche.graph_node.v1").unwrap(),
        node_id,
        graph_id,
        familiar_snapshot_id,
        dependencies,
        delegation_id: None,
        budget_id: ulid_id(RecordKind::Budget, 1),
        required_evidence: vec!["digest".to_owned()],
        state,
        version: 1,
    }
}

fn private_store_path(dir: &TempDir, name: &str) -> PathBuf {
    let data = dir.path().join("data");
    psyche_store::prepare_data_dir(&data).unwrap();
    data.join(name)
}

fn sha256_file(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap();
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn base_scope(graph_id: RecordId) -> Scope {
    Scope {
        graph_id,
        owner_principal_id: "principal_owner_a".to_owned(),
        familiar_id: "familiar_a".to_owned(),
        policy_revision: "policy_rev_1".to_owned(),
        graph_version: 1,
        familiar_revision: 1,
    }
}

struct OracleEntry {
    node_id: String,
    priority: Priority,
    distance: u32,
    path: Vec<String>,
    contributing_roots: Vec<String>,
}

/// Independent Floyd-Warshall / all-pairs ground-truth oracle sharing zero code with `impact.rs`.
fn independent_all_pairs_oracle(
    visible_nodes: &[RecordId],
    declared_deps: &BTreeMap<String, Vec<String>>,
    captured_edges: &[CapturedEdge],
    roots: &[RecordId],
    requested: &BTreeSet<String>,
    states: &BTreeMap<String, NodeState>,
    max_depth: u32,
) -> (Vec<OracleEntry>, bool) {
    let mut nodes: Vec<String> = visible_nodes
        .iter()
        .map(|id| id.as_str().to_owned())
        .collect();
    nodes.sort();
    let n = nodes.len();
    let idx: BTreeMap<String, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, id)| (id.clone(), i))
        .collect();

    const INF: u32 = u32::MAX / 4;
    let mut dist = vec![vec![INF; n]; n];
    let mut adj = vec![vec![false; n]; n];
    for (i, row) in dist.iter_mut().enumerate() {
        row[i] = 0;
    }

    for (downstream, upstreams) in declared_deps {
        if let Some(&v) = idx.get(downstream) {
            for upstream in upstreams {
                if let Some(&u) = idx.get(upstream) {
                    adj[u][v] = true;
                    if u != v {
                        dist[u][v] = 1;
                    }
                }
            }
        }
    }
    for edge in captured_edges {
        if let (Some(&u), Some(&v)) = (
            idx.get(edge.upstream.as_str()),
            idx.get(edge.downstream.as_str()),
        ) {
            adj[u][v] = true;
            if u != v {
                dist[u][v] = 1;
            }
        }
    }

    for k in 0..n {
        for i in 0..n {
            if dist[i][k] == INF {
                continue;
            }
            for j in 0..n {
                if dist[k][j] == INF {
                    continue;
                }
                let cand = dist[i][k] + dist[k][j];
                if cand < dist[i][j] {
                    dist[i][j] = cand;
                }
            }
        }
    }

    let mut root_indices: Vec<usize> = roots.iter().map(|r| idx[r.as_str()]).collect();
    root_indices.sort_unstable();
    let root_set: BTreeSet<usize> = root_indices.iter().copied().collect();

    let mut min_dist = vec![INF; n];
    for (i, slot) in min_dist.iter_mut().enumerate() {
        for &r in &root_indices {
            if dist[r][i] < *slot {
                *slot = dist[r][i];
            }
        }
    }

    let mut depth_limited = false;
    for (u, &u_dist) in min_dist.iter().enumerate() {
        if u_dist == max_depth {
            for (v, &v_dist) in min_dist.iter().enumerate() {
                if adj[u][v] && v_dist > max_depth {
                    depth_limited = true;
                }
            }
        }
    }

    let mut expected = Vec::new();
    for v in 0..n {
        if root_set.contains(&v) || min_dist[v] == 0 || min_dist[v] > max_depth {
            continue;
        }
        let d = min_dist[v];
        let contributing: Vec<String> = root_indices
            .iter()
            .filter(|&&r| dist[r][v] >= 1 && dist[r][v] <= max_depth)
            .map(|&r| nodes[r].clone())
            .collect();

        // Reconstruct lexicographically smallest node sequence of length d from any root.
        let best_root = root_indices
            .iter()
            .copied()
            .find(|&r| dist[r][v] == d)
            .unwrap();
        let mut path = vec![nodes[best_root].clone()];
        let mut cur = best_root;
        for rem in (1..=d).rev() {
            let next = (0..n)
                .find(|&cand| adj[cur][cand] && dist[cand][v] == rem - 1)
                .unwrap();
            path.push(nodes[next].clone());
            cur = next;
        }

        let state = states[&nodes[v]];
        let priority = if matches!(
            state,
            NodeState::WaitingApproval
                | NodeState::AwaitingVerification
                | NodeState::EscalationRequired
        ) {
            Priority::PendingDecision
        } else if requested.contains(&nodes[v]) {
            Priority::RequestedWork
        } else {
            Priority::HistoricalDependent
        };

        expected.push(OracleEntry {
            node_id: nodes[v].clone(),
            priority,
            distance: d,
            path,
            contributing_roots: contributing,
        });
    }

    expected.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then_with(|| a.distance.cmp(&b.distance))
            .then_with(|| a.node_id.cmp(&b.node_id))
    });
    (expected, depth_limited)
}

#[test]
fn restricted_hidden_intermediates_and_absent_paths_are_indistinguishable_after_reopen() {
    let dir_hidden = TempDir::new().unwrap();
    let dir_absent = TempDir::new().unwrap();
    let path_hidden = private_store_path(&dir_hidden, "store.sqlite3");
    let path_absent = private_store_path(&dir_absent, "store.sqlite3");

    let graph_id = ulid_id(RecordKind::Graph, 1);
    let intent_id = ulid_id(RecordKind::Intent, 1);
    let snap_visible = ulid_id(RecordKind::IdentitySnapshot, 1);
    let snap_restricted = ulid_id(RecordKind::IdentitySnapshot, 2);

    let root_a = ulid_id(RecordKind::GraphNode, 1);
    let hidden_b = ulid_id(RecordKind::GraphNode, 2);
    let visible_c = ulid_id(RecordKind::GraphNode, 3);
    let visible_d = ulid_id(RecordKind::GraphNode, 4);

    // Store 1: hidden_b EXISTS in SQLite under another familiar (restricted) and bridges A -> B -> C.
    {
        let mut store = Store::open(&path_hidden).unwrap();
        store
            .insert(&CanonicalDocument::IdentitySnapshot(make_snapshot(
                snap_visible.clone(),
                "principal_owner_a",
                "familiar_a",
                1,
            )))
            .unwrap();
        store
            .insert(&CanonicalDocument::IdentitySnapshot(make_snapshot(
                snap_restricted.clone(),
                "principal_owner_a",
                "familiar_other_private",
                1,
            )))
            .unwrap();
        store
            .insert(&CanonicalDocument::Graph(make_graph(
                graph_id.clone(),
                intent_id.clone(),
                "principal_owner_a",
                "policy_rev_1",
                1,
            )))
            .unwrap();
        store
            .insert(&CanonicalDocument::GraphNode(make_node(
                root_a.clone(),
                graph_id.clone(),
                snap_visible.clone(),
                vec![],
                NodeState::Verified,
            )))
            .unwrap();
        store
            .insert(&CanonicalDocument::GraphNode(make_node(
                hidden_b.clone(),
                graph_id.clone(),
                snap_restricted,
                vec![root_a.clone()],
                NodeState::Verified,
            )))
            .unwrap();
        store
            .insert(&CanonicalDocument::GraphNode(make_node(
                visible_c.clone(),
                graph_id.clone(),
                snap_visible.clone(),
                vec![hidden_b.clone()],
                NodeState::WaitingApproval,
            )))
            .unwrap();
        store
            .insert(&CanonicalDocument::GraphNode(make_node(
                visible_d.clone(),
                graph_id.clone(),
                snap_visible.clone(),
                vec![root_a.clone()],
                NodeState::Verified,
            )))
            .unwrap();
        store.checkpoint().unwrap();
    }

    // Store 2: hidden_b DOES NOT EXIST at all in SQLite; visible_c still cites hidden_b.
    {
        let mut store = Store::open(&path_absent).unwrap();
        store
            .insert(&CanonicalDocument::IdentitySnapshot(make_snapshot(
                snap_visible.clone(),
                "principal_owner_a",
                "familiar_a",
                1,
            )))
            .unwrap();
        store
            .insert(&CanonicalDocument::Graph(make_graph(
                graph_id.clone(),
                intent_id,
                "principal_owner_a",
                "policy_rev_1",
                1,
            )))
            .unwrap();
        store
            .insert(&CanonicalDocument::GraphNode(make_node(
                root_a.clone(),
                graph_id.clone(),
                snap_visible.clone(),
                vec![],
                NodeState::Verified,
            )))
            .unwrap();
        store
            .insert(&CanonicalDocument::GraphNode(make_node(
                visible_c.clone(),
                graph_id.clone(),
                snap_visible.clone(),
                vec![hidden_b.clone()],
                NodeState::WaitingApproval,
            )))
            .unwrap();
        store
            .insert(&CanonicalDocument::GraphNode(make_node(
                visible_d.clone(),
                graph_id.clone(),
                snap_visible,
                vec![root_a.clone()],
                NodeState::Verified,
            )))
            .unwrap();
        store.checkpoint().unwrap();
    }

    let hash_hidden_before = sha256_file(&path_hidden);
    let hash_absent_before = sha256_file(&path_absent);

    // 1. Positive projection over the caller's visible set [A, C, D] must be identical.
    let request = Request {
        scope: base_scope(graph_id.clone()),
        visible_nodes: vec![root_a.clone(), visible_c.clone(), visible_d.clone()],
        affected_roots: vec![root_a.clone()],
        requested_work: vec![],
        captured_edges: vec![],
        max_depth: 8,
    };
    let proj_hidden = inspect_affected(&path_hidden, &request).unwrap();
    let proj_absent = inspect_affected(&path_absent, &request).unwrap();
    assert_eq!(proj_hidden, proj_absent);
    assert_eq!(
        serde_json::to_string(&proj_hidden).unwrap(),
        serde_json::to_string(&proj_absent).unwrap()
    );
    assert_eq!(proj_hidden.affected.len(), 1);
    assert_eq!(proj_hidden.affected[0].node_id, visible_d);
    assert_eq!(proj_hidden.coverage.scope, VISIBLE_DECLARED_SCOPE);
    assert!(!proj_hidden.coverage.depth_limited);
    assert!(proj_hidden.coverage.missing_capture_evidence);
    assert!(!proj_hidden.coverage.certifies_current_verification);

    // 2. Probing hidden_b directly inside `visible_nodes` must yield the exact same refusal
    //    (ScopeMismatch) whether hidden_b is restricted or absent.
    let probe = Request {
        scope: base_scope(graph_id),
        visible_nodes: vec![root_a.clone(), hidden_b, visible_c, visible_d],
        affected_roots: vec![root_a],
        requested_work: vec![],
        captured_edges: vec![],
        max_depth: 8,
    };
    let err_hidden = inspect_affected(&path_hidden, &probe).unwrap_err();
    let err_absent = inspect_affected(&path_absent, &probe).unwrap_err();
    assert!(matches!(err_hidden, Refusal::ScopeMismatch));
    assert!(matches!(err_absent, Refusal::ScopeMismatch));
    assert_eq!(err_hidden.to_string(), err_absent.to_string());

    // 3. Stored SQLite database files are byte-for-byte unchanged.
    assert_eq!(sha256_file(&path_hidden), hash_hidden_before);
    assert_eq!(sha256_file(&path_absent), hash_absent_before);
}

#[test]
fn scope_mismatches_reject_before_traversal_for_graph_principal_familiar_and_revisions() {
    let dir = TempDir::new().unwrap();
    let path = private_store_path(&dir, "store.sqlite3");

    let graph_a = ulid_id(RecordKind::Graph, 1);
    let graph_b = ulid_id(RecordKind::Graph, 2);
    let intent_id = ulid_id(RecordKind::Intent, 1);
    let snap_a = ulid_id(RecordKind::IdentitySnapshot, 1);
    let snap_wrong_principal = ulid_id(RecordKind::IdentitySnapshot, 2);
    let snap_wrong_familiar = ulid_id(RecordKind::IdentitySnapshot, 3);
    let snap_wrong_revision = ulid_id(RecordKind::IdentitySnapshot, 4);

    let root = ulid_id(RecordKind::GraphNode, 1);
    let good_dep = ulid_id(RecordKind::GraphNode, 2);
    let other_graph_node = ulid_id(RecordKind::GraphNode, 3);
    let wrong_principal_node = ulid_id(RecordKind::GraphNode, 4);
    let wrong_familiar_node = ulid_id(RecordKind::GraphNode, 5);
    let wrong_revision_node = ulid_id(RecordKind::GraphNode, 6);

    {
        let mut store = Store::open(&path).unwrap();
        for snap in [
            make_snapshot(snap_a.clone(), "principal_owner_a", "familiar_a", 1),
            make_snapshot(
                snap_wrong_principal.clone(),
                "principal_owner_b",
                "familiar_a",
                1,
            ),
            make_snapshot(
                snap_wrong_familiar.clone(),
                "principal_owner_a",
                "familiar_b",
                1,
            ),
            make_snapshot(
                snap_wrong_revision.clone(),
                "principal_owner_a",
                "familiar_a",
                2,
            ),
        ] {
            store
                .insert(&CanonicalDocument::IdentitySnapshot(snap))
                .unwrap();
        }
        store
            .insert(&CanonicalDocument::Graph(make_graph(
                graph_a.clone(),
                intent_id.clone(),
                "principal_owner_a",
                "policy_rev_1",
                1,
            )))
            .unwrap();
        store
            .insert(&CanonicalDocument::Graph(make_graph(
                graph_b.clone(),
                intent_id,
                "principal_owner_a",
                "policy_rev_1",
                1,
            )))
            .unwrap();
        for node in [
            make_node(
                root.clone(),
                graph_a.clone(),
                snap_a.clone(),
                vec![],
                NodeState::Verified,
            ),
            make_node(
                good_dep.clone(),
                graph_a.clone(),
                snap_a.clone(),
                vec![root.clone()],
                NodeState::Verified,
            ),
            make_node(
                other_graph_node.clone(),
                graph_b,
                snap_a,
                vec![root.clone()],
                NodeState::Verified,
            ),
            make_node(
                wrong_principal_node.clone(),
                graph_a.clone(),
                snap_wrong_principal,
                vec![root.clone()],
                NodeState::Verified,
            ),
            make_node(
                wrong_familiar_node.clone(),
                graph_a.clone(),
                snap_wrong_familiar,
                vec![root.clone()],
                NodeState::Verified,
            ),
            make_node(
                wrong_revision_node.clone(),
                graph_a.clone(),
                snap_wrong_revision,
                vec![root.clone()],
                NodeState::Verified,
            ),
        ] {
            store.insert(&CanonicalDocument::GraphNode(node)).unwrap();
        }
    }

    let mut bad_scopes = Vec::new();
    // Mismatched graph owner_principal_id
    let mut s = base_scope(graph_a.clone());
    s.owner_principal_id = "principal_wrong".to_owned();
    bad_scopes.push(s);
    // Mismatched graph policy_revision
    let mut s = base_scope(graph_a.clone());
    s.policy_revision = "policy_rev_999".to_owned();
    bad_scopes.push(s);
    // Mismatched graph version
    let mut s = base_scope(graph_a.clone());
    s.graph_version = 2;
    bad_scopes.push(s);
    // Mismatched familiar_id
    let mut s = base_scope(graph_a.clone());
    s.familiar_id = "familiar_wrong".to_owned();
    bad_scopes.push(s);
    // Mismatched familiar_revision
    let mut s = base_scope(graph_a.clone());
    s.familiar_revision = 9;
    bad_scopes.push(s);
    // Missing graph_id
    bad_scopes.push(base_scope(ulid_id(RecordKind::Graph, 999)));

    for scope in bad_scopes {
        let req = Request {
            scope,
            visible_nodes: vec![root.clone(), good_dep.clone()],
            affected_roots: vec![root.clone()],
            requested_work: vec![],
            captured_edges: vec![],
            max_depth: 4,
        };
        assert!(matches!(
            inspect_affected(&path, &req),
            Err(Refusal::ScopeMismatch)
        ));
    }

    // Any visible node violating graph, principal, familiar, or revision bounds refuses the whole request.
    for bad_node in [
        other_graph_node,
        wrong_principal_node,
        wrong_familiar_node,
        wrong_revision_node,
    ] {
        let req = Request {
            scope: base_scope(graph_a.clone()),
            visible_nodes: vec![root.clone(), good_dep.clone(), bad_node],
            affected_roots: vec![root.clone()],
            requested_work: vec![],
            captured_edges: vec![],
            max_depth: 4,
        };
        assert!(matches!(
            inspect_affected(&path, &req),
            Err(Refusal::ScopeMismatch)
        ));
    }
}

#[test]
fn six_item_fixture_cycles_shared_descendants_priority_and_captured_copy_distinction() {
    let dir = TempDir::new().unwrap();
    let path = private_store_path(&dir, "store.sqlite3");

    let graph_id = ulid_id(RecordKind::Graph, 1);
    let intent_id = ulid_id(RecordKind::Intent, 1);
    let snap_id = ulid_id(RecordKind::IdentitySnapshot, 1);

    // Six visible items:
    // n1 (root) -> n2 (historical), n1 -> n3 (cycle with n4), n2 & n3 -> n4 (shared descendant, requested),
    // n4 -> n5 (pending decision via transition to waiting_approval),
    // n6 (unrelated by declaration, reached only via explicit owner-supplied captured copy n2 -> n6).
    let n1 = ulid_id(RecordKind::GraphNode, 1);
    let n2 = ulid_id(RecordKind::GraphNode, 2);
    let n3 = ulid_id(RecordKind::GraphNode, 3);
    let n4 = ulid_id(RecordKind::GraphNode, 4);
    let n5 = ulid_id(RecordKind::GraphNode, 5);
    let n6 = ulid_id(RecordKind::GraphNode, 6);

    {
        let mut store = Store::open(&path).unwrap();
        store
            .insert(&CanonicalDocument::IdentitySnapshot(make_snapshot(
                snap_id.clone(),
                "principal_owner_a",
                "familiar_a",
                1,
            )))
            .unwrap();
        store
            .insert(&CanonicalDocument::Graph(make_graph(
                graph_id.clone(),
                intent_id,
                "principal_owner_a",
                "policy_rev_1",
                1,
            )))
            .unwrap();
        for node in [
            make_node(
                n1.clone(),
                graph_id.clone(),
                snap_id.clone(),
                vec![],
                NodeState::Verified,
            ),
            make_node(
                n2.clone(),
                graph_id.clone(),
                snap_id.clone(),
                vec![n1.clone()],
                NodeState::Proposed,
            ),
            make_node(
                n3.clone(),
                graph_id.clone(),
                snap_id.clone(),
                vec![n1.clone(), n4.clone()], // cycle n3 <-> n4
                NodeState::Verified,
            ),
            make_node(
                n4.clone(),
                graph_id.clone(),
                snap_id.clone(),
                vec![n2.clone(), n3.clone()], // shared descendant of n2 and n3
                NodeState::Verified,
            ),
            make_node(
                n5.clone(),
                graph_id.clone(),
                snap_id.clone(),
                vec![n4.clone()],
                NodeState::WaitingApproval,
            ),
            make_node(
                n6.clone(),
                graph_id.clone(),
                snap_id,
                vec![], // no declared dependency
                NodeState::Verified,
            ),
        ] {
            store.insert(&CanonicalDocument::GraphNode(node)).unwrap();
        }

        // Advance n2 via canonical transitions (`proposed -> admitted -> ready`) so effective
        // state from authenticated transitions supersedes initial `GraphNode.state`.
        for (ver, from, to) in [
            (1, None, "proposed"),
            (2, Some("proposed"), "admitted"),
            (3, Some("admitted"), "ready"),
        ] {
            let t = Transition::new(
                SchemaKind::GraphNode,
                n2.clone(),
                ver,
                from.map(str::to_owned),
                to.to_owned(),
                OffsetDateTime::UNIX_EPOCH,
            )
            .unwrap();
            store.append_transition(&t).unwrap();
        }
        store.checkpoint().unwrap();
    }

    let visible = vec![
        n1.clone(),
        n2.clone(),
        n3.clone(),
        n4.clone(),
        n5.clone(),
        n6.clone(),
    ];

    // Declaration-only reaches 4 dependents (n2, n3, n4, n5); n6 is preserved as unrelated.
    let declared_req = Request {
        scope: base_scope(graph_id.clone()),
        visible_nodes: visible.clone(),
        affected_roots: vec![n1.clone()],
        requested_work: vec![n4.clone()],
        captured_edges: vec![],
        max_depth: 10,
    };
    let declared_proj = inspect_affected(&path, &declared_req).unwrap();
    assert_eq!(declared_proj.affected.len(), 4);
    // Priority ordering: PendingDecision (n5) > RequestedWork (n4) > HistoricalDependent (n2, n3).
    assert_eq!(declared_proj.affected[0].node_id, n5);
    assert_eq!(
        declared_proj.affected[0].priority,
        Priority::PendingDecision
    );
    assert_eq!(declared_proj.affected[0].state, NodeState::WaitingApproval);
    assert_eq!(declared_proj.affected[0].distance, 3);
    assert_eq!(declared_proj.affected[1].node_id, n4);
    assert_eq!(declared_proj.affected[1].priority, Priority::RequestedWork);
    assert_eq!(declared_proj.affected[1].distance, 2);
    // Shortest path tie-break for n4 chooses n1 -> n2 -> n4 over n1 -> n3 -> n4.
    assert_eq!(declared_proj.affected[1].shortest_path[0].to, n2);
    assert_eq!(
        declared_proj.affected[1].shortest_path[0].basis,
        EdgeBasis::Declared
    );
    assert_eq!(declared_proj.affected[2].node_id, n2);
    assert_eq!(declared_proj.affected[2].state, NodeState::Ready);
    assert_eq!(
        declared_proj.affected[2].priority,
        Priority::HistoricalDependent
    );
    assert_eq!(declared_proj.affected[3].node_id, n3);
    assert_eq!(
        declared_proj.affected[3].priority,
        Priority::HistoricalDependent
    );
    assert!(!declared_proj.coverage.depth_limited);
    assert!(declared_proj.coverage.missing_capture_evidence);
    assert!(!declared_proj.coverage.certifies_current_verification);

    // With explicit owner-supplied captured copy n2 -> n6, reaches 5 dependents and tags n6's hop as CapturedCopy.
    let captured_req = Request {
        captured_edges: vec![CapturedEdge {
            upstream: n2.clone(),
            downstream: n6.clone(),
        }],
        ..declared_req.clone()
    };
    let captured_proj = inspect_affected(&path, &captured_req).unwrap();
    assert_eq!(captured_proj.affected.len(), 5);
    let n6_entry = captured_proj
        .affected
        .iter()
        .find(|entry| entry.node_id == n6)
        .unwrap();
    assert_eq!(n6_entry.distance, 2);
    assert_eq!(n6_entry.shortest_path[0].basis, EdgeBasis::Declared);
    assert_eq!(n6_entry.shortest_path[1].basis, EdgeBasis::CapturedCopy);
    assert!(captured_proj.coverage.missing_capture_evidence);
    assert!(!captured_proj.coverage.certifies_current_verification);

    // Depth-limited partial result cannot certify verification and marks depth_limited = true.
    let limited_req = Request {
        max_depth: 1,
        ..declared_req
    };
    let limited_proj = inspect_affected(&path, &limited_req).unwrap();
    assert_eq!(limited_proj.affected.len(), 2);
    assert!(limited_proj.coverage.depth_limited);
    assert!(!limited_proj.coverage.certifies_current_verification);
}

#[test]
fn exact_node_edge_and_depth_limits_pass_and_excess_inputs_are_refused() {
    let dir = TempDir::new().unwrap();
    let path = private_store_path(&dir, "store.sqlite3");

    let graph_id = ulid_id(RecordKind::Graph, 1);
    let intent_id = ulid_id(RecordKind::Intent, 1);
    let snap_id = ulid_id(RecordKind::IdentitySnapshot, 1);

    let nodes: Vec<RecordId> = (0..MAX_VISIBLE_NODES as u32)
        .map(|i| ulid_id(RecordKind::GraphNode, i))
        .collect();
    let extra_node = ulid_id(RecordKind::GraphNode, MAX_VISIBLE_NODES as u32);

    // Build exact 8,192 edges across 128 nodes (64 predecessors per node -> 128 * 64 = 8,192 edges).
    {
        let mut store = Store::open(&path).unwrap();
        store
            .insert(&CanonicalDocument::IdentitySnapshot(make_snapshot(
                snap_id.clone(),
                "principal_owner_a",
                "familiar_a",
                1,
            )))
            .unwrap();
        store
            .insert(&CanonicalDocument::Graph(make_graph(
                graph_id.clone(),
                intent_id,
                "principal_owner_a",
                "policy_rev_1",
                1,
            )))
            .unwrap();
        for (i, node_id) in nodes.iter().enumerate() {
            let deps: Vec<RecordId> = (1..=64)
                .map(|offset| nodes[(i + MAX_VISIBLE_NODES - offset) % MAX_VISIBLE_NODES].clone())
                .collect();
            store
                .insert(&CanonicalDocument::GraphNode(make_node(
                    node_id.clone(),
                    graph_id.clone(),
                    snap_id.clone(),
                    deps,
                    NodeState::Verified,
                )))
                .unwrap();
        }
        store
            .insert(&CanonicalDocument::GraphNode(make_node(
                extra_node.clone(),
                graph_id.clone(),
                snap_id,
                vec![],
                NodeState::Verified,
            )))
            .unwrap();
    }

    // Exact 128 nodes, 8,192 declared edges, and max_depth = 128 succeeds.
    let exact = Request {
        scope: base_scope(graph_id.clone()),
        visible_nodes: nodes.clone(),
        affected_roots: vec![nodes[0].clone()],
        requested_work: vec![],
        captured_edges: vec![],
        max_depth: MAX_DEPTH,
    };
    let proj = inspect_affected(&path, &exact).unwrap();
    assert_eq!(proj.affected.len(), MAX_VISIBLE_NODES - 1);

    // Adding 1 captured edge pushes total edges to 8,193 -> refused.
    let over_edges = Request {
        captured_edges: vec![CapturedEdge {
            upstream: nodes[0].clone(),
            downstream: nodes[1].clone(),
        }],
        ..exact.clone()
    };
    assert!(matches!(
        inspect_affected(&path, &over_edges),
        Err(Refusal::InvalidInput)
    ));
    assert_eq!(MAX_EDGES, 8_192);

    // 129 visible nodes -> refused.
    let mut too_many_nodes = nodes.clone();
    too_many_nodes.push(extra_node);
    let over_nodes = Request {
        visible_nodes: too_many_nodes,
        ..exact.clone()
    };
    assert!(matches!(
        inspect_affected(&path, &over_nodes),
        Err(Refusal::InvalidInput)
    ));

    // max_depth 0 and MAX_DEPTH + 1 -> refused.
    assert!(matches!(
        inspect_affected(
            &path,
            &Request {
                max_depth: 0,
                ..exact.clone()
            }
        ),
        Err(Refusal::InvalidInput)
    ));
    assert!(matches!(
        inspect_affected(
            &path,
            &Request {
                max_depth: MAX_DEPTH + 1,
                ..exact
            }
        ),
        Err(Refusal::InvalidInput)
    ));
}

#[test]
fn missing_store_and_v1_store_fail_closed_without_creating_or_migrating() {
    let dir = TempDir::new().unwrap();
    let missing = private_store_path(&dir, "missing.sqlite3");
    let graph_id = ulid_id(RecordKind::Graph, 1);
    let node_id = ulid_id(RecordKind::GraphNode, 1);
    let req = Request {
        scope: base_scope(graph_id),
        visible_nodes: vec![node_id.clone()],
        affected_roots: vec![node_id],
        requested_work: vec![],
        captured_edges: vec![],
        max_depth: 4,
    };

    assert!(matches!(
        inspect_affected(&missing, &req),
        Err(Refusal::HistoryUnavailable)
    ));
    assert!(!missing.exists());

    // Create a genuine schema v1 store and verify it fails closed without upgrading.
    let v1_path = private_store_path(&dir, "v1.sqlite3");
    let v1_sql = include_str!("../../psyche-store/migrations/001_foundation.sql");
    {
        let conn = rusqlite::Connection::open(&v1_path).unwrap();
        conn.execute_batch(v1_sql).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (1, '1970-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.pragma_update(None, "user_version", 1_u32).unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&v1_path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let before = sha256_file(&v1_path);
    assert!(matches!(
        inspect_affected(&v1_path, &req),
        Err(Refusal::HistoryUnavailable)
    ));
    assert_eq!(sha256_file(&v1_path), before);
}

#[test]
fn independent_all_pairs_ground_truth_matches_across_deterministic_seeds_and_scopes() {
    // Simple deterministic LCG so test requires zero extra crates and is 100% reproducible.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0 >> 32
        }
        fn range(&mut self, upper: usize) -> usize {
            (self.next() as usize) % upper
        }
    }

    let mut total_cases = 0usize;
    let mut depth_limited_cases = 0usize;
    let mut multi_root_cases = 0usize;

    for seed in 1_u64..=5 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        for trial in 0..25 {
            let dir = TempDir::new().unwrap();
            let path = private_store_path(&dir, "store.sqlite3");

            let graph_id = ulid_id(RecordKind::Graph, (seed as u32) * 100 + trial);
            let other_graph_id = ulid_id(RecordKind::Graph, 90_000 + trial);
            let intent_id = ulid_id(RecordKind::Intent, 1);
            let snap_id = ulid_id(RecordKind::IdentitySnapshot, 1);
            let other_snap_id = ulid_id(RecordKind::IdentitySnapshot, 2);

            let node_count = 4 + rng.range(10); // 4..=13 visible nodes
            let hidden_count = 1 + rng.range(3);
            let visible_nodes: Vec<RecordId> = (0..node_count as u32)
                .map(|i| ulid_id(RecordKind::GraphNode, i))
                .collect();
            let hidden_nodes: Vec<RecordId> = (0..hidden_count as u32)
                .map(|i| ulid_id(RecordKind::GraphNode, 1000 + i))
                .collect();

            let mut declared_deps: BTreeMap<String, Vec<String>> = BTreeMap::new();
            let mut states: BTreeMap<String, NodeState> = BTreeMap::new();

            let state_pool = [
                NodeState::Verified,
                NodeState::Running,
                NodeState::WaitingApproval,
                NodeState::AwaitingVerification,
                NodeState::EscalationRequired,
                NodeState::Failed,
            ];

            {
                let mut store = Store::open(&path).unwrap();
                store
                    .insert(&CanonicalDocument::IdentitySnapshot(make_snapshot(
                        snap_id.clone(),
                        "principal_owner_a",
                        "familiar_a",
                        1,
                    )))
                    .unwrap();
                store
                    .insert(&CanonicalDocument::IdentitySnapshot(make_snapshot(
                        other_snap_id.clone(),
                        "principal_owner_b",
                        "familiar_b",
                        1,
                    )))
                    .unwrap();
                store
                    .insert(&CanonicalDocument::Graph(make_graph(
                        graph_id.clone(),
                        intent_id.clone(),
                        "principal_owner_a",
                        "policy_rev_1",
                        1,
                    )))
                    .unwrap();
                store
                    .insert(&CanonicalDocument::Graph(make_graph(
                        other_graph_id.clone(),
                        intent_id,
                        "principal_owner_b",
                        "policy_rev_1",
                        1,
                    )))
                    .unwrap();

                // Populate hidden nodes in a separate scope that point into visible nodes.
                for (hi, h_id) in hidden_nodes.iter().enumerate() {
                    let dep = visible_nodes[hi % node_count].clone();
                    store
                        .insert(&CanonicalDocument::GraphNode(make_node(
                            h_id.clone(),
                            other_graph_id.clone(),
                            other_snap_id.clone(),
                            vec![dep],
                            NodeState::Verified,
                        )))
                        .unwrap();
                }

                // Populate visible nodes with random declared edges (including cycles and links from hidden nodes).
                for node_id in &visible_nodes {
                    let mut deps = Vec::new();
                    let mut dep_keys = Vec::new();
                    for cand in &visible_nodes {
                        if rng.range(100) < 25 {
                            deps.push(cand.clone());
                            dep_keys.push(cand.as_str().to_owned());
                        }
                    }
                    if rng.range(100) < 35 {
                        deps.push(hidden_nodes[rng.range(hidden_count)].clone());
                    }
                    let state = state_pool[rng.range(state_pool.len())];
                    declared_deps.insert(node_id.as_str().to_owned(), dep_keys);
                    states.insert(node_id.as_str().to_owned(), state);
                    store
                        .insert(&CanonicalDocument::GraphNode(make_node(
                            node_id.clone(),
                            graph_id.clone(),
                            snap_id.clone(),
                            deps,
                            state,
                        )))
                        .unwrap();
                }
            }

            let store = Store::open(&path).unwrap();
            for _ in 0..8 {
                let root_count = 1 + rng.range(3.min(node_count));
                if root_count > 1 {
                    multi_root_cases += 1;
                }
                let mut roots = Vec::new();
                let mut root_used = BTreeSet::new();
                while roots.len() < root_count {
                    let idx = rng.range(node_count);
                    if root_used.insert(idx) {
                        roots.push(visible_nodes[idx].clone());
                    }
                }

                let mut requested = Vec::new();
                let mut requested_keys = BTreeSet::new();
                for node in &visible_nodes {
                    if rng.range(100) < 30 {
                        requested.push(node.clone());
                        requested_keys.insert(node.as_str().to_owned());
                    }
                }

                let mut captured = Vec::new();
                let mut cap_pairs = BTreeSet::new();
                let cap_count = rng.range(4);
                for _ in 0..cap_count {
                    let u = rng.range(node_count);
                    let v = rng.range(node_count);
                    if cap_pairs.insert((u, v)) {
                        captured.push(CapturedEdge {
                            upstream: visible_nodes[u].clone(),
                            downstream: visible_nodes[v].clone(),
                        });
                    }
                }

                let max_depth = 1 + (rng.range(5) as u32);
                let request = Request {
                    scope: base_scope(graph_id.clone()),
                    visible_nodes: visible_nodes.clone(),
                    affected_roots: roots.clone(),
                    requested_work: requested,
                    captured_edges: captured.clone(),
                    max_depth,
                };

                let actual = identify_affected(&store, &request).unwrap();
                let (expected, expected_depth_limited) = independent_all_pairs_oracle(
                    &visible_nodes,
                    &declared_deps,
                    &captured,
                    &roots,
                    &requested_keys,
                    &states,
                    max_depth,
                );

                assert_eq!(actual.coverage.depth_limited, expected_depth_limited);
                if expected_depth_limited {
                    depth_limited_cases += 1;
                }
                assert!(!actual.coverage.certifies_current_verification);
                assert!(actual.coverage.missing_capture_evidence);
                assert_eq!(actual.affected.len(), expected.len());

                for (got, exp) in actual.affected.iter().zip(expected.iter()) {
                    assert_eq!(got.node_id.as_str(), exp.node_id);
                    assert_eq!(got.priority, exp.priority);
                    assert_eq!(got.distance, exp.distance);
                    let mut got_path = vec![got.shortest_path[0].from.as_str().to_owned()];
                    for step in &got.shortest_path {
                        got_path.push(step.to.as_str().to_owned());
                    }
                    assert_eq!(got_path, exp.path);
                    let got_roots: Vec<String> = got
                        .contributing_roots
                        .iter()
                        .map(|id| id.as_str().to_owned())
                        .collect();
                    assert_eq!(got_roots, exp.contributing_roots);
                }

                total_cases += 1;
            }
        }
    }

    assert_eq!(total_cases, 1_000);
    assert!(multi_root_cases > 0);
    assert!(depth_limited_cases > 0);
}
