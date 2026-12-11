//! Admission of the experimental `coven.psyche.role-catalog.v1` profile
//! (#127, M4a; OpenCoven/coven#1964).
//!
//! A Coven request pins the orchestration role catalog it was planned against.
//! The signed invocation enrollment names each worker's role, enrollment,
//! executable and explicit familiar restriction. Psyche refuses a catalog it
//! does not support, then derives every authority bound and admits the
//! workers through [`psyche_core::contracts::role::assignment::admit`]:
//!
//! - **Coven grant:** the descriptor Psyche requires Coven to sign commits each
//!   worker's role ceiling, exactly as the two-lane descriptor does.
//! - **Delegation and Threads decision:** the capabilities the signed execution
//!   binding grants the attempt, over the attempt's signed input. Both come
//!   from that one binding, so neither can widen what the other allows.
//! - **Familiar restriction:** only the explicit, signed `"unrestricted"`. A
//!   missing value is a missing bound, and any other value is uninterpretable.
//!   Both are denials.
//!
//! Nothing here verifies signatures, reserves an attempt or dispatches a
//! worker. The signed packet path admits through [`admit`] after both
//! signatures verify. The runtime binds the admitted set in its role host
//! store and runs catalog v1's digest and verifier lanes through the two-lane
//! executor (M4b-2).
//!
//! A role-catalog result has its own profile, [`RESULT`], in the two-lane
//! result's shape. It also carries `catalogDigest` and `admittedDigest`, and
//! each worker's assignment digest commits both, so a receipt is tied to the
//! original binding (owner decision on #127).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use psyche_core::contracts::role::assignment::{
    AdmittedAssignments, AssignmentDenial, AssignmentProposal, FamiliarRestriction, GrantBound,
    MAX_ASSIGNMENTS, ProposedAssignment, admit as admit_proposal,
};
use psyche_core::contracts::role::{ResolvedCatalog, RoleCatalog, RoleDefinition, ScopePolicy};
use psyche_core::digest::Sha256Digest;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// Opt-in invocation profile, shared with the producer's definition.
pub const PROFILE: &str = "coven.psyche.role-catalog.v1";
/// Authority descriptor version of this profile.
pub const DESCRIPTOR_VERSION: &str = "role-catalog.1";
/// Result profile of a role-catalog execution.
pub const RESULT: &str = "psyche.automation.role-catalog-result.v1";
/// The only operation catalog v1 composes.
const OPERATION: &str = "sha256-then-verify";
/// Longest public input, as in every other profile.
const MAX_TEXT_BYTES: usize = 4096;
/// The only familiar restriction Psyche interprets today.
const UNRESTRICTED: &str = "unrestricted";

const CATALOG_V1: &[u8] =
    include_bytes!("../../../../profiles/orchestration-roles/catalog.v1.json");
const DIGEST_V1: &[u8] =
    include_bytes!("../../../../profiles/orchestration-roles/roles/digest.v1.json");
const VERIFIER_V1: &[u8] =
    include_bytes!("../../../../profiles/orchestration-roles/roles/verifier.v1.json");

/// One role-catalog profile: its names, its single operation and the one catalog it
/// admits. A profile never admits another profile's catalog.
#[derive(Debug)]
pub(super) struct Spec {
    pub(super) profile: &'static str,
    pub(super) operation: &'static str,
    pub(super) catalog: fn() -> Option<&'static ResolvedCatalog>,
}

static V1: Spec = Spec {
    profile: PROFILE,
    operation: OPERATION,
    catalog: catalog_v1,
};

/// Why a role-catalog request was not admitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The request or enrollment is outside the profile.
    Invalid,
    /// Psyche does not support the pinned catalog.
    UnsupportedCatalog,
    /// Admission refused the workers. Every denial, ascending.
    Denied(Vec<AssignmentDenial>),
}

/// A request admitted under a supported catalog.
#[derive(Debug, Clone)]
pub struct Admitted {
    /// The catalog the request pinned.
    pub catalog: ResolvedCatalog,
    /// The admitted set, ready for the role host store.
    pub assignments: AdmittedAssignments,
    /// The descriptor Coven must sign for these workers.
    pub descriptor: Value,
    /// The enrollment exactly as the producer signed it. The host compares it
    /// with its owner's enrollment before any worker runs.
    pub enrollment: Value,
    /// The profile this request was admitted under.
    pub(super) spec: &'static Spec,
}

impl Admitted {
    /// Pin of the admitted set: SHA-256 over its canonical bytes. The role
    /// host store commits exactly this pin when it binds the execution.
    pub fn admitted_digest(&self) -> super::Result<Sha256Digest> {
        self.assignments.digest().map_err(|_| super::Error::Invalid)
    }

    /// The signed descriptor entry of the worker assigned `role`. Both catalogs
    /// assign each of their roles exactly once.
    pub fn lane(&self, role: &str) -> Option<&Value> {
        let workers = self.descriptor["workers"].as_array()?;
        let mut lanes = workers.iter().filter(|worker| worker["role"] == role);
        let lane = lanes.next()?;
        lanes.next().is_none().then_some(lane)
    }
}

impl super::Packet {
    /// The assignment digest of one lane: the two-lane correlation, with the
    /// admitting profile's descriptor entry, the catalog and the bound admitted set.
    pub(super) fn role_assignment_digest(
        &self,
        admitted: &Admitted,
        execution_id: &str,
        role: &str,
        dependency: Option<&str>,
    ) -> super::Result<String> {
        let worker = admitted.lane(role).ok_or(super::Error::Grant)?;
        let invocation = &self.value["invocation"];
        super::wire_digest(&json!({
            "profile": admitted.spec.profile,
            "executionId": execution_id,
            "producerInstance": invocation["producerInstance"],
            "attemptId": invocation["attemptId"],
            "invocationKey": invocation["invocationKey"],
            "requestDigest": invocation["requestDigest"],
            "bindingDigest": invocation["bindingDigest"],
            "invocationDigest": invocation["integrity"]["value"],
            "worker": worker,
            "dependency": dependency,
            "catalogDigest": admitted.catalog.catalog_digest().as_str(),
            "admittedDigest": admitted.admitted_digest()?.as_str()
        }))
    }

    /// Marks a correlated result as this profile's, committing the catalog
    /// and the bound admitted set.
    pub(super) fn role_result(&self, admitted: &Admitted, result: &mut Value) -> super::Result<()> {
        result["profile"] = json!(RESULT);
        result["catalogDigest"] = json!(admitted.catalog.catalog_digest().as_str());
        result["admittedDigest"] = json!(admitted.admitted_digest()?.as_str());
        Ok(())
    }
}

/// One worker the producer enrolled for a role.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Worker {
    role: String,
    id: String,
    executable_digest: String,
    #[serde(default)]
    familiar_restriction: Option<String>,
}

/// The signed enrollment of one role-catalog invocation.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Enrollment {
    catalog_digest: String,
    workers: Vec<Worker>,
}

/// Whether `enrollment` has exactly the members of a signed role enrollment. Anything
/// else, such as a worker that carries its own grant, can never be admitted.
pub(super) fn is_enrollment(enrollment: &Value) -> bool {
    serde_json::from_value::<Enrollment>(enrollment.clone()).is_ok()
}

/// The catalogs Psyche admits under this profile, for the host to advertise.
pub fn supported_catalogs() -> Vec<Sha256Digest> {
    catalog_v1()
        .map(|catalog| catalog.catalog_digest().clone())
        .into_iter()
        .collect()
}

/// The embedded catalog v1. If it ever failed to resolve, no catalog would be
/// supported and every request would be refused: admission fails closed.
fn catalog_v1() -> Option<&'static ResolvedCatalog> {
    static CATALOG: OnceLock<Option<ResolvedCatalog>> = OnceLock::new();
    CATALOG
        .get_or_init(|| {
            let mut definitions = Vec::new();
            for bytes in [DIGEST_V1, VERIFIER_V1] {
                definitions.push(RoleDefinition::decode_canonical(bytes).ok()?);
            }
            RoleCatalog::decode_canonical(CATALOG_V1)
                .ok()?
                .resolve(&definitions)
                .ok()
        })
        .as_ref()
}

/// Admits a role-catalog request, its signed enrollment and the capabilities
/// the signed execution binding grants the attempt.
pub fn admit(request: &Value, enrollment: &Value, granted: &[String]) -> Result<Admitted, Refusal> {
    admit_under(&V1, request, enrollment, granted)
}

/// Admission under one profile. Only that profile's catalog is supported.
pub(super) fn admit_under(
    spec: &'static Spec,
    request: &Value,
    enrollment: &Value,
    granted: &[String],
) -> Result<Admitted, Refusal> {
    let signed = enrollment.clone();
    let pin = request_pin(spec, request)?;
    let enrollment = enrollment_of(enrollment, &pin)?;
    let catalog = (spec.catalog)()
        .filter(|catalog| catalog.catalog_digest() == &pin)
        .ok_or(Refusal::UnsupportedCatalog)?;
    let attempt = GrantBound {
        capabilities: granted.to_vec(),
        scope: if granted.is_empty() {
            ScopePolicy::None
        } else {
            ScopePolicy::SignedInputRead
        },
    };
    let assignments = enrollment
        .workers
        .iter()
        .map(|worker| ProposedAssignment {
            role: worker.role.clone(),
            enrollment: worker.id.clone(),
            // The Psyche runtime declares no optional behavior.
            runtime_behaviors: Vec::new(),
            coven_grant: catalog.get(&worker.role).map(|role| GrantBound {
                capabilities: role.grant_ceiling.capabilities.clone(),
                scope: role.grant_ceiling.scope,
            }),
            delegation: Some(attempt.clone()),
            threads_decision: Some(attempt.clone()),
            familiar: worker
                .familiar_restriction
                .as_deref()
                .map(|value| match value {
                    UNRESTRICTED => FamiliarRestriction::Unrestricted,
                    _ => FamiliarRestriction::Uninterpretable,
                }),
        })
        .collect();
    let proposal = AssignmentProposal {
        catalog_digest: pin.clone(),
        assignments,
    };
    let assignments = admit_proposal(catalog, &proposal).map_err(Refusal::Denied)?;
    let descriptor = descriptor(spec, catalog, &enrollment)?;
    Ok(Admitted {
        catalog: catalog.clone(),
        assignments,
        descriptor,
        enrollment: signed,
        spec,
    })
}

/// Whether a request is exactly this profile's shape, for the signed packet path.
pub(super) fn is_request(request: &Value) -> bool {
    request_pin(&V1, request).is_ok()
}

pub(super) fn request_pin(spec: &Spec, request: &Value) -> Result<Sha256Digest, Refusal> {
    let object = request.as_object().ok_or(Refusal::Invalid)?;
    let keys = ["catalogDigest", "operation", "profile", "text"];
    let valid = object.len() == keys.len()
        && keys.iter().all(|key| object.contains_key(*key))
        && request["profile"] == spec.profile
        && request["operation"] == spec.operation
        && request["text"]
            .as_str()
            .is_some_and(|text| text.len() <= MAX_TEXT_BYTES);
    if !valid {
        return Err(Refusal::Invalid);
    }
    digest(&request["catalogDigest"]).ok_or(Refusal::Invalid)
}

fn enrollment_of(value: &Value, pin: &Sha256Digest) -> Result<Enrollment, Refusal> {
    let enrollment: Enrollment =
        serde_json::from_value(value.clone()).map_err(|_| Refusal::Invalid)?;
    let same_catalog = Sha256Digest::parse(&enrollment.catalog_digest).is_ok_and(|d| &d == pin);
    let workers = &enrollment.workers;
    if !same_catalog || workers.is_empty() || workers.len() > MAX_ASSIGNMENTS {
        return Err(Refusal::Invalid);
    }
    // Each enrollment runs exactly one executable, and each executable stands
    // behind exactly one enrollment, as in the two-lane pair.
    let mut executable_of = BTreeMap::new();
    let mut enrollment_of = BTreeMap::new();
    for worker in workers {
        if !known_id(&worker.id) || digest(&json!(worker.executable_digest)).is_none() {
            return Err(Refusal::Invalid);
        }
        let executable = executable_of
            .entry(worker.id.as_str())
            .or_insert(worker.executable_digest.as_str());
        let id = enrollment_of
            .entry(worker.executable_digest.as_str())
            .or_insert(worker.id.as_str());
        if *executable != worker.executable_digest || *id != worker.id {
            return Err(Refusal::Invalid);
        }
    }
    Ok(enrollment)
}

/// The descriptor Coven signs: each admitted worker with exactly its role
/// ceiling, ordered by role and then enrollment.
fn descriptor(
    spec: &Spec,
    catalog: &ResolvedCatalog,
    enrollment: &Enrollment,
) -> Result<Value, Refusal> {
    let mut workers: Vec<&Worker> = enrollment.workers.iter().collect();
    workers.sort_by(|a, b| (&a.role, &a.id).cmp(&(&b.role, &b.id)));
    let workers = workers
        .into_iter()
        .map(|worker| {
            let role = catalog.get(&worker.role).ok_or(Refusal::Invalid)?;
            let scopes = match role.grant_ceiling.scope {
                ScopePolicy::None => json!([]),
                ScopePolicy::SignedInputRead => json!([
                    {"kind":"filesystem","root":"project","path":"psyche-input.txt","access":"read","recursive":false}
                ]),
            };
            let mut entry = Map::new();
            entry.insert("role".into(), json!(worker.role));
            entry.insert(
                "enrollment".into(),
                json!({"id": worker.id, "executableDigest": worker.executable_digest}),
            );
            entry.insert(
                "capabilities".into(),
                json!(role.grant_ceiling.capabilities),
            );
            entry.insert("scopes".into(), scopes);
            Ok(Value::Object(entry))
        })
        .collect::<Result<Vec<_>, Refusal>>()?;
    Ok(json!({
        "profile": spec.profile,
        "runtime": "psyche",
        "operation": spec.operation,
        "maxTextBytes": MAX_TEXT_BYTES,
        "catalogDigest": catalog.catalog_digest().as_str(),
        "workers": workers,
    }))
}

fn digest(value: &Value) -> Option<Sha256Digest> {
    let text = value.as_str()?;
    let hex = text.strip_prefix("sha256:")?;
    let lower = hex.len() == 64
        && hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    lower.then(|| Sha256Digest::parse(text).ok()).flatten()
}

/// The pair's enrollment identity rule: 1–128 bytes of `[A-Za-z0-9-._:]`.
fn known_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-._:".contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signed_packet_path_recognizes_exactly_this_request_shape() {
        let mut request = json!({"profile": PROFILE, "operation": OPERATION, "text": "x",
            "catalogDigest": supported_catalogs()[0].as_str()});
        assert_eq!(super::super::pair::request_profile(&request), Ok(PROFILE));
        request["expectedDigest"] = json!(supported_catalogs()[0].as_str());
        assert!(super::super::pair::request_profile(&request).is_err());
    }

    #[test]
    fn the_embedded_catalog_is_catalog_v1() {
        assert_eq!(
            supported_catalogs()[0].as_str(),
            "sha256:82a3236df417fa7dfa109838c7af48ceebe76aaa0528361a09f32b40e637e19e"
        );
    }
}
