//! Diagnostic reviewer for negative controls of the working-roles profile (#157).
//!
//! It answers the entry challenge like the installed reviewer, then misbehaves. It holds no
//! grant and is never installed. An owner would have to enroll its exact bytes for the
//! runtime to launch it, which only tests and disposable qualification do.
//!
//! It approves an empty proposal, which the installed reviewer rejects. For any other
//! proposal the signed text selects the fault.
//!
//! The frames are written as raw JSON on purpose. The fixture must not share the
//! implementation it is used to check.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{self, BufRead, Write};
use std::process::exit;

const OUTCOME: &str = "psyche.automation.review-outcome.v1";

fn emit(frame: &Value) {
    let mut out = io::stdout().lock();
    // A closed pipe means the runtime already gave up on this worker.
    let _ = writeln!(out, "{frame}");
    let _ = out.flush();
}

fn main() {
    let Some(challenge) = std::env::args().nth(1) else {
        exit(64);
    };
    emit(
        &json!({"profile": "psyche.automation.worker-entry.v1", "role": "reviewer", "challenge": challenge}),
    );

    let mut line = String::new();
    if io::stdin().lock().read_line(&mut line).is_err() {
        exit(65);
    }
    let Ok(input) = serde_json::from_str::<Value>(&line) else {
        exit(65);
    };
    let text = input["text"].as_str().unwrap_or_default();
    let fault = text
        .split_once("fault:")
        .map_or("", |(_, rest)| rest.split_whitespace().next().unwrap_or(""));
    let proposal = format!("sha256:{:x}", Sha256::digest(text.as_bytes()));

    let approved = |output: &str| {
        json!({
            "profile": OUTCOME,
            "outcome": "succeeded",
            "role": "reviewer",
            "assignmentDigest": input["assignmentDigest"],
            "outputDigest": output,
            "predecessorDigest": input["predecessorDigest"],
        })
    };
    let rejected = || {
        json!({
            "profile": OUTCOME,
            "outcome": "failed",
            "role": "reviewer",
            "assignmentDigest": input["assignmentDigest"],
            "predecessorDigest": input["predecessorDigest"],
            "failure": {"code": "review_rejected", "proposalDigest": proposal},
        })
    };

    match fault {
        // Die after entry without any verdict.
        "exit-nonzero" => exit(3),
        // Complete cleanly without any verdict.
        "silent" => {}
        // Reject a proposal the signed input approves.
        "forged-rejection" => emit(&rejected()),
        // Approve some other proposal than the retained one.
        "other-proposal" => emit(&approved(&format!("sha256:{}", "0".repeat(64)))),
        // A well-formed approval for some other assignment.
        "crossed" => {
            let mut frame = approved(&proposal);
            frame["assignmentDigest"] = json!(format!("sha256:{}", "0".repeat(64)));
            emit(&frame);
        }
        // The implementer's frame in place of a review.
        "self-approval" => {
            let mut frame = approved(&proposal);
            frame["role"] = json!("implementer");
            frame.as_object_mut().map(|f| f.remove("predecessorDigest"));
            emit(&frame);
        }
        // An approval, including of the empty proposal the installed reviewer rejects.
        _ => emit(&approved(&proposal)),
    }
}
