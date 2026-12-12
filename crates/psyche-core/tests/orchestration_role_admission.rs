//! Deterministic role assignment admission (#127, M3a).
//!
//! Unit tests pin the two-lane pair against the pinned catalog v1. Property
//! tests hold the invariants over a synthetic catalog:
//! 1. the effective grant is exactly the ceiling intersected with every bound;
//! 2. separated roles never share an admitted enrollment;
//! 3. an unknown role or a missing bound is always a structured denial;
//!
//! and the result never depends on the order of the proposal.
#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use std::collections::BTreeSet;
use std::path::PathBuf;

use proptest::prelude::*;
use psyche_core::contracts::role::assignment::{
    ADMISSION_SCHEMA_VERSION, AssignmentDenial, AssignmentProposal, Authority, FamiliarRestriction,
    GrantBound, MAX_ASSIGNMENTS, ProposedAssignment, admit,
};
use psyche_core::contracts::role::{
    CATALOG_SCHEMA_VERSION, Cardinality, CatalogEntry, EvidenceObligation, GrantCeiling,
    IndeterminateDisposition, ResolvedCatalog, RoleCatalog, RoleDefinition, RoleInput,
    RuntimeBehavior, SCHEMA_VERSION, ScopePolicy,
};
use psyche_core::digest::Sha256Digest;

/// Reviewed digest of the admitted two-lane pair in `two_lane_proposal`.
const TWO_LANE_ADMISSION_DIGEST: &str =
    "sha256:f4fda8c831174cee4b33da0d31c760977f93eb3df513bf28e17d9e6c3da98b04";

fn profile() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../profiles/orchestration-roles")
}

fn two_lane() -> ResolvedCatalog {
    let read = |name: &str| std::fs::read(profile().join(name)).unwrap();
    let catalog = RoleCatalog::decode_canonical(&read("catalog.v1.json")).unwrap();
    let definitions: Vec<RoleDefinition> = ["roles/digest.v1.json", "roles/verifier.v1.json"]
        .into_iter()
        .map(|name| RoleDefinition::decode_canonical(&read(name)).unwrap())
        .collect();
    catalog.resolve(&definitions).unwrap()
}

fn bound(capabilities: &[&str], scope: ScopePolicy) -> GrantBound {
    GrantBound {
        capabilities: capabilities.iter().map(|c| (*c).to_owned()).collect(),
        scope,
    }
}

/// An assignment whose four authorities all grant exactly `grant`.
fn assignment(role: &str, enrollment: &str, grant: &GrantBound) -> ProposedAssignment {
    ProposedAssignment {
        role: role.to_owned(),
        enrollment: enrollment.to_owned(),
        runtime_behaviors: RuntimeBehavior::ALL.to_vec(),
        coven_grant: Some(grant.clone()),
        delegation: Some(grant.clone()),
        threads_decision: Some(grant.clone()),
        familiar: Some(FamiliarRestriction::Unrestricted),
    }
}

fn proposal(catalog: &ResolvedCatalog, assignments: Vec<ProposedAssignment>) -> AssignmentProposal {
    AssignmentProposal {
        catalog_digest: catalog.catalog_digest().clone(),
        assignments,
    }
}

/// The two-lane descriptor's grants, one distinct enrollment per role.
fn two_lane_proposal(catalog: &ResolvedCatalog) -> AssignmentProposal {
    proposal(
        catalog,
        vec![
            assignment(
                "verifier",
                "worker-verifier",
                &bound(&[], ScopePolicy::None),
            ),
            assignment(
                "digest",
                "worker-digest",
                &bound(&["analysis.read"], ScopePolicy::SignedInputRead),
            ),
        ],
    )
}

fn denied(result: Result<impl std::fmt::Debug, Vec<AssignmentDenial>>) -> Vec<AssignmentDenial> {
    result.expect_err("proposal must be refused")
}

#[test]
fn the_two_lane_pair_is_admitted_with_exactly_its_ceilings() {
    let catalog = two_lane();
    let admitted = admit(&catalog, &two_lane_proposal(&catalog)).unwrap();
    assert_eq!(admitted.schema_version, ADMISSION_SCHEMA_VERSION);
    assert_eq!(&admitted.catalog_digest, catalog.catalog_digest());
    let rows: Vec<(&str, &str)> = admitted
        .assignments
        .iter()
        .map(|a| (a.role.as_str(), a.enrollment.as_str()))
        .collect();
    assert_eq!(
        rows,
        [("digest", "worker-digest"), ("verifier", "worker-verifier")]
    );
    for row in &admitted.assignments {
        let definition = catalog.get(&row.role).unwrap();
        assert_eq!(row.role_version, definition.version);
        assert_eq!(Some(&row.role_digest), catalog.pin(&row.role));
        assert_eq!(
            row.effective_grant.capabilities,
            definition.grant_ceiling.capabilities
        );
        assert_eq!(row.effective_grant.scope, definition.grant_ceiling.scope);
    }
    assert_eq!(
        admitted.digest().unwrap(),
        Sha256Digest::parse(TWO_LANE_ADMISSION_DIGEST).unwrap(),
        "admitted bytes: {}",
        String::from_utf8(admitted.canonical_bytes().unwrap()).unwrap()
    );
}

#[test]
fn one_enrollment_for_both_two_lane_roles_is_refused() {
    let catalog = two_lane();
    let mut proposal = two_lane_proposal(&catalog);
    proposal.assignments[0].enrollment = "worker-digest".to_owned();
    assert_eq!(
        denied(admit(&catalog, &proposal)),
        [AssignmentDenial::SeparationViolated {
            role: "digest".to_owned(),
            other: "verifier".to_owned(),
            enrollment: "worker-digest".to_owned(),
        }]
    );
}

#[test]
fn a_verifier_without_its_digest_role_is_refused() {
    let catalog = two_lane();
    let mut proposal = two_lane_proposal(&catalog);
    proposal.assignments.retain(|a| a.role == "verifier");
    assert_eq!(
        denied(admit(&catalog, &proposal)),
        [AssignmentDenial::MissingDependency {
            role: "verifier".to_owned(),
            dependency: "digest".to_owned(),
        }]
    );
}

#[test]
fn a_proposal_planned_against_another_catalog_is_refused() {
    let catalog = two_lane();
    let mut proposal = two_lane_proposal(&catalog);
    proposal.catalog_digest = Sha256Digest::parse(&format!("sha256:{}", "a".repeat(64))).unwrap();
    assert_eq!(
        denied(admit(&catalog, &proposal)),
        [AssignmentDenial::CatalogMismatch]
    );
}

#[test]
fn an_unknown_role_is_refused_never_defaulted() {
    let catalog = two_lane();
    let mut proposal = two_lane_proposal(&catalog);
    proposal.assignments.push(assignment(
        "reviewer",
        "worker-reviewer",
        &bound(&[], ScopePolicy::None),
    ));
    assert_eq!(
        denied(admit(&catalog, &proposal)),
        [AssignmentDenial::UnknownRole {
            role: "reviewer".to_owned()
        }]
    );
}

#[test]
fn every_missing_bound_is_refused() {
    let catalog = two_lane();
    for authority in [
        Authority::CovenGrant,
        Authority::Delegation,
        Authority::ThreadsDecision,
        Authority::FamiliarRestriction,
    ] {
        let mut proposal = two_lane_proposal(&catalog);
        let digest = &mut proposal.assignments[1];
        match authority {
            Authority::CovenGrant => digest.coven_grant = None,
            Authority::Delegation => digest.delegation = None,
            Authority::ThreadsDecision => digest.threads_decision = None,
            Authority::FamiliarRestriction => digest.familiar = None,
        }
        assert_eq!(
            denied(admit(&catalog, &proposal)),
            [AssignmentDenial::MissingBound {
                role: "digest".to_owned(),
                enrollment: "worker-digest".to_owned(),
                authority,
            }],
            "{}",
            authority.as_str()
        );
    }
}

#[test]
fn an_uninterpretable_familiar_restriction_is_refused() {
    let catalog = two_lane();
    let mut proposal = two_lane_proposal(&catalog);
    proposal.assignments[1].familiar = Some(FamiliarRestriction::Uninterpretable);
    assert_eq!(
        denied(admit(&catalog, &proposal)),
        [AssignmentDenial::UninterpretableRestriction {
            role: "digest".to_owned(),
            enrollment: "worker-digest".to_owned(),
        }]
    );
}

#[test]
fn a_coven_grant_above_the_ceiling_is_refused_not_clipped() {
    let catalog = two_lane();
    let wider = [
        bound(
            &["analysis.read", "analysis.write"],
            ScopePolicy::SignedInputRead,
        ),
        bound(&["analysis.read"], ScopePolicy::SignedInputRead),
    ];
    // The verifier's ceiling is empty, so any capability or scope is wider.
    for (index, grant) in [(1, &wider[0]), (0, &wider[1])] {
        let mut proposal = two_lane_proposal(&catalog);
        proposal.assignments[index].coven_grant = Some(grant.clone());
        let row = &proposal.assignments[index];
        assert_eq!(
            denied(admit(&catalog, &proposal)),
            [AssignmentDenial::GrantExceedsCeiling {
                role: row.role.clone(),
                enrollment: row.enrollment.clone(),
            }]
        );
    }
}

#[test]
fn every_other_bound_narrows_and_none_widens() {
    let catalog = two_lane();
    let narrow = bound(&[], ScopePolicy::None);
    for authority in [
        Authority::Delegation,
        Authority::ThreadsDecision,
        Authority::FamiliarRestriction,
    ] {
        let mut proposal = two_lane_proposal(&catalog);
        let digest = &mut proposal.assignments[1];
        match authority {
            Authority::Delegation => digest.delegation = Some(narrow.clone()),
            Authority::ThreadsDecision => digest.threads_decision = Some(narrow.clone()),
            Authority::FamiliarRestriction => {
                digest.familiar = Some(FamiliarRestriction::Restricted(narrow.clone()));
            }
            Authority::CovenGrant => unreachable!(),
        }
        let admitted = admit(&catalog, &proposal).unwrap();
        assert_eq!(admitted.assignments[0].role, "digest");
        assert_eq!(
            admitted.assignments[0].effective_grant,
            narrow,
            "{}",
            authority.as_str()
        );
    }
    // A bound wider than the ceiling is not a denial, and adds nothing.
    let mut proposal = two_lane_proposal(&catalog);
    proposal.assignments[1].delegation = Some(bound(
        &["analysis.read", "analysis.write", "network.fetch"],
        ScopePolicy::SignedInputRead,
    ));
    let admitted = admit(&catalog, &proposal).unwrap();
    assert_eq!(
        admitted.assignments[0].effective_grant,
        bound(&["analysis.read"], ScopePolicy::SignedInputRead)
    );
}

#[test]
fn malformed_fields_are_refused_without_echoing_them() {
    let catalog = two_lane();
    let bad_bounds = [
        bound(&["b.read", "a.read"], ScopePolicy::None),
        bound(&["a.read", "a.read"], ScopePolicy::None),
        bound(&["Analysis.read"], ScopePolicy::None),
        bound(&["read"], ScopePolicy::None),
        bound(&[], ScopePolicy::SignedInputRead),
    ];
    for grant in &bad_bounds {
        for field in ["coven_grant", "delegation", "threads_decision", "familiar"] {
            let mut proposal = two_lane_proposal(&catalog);
            let digest = &mut proposal.assignments[1];
            match field {
                "coven_grant" => digest.coven_grant = Some(grant.clone()),
                "delegation" => digest.delegation = Some(grant.clone()),
                "threads_decision" => digest.threads_decision = Some(grant.clone()),
                _ => digest.familiar = Some(FamiliarRestriction::Restricted(grant.clone())),
            }
            let denials = denied(admit(&catalog, &proposal));
            assert!(
                denials.contains(&AssignmentDenial::Malformed { index: 1, field }),
                "{field} {grant:?}: {denials:?}"
            );
        }
    }
    for (role, enrollment, field) in [
        ("Digest", "worker-digest", "role"),
        ("digest", "", "enrollment"),
        ("digest", "worker digest", "enrollment"),
        ("digest", "worker\u{7}digest", "enrollment"),
        ("digest", "wörker", "enrollment"),
    ] {
        let mut proposal = two_lane_proposal(&catalog);
        proposal.assignments[1].role = role.to_owned();
        proposal.assignments[1].enrollment = enrollment.to_owned();
        let denials = denied(admit(&catalog, &proposal));
        assert!(
            denials.contains(&AssignmentDenial::Malformed { index: 1, field }),
            "{role:?} {enrollment:?}: {denials:?}"
        );
    }
    let mut proposal = two_lane_proposal(&catalog);
    proposal.assignments[1].enrollment = "e".repeat(129);
    assert!(
        denied(admit(&catalog, &proposal)).contains(&AssignmentDenial::Malformed {
            index: 1,
            field: "enrollment"
        })
    );
    proposal.assignments[1].enrollment = "e".repeat(128);
    proposal.assignments[0].enrollment = "e".repeat(127);
    admit(&catalog, &proposal).unwrap();
}

#[test]
fn an_empty_or_oversized_proposal_is_refused() {
    let catalog = two_lane();
    assert_eq!(
        denied(admit(&catalog, &proposal(&catalog, Vec::new()))),
        [AssignmentDenial::EmptyProposal]
    );
    let grant = bound(&[], ScopePolicy::None);
    let many = (0..=MAX_ASSIGNMENTS)
        .map(|i| assignment("verifier", &format!("worker-{i}"), &grant))
        .collect();
    assert_eq!(
        denied(admit(&catalog, &proposal(&catalog, many))),
        [AssignmentDenial::TooManyAssignments]
    );
}

#[test]
fn a_duplicate_and_cardinality_are_refused() {
    let catalog = two_lane();
    let mut proposal = two_lane_proposal(&catalog);
    proposal.assignments.push(proposal.assignments[1].clone());
    assert_eq!(
        denied(admit(&catalog, &proposal)),
        [AssignmentDenial::DuplicateAssignment {
            role: "digest".to_owned(),
            enrollment: "worker-digest".to_owned(),
        }]
    );
    let mut proposal = two_lane_proposal(&catalog);
    let mut second = proposal.assignments[0].clone();
    second.enrollment = "worker-verifier-2".to_owned();
    proposal.assignments.push(second);
    assert_eq!(
        denied(admit(&catalog, &proposal)),
        [AssignmentDenial::CardinalityAbove {
            role: "verifier".to_owned()
        }]
    );
}

#[test]
fn every_denial_is_reported_once_in_order() {
    let catalog = two_lane();
    let mut proposal = two_lane_proposal(&catalog);
    proposal.assignments[0].threads_decision = None;
    proposal.assignments[1].familiar = Some(FamiliarRestriction::Uninterpretable);
    proposal.assignments.push(assignment(
        "reviewer",
        "worker-reviewer",
        &bound(&[], ScopePolicy::None),
    ));
    proposal.assignments.push(assignment(
        "reviewer",
        "worker-reviewer",
        &bound(&[], ScopePolicy::None),
    ));
    let denials = denied(admit(&catalog, &proposal));
    assert_eq!(
        denials,
        [
            AssignmentDenial::UnknownRole {
                role: "reviewer".to_owned()
            },
            AssignmentDenial::MissingBound {
                role: "verifier".to_owned(),
                enrollment: "worker-verifier".to_owned(),
                authority: Authority::ThreadsDecision,
            },
            AssignmentDenial::UninterpretableRestriction {
                role: "digest".to_owned(),
                enrollment: "worker-digest".to_owned(),
            },
        ]
    );
    let codes: Vec<&str> = denials.iter().map(AssignmentDenial::code).collect();
    assert_eq!(
        codes,
        [
            "assignment_unknown_role",
            "assignment_missing_bound",
            "assignment_uninterpretable_restriction"
        ]
    );
}

// ---- Synthetic catalog for the property tests ----

const UNIVERSE: [&str; 4] = ["a.read", "b.read", "c.write", "d.exec"];

fn definition(
    key: &str,
    capabilities: &[&str],
    scope: ScopePolicy,
    behaviors: &[RuntimeBehavior],
    depends_on: &[&str],
    separated_from: &[&str],
    cardinality: (u8, u8),
) -> RoleDefinition {
    let owned = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let mut inputs = vec![RoleInput::SignedInput];
    if !depends_on.is_empty() {
        inputs.insert(0, RoleInput::PredecessorResult);
    }
    RoleDefinition {
        schema_version: SCHEMA_VERSION.to_owned(),
        key: key.to_owned(),
        version: 1,
        purpose: format!("Synthetic {key} role for admission property tests."),
        grant_ceiling: GrantCeiling {
            capabilities: owned(capabilities),
            scope,
        },
        required_runtime_behaviors: behaviors.to_vec(),
        inputs,
        evidence_obligations: vec![EvidenceObligation::TerminalResult],
        depends_on: owned(depends_on),
        separated_from: owned(separated_from),
        cardinality: Cardinality {
            min: cardinality.0,
            max: cardinality.1,
        },
        indeterminate_disposition: IndeterminateDisposition::HoldForReconciliation,
    }
}

/// `alpha` produces, `beta` checks it under separation, `gamma` stands alone
/// and needs two assignees.
fn synthetic() -> ResolvedCatalog {
    let definitions = vec![
        definition(
            "alpha",
            &["a.read", "b.read", "c.write"],
            ScopePolicy::SignedInputRead,
            &[RuntimeBehavior::Stream],
            &[],
            &["beta"],
            (1, 3),
        ),
        definition(
            "beta",
            &["a.read"],
            ScopePolicy::None,
            &[],
            &["alpha"],
            &["alpha"],
            (1, 3),
        ),
        definition("gamma", &[], ScopePolicy::None, &[], &[], &[], (2, 2)),
    ];
    let catalog = RoleCatalog {
        schema_version: CATALOG_SCHEMA_VERSION.to_owned(),
        catalog_version: 1,
        roles: definitions
            .iter()
            .map(|d| CatalogEntry {
                key: d.key.clone(),
                version: d.version,
                digest: d.digest().unwrap(),
            })
            .collect(),
    };
    catalog.resolve(&definitions).unwrap()
}

#[test]
fn a_coven_scope_above_the_ceiling_is_refused_not_clipped() {
    // `beta` may hold `a.read` but no external scope.
    let catalog = synthetic();
    let open = bound(&[], ScopePolicy::None);
    let mut beta = assignment("beta", "e2", &bound(&["a.read"], ScopePolicy::None));
    admit(
        &catalog,
        &proposal(
            &catalog,
            vec![assignment("alpha", "e1", &open), beta.clone()],
        ),
    )
    .unwrap();
    beta.coven_grant = Some(bound(&["a.read"], ScopePolicy::SignedInputRead));
    assert_eq!(
        denied(admit(
            &catalog,
            &proposal(&catalog, vec![assignment("alpha", "e1", &open), beta])
        )),
        [AssignmentDenial::GrantExceedsCeiling {
            role: "beta".to_owned(),
            enrollment: "e2".to_owned(),
        }]
    );
}

#[test]
fn disjoint_bounds_leave_no_capability_and_no_scope() {
    let catalog = synthetic();
    let mut alpha = assignment(
        "alpha",
        "e1",
        &bound(&["a.read"], ScopePolicy::SignedInputRead),
    );
    alpha.delegation = Some(bound(&["b.read"], ScopePolicy::SignedInputRead));
    let admitted = admit(&catalog, &proposal(&catalog, vec![alpha])).unwrap();
    assert_eq!(
        admitted.assignments[0].effective_grant,
        bound(&[], ScopePolicy::None)
    );
}

#[test]
fn synthetic_behavior_and_minimum_cardinality_are_enforced() {
    let catalog = synthetic();
    let grant = bound(&[], ScopePolicy::None);
    let mut lone = assignment("alpha", "e1", &grant);
    lone.runtime_behaviors = vec![RuntimeBehavior::Think];
    let gamma = assignment("gamma", "e2", &grant);
    assert_eq!(
        denied(admit(&catalog, &proposal(&catalog, vec![lone, gamma]))),
        [
            AssignmentDenial::CardinalityBelow {
                role: "gamma".to_owned()
            },
            AssignmentDenial::MissingBehavior {
                role: "alpha".to_owned(),
                enrollment: "e1".to_owned(),
                behavior: RuntimeBehavior::Stream,
            },
        ]
    );
}

/// A valid bound over the universe: no capability means no scope.
fn any_bound() -> impl Strategy<Value = GrantBound> {
    (
        prop::sample::subsequence(UNIVERSE.to_vec(), 0..=UNIVERSE.len()),
        any::<bool>(),
    )
        .prop_map(|(capabilities, wide)| {
            let scope = if wide && !capabilities.is_empty() {
                ScopePolicy::SignedInputRead
            } else {
                ScopePolicy::None
            };
            bound(&capabilities, scope)
        })
}

fn any_familiar() -> impl Strategy<Value = FamiliarRestriction> {
    prop_oneof![
        Just(FamiliarRestriction::Unrestricted),
        any_bound().prop_map(FamiliarRestriction::Restricted),
    ]
}

fn enrollment_sets() -> impl Strategy<Value = (BTreeSet<String>, BTreeSet<String>)> {
    let pool = || {
        prop::sample::subsequence(vec!["e1", "e2", "e3", "e4"], 1..=3)
            .prop_map(|v| v.into_iter().map(str::to_owned).collect::<BTreeSet<_>>())
    };
    (pool(), pool())
}

fn pair(alpha: &BTreeSet<String>, beta: &BTreeSet<String>) -> Vec<ProposedAssignment> {
    let open = bound(&[], ScopePolicy::None);
    alpha
        .iter()
        .map(|e| assignment("alpha", e, &open))
        .chain(beta.iter().map(|e| assignment("beta", e, &open)))
        .collect()
}

proptest! {
    #[test]
    fn invariant_1_the_effective_grant_is_exactly_the_intersection(
        coven in any_bound(),
        delegation in any_bound(),
        threads in any_bound(),
        familiar in any_familiar(),
    ) {
        let catalog = synthetic();
        let ceiling = &catalog.get("alpha").unwrap().grant_ceiling;
        let mut proposed = assignment("alpha", "e1", &coven);
        proposed.delegation = Some(delegation.clone());
        proposed.threads_decision = Some(threads.clone());
        proposed.familiar = Some(familiar.clone());
        let result = admit(&catalog, &proposal(&catalog, vec![proposed]));

        let within = coven.capabilities.iter().all(|c| ceiling.capabilities.contains(c));
        if !within {
            prop_assert_eq!(result.unwrap_err(), vec![AssignmentDenial::GrantExceedsCeiling {
                role: "alpha".to_owned(),
                enrollment: "e1".to_owned(),
            }]);
            return Ok(());
        }
        let mut bounds = vec![&coven, &delegation, &threads];
        if let FamiliarRestriction::Restricted(b) = &familiar {
            bounds.push(b);
        }
        let expected: Vec<String> = ceiling
            .capabilities
            .iter()
            .filter(|c| bounds.iter().all(|b| b.capabilities.contains(c)))
            .cloned()
            .collect();
        let wide = !expected.is_empty()
            && bounds.iter().all(|b| b.scope == ScopePolicy::SignedInputRead);
        let admitted = result.unwrap();
        let grant = &admitted.assignments[0].effective_grant;
        prop_assert_eq!(&grant.capabilities, &expected);
        prop_assert_eq!(
            grant.scope,
            if wide { ScopePolicy::SignedInputRead } else { ScopePolicy::None }
        );
        for b in bounds {
            prop_assert!(grant.capabilities.iter().all(|c| b.capabilities.contains(c)));
            prop_assert!(grant.scope == ScopePolicy::None || b.scope == ScopePolicy::SignedInputRead);
        }
    }

    #[test]
    fn invariant_2_separated_roles_never_share_an_admitted_enrollment(
        (alpha, beta) in enrollment_sets(),
    ) {
        let catalog = synthetic();
        let result = admit(&catalog, &proposal(&catalog, pair(&alpha, &beta)));
        let shared: Vec<&String> = alpha.intersection(&beta).collect();
        if shared.is_empty() {
            let admitted = result.unwrap();
            prop_assert_eq!(admitted.assignments.len(), alpha.len() + beta.len());
        } else {
            let expected: Vec<AssignmentDenial> = shared
                .into_iter()
                .map(|e| AssignmentDenial::SeparationViolated {
                    role: "alpha".to_owned(),
                    other: "beta".to_owned(),
                    enrollment: e.clone(),
                })
                .collect();
            prop_assert_eq!(result.unwrap_err(), expected);
        }
    }

    #[test]
    fn invariant_3_unknown_roles_and_missing_bounds_are_always_denied(
        key in "[a-z]{1,12}",
        missing in 0usize..4,
    ) {
        prop_assume!(!["alpha", "beta", "gamma"].contains(&key.as_str()));
        let catalog = synthetic();
        let open = bound(&[], ScopePolicy::None);
        let mut proposed = vec![
            assignment("alpha", "e1", &open),
            assignment("beta", "e2", &open),
            assignment(&key, "e3", &open),
        ];
        let alpha = &mut proposed[0];
        let authority = match missing {
            0 => { alpha.coven_grant = None; Authority::CovenGrant }
            1 => { alpha.delegation = None; Authority::Delegation }
            2 => { alpha.threads_decision = None; Authority::ThreadsDecision }
            _ => { alpha.familiar = None; Authority::FamiliarRestriction }
        };
        let denials = admit(&catalog, &proposal(&catalog, proposed)).unwrap_err();
        let unknown = AssignmentDenial::UnknownRole { role: key.clone() };
        let unbound = AssignmentDenial::MissingBound {
            role: "alpha".to_owned(),
            enrollment: "e1".to_owned(),
            authority,
        };
        prop_assert!(denials.contains(&unknown), "{:?}", denials);
        prop_assert!(denials.contains(&unbound), "{:?}", denials);
    }

    #[test]
    fn the_result_never_depends_on_proposal_order(
        (alpha, beta) in enrollment_sets(),
        gamma in prop::sample::subsequence(vec!["e1", "e5", "e6"], 0..=3),
        drop_threads in any::<bool>(),
        seed in any::<u64>(),
    ) {
        let catalog = synthetic();
        let open = bound(&[], ScopePolicy::None);
        let mut assignments = pair(&alpha, &beta);
        assignments.extend(gamma.iter().map(|e| assignment("gamma", e, &open)));
        if drop_threads {
            assignments[0].threads_decision = None;
        }
        let forward = admit(&catalog, &proposal(&catalog, assignments.clone()));
        let mut shuffled = assignments;
        // A deterministic Fisher–Yates shuffle from the generated seed.
        let mut state = seed | 1;
        for i in (1..shuffled.len()).rev() {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let j = usize::try_from(state % u64::try_from(i + 1).unwrap()).unwrap();
            shuffled.swap(i, j);
        }
        let backward = admit(&catalog, &proposal(&catalog, shuffled));
        prop_assert_eq!(&forward, &backward);
        if let (Ok(a), Ok(b)) = (&forward, &backward) {
            prop_assert_eq!(a.digest().unwrap(), b.digest().unwrap());
        }
    }
}

// Catalog v2 (#157): the working roles, `implementer` then `reviewer`.

fn working() -> ResolvedCatalog {
    let read = |name: &str| std::fs::read(profile().join(name)).unwrap();
    let catalog = RoleCatalog::decode_canonical(&read("catalog.v2.json")).unwrap();
    let definitions: Vec<RoleDefinition> = ["roles/implementer.v1.json", "roles/reviewer.v1.json"]
        .into_iter()
        .map(|name| RoleDefinition::decode_canonical(&read(name)).unwrap())
        .collect();
    catalog.resolve(&definitions).unwrap()
}

/// Each worker granted exactly its role's ceiling, one distinct enrollment per role.
fn working_proposal(catalog: &ResolvedCatalog) -> AssignmentProposal {
    proposal(
        catalog,
        vec![
            assignment(
                "reviewer",
                "worker-reviewer",
                &bound(&[], ScopePolicy::None),
            ),
            assignment(
                "implementer",
                "worker-implementer",
                &bound(&["analysis.read"], ScopePolicy::SignedInputRead),
            ),
        ],
    )
}

#[test]
fn the_working_pair_is_admitted_with_exactly_its_ceilings() {
    let catalog = working();
    let admitted = admit(&catalog, &working_proposal(&catalog)).unwrap();
    assert_eq!(&admitted.catalog_digest, catalog.catalog_digest());
    let rows: Vec<(&str, &str)> = admitted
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
    assert_eq!(
        admitted.assignments[0].effective_grant,
        bound(&["analysis.read"], ScopePolicy::SignedInputRead)
    );
    // The reviewer holds no grant at all.
    assert_eq!(
        admitted.assignments[1].effective_grant,
        bound(&[], ScopePolicy::None)
    );
    for row in &admitted.assignments {
        assert_eq!(Some(&row.role_digest), catalog.pin(&row.role));
    }
    // The set commits catalog v2, so it can never pass for a two-lane admission.
    assert_ne!(
        admitted.digest().unwrap(),
        Sha256Digest::parse(TWO_LANE_ADMISSION_DIGEST).unwrap()
    );
}

#[test]
fn a_self_review_is_refused() {
    let catalog = working();
    let mut proposal = working_proposal(&catalog);
    proposal.assignments[0].enrollment = "worker-implementer".to_owned();
    assert_eq!(
        denied(admit(&catalog, &proposal)),
        [AssignmentDenial::SeparationViolated {
            role: "implementer".to_owned(),
            other: "reviewer".to_owned(),
            enrollment: "worker-implementer".to_owned(),
        }]
    );
}

#[test]
fn a_reviewer_granted_anything_is_refused_not_clipped() {
    let catalog = working();
    for grant in [
        bound(&["analysis.read"], ScopePolicy::SignedInputRead),
        bound(&["analysis.read"], ScopePolicy::None),
    ] {
        let mut proposal = working_proposal(&catalog);
        proposal.assignments[0].coven_grant = Some(grant);
        assert_eq!(
            denied(admit(&catalog, &proposal)),
            [AssignmentDenial::GrantExceedsCeiling {
                role: "reviewer".to_owned(),
                enrollment: "worker-reviewer".to_owned(),
            }]
        );
    }
    // The implementer's ceiling holds no write.
    let mut proposal = working_proposal(&catalog);
    proposal.assignments[1].coven_grant = Some(bound(
        &["analysis.read", "artifact.write"],
        ScopePolicy::SignedInputRead,
    ));
    assert_eq!(
        denied(admit(&catalog, &proposal)),
        [AssignmentDenial::GrantExceedsCeiling {
            role: "implementer".to_owned(),
            enrollment: "worker-implementer".to_owned(),
        }]
    );
}

#[test]
fn each_catalog_refuses_the_other_catalogs_roles() {
    let (v1, v2) = (two_lane(), working());
    // The working roles under catalog v1, and the two-lane roles under catalog v2.
    for (catalog, mut proposal) in [(&v1, working_proposal(&v2)), (&v2, two_lane_proposal(&v1))] {
        proposal.catalog_digest = catalog.catalog_digest().clone();
        let denials = denied(admit(catalog, &proposal));
        assert_eq!(denials.len(), 2, "{denials:?}");
        assert!(
            denials
                .iter()
                .all(|denial| matches!(denial, AssignmentDenial::UnknownRole { .. })),
            "{denials:?}"
        );
    }
    // A proposal planned against one catalog is refused by the other before any role is read.
    assert_ne!(v1.catalog_digest(), v2.catalog_digest());
    assert!(admit(&v1, &working_proposal(&v2)).is_err());
    assert!(admit(&v2, &two_lane_proposal(&v1)).is_err());
}

#[test]
fn a_reviewer_without_its_implementer_is_refused() {
    let catalog = working();
    let mut proposal = working_proposal(&catalog);
    proposal.assignments.retain(|a| a.role == "reviewer");
    assert_eq!(
        denied(admit(&catalog, &proposal)),
        [AssignmentDenial::MissingDependency {
            role: "reviewer".to_owned(),
            dependency: "implementer".to_owned(),
        }]
    );
}

proptest! {
    /// Over catalog v2, whatever the other authorities grant, the implementer's effective grant
    /// is their intersection under its ceiling, and the reviewer's stays empty.
    #[test]
    fn working_grants_are_the_intersection_and_never_wider(
        delegation in any_working_bound(),
        threads in any_working_bound(),
        restriction in prop::option::of(any_working_bound()),
    ) {
        let catalog = working();
        let mut proposal = working_proposal(&catalog);
        for row in &mut proposal.assignments {
            row.delegation = Some(delegation.clone());
            row.threads_decision = Some(threads.clone());
            row.familiar = Some(match &restriction {
                Some(bound) => FamiliarRestriction::Restricted(bound.clone()),
                None => FamiliarRestriction::Unrestricted,
            });
        }
        let admitted = admit(&catalog, &proposal).unwrap();
        let mut bounds = vec![&delegation, &threads];
        bounds.extend(restriction.as_ref());
        let read = bounds.iter().all(|b| b.capabilities.iter().any(|c| c == "analysis.read"));
        let wide = read && bounds.iter().all(|b| b.scope == ScopePolicy::SignedInputRead);
        let expected = if read {
            bound(&["analysis.read"], if wide { ScopePolicy::SignedInputRead } else { ScopePolicy::None })
        } else {
            bound(&[], ScopePolicy::None)
        };
        prop_assert_eq!(&admitted.assignments[0].role, "implementer");
        prop_assert_eq!(&admitted.assignments[0].effective_grant, &expected);
        prop_assert_eq!(&admitted.assignments[1].effective_grant, &bound(&[], ScopePolicy::None));
    }
}

fn any_working_bound() -> impl Strategy<Value = GrantBound> {
    (
        prop::sample::subsequence(
            vec!["analysis.read", "artifact.write", "network.fetch"],
            0..=3,
        ),
        any::<bool>(),
    )
        .prop_map(|(capabilities, wide)| {
            let scope = if wide && !capabilities.is_empty() {
                ScopePolicy::SignedInputRead
            } else {
                ScopePolicy::None
            };
            bound(&capabilities, scope)
        })
}
