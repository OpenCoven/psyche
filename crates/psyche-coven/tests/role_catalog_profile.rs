//! Admission of the experimental `coven.psyche.role-catalog.v1` profile
//! (#127, M4a; OpenCoven/coven#1964).
//!
//! A Coven request names the catalog it was planned against, and Coven signs
//! each worker's role, enrollment and explicit familiar restriction. Psyche
//! refuses a catalog it does not support, derives every authority bound, and
//! admits the workers through the same pure admission as any other proposal.
//! A missing or uninterpretable familiar restriction is a denial, never
//! "unrestricted".
#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use psyche_core::contracts::role::assignment::{AssignmentDenial, Authority};
use psyche_coven::automation::pair::{self, Enrollment as PairEnrollment, Workers};
use psyche_coven::automation::role_catalog::{
    self, DESCRIPTOR_VERSION, PROFILE, Refusal, supported_catalogs,
};
use serde_json::{Value, json};

/// Catalog v1, as pinned in `profiles/orchestration-roles/README.md`.
const CATALOG_V1: &str = "sha256:82a3236df417fa7dfa109838c7af48ceebe76aaa0528361a09f32b40e637e19e";
/// The two-lane pair's admitted set with the descriptor's grants, as pinned by
/// `crates/psyche-core/tests/orchestration_role_admission.rs`.
const PAIR_ADMITTED: &str =
    "sha256:f4fda8c831174cee4b33da0d31c760977f93eb3df513bf28e17d9e6c3da98b04";

fn request() -> Value {
    json!({"profile": PROFILE, "operation": "sha256-then-verify", "text": "public input", "catalogDigest": CATALOG_V1})
}

fn worker(role: &str, id: &str, nibble: char) -> Value {
    json!({
        "role": role,
        "id": id,
        "executableDigest": format!("sha256:{}", nibble.to_string().repeat(64)),
        "familiarRestriction": "unrestricted"
    })
}

fn enrollment() -> Value {
    json!({
        "catalogDigest": CATALOG_V1,
        "workers": [worker("digest", "worker-digest", 'a'), worker("verifier", "worker-verifier", 'b')]
    })
}

fn granted() -> Vec<String> {
    vec!["analysis.read".to_owned()]
}

fn denials(refusal: Refusal) -> Vec<AssignmentDenial> {
    match refusal {
        Refusal::Denied(denials) => denials,
        other => panic!("expected admission denials, got {other:?}"),
    }
}

#[test]
fn psyche_supports_exactly_catalog_v1() {
    let supported: Vec<String> = supported_catalogs()
        .iter()
        .map(|digest| digest.as_str().to_owned())
        .collect();
    assert_eq!(supported, [CATALOG_V1]);
}

#[test]
fn the_two_lane_pair_admits_exactly_as_the_pure_resolver_does() {
    let admitted = role_catalog::admit(&request(), &enrollment(), &granted()).unwrap();
    assert_eq!(admitted.catalog.catalog_digest().as_str(), CATALOG_V1);
    assert_eq!(
        admitted.assignments.digest().unwrap().as_str(),
        PAIR_ADMITTED
    );
}

#[test]
fn worker_order_does_not_change_the_admission_or_the_descriptor() {
    let mut reversed = enrollment();
    reversed["workers"].as_array_mut().unwrap().reverse();
    let first = role_catalog::admit(&request(), &enrollment(), &granted()).unwrap();
    let second = role_catalog::admit(&request(), &reversed, &granted()).unwrap();
    assert_eq!(first.assignments, second.assignments);
    assert_eq!(first.descriptor, second.descriptor);
}

#[test]
fn the_descriptor_commits_the_pair_grants_under_its_own_profile() {
    let admitted = role_catalog::admit(&request(), &enrollment(), &granted()).unwrap();
    let pair = Workers {
        digest: PairEnrollment {
            id: "worker-digest".to_owned(),
            executable_digest: format!("sha256:{}", "a".repeat(64)),
        },
        verifier: PairEnrollment {
            id: "worker-verifier".to_owned(),
            executable_digest: format!("sha256:{}", "b".repeat(64)),
        },
    }
    .descriptor();
    let descriptor = &admitted.descriptor;
    assert_eq!(descriptor["profile"], json!(PROFILE));
    assert_eq!(descriptor["catalogDigest"], json!(CATALOG_V1));
    for key in ["runtime", "operation", "maxTextBytes", "workers"] {
        assert_eq!(descriptor[key], pair[key], "{key}");
    }
    assert_ne!(DESCRIPTOR_VERSION, pair::DESCRIPTOR_VERSION);
    assert_ne!(DESCRIPTOR_VERSION, pair::OUTCOME_DESCRIPTOR_VERSION);
}

#[test]
fn an_unsupported_catalog_is_refused_before_admission() {
    let other = format!("sha256:{}", "c".repeat(64));
    let mut request = request();
    request["catalogDigest"] = json!(other);
    let mut enrollment = enrollment();
    enrollment["catalogDigest"] = json!(other);
    assert!(matches!(
        role_catalog::admit(&request, &enrollment, &granted()),
        Err(Refusal::UnsupportedCatalog)
    ));
}

/// Catalog v2 (#157), as pinned in `profiles/orchestration-roles/README.md`.
const CATALOG_V2: &str = "sha256:d4a8dc99c987a9fddbc267b1682d3b20c1b0cc0d65b15e877329d89b12acedf1";

#[test]
fn this_profile_refuses_catalog_v2() {
    // Catalog v2 lists the working roles. This profile runs only catalog v1's
    // lanes, so it refuses the real v2 pin like any other unsupported catalog.
    let on_disk = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../profiles/orchestration-roles/catalog.v2.json"),
    )
    .unwrap();
    let pinned = psyche_core::contracts::role::RoleCatalog::decode_canonical(&on_disk)
        .unwrap()
        .digest()
        .unwrap();
    assert_eq!(pinned.as_str(), CATALOG_V2);

    let mut request = request();
    request["catalogDigest"] = json!(CATALOG_V2);
    let mut enrollment = enrollment();
    enrollment["catalogDigest"] = json!(CATALOG_V2);
    assert!(matches!(
        role_catalog::admit(&request, &enrollment, &granted()),
        Err(Refusal::UnsupportedCatalog)
    ));
    // Naming the working roles under it changes nothing: the pin is refused first.
    for (worker, role) in enrollment["workers"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip(["implementer", "reviewer"])
    {
        worker["role"] = json!(role);
    }
    assert!(matches!(
        role_catalog::admit(&request, &enrollment, &granted()),
        Err(Refusal::UnsupportedCatalog)
    ));
    assert!(
        supported_catalogs()
            .iter()
            .all(|c| c.as_str() != CATALOG_V2)
    );
}

#[test]
fn a_request_outside_the_profile_is_invalid() {
    let mut cases = Vec::new();
    for (key, value) in [
        ("profile", json!(pair::PROFILE)),
        ("operation", json!("sha256")),
        ("text", json!("x".repeat(4097))),
        ("text", json!(7)),
        ("catalogDigest", json!("sha256:ABC")),
        ("catalogDigest", json!(null)),
    ] {
        let mut request = request();
        request[key] = value;
        cases.push(request);
    }
    let mut extra = request();
    extra["expectedDigest"] = json!(CATALOG_V1);
    cases.push(extra);
    let mut missing = request();
    missing.as_object_mut().unwrap().remove("catalogDigest");
    cases.push(missing);
    for request in cases {
        assert!(
            matches!(
                role_catalog::admit(&request, &enrollment(), &granted()),
                Err(Refusal::Invalid)
            ),
            "{request}"
        );
    }
}

#[test]
fn an_enrollment_outside_the_profile_is_invalid() {
    let mut cases = Vec::new();
    let mut other_catalog = enrollment();
    other_catalog["catalogDigest"] = json!(format!("sha256:{}", "c".repeat(64)));
    cases.push(other_catalog);
    let mut empty = enrollment();
    empty["workers"] = json!([]);
    cases.push(empty);
    let mut unknown_field = enrollment();
    unknown_field["workers"][0]["grant"] = json!(["analysis.read"]);
    cases.push(unknown_field);
    let mut bad_id = enrollment();
    bad_id["workers"][0]["id"] = json!("worker digest");
    cases.push(bad_id);
    let mut bad_executable = enrollment();
    bad_executable["workers"][0]["executableDigest"] = json!("sha256:AA");
    cases.push(bad_executable);
    // One executable may not stand behind two enrollments, as in the pair.
    let mut shared_executable = enrollment();
    shared_executable["workers"][1]["executableDigest"] =
        shared_executable["workers"][0]["executableDigest"].clone();
    cases.push(shared_executable);
    // One enrollment may not name two executables.
    let mut split_identity = enrollment();
    split_identity["workers"]
        .as_array_mut()
        .unwrap()
        .push(worker("verifier", "worker-digest", 'c'));
    cases.push(split_identity);
    let mut too_many = enrollment();
    // Distinct identities and executables, so only the size bound refuses it.
    too_many["workers"] = json!(
        (0..65)
            .map(|i| {
                let mut entry = worker("digest", &format!("w{i}"), 'a');
                entry["executableDigest"] = json!(format!("sha256:{i:064x}"));
                entry
            })
            .collect::<Vec<_>>()
    );
    cases.push(too_many);
    for enrollment in cases {
        assert!(
            matches!(
                role_catalog::admit(&request(), &enrollment, &granted()),
                Err(Refusal::Invalid)
            ),
            "{enrollment}"
        );
    }
}

#[test]
fn a_missing_familiar_restriction_is_a_missing_bound_never_unrestricted() {
    let mut enrollment = enrollment();
    enrollment["workers"][1]
        .as_object_mut()
        .unwrap()
        .remove("familiarRestriction");
    let denials = denials(role_catalog::admit(&request(), &enrollment, &granted()).unwrap_err());
    assert_eq!(
        denials,
        [AssignmentDenial::MissingBound {
            role: "verifier".to_owned(),
            enrollment: "worker-verifier".to_owned(),
            authority: Authority::FamiliarRestriction,
        }]
    );
}

#[test]
fn any_other_familiar_restriction_is_uninterpretable() {
    for value in ["restricted", "Unrestricted", "", "none"] {
        let mut enrollment = enrollment();
        enrollment["workers"][0]["familiarRestriction"] = json!(value);
        let denials =
            denials(role_catalog::admit(&request(), &enrollment, &granted()).unwrap_err());
        assert_eq!(
            denials,
            [AssignmentDenial::UninterpretableRestriction {
                role: "digest".to_owned(),
                enrollment: "worker-digest".to_owned(),
            }],
            "{value}"
        );
    }
}

#[test]
fn separated_roles_on_one_enrollment_are_denied() {
    let mut enrollment = enrollment();
    enrollment["workers"][1]["id"] = json!("worker-digest");
    enrollment["workers"][1]["executableDigest"] =
        enrollment["workers"][0]["executableDigest"].clone();
    let denials = denials(role_catalog::admit(&request(), &enrollment, &granted()).unwrap_err());
    assert!(
        denials.iter().any(|denial| matches!(
            denial,
            AssignmentDenial::SeparationViolated { enrollment, .. } if enrollment == "worker-digest"
        )),
        "{denials:?}"
    );
}

#[test]
fn an_unknown_role_and_a_missing_dependency_are_denied() {
    let mut unknown = enrollment();
    unknown["workers"][0]["role"] = json!("approver");
    let unknown_denials =
        denials(role_catalog::admit(&request(), &unknown, &granted()).unwrap_err());
    assert!(
        unknown_denials.contains(&AssignmentDenial::UnknownRole {
            role: "approver".to_owned()
        }),
        "{unknown_denials:?}"
    );
    let mut alone = enrollment();
    alone["workers"].as_array_mut().unwrap().remove(0);
    let alone_denials = denials(role_catalog::admit(&request(), &alone, &granted()).unwrap_err());
    assert!(
        alone_denials.contains(&AssignmentDenial::MissingDependency {
            role: "verifier".to_owned(),
            dependency: "digest".to_owned()
        }),
        "{alone_denials:?}"
    );
}

#[test]
fn a_wider_signed_grant_never_widens_a_worker() {
    let wider = vec!["analysis.read".to_owned(), "network.fetch".to_owned()];
    let admitted = role_catalog::admit(&request(), &enrollment(), &wider).unwrap();
    assert_eq!(
        admitted.assignments.digest().unwrap().as_str(),
        PAIR_ADMITTED
    );
}

#[test]
fn a_narrower_signed_grant_narrows_the_digest_worker_to_nothing() {
    let admitted = role_catalog::admit(&request(), &enrollment(), &[]).unwrap();
    for row in &admitted.assignments.assignments {
        assert!(row.effective_grant.capabilities.is_empty(), "{}", row.role);
    }
}

#[test]
fn a_malformed_signed_grant_is_denied() {
    let unsorted = vec!["network.fetch".to_owned(), "analysis.read".to_owned()];
    let denials = denials(role_catalog::admit(&request(), &enrollment(), &unsorted).unwrap_err());
    assert!(
        denials
            .iter()
            .all(|denial| matches!(denial, AssignmentDenial::Malformed { .. })),
        "{denials:?}"
    );
    assert!(!denials.is_empty());
}
