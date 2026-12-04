//! Experimental row 5 projection (#11 owner decision of 30 November 2026):
//! task is `psyche.graph.v1` and lane is `psyche.graph_node.v1`, with no new
//! kind or prefix. `profiles/task-lane-projection/projection.v1.json` fixes
//! the mapping, the rule for Build's native IDs and an experimental graph and
//! node transition table. This test ties the file to the decoder's
//! vocabulary and checks the table's safety invariants. Negative controls
//! show that each invariant refuses a plausible wrong edit.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use psyche_core::contracts::{RecordKind, SchemaVersion, decode_document};
use psyche_core::id::RecordId;
use serde_json::{Value, json};

const PROFILE: &str = "psyche.experimental.task-lane-projection.v1";

/// The closed evidence vocabulary an edge may require. Adding a name is a
/// reviewed change to this list and to the profile README.
const EVIDENCE: [&str; 11] = [
    "approval_response",
    "cancellation_acknowledgement",
    "coven_adoption",
    "coven_non_adoption_proof",
    "coven_terminal_state",
    "dispatch_attempt",
    "evidence",
    "fresh_admission",
    "reconciliation",
    "verdict",
    "verified_nodes",
];

fn repo() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn profile() -> Value {
    let bytes =
        std::fs::read(repo().join("profiles/task-lane-projection/projection.v1.json")).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// The decoder's state vocabulary for a kind, read from its schema, which
/// the record-schema parity suite already ties to the decoder.
fn schema_states(kind: &str) -> BTreeSet<String> {
    let bytes =
        std::fs::read(repo().join(format!("schemas/psyche.{kind}.v1.schema.json"))).unwrap();
    let schema: Value = serde_json::from_slice(&bytes).unwrap();
    schema["properties"]["state"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

fn keys(value: &Value) -> BTreeSet<&str> {
    value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect()
}

fn exact_keys(value: &Value, expected: &[&str], at: &str) -> Result<(), String> {
    let found = value
        .as_object()
        .ok_or_else(|| format!("{at} is not an object"))?
        .keys()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let wanted = expected.iter().copied().collect::<BTreeSet<_>>();
    if found == wanted {
        Ok(())
    } else {
        Err(format!("{at} members {found:?}, expected {wanted:?}"))
    }
}

type Edges = BTreeMap<String, Vec<(String, Option<String>)>>;

fn edges(table: &Value) -> Result<Edges, String> {
    let mut out = Edges::new();
    for (from, list) in table["edges"].as_object().ok_or("edges is not an object")? {
        let mut targets = Vec::new();
        for edge in list
            .as_array()
            .ok_or(format!("{from} edges are not a list"))?
        {
            let object = edge
                .as_object()
                .ok_or(format!("{from} edge is not an object"))?;
            if !object
                .keys()
                .all(|k| matches!(k.as_str(), "to" | "requires_evidence" | "retained_check"))
            {
                return Err(format!("{from} edge has an unknown member"));
            }
            let to = object
                .get("to")
                .and_then(Value::as_str)
                .ok_or(format!("{from} edge has no target"))?;
            let evidence = match object.get("requires_evidence") {
                None => None,
                Some(Value::String(name)) => Some(name.clone()),
                Some(_) => return Err(format!("{from} -> {to} evidence is not a string")),
            };
            targets.push((to.to_owned(), evidence));
        }
        out.insert(from.clone(), targets);
    }
    Ok(out)
}

fn reachable(edges: &Edges, from: &str, avoiding: &[&str]) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut queue: VecDeque<String> = edges[from].iter().map(|(t, _)| t.clone()).collect();
    while let Some(state) = queue.pop_front() {
        if avoiding.contains(&state.as_str()) || !seen.insert(state.clone()) {
            continue;
        }
        queue.extend(edges[&state].iter().map(|(t, _)| t.clone()));
    }
    seen
}

fn exact_state_list(value: &Value, expected: &[&str]) -> bool {
    value.as_array().is_some_and(|listed| {
        listed.len() == expected.len()
            && expected
                .iter()
                .all(|state| listed.iter().any(|v| v.as_str() == Some(*state)))
    })
}

/// Verify all exits and their evidence for an authority-sensitive state.
fn check_dispositions(
    name: &str,
    edges: &Edges,
    state: &str,
    expected: &[(&str, Option<&str>)],
) -> Result<(), String> {
    let actual = &edges[state];
    let matches = actual.len() == expected.len()
        && expected.iter().all(|(target, evidence)| {
            actual
                .iter()
                .any(|(to, required)| to == target && required.as_deref() == *evidence)
        });
    if matches {
        Ok(())
    } else {
        Err(format!("{name} {state} disposition or evidence changed"))
    }
}

/// Every invariant one table must meet. `success` states may only be
/// entered with named evidence, and `unknown` states may only be left with
/// named evidence or for `recovery_required`.
fn check_table(
    name: &str,
    table: &Value,
    states: &BTreeSet<String>,
    success: &[&str],
) -> Result<(), String> {
    let members: &[&str] = if name == "graph_node" {
        &["initial", "terminal", "unknown", "edges"]
    } else {
        &["initial", "terminal", "edges"]
    };
    exact_keys(table, members, name)?;
    let edges = edges(table)?;
    let listed: BTreeSet<String> = edges.keys().cloned().collect();
    if &listed != states {
        return Err(format!(
            "{name} states {listed:?} differ from the decoder's {states:?}"
        ));
    }
    let (initial, final_states): (&str, &[&str]) = if name == "graph_node" {
        (
            "proposed",
            &["rejected", "skipped", "failed", "verified", "cancelled"],
        )
    } else {
        ("draft", &["rejected", "completed", "failed", "cancelled"])
    };
    if table["initial"].as_str() != Some(initial) {
        return Err(format!("{name}: initial state changed"));
    }
    if !exact_state_list(&table["terminal"], final_states) {
        return Err(format!("{name}: terminal states changed"));
    }
    let terminal: BTreeSet<String> = final_states.iter().map(|s| (*s).to_owned()).collect();
    let unknown = ["adoption_unknown", "termination_unknown"];
    if name == "graph_node" && !exact_state_list(&table["unknown"], &unknown) {
        return Err("graph_node: both indeterminate states must be listed exactly once".into());
    }
    for (from, targets) in &edges {
        let mut seen = BTreeSet::new();
        for (to, evidence) in targets {
            if !states.contains(to) {
                return Err(format!("{name} {from} -> {to}: unknown state"));
            }
            if to == initial {
                return Err(format!("{name}: initial state cannot be re-entered"));
            }
            if to == from {
                return Err(format!("{name} {from} -> {to}: self transition"));
            }
            if !seen.insert(to) {
                return Err(format!("{name} {from} -> {to}: duplicate edge"));
            }
            if let Some(evidence) = evidence
                && !EVIDENCE.contains(&evidence.as_str())
            {
                return Err(format!(
                    "{name} {from} -> {to}: unknown evidence {evidence}"
                ));
            }
            if success.contains(&to.as_str()) && evidence.is_none() {
                return Err(format!("{name} {from} -> {to}: success without evidence"));
            }
            let required_success = match (name, to.as_str()) {
                ("graph", "completed") => Some("verified_nodes"),
                ("graph_node", "adopted") => Some("coven_adoption"),
                ("graph_node", "verified") => Some("verdict"),
                _ => None,
            };
            if required_success.is_some() && required_success != evidence.as_deref() {
                return Err(format!("{name} {from} -> {to}: wrong success evidence"));
            }
            if name == "graph_node"
                && unknown.contains(&from.as_str())
                && to != "recovery_required"
                && evidence.is_none()
            {
                return Err(format!(
                    "{name} {from} -> {to}: unknown resolved without evidence"
                ));
            }
        }
        if terminal.contains(from) != targets.is_empty() {
            return Err(format!("{name} {from}: terminal iff no outgoing edge"));
        }
    }
    for state in unknown {
        if name == "graph_node" && terminal.contains(state) {
            return Err(format!("{name} {state}: an unknown state is terminal"));
        }
    }
    let from_initial = reachable(&edges, initial, &[]);
    for state in states {
        if state != initial && !from_initial.contains(state) {
            return Err(format!("{name} {state}: unreachable from {initial}"));
        }
        if !terminal.contains(state) && reachable(&edges, state, &[]).is_disjoint(&terminal) {
            return Err(format!("{name} {state}: cannot reach a terminal state"));
        }
    }
    if name == "graph_node" {
        // No redispatch without fresh admission: once dispatching, the only
        // way back to dispatching runs through `admitted`, and every edge
        // into `admitted` other than the first admission requires it.
        if reachable(&edges, "dispatching", &["admitted"]).contains("dispatching") {
            return Err("graph_node: dispatching recurs without fresh admission".into());
        }
        for (from, targets) in &edges {
            for (to, evidence) in targets {
                if to == "admitted"
                    && from != initial
                    && evidence.as_deref() != Some("fresh_admission")
                {
                    return Err(format!(
                        "graph_node {from} -> admitted without fresh admission"
                    ));
                }
                if to == "admitted" && from != initial && from != "proven_not_adopted" {
                    return Err(format!("graph_node {from}: prior non-adoption is required"));
                }
                if to == "proven_not_adopted"
                    && evidence.as_deref() != Some("coven_non_adoption_proof")
                {
                    return Err(format!(
                        "graph_node {from}: prior non-adoption evidence is required"
                    ));
                }
                if from == "recovery_required"
                    && to == "failed"
                    && evidence.as_deref() != Some("coven_terminal_state")
                {
                    return Err("graph_node recovery requires prior terminal evidence".into());
                }
                if to == "dispatching" && from != "reserved" {
                    return Err(format!(
                        "graph_node {from} -> dispatching bypasses reservation"
                    ));
                }
                if to == "dispatching" && evidence.as_deref() != Some("dispatch_attempt") {
                    return Err("graph_node: dispatch requires its canonical attempt".into());
                }
            }
        }
        check_dispositions(
            name,
            &edges,
            "dispatching",
            &[
                ("adopted", Some("coven_adoption")),
                ("adoption_unknown", None),
                ("proven_not_adopted", Some("coven_non_adoption_proof")),
            ],
        )?;
        check_dispositions(
            name,
            &edges,
            "cancelling",
            &[
                ("cancelled", Some("cancellation_acknowledgement")),
                ("termination_unknown", None),
            ],
        )?;
        check_dispositions(
            name,
            &edges,
            "adoption_unknown",
            &[
                ("adopted", Some("coven_adoption")),
                ("proven_not_adopted", Some("coven_non_adoption_proof")),
                ("recovery_required", None),
            ],
        )?;
        check_dispositions(
            name,
            &edges,
            "termination_unknown",
            &[
                ("cancelled", Some("cancellation_acknowledgement")),
                ("recovery_required", None),
            ],
        )?;
        check_dispositions(
            name,
            &edges,
            "recovery_required",
            &[
                ("proven_not_adopted", Some("coven_non_adoption_proof")),
                ("failed", Some("coven_terminal_state")),
                ("cancelled", Some("cancellation_acknowledgement")),
            ],
        )?;
    } else {
        check_dispositions(
            name,
            &edges,
            "recovery_required",
            &[
                ("running", Some("reconciliation")),
                ("failed", None),
                ("cancelled", Some("cancellation_acknowledgement")),
            ],
        )?;
        check_dispositions(
            name,
            &edges,
            "cancelling",
            &[
                ("cancelled", Some("cancellation_acknowledgement")),
                ("recovery_required", None),
            ],
        )?;
    }
    // This constraint reads retained facts in addition to a cited record.
    // Check its spelling and applicability on every edge before qualification.
    for (from, list) in table["edges"].as_object().ok_or("edges is not an object")? {
        for edge in list.as_array().ok_or("edges are not a list")? {
            let to = edge["to"].as_str().ok_or("edge has no target")?;
            let expected = required_retained_check(name, from, to);
            if edge.get("retained_check") != expected.map(|check| json!(check)).as_ref() {
                return Err(format!("{name} {from} -> {to}: retained check changed"));
            }
        }
    }
    Ok(())
}

fn check(doc: &Value) -> Result<(), String> {
    exact_keys(
        doc,
        &[
            "profile",
            "status",
            "owning_issue",
            "decision",
            "projections",
            "native_ids",
            "transitions",
        ],
        "profile",
    )?;
    if doc["profile"] != json!(PROFILE) || doc["status"] != json!("experimental") {
        return Err("profile name or status changed".into());
    }
    let projections = &doc["projections"];
    exact_keys(projections, &["task", "lane"], "projections")?;
    for (role, kind, record, extra) in [
        ("task", "graph", RecordKind::Graph, None),
        (
            "lane",
            "graph_node",
            RecordKind::GraphNode,
            Some("task_member"),
        ),
    ] {
        let entry = &projections[role];
        let mut members = vec!["schema", "record_kind", "prefix", "state_member"];
        members.extend(extra);
        exact_keys(entry, &members, role)?;
        let schema = format!("psyche.{kind}.v1");
        if entry["schema"] != json!(schema)
            || entry["record_kind"] != json!(kind)
            || entry["prefix"] != json!(record.prefix())
            || entry["state_member"] != json!("state")
            || SchemaVersion::parse(&schema).is_err()
        {
            return Err(format!("{role} does not project onto {schema}"));
        }
    }
    if projections["lane"]["task_member"] != json!("graph_id") {
        return Err("lane does not name its task through graph_id".into());
    }
    let native = &doc["native_ids"];
    exact_keys(
        native,
        &[
            "max_bytes",
            "must_not_parse_as_psyche_id",
            "replaces_psyche_id",
            "owner",
        ],
        "native_ids",
    )?;
    if native["owner"] != json!("row 16 (Psyche Build, product-local)") {
        return Err("native ID owner changed".into());
    }
    if native["max_bytes"] != json!(255)
        || native["must_not_parse_as_psyche_id"] != json!(true)
        || native["replaces_psyche_id"] != json!(false)
    {
        return Err("native IDs may replace or impersonate Psyche IDs".into());
    }
    let transitions = &doc["transitions"];
    exact_keys(transitions, &["graph", "graph_node"], "transitions")?;
    check_table(
        "graph",
        &transitions["graph"],
        &schema_states("graph"),
        &["completed"],
    )?;
    check_table(
        "graph_node",
        &transitions["graph_node"],
        &schema_states("graph_node"),
        &["verified", "adopted"],
    )
}

#[test]
fn the_profile_meets_every_invariant() {
    assert_eq!(check(&profile()), Ok(()));
}

#[test]
fn every_listed_state_decodes_in_its_projected_kind() {
    let doc = profile();
    for (kind, vector) in [
        ("graph", "psyche.graph.v1.json"),
        ("graph_node", "psyche.graph_node.v1.json"),
    ] {
        let bytes = std::fs::read(
            repo()
                .join("crates/psyche-core/tests/fixtures/vectors")
                .join(vector),
        )
        .unwrap();
        let mut value: Value = serde_json::from_slice(&bytes).unwrap();
        for state in keys(&doc["transitions"][kind]["edges"]) {
            value["state"] = json!(state);
            let mutated = serde_json::to_vec(&value).unwrap();
            assert!(decode_document(&mutated).is_ok(), "{kind} state {state}");
        }
    }
}

#[test]
fn native_ids_in_the_examples_never_parse_as_psyche_ids() {
    for native in ["build-task:42", "lane/7", "task_01J00000000000000000000001"] {
        assert!(RecordId::parse_any(native).is_err(), "{native}");
    }
    // A string that does parse as a Psyche ID cannot be a native ID.
    assert!(RecordId::parse_any("grf_01J00000000000000000000001").is_ok());
}

/// Aggregate and per-attempt checks apply to every applicable edge,
/// including edges that carry a separate verdict or acknowledgement.
#[test]
fn terminal_and_reconciliation_edges_have_their_retained_checks() {
    let doc = profile();
    for (kind, table) in doc["transitions"].as_object().unwrap() {
        for (from, list) in table["edges"].as_object().unwrap() {
            for edge in list.as_array().unwrap() {
                let to = edge["to"].as_str().unwrap();
                let expected = required_retained_check(kind, from, to);
                assert_eq!(
                    edge["retained_check"].as_str(),
                    expected,
                    "{kind} {from} -> {to}"
                );
            }
        }
    }
}

fn required_retained_check(kind: &str, from: &str, to: &str) -> Option<&'static str> {
    match (kind, from, to) {
        ("graph_node", _, "failed") => Some("adopted_attempt_terminal"),
        ("graph_node", _, "dispatching") => Some("task_open_for_dispatch"),
        ("graph", _, "failed") => Some("dispatched_attempts_disposed"),
        ("graph", _, "cancelled") => Some("dispatched_attempts_acknowledged"),
        ("graph", "recovery_required", "running") => Some("completed_reconciliation"),
        _ => None,
    }
}

/// Each edit below is plausible and each must be refused with the named
/// invariant, so the checker cannot silently pass a weakened table.
#[test]
fn weakened_tables_are_refused() {
    type Edit = fn(&mut Value);
    let cases: [(&str, Edit); 42] = [
        ("retained check changed", |d| {
            d["transitions"]["graph_node"]["edges"]["waiting_approval"][2]
                .as_object_mut()
                .unwrap()
                .remove("retained_check");
        }),
        ("retained check changed", |d| {
            d["transitions"]["graph"]["edges"]["recovery_required"][1]["retained_check"] =
                json!("dispatched_attempts_acknowledged");
        }),
        ("retained check changed", |d| {
            d["transitions"]["graph"]["edges"]["cancelling"][0]
                .as_object_mut()
                .unwrap()
                .remove("retained_check");
        }),
        ("retained check changed", |d| {
            d["transitions"]["graph"]["edges"]["recovery_required"][0]
                .as_object_mut()
                .unwrap()
                .remove("retained_check");
        }),
        ("retained check changed", |d| {
            d["transitions"]["graph_node"]["edges"]["reserved"][0]
                .as_object_mut()
                .unwrap()
                .remove("retained_check");
        }),
        ("self transition", |d| {
            d["transitions"]["graph"]["edges"]["running"]
                .as_array_mut()
                .unwrap()
                .push(json!({"to":"running"}));
        }),
        ("duplicate edge", |d| {
            d["transitions"]["graph"]["edges"]["draft"]
                .as_array_mut()
                .unwrap()
                .push(json!({"to":"admitted"}));
        }),
        ("unknown state", |d| {
            d["transitions"]["graph"]["edges"]["draft"][0]["to"] = json!("other");
        }),
        ("unreachable from draft", |d| {
            d["transitions"]["graph"]["edges"]["draft"]
                .as_array_mut()
                .unwrap()
                .retain(|edge| edge["to"] != "rejected");
        }),
        ("unknown member", |d| {
            d["transitions"]["graph"]["edges"]["draft"][0]["extra"] = json!(true);
        }),
        ("profile name or status changed", |d| {
            d["status"] = json!("stable");
        }),
        ("lane does not name its task", |d| {
            d["projections"]["lane"]["task_member"] = json!("id");
        }),
        ("initial state changed", |d| {
            d["transitions"]["graph"]["initial"] = json!("running");
        }),
        ("may replace or impersonate", |d| {
            d["native_ids"]["max_bytes"] = json!(256);
        }),
        ("may replace or impersonate", |d| {
            d["native_ids"]["must_not_parse_as_psyche_id"] = json!(false);
        }),
        ("dispatching recurs without fresh admission", |d| {
            d["transitions"]["graph_node"]["edges"]["adoption_unknown"]
                .as_array_mut()
                .unwrap()
                .push(json!({"to": "dispatching", "requires_evidence": "reconciliation"}));
        }),
        ("-> admitted without fresh admission", |d| {
            d["transitions"]["graph_node"]["edges"]["proven_not_adopted"][0] =
                json!({"to": "admitted"});
        }),
        ("prior non-adoption is required", |d| {
            d["transitions"]["graph_node"]["edges"]["recovery_required"][0] =
                json!({"to": "admitted", "requires_evidence": "fresh_admission"});
        }),
        ("prior non-adoption evidence is required", |d| {
            d["transitions"]["graph_node"]["edges"]["recovery_required"][0] =
                json!({"to": "proven_not_adopted", "requires_evidence": "evidence"});
        }),
        ("prior terminal evidence", |d| {
            d["transitions"]["graph_node"]["edges"]["recovery_required"][1] =
                json!({"to": "failed"});
        }),
        ("recovery_required disposition", |d| {
            d["transitions"]["graph_node"]["edges"]["recovery_required"]
                .as_array_mut()
                .unwrap()
                .push(json!({"to": "running"}));
        }),
        ("recovery_required disposition", |d| {
            d["transitions"]["graph_node"]["edges"]["recovery_required"][2] =
                json!({"to": "cancelled"});
        }),
        ("wrong success evidence", |d| {
            d["transitions"]["graph_node"]["edges"]["adoption_unknown"][0] =
                json!({"to": "adopted", "requires_evidence": "evidence"});
        }),
        ("termination_unknown disposition", |d| {
            d["transitions"]["graph_node"]["edges"]["termination_unknown"][0] =
                json!({"to": "cancelled", "requires_evidence": "evidence"});
        }),
        ("dispatch requires its canonical attempt", |d| {
            d["transitions"]["graph_node"]["edges"]["reserved"][0] = json!({"to": "dispatching"});
        }),
        ("dispatching disposition", |d| {
            d["transitions"]["graph_node"]["edges"]["dispatching"]
                .as_array_mut()
                .unwrap()
                .push(json!({"to":"running"}));
        }),
        ("cancelling disposition", |d| {
            d["transitions"]["graph_node"]["edges"]["cancelling"][0]["requires_evidence"] =
                json!("evidence");
        }),
        ("graph recovery_required disposition", |d| {
            d["transitions"]["graph"]["edges"]["recovery_required"][0]["requires_evidence"] =
                json!("evidence");
        }),
        ("initial state cannot be re-entered", |d| {
            d["transitions"]["graph"]["edges"]["running"]
                .as_array_mut()
                .unwrap()
                .push(json!({"to":"draft"}));
        }),
        ("native ID owner", |d| {
            d["native_ids"]["owner"] = json!("transport");
        }),
        ("wrong success evidence", |d| {
            let edge = d["transitions"]["graph"]["edges"]["running"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|edge| edge["to"] == "completed")
                .unwrap();
            edge["requires_evidence"] = json!("verdict");
        }),
        ("terminal states changed", |d| {
            d["transitions"]["graph_node"]["terminal"]
                .as_array_mut()
                .unwrap()
                .retain(|terminal| terminal != "failed");
        }),
        ("bypasses reservation", |d| {
            d["transitions"]["graph_node"]["edges"]["ready"]
                .as_array_mut()
                .unwrap()
                .push(json!({"to": "dispatching"}));
        }),
        ("success without evidence", |d| {
            d["transitions"]["graph_node"]["edges"]["awaiting_verification"][0] =
                json!({"to": "verified"});
        }),
        ("unknown resolved without evidence", |d| {
            d["transitions"]["graph_node"]["edges"]["termination_unknown"][0] =
                json!({"to": "cancelled"});
        }),
        ("success without evidence", |d| {
            d["transitions"]["graph_node"]["edges"]["adoption_unknown"][0] =
                json!({"to": "adopted"});
        }),
        ("terminal iff no outgoing edge", |d| {
            d["transitions"]["graph"]["edges"]["completed"] = json!([{"to": "running"}]);
        }),
        ("differ from the decoder", |d| {
            d["transitions"]["graph"]["edges"]["paused"] = json!([]);
        }),
        ("unknown evidence", |d| {
            d["transitions"]["graph"]["edges"]["cancelling"][0] =
                json!({"to": "cancelled", "requires_evidence": "operator_says_so"});
        }),
        ("cannot reach a terminal state", |d| {
            // Two waiting states that only lead to each other.
            d["transitions"]["graph"]["edges"]["waiting_approval"] =
                json!([{"to": "waiting_evidence"}]);
            d["transitions"]["graph"]["edges"]["waiting_evidence"] =
                json!([{"to": "waiting_approval"}]);
        }),
        ("may replace or impersonate", |d| {
            d["native_ids"]["replaces_psyche_id"] = json!(true);
        }),
        ("does not project onto", |d| {
            d["projections"]["lane"]["prefix"] = json!("lan_");
        }),
    ];
    for (expected, edit) in cases {
        let mut doc = profile();
        edit(&mut doc);
        let error = check(&doc).expect_err(expected);
        assert!(error.contains(expected), "{expected}: got {error}");
    }
}

#[test]
fn node_recovery_needs_a_proven_old_disposition_before_fresh_admission() {
    let doc = profile();
    let edges = edges(&doc["transitions"]["graph_node"]).unwrap();
    assert!(!reachable(&edges, "recovery_required", &["proven_not_adopted"]).contains("admitted"));
    assert!(edges["recovery_required"].contains(&(
        "proven_not_adopted".to_owned(),
        Some("coven_non_adoption_proof".to_owned())
    )));
    assert!(
        edges["recovery_required"]
            .contains(&("failed".to_owned(), Some("coven_terminal_state".to_owned())))
    );
}

#[test]
fn the_two_indeterminate_states_are_required() {
    let mut doc = profile();
    doc["transitions"]["graph_node"]["unknown"] = json!(["adoption_unknown"]);
    let error = check(&doc).expect_err("both indeterminate states must be covered");
    assert!(error.contains("indeterminate states"));
}

#[test]
fn dispatch_names_the_attempt_and_planning_does_not_claim_one() {
    let doc = profile();
    let edges = edges(&doc["transitions"]["graph_node"]).unwrap();
    assert!(edges["reserved"].contains(&(
        "dispatching".to_owned(),
        Some("dispatch_attempt".to_owned())
    )));
    assert!(edges["proposed"].contains(&("admitted".to_owned(), None)));
}

/// The compiled table that `psyche-store` enforces equals the profile, edge
/// for edge and evidence for evidence (#87 item C).
#[test]
fn the_compiled_table_equals_the_profile() {
    use psyche_core::contracts::SchemaKind;
    use psyche_core::contracts::transition_table::{
        GRAPH_EDGES, NODE_EDGES, TransitionEvidence, initial_state, transition_edge,
    };
    let doc = profile();
    for (kind, name, compiled) in [
        (SchemaKind::Graph, "graph", GRAPH_EDGES.as_slice()),
        (SchemaKind::GraphNode, "graph_node", NODE_EDGES.as_slice()),
    ] {
        let table = &doc["transitions"][name];
        assert_eq!(initial_state(kind), table["initial"].as_str(), "{name}");
        let from_profile: BTreeSet<(String, String, Option<String>)> = edges(table)
            .unwrap()
            .into_iter()
            .flat_map(|(from, targets)| {
                targets
                    .into_iter()
                    .map(move |(to, evidence)| (from.clone(), to, evidence))
            })
            .collect();
        let from_code: BTreeSet<(String, String, Option<String>)> = compiled
            .iter()
            .map(|edge| {
                (
                    edge.from.to_owned(),
                    edge.to.to_owned(),
                    edge.evidence.map(|e| e.as_str().to_owned()),
                )
            })
            .collect();
        assert_eq!(from_code, from_profile, "{name}");
        for edge in compiled {
            let declared = table["edges"][edge.from]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["to"] == edge.to)
                .unwrap();
            let guard =
                psyche_core::contracts::transition_table::retained_check(kind, edge.from, edge.to);
            assert_eq!(
                guard.map(|rule| rule.as_str()),
                declared["retained_check"].as_str(),
                "{name} {} -> {}",
                edge.from,
                edge.to
            );
        }

        assert_eq!(compiled.len(), from_profile.len(), "{name}: duplicate edge");
        for (from, to, _) in &from_profile {
            assert!(transition_edge(kind, from, to).is_some());
        }
        assert!(transition_edge(kind, "completed", "running").is_none());
    }
    assert!(transition_edge(SchemaKind::Intent, "draft", "admitted").is_none());
    assert_eq!(
        TransitionEvidence::ALL.map(TransitionEvidence::as_str),
        EVIDENCE
    );
}
