//! Experimental deterministic role assignment admission (#127, M3a).
//!
//! A planner, human or model, may propose who takes which role in one
//! execution. A proposal is never authority. [`admit`] checks it against a
//! resolved catalog and returns either the admitted assignments, each with its
//! effective grant, or every structured denial it found. The function is pure:
//! it reads no clock, store or environment, and the same inputs always give the
//! same result, whatever order the proposal lists its assignments in.
//!
//! Each authority's owner-side adapter authenticates its own grant and passes
//! Psyche a typed [`GrantBound`]. Psyche never parses a Coven descriptor, a
//! Threads payload or a familiar `ROLE.md`. The effective grant is the role
//! ceiling intersected with every bound, never a union. A missing bound is a
//! denial, never "unrestricted". Runtime behaviors are preconditions only.
//!
//! Nothing here persists an assignment. The binding that recovery rebinds to
//! is M3b, which needs its own store decision.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

mod placement;
pub use placement::{PLACED_SCHEMA, Placement, PlacementError};

use super::{
    GrantCeiling, MAX_CAPABILITIES, ResolvedCatalog, RuntimeBehavior, ScopePolicy, is_capability,
    is_role_key, strictly_ascending,
};
use crate::contracts::ContractError;
use crate::digest::Sha256Digest;

/// Schema version of an admitted assignment set.
pub const ADMISSION_SCHEMA_VERSION: &str = "psyche.experimental.role_assignment.v1";
/// Most assignments one proposal may name.
pub const MAX_ASSIGNMENTS: usize = 64;
/// Longest enrollment identifier, in bytes.
pub const MAX_ENROLLMENT_BYTES: usize = 128;

/// One authority's authenticated bound on an assignment's grant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GrantBound {
    /// Exact capability tokens, strictly ascending, compared byte for byte.
    pub capabilities: Vec<String>,
    /// The external scope the capabilities may cover. Any scope other than
    /// `none` needs at least one capability.
    pub scope: ScopePolicy,
}

impl GrantBound {
    fn is_valid(&self) -> bool {
        self.capabilities.len() <= MAX_CAPABILITIES
            && self.capabilities.iter().all(|c| is_capability(c))
            && strictly_ascending(self.capabilities.iter().map(String::as_str))
            && (self.scope == ScopePolicy::None || !self.capabilities.is_empty())
    }

    fn within(&self, ceiling: &GrantCeiling) -> bool {
        self.capabilities
            .iter()
            .all(|c| ceiling.capabilities.contains(c))
            && scope_within(self.scope, ceiling.scope)
    }
}

/// What Familiar Contract's adapter reports for the assignee's `ROLE.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FamiliarRestriction {
    /// The familiar declares no restriction.
    Unrestricted,
    /// The familiar restricts the assignment to this bound.
    Restricted(GrantBound),
    /// The adapter could not interpret the restriction. Always a denial.
    Uninterpretable,
}

/// An authority whose bound every assignment needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Authority {
    /// Coven's signed definition grant for the worker.
    CovenGrant,
    /// The delegation scope of the assigned node.
    Delegation,
    /// The Threads decision that approved the request.
    ThreadsDecision,
    /// The familiar's `ROLE.md` restriction, as Familiar Contract reports it.
    FamiliarRestriction,
}

impl Authority {
    /// The wire spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CovenGrant => "coven_grant",
            Self::Delegation => "delegation",
            Self::ThreadsDecision => "threads_decision",
            Self::FamiliarRestriction => "familiar_restriction",
        }
    }
}

/// One proposed assignment of an enrollment to a role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedAssignment {
    /// The catalog role key.
    pub role: String,
    /// The assignee's enrollment: 1 to [`MAX_ENROLLMENT_BYTES`] printable,
    /// non-space ASCII bytes.
    pub enrollment: String,
    /// Behaviors the assignee's runtime declares, as coven-runtimes reports them.
    pub runtime_behaviors: Vec<RuntimeBehavior>,
    /// Coven's signed definition grant for this worker. It must lie within
    /// the role ceiling.
    pub coven_grant: Option<GrantBound>,
    /// The delegation scope of the assigned node.
    pub delegation: Option<GrantBound>,
    /// The Threads decision's approved bound.
    pub threads_decision: Option<GrantBound>,
    /// The familiar's restriction.
    pub familiar: Option<FamiliarRestriction>,
}

/// A planner's proposal for one execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignmentProposal {
    /// The catalog the proposal was planned against.
    pub catalog_digest: Sha256Digest,
    /// One entry per role and enrollment, in any order.
    pub assignments: Vec<ProposedAssignment>,
}

/// One admitted assignment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdmittedAssignment {
    /// The catalog role key.
    pub role: String,
    /// The pinned definition version.
    pub role_version: u32,
    /// The pinned definition digest.
    pub role_digest: Sha256Digest,
    /// The assignee's enrollment.
    pub enrollment: String,
    /// The role ceiling intersected with every authority's bound.
    pub effective_grant: GrantBound,
}

/// Every assignment of one admitted proposal, ascending by role then enrollment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdmittedAssignments {
    /// Exact placement evidence for the authenticated worker pair only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub familiar_selections: Option<Placement>,
    /// Original admission or its placed successor.
    pub schema_version: String,
    /// The catalog the assignments were admitted against.
    pub catalog_digest: Sha256Digest,
    /// The admitted assignments.
    pub assignments: Vec<AdmittedAssignment>,
}

impl AdmittedAssignments {
    /// The RFC 8785 bytes of the admitted set.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, ContractError> {
        crate::digest::canonical_bytes(self)
    }

    /// SHA-256 over [`Self::canonical_bytes`].
    pub fn digest(&self) -> Result<Sha256Digest, ContractError> {
        crate::digest::digest(self)
    }
}

/// Why a proposal was refused. Every variant is a refusal: nothing is
/// admitted, and none of them authorizes a retry with a wider grant.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, thiserror::Error)]
pub enum AssignmentDenial {
    /// The proposal names no assignment.
    #[error("assignment proposal is empty")]
    EmptyProposal,
    /// The proposal names more than [`MAX_ASSIGNMENTS`] assignments.
    #[error("assignment proposal is too large")]
    TooManyAssignments,
    /// The proposal was planned against a different catalog.
    #[error("assignment proposal names a different catalog")]
    CatalogMismatch,
    /// An assignment's field is malformed. The index is its position in the
    /// proposal, because a malformed value is never echoed.
    #[error("assignment {index} has a malformed {field}")]
    Malformed {
        /// Position in the proposal.
        index: usize,
        /// The malformed field.
        field: &'static str,
    },
    /// The role key is not in the catalog.
    #[error("role {role} is not in the catalog")]
    UnknownRole {
        /// The proposed key.
        role: String,
    },
    /// The same enrollment is proposed twice for one role.
    #[error("enrollment {enrollment} is proposed twice for role {role}")]
    DuplicateAssignment {
        /// The role.
        role: String,
        /// The repeated enrollment.
        enrollment: String,
    },
    /// The role has fewer assignees than its cardinality minimum.
    #[error("role {role} has too few assignees")]
    CardinalityBelow {
        /// The role.
        role: String,
    },
    /// The role has more assignees than its cardinality maximum.
    #[error("role {role} has too many assignees")]
    CardinalityAbove {
        /// The role.
        role: String,
    },
    /// The role depends on a role the proposal does not assign.
    #[error("role {role} depends on unassigned role {dependency}")]
    MissingDependency {
        /// The dependent role.
        role: String,
        /// The unassigned dependency.
        dependency: String,
    },
    /// One enrollment is proposed for two roles that must be separated.
    #[error("enrollment {enrollment} holds separated roles {role} and {other}")]
    SeparationViolated {
        /// The lower role key.
        role: String,
        /// The higher role key.
        other: String,
        /// The shared enrollment.
        enrollment: String,
    },
    /// The assignee's runtime does not declare a behavior the role requires.
    #[error("enrollment {enrollment} lacks runtime behavior {} for role {role}", behavior.as_str())]
    MissingBehavior {
        /// The role.
        role: String,
        /// The assignee.
        enrollment: String,
        /// The missing behavior.
        behavior: RuntimeBehavior,
    },
    /// An authority's bound was not supplied.
    #[error("assignment of {enrollment} to {role} has no {} bound", authority.as_str())]
    MissingBound {
        /// The role.
        role: String,
        /// The assignee.
        enrollment: String,
        /// The missing authority.
        authority: Authority,
    },
    /// Familiar Contract could not interpret the familiar's restriction.
    #[error("enrollment {enrollment} has an uninterpretable restriction for role {role}")]
    UninterpretableRestriction {
        /// The role.
        role: String,
        /// The assignee.
        enrollment: String,
    },
    /// Coven's definition grant asks for more than the role ceiling allows.
    #[error("Coven grant for {enrollment} exceeds the ceiling of role {role}")]
    GrantExceedsCeiling {
        /// The role.
        role: String,
        /// The assignee.
        enrollment: String,
    },
}

impl AssignmentDenial {
    /// The wire spelling of the denial's kind.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyProposal => "assignment_empty_proposal",
            Self::TooManyAssignments => "assignment_too_many",
            Self::CatalogMismatch => "assignment_catalog_mismatch",
            Self::Malformed { .. } => "assignment_malformed",
            Self::UnknownRole { .. } => "assignment_unknown_role",
            Self::DuplicateAssignment { .. } => "assignment_duplicate",
            Self::CardinalityBelow { .. } => "assignment_cardinality_below",
            Self::CardinalityAbove { .. } => "assignment_cardinality_above",
            Self::MissingDependency { .. } => "assignment_missing_dependency",
            Self::SeparationViolated { .. } => "assignment_separation_violated",
            Self::MissingBehavior { .. } => "assignment_missing_behavior",
            Self::MissingBound { .. } => "assignment_missing_bound",
            Self::UninterpretableRestriction { .. } => "assignment_uninterpretable_restriction",
            Self::GrantExceedsCeiling { .. } => "assignment_grant_exceeds_ceiling",
        }
    }
}

/// Admits a proposal against a resolved catalog, or returns every denial,
/// ascending and without repeats.
pub fn admit(
    catalog: &ResolvedCatalog,
    proposal: &AssignmentProposal,
) -> Result<AdmittedAssignments, Vec<AssignmentDenial>> {
    use AssignmentDenial as D;

    let mut denials = BTreeSet::new();
    if &proposal.catalog_digest != catalog.catalog_digest() {
        denials.insert(D::CatalogMismatch);
    }
    if proposal.assignments.is_empty() {
        denials.insert(D::EmptyProposal);
    }
    if proposal.assignments.len() > MAX_ASSIGNMENTS {
        denials.insert(D::TooManyAssignments);
        return Err(denials.into_iter().collect());
    }

    let mut assigned: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut admitted = Vec::new();
    for (index, proposed) in proposal.assignments.iter().enumerate() {
        let malformed = |field| D::Malformed { index, field };
        if !is_role_key(&proposed.role) {
            denials.insert(malformed("role"));
            continue;
        }
        if !is_enrollment(&proposed.enrollment) {
            denials.insert(malformed("enrollment"));
            continue;
        }
        let restricted = match &proposed.familiar {
            Some(FamiliarRestriction::Restricted(bound)) => Some(bound),
            _ => None,
        };
        let shapes = [
            ("coven_grant", proposed.coven_grant.as_ref()),
            ("delegation", proposed.delegation.as_ref()),
            ("threads_decision", proposed.threads_decision.as_ref()),
            ("familiar", restricted),
        ];
        let mut well_formed = true;
        for (field, bound) in shapes {
            if bound.is_some_and(|bound| !bound.is_valid()) {
                denials.insert(malformed(field));
                well_formed = false;
            }
        }
        if !well_formed {
            continue;
        }
        let role = proposed.role.as_str();
        let enrollment = proposed.enrollment.as_str();
        let (Some(definition), Some(pin)) = (catalog.get(role), catalog.pin(role)) else {
            denials.insert(D::UnknownRole {
                role: role.to_owned(),
            });
            continue;
        };
        if !assigned.entry(role).or_default().insert(enrollment) {
            denials.insert(D::DuplicateAssignment {
                role: role.to_owned(),
                enrollment: enrollment.to_owned(),
            });
            continue;
        }

        for behavior in &definition.required_runtime_behaviors {
            if !proposed.runtime_behaviors.contains(behavior) {
                denials.insert(D::MissingBehavior {
                    role: role.to_owned(),
                    enrollment: enrollment.to_owned(),
                    behavior: *behavior,
                });
            }
        }

        let mut bounds = Vec::new();
        let mut complete = true;
        let supplied = [
            (Authority::CovenGrant, proposed.coven_grant.as_ref()),
            (Authority::Delegation, proposed.delegation.as_ref()),
            (
                Authority::ThreadsDecision,
                proposed.threads_decision.as_ref(),
            ),
        ];
        for (authority, bound) in supplied {
            match bound {
                Some(bound) => bounds.push(bound),
                None => {
                    complete = false;
                    denials.insert(D::MissingBound {
                        role: role.to_owned(),
                        enrollment: enrollment.to_owned(),
                        authority,
                    });
                }
            }
        }
        match &proposed.familiar {
            Some(FamiliarRestriction::Unrestricted) => {}
            Some(FamiliarRestriction::Restricted(bound)) => bounds.push(bound),
            Some(FamiliarRestriction::Uninterpretable) => {
                complete = false;
                denials.insert(D::UninterpretableRestriction {
                    role: role.to_owned(),
                    enrollment: enrollment.to_owned(),
                });
            }
            None => {
                complete = false;
                denials.insert(D::MissingBound {
                    role: role.to_owned(),
                    enrollment: enrollment.to_owned(),
                    authority: Authority::FamiliarRestriction,
                });
            }
        }
        if let Some(coven) = &proposed.coven_grant
            && !coven.within(&definition.grant_ceiling)
        {
            complete = false;
            denials.insert(D::GrantExceedsCeiling {
                role: role.to_owned(),
                enrollment: enrollment.to_owned(),
            });
        }
        if complete {
            admitted.push(AdmittedAssignment {
                role: role.to_owned(),
                role_version: definition.version,
                role_digest: pin.clone(),
                enrollment: enrollment.to_owned(),
                effective_grant: intersect(&definition.grant_ceiling, &bounds),
            });
        }
    }

    for (role, enrollments) in &assigned {
        let Some(definition) = catalog.get(role) else {
            continue;
        };
        let count = enrollments.len();
        if count < usize::from(definition.cardinality.min) {
            denials.insert(D::CardinalityBelow {
                role: (*role).to_owned(),
            });
        }
        if count > usize::from(definition.cardinality.max) {
            denials.insert(D::CardinalityAbove {
                role: (*role).to_owned(),
            });
        }
        for dependency in &definition.depends_on {
            if !assigned.contains_key(dependency.as_str()) {
                denials.insert(D::MissingDependency {
                    role: (*role).to_owned(),
                    dependency: dependency.clone(),
                });
            }
        }
        // The catalog requires every separation on both sides, so checking
        // each pair from its lower key reports it exactly once.
        for other in definition
            .separated_from
            .iter()
            .filter(|o| o.as_str() > *role)
        {
            let Some(others) = assigned.get(other.as_str()) else {
                continue;
            };
            for shared in enrollments.intersection(others) {
                denials.insert(D::SeparationViolated {
                    role: (*role).to_owned(),
                    other: other.clone(),
                    enrollment: (*shared).to_owned(),
                });
            }
        }
    }

    if !denials.is_empty() {
        return Err(denials.into_iter().collect());
    }
    admitted.sort_by(|a, b| (&a.role, &a.enrollment).cmp(&(&b.role, &b.enrollment)));
    Ok(AdmittedAssignments {
        familiar_selections: None,
        schema_version: ADMISSION_SCHEMA_VERSION.to_owned(),
        catalog_digest: catalog.catalog_digest().clone(),
        assignments: admitted,
    })
}

/// 1 to [`MAX_ENROLLMENT_BYTES`] printable, non-space ASCII bytes.
fn is_enrollment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_ENROLLMENT_BYTES
        && value.bytes().all(|b| b.is_ascii_graphic())
}

/// Whether scope `inner` grants no more than `outer`. A new scope value must
/// state its place here before it can be compared.
fn scope_within(inner: ScopePolicy, outer: ScopePolicy) -> bool {
    match (inner, outer) {
        (ScopePolicy::None, _) | (ScopePolicy::SignedInputRead, ScopePolicy::SignedInputRead) => {
            true
        }
        (ScopePolicy::SignedInputRead, ScopePolicy::None) => false,
    }
}

/// The narrower of two scopes.
fn narrower(a: ScopePolicy, b: ScopePolicy) -> ScopePolicy {
    if scope_within(a, b) { a } else { b }
}

/// The ceiling intersected with every bound. A grant left with no capability
/// keeps no scope.
fn intersect(ceiling: &GrantCeiling, bounds: &[&GrantBound]) -> GrantBound {
    let capabilities: Vec<String> = ceiling
        .capabilities
        .iter()
        .filter(|c| bounds.iter().all(|b| b.capabilities.contains(c)))
        .cloned()
        .collect();
    let scope = if capabilities.is_empty() {
        ScopePolicy::None
    } else {
        bounds
            .iter()
            .fold(ceiling.scope, |scope, b| narrower(scope, b.scope))
    };
    GrantBound {
        capabilities,
        scope,
    }
}
