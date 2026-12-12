//! Admission of the experimental `coven.psyche.role-catalog.v2` profile (#157).
//!
//! The profile admits exactly catalog v2 and its two working roles. A
//! self-review, an unknown role, a missing bound and a missing lane are each a
//! structured denial. Neither role-catalog profile admits the other's request,
//! catalog or roles.
#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use psyche_core::contracts::role::ScopePolicy;
use psyche_core::contracts::role::assignment::AssignmentDenial;
use psyche_coven::automation::role_catalog::{self, Refusal};
use psyche_coven::automation::role_review::{
    self, DESCRIPTOR_VERSION, IMPLEMENTER, PROFILE, RESULT, REVIEWER, supported_catalogs,
};
use serde_json::{Value, json};

/// Catalogs v1 and v2, as pinned in `profiles/orchestration-roles/README.md`.
const CATALOG_V1: &str = "sha256:82a3236df417fa7dfa109838c7af48ceebe76aaa0528361a09f32b40e637e19e";
const CATALOG_V2: &str = "sha256:d4a8dc99c987a9fddbc267b1682d3b20c1b0cc0d65b15e877329d89b12acedf1";

fn request() -> Value {
    json!({"profile": PROFILE, "operation": "propose-then-review", "text": "public input", "catalogDigest": CATALOG_V2})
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
        "catalogDigest": CATALOG_V2,
        "workers": [worker("implementer", "worker-implementer", 'a'), worker("reviewer", "worker-reviewer", 'b')]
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
fn this_profile_supports_exactly_catalog_v2() {
    let supported: Vec<String> = supported_catalogs()
        .iter()
        .map(|digest| digest.as_str().to_owned())
        .collect();
    assert_eq!(supported, [CATALOG_V2]);
    // The two role-catalog profiles share no name.
    assert_ne!(PROFILE, role_catalog::PROFILE);
    assert_ne!(DESCRIPTOR_VERSION, role_catalog::DESCRIPTOR_VERSION);
    assert_ne!(RESULT, role_catalog::RESULT);
}

#[test]
fn the_working_pair_is_admitted_with_exactly_its_ceilings() {
    let admitted = role_review::admit(&request(), &enrollment(), &granted()).unwrap();
    assert_eq!(admitted.catalog.catalog_digest().as_str(), CATALOG_V2);
    let rows: Vec<(&str, &str)> = admitted
        .assignments
        .assignments
        .iter()
        .map(|a| (a.role.as_str(), a.enrollment.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("implementer", "worker-implementer"),
            ("reviewer", "worker-reviewer")
        ]
    );
    let implementer = &admitted.assignments.assignments[0].effective_grant;
    assert_eq!(implementer.capabilities, ["analysis.read"]);
    assert_eq!(implementer.scope, ScopePolicy::SignedInputRead);
    let reviewer = &admitted.assignments.assignments[1].effective_grant;
    assert!(reviewer.capabilities.is_empty());
    assert_eq!(reviewer.scope, ScopePolicy::None);
}

#[test]
fn the_descriptor_commits_each_role_ceiling_and_nothing_wider() {
    let admitted = role_review::admit(&request(), &enrollment(), &granted()).unwrap();
    assert_eq!(
        admitted.descriptor,
        json!({
            "profile": PROFILE, "runtime": "psyche", "operation": "propose-then-review",
            "maxTextBytes": 4096, "catalogDigest": CATALOG_V2,
            "workers": [
                {"role": "implementer",
                 "enrollment": {"id": "worker-implementer", "executableDigest": format!("sha256:{}", "a".repeat(64))},
                 "capabilities": ["analysis.read"],
                 "scopes": [{"kind":"filesystem","root":"project","path":"psyche-input.txt","access":"read","recursive":false}]},
                {"role": "reviewer",
                 "enrollment": {"id": "worker-reviewer", "executableDigest": format!("sha256:{}", "b".repeat(64))},
                 "capabilities": [], "scopes": []}
            ]
        })
    );
    assert_eq!(
        admitted.lane(IMPLEMENTER),
        Some(&admitted.descriptor["workers"][0])
    );
    assert_eq!(
        admitted.lane(REVIEWER),
        Some(&admitted.descriptor["workers"][1])
    );
    assert_eq!(admitted.lane("digest"), None);
    // Worker order in the signed enrollment changes neither the set nor the descriptor.
    let mut reversed = enrollment();
    reversed["workers"].as_array_mut().unwrap().reverse();
    let second = role_review::admit(&request(), &reversed, &granted()).unwrap();
    assert_eq!(second.assignments, admitted.assignments);
    assert_eq!(second.descriptor, admitted.descriptor);
}

#[test]
fn an_attempt_granted_nothing_leaves_the_implementer_no_grant() {
    // Intersection, never union: the role ceiling adds nothing the binding withheld.
    let admitted = role_review::admit(&request(), &enrollment(), &[]).unwrap();
    for row in &admitted.assignments.assignments {
        assert!(row.effective_grant.capabilities.is_empty(), "{row:?}");
        assert_eq!(row.effective_grant.scope, ScopePolicy::None);
    }
    // A wider attempt grant adds nothing above either ceiling.
    let wide = vec![
        "analysis.read".to_owned(),
        "artifact.write".to_owned(),
        "network.fetch".to_owned(),
    ];
    let admitted = role_review::admit(&request(), &enrollment(), &wide).unwrap();
    assert_eq!(
        admitted.assignments.assignments[0]
            .effective_grant
            .capabilities,
        ["analysis.read"]
    );
    assert!(
        admitted.assignments.assignments[1]
            .effective_grant
            .capabilities
            .is_empty()
    );
}

#[test]
fn a_self_review_is_denied() {
    // One enrollment, and so one executable, in both roles.
    let mut enrollment = enrollment();
    enrollment["workers"][1]["id"] = json!("worker-implementer");
    enrollment["workers"][1]["executableDigest"] = json!(format!("sha256:{}", "a".repeat(64)));
    assert_eq!(
        denials(role_review::admit(&request(), &enrollment, &granted()).unwrap_err()),
        [AssignmentDenial::SeparationViolated {
            role: "implementer".to_owned(),
            other: "reviewer".to_owned(),
            enrollment: "worker-implementer".to_owned(),
        }]
    );
}

#[test]
fn an_unknown_role_is_denied_never_defaulted() {
    for unknown in ["digest", "verifier", "approver"] {
        let mut enrollment = enrollment();
        enrollment["workers"][1]["role"] = json!(unknown);
        let denied = denials(role_review::admit(&request(), &enrollment, &granted()).unwrap_err());
        assert!(
            denied.contains(&AssignmentDenial::UnknownRole {
                role: unknown.to_owned()
            }),
            "{denied:?}"
        );
    }
}

#[test]
fn a_missing_lane_or_bound_is_denied() {
    // A reviewer with no implementer, and an implementer with no reviewer.
    for kept in [1, 0] {
        let mut enrollment = enrollment();
        let workers = enrollment["workers"].as_array_mut().unwrap();
        let worker = workers.remove(kept);
        *workers = vec![worker];
        assert!(
            role_review::admit(&request(), &enrollment, &granted()).is_err(),
            "{enrollment}"
        );
    }
    // A missing familiar restriction is a missing bound, and any other value is uninterpretable.
    let mut missing = enrollment();
    missing["workers"][1]
        .as_object_mut()
        .unwrap()
        .remove("familiarRestriction");
    let mut restricted = enrollment();
    restricted["workers"][0]["familiarRestriction"] = json!("restricted");
    for enrollment in [missing, restricted] {
        assert!(matches!(
            role_review::admit(&request(), &enrollment, &granted()),
            Err(Refusal::Denied(_))
        ));
    }
    // Two reviewers exceed the role's cardinality.
    let mut doubled = enrollment();
    doubled["workers"]
        .as_array_mut()
        .unwrap()
        .push(worker("reviewer", "worker-second", 'c'));
    assert!(matches!(
        role_review::admit(&request(), &doubled, &granted()),
        Err(Refusal::Denied(_))
    ));
}

#[test]
fn another_catalog_is_refused_before_admission() {
    for other in [CATALOG_V1.to_owned(), format!("sha256:{}", "c".repeat(64))] {
        let mut request = request();
        request["catalogDigest"] = json!(other);
        let mut enrollment = enrollment();
        enrollment["catalogDigest"] = json!(other);
        assert!(matches!(
            role_review::admit(&request, &enrollment, &granted()),
            Err(Refusal::UnsupportedCatalog)
        ));
    }
}

#[test]
fn neither_role_catalog_profile_admits_the_others_request() {
    // The v1 profile refuses this profile's request, and this profile refuses v1's.
    assert!(matches!(
        role_catalog::admit(&request(), &enrollment(), &granted()),
        Err(Refusal::Invalid)
    ));
    let v1_request = json!({"profile": role_catalog::PROFILE, "operation": "sha256-then-verify",
        "text": "public input", "catalogDigest": CATALOG_V1});
    let v1_enrollment = json!({"catalogDigest": CATALOG_V1,
        "workers": [worker("digest", "worker-digest", 'a'), worker("verifier", "worker-verifier", 'b')]});
    assert!(matches!(
        role_review::admit(&v1_request, &v1_enrollment, &granted()),
        Err(Refusal::Invalid)
    ));
    // The v1 profile still admits its own pair, unchanged.
    assert!(role_catalog::admit(&v1_request, &v1_enrollment, &granted()).is_ok());
}

#[test]
fn a_request_outside_the_profile_is_invalid() {
    let mut cases = Vec::new();
    for (key, value) in [
        ("profile", json!("coven.psyche.role-catalog.v3")),
        ("operation", json!("sha256-then-verify")),
        ("operation", json!("propose")),
        ("text", json!("x".repeat(4097))),
        ("text", json!(7)),
        ("catalogDigest", json!("sha256:ABC")),
        ("catalogDigest", json!(null)),
    ] {
        let mut request = request();
        request[key] = value;
        cases.push(request);
    }
    for extra in ["expectedDigest", "verdict", "proposal"] {
        let mut request = request();
        request[extra] = json!(CATALOG_V2);
        cases.push(request);
    }
    let mut missing = request();
    missing.as_object_mut().unwrap().remove("catalogDigest");
    cases.push(missing);
    for request in cases {
        assert!(
            matches!(
                role_review::admit(&request, &enrollment(), &granted()),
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
    other_catalog["catalogDigest"] = json!(CATALOG_V1);
    cases.push(other_catalog);
    let mut empty = enrollment();
    empty["workers"] = json!([]);
    cases.push(empty);
    // A worker cannot carry its own grant: the role ceiling is the only source.
    let mut grant = enrollment();
    grant["workers"][1]["grant"] = json!(["analysis.read"]);
    cases.push(grant);
    let mut capabilities = enrollment();
    capabilities["workers"][1]["capabilities"] = json!(["analysis.read"]);
    cases.push(capabilities);
    let mut bad_id = enrollment();
    bad_id["workers"][0]["id"] = json!("worker implementer");
    cases.push(bad_id);
    // One executable behind two enrollments.
    let mut shared = enrollment();
    shared["workers"][1]["executableDigest"] = json!(format!("sha256:{}", "a".repeat(64)));
    cases.push(shared);
    for enrollment in cases {
        assert!(
            matches!(
                role_review::admit(&request(), &enrollment, &granted()),
                Err(Refusal::Invalid)
            ),
            "{enrollment}"
        );
    }
}
