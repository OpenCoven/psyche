//! Read-only operator projections of the durable verification ledger.

use psyche_config::Config;
use psyche_core::digest::Sha256Digest;
use psyche_store::receipt_verification::{self as ledger, VerificationSummary};
use serde::Serialize;

use super::{Registration, VerificationError, VerificationReport, database_path};

/// A page of request summaries and the exclusive cursor for the following page.
#[derive(Debug, Serialize)]
pub struct VerificationListReport {
    entries: Vec<VerificationReport>,
    next_after: Option<String>,
}

/// Reopen saved registrations in verification ID order without running the verifier.
pub fn list(
    config: &Config,
    after: Option<&str>,
    limit: u16,
) -> Result<VerificationListReport, VerificationError> {
    let page = ledger::list(&database_path(config), after, limit)?;
    let mut entries = Vec::with_capacity(page.entries.len());
    for (input, summary) in page.entries {
        entries.push(Registration::validate(&input)?.report(summary));
    }
    Ok(VerificationListReport {
        entries,
        next_after: page.next_after,
    })
}

/// A registration as submitted, its durable observations, and its current summary.
#[derive(Debug, Serialize)]
pub struct VerificationHistoryReport {
    registration: VerificationReport,
    observations: Vec<ObservationReport>,
    summary: VerificationReport,
}

#[derive(Debug, Serialize)]
struct ObservationReport {
    sequence: u64,
    result: &'static str,
    code: &'static str,
    verifier_result: &'static str,
    verifier_code: &'static str,
    receipt_digest: Option<Sha256Digest>,
    missing_evidence: Vec<&'static str>,
    redispatch: bool,
}

/// Read one request and its adjudicated observations from a single store snapshot.
pub fn history(config: &Config, id: &str) -> Result<VerificationHistoryReport, VerificationError> {
    let history = ledger::history(&database_path(config), id)?;
    let registration = Registration::validate(&history.input)?;
    let initial = VerificationSummary::registered(&history.summary.verification_id);
    Ok(VerificationHistoryReport {
        registration: registration.clone().report(initial),
        observations: history
            .observations
            .into_iter()
            .map(|observation| ObservationReport {
                sequence: observation.sequence,
                result: observation.decision.result(),
                code: observation.decision.code(),
                verifier_result: observation.verifier_decision.result(),
                verifier_code: observation.verifier_decision.code(),
                receipt_digest: observation.receipt_digest,
                missing_evidence: observation.missing_evidence,
                redispatch: false,
            })
            .collect(),
        summary: registration.report(history.summary),
    })
}
