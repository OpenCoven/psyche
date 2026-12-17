//! The signed packet path and results of `coven.psyche.role-catalog.v2` (#157).
//!
//! Admission runs only after both producer signatures verify, against the
//! capabilities the signed binding grants. The binding must commit this
//! profile's descriptor under `role-catalog.2`. Every admission refusal is
//! `grant_denied` at this boundary; the exact denial codes are covered by
//! `role_review_profile.rs`.
//!
//! The result is recomputed from the signed packet. The aggregate succeeds only
//! when the reviewer approved the implementer's exact proposal digest. An empty
//! proposal is rejected: the reviewer lane fails with `review_rejected` and the
//! aggregate names the reviewer as the failed dependency.
#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use psyche_core::digest::canonical_bytes;
use psyche_coven::automation::role_review::{
    DESCRIPTOR_VERSION, LANE_OUTCOME, PROFILE, RESULT, REVIEW_REJECTED,
};
use psyche_coven::automation::{Error, Packet, Trust};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const BINDING: &str = "opencoven:coven-automations-authority-binding:v1";
const INVOCATION: &str = "opencoven:coven-psyche-invocation:v1";
const CATALOG_V1: &str = "sha256:82a3236df417fa7dfa109838c7af48ceebe76aaa0528361a09f32b40e637e19e";
const CATALOG_V2: &str = "sha256:d4a8dc99c987a9fddbc267b1682d3b20c1b0cc0d65b15e877329d89b12acedf1";
/// Role pins, as recorded in `profiles/orchestration-roles/README.md`.
const IMPLEMENTER_V1: &str =
    "sha256:a26367d4acffe61019221a89b7fc149a0cba1fd7e812a53b30cc48fd901c1d09";
const REVIEWER_V1: &str = "sha256:232266dbd48771a7920d0e872548663faf5c4ffbd032b904295d7478fea931f0";
/// Pin of the admitted working pair below, checked independently in `admitted_set()`.
const PAIR_ADMITTED: &str =
    "sha256:185f50afb938f724313ebec66e12fb6e9f003599a323a0ceb881fce33557d011";

fn fixture() -> Value {
    serde_json::from_slice(include_bytes!("fixtures/automation/paired.json")).unwrap()
}

fn now() -> OffsetDateTime {
    OffsetDateTime::parse("2026-09-03T12:01:00Z", &Rfc3339).unwrap()
}

fn trust() -> Trust {
    serde_json::from_value(json!({"pins": [fixture()["pin"]]})).unwrap()
}

/// The fixture seed is intentionally public. No production key enters tests.
fn key() -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&Sha256::digest(
        b"public synthetic OpenCoven paired automation v1 fixture",
    ))
    .unwrap()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn seal(v: &mut Value, domain: &str) {
    let obj = v.as_object_mut().unwrap();
    let mut integrity = obj.remove("integrity").unwrap();
    let mut auth = obj.remove("authentication").unwrap();
    let digest = Sha256::new()
        .chain_update(domain)
        .chain_update([0])
        .chain_update(canonical_bytes(v).unwrap())
        .finalize();
    integrity["value"] = json!(hex(&digest));
    auth["signedDigest"] = json!(hex(&digest));
    auth["signature"] = json!(hex(key().sign(&digest).as_ref()));
    v["integrity"] = integrity;
    v["authentication"] = auth;
}

fn sign(packet: &mut Value) {
    seal(&mut packet["executionBinding"], BINDING);
    let b = &packet["executionBinding"];
    let mut i = packet["invocation"].clone();
    for k in [
        "automationId",
        "automationRevision",
        "definitionDigest",
        "occurrenceId",
        "occurrenceFenceGeneration",
        "runId",
        "attemptId",
        "attemptNumber",
    ] {
        i[k] = b["base"][k].clone();
    }
    i["invocationKey"] = b["base"]["adoptionKey"].clone();
    i["bindingDigest"] = json!(format!(
        "sha256:{}",
        b["integrity"]["value"].as_str().unwrap()
    ));
    i["requestDigest"] = json!(format!(
        "sha256:{}",
        hex(&Sha256::digest(
            canonical_bytes(&packet["request"]).unwrap()
        ))
    ));
    seal(&mut i, INVOCATION);
    packet["invocation"] = i;
}

fn worker(role: &str, id: &str, nibble: char) -> Value {
    json!({"role": role, "id": id,
        "executableDigest": format!("sha256:{}", nibble.to_string().repeat(64)),
        "familiarRestriction": "unrestricted"})
}

fn enrollment() -> Value {
    json!({"catalogDigest": CATALOG_V2,
        "workers": [worker("implementer", "worker-implementer", 'a'), worker("reviewer", "worker-reviewer", 'b')]})
}

/// The descriptor Coven must sign, written out independently of the code under test.
fn descriptor(enrollment: &Value) -> Value {
    let workers = enrollment["workers"].as_array().unwrap();
    let entry = |role: &str| workers.iter().find(|w| w["role"] == role).unwrap();
    let enrolled = |w: &Value| json!({"id": w["id"], "executableDigest": w["executableDigest"]});
    json!({
        "profile": PROFILE, "runtime": "psyche", "operation": "propose-then-review",
        "maxTextBytes": 4096, "catalogDigest": CATALOG_V2,
        "workers": [
            {"role": "implementer", "enrollment": enrolled(entry("implementer")),
             "capabilities": ["analysis.read"],
             "scopes": [{"kind":"filesystem","root":"project","path":"psyche-input.txt","access":"read","recursive":false}]},
            {"role": "reviewer", "enrollment": enrolled(entry("reviewer")),
             "capabilities": [], "scopes": []}
        ]
    })
}

/// The admitted set of the working pair, written out independently of the code under test.
fn admitted_set() -> Value {
    json!({
        "schema_version": "psyche.experimental.role_assignment.v1",
        "catalog_digest": CATALOG_V2,
        "assignments": [
            {"role": "implementer", "role_version": 1, "role_digest": IMPLEMENTER_V1,
             "enrollment": "worker-implementer",
             "effective_grant": {"capabilities": ["analysis.read"], "scope": "signed_input_read"}},
            {"role": "reviewer", "role_version": 1, "role_digest": REVIEWER_V1,
             "enrollment": "worker-reviewer",
             "effective_grant": {"capabilities": [], "scope": "none"}}
        ]
    })
}

/// A packet of this profile built from the signed fixture. `edit` runs before signing.
fn packet_with(text: &str, edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut packet = fixture()["receipt"]["packet"].clone();
    packet["request"] = json!({"profile": PROFILE, "operation": "propose-then-review",
        "text": text, "catalogDigest": CATALOG_V2});
    packet["invocation"]["profile"] = json!(PROFILE);
    packet["invocation"]["workerEnrollment"] = enrollment();
    let runtime = &mut packet["executionBinding"]["runtime"];
    runtime["descriptorVersion"] = json!(DESCRIPTOR_VERSION);
    runtime["descriptorDigest"]["value"] = json!(hex(&Sha256::digest(
        canonical_bytes(&descriptor(&enrollment())).unwrap()
    )));
    edit(&mut packet);
    sign(&mut packet);
    serde_json::to_vec(&packet).unwrap()
}

fn packet(edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    packet_with("public proposal", edit)
}

/// One change to a packet before it is signed.
type Edit = Box<dyn FnOnce(&mut Value)>;

fn verify(bytes: &[u8]) -> Result<Packet, Error> {
    Packet::verify(bytes, &trust(), now())
}

/// Recomputes the binding's descriptor digest for a changed enrollment.
fn commit_descriptor(packet: &mut Value) {
    let descriptor = descriptor(&packet["invocation"]["workerEnrollment"]);
    packet["executionBinding"]["runtime"]["descriptorDigest"]["value"] =
        json!(hex(&Sha256::digest(canonical_bytes(&descriptor).unwrap())));
}

#[test]
fn the_public_seed_is_the_fixture_pin() {
    let der = fixture()["pin"]["publicKeyDerHex"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(der.ends_with(&hex(key().public_key().as_ref())));
}

#[test]
fn a_signed_packet_admits_the_working_pair() {
    let packet = verify(&packet(|_| {})).unwrap();
    let admitted = packet.role_review().expect("working-role admission");
    assert_eq!(admitted.catalog.catalog_digest().as_str(), CATALOG_V2);
    assert_eq!(
        String::from_utf8(admitted.assignments.canonical_bytes().unwrap()).unwrap(),
        String::from_utf8(canonical_bytes(&admitted_set()).unwrap()).unwrap()
    );
    assert_eq!(wire_digest(&admitted_set()), PAIR_ADMITTED);
    assert_eq!(admitted.admitted_digest().unwrap().as_str(), PAIR_ADMITTED);
    assert_eq!(admitted.enrollment, enrollment());
    // Not a pair packet and not a catalog v1 packet.
    assert!(packet.workers().is_none());
    assert!(packet.pair_profile().is_none());
    assert!(packet.expected_digest().is_none());
    assert!(packet.role_catalog().is_none());
}

#[test]
fn a_self_review_an_unknown_role_and_a_widened_grant_are_each_refused() {
    let cases: Vec<Edit> = vec![
        // Self-review: one enrollment in both roles, with a descriptor that commits it.
        Box::new(|p| {
            p["invocation"]["workerEnrollment"]["workers"][1]["id"] = json!("worker-implementer");
            p["invocation"]["workerEnrollment"]["workers"][1]["executableDigest"] =
                json!(format!("sha256:{}", "a".repeat(64)));
            commit_descriptor(p);
        }),
        // Unknown roles, including catalog v1's.
        Box::new(|p| {
            p["invocation"]["workerEnrollment"]["workers"][1]["role"] = json!("approver");
        }),
        Box::new(|p| {
            p["invocation"]["workerEnrollment"]["workers"][0]["role"] = json!("digest");
        }),
        // A catalog this profile does not admit, catalog v1 included.
        Box::new(|p| {
            p["request"]["catalogDigest"] = json!(CATALOG_V1);
            p["invocation"]["workerEnrollment"]["catalogDigest"] = json!(CATALOG_V1);
        }),
        // A reviewer with no implementer, a missing bound and an uninterpretable bound.
        Box::new(|p| {
            p["invocation"]["workerEnrollment"]["workers"]
                .as_array_mut()
                .unwrap()
                .remove(0);
        }),
        Box::new(|p| {
            p["invocation"]["workerEnrollment"]["workers"][1]
                .as_object_mut()
                .unwrap()
                .remove("familiarRestriction");
        }),
        Box::new(|p| {
            p["invocation"]["workerEnrollment"]["workers"][0]["familiarRestriction"] =
                json!("restricted");
        }),
        // A widened grant: a descriptor that gives the reviewer the implementer's read.
        Box::new(|p| {
            let mut wide = descriptor(&p["invocation"]["workerEnrollment"]);
            wide["workers"][1]["capabilities"] = json!(["analysis.read"]);
            wide["workers"][1]["scopes"] = wide["workers"][0]["scopes"].clone();
            p["executionBinding"]["runtime"]["descriptorDigest"]["value"] =
                json!(hex(&Sha256::digest(canonical_bytes(&wide).unwrap())));
        }),
        // A widened grant on the binding itself.
        Box::new(|p| {
            let wide = json!(["analysis.read", "artifact.write"]);
            p["executionBinding"]["capabilities"]["requested"] = wide.clone();
            p["executionBinding"]["capabilities"]["granted"] = wide.clone();
            p["executionBinding"]["runtime"]["capabilities"] = wide;
        }),
    ];
    for (index, edit) in cases.into_iter().enumerate() {
        let got = verify(&packet(edit)).map(|_| ());
        assert!(matches!(got, Err(Error::Grant)), "case {index}: {got:?}");
    }
}

#[test]
fn an_enrollment_or_request_outside_the_profile_is_an_invalid_packet() {
    let cases: Vec<Edit> = vec![
        // A worker cannot carry its own grant.
        Box::new(|p| {
            p["invocation"]["workerEnrollment"]["workers"][1]["grant"] = json!(["analysis.read"]);
        }),
        // The pair's enrollment shape is not this profile's.
        Box::new(|p| {
            p["invocation"]["workerEnrollment"] = json!({
                "digest": {"id": "worker-implementer", "executableDigest": format!("sha256:{}", "a".repeat(64))},
                "verifier": {"id": "worker-reviewer", "executableDigest": format!("sha256:{}", "b".repeat(64))}
            });
        }),
        Box::new(|p| {
            p["request"]["expectedDigest"] = json!(CATALOG_V2);
        }),
        // An implementer with no reviewer is not this profile's enrollment: nothing would
        // gate the proposal.
        Box::new(|p| {
            p["invocation"]["workerEnrollment"]["workers"]
                .as_array_mut()
                .unwrap()
                .remove(1);
        }),
        // Neither role-catalog profile runs the other's operation.
        Box::new(|p| {
            p["request"]["operation"] = json!("sha256-then-verify");
        }),
        Box::new(|p| {
            p["executionBinding"]["capabilities"]["granted"] = json!(7);
        }),
    ];
    for (index, edit) in cases.into_iter().enumerate() {
        let got = verify(&packet(edit)).map(|_| ());
        assert!(matches!(got, Err(Error::Invalid)), "case {index}: {got:?}");
    }
}

#[test]
fn the_binding_must_commit_this_profiles_descriptor() {
    let cases: Vec<Edit> = vec![
        Box::new(|p| {
            p["executionBinding"]["runtime"]["descriptorVersion"] = json!("role-catalog.1");
        }),
        Box::new(|p| {
            p["executionBinding"]["runtime"]["descriptorVersion"] = json!("sha256-then-verify.2");
        }),
        Box::new(|p| {
            p["executionBinding"]["runtime"]["descriptorDigest"]["value"] = json!("0".repeat(64));
        }),
        // Another enrollment changes the descriptor the binding must commit.
        Box::new(|p| {
            p["invocation"]["workerEnrollment"]["workers"][0]["id"] = json!("worker-other");
        }),
    ];
    for (index, edit) in cases.into_iter().enumerate() {
        let got = verify(&packet(edit)).map(|_| ());
        assert!(matches!(got, Err(Error::Grant)), "case {index}: {got:?}");
    }
}

#[test]
fn a_changed_enrollment_after_signing_is_refused() {
    let mut packet: Value = serde_json::from_slice(&packet(|_| {})).unwrap();
    packet["invocation"]["workerEnrollment"]["workers"][1]["id"] = json!("worker-implementer");
    assert!(verify(&serde_json::to_vec(&packet).unwrap()).is_err());
}

const EXECUTION: &str = "exec:role-review";

fn wire_digest(v: &Value) -> String {
    format!(
        "sha256:{}",
        hex(&Sha256::digest(canonical_bytes(v).unwrap()))
    )
}

/// One lane's assignment preimage, written out independently of the code under test.
fn assignment(signed: &Value, worker: usize, dependency: Option<&str>) -> Value {
    let i = &signed["invocation"];
    json!({
        "profile": PROFILE,
        "executionId": EXECUTION,
        "producerInstance": i["producerInstance"],
        "attemptId": i["attemptId"],
        "invocationKey": i["invocationKey"],
        "requestDigest": i["requestDigest"],
        "bindingDigest": i["bindingDigest"],
        "invocationDigest": i["integrity"]["value"],
        "worker": descriptor(&i["workerEnrollment"])["workers"][worker],
        "dependency": dependency,
        "catalogDigest": CATALOG_V2,
        "admittedDigest": PAIR_ADMITTED
    })
}

/// The lane frames and aggregate the runtime must retain for `signed`.
fn lanes(signed: &Value) -> (Value, Value, Value) {
    let text = signed["request"]["text"].as_str().unwrap();
    let proposal = format!("sha256:{}", hex(&Sha256::digest(text.as_bytes())));
    let rejected = text.is_empty();
    let implementer = json!({"profile": LANE_OUTCOME, "outcome": "succeeded", "role": "implementer",
        "assignmentDigest": wire_digest(&assignment(signed, 0, None)),
        "outputDigest": proposal, "entryDigest": format!("sha256:{}", "1".repeat(64))});
    let dependency = wire_digest(&implementer);
    let review = wire_digest(&assignment(signed, 1, Some(&dependency)));
    let mut reviewer = json!({"profile": LANE_OUTCOME,
        "outcome": if rejected { "failed" } else { "succeeded" }, "role": "reviewer",
        "assignmentDigest": review, "predecessorDigest": proposal,
        "entryDigest": format!("sha256:{}", "2".repeat(64))});
    if rejected {
        reviewer["failure"] = json!({"code": REVIEW_REJECTED, "proposalDigest": proposal});
    } else {
        reviewer["outputDigest"] = json!(proposal);
    }
    let i = &signed["invocation"];
    let mut result = json!({"profile": RESULT,
        "producerInstance": i["producerInstance"], "invocationKey": i["invocationKey"],
        "attemptId": i["attemptId"], "requestDigest": i["requestDigest"],
        "executionId": EXECUTION, "outputDigest": proposal,
        "catalogDigest": CATALOG_V2, "admittedDigest": PAIR_ADMITTED,
        "outcome": reviewer["outcome"],
        "workers": [implementer, reviewer]});
    if rejected {
        result["failedDependency"] = json!({"role": "reviewer", "assignmentDigest": review});
    }
    (implementer, reviewer, result)
}

#[test]
fn an_approved_proposal_settles_only_with_the_reviewers_approval() {
    let bytes = packet(|_| {});
    let signed: Value = serde_json::from_slice(&bytes).unwrap();
    let packet = verify(&bytes).unwrap();
    let (implementer, reviewer, result) = lanes(&signed);
    assert!(!packet.review_rejected().unwrap());
    assert_eq!(
        packet
            .review_assignment_digest(EXECUTION, "implementer", None)
            .unwrap(),
        implementer["assignmentDigest"]
    );
    let dependency = wire_digest(&implementer);
    assert_eq!(
        packet
            .review_assignment_digest(EXECUTION, "reviewer", Some(&dependency))
            .unwrap(),
        reviewer["assignmentDigest"]
    );
    assert_eq!(
        packet
            .review_result(EXECUTION, &implementer, &reviewer)
            .unwrap(),
        result
    );
    assert_eq!(result["outcome"], "succeeded");
    assert!(result.get("failedDependency").is_none());
    packet.check_result(EXECUTION, &result).unwrap();
    // No other role has an assignment under this profile.
    for role in ["digest", "verifier", "approver"] {
        assert!(matches!(
            packet.review_assignment_digest(EXECUTION, role, None),
            Err(Error::Grant)
        ));
    }
}

#[test]
fn an_empty_proposal_is_rejected_and_fails_the_aggregate() {
    let bytes = packet_with("", |_| {});
    let signed: Value = serde_json::from_slice(&bytes).unwrap();
    let packet = verify(&bytes).unwrap();
    let (implementer, reviewer, result) = lanes(&signed);
    assert!(packet.review_rejected().unwrap());
    assert_eq!(
        packet
            .review_result(EXECUTION, &implementer, &reviewer)
            .unwrap(),
        result
    );
    assert_eq!(result["outcome"], "failed");
    assert_eq!(result["workers"][0]["outcome"], "succeeded");
    assert_eq!(result["workers"][1]["outcome"], "failed");
    assert_eq!(
        result["workers"][1]["failure"],
        json!({"code": "review_rejected", "proposalDigest": result["outputDigest"]})
    );
    assert!(result["workers"][1].get("outputDigest").is_none());
    assert_eq!(
        result["failedDependency"],
        json!({"role": "reviewer", "assignmentDigest": reviewer["assignmentDigest"]})
    );
    packet.check_result(EXECUTION, &result).unwrap();
}

#[test]
fn an_implementer_result_never_settles_without_the_matching_review() {
    let bytes = packet(|_| {});
    let signed: Value = serde_json::from_slice(&bytes).unwrap();
    let packet = verify(&bytes).unwrap();
    let (implementer, reviewer, result) = lanes(&signed);
    let rejected_bytes = packet_with("", |_| {});
    let rejected_signed: Value = serde_json::from_slice(&rejected_bytes).unwrap();
    let (_, rejection, rejected_result) = lanes(&rejected_signed);
    let other = json!(format!("sha256:{}", "c".repeat(64)));
    // The implementer's own frame, a rejection, a review of another proposal and a
    // review bound to another dependency are never this packet's approval.
    let mut self_review = implementer.clone();
    self_review["role"] = json!("reviewer");
    let mut other_proposal = reviewer.clone();
    other_proposal["predecessorDigest"] = other.clone();
    let mut unbound = reviewer.clone();
    unbound["assignmentDigest"] = implementer["assignmentDigest"].clone();
    for second in [
        &implementer,
        &self_review,
        &rejection,
        &other_proposal,
        &unbound,
    ] {
        let got = packet.review_result(EXECUTION, &implementer, second);
        assert!(matches!(got, Err(Error::Conflict)), "{second} {got:?}");
    }
    // An approval cannot stand in for the rejection the signed request implies.
    let rejected = verify(&rejected_bytes).unwrap();
    assert!(matches!(
        rejected.check_result(EXECUTION, &result),
        Err(Error::Conflict)
    ));
    assert!(matches!(
        packet.check_result(EXECUTION, &rejected_result),
        Err(Error::Conflict)
    ));
    let cases: Vec<Edit> = vec![
        Box::new(|r| r["profile"] = json!("psyche.automation.role-catalog-result.v1")),
        Box::new(|r| r["profile"] = json!("psyche.automation.two-lane-result.v2")),
        Box::new({
            let other = other.clone();
            move |r| r["admittedDigest"] = other
        }),
        Box::new({
            let other = other.clone();
            move |r| r["catalogDigest"] = other
        }),
        Box::new(|r| r["catalogDigest"] = json!(CATALOG_V1)),
        Box::new(|r| {
            r.as_object_mut().unwrap().remove("admittedDigest");
        }),
        Box::new(|r| {
            r.as_object_mut().unwrap().remove("outcome");
        }),
        Box::new(|r| r["outcome"] = json!("failed")),
        Box::new(|r| r["outcome"] = json!("indeterminate")),
        Box::new(|r| r["workers"][1]["outcome"] = json!("failed")),
        Box::new(|r| r["workers"][0]["profile"] = json!("psyche.automation.worker-outcome.v1")),
        Box::new(|r| r["workers"][1]["role"] = json!("verifier")),
        Box::new({
            let other = other.clone();
            move |r| r["workers"][1]["outputDigest"] = other
        }),
        Box::new(move |r| r["workers"][0]["outputDigest"] = other),
        Box::new(|r| r["workers"][1]["verdict"] = json!("approved")),
        Box::new(|r| r["workers"].as_array_mut().unwrap().reverse()),
        Box::new(|r| {
            r["workers"].as_array_mut().unwrap().pop();
        }),
        Box::new(|r| {
            let first = r["workers"][0].clone();
            r["workers"][1] = first;
        }),
        Box::new(|r| r["workers"][1]["entryDigest"] = json!("sha256:ABC")),
        Box::new(|r| r["executionId"] = json!("exec:other")),
    ];
    for (index, edit) in cases.into_iter().enumerate() {
        let mut changed = result.clone();
        edit(&mut changed);
        let got = packet.check_result(EXECUTION, &changed);
        assert!(matches!(got, Err(Error::Conflict)), "case {index}: {got:?}");
    }
    // The single-digest result of the same input is not this profile's result.
    let single = packet.observed_result(EXECUTION).unwrap();
    assert!(matches!(
        packet.check_result(EXECUTION, &single),
        Err(Error::Conflict)
    ));
}

fn placed_packet(selected: &str, edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    packet(|p| {
        let profile = "coven.psyche.role-catalog.v3";
        p["request"]["profile"] = json!(profile);
        let mut d = descriptor(&enrollment());
        d["profile"] = json!(profile);
        let runtime = &mut p["executionBinding"]["runtime"];
        runtime["descriptorVersion"] = json!("role-catalog.3");
        runtime["descriptorDigest"]["value"] =
            json!(hex(&Sha256::digest(canonical_bytes(&d).unwrap())));
        let i = &mut p["invocation"];
        i["profile"] = json!(profile);
        let choices=[("implementer","builder","implementer",selected),("reviewer","examiner","critic","a")].map(|(role,order,specialty,id)|{
            let roles=["a","b"].map(|key|json!({"id":key,"orderRole":specialty,"roleSkillDigest":wire_digest(&json!(key)),"active":true,"restriction":"unrestricted"}));
            let snapshot=json!({"producerInstance":i["producerInstance"],"authorityKeyId":i["authentication"]["keyId"],"familiarId":order,"order":order,"roles":roles,"identityDigest":wire_digest(&json!(order))});
            json!({"choice":{"role":role,"enrollment":format!("worker-{role}"),"roleId":id,"snapshotDigest":wire_digest(&snapshot)},"snapshot":snapshot,"familiarOrder":{"order":order,"orderRole":specialty,"vocabulary":"opencoven.familiar_orders.v1"}})
        });
        i["familiarSelections"] = json!(choices);
        edit(i);
    })
}

#[test]
fn two_signed_choices_commit_different_admissions_and_results() {
    let a = verify(&placed_packet("a", |_| {})).unwrap();
    let b = verify(&placed_packet("b", |_| {})).unwrap();
    let left = a.role_review().unwrap();
    let right = b.role_review().unwrap();
    assert_eq!(left.enrollment, right.enrollment);
    assert_eq!(
        left.assignments.canonical_bytes().unwrap(),
        include_bytes!("../../../profiles/authenticated-automation/placement/a.json").as_slice()
    );
    assert_eq!(
        right.assignments.canonical_bytes().unwrap(),
        include_bytes!("../../../profiles/authenticated-automation/placement/b.json").as_slice()
    );
    assert_eq!(left.assignments.assignments, right.assignments.assignments);
    assert_ne!(
        left.assignments.canonical_bytes().unwrap(),
        right.assignments.canonical_bytes().unwrap()
    );
    let (mut imp, mut rev, _) =
        lanes(&serde_json::from_slice(&placed_packet("a", |_| {})).unwrap());
    imp["assignmentDigest"] = json!(
        a.review_assignment_digest(EXECUTION, "implementer", None)
            .unwrap()
    );
    rev["assignmentDigest"] = json!(
        a.review_assignment_digest(EXECUTION, "reviewer", Some(&wire_digest(&imp)))
            .unwrap()
    );
    let result = a.review_result(EXECUTION, &imp, &rev).unwrap();
    a.check_result(EXECUTION, &result).unwrap();
    assert!(b.check_result(EXECUTION, &result).is_err());
}

#[test]
fn signed_supreme_self_review_and_invalid_placements_never_admit() {
    for role in ["architect", "orchestrator"] {
        for index in 0..2 {
            let bytes = placed_packet("a", |i| {
                let v = &mut i["familiarSelections"][index];
                v["snapshot"]["order"] = json!("supreme");
                v["snapshot"]["familiarId"] = json!("supreme");
                for member in v["snapshot"]["roles"].as_array_mut().unwrap() {
                    member["orderRole"] = json!(role);
                }
                v["choice"]["snapshotDigest"] = json!(wire_digest(&v["snapshot"]));
                v["familiarOrder"]["order"] = json!("supreme");
                v["familiarOrder"]["orderRole"] = json!(role);
            });
            assert!(matches!(verify(&bytes), Err(Error::Grant)));
        }
    }
    let cases: Vec<Edit> = vec![
        Box::new(|s| *s = json!([])),
        Box::new(|s| s[1] = s[0].clone()),
        Box::new(|s| s.as_array_mut().unwrap().push(json!({}))),
        Box::new(|s| s[0]["choice"]["enrollment"] = json!("worker-reviewer")),
        Box::new(|s| s[0]["choice"]["roleId"] = json!("absent")),
        Box::new(|s| s[0]["familiarOrder"]["vocabulary"] = json!("unknown")),
        Box::new(|s| s[0]["familiarOrder"]["orderRole"] = json!("critic")),
        Box::new(|s| s[0]["snapshot"]["roles"][0]["active"] = json!(false)),
        Box::new(|s| s[0]["snapshot"]["roles"][1]["id"] = json!("a")),
        Box::new(|s| s[0]["snapshot"]["authorityKeyId"] = json!("other-key")),
        Box::new(|s| s[0]["snapshot"]["producerInstance"] = json!("other")),
        Box::new(|s| s[0]["snapshot"]["familiarId"] = json!("examiner")),
    ];
    for edit in cases {
        let bytes = placed_packet("a", |i| {
            let s = &mut i["familiarSelections"];
            edit(s);
            if let Some(first) = s.get_mut(0) {
                first["choice"]["snapshotDigest"] = json!(wire_digest(&first["snapshot"]));
            }
        });
        assert!(matches!(verify(&bytes), Err(Error::Grant)));
    }
    let mut tampered: Value = serde_json::from_slice(&placed_packet("a", |_| {})).unwrap();
    tampered["invocation"]["familiarSelections"][0]["choice"]["roleId"] = json!("b");
    assert!(verify(&serde_json::to_vec(&tampered).unwrap()).is_err());
}
