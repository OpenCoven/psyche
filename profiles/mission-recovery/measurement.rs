//! Joint reader compiled only with the pinned placement and repair candidates.
//! Correlate a checked measurement with its exact authenticated origin. The
//! signer here is a qualification supervisor, never a live familiar.
use psyche_core::{
    contracts::strict_json,
    digest::{Sha256Digest as Hash, digest},
    repair::evaluate,
};
use psyche_coven::automation::{Trust, verify_repair_signature};
use psyche_runtime::automation::mission::{Plan, Refusal, recover};
use psyche_store::automation::repair::snapshot;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

/// Supplied by the owner outside the recovery stores. The subject selects
/// the keys and terms. The tip constrains recency independently.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Witness {
    pub subject: Hash,
    pub tip: Hash,
    pub program: Hash,
    pub host: Host,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Host {
    coven: String,
    psyche: String,
    implementer: String,
    reviewer: String,
    node: String,
    python: String,
}
fn hash<T: Serialize>(v: &T) -> Result<Hash, Refusal> {
    digest(v).map_err(|_| Refusal::Conflict)
}

// #216 authenticates its own subject. Independently establish that the
// supervisor and the single-use reservation were issued for this #217 origin.
fn check_parties(open: &[u8], context: &Hash, revision: &Value) -> Result<(), Refusal> {
    let record = strict_json(open).map_err(|_| Refusal::Unverified)?;
    let terms = &record["body"]["terms"];
    for role in ["issuer", "implementer", "supervisor", "reviewer", "owner"] {
        let party = &terms[role];
        let key = party["key"].as_str().ok_or(Refusal::Unverified)?;
        if party["identity"] != hash(&(context, "test-role", role))?.as_str()
            || party["enrollment"] != hash(&(context, "test-key", key))?.as_str()
        {
            return Err(Refusal::Conflict);
        }
    }
    if !revision["reservation"].is_null()
        && revision["verifier_assignment"]
            != hash(&(context, &revision["proposal"], &terms["supervisor"]["key"]))?.as_str()
    {
        return Err(Refusal::Conflict);
    }
    Ok(())
}

// Only the first proposal and its bounded measurement are attributable to
// this origin. #216 requires an admission before every verdict. Even a signed
// admission that repeats the v3 reviewer assignment cannot turn a prior
// deterministic text check into independent review of a later measurement.
fn check_proposal(evidence: &Value, revisions: &[Value]) -> Result<(), Refusal> {
    let first = match revisions {
        [] => return Ok(()),
        [first] => first,
        _ => return Err(Refusal::Unsupported),
    };
    if first["artifact"] != evidence["proposal"]
        || first["assignment"] != evidence["workers"][0]["assignment"]
    {
        return Err(Refusal::Conflict);
    }
    if first.get("admission") != Some(&Value::Null)
        || first.get("review_assignment") != Some(&Value::Null)
    {
        return Err(Refusal::Unsupported);
    }
    Ok(())
}

pub(super) fn inspect(
    root: &Path,
    plan: &Plan,
    anchor: &Hash,
    trust: &Trust,
    producer: &str,
    checkpoint: &Hash,
    witness: &Witness,
) -> Result<Value, Refusal> {
    let observe = || {
        recover(
            &root.join("canonical.sqlite3"),
            &root.join("restored"),
            plan,
            anchor,
            trust,
            producer,
            Some(checkpoint),
        )
    };
    let mission = observe()?;
    let evidence = &mission["producerEvidence"];
    if evidence["status"] != "verified" || mission["objective"] != "interval" {
        return Err(Refusal::Unverified);
    }
    let workers = &evidence["workers"];
    let source = json!({
        "profile":"psyche.automation.review-inspection.v1","status":"verified",
        "resultProfile":"psyche.automation.role-catalog-result.v3",
        "executionId":evidence["execution"],"attemptId":evidence["producerAttempt"],
        "requestDigest":mission["requestDigest"],"reviewRule":evidence["reviewRule"],
        "reviewOutcome":workers[1]["outcome"],"receiptId":evidence["receipt"],
        "admittedDigest":evidence["admitted"],"proposalDigest":evidence["proposal"],
        "implementerAssignment":workers[0]["assignment"],"reviewerAssignment":workers[1]["assignment"]
    });
    let committed = hash(&("psyche.qualification.review-source.v1", source))?;
    let context = hash(&(
        "psyche.qualification.origin.v1",
        committed,
        &evidence["packet"],
        &evidence["receiptDigest"],
        &witness.host,
        &witness.program,
    ))?;
    let execution = hash(&(
        "psyche.qualification.execution.v1",
        &evidence["execution"],
        &evidence["producerAttempt"],
    ))?;
    let rows =
        snapshot(&root.join("measure/data"), &witness.subject).map_err(|_| Refusal::Unavailable)?;
    let checked = evaluate(&witness.subject, &rows, verify_repair_signature)
        .map_err(|_| Refusal::Unverified)?;
    if checked.tip != witness.tip {
        return Err(Refusal::Stale);
    }
    let v = &checked.view;
    if checked.attempt != plan.attempt
        || checked.execution != execution
        || v["mission"] != context.as_str()
        || v["task"] != mission["intent"]
        || v["graph"] != mission["task"]
        || v["delegation"] != mission["delegation"]
        || v["lanes"] != json!([plan.implementer, plan.reviewer])
        || v["placement"] != evidence["admitted"]
        || v["base"] != mission["base"]
        || v["verifier"] != mission["verifier"]
        || v["objective"] != mission["objective"]
    {
        return Err(Refusal::Conflict);
    }
    let history = &v["history"];
    let revisions = history["revisions"].as_array().ok_or(Refusal::Conflict)?;
    check_proposal(evidence, revisions)?;
    check_parties(
        rows.first().ok_or(Refusal::Missing)?,
        &context,
        &history["revisions"][0],
    )?;
    let disposition = if !history["stopped"].is_null() {
        "indeterminate"
    } else {
        match history["revisions"][0]["report"]["failures"].as_u64() {
            Some(0) => "independent_review_required",
            Some(_) => "verification_failed",
            None => "verification_incomplete",
        }
    };
    if observe()? != mission
        || snapshot(&root.join("measure/data"), &witness.subject)
            .map_err(|_| Refusal::Unavailable)?
            != rows
    {
        return Err(Refusal::Stale);
    }
    Ok(
        json!({"mission":mission,"historicalRepair":v,"qualification":disposition,"authority":"none","redispatch":false,"applicationAuthorized":false}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measurement_cannot_carry_an_unbound_review() {
        let producer = json!({"proposal":"digest","workers":[{"assignment":"author"},{"assignment":"deterministic"}]});
        let proposed = json!({"artifact":"digest","assignment":"author","admission":null,"review_assignment":null});
        assert_eq!(check_proposal(&producer, &[]), Ok(()));
        assert_eq!(
            check_proposal(&producer, std::slice::from_ref(&proposed)),
            Ok(())
        );
        let mut changed = proposed.clone();
        changed["assignment"] = json!("different");
        assert_eq!(
            check_proposal(&producer, &[changed]),
            Err(Refusal::Conflict)
        );
        for assignment in ["foreign", "deterministic"] {
            let mut review = proposed.clone();
            review["review_assignment"] = json!(assignment);
            review["admission"] = json!("admitted");
            assert_eq!(
                check_proposal(&producer, &[review.clone()]),
                Err(Refusal::Unsupported)
            );
            review["decision"] = json!("approve");
            review["approval"] = json!("earlier");
            assert_eq!(
                check_proposal(&producer, &[review]),
                Err(Refusal::Unsupported)
            );
        }
        assert_eq!(
            check_proposal(&producer, &[proposed.clone(), proposed]),
            Err(Refusal::Unsupported)
        );
    }

    #[test]
    fn reservation_and_parties_must_belong_to_the_same_origin() -> Result<(), Refusal> {
        let origin = hash(&"authenticated origin")?;
        let proposal = hash(&"proposal")?;
        let mut open = json!({"body":{"terms":{}}});
        for role in ["issuer", "implementer", "supervisor", "reviewer", "owner"] {
            let key = hash(&role)?;
            open["body"]["terms"][role] = json!({
                "key":key,
                "identity":hash(&(&origin,"test-role",role))?,
                "enrollment":hash(&(&origin,"test-key",&key))?,
            });
        }
        let assignment = hash(&(
            &origin,
            &proposal,
            &open["body"]["terms"]["supervisor"]["key"],
        ))?;
        let mut revision = json!({"reservation":hash(&"reservation")?,"proposal":proposal,"verifier_assignment":assignment});
        let verify = |record: &Value, rev: &Value| {
            check_parties(record.to_string().as_bytes(), &origin, rev)
        };
        verify(&open, &revision)?;
        let mut changed = open.clone();
        changed["body"]["terms"]["reviewer"] = open["body"]["terms"]["owner"].clone();
        assert_eq!(verify(&changed, &revision), Err(Refusal::Conflict));
        revision["proposal"] = json!(hash(&"later proposal")?);
        assert_eq!(verify(&open, &revision), Err(Refusal::Conflict));
        Ok(())
    }
}
