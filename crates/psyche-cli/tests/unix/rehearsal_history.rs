//! Exercise the existing signed two-worker path without enabling any new dispatch policy.
use super::*;
use psyche_core::digest::{Sha256Digest as Hash, digest as commitment};
use psyche_runtime::{
    automation::checker::{self, Scope},
    finite::Mapping,
    rehearsal::{
        Conditions, Measurements,
        history::{self, Interruption, Observation},
    },
};

fn prepared() -> (
    Case,
    psyche_runtime::finite::Agreement,
    Mapping,
    Observation,
) {
    let mut c = Case::new();
    let (d, v) = installed_workers();
    let enrolled = enroll(&c, OUTCOME_KEY, d, v);
    let text = "account=optional\n";
    fs::write(c.dir.path().join("psyche-input.txt"), text).unwrap();
    let mut packet = outcome_packet(&c, &enrolled, text, &text_digest(text));
    let owner = repeated_subject();
    let hash = |s: &str| Hash::from_raw_bytes(s.as_bytes());
    let mut scope = Scope {
        packet: hash("pending"),
        principal: commitment(&(
            "psyche.automation.v1",
            &packet["executionBinding"]["principal"],
        ))
        .unwrap(),
        familiar: commitment(&packet["executionBinding"]["familiar"]).unwrap(),
        agreement: hash("pending"),
        boundaries: hash("bounded project"),
        criteria: hash("accepted criterion"),
        dependencies: hash("config:1"),
        target: hash("target:1"),
        artifact: hash(text),
        expected: hash(text),
        workers: commitment(&enrolled).unwrap(),
        max_age_seconds: 600.try_into().unwrap(),
    };
    let agreement = finite_agreement(&c, &mut scope, Some(&owner));
    // Controlled host inputs. The checker attests to the bytes, not these measurements.
    let interruption = Interruption {
        trace: hash("private trace"),
        original: hash("account=required\n"),
        partial: hash("account="),
        interrupted: hash("account=required\n"),
        recovered: hash(text),
    };
    let sample = Observation {
        attempt: hash("private rehearsal attempt"),
        implementation: hash("staged"),
        conditions: Conditions {
            original: hash("account=required\n"),
            inputs: hash("bounded snapshot"),
            runtime: hash("runtime"),
            policy: hash("private scratch only"),
            elapsed_limit_ms: 500,
            memory_limit_bytes: 65536,
        },
        measurement: Measurements {
            elapsed_ms: 97,
            peak_bytes: 3072,
            interrupted: hash("account=required\n"),
            recovered: hash(text),
            recovery_receipt: interruption.fingerprint().unwrap(),
        },
        interruption,
        dependencies: scope.dependencies.clone(),
        target: scope.target.clone(),
        artifact: hash(text),
        expected: hash(text),
    };
    packet["executionBinding"]["base"]["adoptionKey"] =
        json!(sample.invocation(&agreement).unwrap());
    packet_sign(&mut packet);
    c.receipt["packet"] = packet.clone();
    let mapping = Mapping {
        packet: commitment(&packet).unwrap(),
        embodiment: scope.familiar.clone(),
        owner,
    };
    (c, agreement, mapping, sample)
}

fn trial(register: bool) {
    let (c, agreement, mapping, sample) = prepared();
    let text = "account=optional\n";
    let hash = |s: &str| Hash::from_raw_bytes(s.as_bytes());
    let packet = c.receipt["packet"].clone();
    let config = psyche_config::load_path(&c.config).unwrap();
    let db = config.data_dir.join("automation-rehearsal.sqlite3");
    assert!(history::record(&config, &agreement, "missing", &mapping, &sample).is_err());
    assert!(!db.exists());
    let adopted = c.call("adopt", Some(&c.file("check.json", &packet)));
    assert_eq!(adopted["status"], "result_available", "{adopted}");
    let execution = adopted["executionId"].as_str().unwrap();
    let record =
        |m: &Mapping, s: &Observation| history::record(&config, &agreement, execution, m, s);
    let seal = || history::seal(&config, &agreement, execution);
    let read = || history::reopen(&config, &agreement, execution);
    if register {
        let mut changed = sample.clone();
        changed.measurement.peak_bytes += 1;
        assert!(record(&mapping, &changed).is_err());
        changed = sample.clone();
        changed.interruption.partial = hash("other bytes");
        assert!(changed.invocation(&agreement).is_err());
        changed.measurement.recovery_receipt = changed.interruption.fingerprint().unwrap();
        assert!(record(&mapping, &changed).is_err());
        let mut changed = mapping.clone();
        changed.owner.restrictions = hash("other");
        assert!(record(&changed, &sample).is_err());
        changed = mapping.clone();
        changed.embodiment = hash("different");
        assert!(record(&changed, &sample).is_err());
        assert!(!db.exists());
        record(&mapping, &sample).unwrap();
        record(&mapping, &sample).unwrap();
    }
    assert!(read().is_err() && seal().is_err());
    let terminal = c.settle(&adopted["result"]);
    let verified = c.call("verify", Some(&c.file("receipt.json", &terminal)));
    assert_eq!(verified["status"], "verified", "{verified}");
    assert!(record(&mapping, &sample).is_err());
    assert!(read().is_err());
    let receipt = canonical_bytes(&terminal).unwrap();
    checker::reopen(&config, &receipt).unwrap();
    if !register {
        assert!(seal().is_err() && !db.exists());
        return;
    }
    let first = seal().unwrap();
    assert_eq!(seal().unwrap(), first);
    let reopened = read().unwrap();
    assert!(reopened.mapping() == &mapping);
    let prior = reopened.attempt();
    assert_eq!(prior.retained.as_ref(), Some(&first));
    assert_eq!(prior.fingerprint().unwrap(), first);
    assert_eq!(prior.registration.execution, execution);
    assert_eq!(prior.registration.terminal, Hash::from_raw_bytes(&receipt));
    assert_eq!(prior.measurement.elapsed_ms, 97);
    assert_eq!(
        reopened.observation().interruption.partial,
        hash("account=")
    );
    assert_eq!(
        reopened.observation().interruption.fingerprint().unwrap(),
        prior.measurement.recovery_receipt
    );
    assert_eq!(prior.bytes, text.as_bytes());
    assert!(prior.current.is_none());
    let original = config.data_dir.join("automation-pair-host.sqlite3");
    let parked = original.with_extension("saved");
    fs::rename(&original, &parked).unwrap();
    assert!(read().is_err() && seal().is_err());
    fs::rename(&parked, &original).unwrap();
    assert!(read().is_ok());
    // Keep the exact schema while restoring changed sample bytes. Recomputing
    // local receipt digests cannot change the signed adoption key.
    {
        let conn = rusqlite::Connection::open(&db).unwrap();
        let trigger: String = conn
            .query_row(
                "SELECT sql FROM sqlite_schema WHERE name='captures_update'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let raw: Vec<u8> = conn
            .query_row("SELECT body FROM captures", [], |r| r.get(0))
            .unwrap();
        let mut value: Value = serde_json::from_slice(&raw).unwrap();
        value["observation"]["measurement"]["elapsed_ms"] = json!(98);
        conn.execute_batch("BEGIN IMMEDIATE;DROP TRIGGER captures_update;")
            .unwrap();
        conn.execute(
            "UPDATE captures SET body=?",
            [canonical_bytes(&value).unwrap()],
        )
        .unwrap();
        conn.execute(&trigger, []).unwrap();
        conn.execute_batch("COMMIT").unwrap();
    }
    assert!(read().is_err() && seal().is_err());
    fs::rename(&db, db.with_extension("saved")).unwrap();
    assert!(read().is_err() && seal().is_err() && !db.exists());
    checker::reopen(&config, &receipt).unwrap();
}

#[test]
fn signed_history_requires_an_open_registration_and_the_original_terminals() {
    trial(false);
    trial(true);
}

// Two fresh owner-bound embodiments under the same persisted finite subject.
// Only the checker executes. The host measurements are controlled test inputs.
fn capture(
    c: &mut Case,
    agreement: &psyche_runtime::finite::Agreement,
    mut sample: Observation,
    id: u32,
    text: &str,
    seal: bool,
) -> Value {
    let config = psyche_config::load_path(&c.config).unwrap();
    fs::write(c.dir.path().join("psyche-input.txt"), text).unwrap();
    let enrollment = c.receipt["packet"]["invocation"]["workerEnrollment"].clone();
    let mut packet = outcome_packet(c, &enrollment, text, sample.expected.as_str());
    let binding = &mut packet["executionBinding"];
    let familiar = &mut binding["familiar"];
    familiar["embodimentBindingId"] = json!(format!("embodiment:rehearsal-{id}"));
    familiar["embodimentDigest"]["value"] = json!(digest(&id.to_be_bytes()));
    let embodiment = commitment(&*familiar).unwrap();
    binding["base"]["attemptId"] = json!(format!("attempt.rehearsal-{id}"));
    for field in ["baseReceipt", "receiptEvidence"] {
        c.receipt[field]["attemptId"] = binding["base"]["attemptId"].clone();
        c.receipt[field]["receiptId"] = json!(format!("receipt.rehearsal-{id}"));
    }
    sample.attempt = commitment(&("attempt", id)).unwrap();
    sample.implementation = commitment(&("strategy", id)).unwrap();
    sample.artifact = Hash::from_raw_bytes(text.as_bytes());
    sample.interruption.trace = commitment(&("trace", id)).unwrap();
    sample.measurement.recovery_receipt = sample.interruption.fingerprint().unwrap();
    binding["base"]["adoptionKey"] = json!(sample.invocation(agreement).unwrap());
    packet_sign(&mut packet);
    c.receipt["packet"] = packet.clone();
    let mapping = Mapping {
        packet: commitment(&packet).unwrap(),
        embodiment,
        owner: repeated_subject(),
    };
    let adopted = c.call("adopt", Some(&c.file("check.json", &packet)));
    assert_eq!(adopted["status"], "result_available", "{adopted}");
    let execution = adopted["executionId"].as_str().unwrap();
    history::record(&config, agreement, execution, &mapping, &sample).unwrap();
    let failure = (sample.artifact != sample.expected).then(failed_outcome);
    let terminal = c.settle_with(&adopted["result"], failure.as_ref());
    let verified = c.call("verify", Some(&c.file("receipt.json", &terminal)));
    assert_eq!(verified["status"], "verified", "{verified}");
    let fingerprint = if seal {
        history::seal(&config, agreement, execution).unwrap()
    } else {
        assert!(history::reopen(&config, agreement, execution).is_err());
        sample.attempt
    };
    json!({"execution":execution, "fingerprint":fingerprint})
}

fn inspect(config: &Path, bytes: Vec<u8>, ok: bool) -> Value {
    let result = assert_cmd::Command::new(assert_cmd::cargo::cargo_bin!("psyche"))
        .env("TOKIO_WORKER_THREADS", "1")
        .env("PSYCHE_LOG", "psyche=debug")
        .arg("--config")
        .arg(config)
        .arg("rehearsal-inspect")
        .write_stdin(bytes)
        .output()
        .unwrap();
    assert!(result.stderr.is_empty(), "{result:?}");
    assert_eq!(
        result.status.code(),
        Some(if ok { 0 } else { 4 }),
        "{result:?}"
    );
    assert!(result.stdout.len() <= 4096);
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    if !ok {
        assert_eq!(report, json!({"status":"unavailable"}));
    }
    report
}

fn pair_context() -> (Case, psyche_runtime::finite::Agreement, Observation) {
    use std::os::unix::fs::DirBuilderExt;

    let (c, agreement, _, sample) = prepared();
    let data = c.dir.path().join("data");
    // Keep the restored store private even when the caller has a permissive umask.
    fs::DirBuilder::new().mode(0o700).create(&data).unwrap();
    fs::rename(
        c.dir.path().join("finite/psyche.sqlite3"),
        data.join("psyche.sqlite3"),
    )
    .unwrap();
    (c, agreement, sample)
}

fn pinned_pair(agreement: &psyche_runtime::finite::Agreement, attempts: [Value; 2]) -> Value {
    json!({
        "profile":"psyche.rehearsal-readback.v1",
        "chain":[{"intent":agreement.terms().root,"fingerprint":agreement.key()}],
        "attempts":attempts
    })
}

#[test]
fn equal_signed_outputs_still_distinguish_an_interrupted_write() {
    let (mut c, agreement, mut sample) = pair_context();
    let text = "account=optional\n";
    let staged = capture(&mut c, &agreement, sample.clone(), 1, text, true);
    sample.measurement.interrupted = sample.interruption.partial.clone();
    sample.interruption.interrupted = sample.measurement.interrupted.clone();
    let direct = capture(&mut c, &agreement, sample, 2, text, true);
    let request = pinned_pair(&agreement, [direct, staged]);
    let report = inspect(&c.config, canonical_bytes(&request).unwrap(), true);
    assert_eq!(report["same_output"], true);
    for (i, preserved) in [false, true].into_iter().enumerate() {
        let row = &report["attempts"][i];
        assert_eq!(row["matches_expected"], true);
        assert_eq!(row["reported"]["original_preserved"], preserved);
        assert_eq!(row["reported"]["reproduced_artifact"], true);
        assert_eq!(
            row["reported"]["interrupted"] == row["reported"]["partial"],
            !preserved
        );
    }
}

#[test]
fn paired_inspection_after_restart_is_pinned_ordered_and_historical_only() {
    let (mut c, agreement, sample) = pair_context();
    let data = c.dir.path().join("data");
    let first = capture(
        &mut c,
        &agreement,
        sample.clone(),
        1,
        "account=optional\n",
        true,
    );
    let mut other = sample.clone();
    other.measurement.elapsed_ms = sample.conditions.elapsed_limit_ms + 1;
    other.measurement.peak_bytes = sample.conditions.memory_limit_bytes + 1;
    other.measurement.interrupted = other.interruption.partial.clone();
    other.interruption.interrupted = other.measurement.interrupted.clone();
    let second = capture(&mut c, &agreement, other, 2, "account=required\n", true);
    let request = pinned_pair(&agreement, [first.clone(), second.clone()]);
    let run = |v: &Value, ok| inspect(&c.config, canonical_bytes(v).unwrap(), ok);
    let report = run(&request, true);
    assert_eq!(run(&request, true), report);
    assert_eq!(report["status"], "historical");
    assert_eq!(report["agreement"], json!(agreement.key()));
    assert_eq!(report["same_output"], false);
    assert_eq!(report["conditions"], json!(sample.conditions));
    for (index, matched) in [true, false].into_iter().enumerate() {
        let row = &report["attempts"][index];
        assert_eq!(
            row["fingerprint"],
            request["attempts"][index]["fingerprint"]
        );
        assert_eq!(row["matches_expected"], matched);
        assert_eq!(row["reported"]["time_exceeded"], !matched);
        assert_eq!(row["reported"]["memory_exceeded"], !matched);
        assert_eq!(row["reported"]["original_preserved"], matched);
        assert_eq!(row["reported"]["reproduced_artifact"], matched);
    }
    assert_eq!(
        report["attempts"][0]["reported"]["partial"],
        json!(sample.interruption.partial)
    );
    assert_ne!(
        report["attempts"][0]["reported"]["trace"],
        report["attempts"][1]["reported"]["trace"]
    );
    let mut limit = canonical_bytes(&request).unwrap();
    limit.resize(16 * 1024, b' ');
    assert_eq!(inspect(&c.config, limit.clone(), true), report);
    limit.push(b' ');
    inspect(&c.config, limit, false);
    let duplicate = request.to_string().replacen('{', r#"{"attempts":[],"#, 1);
    inspect(&c.config, duplicate.into_bytes(), false);
    let printed = report.to_string();
    for private in [
        "account=",
        "psyche-execution:",
        "receipt.rehearsal-",
        "embodiment:",
        "proposal",
        "authority",
        "eligibility",
        "verdict",
        "ticket",
    ] {
        assert!(!printed.contains(private));
    }
    let mut reversed = request.clone();
    reversed["attempts"] = json!([second, first]);
    let mut expected = report.clone();
    expected["attempts"].as_array_mut().unwrap().reverse();
    assert_eq!(run(&reversed, true), expected);
    for (pointer, value) in [
        ("/profile", json!("psyche.finite-readback.v1")),
        ("/chain", json!([])),
        ("/chain/0/fingerprint", first["fingerprint"].clone()),
        ("/attempts", json!([first])),
        ("/attempts", json!([first, second, first])),
        ("/attempts/1", first.clone()),
        ("/attempts/1/execution", first["execution"].clone()),
        ("/attempts/1/fingerprint", first["fingerprint"].clone()),
        ("/attempts/1/fingerprint", json!(agreement.key())),
        (
            "/attempts/0",
            json!([first["execution"], first["fingerprint"]]),
        ),
    ] {
        let mut invalid = request.clone();
        *invalid.pointer_mut(pointer).unwrap() = value;
        run(&invalid, false);
    }
    let mut crossed = request.clone();
    crossed["attempts"][0]["fingerprint"] = second["fingerprint"].clone();
    crossed["attempts"][1]["fingerprint"] = first["fingerprint"].clone();
    run(&crossed, false);
    let mut extended = request.clone();
    extended["attempts"][0]["current"] = json!(true);
    run(&extended, false);
    let mut changed = sample.clone();
    changed.conditions.policy = Hash::from_raw_bytes(b"different");
    let drift = capture(&mut c, &agreement, changed, 3, "account=optional\n", true);
    let mut another = request.clone();
    another["attempts"][1] = drift;
    inspect(&c.config, canonical_bytes(&another).unwrap(), false);
    another["attempts"][1] = capture(&mut c, &agreement, sample, 4, "account=optional\n", false);
    inspect(&c.config, canonical_bytes(&another).unwrap(), false);
    for name in [
        "psyche.sqlite3",
        "automation-rehearsal.sqlite3",
        "automation-pair-host.sqlite3",
        "automation.sqlite3",
    ] {
        let db = data.join(name);
        let saved = db.with_extension("parked");
        fs::rename(&db, &saved).unwrap();
        inspect(&c.config, canonical_bytes(&request).unwrap(), false);
        assert!(!db.exists());
        fs::rename(&saved, &db).unwrap();
    }
    assert_eq!(
        inspect(&c.config, canonical_bytes(&request).unwrap(), true),
        report
    );
}
