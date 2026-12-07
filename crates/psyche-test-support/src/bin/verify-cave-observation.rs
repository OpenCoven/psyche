//! Offline conformance runner for the experimental Cave observation profile.
//!
//! Row 17's read-only observation half, approved on 7 December 2026, lets Cave
//! decode and render six existing kinds at one exact pin
//! (`docs/PROTOCOL-OWNERSHIP.md`, "Read-only Cave observation"). The runner
//! checks an extracted kit directory: its exact member set and each member's
//! SHA-256, the manifest's provenance, every selected vector's canonical bytes
//! and digest, each vector against its JSON Schema, the task and lane
//! projection, and every denial, canonicalization and outside-profile case.
//! The selection, vectors, schemas, projection and cases are compiled in, so a
//! kit cannot narrow or replace them by editing its own manifest. It never
//! opens a network connection, reads no credential and grants no dispatch,
//! approval or completion authority. The caller authenticates the archive
//! against an independently recorded SHA-256 before extracting it.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use psyche_core::contracts::{
    ContractError, RejectedDocument, RejectionReason, SchemaKind, SchemaVersion, decode_document,
};
use psyche_core::digest::{Sha256Digest, canonical_bytes};
use serde::Deserialize;
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{Value, json};

/// The only profile format this runner accepts.
const FORMAT: &str = "psyche.experimental.cave-observation.v1";
const FORMAT_FAMILY: &str = "psyche.experimental.cave-observation.v";
const DENIALS_FORMAT: &str = "psyche.experimental.cave-observation.denials.v1";
const STATUS: &str = "experimental-prerelease";
const PROJECTION: &str = "projection.v1.json";
const PROJECTION_PROFILE: &str = "psyche.experimental.task-lane-projection.v1";
const MANIFEST: &str = "manifest.json";
const DENIALS: &str = "denials.json";
const RUNNER: &str = "bin/verify-cave-observation";
const DOCUMENT_LIMIT: u64 = 1_048_576;
const MEMBER_LIMIT: u64 = 33_554_432;
const MAX_MEMBERS: usize = 32;
const SUBJECT_LIMIT: usize = 96;
const TEXT_LIMIT: usize = 128;

const TARGETS: &[&str] = &["aarch64-apple-darwin", "x86_64-unknown-linux-gnu"];

/// Members every kit carries in addition to the runner and the per-kind
/// vectors and schemas.
const FIXED_MEMBERS: &[&str] = &["LICENSE", "README.md", DENIALS, PROJECTION];

/// Cases `make_denials.py` generates for every selected kind.
const KIND_CASES: &[&str] = &[
    "unknown_major_v2",
    "downgrade_major_v0",
    "unknown_field",
    "reordered_keys",
    "whitespace",
];
/// Kinds with a closed state or decision member Cave renders.
const STATE_CASES: &[&str] = &[
    "graph/unknown_state",
    "graph_node/unknown_state",
    "approval_response/unknown_state",
];
const GLOBAL_CASES: &[&str] = &[
    "unknown_schema_kind",
    "malformed_major",
    "missing_schema_version",
    "duplicate_key",
    "trailing_data",
    "truncated",
    "not_an_object",
    "outside_profile_approval_consumption",
    "outside_profile_delegation",
];

macro_rules! vector {
    ($kind:literal) => {
        include_bytes!(concat!(
            "../../../psyche-core/tests/fixtures/vectors/psyche.",
            $kind,
            ".v1.json"
        )) as &[u8]
    };
}

macro_rules! schema {
    ($kind:literal) => {
        include_str!(concat!(
            "../../../../schemas/psyche.",
            $kind,
            ".v1.schema.json"
        ))
    };
}

/// The approved selection: each kind with its vector and schema, compiled in.
/// Every kind is experimental. A kind not listed here is outside the profile.
const SELECTION: &[(SchemaKind, &[u8], &str)] = &[
    (SchemaKind::Graph, vector!("graph"), schema!("graph")),
    (
        SchemaKind::GraphNode,
        vector!("graph_node"),
        schema!("graph_node"),
    ),
    (
        SchemaKind::ExecutionBinding,
        vector!("execution_binding"),
        schema!("execution_binding"),
    ),
    (
        SchemaKind::Recovery,
        vector!("recovery"),
        schema!("recovery"),
    ),
    (
        SchemaKind::Approval,
        vector!("approval"),
        schema!("approval"),
    ),
    (
        SchemaKind::ApprovalResponse,
        vector!("approval_response"),
        schema!("approval_response"),
    ),
];

const EMBEDDED_PROJECTION: &str =
    include_str!("../../../../profiles/task-lane-projection/projection.v1.json");

/// The generated cases, compiled in. A Windows checkout may have converted
/// the working-tree file's line endings; the generator writes LF only and no
/// case contains a raw carriage return.
const EMBEDDED_DENIALS: &str = include_str!("../../../../profiles/cave-observation/denials.json");

/// A bounded refusal. The subject is a member path or case name, filtered to a
/// safe character set and truncated, never raw input bytes.
struct Refusal {
    code: &'static str,
    subject: Option<String>,
}

fn refuse(code: &'static str) -> Refusal {
    Refusal {
        code,
        subject: None,
    }
}

fn refuse_at(code: &'static str, subject: &str) -> Refusal {
    let safe: String = subject
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
        .take(SUBJECT_LIMIT)
        .collect();
    Refusal {
        code,
        subject: Some(safe),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    status: String,
    repository: String,
    source_commit: String,
    target: String,
    rustc: String,
    cargo: String,
    rust_channel: String,
    build_profile: String,
    cargo_locked: bool,
    cargo_lock_sha256: String,
    kinds: BTreeMap<String, KindEntry>,
    projection: ProjectionEntry,
    files: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KindEntry {
    class: String,
    vector: String,
    sha256: String,
    schema: String,
    schema_sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectionEntry {
    profile: String,
    path: String,
    sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Denials {
    format: String,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    input: String,
    expect: Value,
}

/// Parses any JSON value and fails on a duplicate object key at any depth.
struct NoDuplicates;

impl<'de> Deserialize<'de> for NoDuplicates {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(NoDuplicatesVisitor)
    }
}

struct NoDuplicatesVisitor;

impl<'de> Visitor<'de> for NoDuplicatesVisitor {
    type Value = NoDuplicates;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("JSON without duplicate keys")
    }

    fn visit_bool<E>(self, _: bool) -> Result<NoDuplicates, E> {
        Ok(NoDuplicates)
    }
    fn visit_i64<E>(self, _: i64) -> Result<NoDuplicates, E> {
        Ok(NoDuplicates)
    }
    fn visit_u64<E>(self, _: u64) -> Result<NoDuplicates, E> {
        Ok(NoDuplicates)
    }
    fn visit_f64<E>(self, _: f64) -> Result<NoDuplicates, E> {
        Ok(NoDuplicates)
    }
    fn visit_str<E>(self, _: &str) -> Result<NoDuplicates, E> {
        Ok(NoDuplicates)
    }
    fn visit_unit<E>(self) -> Result<NoDuplicates, E> {
        Ok(NoDuplicates)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<NoDuplicates, A::Error> {
        while seq.next_element::<NoDuplicates>()?.is_some() {}
        Ok(NoDuplicates)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<NoDuplicates, A::Error> {
        let mut keys = BTreeSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !keys.insert(key) {
                return Err(de::Error::custom("duplicate key"));
            }
            map.next_value_seed(NoDuplicatesSeed)?;
        }
        Ok(NoDuplicates)
    }
}

struct NoDuplicatesSeed;

impl<'de> DeserializeSeed<'de> for NoDuplicatesSeed {
    type Value = NoDuplicates;

    fn deserialize<D: de::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<NoDuplicates, D::Error> {
        NoDuplicates::deserialize(deserializer)
    }
}

fn strict<'a, T: Deserialize<'a>>(bytes: &'a [u8], code: &'static str) -> Result<T, Refusal> {
    serde_json::from_slice::<NoDuplicates>(bytes).map_err(|_| refuse(code))?;
    serde_json::from_slice(bytes).map_err(|_| refuse(code))
}

fn kind_name(kind: SchemaKind) -> String {
    let full = SchemaVersion { kind, major: 1 }.to_string();
    full.strip_prefix("psyche.")
        .and_then(|rest| rest.strip_suffix(".v1"))
        .unwrap_or_default()
        .to_owned()
}

fn lf(text: &str) -> Vec<u8> {
    text.replace("\r\n", "\n").into_bytes()
}

/// The profile-local wire form of a decode rejection. It serializes the same
/// payload-light classification the store would quarantine.
fn rejection(bytes: &[u8], error: ContractError) -> Value {
    match RejectedDocument::from_decode_error(bytes, error).reason {
        RejectionReason::TooLarge => json!({"result": "rejected", "code": "too_large"}),
        RejectionReason::UnknownSchema => json!({"result": "rejected", "code": "unknown_schema"}),
        RejectionReason::UnsupportedMajor { found, supported } => json!({
            "result": "rejected", "code": "unsupported_major", "found": found, "supported": supported,
        }),
        RejectionReason::UnknownEnumValue { schema, field } => json!({
            "result": "rejected", "code": "unknown_enum_value", "schema": kind_name(schema), "field": field,
        }),
        RejectionReason::InvalidShape { schema, field } => json!({
            "result": "rejected", "code": "invalid_shape", "schema": kind_name(schema), "field": field,
        }),
    }
}

/// What a Cave reader must conclude about one document: a decoded document of
/// a kind outside the selection is unavailable, not rendered.
fn classify(input: &[u8]) -> Value {
    match decode_document(input) {
        Err(error) => rejection(input, error),
        Ok(document) => {
            let kind = document.schema_version().kind;
            if SELECTION.iter().any(|(selected, _, _)| *selected == kind) {
                json!({"result": "accepted", "schema": kind_name(kind)})
            } else {
                json!({"result": "outside_profile", "schema": kind_name(kind)})
            }
        }
    }
}

fn read_bounded(path: &Path, limit: u64, subject: &str) -> Result<Vec<u8>, Refusal> {
    let metadata = fs::symlink_metadata(path).map_err(|_| refuse_at("missing_member", subject))?;
    if !metadata.file_type().is_file() {
        return Err(refuse_at("member_invalid", subject));
    }
    if metadata.len() > limit {
        return Err(refuse_at("member_too_large", subject));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|_| refuse_at("member_unreadable", subject))?;
    if bytes.len() as u64 > limit {
        return Err(refuse_at("member_too_large", subject));
    }
    Ok(bytes)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256Digest::from_raw_bytes(bytes);
    digest
        .as_str()
        .strip_prefix("sha256:")
        .unwrap_or_default()
        .to_owned()
}

fn is_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_text(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= TEXT_LIMIT
        && value.bytes().all(|b| (0x20..0x7f).contains(&b))
}

/// Lists every regular file below `dir` as a `/`-separated relative path.
/// Links, devices, empty directories and non-UTF-8 names fail closed.
fn walk(dir: &Path, prefix: &str, out: &mut BTreeSet<String>) -> Result<(), Refusal> {
    let entries = fs::read_dir(dir).map_err(|_| refuse_at("member_unreadable", prefix))?;
    let mut empty = true;
    for entry in entries {
        empty = false;
        let entry = entry.map_err(|_| refuse_at("member_unreadable", prefix))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| refuse("unexpected_member"))?;
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let file_type = entry
            .file_type()
            .map_err(|_| refuse_at("member_unreadable", &relative))?;
        if file_type.is_dir() {
            walk(&entry.path(), &relative, out)?;
        } else if file_type.is_file() {
            out.insert(relative);
        } else {
            return Err(refuse_at("member_invalid", &relative));
        }
        if out.len() > MAX_MEMBERS {
            return Err(refuse("too_many_members"));
        }
    }
    if empty && !prefix.is_empty() {
        return Err(refuse_at("unexpected_member", prefix));
    }
    Ok(())
}

fn check_format(format: &str) -> Result<(), Refusal> {
    if format == FORMAT {
        return Ok(());
    }
    // Any other major of this family, older or newer, is refused rather than
    // read with this runner's assumptions.
    match format.strip_prefix(FORMAT_FAMILY) {
        Some(major) if !major.is_empty() && major.chars().all(|c| c.is_ascii_digit()) => {
            Err(refuse("unsupported_profile_version"))
        }
        _ => Err(refuse("unknown_profile")),
    }
}

struct Options {
    root: PathBuf,
    source: String,
    target: String,
}

/// `verify-cave-observation ROOT --source SHA --target TRIPLE`. Both pins are
/// required: the consumer states which producer and target it expects.
fn parse_args() -> Result<Options, Refusal> {
    let mut args = env::args_os().skip(1);
    let root = args
        .next()
        .map(PathBuf::from)
        .ok_or_else(|| refuse("usage"))?;
    let mut source = None;
    let mut target = None;
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .and_then(|raw| raw.into_string().ok())
            .ok_or_else(|| refuse("usage"))?;
        match flag.to_str() {
            Some("--source") if source.is_none() && is_hex(&value, 40) => source = Some(value),
            Some("--target") if target.is_none() && TARGETS.contains(&value.as_str()) => {
                target = Some(value);
            }
            _ => return Err(refuse("usage")),
        }
    }
    match (source, target) {
        (Some(source), Some(target)) => Ok(Options {
            root,
            source,
            target,
        }),
        _ => Err(refuse("usage")),
    }
}

// Only the supplied, authenticated schema and the built-in metaschema resolve.
struct OfflineLoader;

impl boon::UrlLoader for OfflineLoader {
    fn load(&self, _: &str) -> Result<Value, Box<dyn std::error::Error>> {
        Err("external schema resource refused".into())
    }
}

fn validate_against_schema(name: &str, schema: &[u8], vector: &[u8]) -> Result<(), Refusal> {
    let resource: Value =
        serde_json::from_slice(schema).map_err(|_| refuse_at("schema_invalid", name))?;
    let id = format!("urn:opencoven:psyche:schema:psyche.{name}.v1");
    if resource.get("$id").and_then(Value::as_str) != Some(id.as_str()) {
        return Err(refuse_at("schema_invalid", name));
    }
    let instance: Value =
        serde_json::from_slice(vector).map_err(|_| refuse_at("vector_rejected", name))?;
    let mut compiler = boon::Compiler::new();
    compiler.set_default_draft(boon::Draft::V2020_12);
    compiler.use_loader(Box::new(OfflineLoader));
    compiler
        .add_resource(&id, resource)
        .map_err(|_| refuse_at("schema_invalid", name))?;
    let mut schemas = boon::Schemas::new();
    let index = compiler
        .compile(&id, &mut schemas)
        .map_err(|_| refuse_at("schema_invalid", name))?;
    schemas
        .validate(&instance, index)
        .map_err(|_| refuse_at("schema_rejected_vector", name))
}

fn expected_members() -> BTreeSet<String> {
    let mut members: BTreeSet<String> = FIXED_MEMBERS
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    members.insert(RUNNER.to_owned());
    for (kind, _, _) in SELECTION {
        let name = kind_name(*kind);
        members.insert(format!("vectors/psyche.{name}.v1.json"));
        members.insert(format!("schemas/psyche.{name}.v1.schema.json"));
    }
    members
}

fn verify(options: &Options) -> Result<Value, Refusal> {
    let root = &options.root;
    let raw = read_bounded(&root.join(MANIFEST), DOCUMENT_LIMIT, MANIFEST)?;
    // Read the format alone first so an older or newer manifest is reported as
    // a version refusal and not as a shape error.
    let probe: Value = strict(&raw, "manifest_invalid")?;
    let format = probe
        .get("format")
        .and_then(Value::as_str)
        .ok_or_else(|| refuse("manifest_invalid"))?;
    check_format(format)?;
    let manifest: Manifest = strict(&raw, "manifest_invalid")?;
    if manifest.format != FORMAT
        || manifest.status != STATUS
        || manifest.repository != "OpenCoven/psyche"
        || manifest.build_profile != "release"
        || !manifest.cargo_locked
        || !is_text(&manifest.rustc)
        || !is_text(&manifest.cargo)
        || !is_text(&manifest.rust_channel)
        || !TARGETS.contains(&manifest.target.as_str())
        || !is_hex(&manifest.source_commit, 40)
        || !is_hex(&manifest.cargo_lock_sha256, 64)
    {
        return Err(refuse("manifest_invalid"));
    }
    if options.source != manifest.source_commit || options.target != manifest.target {
        return Err(refuse("provenance_mismatch"));
    }

    // The selection is the runner's, not the manifest's.
    let selected: BTreeSet<String> = SELECTION
        .iter()
        .map(|(kind, _, _)| kind_name(*kind))
        .collect();
    let listed: BTreeSet<String> = manifest.kinds.keys().cloned().collect();
    if let Some(odd) = listed.symmetric_difference(&selected).next() {
        return Err(refuse_at("selection_mismatch", odd));
    }
    for (name, entry) in &manifest.kinds {
        if entry.class != "experimental"
            || entry.vector != format!("vectors/psyche.{name}.v1.json")
            || entry.schema != format!("schemas/psyche.{name}.v1.schema.json")
        {
            return Err(refuse_at("selection_mismatch", name));
        }
    }
    if manifest.projection.profile != PROJECTION_PROFILE || manifest.projection.path != PROJECTION {
        return Err(refuse("projection_mismatch"));
    }

    // Members: exactly the expected set, each read once and hashed; every
    // later check uses these bytes.
    let expected = expected_members();
    let manifest_names: BTreeSet<String> = manifest.files.keys().cloned().collect();
    if let Some(odd) = manifest_names.symmetric_difference(&expected).next() {
        return Err(refuse_at("manifest_invalid", odd));
    }
    let mut present = BTreeSet::new();
    walk(root, "", &mut present)?;
    present.remove(MANIFEST);
    if let Some(extra) = present.difference(&expected).next() {
        return Err(refuse_at("unexpected_member", extra));
    }
    let mut members = BTreeMap::new();
    for (name, pinned) in &manifest.files {
        if !is_hex(pinned, 64) {
            return Err(refuse_at("manifest_invalid", name));
        }
        if !present.contains(name) {
            return Err(refuse_at("missing_member", name));
        }
        let bytes = read_bounded(&root.join(name), MEMBER_LIMIT, name)?;
        if sha256_hex(&bytes) != *pinned {
            return Err(refuse_at("member_digest_mismatch", name));
        }
        members.insert(name.clone(), bytes);
    }
    let member = |name: &str| {
        members
            .get(name)
            .ok_or_else(|| refuse_at("missing_member", name))
    };

    // The projection is the reviewed experimental file, unchanged.
    let projection = member(PROJECTION)?;
    if manifest.projection.sha256 != sha256_hex(projection) {
        return Err(refuse("projection_mismatch"));
    }
    if *projection != lf(EMBEDDED_PROJECTION) {
        return Err(refuse("projection_not_in_profile"));
    }

    let mut vectors = BTreeMap::new();
    for (kind, embedded_vector, embedded_schema) in SELECTION {
        let name = kind_name(*kind);
        let Some(entry) = manifest.kinds.get(&name) else {
            return Err(refuse_at("selection_mismatch", &name));
        };
        let schema = member(&entry.schema)?;
        if entry.schema_sha256 != sha256_hex(schema) {
            return Err(refuse_at("schema_digest_mismatch", &name));
        }
        if *schema != lf(embedded_schema) {
            return Err(refuse_at("schema_not_in_profile", &name));
        }
        let bytes = member(&entry.vector)?;
        let document = decode_document(bytes).map_err(|_| refuse_at("vector_rejected", &name))?;
        if document.schema_version().kind != *kind {
            return Err(refuse_at("kind_mismatch", &name));
        }
        let encoded =
            canonical_bytes(&document).map_err(|_| refuse_at("vector_rejected", &name))?;
        if encoded != *bytes {
            return Err(refuse_at("canonical_bytes_mismatch", &name));
        }
        if entry.sha256 != sha256_hex(bytes) {
            return Err(refuse_at("vector_digest_mismatch", &name));
        }
        if bytes.as_slice() != *embedded_vector {
            return Err(refuse_at("vector_not_in_profile", &name));
        }
        validate_against_schema(&name, schema, bytes)?;
        vectors.insert(name, bytes.clone());
    }

    let raw = member(DENIALS)?;
    let denials: Denials = strict(raw, "denials_invalid")?;
    if denials.format != DENIALS_FORMAT {
        return Err(refuse("denials_invalid"));
    }
    let mut required: BTreeSet<String> = GLOBAL_CASES
        .iter()
        .map(|case| format!("global/{case}"))
        .chain(STATE_CASES.iter().map(|case| (*case).to_owned()))
        .collect();
    for name in vectors.keys() {
        required.extend(KIND_CASES.iter().map(|case| format!("{name}/{case}")));
    }
    let mut names = BTreeSet::new();
    for case in &denials.cases {
        if !names.insert(case.name.clone()) {
            return Err(refuse_at("denials_invalid", &case.name));
        }
    }
    if let Some(missing) = required.symmetric_difference(&names).next() {
        return Err(refuse_at("denials_incomplete", missing));
    }
    let (mut rejected, mut canonicalized, mut outside) = (0_u32, 0_u32, 0_u32);
    for case in &denials.cases {
        let input = case.input.as_bytes();
        match case.expect.get("result").and_then(Value::as_str) {
            Some("rejected") => match classify(input) {
                actual if actual == case.expect => rejected += 1,
                actual if actual["result"] == "rejected" => {
                    return Err(refuse_at("denial_reason_mismatch", &case.name));
                }
                _ => return Err(refuse_at("denial_accepted", &case.name)),
            },
            Some("outside_profile") => {
                if classify(input) != case.expect {
                    return Err(refuse_at("outside_profile_mismatch", &case.name));
                }
                outside += 1;
            }
            Some("canonicalizes") => {
                let kind = case.expect.get("vector").and_then(Value::as_str);
                let vector = kind
                    .filter(|kind| {
                        case.expect == json!({"result": "canonicalizes", "vector": kind})
                    })
                    .and_then(|kind| vectors.get(kind))
                    .ok_or_else(|| refuse_at("denials_invalid", &case.name))?;
                let document = decode_document(input)
                    .map_err(|_| refuse_at("canonicalization_rejected", &case.name))?;
                let encoded = canonical_bytes(&document)
                    .map_err(|_| refuse_at("canonicalization_rejected", &case.name))?;
                if encoded != *vector || input == vector.as_slice() {
                    return Err(refuse_at("canonicalization_mismatch", &case.name));
                }
                canonicalized += 1;
            }
            _ => return Err(refuse_at("denials_invalid", &case.name)),
        }
    }
    if *raw != lf(EMBEDDED_DENIALS) {
        return Err(refuse("denials_not_in_profile"));
    }

    Ok(json!({
        "result": "passed",
        "code": "profile_verified",
        "profile": FORMAT,
        "source_commit": manifest.source_commit,
        "target": manifest.target,
        "members_verified": members.len(),
        "vectors_verified": vectors.len(),
        "schemas_verified": vectors.len(),
        "projection_verified": true,
        "denials_verified": rejected,
        "canonicalizations_verified": canonicalized,
        "outside_profile_verified": outside,
        "redispatch": false,
    }))
}

fn main() -> ExitCode {
    let outcome = parse_args().and_then(|options| verify(&options));
    let (report, code) = match outcome {
        Ok(report) => (report, ExitCode::SUCCESS),
        Err(refusal) => {
            let mut report = json!({"result": "denied", "code": refusal.code, "redispatch": false});
            if let (Some(subject), Some(object)) = (refusal.subject, report.as_object_mut()) {
                object.insert("subject".to_owned(), Value::String(subject));
            }
            (report, ExitCode::FAILURE)
        }
    };
    println!("{report}");
    code
}
