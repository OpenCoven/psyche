//! Authenticated, bounded role membership evidence. No local identity reads.
use super::AdmittedAssignment;
use crate::digest::{Sha256Digest, digest};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Admission schema for the placed review pair only.
pub const PLACED_SCHEMA: &str = "psyche.experimental.role_assignment.v2";

/// Structured placement refusal before the adapter maps it to grant_denied.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlacementError {
    /// A required binding is absent or inconsistent.
    #[error("assignment_placement_invalid")]
    Invalid,
    /// Supreme never holds a worker position.
    #[error("assignment_order_ineligible")]
    Ineligible,
    /// Both positions resolve to one familiar.
    #[error("assignment_separation_violated")]
    SelfReview,
}

/// Exact assignment choices in catalog order, independent of enrollment order.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Placement([Selection; 2]);

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Selection {
    choice: Choice,
    snapshot: Snapshot,
    familiar_order: Order,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Order {
    order: String,
    order_role: String,
    vocabulary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Member {
    id: String,
    role_skill_digest: String,
    order_role: String,
    active: bool,
    restriction: String,
}

/// A bounded, owner-resolved projection. Its digest pins the entire membership
/// list. The claim carries no role text, local paths or execution permissions.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Snapshot {
    producer_instance: String,
    authority_key_id: String,
    familiar_id: String,
    order: String,
    identity_digest: String,
    roles: Vec<Member>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Choice {
    role: String,
    enrollment: String,
    role_id: String,
    snapshot_digest: String,
}

fn key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
}

fn pair(order: &str, role: &str) -> bool {
    match order {
        "supreme" => matches!(role, "orchestrator" | "architect"),
        "builder" => matches!(
            role,
            "implementer" | "debugger" | "build_reviewer" | "operator"
        ),
        "weaver" => matches!(role, "researcher" | "librarian" | "synthesizer"),
        "examiner" => matches!(role, "analyst" | "verifier" | "critic"),
        "muse" => matches!(role, "art_director" | "designer" | "producer"),
        "sentinel" => matches!(role, "watcher" | "auditor" | "gatekeeper"),
        "strategist" => matches!(role, "navigator" | "planner" | "coordinator"),
        "herald" => matches!(role, "writer" | "voice" | "liaison" | "teacher"),
        "keeper" => matches!(role, "archivist" | "retrospector" | "chronicler"),
        _ => false,
    }
}

impl Placement {
    /// Check the signed instance, exact enrollment, selected member and independence.
    pub fn validate(
        &self,
        instance: &str,
        authority_key_id: &str,
        rows: &[AdmittedAssignment],
    ) -> Result<(), PlacementError> {
        use PlacementError::{Ineligible, Invalid, SelfReview};
        if rows.len() != 2 || instance.is_empty() || authority_key_id.is_empty() {
            return Err(Invalid);
        }
        for (index, (selection, row)) in self.0.iter().zip(rows).enumerate() {
            let Selection {
                choice: c,
                snapshot: s,
                familiar_order: o,
            } = selection;
            if c.role != ["implementer", "reviewer"][index]
                || row.role != c.role
                || row.enrollment != c.enrollment
                || s.producer_instance != instance
                || s.authority_key_id != authority_key_id
                || !key(&s.familiar_id)
                || Sha256Digest::parse(&s.identity_digest).is_err()
                || digest(s).map_err(|_| Invalid)?.as_str() != c.snapshot_digest
                || o.vocabulary != "opencoven.familiar_orders.v1"
                || o.order != s.order
                || s.roles.len() > 32
            {
                return Err(Invalid);
            }
            let mut seen = BTreeSet::new();
            for member in &s.roles {
                if !key(&member.id)
                    || !seen.insert(&member.id)
                    || !pair(&s.order, &member.order_role)
                    || Sha256Digest::parse(&member.role_skill_digest).is_err()
                {
                    return Err(Invalid);
                }
            }
            let selected = s.roles.iter().find(|m| m.id == c.role_id).ok_or(Invalid)?;
            if !selected.active
                || selected.order_role != o.order_role
                || selected.restriction != "unrestricted"
            {
                return Err(Invalid);
            }
            if s.order == "supreme" {
                return Err(Ineligible);
            }
        }
        if self.0[0].snapshot.familiar_id == self.0[1].snapshot.familiar_id {
            return Err(SelfReview);
        }
        Ok(())
    }

    /// Revalidate the immutable stored pair against its original instance.
    pub fn consistent(&self, rows: &[AdmittedAssignment]) -> bool {
        self.validate(
            &self.0[0].snapshot.producer_instance,
            &self.0[0].snapshot.authority_key_id,
            rows,
        )
        .is_ok()
    }
}
