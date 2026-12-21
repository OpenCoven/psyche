//! Independent ground truth over the canonical store.
#![allow(clippy::unwrap_used)]
use psyche_core::{
    contracts::{CanonicalDocument, Graph, GraphNode, graph::NodeState},
    id::RecordId,
};
use psyche_runtime::impact::{Manifest, Priority, Revision, Unavailable, declared_impact};
use psyche_store::Store;

fn node(id: u8) -> RecordId {
    RecordId::parse_any(&format!("nod_{id:026}")).unwrap()
}

fn record(store: &mut Store, id: u8, parents: &[u8]) -> Revision {
    let mut value: GraphNode = serde_json::from_str(include_str!(
        "../../psyche-core/tests/fixtures/vectors/psyche.graph_node.v1.json"
    ))
    .unwrap();
    value.graph_id = graph().graph_id;
    value.node_id = node(id);
    value.dependencies = parents.iter().copied().map(node).collect();
    if id == 5 {
        value.state = NodeState::WaitingApproval;
    }
    let pin = Revision {
        id: value.node_id.clone(),
        version: value.version,
    };
    store.insert(&CanonicalDocument::GraphNode(value)).unwrap();
    pin
}
fn graph() -> Graph {
    serde_json::from_str(include_str!(
        "../../psyche-core/tests/fixtures/vectors/psyche.graph.v1.json"
    ))
    .unwrap()
}

#[test]
fn recheck_only_visible_declared_dependents_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private/psyche.sqlite3");
    let mut store = Store::open(&path).unwrap();
    let graph = graph();
    store
        .insert(&CanonicalDocument::Graph(graph.clone()))
        .unwrap();
    // Premise, trial kit, onboarding, release claim, pending acceptance,
    // Linux check, artwork, restricted intermediate and its visible child.
    let pins = vec![
        record(&mut store, 1, &[4]),
        record(&mut store, 2, &[1]),
        record(&mut store, 3, &[2]),
        record(&mut store, 4, &[3, 2]),
        record(&mut store, 5, &[4]),
        record(&mut store, 6, &[]),
        record(&mut store, 7, &[]),
        record(&mut store, 9, &[8]),
    ];
    let snapshot = RecordId::parse_any("ids_01J00000000000000000000003").unwrap();
    let links = vec![
        (node(4), node(1)),
        (node(1), node(2)),
        (node(2), node(3)),
        (node(3), node(4)),
        (node(2), node(4)),
        (node(4), node(5)),
    ];
    let mut view = Manifest {
        graph: Revision {
            id: graph.graph_id.clone(),
            version: graph.version,
        },
        principal: &graph.owner_principal_id,
        policy: &graph.policy_revision,
        familiar: &snapshot,
        visible: &pins,
        links: &links,
    };
    let first = declared_impact(&store, &view, &[node(1)], &[node(3)], 8).unwrap();
    let expected = vec![node(5), node(3), node(1), node(2), node(4)];
    assert_eq!(
        first
            .affected
            .iter()
            .map(|a| a.node.clone())
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(first.affected[0].priority, Priority::Decision);
    assert_eq!(first.affected[1].priority, Priority::Requested);
    assert_eq!(first.affected[4].via, Some(node(2)));
    assert!(!first.depth_limited);
    // Hide the relation to the kit without hiding either endpoint.
    let mut restricted = links.clone();
    restricted.remove(1);
    view.links = &restricted;
    let isolated = declared_impact(&store, &view, &[node(1)], &[], 8).unwrap();
    assert_eq!(isolated.affected.len(), 1);
    assert!(!isolated.depth_limited);
    view.links = &[];
    assert_eq!(
        isolated,
        declared_impact(&store, &view, &[node(1)], &[], 8).unwrap()
    );
    let forged = [(node(1), node(7))];
    view.links = &forged;
    assert_eq!(
        declared_impact(&store, &view, &[node(1)], &[], 8),
        Err(Unavailable)
    );
    let excessive = vec![(node(1), node(2)); 8193];
    view.links = &excessive;
    assert_eq!(
        declared_impact(&store, &view, &[node(1)], &[], 8),
        Err(Unavailable)
    );
    view.links = &links;
    let limited = declared_impact(&store, &view, &[node(1)], &[], 1).unwrap();
    assert_eq!(limited.affected.len(), 2);
    assert!(limited.depth_limited);
    let bad = declared_impact(&store, &view, &[node(8)], &[], 8);
    assert_eq!(bad, Err(Unavailable));
    let hidden = record(&mut store, 8, &[1]);
    drop(store);
    let store = Store::open(&path).unwrap();
    // A hidden intermediate cannot alter page boundaries, counts or explanations.
    let again = declared_impact(&store, &view, &[node(1), node(1)], &[node(3)], 8).unwrap();
    assert_eq!(first, again);
    assert_eq!(bad, declared_impact(&store, &view, &[node(8)], &[], 8));
    let overlap = declared_impact(&store, &view, &[node(4), node(1)], &[], 8).unwrap();
    assert_eq!(overlap.affected.len(), 5);
    assert_eq!(
        overlap,
        declared_impact(&store, &view, &[node(1), node(4)], &[], 8).unwrap()
    );
    let mut wrong = Manifest {
        principal: "other",
        ..view
    };
    let denied = |m: &Manifest<'_>| {
        assert_eq!(
            declared_impact(&store, m, &[node(1)], &[], 8),
            Err(Unavailable)
        )
    };
    denied(&wrong);
    wrong.principal = &graph.owner_principal_id;
    wrong.policy = "stale";
    denied(&wrong);
    wrong.policy = &graph.policy_revision;
    let other = RecordId::parse_any("ids_01J00000000000000000000004").unwrap();
    wrong.familiar = &other;
    denied(&wrong);
    wrong.familiar = &snapshot;
    wrong.graph.version += 1;
    denied(&wrong);
    wrong.graph.version -= 1;
    let mut stale = pins.clone();
    stale[0].version += 1;
    wrong.visible = &stale;
    denied(&wrong);
    let mut pins = pins.clone();
    pins.push(hidden);
    pins.reverse();
    wrong.visible = &pins;
    let mut extra = links.clone();
    extra.extend([(node(1), node(8)), (node(8), node(9))]);
    wrong.links = &extra;
    let expanded = declared_impact(&store, &wrong, &[node(1)], &[], 8).unwrap();
    assert_eq!(expanded.affected.len(), 7);
    assert!(
        expanded
            .affected
            .iter()
            .any(|a| a.node == node(9) && a.via == Some(node(8)))
    );
    assert_eq!(store.total_record_count().unwrap(), 10);
}

#[test]
fn captured_copy_extends_declared_coverage_without_guessing_missing_lineage() {
    use psyche_core::{
        contracts::Evidence,
        digest::{Sha256Digest, digest},
    };
    use psyche_runtime::impact::{InputPin, captured_root};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private/psyche.sqlite3");
    let mut store = Store::open(&path).unwrap();
    let graph = graph();
    store
        .insert(&CanonicalDocument::Graph(graph.clone()))
        .unwrap();
    // Independent fixture truth: kit, release, decision, packet, copy, fragment.
    // Linux and artwork are unrelated. The fragment has no captured read.
    let pins = vec![
        record(&mut store, 1, &[]),
        record(&mut store, 2, &[1]),
        record(&mut store, 3, &[1]),
        record(&mut store, 4, &[3]),
        record(&mut store, 5, &[2, 4]),
        record(&mut store, 6, &[]),
        record(&mut store, 7, &[]),
        record(&mut store, 8, &[]),
        record(&mut store, 9, &[]),
    ];
    let snapshot = RecordId::parse_any("ids_01J00000000000000000000003").unwrap();
    let links = [
        (node(1), node(2)),
        (node(1), node(3)),
        (node(3), node(4)),
        (node(2), node(5)),
        (node(4), node(5)),
    ];
    let view = Manifest {
        links: &links,
        graph: Revision {
            id: graph.graph_id.clone(),
            version: graph.version,
        },
        principal: &graph.owner_principal_id,
        policy: &graph.policy_revision,
        familiar: &snapshot,
        visible: &pins,
    };
    let source = dir.path().join("compatibility.txt");
    std::fs::write(&source, b"phone verified").unwrap();
    let input = std::fs::read(&source).unwrap();
    std::fs::write(dir.path().join("copy.txt"), &input).unwrap();
    let mut e: Evidence = serde_json::from_str(include_str!(
        "../../psyche-core/tests/fixtures/vectors/psyche.evidence.v1.json"
    ))
    .unwrap();
    e.node_id = node(6);
    e.collection_method = "controlled input".to_owned();
    e.content_digest = Sha256Digest::from_raw_bytes(&input);
    e.size = input.len() as u64;
    store
        .insert(&CanonicalDocument::Evidence(e.clone()))
        .unwrap();
    let record = digest(&e).unwrap();
    let mut pin = InputPin {
        evidence: &e.evidence_id,
        record: &record,
        attempt: &e.attempt_id,
        node: &e.node_id,
    };
    std::fs::write(&source, b"simulator only").unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    let copy = captured_root(&store, &view, &pin, &input).unwrap();
    assert_eq!(
        captured_root(&store, &view, &pin, &std::fs::read(&source).unwrap()),
        Err(Unavailable)
    );
    let other = RecordId::parse_any("att_01J00000000000000000000004").unwrap();
    pin.attempt = &other;
    assert_eq!(captured_root(&store, &view, &pin, &input), Err(Unavailable));
    let affected = |roots: &[RecordId]| {
        let mut ids: Vec<_> = declared_impact(&store, &view, roots, &[], 8)
            .unwrap()
            .affected
            .into_iter()
            .map(|item| item.node)
            .filter(|id| id != &node(1))
            .collect();
        ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        ids
    };
    assert_eq!(affected(&[node(1)]), (2..=5).map(node).collect::<Vec<_>>());
    assert_eq!(
        affected(&[copy, node(1)]),
        (2..=6).map(node).collect::<Vec<_>>()
    );
}

fn manifest<'a>(
    graph: &'a Graph,
    familiar: &'a RecordId,
    visible: &'a [Revision],
    links: &'a [(RecordId, RecordId)],
) -> Manifest<'a> {
    Manifest {
        graph: Revision {
            id: graph.graph_id.clone(),
            version: graph.version,
        },
        principal: &graph.owner_principal_id,
        policy: &graph.policy_revision,
        familiar,
        visible,
        links,
    }
}

fn node_wide(id: u16) -> RecordId {
    RecordId::parse_any(&format!("nod_{id:026}")).unwrap()
}

fn insert_node(
    store: &mut Store,
    graph_id: &RecordId,
    id: u16,
    parents: &[u16],
    state: NodeState,
    familiar: Option<&RecordId>,
) -> Revision {
    let mut value: GraphNode = serde_json::from_str(include_str!(
        "../../psyche-core/tests/fixtures/vectors/psyche.graph_node.v1.json"
    ))
    .unwrap();
    value.graph_id = graph_id.clone();
    value.node_id = node_wide(id);
    value.dependencies = parents.iter().copied().map(node_wide).collect();
    value.state = state;
    if let Some(f) = familiar {
        value.familiar_snapshot_id = f.clone();
    }
    let pin = Revision {
        id: value.node_id.clone(),
        version: value.version,
    };
    store.insert(&CanonicalDocument::GraphNode(value)).unwrap();
    pin
}

#[test]
fn hidden_and_absent_intermediates_produce_identical_projections_and_refusals() {
    let graph = graph();
    let snapshot = RecordId::parse_any("ids_01J00000000000000000000003").unwrap();

    // Store A: intermediate node 2 does not exist at all; node 3 has no parents.
    let dir_absent = tempfile::tempdir().unwrap();
    let path_absent = dir_absent.path().join("private/psyche.sqlite3");
    let mut store_absent = Store::open(&path_absent).unwrap();
    store_absent
        .insert(&CanonicalDocument::Graph(graph.clone()))
        .unwrap();
    let pins_absent = vec![
        insert_node(
            &mut store_absent,
            &graph.graph_id,
            1,
            &[],
            NodeState::Verified,
            None,
        ),
        insert_node(
            &mut store_absent,
            &graph.graph_id,
            3,
            &[],
            NodeState::WaitingApproval,
            None,
        ),
        insert_node(
            &mut store_absent,
            &graph.graph_id,
            4,
            &[1],
            NodeState::Ready,
            None,
        ),
    ];
    drop(store_absent);

    // Store B: hidden intermediate node 2 bridges 1 -> 2 -> 3, plus hidden branch 1 -> 5 -> 3.
    let dir_hidden = tempfile::tempdir().unwrap();
    let path_hidden = dir_hidden.path().join("private/psyche.sqlite3");
    let mut store_hidden = Store::open(&path_hidden).unwrap();
    store_hidden
        .insert(&CanonicalDocument::Graph(graph.clone()))
        .unwrap();
    let pins_hidden = vec![
        insert_node(
            &mut store_hidden,
            &graph.graph_id,
            1,
            &[],
            NodeState::Verified,
            None,
        ),
        insert_node(
            &mut store_hidden,
            &graph.graph_id,
            3,
            &[2, 5],
            NodeState::WaitingApproval,
            None,
        ),
        insert_node(
            &mut store_hidden,
            &graph.graph_id,
            4,
            &[1],
            NodeState::Ready,
            None,
        ),
    ];
    let _hidden_2 = insert_node(
        &mut store_hidden,
        &graph.graph_id,
        2,
        &[1],
        NodeState::Verified,
        None,
    );
    let _hidden_5 = insert_node(
        &mut store_hidden,
        &graph.graph_id,
        5,
        &[1],
        NodeState::Verified,
        None,
    );
    drop(store_hidden);

    let store_absent = Store::open(&path_absent).unwrap();
    let store_hidden = Store::open(&path_hidden).unwrap();
    let links = [(node_wide(1), node_wide(4))];
    let view_absent = manifest(&graph, &snapshot, &pins_absent, &links);
    let view_hidden = manifest(&graph, &snapshot, &pins_hidden, &links);

    for depth in [0u16, 1, 2, 8] {
        for req in [&[][..], &[node_wide(3)][..], &[node_wide(4)][..]] {
            let a = declared_impact(&store_absent, &view_absent, &[node_wide(1)], req, depth);
            let b = declared_impact(&store_hidden, &view_hidden, &[node_wide(1)], req, depth);
            assert_eq!(a, b, "depth={depth} req={req:?}");
        }
    }
    // Refusals for probing hidden vs absent nodes as roots, requested nodes, or link endpoints.
    for probe in [node_wide(2), node_wide(5)] {
        assert_eq!(
            declared_impact(
                &store_absent,
                &view_absent,
                std::slice::from_ref(&probe),
                &[],
                8
            ),
            Err(Unavailable)
        );
        assert_eq!(
            declared_impact(
                &store_hidden,
                &view_hidden,
                std::slice::from_ref(&probe),
                &[],
                8
            ),
            Err(Unavailable)
        );
        assert_eq!(
            declared_impact(
                &store_absent,
                &view_absent,
                &[node_wide(1)],
                std::slice::from_ref(&probe),
                8
            ),
            Err(Unavailable)
        );
        assert_eq!(
            declared_impact(
                &store_hidden,
                &view_hidden,
                &[node_wide(1)],
                std::slice::from_ref(&probe),
                8
            ),
            Err(Unavailable)
        );
        let probe_link = [(node_wide(1), probe)];
        let va = manifest(&graph, &snapshot, &pins_absent, &probe_link);
        let vh = manifest(&graph, &snapshot, &pins_hidden, &probe_link);
        assert_eq!(
            declared_impact(&store_absent, &va, &[node_wide(1)], &[], 8),
            Err(Unavailable)
        );
        assert_eq!(
            declared_impact(&store_hidden, &vh, &[node_wide(1)], &[], 8),
            Err(Unavailable)
        );
    }
    assert_eq!(store_absent.total_record_count().unwrap(), 4);
    assert_eq!(store_hidden.total_record_count().unwrap(), 6);
}

#[test]
fn hard_limits_accept_exact_bounds_and_refuse_excess_and_malformed_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private/psyche.sqlite3");
    let mut store = Store::open(&path).unwrap();
    let graph = graph();
    store
        .insert(&CanonicalDocument::Graph(graph.clone()))
        .unwrap();
    let snapshot = RecordId::parse_any("ids_01J00000000000000000000003").unwrap();

    // 128 nodes, each depending on 64 distinct predecessors -> exactly 8,192 edges.
    let mut pins = Vec::with_capacity(129);
    let mut links = Vec::with_capacity(8193);
    for idx in 1u16..=128 {
        let parents: Vec<u16> = (1u16..=64)
            .map(|offset| ((idx + offset - 1) % 128) + 1)
            .collect();
        pins.push(insert_node(
            &mut store,
            &graph.graph_id,
            idx,
            &parents,
            NodeState::Ready,
            None,
        ));
        for p in parents {
            links.push((node_wide(p), node_wide(idx)));
        }
    }
    assert_eq!(pins.len(), 128);
    assert_eq!(links.len(), 8192);
    let extra_pin = insert_node(
        &mut store,
        &graph.graph_id,
        129,
        &[1],
        NodeState::Ready,
        None,
    );

    let exact_view = manifest(&graph, &snapshot, &pins, &links);
    let full = declared_impact(&store, &exact_view, &[node_wide(1)], &[], 8).unwrap();
    assert_eq!(full.affected.len(), 128);
    assert!(!full.depth_limited);

    // Depth 0 with outgoing edges returns only the root and marks depth_limited.
    let zero_depth = declared_impact(&store, &exact_view, &[node_wide(1)], &[], 0).unwrap();
    assert_eq!(zero_depth.affected.len(), 1);
    assert_eq!(zero_depth.affected[0].node, node_wide(1));
    assert_eq!(zero_depth.affected[0].via, None);
    assert!(zero_depth.depth_limited);

    // Empty corrected set refused.
    assert_eq!(
        declared_impact(&store, &exact_view, &[], &[], 8),
        Err(Unavailable)
    );

    // Excess visible nodes (129) refused.
    let mut too_many_nodes = pins.clone();
    too_many_nodes.push(extra_pin);
    assert_eq!(
        declared_impact(
            &store,
            &manifest(&graph, &snapshot, &too_many_nodes, &links),
            &[node_wide(1)],
            &[],
            8,
        ),
        Err(Unavailable)
    );

    // Excess edges (8,193) refused.
    let mut too_many_edges = links.clone();
    too_many_edges.push((node_wide(1), node_wide(2)));
    assert_eq!(
        declared_impact(
            &store,
            &manifest(&graph, &snapshot, &pins, &too_many_edges),
            &[node_wide(1)],
            &[],
            8,
        ),
        Err(Unavailable)
    );

    // Duplicate visible pin refused.
    let dup_visible = vec![pins[0].clone(), pins[0].clone()];
    assert_eq!(
        declared_impact(
            &store,
            &manifest(&graph, &snapshot, &dup_visible, &[]),
            &[node_wide(1)],
            &[],
            8,
        ),
        Err(Unavailable)
    );

    // Duplicate permitted link refused.
    let dup_links = vec![links[0].clone(), links[0].clone()];
    assert_eq!(
        declared_impact(
            &store,
            &manifest(&graph, &snapshot, &pins, &dup_links),
            &[node_wide(1)],
            &[],
            8,
        ),
        Err(Unavailable)
    );

    // Excess corrected (129) and requested (129) inputs refused.
    let many_ids = vec![node_wide(1); 129];
    assert_eq!(
        declared_impact(&store, &exact_view, &many_ids, &[], 8),
        Err(Unavailable)
    );
    assert_eq!(
        declared_impact(&store, &exact_view, &[node_wide(1)], &many_ids, 8),
        Err(Unavailable)
    );
}

#[test]
fn independent_shortest_path_oracle_matches_declared_impact_across_random_graphs() {
    use std::collections::{BTreeMap, BTreeSet};

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
        fn below(&mut self, bound: usize) -> usize {
            (self.next() as usize) % bound
        }
    }

    let graph = graph();
    let snapshot = RecordId::parse_any("ids_01J00000000000000000000003").unwrap();
    let mut rng = Rng(0x5EED_0173_C0DE_CAFE);

    for trial in 0..40usize {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private/psyche.sqlite3");
        let mut store = Store::open(&path).unwrap();
        store
            .insert(&CanonicalDocument::Graph(graph.clone()))
            .unwrap();

        let n = 6 + rng.below(8); // 6..=13 nodes
        let mut states = Vec::with_capacity(n);
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut parents: Vec<Vec<u16>> = vec![Vec::new(); n];
        for (src, outgoing) in adj.iter_mut().enumerate() {
            for (dst, incoming) in parents.iter_mut().enumerate() {
                if src != dst && rng.below(100) < 28 {
                    outgoing.push(dst);
                    incoming.push((src + 1) as u16);
                }
            }
        }
        let mut all_pins = Vec::with_capacity(n);
        for (i, node_parents) in parents.iter().enumerate() {
            let state = if rng.below(5) == 0 {
                NodeState::WaitingApproval
            } else {
                NodeState::Ready
            };
            states.push(state);
            all_pins.push(insert_node(
                &mut store,
                &graph.graph_id,
                (i + 1) as u16,
                node_parents,
                state,
                None,
            ));
        }
        let record_count = store.total_record_count().unwrap();
        if trial % 4 == 0 {
            drop(store);
            store = Store::open(&path).unwrap();
        }

        // Run 15 randomized queries (varying visible subset, permitted edges, roots, requested, depth).
        for _ in 0..15 {
            let mut vis_idx: Vec<usize> = (0..n).filter(|_| rng.below(100) < 80).collect();
            if vis_idx.is_empty() {
                vis_idx.push(0);
            }
            let vis_set: BTreeSet<usize> = vis_idx.iter().copied().collect();
            let visible: Vec<Revision> = vis_idx.iter().map(|&i| all_pins[i].clone()).collect();
            let mut links = Vec::new();
            let mut link_set: BTreeSet<(usize, usize)> = BTreeSet::new();
            for &src in &vis_idx {
                for &dst in &adj[src] {
                    if vis_set.contains(&dst) && rng.below(100) < 85 {
                        links.push((node_wide((src + 1) as u16), node_wide((dst + 1) as u16)));
                        link_set.insert((src, dst));
                    }
                }
            }
            let root_count = 1 + rng.below(vis_idx.len().min(3));
            let mut corrected = Vec::new();
            for _ in 0..root_count {
                let pick = vis_idx[rng.below(vis_idx.len())];
                corrected.push(node_wide((pick + 1) as u16));
            }
            let req_count = rng.below(vis_idx.len().min(3) + 1);
            let mut requested = Vec::new();
            for _ in 0..req_count {
                let pick = vis_idx[rng.below(vis_idx.len())];
                requested.push(node_wide((pick + 1) as u16));
            }
            let max_depth = rng.below(5) as u16;

            let view = Manifest {
                graph: Revision {
                    id: graph.graph_id.clone(),
                    version: graph.version,
                },
                principal: &graph.owner_principal_id,
                policy: &graph.policy_revision,
                familiar: &snapshot,
                visible: &visible,
                links: &links,
            };
            let result = declared_impact(&store, &view, &corrected, &requested, max_depth).unwrap();

            // Independent Bellman-Ford shortest-path distance oracle over permitted edges.
            let mut dist: BTreeMap<usize, u16> = BTreeMap::new();
            let root_indices: BTreeSet<usize> = corrected
                .iter()
                .map(|r| {
                    vis_idx
                        .iter()
                        .copied()
                        .find(|&i| node_wide((i + 1) as u16) == *r)
                        .unwrap()
                })
                .collect();
            for &r in &root_indices {
                dist.insert(r, 0);
            }
            for _ in 0..vis_idx.len() {
                let mut changed = false;
                for &(u, v) in &link_set {
                    if let Some(&du) = dist.get(&u) {
                        let cand = du.saturating_add(1);
                        if dist.get(&v).is_none_or(|&dv| cand < dv) {
                            dist.insert(v, cand);
                            changed = true;
                        }
                    }
                }
                if !changed {
                    break;
                }
            }

            let expected_nodes: BTreeSet<usize> = dist
                .iter()
                .filter(|&(_, &d)| d <= max_depth)
                .map(|(&u, _)| u)
                .collect();
            let expected_depth_limited = dist.values().any(|&d| d > max_depth);
            assert_eq!(result.depth_limited, expected_depth_limited);

            let observed_nodes: BTreeSet<usize> = result
                .affected
                .iter()
                .map(|a| {
                    vis_idx
                        .iter()
                        .copied()
                        .find(|&i| node_wide((i + 1) as u16) == a.node)
                        .unwrap()
                })
                .collect();
            assert_eq!(observed_nodes, expected_nodes);
            assert_eq!(result.affected.len(), expected_nodes.len());

            // Verify shortest predecessor validity and priority ordering.
            let req_set: BTreeSet<&str> = requested.iter().map(RecordId::as_str).collect();
            for item in &result.affected {
                let idx = vis_idx
                    .iter()
                    .copied()
                    .find(|&i| node_wide((i + 1) as u16) == item.node)
                    .unwrap();
                let d = dist[&idx];
                if d == 0 {
                    assert_eq!(item.via, None);
                } else {
                    let via = item.via.as_ref().expect("non-root must cite predecessor");
                    let pidx = vis_idx
                        .iter()
                        .copied()
                        .find(|&i| node_wide((i + 1) as u16) == *via)
                        .unwrap();
                    assert!(link_set.contains(&(pidx, idx)));
                    assert_eq!(dist[&pidx], d - 1);
                }
                let expected_priority = if states[idx] == NodeState::WaitingApproval {
                    Priority::Decision
                } else if req_set.contains(item.node.as_str()) {
                    Priority::Requested
                } else {
                    Priority::Inspect
                };
                assert_eq!(item.priority, expected_priority);
            }
            for pair in result.affected.windows(2) {
                assert!(
                    (pair[0].priority, pair[0].node.as_str())
                        < (pair[1].priority, pair[1].node.as_str())
                );
            }

            // Reversing input slices must produce the exact same deterministic result.
            let mut rev_visible = visible.clone();
            rev_visible.reverse();
            let mut rev_links = links.clone();
            rev_links.reverse();
            let mut rev_corrected = corrected.clone();
            rev_corrected.reverse();
            let mut rev_requested = requested.clone();
            rev_requested.reverse();
            let rev_view = Manifest {
                graph: Revision {
                    id: graph.graph_id.clone(),
                    version: graph.version,
                },
                principal: &graph.owner_principal_id,
                policy: &graph.policy_revision,
                familiar: &snapshot,
                visible: &rev_visible,
                links: &rev_links,
            };
            assert_eq!(
                result,
                declared_impact(&store, &rev_view, &rev_corrected, &rev_requested, max_depth)
                    .unwrap()
            );
        }
        assert_eq!(store.total_record_count().unwrap(), record_count);
    }
}

#[test]
fn separate_scopes_and_captured_root_controls_fail_closed_without_mutating_store() {
    use psyche_core::{
        contracts::Evidence,
        digest::{Sha256Digest, digest},
    };
    use psyche_runtime::impact::{InputPin, captured_root};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private/psyche.sqlite3");
    let mut store = Store::open(&path).unwrap();
    let g1 = graph();
    let mut g2 = g1.clone();
    g2.graph_id = RecordId::parse_any("grf_01J00000000000000000000099").unwrap();
    store.insert(&CanonicalDocument::Graph(g1.clone())).unwrap();
    store.insert(&CanonicalDocument::Graph(g2.clone())).unwrap();

    let snapshot = RecordId::parse_any("ids_01J00000000000000000000003").unwrap();
    let pin_g1 = insert_node(&mut store, &g1.graph_id, 1, &[], NodeState::Ready, None);
    let pin_g1_other = insert_node(&mut store, &g1.graph_id, 2, &[], NodeState::Ready, None);
    let pin_g2 = insert_node(&mut store, &g2.graph_id, 3, &[], NodeState::Ready, None);

    let input = b"captured input snapshot";
    let mut e: Evidence = serde_json::from_str(include_str!(
        "../../psyche-core/tests/fixtures/vectors/psyche.evidence.v1.json"
    ))
    .unwrap();
    e.node_id = node_wide(1);
    e.content_digest = Sha256Digest::from_raw_bytes(input);
    e.size = input.len() as u64;
    store
        .insert(&CanonicalDocument::Evidence(e.clone()))
        .unwrap();
    let rec_digest = digest(&e).unwrap();
    let before_count = store.total_record_count().unwrap();

    // Cross-graph node in manifest is refused before traversal.
    let cross_visible = [pin_g1.clone(), pin_g2];
    let cross_view = manifest(&g1, &snapshot, &cross_visible, &[]);
    assert_eq!(
        declared_impact(&store, &cross_view, &[node_wide(1)], &[], 8),
        Err(Unavailable)
    );

    let visible = [pin_g1, pin_g1_other];
    let view = manifest(&g1, &snapshot, &visible, &[]);
    let good_pin = InputPin {
        evidence: &e.evidence_id,
        record: &rec_digest,
        attempt: &e.attempt_id,
        node: &e.node_id,
    };
    assert_eq!(
        captured_root(&store, &view, &good_pin, input),
        Ok(node_wide(1))
    );

    // Oversize original refused.
    let oversize = vec![b'x'; psyche_core::contracts::MAX_DOCUMENT_BYTES + 1];
    assert_eq!(
        captured_root(&store, &view, &good_pin, &oversize),
        Err(Unavailable)
    );

    // Wrong record commitment refused.
    let wrong_digest = Sha256Digest::from_raw_bytes(b"different evidence commitment");
    assert_eq!(
        captured_root(
            &store,
            &view,
            &InputPin {
                record: &wrong_digest,
                ..good_pin
            },
            input,
        ),
        Err(Unavailable)
    );

    // Missing evidence record refused.
    let missing_evd = RecordId::parse_any("evd_01J00000000000000000000099").unwrap();
    assert_eq!(
        captured_root(
            &store,
            &view,
            &InputPin {
                evidence: &missing_evd,
                ..good_pin
            },
            input,
        ),
        Err(Unavailable)
    );

    // Evidence bound to node 1 cannot be claimed for visible node 2.
    let other_node = node_wide(2);
    assert_eq!(
        captured_root(
            &store,
            &view,
            &InputPin {
                node: &other_node,
                ..good_pin
            },
            input,
        ),
        Err(Unavailable)
    );

    // Hidden consuming node refused even with valid evidence.
    let hidden_only_view = manifest(&g1, &snapshot, &visible[1..2], &[]);
    assert_eq!(
        captured_root(&store, &hidden_only_view, &good_pin, input),
        Err(Unavailable)
    );

    assert_eq!(store.total_record_count().unwrap(), before_count);
}
