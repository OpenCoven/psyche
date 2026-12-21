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
