//! The signed packet path for `coven.psyche.role-catalog.v1` (#127, M4b-1).
//!
//! Admission runs only after both producer signatures verify, against the
//! capabilities the signed binding grants. The binding must commit the exact
//! role-catalog descriptor. Every admission refusal is `grant_denied` at this
//! boundary, as BunsDev decided; the exact denial codes are covered by
//! `role_catalog_profile.rs`.
//!
//! A role-catalog result has its own profile (M4b-2). Each worker's assignment
//! digest also commits the catalog and the bound admitted set, as BunsDev
//! decided. Two-lane results are unchanged.
#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use psyche_core::digest::canonical_bytes;
use psyche_coven::automation::role_catalog::{DESCRIPTOR_VERSION, PROFILE, RESULT};
use psyche_coven::automation::{Error, Packet, Trust};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const BINDING: &str = "opencoven:coven-automations-authority-binding:v1";
const INVOCATION: &str = "opencoven:coven-psyche-invocation:v1";
const CATALOG_V1: &str = "sha256:82a3236df417fa7dfa109838c7af48ceebe76aaa0528361a09f32b40e637e19e";
const PAIR_ADMITTED: &str =
    "sha256:f4fda8c831174cee4b33da0d31c760977f93eb3df513bf28e17d9e6c3da98b04";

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
    json!({"catalogDigest": CATALOG_V1,
        "workers": [worker("digest", "worker-digest", 'a'), worker("verifier", "worker-verifier", 'b')]})
}

/// The descriptor Coven must sign, written out independently of the code under test.
fn descriptor(enrollment: &Value) -> Value {
    let workers = enrollment["workers"].as_array().unwrap();
    let entry = |role: &str| workers.iter().find(|w| w["role"] == role).unwrap();
    let enrolled = |w: &Value| json!({"id": w["id"], "executableDigest": w["executableDigest"]});
    json!({
        "profile": PROFILE, "runtime": "psyche", "operation": "sha256-then-verify",
        "maxTextBytes": 4096, "catalogDigest": CATALOG_V1,
        "workers": [
            {"role": "digest", "enrollment": enrolled(entry("digest")),
             "capabilities": ["analysis.read"],
             "scopes": [{"kind":"filesystem","root":"project","path":"psyche-input.txt","access":"read","recursive":false}]},
            {"role": "verifier", "enrollment": enrolled(entry("verifier")),
             "capabilities": [], "scopes": []}
        ]
    })
}

/// A role-catalog packet built from the signed fixture. `edit` runs before signing.
fn packet(edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut packet = fixture()["receipt"]["packet"].clone();
    let text = packet["request"]["text"].clone();
    packet["request"] = json!({"profile": PROFILE, "operation": "sha256-then-verify",
        "text": text, "catalogDigest": CATALOG_V1});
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
fn a_signed_role_catalog_packet_admits_the_pair() {
    let packet = verify(&packet(|_| {})).unwrap();
    let admitted = packet.role_catalog().expect("role-catalog admission");
    assert_eq!(admitted.catalog.catalog_digest().as_str(), CATALOG_V1);
    assert_eq!(
        admitted.assignments.digest().unwrap().as_str(),
        PAIR_ADMITTED
    );
    // Not a pair packet: no pair enrollment, profile or expectation.
    assert!(packet.workers().is_none());
    assert!(packet.pair_profile().is_none());
    assert!(packet.expected_digest().is_none());
}

#[test]
fn every_admission_refusal_is_grant_denied() {
    let cases: Vec<Edit> = vec![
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
        Box::new(|p| {
            let other = json!(format!("sha256:{}", "c".repeat(64)));
            p["request"]["catalogDigest"] = other.clone();
            p["invocation"]["workerEnrollment"]["catalogDigest"] = other;
        }),
        Box::new(|p| {
            p["invocation"]["workerEnrollment"]["workers"]
                .as_array_mut()
                .unwrap()
                .remove(0);
        }),
        Box::new(|p| {
            p["invocation"]["workerEnrollment"]["workers"][1]["id"] = json!("worker-digest");
            p["invocation"]["workerEnrollment"]["workers"][1]["executableDigest"] =
                json!(format!("sha256:{}", "a".repeat(64)));
            commit_descriptor(p);
        }),
    ];
    for edit in cases {
        let got = verify(&packet(edit)).map(|_| ());
        assert!(matches!(got, Err(Error::Grant)), "{got:?}");
    }
}

#[test]
fn an_enrollment_outside_the_profile_is_an_invalid_packet() {
    let cases: Vec<Edit> = vec![
        Box::new(|p| {
            p["invocation"]["workerEnrollment"]["workers"][0]["grant"] = json!(["analysis.read"]);
        }),
        Box::new(|p| {
            // The pair's enrollment shape is not this profile's.
            p["invocation"]["workerEnrollment"] = json!({
                "digest": {"id": "worker-digest", "executableDigest": format!("sha256:{}", "a".repeat(64))},
                "verifier": {"id": "worker-verifier", "executableDigest": format!("sha256:{}", "b".repeat(64))}
            });
        }),
        Box::new(|p| {
            p["request"]["expectedDigest"] = json!(CATALOG_V1);
        }),
        // The binding schema refuses a malformed grant before admission runs.
        Box::new(|p| {
            p["executionBinding"]["capabilities"]["granted"] = json!(7);
        }),
    ];
    for edit in cases {
        let got = verify(&packet(edit)).map(|_| ());
        assert!(matches!(got, Err(Error::Invalid)), "{got:?}");
    }
}

#[test]
fn the_binding_must_commit_the_role_catalog_descriptor() {
    let cases: Vec<Edit> = vec![
        Box::new(|p| {
            p["executionBinding"]["runtime"]["descriptorVersion"] = json!("sha256-then-verify.1");
        }),
        Box::new(|p| {
            p["executionBinding"]["runtime"]["descriptorDigest"]["value"] = json!("0".repeat(64));
        }),
        // Another enrollment changes the descriptor the binding must commit.
        Box::new(|p| {
            p["invocation"]["workerEnrollment"]["workers"][0]["id"] = json!("worker-other");
        }),
    ];
    for edit in cases {
        let got = verify(&packet(edit)).map(|_| ());
        assert!(matches!(got, Err(Error::Grant)), "{got:?}");
    }
}

#[test]
fn a_changed_enrollment_after_signing_is_refused() {
    let mut packet: Value = serde_json::from_slice(&packet(|_| {})).unwrap();
    packet["invocation"]["workerEnrollment"]["workers"][0]["familiarRestriction"] =
        json!("restricted");
    assert!(verify(&serde_json::to_vec(&packet).unwrap()).is_err());
}

#[test]
fn a_single_digest_packet_carries_no_role_catalog_admission() {
    let mut packet = fixture()["receipt"]["packet"].clone();
    sign(&mut packet);
    let packet = verify(&serde_json::to_vec(&packet).unwrap()).unwrap();
    assert!(packet.role_catalog().is_none());
}

const EXECUTION: &str = "exec:role-catalog";

fn wire_digest(v: &Value) -> String {
    format!(
        "sha256:{}",
        hex(&Sha256::digest(canonical_bytes(v).unwrap()))
    )
}

/// One worker's assignment preimage, written out independently of the code under test.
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
        "catalogDigest": CATALOG_V1,
        "admittedDigest": PAIR_ADMITTED
    })
}

/// The worker responses and aggregate the runtime must produce for `signed`.
fn lanes(signed: &Value) -> (Value, Value, Value) {
    let output = format!(
        "sha256:{}",
        hex(&Sha256::digest(
            signed["request"]["text"].as_str().unwrap().as_bytes()
        ))
    );
    let digest = json!({"role": "digest",
        "assignmentDigest": wire_digest(&assignment(signed, 0, None)),
        "outputDigest": output, "entryDigest": format!("sha256:{}", "1".repeat(64))});
    let dependency = wire_digest(&digest);
    let verifier = json!({"role": "verifier",
        "assignmentDigest": wire_digest(&assignment(signed, 1, Some(&dependency))),
        "outputDigest": output, "predecessorDigest": output,
        "entryDigest": format!("sha256:{}", "2".repeat(64))});
    let i = &signed["invocation"];
    let result = json!({"profile": RESULT,
        "producerInstance": i["producerInstance"], "invocationKey": i["invocationKey"],
        "attemptId": i["attemptId"], "requestDigest": i["requestDigest"],
        "executionId": EXECUTION, "outputDigest": output,
        "catalogDigest": CATALOG_V1, "admittedDigest": PAIR_ADMITTED,
        "workers": [digest, verifier]});
    (digest, verifier, result)
}

#[test]
fn a_role_catalog_result_commits_the_catalog_and_the_bound_admitted_set() {
    let bytes = packet(|_| {});
    let signed: Value = serde_json::from_slice(&bytes).unwrap();
    let packet = verify(&bytes).unwrap();
    let (digest, verifier, result) = lanes(&signed);
    let admitted = packet.role_catalog().unwrap();
    assert_eq!(admitted.admitted_digest().unwrap().as_str(), PAIR_ADMITTED);
    assert_eq!(
        packet.assignment_digest(EXECUTION, false, None).unwrap(),
        digest["assignmentDigest"]
    );
    let dependency = wire_digest(&digest);
    assert_eq!(
        packet
            .assignment_digest(EXECUTION, true, Some(&dependency))
            .unwrap(),
        verifier["assignmentDigest"]
    );
    assert_eq!(
        packet.pair_result(EXECUTION, &digest, &verifier).unwrap(),
        result
    );
    packet.check_result(EXECUTION, &result).unwrap();
}

#[test]
fn a_role_catalog_result_that_differs_from_the_signed_packet_is_a_conflict() {
    let bytes = packet(|_| {});
    let signed: Value = serde_json::from_slice(&bytes).unwrap();
    let packet = verify(&bytes).unwrap();
    let (_, _, result) = lanes(&signed);
    let two_lane_assignment = {
        let mut preimage = assignment(&signed, 0, None);
        let object = preimage.as_object_mut().unwrap();
        object.remove("catalogDigest");
        object.remove("admittedDigest");
        preimage["profile"] = json!("coven.psyche.two-lane-digest.v1");
        wire_digest(&preimage)
    };
    let other = json!(format!("sha256:{}", "c".repeat(64)));
    let cases: Vec<Edit> = vec![
        Box::new(|r| r["profile"] = json!("psyche.automation.two-lane-result.v1")),
        Box::new({
            let other = other.clone();
            move |r| r["admittedDigest"] = other
        }),
        Box::new(move |r| r["catalogDigest"] = other),
        Box::new(|r| {
            r.as_object_mut().unwrap().remove("admittedDigest");
        }),
        Box::new(move |r| r["workers"][0]["assignmentDigest"] = json!(two_lane_assignment)),
        Box::new(|r| r["workers"].as_array_mut().unwrap().reverse()),
        Box::new(|r| {
            r["workers"].as_array_mut().unwrap().pop();
        }),
        Box::new(|r| r["executionId"] = json!("exec:other")),
    ];
    for edit in cases {
        let mut changed = result.clone();
        edit(&mut changed);
        let got = packet.check_result(EXECUTION, &changed);
        assert!(matches!(got, Err(Error::Conflict)), "{changed} {got:?}");
    }
    // The single-digest result of the same input is not this profile's result.
    let single = packet.observed_result(EXECUTION).unwrap();
    assert!(matches!(
        packet.check_result(EXECUTION, &single),
        Err(Error::Conflict)
    ));
}
