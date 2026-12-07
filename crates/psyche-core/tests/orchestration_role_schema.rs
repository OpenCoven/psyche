//! Parity between the experimental orchestration role JSON Schema and
//! `RoleDefinition::decode` (#127, M1b).
//!
//! Every case runs through the typed decoder and a Draft 2020-12 validator.
//! The schema must accept everything the decoder accepts. A case the decoder
//! refuses and the schema accepts is allowed only when it is declared
//! `ParserOnly` and its rule is listed in the profile README's parser-only
//! table, because the decoder, not the schema, decides validity. Nothing
//! here reads the network: the validator's loader refuses every URL.
#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use std::error::Error;
use std::path::PathBuf;

use psyche_core::contracts::role::{RoleDefinition, RoleError};
use serde_json::{Value, json};

const SCHEMA_FILE: &str = "schemas/psyche.experimental.orchestration_role.v1.schema.json";
const SCHEMA_ID: &str = "urn:opencoven:psyche:schema:psyche.experimental.orchestration_role.v1";
const VECTOR_FILE: &str = "profiles/orchestration-roles/vectors/synthetic-role.v1.json";
const README_FILE: &str = "profiles/orchestration-roles/README.md";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expect {
    /// Both accept.
    Accept,
    /// Both refuse; the decoder with exactly this error.
    Reject(RoleError),
    /// The decoder refuses with this error and the schema accepts, because
    /// the rule is outside what a structural schema states. The `&str`
    /// names the rule's row in the README's parser-only table.
    ParserOnly(RoleError, &'static str),
}

struct NoLoader;

impl boon::UrlLoader for NoLoader {
    fn load(&self, url: &str) -> Result<Value, Box<dyn Error>> {
        Err(format!("offline parity test refuses to load {url}").into())
    }
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn compiled() -> (boon::Schemas, boon::SchemaIndex) {
    let schema: Value =
        serde_json::from_slice(&std::fs::read(repo().join(SCHEMA_FILE)).unwrap()).unwrap();
    assert_eq!(schema["$id"], json!(SCHEMA_ID));
    let mut schemas = boon::Schemas::new();
    let mut compiler = boon::Compiler::new();
    compiler.set_default_draft(boon::Draft::V2020_12);
    compiler.use_loader(Box::new(NoLoader));
    compiler.add_resource(SCHEMA_ID, schema).unwrap();
    let index = compiler
        .compile(SCHEMA_ID, &mut schemas)
        .unwrap_or_else(|e| panic!("schema does not compile against 2020-12: {e:#}"));
    (schemas, index)
}

fn base() -> Value {
    serde_json::from_slice(&std::fs::read(repo().join(VECTOR_FILE)).unwrap()).unwrap()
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

fn invalid(field: &'static str) -> RoleError {
    RoleError::Invalid { field }
}

fn cases() -> Vec<(&'static str, Vec<u8>, Expect)> {
    use Expect::{Accept, ParserOnly, Reject};
    let doc = |value: Value| serde_json::to_vec(&value).unwrap();
    let mut unknown = base();
    unknown["owner"] = json!("someone");
    let mut nested_unknown = base();
    nested_unknown["grant_ceiling"]["extra"] = json!(true);
    let mut no_scope_no_caps = with(&["grant_ceiling", "capabilities"], json!([]));
    no_scope_no_caps["grant_ceiling"]["scope"] = json!("none");
    let mut orphan_ok = with(&["depends_on"], json!([]));
    orphan_ok["separated_from"] = json!([]);
    orphan_ok["inputs"] = json!(["signed_input"]);
    let mut orphan = with(&["depends_on"], json!([]));
    orphan["separated_from"] = json!([]);
    let many_caps: Vec<String> = (0..33).map(|i| format!("cap{i:02}.read")).collect();
    let many_refs: Vec<String> = (0..17).map(|i| format!("role_{i:02}")).collect();
    // A valid definition followed by insignificant whitespace past 64 KiB.
    let mut padded = doc(base());
    padded.resize(padded.len() + 70 * 1024, b' ');
    let mut duplicate_key = br#"{"key":"x","#.to_vec();
    duplicate_key.extend_from_slice(&doc(base())[1..]);

    vec![
        // Accepted by both.
        ("vector", doc(base()), Accept),
        (
            "pretty_vector",
            serde_json::to_vec_pretty(&base()).unwrap(),
            Accept,
        ),
        (
            "scope_none_without_capabilities",
            doc(no_scope_no_caps),
            Accept,
        ),
        (
            "signed_input_only_without_dependency",
            doc(orphan_ok),
            Accept,
        ),
        (
            "no_runtime_behaviors",
            doc(with(&["required_runtime_behaviors"], json!([]))),
            Accept,
        ),
        (
            "all_runtime_behaviors",
            doc(with(
                &["required_runtime_behaviors"],
                json!(["preassigned_session_id", "speed", "stream", "think"]),
            )),
            Accept,
        ),
        (
            "max_key",
            doc(with(&["key"], json!("a".repeat(64)))),
            Accept,
        ),
        (
            "max_version",
            doc(with(&["version"], json!(u32::MAX))),
            Accept,
        ),
        (
            "max_purpose",
            doc(with(&["purpose"], json!("a".repeat(512)))),
            Accept,
        ),
        (
            "cardinality_sixteen",
            doc(with(&["cardinality"], json!({"min": 16, "max": 16}))),
            Accept,
        ),
        (
            "three_capabilities",
            doc(with(
                &["grant_ceiling", "capabilities"],
                json!(["analysis.read", "artifact.write", "network.publish"]),
            )),
            Accept,
        ),
        // Refused by both.
        (
            "future_version",
            doc(with(
                &["schema_version"],
                json!("psyche.experimental.orchestration_role.v2"),
            )),
            Reject(RoleError::UnsupportedVersion),
        ),
        (
            "missing_schema_version",
            doc(without("schema_version")),
            Reject(RoleError::Shape),
        ),
        ("unknown_field", doc(unknown), Reject(RoleError::Shape)),
        (
            "unknown_nested_field",
            doc(nested_unknown),
            Reject(RoleError::Shape),
        ),
        (
            "missing_cardinality",
            doc(without("cardinality")),
            Reject(RoleError::Shape),
        ),
        (
            "positional_grant_ceiling",
            doc(with(
                &["grant_ceiling"],
                json!([["analysis.read"], "signed_input_read"]),
            )),
            Reject(RoleError::Shape),
        ),
        (
            "single_key_enum_object",
            doc(with(&["grant_ceiling", "scope"], json!({"none": null}))),
            Reject(RoleError::Shape),
        ),
        (
            "unknown_scope",
            doc(with(&["grant_ceiling", "scope"], json!("project_write"))),
            Reject(RoleError::Shape),
        ),
        (
            "unknown_behavior",
            doc(with(&["required_runtime_behaviors"], json!(["teleport"]))),
            Reject(RoleError::Shape),
        ),
        (
            "unknown_input",
            doc(with(&["inputs"], json!(["ambient_context"]))),
            Reject(RoleError::Shape),
        ),
        (
            "unknown_disposition",
            doc(with(&["indeterminate_disposition"], json!("retry"))),
            Reject(RoleError::Shape),
        ),
        (
            "string_version",
            doc(with(&["version"], json!("1"))),
            Reject(RoleError::Shape),
        ),
        (
            "version_above_u32",
            doc(with(&["version"], json!(4_294_967_296_u64))),
            Reject(RoleError::Shape),
        ),
        (
            "cardinality_above_u8",
            doc(with(&["cardinality"], json!({"min": 1, "max": 300}))),
            Reject(RoleError::Shape),
        ),
        ("top_level_array", doc(json!([])), Reject(RoleError::Shape)),
        (
            "zero_version",
            doc(with(&["version"], json!(0))),
            Reject(invalid("version")),
        ),
        (
            "uppercase_key",
            doc(with(&["key"], json!("Digest"))),
            Reject(invalid("key")),
        ),
        (
            "double_underscore_key",
            doc(with(&["key"], json!("di__gest"))),
            Reject(invalid("key")),
        ),
        (
            "long_key",
            doc(with(&["key"], json!("a".repeat(65)))),
            Reject(invalid("key")),
        ),
        (
            "empty_purpose",
            doc(with(&["purpose"], json!(""))),
            Reject(invalid("purpose")),
        ),
        (
            "control_in_purpose",
            doc(with(&["purpose"], json!("line\nbreak"))),
            Reject(invalid("purpose")),
        ),
        (
            "c1_control_in_purpose",
            doc(with(&["purpose"], json!("a\u{0085}b"))),
            Reject(invalid("purpose")),
        ),
        (
            "duplicate_capability",
            doc(with(
                &["grant_ceiling", "capabilities"],
                json!(["analysis.read", "analysis.read"]),
            )),
            Reject(invalid("grant_ceiling.capabilities")),
        ),
        (
            "one_word_capability",
            doc(with(
                &["grant_ceiling", "capabilities"],
                json!(["analysis"]),
            )),
            Reject(invalid("grant_ceiling.capabilities")),
        ),
        (
            "wildcard_capability",
            doc(with(
                &["grant_ceiling", "capabilities"],
                json!(["analysis.*"]),
            )),
            Reject(invalid("grant_ceiling.capabilities")),
        ),
        (
            "too_many_capabilities",
            doc(with(&["grant_ceiling", "capabilities"], json!(many_caps))),
            Reject(invalid("grant_ceiling.capabilities")),
        ),
        (
            "scope_without_capability",
            doc(with(&["grant_ceiling", "capabilities"], json!([]))),
            Reject(invalid("grant_ceiling.scope")),
        ),
        (
            "duplicate_behavior",
            doc(with(
                &["required_runtime_behaviors"],
                json!(["stream", "stream"]),
            )),
            Reject(invalid("required_runtime_behaviors")),
        ),
        (
            "empty_inputs",
            doc(with(&["inputs"], json!([]))),
            Reject(invalid("inputs")),
        ),
        (
            "predecessor_without_dependency",
            doc(orphan),
            Reject(invalid("inputs")),
        ),
        (
            "no_terminal_result",
            doc(with(
                &["evidence_obligations"],
                json!(["entry_acknowledgement"]),
            )),
            Reject(invalid("evidence_obligations")),
        ),
        (
            "duplicate_dependency",
            doc(with(&["depends_on"], json!(["a_role", "a_role"]))),
            Reject(invalid("depends_on")),
        ),
        (
            "too_many_dependencies",
            doc(with(&["depends_on"], json!(many_refs))),
            Reject(invalid("depends_on")),
        ),
        (
            "bad_separated_key",
            doc(with(&["separated_from"], json!(["Bad"]))),
            Reject(invalid("separated_from")),
        ),
        (
            "cardinality_zero",
            doc(with(&["cardinality"], json!({"min": 0, "max": 1}))),
            Reject(invalid("cardinality")),
        ),
        (
            "cardinality_seventeen",
            doc(with(&["cardinality"], json!({"min": 1, "max": 17}))),
            Reject(invalid("cardinality")),
        ),
        ("invalid_json", b"{".to_vec(), Reject(RoleError::Shape)),
        // Refused only by the decoder.
        (
            "unsorted_capabilities",
            doc(with(
                &["grant_ceiling", "capabilities"],
                json!(["artifact.write", "analysis.read"]),
            )),
            ParserOnly(invalid("grant_ceiling.capabilities"), "strictly ascending"),
        ),
        (
            "unsorted_behaviors",
            doc(with(
                &["required_runtime_behaviors"],
                json!(["stream", "preassigned_session_id"]),
            )),
            ParserOnly(invalid("required_runtime_behaviors"), "strictly ascending"),
        ),
        (
            "unsorted_inputs",
            doc(with(
                &["inputs"],
                json!(["signed_input", "predecessor_result"]),
            )),
            ParserOnly(invalid("inputs"), "strictly ascending"),
        ),
        (
            "unsorted_evidence",
            doc(with(
                &["evidence_obligations"],
                json!(["terminal_result", "entry_acknowledgement"]),
            )),
            ParserOnly(invalid("evidence_obligations"), "strictly ascending"),
        ),
        (
            "unsorted_dependencies",
            doc(with(&["depends_on"], json!(["b_role", "a_role"]))),
            ParserOnly(invalid("depends_on"), "strictly ascending"),
        ),
        (
            "self_dependency",
            doc(with(&["depends_on"], json!(["synthetic_checker"]))),
            ParserOnly(invalid("depends_on"), "never its own key"),
        ),
        (
            "self_separation",
            doc(with(&["separated_from"], json!(["synthetic_checker"]))),
            ParserOnly(invalid("separated_from"), "never its own key"),
        ),
        (
            "cardinality_min_above_max",
            doc(with(&["cardinality"], json!({"min": 2, "max": 1}))),
            ParserOnly(invalid("cardinality"), "min not above max"),
        ),
        (
            "multibyte_purpose_over_512_bytes",
            doc(with(&["purpose"], json!("é".repeat(300)))),
            ParserOnly(invalid("purpose"), "byte lengths"),
        ),
        (
            "oversized_document",
            padded,
            ParserOnly(RoleError::TooLarge, "document size"),
        ),
        (
            "fractional_spelling_of_an_integer",
            doc(with(&["version"], json!(1.0))),
            ParserOnly(RoleError::Shape, "integral spelling"),
        ),
        (
            "duplicate_json_key",
            duplicate_key,
            ParserOnly(RoleError::Shape, "duplicate keys"),
        ),
    ]
}

#[test]
fn schema_and_decoder_agree_on_the_corpus() {
    let (schemas, index) = compiled();
    let mut failures = Vec::new();
    for (name, bytes, expect) in cases() {
        let decoded = RoleDefinition::decode(&bytes).map(|_| ());
        let schema_ok = serde_json::from_slice::<Value>(&bytes)
            .ok()
            .is_some_and(|instance| schemas.validate(&instance, index).is_ok());
        let (want_decoder, want_schema) = match expect {
            Expect::Accept => (Ok(()), true),
            Expect::Reject(error) => (Err(error), false),
            Expect::ParserOnly(error, _) => (Err(error), true),
        };
        if decoded != want_decoder || schema_ok != want_schema {
            failures.push(format!(
                "{name}: decoder {decoded:?} (want {want_decoder:?}), schema accepts {schema_ok} (want {want_schema})"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn every_parser_only_rule_is_documented() {
    let readme = String::from_utf8(std::fs::read(repo().join(README_FILE)).unwrap()).unwrap();
    let section = readme
        .split("## Parser-only rules")
        .nth(1)
        .expect("README has a parser-only section")
        .split("\n## ")
        .next()
        .unwrap();
    for (name, _, expect) in cases() {
        if let Expect::ParserOnly(_, rule) = expect {
            assert!(
                section.contains(&format!("**{rule}**")),
                "{name}: rule {rule:?} is not in the README's parser-only table"
            );
        }
    }
}

#[test]
fn the_schema_states_the_closed_vocabularies_exactly() {
    use psyche_core::contracts::role::{
        EvidenceObligation, IndeterminateDisposition, RoleInput, RuntimeBehavior, ScopePolicy,
    };
    let schema: Value =
        serde_json::from_slice(&std::fs::read(repo().join(SCHEMA_FILE)).unwrap()).unwrap();
    let spellings = |all: Vec<&'static str>| -> Value {
        let mut all = all;
        all.sort_unstable();
        json!(all)
    };
    let p = &schema["properties"];
    assert_eq!(
        p["grant_ceiling"]["properties"]["scope"]["enum"],
        spellings(ScopePolicy::ALL.iter().map(|v| v.as_str()).collect())
    );
    assert_eq!(
        p["required_runtime_behaviors"]["items"]["enum"],
        spellings(RuntimeBehavior::ALL.iter().map(|v| v.as_str()).collect())
    );
    assert_eq!(
        p["inputs"]["items"]["enum"],
        spellings(RoleInput::ALL.iter().map(|v| v.as_str()).collect())
    );
    assert_eq!(
        p["evidence_obligations"]["items"]["enum"],
        spellings(EvidenceObligation::ALL.iter().map(|v| v.as_str()).collect())
    );
    assert_eq!(IndeterminateDisposition::ALL.len(), 1);
    assert_eq!(
        p["indeterminate_disposition"]["const"],
        json!(IndeterminateDisposition::ALL[0].as_str())
    );
}
