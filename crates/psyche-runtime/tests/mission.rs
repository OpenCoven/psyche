//! Negative controls for the read-only mission boundary.
#![allow(clippy::unwrap_used)]
use psyche_runtime::automation::mission::{Plan, Refusal, prepare};
use serde_json::json;

fn mission_home() -> tempfile::TempDir {
    let mut home = tempfile::Builder::new();
    home.prefix("psyche-mission-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        home.permissions(std::fs::Permissions::from_mode(0o700));
    }
    home.tempdir().unwrap()
}

fn plan() -> Plan {
    let hash = format!("sha256:{}", "1".repeat(64));
    serde_json::from_value(json!({
        "profile":"psyche.mission.v1","citation":"evd_01J00000000000000000000005",
        "graph":"grf_01J00000000000000000000001",
        "implementer":"nod_01J00000000000000000000002",
        "reviewer":"nod_01J00000000000000000000003",
        "attempt":"att_01J00000000000000000000004",
        "base":hash,"verifier":hash,"placement":hash,"producer_pin":hash
    }))
    .unwrap()
}

#[test]
fn absent_is_not_an_empty_mission() {
    let root = mission_home();
    let db = root.path().join("missing.sqlite3");
    assert_eq!(prepare(&db, &plan()), Err(Refusal::Missing));
    assert!(!db.exists());
}

#[test]
fn wrong_version_and_self_review_fail_before_storage() {
    let mut p = plan();
    p.profile = "psyche.mission.v2".into();
    assert_eq!(prepare("missing".as_ref(), &p), Err(Refusal::Unsupported));
    p.profile = "psyche.mission.v1".into();
    p.reviewer = p.implementer.clone();
    assert_eq!(prepare("missing".as_ref(), &p), Err(Refusal::Conflict));
}

use psyche_core::{
    contracts::{SchemaKind, decode_document},
    digest::{Sha256Digest, digest},
    id::RecordId,
};
use psyche_runtime::automation::mission::{invocation, recover};
use psyche_store::{Store, Transition};
use serde_json::Value;
use std::path::Path;
use time::OffsetDateTime;

// Test inputs only. No producer or test controller is trusted by recovery.
fn seed(db: &Path, p: &Plan, change: impl FnOnce(&mut [Value])) {
    let principal = "principal:fixture";
    let created = "2026-08-01T00:00:00Z";
    let intent = "int_01J00000000000000000000001";
    let budget = "bud_01J00000000000000000000001";
    let delegation = "dlg_01J00000000000000000000001";
    let snapshots = [
        "ids_01J00000000000000000000001",
        "ids_01J00000000000000000000002",
    ];
    let constraints = json!({"base":p.base,"placement":p.placement,"verifier":p.verifier,
        "operation":"propose-then-review","application":false});
    let required = json!(["measurement", "independent_review", "owner_acceptance"]);
    let objective = "private bounded objective";
    let request = digest(&"request").unwrap();
    let mut records = vec![
        json!({"schema_version":"psyche.intent.v1","intent_id":intent,"principal_id":principal,
           "familiar_snapshot_id":snapshots[0],"project_id":"project:test","requested_outcome":objective,
           "constraints":constraints,"required_evidence":required,"surface_event_id":null,"created_at":created,
           "digest":digest(&(objective,&constraints,&required)).unwrap()}),
        json!({"schema_version":"psyche.graph.v1","graph_id":p.graph,"root_intent_id":intent,
           "owner_principal_id":principal,"policy_revision":"review","state":"draft","version":1}),
        json!({"schema_version":"psyche.budget.v1","budget_id":budget,"graph_id":p.graph,
           "resource_class":"review_pair","limit":1,"reserved":1,"released":0,"consumed":0}),
        json!({"schema_version":"psyche.delegation.v1","delegation_id":delegation,"parent_node_id":p.implementer,
           "child_node_id":p.reviewer,"budget_id":budget,"scope_digest":digest(&constraints).unwrap(),
           "evidence_scope_digest":digest(&required).unwrap(),"cancellation_policy":"cascade"}),
        json!({"schema_version":"psyche.execution_binding.v1","attempt_id":p.attempt,"revision":1,
           "revision_created_at":created,"familiar_snapshot_id":snapshots[0],"project_id":"project:test",
           "request_id":"req_01J00000000000000000000001","request_digest":request,"request_created_at":created,
           "request_valid_until":"2026-08-01T00:05:00Z","coven_contract_version":"coven.psyche.role-catalog.v3",
           "adoption_state":"not_submitted","cancellation_state":"not_requested","termination_request":null,
           "termination_reason_code":null,"cancellation_acknowledgement":null,"cancellation_unresolved":null}),
        json!({"schema_version":"psyche.evidence.v1","evidence_id":p.citation,"node_id":p.implementer,
           "attempt_id":p.attempt,"content_digest":request,"producer":"psyche","collection_method":"psyche.mission.dispatch.v1",
           "media_type":"application/json","size":9,"created_at":created,"retention_policy":"mission"}),
    ];
    for (index, id) in [&p.implementer, &p.reviewer].into_iter().enumerate() {
        let name = ["builder", "examiner"][index];
        records.push(json!({"schema_version":"psyche.identity_snapshot.v1","snapshot_id":snapshots[index],
            "familiar_id":name,"principal_id":principal,"revision":1,"identity_digest":digest(&name).unwrap(),
            "declaration_digest":request,"identity_file_digest":request,"soul_digest":request,"role_skill_digest":request,
            "provenance":{"familiar_home_id":name,"resolver_version":"test"},"resolved_at":created}));
        records.push(json!({"schema_version":"psyche.graph_node.v1","node_id":id,"graph_id":p.graph,
            "familiar_snapshot_id":snapshots[index],"dependencies":if index==0{json!([])}else{json!([p.implementer])},
            "delegation_id":(index==1).then_some(delegation),"budget_id":budget,"required_evidence":required,
            "state":"proposed","version":1}));
    }
    change(&mut records);
    let mut s = Store::open(db).unwrap();
    for record in records {
        let doc = decode_document(&serde_json::to_vec(&record).unwrap()).unwrap();
        s.insert(&doc).unwrap();
    }
    for (kind, id, states) in [
        (
            SchemaKind::Graph,
            &p.graph,
            vec!["draft", "admitted", "running"],
        ),
        (
            SchemaKind::GraphNode,
            &p.reviewer,
            vec!["proposed", "admitted", "blocked"],
        ),
        (
            SchemaKind::GraphNode,
            &p.implementer,
            vec!["proposed", "admitted", "ready", "reserved", "dispatching"],
        ),
    ] {
        let mut previous = None;
        for (n, state) in states.into_iter().enumerate() {
            let mut t = Transition::new(
                kind,
                id.clone(),
                n as u64 + 1,
                previous,
                state.into(),
                OffsetDateTime::now_utc(),
            )
            .unwrap();
            if state == "dispatching" {
                t = t.with_evidence(p.citation.clone()).unwrap();
            }
            s.append_transition(&t).unwrap();
            previous = Some(state.into());
        }
    }
    assert!(s.audit_transitions().unwrap().is_empty());
}

#[test]
fn original_graph_and_attempt_survive_reopen_without_producer_authority() {
    let dir = mission_home();
    let db = dir.path().join("mission.sqlite3");
    let p = plan();
    seed(&db, &p, |_| {});
    let anchor = prepare(&db, &p).unwrap();
    assert_eq!(anchor, prepare(&db, &p).unwrap());
    assert!(invocation(&anchor).starts_with("psyche.mission.v1:sha256:"));
    let trust = serde_json::from_value(json!({"pins":[],"allowFresh":false})).unwrap();
    let observe = |a: &Sha256Digest, tip: Option<&Sha256Digest>| {
        recover(&db, dir.path(), &p, a, &trust, "absent", tip)
    };
    let view = observe(&anchor, None).unwrap();
    assert_eq!(view["task"], json!(p.graph));
    assert_ne!(view["intent"], view["task"]);
    assert_eq!(view["authority"], "none");
    assert_eq!(view["producerEvidence"]["status"], "unobserved");
    assert_eq!(view["disposition"], "indeterminate");
    assert!(!view.to_string().contains("private bounded objective"));
    let tip = serde_json::from_value(view["checkpoint"].clone()).unwrap();
    assert_eq!(observe(&anchor, Some(&tip)).unwrap(), view);
    assert_eq!(observe(&anchor, Some(&anchor)), Err(Refusal::Stale));
    assert_eq!(observe(&tip, None), Err(Refusal::Conflict));
    assert!(!dir.path().join("automation.sqlite3").exists());
    let s = Store::open(&db).unwrap();
    assert_eq!(s.total_record_count().unwrap(), 10);
    assert_eq!(s.count_transitions().unwrap(), 11);
}

#[test]
fn substitutions_do_not_rebind_the_original() {
    let dir = mission_home();
    let db = dir.path().join("mission.sqlite3");
    let p = plan();
    seed(&db, &p, |_| {});
    for key in ["base", "placement", "verifier"] {
        let mut changed = serde_json::to_value(&p).unwrap();
        changed[key] = json!(digest(&key).unwrap());
        assert_eq!(
            prepare(&db, &serde_json::from_value(changed).unwrap()),
            Err(Refusal::Conflict)
        );
    }
    let mut other = p.clone();
    other.graph = RecordId::parse_any("int_01J00000000000000000000001").unwrap();
    assert_eq!(prepare(&db, &other), Err(Refusal::Conflict));
    other = p.clone();
    other.attempt = RecordId::parse_any("att_01J00000000000000000000099").unwrap();
    assert_eq!(prepare(&db, &other), Err(Refusal::Missing));
    for (n, (row, field, value)) in [
        (1, "owner_principal_id", "other"),
        (3, "parent_node_id", p.reviewer.as_str()),
        (4, "project_id", "other"),
        (8, "familiar_id", "builder"),
        (5, "collection_method", "other"),
        (5, "producer", "other"),
        (5, "media_type", "text/plain"),
        (0, "requested_outcome", "different objective"),
    ]
    .into_iter()
    .enumerate()
    {
        let bad = dir.path().join(format!("bad{n}.sqlite3"));
        seed(&bad, &p, |docs| docs[row][field] = json!(value));
        assert_eq!(prepare(&bad, &p), Err(Refusal::Conflict));
    }
}
