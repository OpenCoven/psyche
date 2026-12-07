//! Experimental orchestration role definition (#127, M1).
//!
//! Pins the synthetic vector under `profiles/orchestration-roles/vectors/`
//! to its typed construction and digest literal, and holds every closed rule
//! of `psyche.experimental.orchestration_role.v1` with a refused case. See the
//! profile README for the regeneration command.
#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use std::collections::BTreeSet;
use std::path::PathBuf;

use psyche_core::contracts::role::{
    Cardinality, EvidenceObligation, GrantCeiling, IndeterminateDisposition, RoleDefinition,
    RoleError, RoleInput, RuntimeBehavior, SCHEMA_VERSION, ScopePolicy,
};
use psyche_core::digest::canonical_bytes;
use serde_json::{Value, json};

/// Setting this to exactly `1` rewrites the vector from the typed construction.
const REGENERATE_ENV: &str = "PSYCHE_REGENERATE_ROLE_VECTORS";
const VECTOR: &str = "synthetic-role.v1.json";
/// Reviewed digest of the vector's canonical bytes.
const PINNED_DIGEST: &str =
    "sha256:6627471c7ae9b5afc94df9882ed2903f096337b9adeab7cdee73e42d7982bc6f";

fn vector_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../profiles/orchestration-roles/vectors")
        .join(VECTOR)
}

/// The synthetic construction. It names no real role and binds nothing.
fn construct() -> RoleDefinition {
    RoleDefinition {
        schema_version: SCHEMA_VERSION.to_owned(),
        key: "synthetic_checker".parse().unwrap(),
        version: 1,
        purpose: "Synthetic vector role. It binds nothing.".to_owned(),
        grant_ceiling: GrantCeiling {
            capabilities: vec!["analysis.read".parse().unwrap()],
            scope: ScopePolicy::SignedInputRead,
        },
        required_runtime_behaviors: vec![
            RuntimeBehavior::PreassignedSessionId,
            RuntimeBehavior::Stream,
        ],
        inputs: vec![RoleInput::PredecessorResult, RoleInput::SignedInput],
        evidence_obligations: vec![
            EvidenceObligation::EntryAcknowledgement,
            EvidenceObligation::TerminalResult,
        ],
        depends_on: vec!["synthetic_producer".parse().unwrap()],
        separated_from: vec!["synthetic_producer".parse().unwrap()],
        cardinality: Cardinality { min: 1, max: 2 },
        indeterminate_disposition: IndeterminateDisposition::HoldForReconciliation,
    }
}

fn base() -> Value {
    serde_json::to_value(construct()).unwrap()
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}

fn decode(value: &Value) -> Result<RoleDefinition, RoleError> {
    RoleDefinition::decode(&bytes(value))
}

fn with(path: &[&str], replacement: Value) -> Value {
    let mut value = base();
    let mut cursor = &mut value;
    for segment in &path[..path.len() - 1] {
        cursor = cursor.get_mut(*segment).unwrap();
    }
    cursor
        .as_object_mut()
        .unwrap()
        .insert(path[path.len() - 1].to_owned(), replacement);
    value
}

fn without(field: &str) -> Value {
    let mut value = base();
    value.as_object_mut().unwrap().remove(field).unwrap();
    value
}

fn invalid(field: &'static str) -> Result<RoleDefinition, RoleError> {
    Err(RoleError::Invalid { field })
}

fn regenerate_requested() -> bool {
    match std::env::var(REGENERATE_ENV) {
        Ok(value) if value == "1" => true,
        Ok(value) => panic!("{REGENERATE_ENV} must be exactly 1, got {value:?}"),
        Err(std::env::VarError::NotPresent) => false,
        Err(error) => panic!("cannot read {REGENERATE_ENV}: {error}"),
    }
}

#[test]
fn the_vector_matches_its_construction_and_pinned_digest() {
    let expected = construct().canonical_bytes().unwrap();
    let path = vector_path();
    if regenerate_requested() {
        let current = std::fs::read(&path).ok();
        if current.as_deref() != Some(expected.as_slice()) {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &expected).unwrap();
            panic!(
                "regenerated {VECTOR} ({} bytes, {}); review it, re-pin PINNED_DIGEST and re-run without {REGENERATE_ENV}",
                expected.len(),
                construct().digest().unwrap()
            );
        }
    }
    let on_disk = std::fs::read(&path).expect("vector file");
    assert_eq!(on_disk, expected, "{VECTOR} differs from its construction");
    let decoded = RoleDefinition::decode_canonical(&on_disk).unwrap();
    assert_eq!(decoded, construct());
    assert_eq!(decoded.digest().unwrap().as_str(), PINNED_DIGEST);
}

#[test]
fn canonical_bytes_are_the_shared_rfc_8785_encoding() {
    let role = construct();
    assert_eq!(
        role.canonical_bytes().unwrap(),
        canonical_bytes(&role).unwrap()
    );
    assert!(!role.canonical_bytes().unwrap().ends_with(b"\n"));
}

#[test]
fn decode_accepts_any_spelling_but_decode_canonical_requires_the_canonical_bytes() {
    let pretty = serde_json::to_vec_pretty(&base()).unwrap();
    assert_eq!(RoleDefinition::decode(&pretty).unwrap(), construct());
    assert_eq!(
        RoleDefinition::decode_canonical(&pretty),
        Err(RoleError::NonCanonical)
    );
    let mut trailing = construct().canonical_bytes().unwrap();
    trailing.push(b'\n');
    assert_eq!(
        RoleDefinition::decode_canonical(&trailing),
        Err(RoleError::NonCanonical)
    );
}

#[test]
fn every_field_changes_the_digest() {
    let original = construct().digest().unwrap();
    let mutations: Vec<Value> = vec![
        with(&["key"], json!("synthetic_checker_b")),
        with(&["version"], json!(2)),
        with(&["purpose"], json!("Another synthetic purpose.")),
        with(
            &["grant_ceiling", "capabilities"],
            json!(["analysis.write"]),
        ),
        with(&["grant_ceiling", "scope"], json!("none")),
        with(&["required_runtime_behaviors"], json!(["stream"])),
        with(&["inputs"], json!(["predecessor_result"])),
        with(&["evidence_obligations"], json!(["terminal_result"])),
        with(&["depends_on"], json!(["synthetic_other"])),
        with(&["separated_from"], json!([])),
        with(&["cardinality", "max"], json!(1)),
    ];
    let mut seen = BTreeSet::from([original.as_str().to_owned()]);
    for mutation in mutations {
        let role = decode(&mutation).unwrap_or_else(|e| panic!("{mutation}: {e:?}"));
        assert!(seen.insert(role.digest().unwrap().as_str().to_owned()));
    }
}

#[test]
fn an_unknown_schema_version_is_refused_before_any_other_rule() {
    for version in [
        "psyche.experimental.orchestration_role.v2",
        "psyche.orchestration_role.v1",
        "",
    ] {
        assert_eq!(
            decode(&with(&["schema_version"], json!(version))),
            Err(RoleError::UnsupportedVersion),
            "{version}"
        );
    }
    let mut future = with(
        &["schema_version"],
        json!("psyche.experimental.orchestration_role.v2"),
    );
    future["new_field"] = json!(true);
    assert_eq!(decode(&future), Err(RoleError::UnsupportedVersion));
    assert_eq!(decode(&without("schema_version")), Err(RoleError::Shape));
    assert_eq!(
        decode(&with(&["schema_version"], json!(1))),
        Err(RoleError::Shape)
    );
}

#[test]
fn shape_failures_are_refused_as_shape() {
    let mut unknown = base();
    unknown["owner"] = json!("someone");
    let mut nested_unknown = base();
    nested_unknown["cardinality"]["preferred"] = json!(1);
    let positional = with(
        &["grant_ceiling"],
        json!([["analysis.read"], "signed_input_read"]),
    );
    let single_key = with(&["grant_ceiling", "scope"], json!({"none": null}));
    let cases = [
        ("unknown top-level field", unknown),
        ("unknown nested field", nested_unknown),
        ("positional grant ceiling", positional),
        ("single-key enum object", single_key),
        ("missing key", without("key")),
        ("missing cardinality", without("cardinality")),
        ("null depends_on", with(&["depends_on"], Value::Null)),
        ("string version", with(&["version"], json!("1"))),
        ("fractional version", with(&["version"], json!(1.5))),
        ("negative version", with(&["version"], json!(-1))),
        (
            "version above u32",
            with(&["version"], json!(4_294_967_296_u64)),
        ),
        ("top-level array", json!([])),
    ];
    for (name, value) in cases {
        assert_eq!(decode(&value), Err(RoleError::Shape), "{name}");
    }
    for raw in [&b"{"[..], b"not json", b"{\"key\":\"a\",\"key\":\"b\"}"] {
        assert_eq!(RoleDefinition::decode(raw), Err(RoleError::Shape));
    }
}

#[test]
fn unknown_vocabulary_is_refused_never_defaulted() {
    let cases = [
        with(&["grant_ceiling", "scope"], json!("project_write")),
        with(&["required_runtime_behaviors"], json!(["teleport"])),
        with(&["inputs"], json!(["ambient_context"])),
        with(
            &["evidence_obligations"],
            json!(["terminal_result", "vibes"]),
        ),
        with(&["indeterminate_disposition"], json!("retry")),
        with(&["indeterminate_disposition"], json!("assume_success")),
        with(&["grant_ceiling", "scope"], json!("None")),
    ];
    for value in cases {
        assert_eq!(decode(&value), Err(RoleError::Shape), "{value}");
    }
}

#[test]
fn oversized_documents_are_refused() {
    let huge = with(&["purpose"], json!("x".repeat(70 * 1024)));
    assert_eq!(decode(&huge), Err(RoleError::TooLarge));
}

#[test]
fn role_keys_are_bounded_lowercase_words() {
    for key in [
        "", "Digest", "_digest", "digest_", "di__gest", "9digest", "di-gest", "dígest",
    ] {
        assert_eq!(
            decode(&with(&["key"], json!(key))),
            invalid("key"),
            "{key:?}"
        );
    }
    assert_eq!(
        decode(&with(&["key"], json!("a".repeat(65)))),
        invalid("key")
    );
    assert!(decode(&with(&["key"], json!("a".repeat(64)))).is_ok());
    assert!(decode(&with(&["key"], json!("verifier_2"))).is_ok());
}

#[test]
fn version_starts_at_one() {
    assert_eq!(decode(&with(&["version"], json!(0))), invalid("version"));
    assert!(decode(&with(&["version"], json!(u32::MAX))).is_ok());
}

#[test]
fn purpose_is_bounded_printable_text() {
    assert_eq!(decode(&with(&["purpose"], json!(""))), invalid("purpose"));
    assert_eq!(
        decode(&with(&["purpose"], json!("a".repeat(513)))),
        invalid("purpose")
    );
    assert_eq!(
        decode(&with(&["purpose"], json!("line\nbreak"))),
        invalid("purpose")
    );
    assert!(decode(&with(&["purpose"], json!("a".repeat(512)))).is_ok());
}

#[test]
fn the_grant_ceiling_is_a_canonical_set_of_exact_capability_tokens() {
    let field = "grant_ceiling.capabilities";
    for capabilities in [
        json!(["analysis.read", "analysis.read"]),
        json!(["artifact.write", "analysis.read"]),
        json!(["analysis"]),
        json!(["Analysis.read"]),
        json!(["analysis..read"]),
        json!([".read"]),
        json!(["analysis.read."]),
        json!(["analysis.*"]),
        json!([""]),
    ] {
        assert_eq!(
            decode(&with(
                &["grant_ceiling", "capabilities"],
                capabilities.clone()
            )),
            invalid(field),
            "{capabilities}"
        );
    }
    let many: Vec<String> = (0..33).map(|i| format!("cap{i:02}.read")).collect();
    assert_eq!(
        decode(&with(&["grant_ceiling", "capabilities"], json!(many))),
        invalid(field)
    );
    let ok = json!(["analysis.read", "artifact.write", "network.publish"]);
    assert!(decode(&with(&["grant_ceiling", "capabilities"], ok)).is_ok());
}

#[test]
fn a_scope_without_any_capability_is_incoherent() {
    assert_eq!(
        decode(&with(&["grant_ceiling", "capabilities"], json!([]))),
        invalid("grant_ceiling.scope")
    );
    let mut empty = with(&["grant_ceiling", "capabilities"], json!([]));
    empty["grant_ceiling"]["scope"] = json!("none");
    assert!(decode(&empty).is_ok());
}

#[test]
fn runtime_behaviors_are_a_canonical_set() {
    let field = "required_runtime_behaviors";
    assert_eq!(
        decode(&with(&[field], json!(["stream", "preassigned_session_id"]))),
        invalid(field)
    );
    assert_eq!(
        decode(&with(&[field], json!(["stream", "stream"]))),
        invalid(field)
    );
    assert!(decode(&with(&[field], json!([]))).is_ok());
    assert!(
        decode(&with(
            &[field],
            json!(["preassigned_session_id", "speed", "stream", "think"])
        ))
        .is_ok()
    );
}

#[test]
fn inputs_are_a_non_empty_canonical_set_and_a_predecessor_needs_a_dependency() {
    assert_eq!(decode(&with(&["inputs"], json!([]))), invalid("inputs"));
    assert_eq!(
        decode(&with(
            &["inputs"],
            json!(["signed_input", "predecessor_result"])
        )),
        invalid("inputs")
    );
    let mut orphan = with(&["depends_on"], json!([]));
    orphan["separated_from"] = json!([]);
    assert_eq!(decode(&orphan), invalid("inputs"));
    orphan["inputs"] = json!(["signed_input"]);
    assert!(decode(&orphan).is_ok());
}

#[test]
fn a_role_must_owe_a_terminal_result() {
    let field = "evidence_obligations";
    assert_eq!(decode(&with(&[field], json!([]))), invalid(field));
    assert_eq!(
        decode(&with(&[field], json!(["entry_acknowledgement"]))),
        invalid(field)
    );
    assert_eq!(
        decode(&with(
            &[field],
            json!(["terminal_result", "entry_acknowledgement"])
        )),
        invalid(field)
    );
}

#[test]
fn role_references_are_canonical_sets_that_never_name_the_role_itself() {
    for field in ["depends_on", "separated_from"] {
        assert_eq!(
            decode(&with(&[field], json!(["synthetic_checker"]))),
            invalid(field),
            "{field} self"
        );
        assert_eq!(
            decode(&with(&[field], json!(["b_role", "a_role"]))),
            invalid(field),
            "{field} order"
        );
        assert_eq!(
            decode(&with(&[field], json!(["a_role", "a_role"]))),
            invalid(field),
            "{field} duplicate"
        );
        let many: Vec<String> = (0..17).map(|i| format!("role_{i:02}")).collect();
        assert_eq!(decode(&with(&[field], json!(many))), invalid(field));
        assert_eq!(decode(&with(&[field], json!(["Bad"]))), invalid(field));
    }
}

#[test]
fn cardinality_is_between_one_and_sixteen() {
    let card = |min: u64, max: u64| with(&["cardinality"], json!({"min": min, "max": max}));
    assert_eq!(decode(&card(0, 1)), invalid("cardinality"));
    assert_eq!(decode(&card(2, 1)), invalid("cardinality"));
    assert_eq!(decode(&card(1, 17)), invalid("cardinality"));
    assert!(decode(&card(1, 1)).is_ok());
    assert!(decode(&card(16, 16)).is_ok());
}

#[test]
fn a_constructed_definition_is_validated_before_encoding() {
    let mut role = construct();
    role.version = 0;
    assert_eq!(
        role.canonical_bytes(),
        Err(RoleError::Invalid { field: "version" })
    );
    assert_eq!(role.digest(), Err(RoleError::Invalid { field: "version" }));
}
