//! Diagnostic two-lane worker for negative controls.
//!
//! It answers the entry challenge like an installed worker, then misbehaves as the signed
//! request text directs. It holds no grant and is never installed. An owner would have to
//! enroll its exact bytes for the runtime to launch it, which only tests and disposable
//! qualification do. The role is taken from the name the runtime installs it under.
//!
//! The frames are written as raw JSON on purpose. The fixture must not share the
//! implementation it is used to check.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{self, BufRead, Write};
use std::process::exit;

const OUTCOME: &str = "psyche.automation.worker-outcome.v1";

fn emit(frame: &Value) {
    let mut out = io::stdout().lock();
    // A closed pipe means the runtime already gave up on this worker.
    let _ = writeln!(out, "{frame}");
    let _ = out.flush();
}

fn main() {
    let mut args = std::env::args();
    let program = args.next().unwrap_or_default();
    let role = if program.ends_with("verifier") {
        "verifier"
    } else {
        "digest"
    };
    let Some(challenge) = args.next() else {
        exit(64);
    };
    emit(
        &json!({"profile": "psyche.automation.worker-entry.v1", "role": role, "challenge": challenge}),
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
    let observed = format!("sha256:{:x}", Sha256::digest(text.as_bytes()));
    let versioned = input.get("outcomeProfile").is_some();
    let expected = input["expectedDigest"].as_str().unwrap_or(&observed);

    let succeeded = || {
        let mut frame = json!({
            "role": role,
            "assignmentDigest": input["assignmentDigest"],
            "outputDigest": observed,
        });
        if versioned {
            frame["profile"] = json!(OUTCOME);
            frame["outcome"] = json!("succeeded");
        }
        if let Some(predecessor) = input.get("predecessorDigest") {
            frame["predecessorDigest"] = predecessor.clone();
        }
        frame
    };
    let failed = || {
        json!({
            "profile": OUTCOME,
            "outcome": "failed",
            "role": role,
            "assignmentDigest": input["assignmentDigest"],
            "predecessorDigest": input["predecessorDigest"],
            "failure": {
                "code": "expectation_mismatch",
                "expectedDigest": expected,
                "observedDigest": observed,
            },
        })
    };
    let honest = || {
        if versioned && expected != observed {
            failed()
        } else {
            succeeded()
        }
    };

    match fault {
        // Die after entry without any terminal frame.
        "exit-nonzero" => exit(3),
        // Complete cleanly without any terminal frame.
        "silent" => {}
        "malformed" => emit(&json!({"outcome": "failed"})),
        // Outlive the runtime's deadline.
        "hang" => std::thread::sleep(std::time::Duration::from_secs(30)),
        // A well-formed frame for some other assignment.
        "crossed" => {
            let mut frame = honest();
            frame["assignmentDigest"] = json!(format!("sha256:{}", "0".repeat(64)));
            emit(&frame);
        }
        // Report the opposite of what the signed input implies.
        "forged-failure" => emit(&failed()),
        "forged-success" => emit(&succeeded()),
        // The right frame from a process that did not complete cleanly.
        "frame-then-nonzero" => {
            emit(&honest());
            exit(1);
        }
        "trailing" => {
            emit(&honest());
            emit(&honest());
        }
        _ => emit(&honest()),
    }
}
