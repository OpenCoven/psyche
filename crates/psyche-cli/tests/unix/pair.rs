//! Two-lane digest/verifier pair, outcome failure, worker admission and worker stop tests.
use super::*;

#[cfg(target_os = "macos")]
#[test]
fn signed_expectation_mismatch_is_a_terminal_failure_recovered_on_the_original_attempt() {
    let mut c = Case::new();
    let (digest_path, verifier_path) = installed_workers();
    let enrollment = enroll(&c, OUTCOME_KEY, digest_path, verifier_path);
    let text = "Hello, Psyche!\n";
    let observed = text_digest(text);
    let expected = text_digest("the owner signed for different bytes");
    let packet = outcome_packet(&c, &enrollment, text, &expected);
    c.receipt["packet"] = packet.clone();
    let packet_file = c.file("outcome.json", &packet);

    let advertised = pair_count(&c, Some(OUTCOME_PROFILE));
    assert_eq!(advertised["profile"], OUTCOME_PROFILE);
    assert_eq!(advertised["workerEnrollment"], enrollment);
    assert_eq!(advertised["counts"], json!([0, 0]));

    let first = c.call("adopt", Some(&packet_file));
    assert_eq!(first["status"], "result_available", "{first}");
    let result = &first["result"];
    let i = &packet["invocation"];
    let lanes = result["workers"].as_array().unwrap();
    assert_eq!(result["profile"], "psyche.automation.two-lane-result.v2");
    assert_eq!(result["outcome"], "failed");
    assert_eq!(result["attemptId"], i["attemptId"]);
    assert_eq!(result["invocationKey"], i["invocationKey"]);
    assert_eq!(result["requestDigest"], i["requestDigest"]);
    assert_eq!(result["executionId"], first["executionId"]);
    // The successful sibling is retained beside the failed lane.
    assert_eq!(
        lanes[0],
        json!({"profile": "psyche.automation.worker-outcome.v1", "outcome": "succeeded",
               "role": "digest", "assignmentDigest": lanes[0]["assignmentDigest"],
               "outputDigest": observed, "entryDigest": lanes[0]["entryDigest"]})
    );
    assert_eq!(
        lanes[1],
        json!({"profile": "psyche.automation.worker-outcome.v1", "outcome": "failed",
               "role": "verifier", "assignmentDigest": lanes[1]["assignmentDigest"],
               "predecessorDigest": observed, "entryDigest": lanes[1]["entryDigest"],
               "failure": {"code": "expectation_mismatch", "expectedDigest": expected,
                           "observedDigest": observed}})
    );
    assert_ne!(lanes[0]["assignmentDigest"], lanes[1]["assignmentDigest"]);
    assert_ne!(lanes[0]["entryDigest"], lanes[1]["entryDigest"]);
    assert_eq!(
        result["failedDependency"],
        json!({"role": "verifier", "assignmentDigest": lanes[1]["assignmentDigest"]})
    );
    let data = c.dir.path().join("data");
    let counts = |c: &Case| pair_count(c, Some(OUTCOME_PROFILE))["counts"].clone();
    assert_eq!(counts(&c), json!([1, 1]));
    assert_eq!(retained_roles(&data), ["digest", "verifier"]);

    // Exact replay returns the same bytes and enters no worker.
    assert_eq!(c.call("adopt", Some(&packet_file)), first);
    assert_eq!(c.call("lookup", Some(&packet_file)), first);
    assert_eq!(counts(&c), json!([1, 1]));

    // A receipt that disagrees with the retained outcome cannot settle it.
    // The settlement names no failure class, so any class is a different outcome.
    let mut classed = failed_outcome();
    classed["failureClass"] = json!("runtime_error");
    let mut wrong_reason = failed_outcome();
    wrong_reason["partialFailures"][0]["reason"] = json!("other");
    let mut recovered = failed_outcome();
    recovered["partialFailures"][0]["recovered"] = json!(true);
    let mut unrecorded = failed_outcome();
    unrecorded
        .as_object_mut()
        .unwrap()
        .remove("recoveryDisposition");
    for (name, outcome) in [
        ("succeeded", json!({"disposition": "succeeded"})),
        ("bare", json!({"disposition": "failed"})),
        ("class", classed),
        ("reason", wrong_reason),
        ("recovered", recovered),
        ("unrecorded", unrecorded),
    ] {
        let refused = c.file(name, &c.settle_with(result, Some(&outcome)));
        assert_eq!(
            c.call("verify", Some(&refused))["status"],
            "correlation_conflict",
            "{name}"
        );
    }
    // A failed receipt over a succeeded-looking aggregate is refused as well.
    let mut promoted = result.clone();
    promoted["outcome"] = json!("succeeded");
    promoted.as_object_mut().unwrap().remove("failedDependency");
    let refused = c.file(
        "promoted.json",
        &c.settle_with(&promoted, Some(&json!({"disposition": "succeeded"}))),
    );
    assert_eq!(
        c.call("verify", Some(&refused))["status"],
        "correlation_conflict"
    );
    assert_eq!(c.call("lookup", Some(&packet_file)), first);

    let receipt = c.file(
        "failed.json",
        &c.settle_with(result, Some(&failed_outcome())),
    );
    let verified = c.call("verify", Some(&receipt));
    assert_eq!(verified["status"], "verified", "{verified}");
    assert_eq!(&verified["result"], result);
    assert!(verified["receiptId"].is_string());

    // No protected step continues a pair of the outcome profile.
    let now = OffsetDateTime::now_utc();
    let mut pending = json!({"profile":"coven.psyche.protected-step.v1","producerInstance":i["producerInstance"],"invocationId":i["invocationKey"],"attemptId":i["attemptId"],"graphId":first["executionId"],"laneId":lanes[1]["assignmentDigest"],"stepId":"test:marker","operation":"record-fixture-marker","scopeDigest":"ab".repeat(32),"requestDigest":"cd".repeat(32),"approvalRef":"test:request","decisionRef":null,"phase":"pending","issuedAt":timestamp(now),"expiresAt":timestamp(now+time::Duration::minutes(2)),"authentication":i["authentication"],"integrity":i["integrity"]});
    seal(&mut pending, "opencoven:coven-psyche-protected-step:v1");
    let pending = c.file("pending.json", &pending);
    assert_eq!(
        c.call("protected-step", Some(&pending))["status"],
        "correlation_conflict"
    );
    assert_eq!(c.call("protected-count", None)["count"], 0);

    // Restart with fresh admission disabled reopens both outcomes and the receipt.
    let mut conf: Value = toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
    conf["extensions"]["psyche.automation.v1"]["allowFresh"] = json!(false);
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    assert_eq!(c.call("lookup", Some(&packet_file)), verified);
    assert_eq!(c.call("adopt", Some(&packet_file)), verified);
    assert_eq!(c.call("verify", Some(&receipt)), verified);
    assert_eq!(counts(&c), json!([1, 1]));

    // A complete restore verifies the same failed aggregate offline.
    let restored = c.dir.path().join("restored");
    psyche_store::prepare_data_dir(&restored).unwrap();
    for name in ["automation.sqlite3", "automation-pair-host.sqlite3"] {
        database_snapshot(&data.join(name), &restored.join(name));
    }
    conf["data_dir"] = json!(restored);
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    assert_eq!(c.call("verify", Some(&receipt)), verified);
    assert_eq!(c.call("lookup", Some(&packet_file)), verified);
    assert_eq!(counts(&c), json!([1, 1]));

    // An incomplete restore proves nothing and admits nothing.
    let partial = c.dir.path().join("partial");
    psyche_store::prepare_data_dir(&partial).unwrap();
    database_snapshot(
        &data.join("automation.sqlite3"),
        &partial.join("automation.sqlite3"),
    );
    conf["data_dir"] = json!(partial);
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    for command in ["lookup", "adopt"] {
        assert_eq!(
            c.call(command, Some(&packet_file))["status"],
            "indeterminate"
        );
    }
    assert_eq!(c.call("verify", Some(&receipt))["status"], "indeterminate");
    assert_eq!(counts(&c), json!([0, 0]));
}

#[cfg(target_os = "macos")]
#[test]
fn matching_expectation_succeeds_and_refuses_a_failed_receipt() {
    let mut c = Case::new();
    let (digest_path, verifier_path) = installed_workers();
    let enrollment = enroll(&c, OUTCOME_KEY, digest_path, verifier_path);
    let text = "Hello, Psyche!\n";
    let observed = text_digest(text);
    let packet = outcome_packet(&c, &enrollment, text, &observed);
    c.receipt["packet"] = packet.clone();
    let packet_file = c.file("outcome.json", &packet);
    let first = c.call("adopt", Some(&packet_file));
    assert_eq!(first["status"], "result_available", "{first}");
    let result = &first["result"];
    assert_eq!(result["outcome"], "succeeded");
    assert!(result.get("failedDependency").is_none());
    for lane in result["workers"].as_array().unwrap() {
        assert_eq!(lane["outcome"], "succeeded");
        assert_eq!(lane["outputDigest"], observed);
        assert!(lane.get("failure").is_none());
    }
    let refused = c.file(
        "failed.json",
        &c.settle_with(result, Some(&failed_outcome())),
    );
    assert_eq!(
        c.call("verify", Some(&refused))["status"],
        "correlation_conflict"
    );
    let receipt = c.file("receipt.json", &c.settle(result));
    assert_eq!(c.call("verify", Some(&receipt))["status"], "verified");
    assert_eq!(
        pair_count(&c, Some(OUTCOME_PROFILE))["counts"],
        json!([1, 1])
    );
}

#[cfg(target_os = "macos")]
#[test]
fn outcome_profile_needs_its_own_enrollment_and_leaves_the_original_pair_unchanged() {
    let mut c = Case::new();
    let (digest_path, verifier_path) = installed_workers();
    let enrollment = enroll(&c, ORIGINAL_KEY, digest_path, verifier_path);
    let text = "Hello, Psyche!\n";
    let outcome = outcome_packet(&c, &enrollment, text, &text_digest("other"));
    let outcome_file = c.file("outcome.json", &outcome);

    // Enrolling the original pair admits and advertises only the original pair.
    assert_eq!(
        c.call("adopt", Some(&outcome_file))["status"],
        "trust_unavailable"
    );
    for profile in [OUTCOME_PROFILE, "coven.psyche.two-lane-digest.v3"] {
        assert_eq!(pair_count(&c, Some(profile))["status"], "trust_unavailable");
    }
    assert_eq!(pair_count(&c, None)["counts"], json!([0, 0]));
    assert!(!c.dir.path().join("data/automation.sqlite3").exists());

    // Malformed outcome requests are refused before any trust decision.
    for (name, request) in [
        (
            "unsigned",
            json!({"profile": OUTCOME_PROFILE, "operation": "sha256-then-verify", "text": text}),
        ),
        (
            "short",
            json!({"profile": OUTCOME_PROFILE, "operation": "sha256-then-verify", "text": text, "expectedDigest": "sha256:00"}),
        ),
        (
            "extra",
            json!({"profile": OUTCOME_PROFILE, "operation": "sha256-then-verify", "text": text, "expectedDigest": text_digest(text), "retry": true}),
        ),
        (
            "operation",
            json!({"profile": OUTCOME_PROFILE, "operation": "sha256", "text": text, "expectedDigest": text_digest(text)}),
        ),
        (
            "crossed",
            json!({"profile": "coven.psyche.two-lane-digest.v1", "operation": "sha256-then-verify", "text": text, "expectedDigest": text_digest(text)}),
        ),
    ] {
        let mut packet = outcome.clone();
        packet["request"] = request;
        packet_sign(&mut packet);
        let file = c.file(name, &packet);
        let status = c.call("adopt", Some(&file))["status"].clone();
        assert!(
            status == "invalid_packet" || status == "grant_denied",
            "{name}: {status}"
        );
    }

    // The original pair keeps its exact result shape and refuses a failed receipt.
    let original = pair_packet(&c, enrollment.clone());
    c.receipt["packet"] = original.clone();
    let original_file = c.file("original.json", &original);
    let pair = c.call("adopt", Some(&original_file));
    assert_eq!(pair["status"], "result_available", "{pair}");
    let result = &pair["result"];
    let observed = result["outputDigest"].clone();
    assert_eq!(result["profile"], "psyche.automation.two-lane-result.v1");
    assert!(result.get("outcome").is_none() && result.get("failedDependency").is_none());
    let lanes = result["workers"].as_array().unwrap();
    assert_eq!(
        lanes[0],
        json!({"role": "digest", "assignmentDigest": lanes[0]["assignmentDigest"],
               "outputDigest": observed, "entryDigest": lanes[0]["entryDigest"]})
    );
    assert_eq!(
        lanes[1],
        json!({"role": "verifier", "assignmentDigest": lanes[1]["assignmentDigest"],
               "outputDigest": observed, "predecessorDigest": observed,
               "entryDigest": lanes[1]["entryDigest"]})
    );
    let refused = c.file(
        "failed.json",
        &c.settle_with(result, Some(&failed_outcome())),
    );
    assert_eq!(
        c.call("verify", Some(&refused))["status"],
        "correlation_conflict"
    );
    let receipt = c.file("receipt.json", &c.settle(result));
    assert_eq!(c.call("verify", Some(&receipt))["status"], "verified");
    assert_eq!(pair_count(&c, None)["counts"], json!([1, 1]));

    // The single-digest profile refuses a failed receipt too.
    let single = Case::new();
    let p = single.file("packet.json", &single.receipt["packet"]);
    let digest_result = single.call("adopt", Some(&p))["result"].clone();
    let refused = single.file(
        "failed.json",
        &single.settle_with(&digest_result, Some(&failed_outcome())),
    );
    assert_eq!(
        single.call("verify", Some(&refused))["status"],
        "correlation_conflict"
    );

    // Enrolling only the outcome profile does not admit the original pair.
    let mut only = Case::new();
    let enrollment = enroll(&only, OUTCOME_KEY, digest_path, verifier_path);
    let original = pair_packet(&only, enrollment);
    only.receipt["packet"] = original.clone();
    let original_file = only.file("original.json", &original);
    assert_eq!(
        only.call("adopt", Some(&original_file))["status"],
        "trust_unavailable"
    );
    assert_eq!(pair_count(&only, None)["status"], "trust_unavailable");
}

/// Every way a worker can fail to complete leaves the attempt indeterminate, with the
/// entry counted once and nothing retained for the faulty lane.
#[cfg(target_os = "macos")]
#[test]
fn incomplete_worker_observations_stay_indeterminate_and_never_reenter() {
    let (digest_path, verifier_path) = installed_workers();
    let fault = fault_worker();
    // (pair profile uses the outcome frame, fault, the signed expectation matches)
    let mut cases = Vec::new();
    for versioned in [false, true] {
        for mode in [
            "exit-nonzero",
            "silent",
            "malformed",
            "crossed",
            "frame-then-nonzero",
            "trailing",
        ] {
            cases.push((versioned, mode, false));
        }
    }
    // A worker's claim alone never creates or erases a failure.
    cases.push((true, "forged-failure", true));
    cases.push((true, "forged-success", false));
    cases.push((true, "hang", false));
    for (versioned, mode, matches) in cases {
        let mut c = Case::new();
        let key = if versioned { OUTCOME_KEY } else { ORIGINAL_KEY };
        let enrollment = enroll(&c, key, digest_path, &fault);
        let text = format!("diagnostic fault:{mode}");
        let packet = if versioned {
            let expected = if matches {
                text_digest(&text)
            } else {
                text_digest("other")
            };
            outcome_packet(&c, &enrollment, &text, &expected)
        } else {
            let mut packet = pair_packet(&c, enrollment);
            packet["request"]["text"] = json!(text);
            packet_sign(&mut packet);
            packet
        };
        c.receipt["packet"] = packet.clone();
        let file = c.file("packet.json", &packet);
        let name = format!("{mode} versioned={versioned}");
        let profile = versioned.then_some(OUTCOME_PROFILE);
        let first = c.call("adopt", Some(&file));
        assert_eq!(first["status"], "indeterminate", "{name}: {first}");
        assert_eq!(first.as_object().unwrap().len(), 2, "{name}");
        assert_eq!(pair_count(&c, profile)["counts"], json!([1, 1]), "{name}");
        let data = c.dir.path().join("data");
        assert_eq!(retained_roles(&data), ["digest"], "{name}");
        // Replay and lookup reopen the same unresolved attempt without another entry.
        assert_eq!(c.call("adopt", Some(&file)), first, "{name}");
        assert_eq!(c.call("lookup", Some(&file)), first, "{name}");
        assert_eq!(pair_count(&c, profile)["counts"], json!([1, 1]), "{name}");
        assert_eq!(retained_roles(&data), ["digest"], "{name}");
    }

    // A faulty first lane never admits the verifier.
    let mut c = Case::new();
    let enrollment = enroll(&c, OUTCOME_KEY, &fault, verifier_path);
    let text = "diagnostic fault:exit-nonzero";
    let packet = outcome_packet(&c, &enrollment, text, &text_digest("other"));
    c.receipt["packet"] = packet.clone();
    let file = c.file("packet.json", &packet);
    let first = c.call("adopt", Some(&file));
    assert_eq!(first["status"], "indeterminate", "{first}");
    assert_eq!(c.call("adopt", Some(&file)), first);
    assert_eq!(
        pair_count(&c, Some(OUTCOME_PROFILE))["counts"],
        json!([1, 0])
    );
    assert!(retained_roles(&c.dir.path().join("data")).is_empty());
}

/// #99. The reservation permit enters no lane. Each worker assignment is admitted on its
/// own, and only by the producer's fresh answer to that exact assignment.
#[cfg(target_os = "macos")]
#[test]
fn each_worker_assignment_needs_its_own_exact_admission() {
    const ADMISSION: &str = "coven.psyche.worker-admission.v1";
    let (digest_path, verifier_path) = installed_workers();
    let setup = |lanes: [Lane; 2]| {
        let mut c = Case::new();
        let enrollment = enroll(&c, ORIGINAL_KEY, digest_path, verifier_path);
        let packet = pair_packet(&c, enrollment);
        c.receipt["packet"] = packet.clone();
        let file = c.file("packet.json", &packet);
        c.lanes.set(lanes);
        (c, file)
    };

    // Admitted: one challenge per lane, each naming exactly the assignment it enters.
    let (c, file) = setup([Lane::Admit; 2]);
    assert_eq!(pair_count(&c, None)["workerAdmission"], ADMISSION);
    let first = c.call("adopt", Some(&file));
    assert_eq!(first["status"], "result_available", "{first}");
    let asked = c.asked.lock().unwrap().clone();
    let lanes = &first["result"]["workers"];
    let dependencies = [
        Value::Null,
        json!(format!("sha256:{}", digest_of(&lanes[0]))),
    ];
    assert_eq!(asked.len(), 2);
    for (index, role) in ["digest", "verifier"].into_iter().enumerate() {
        let nonce = asked[index]["nonce"].as_str().unwrap();
        assert!(nonce.len() == 64 && nonce.bytes().all(|b| b"0123456789abcdef".contains(&b)));
        assert_eq!(
            asked[index],
            json!({
                "status": "worker_admission_challenge",
                "nonce": nonce,
                "executionId": first["executionId"],
                "role": role,
                "assignmentDigest": lanes[index]["assignmentDigest"],
                "dependency": dependencies[index]
            })
        );
    }
    assert_ne!(asked[0]["nonce"], asked[1]["nonce"]);
    // Reopening the result asks the producer for nothing.
    assert_eq!(c.call("adopt", Some(&file)), first);
    assert!(c.asked.lock().unwrap().is_empty());
    assert_eq!(pair_count(&c, None)["counts"], json!([1, 1]));

    // Refused: a withheld answer, or any answer that is not this assignment's own.
    let mut cases = vec![([Lane::Admit, Lane::ReplayFirst], [1, 0])];
    for refusal in [
        Lane::Withhold,
        Lane::Expired,
        Lane::WrongNonce,
        Lane::OtherRole,
        Lane::OtherAssignment,
        Lane::OtherDependency,
        Lane::OtherExecution,
        Lane::ReservationPermit,
        Lane::ReservationDomain,
    ] {
        cases.push(([refusal, Lane::Admit], [0, 0]));
        cases.push(([Lane::Admit, refusal], [1, 0]));
    }
    for (answers, counts) in cases {
        let (c, file) = setup(answers);
        let name = format!("{answers:?}");
        let first = c.call("adopt", Some(&file));
        assert_eq!(first["status"], "indeterminate", "{name}: {first}");
        assert_eq!(first.as_object().unwrap().len(), 2, "{name}");
        // The refused lane was asked for once. No later lane was asked for at all.
        let asked = c.asked.lock().unwrap().len();
        assert_eq!(asked, if counts == [0, 0] { 1 } else { 2 }, "{name}");
        assert_eq!(pair_count(&c, None)["counts"], json!(counts), "{name}");
        let data = c.dir.path().join("data");
        if counts == [0, 0] {
            // The refused first lane left no claim behind.
            assert!(
                !data.join("automation-pair-host.sqlite3").exists(),
                "{name}"
            );
        } else {
            assert_eq!(retained_roles(&data), ["digest"], "{name}");
        }
        // A producer that would now admit is never asked again, with fresh admission
        // on or off. The refused lane stays unentered.
        c.lanes.set([Lane::Admit; 2]);
        for allow_fresh in [true, false] {
            let mut config: toml::Value =
                toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
            config["extensions"]["psyche.automation.v1"]
                .as_table_mut()
                .unwrap()
                .insert("allowFresh".to_owned(), toml::Value::Boolean(allow_fresh));
            fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
            assert_eq!(c.call("adopt", Some(&file)), first, "{name}");
            assert!(c.asked.lock().unwrap().is_empty(), "{name}");
            assert_eq!(c.call("lookup", Some(&file)), first, "{name}");
            assert_eq!(pair_count(&c, None)["counts"], json!(counts), "{name}");
        }
    }
}

/// Terminations committed by the host, read independently of the runtime.
#[cfg(target_os = "macos")]
fn terminated_roles(data: &Path) -> Vec<(String, String)> {
    let path = data.join("automation-pair-host.sqlite3");
    if !path.exists() {
        return Vec::new();
    }
    let db =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='terminations')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    if !exists {
        return Vec::new();
    }
    let mut statement = db
        .prepare("SELECT role,assignment FROM terminations ORDER BY role")
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// #99 row 15. A verified producer stop of the running worker terminates and reaps it,
/// commits one termination row and reports `worker_terminated` with exit code 4 on every
/// later read. Any stop that is not exactly this worker's leaves the attempt indeterminate
/// with no row. Nothing is retried or entered again.
#[cfg(target_os = "macos")]
#[test]
fn a_verified_stop_terminates_only_the_running_worker_it_names() {
    let (digest_path, verifier_path) = installed_workers();
    let fault = fault_worker();
    let setup = |hang_digest: bool, stops: [StopLine; 2]| {
        let mut c = Case::new();
        let enrollment = if hang_digest {
            enroll(&c, ORIGINAL_KEY, &fault, verifier_path)
        } else {
            enroll(&c, ORIGINAL_KEY, digest_path, &fault)
        };
        let mut packet = pair_packet(&c, enrollment);
        packet["request"]["text"] = json!("diagnostic fault:hang");
        packet_sign(&mut packet);
        c.receipt["packet"] = packet.clone();
        let file = c.file("packet.json", &packet);
        c.stops.set(stops);
        (c, file)
    };
    let reopen = |c: &Case, file: &Path, expected: &Value, counts: [u64; 2]| {
        for allow_fresh in [true, false] {
            let mut config: toml::Value =
                toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
            config["extensions"]["psyche.automation.v1"]
                .as_table_mut()
                .unwrap()
                .insert("allowFresh".to_owned(), toml::Value::Boolean(allow_fresh));
            fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
            assert_eq!(&c.call("adopt", Some(file)), expected);
            assert!(c.asked.lock().unwrap().is_empty());
            assert_eq!(&c.call("lookup", Some(file)), expected);
            assert_eq!(pair_count(c, None)["counts"], json!(counts));
        }
    };

    // The digest lane is stopped while it runs. The verifier is never admitted.
    let (c, file) = setup(true, [StopLine::Valid, StopLine::None]);
    let out = c.spawn("adopt", Some(&file)).wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(4));
    let first = report(out);
    let asked = c.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    assert_eq!(
        first,
        json!({
            "status": "worker_terminated",
            "executionId": asked[0]["executionId"],
            "role": "digest",
            "assignmentDigest": asked[0]["assignmentDigest"]
        })
    );
    let data = c.dir.path().join("data");
    assert_eq!(
        terminated_roles(&data),
        [(
            "digest".to_owned(),
            asked[0]["assignmentDigest"].as_str().unwrap().to_owned()
        )]
    );
    assert!(retained_roles(&data).is_empty());
    assert_eq!(pair_count(&c, None)["counts"], json!([1, 0]));
    reopen(&c, &file, &first, [1, 0]);

    // The verifier lane is stopped while it runs. The digest result stays retained.
    let (c, file) = setup(false, [StopLine::None, StopLine::Valid]);
    let first = c.call("adopt", Some(&file));
    let asked = c.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2);
    assert_eq!(
        first,
        json!({
            "status": "worker_terminated",
            "executionId": asked[1]["executionId"],
            "role": "verifier",
            "assignmentDigest": asked[1]["assignmentDigest"]
        })
    );
    let data = c.dir.path().join("data");
    assert_eq!(retained_roles(&data), ["digest"]);
    assert_eq!(terminated_roles(&data).len(), 1);
    reopen(&c, &file, &first, [1, 1]);

    // Not this worker's stop: the worker is killed as an unexpected exchange, the attempt
    // stays indeterminate and nothing is recorded as a termination.
    for line in [
        StopLine::AdmissionDomain,
        StopLine::AdmissionPermit,
        StopLine::OtherAssignment,
        StopLine::OtherRole,
        StopLine::OtherExecution,
        StopLine::WrongNonce,
        StopLine::Expired,
        StopLine::Garbage,
    ] {
        let (c, file) = setup(true, [line, StopLine::None]);
        let name = format!("{line:?}");
        let first = c.call("adopt", Some(&file));
        assert_eq!(first["status"], "indeterminate", "{name}: {first}");
        assert_eq!(first.as_object().unwrap().len(), 2, "{name}");
        let data = c.dir.path().join("data");
        assert!(terminated_roles(&data).is_empty(), "{name}");
        assert!(retained_roles(&data).is_empty(), "{name}");
        assert_eq!(pair_count(&c, None)["counts"], json!([1, 0]), "{name}");
        reopen(&c, &file, &first, [1, 0]);
    }

    // A producer that stops nothing leaves a hung worker to its deadline, unchanged.
    let (c, file) = setup(true, [StopLine::None, StopLine::None]);
    let first = c.call("adopt", Some(&file));
    assert_eq!(first["status"], "indeterminate", "{first}");
    assert!(terminated_roles(&c.dir.path().join("data")).is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn stop_queued_during_entry_commit_terminates_the_original_worker() {
    let (_, verifier) = installed_workers();
    let mut c = Case::new();
    let enrollment = enroll(&c, ORIGINAL_KEY, &fault_worker(), verifier);
    let mut packet = pair_packet(&c, enrollment);
    packet["request"]["text"] = json!("diagnostic fault:hang");
    packet_sign(&mut packet);
    c.receipt["packet"] = packet.clone();
    let file = c.file("packet.json", &packet);
    let gate = c.dir.path().join("gate");
    fs::create_dir(&gate).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&gate, fs::Permissions::from_mode(0o700)).unwrap();
    let mut config: Value = toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
    config["extensions"][ORIGINAL_KEY]["qualificationGate"] =
        json!({"directory": gate.canonicalize().unwrap(), "point": "digest-entered"});
    fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
    c.stops.set([StopLine::Valid, StopLine::None]);
    let child = c.spawn("adopt", Some(&file));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !gate.join("digest-entered.reached").exists() {
        assert!(Instant::now() < deadline, "entry checkpoint missing");
        thread::sleep(Duration::from_millis(5));
    }
    fs::write(gate.join("digest-entered.release"), b"").unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(4));
    assert_eq!(report(output)["status"], "worker_terminated");
    assert_eq!(pair_count(&c, None)["counts"], json!([1, 0]));
    assert_eq!(terminated_roles(&c.dir.path().join("data")).len(), 1);
    assert!(retained_roles(&c.dir.path().join("data")).is_empty());
    assert_eq!(c.call("lookup", Some(&file))["status"], "worker_terminated");
}

#[cfg(target_os = "macos")]
#[test]
fn a_changed_termination_assignment_cannot_reopen_as_stopped() {
    let (_, verifier) = installed_workers();
    let mut c = Case::new();
    let enrollment = enroll(&c, ORIGINAL_KEY, &fault_worker(), verifier);
    let mut packet = pair_packet(&c, enrollment);
    packet["request"]["text"] = json!("diagnostic fault:hang");
    packet_sign(&mut packet);
    c.receipt["packet"] = packet.clone();
    let file = c.file("packet.json", &packet);
    c.stops.set([StopLine::Valid, StopLine::None]);
    assert_eq!(c.call("adopt", Some(&file))["status"], "worker_terminated");
    let db =
        rusqlite::Connection::open(c.dir.path().join("data/automation-pair-host.sqlite3")).unwrap();
    db.execute(
        "UPDATE terminations SET assignment=?",
        [format!("sha256:{}", "0".repeat(64))],
    )
    .unwrap();
    drop(db);
    assert_eq!(
        c.call("lookup", Some(&file))["status"],
        "invalid_host_evidence"
    );
    assert_eq!(pair_count(&c, None)["counts"], json!([1, 0]));
}

#[cfg(target_os = "macos")]
#[test]
fn a_changed_verifier_termination_assignment_cannot_reopen_as_stopped() {
    let (digest, _) = installed_workers();
    let mut c = Case::new();
    let enrollment = enroll(&c, ORIGINAL_KEY, digest, &fault_worker());
    let mut packet = pair_packet(&c, enrollment);
    packet["request"]["text"] = json!("diagnostic fault:hang");
    packet_sign(&mut packet);
    c.receipt["packet"] = packet.clone();
    let file = c.file("packet.json", &packet);
    c.stops.set([StopLine::None, StopLine::Valid]);
    assert_eq!(c.call("adopt", Some(&file))["status"], "worker_terminated");
    let db =
        rusqlite::Connection::open(c.dir.path().join("data/automation-pair-host.sqlite3")).unwrap();
    db.execute(
        "UPDATE terminations SET assignment=? WHERE role='verifier'",
        [format!("sha256:{}", "0".repeat(64))],
    )
    .unwrap();
    drop(db);
    assert_eq!(
        c.call("lookup", Some(&file))["status"],
        "invalid_host_evidence"
    );
    assert_eq!(pair_count(&c, None)["counts"], json!([1, 1]));
}

#[cfg(target_os = "macos")]
#[test]
fn malformed_termination_exit_observation_cannot_reopen_as_stopped() {
    let (_, verifier) = installed_workers();
    let mut c = Case::new();
    let enrollment = enroll(&c, ORIGINAL_KEY, &fault_worker(), verifier);
    let mut packet = pair_packet(&c, enrollment);
    packet["request"]["text"] = json!("diagnostic fault:hang");
    packet_sign(&mut packet);
    c.receipt["packet"] = packet.clone();
    let file = c.file("packet.json", &packet);
    c.stops.set([StopLine::Valid, StopLine::None]);
    assert_eq!(c.call("adopt", Some(&file))["status"], "worker_terminated");
    let db =
        rusqlite::Connection::open(c.dir.path().join("data/automation-pair-host.sqlite3")).unwrap();
    db.execute("UPDATE terminations SET observation=?", [b"{}".as_slice()])
        .unwrap();
    drop(db);
    assert_eq!(
        c.call("lookup", Some(&file))["status"],
        "invalid_host_evidence"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_clean_worker_exit_is_not_proof_of_stop_termination() {
    let (_, verifier) = installed_workers();
    let mut c = Case::new();
    let enrollment = enroll(&c, ORIGINAL_KEY, &fault_worker(), verifier);
    let mut packet = pair_packet(&c, enrollment);
    packet["request"]["text"] = json!("diagnostic fault:hang");
    packet_sign(&mut packet);
    c.receipt["packet"] = packet.clone();
    let file = c.file("packet.json", &packet);
    c.stops.set([StopLine::Valid, StopLine::None]);
    assert_eq!(c.call("adopt", Some(&file))["status"], "worker_terminated");
    let db =
        rusqlite::Connection::open(c.dir.path().join("data/automation-pair-host.sqlite3")).unwrap();
    let original: Vec<u8> = db
        .query_row("SELECT observation FROM terminations", [], |row| row.get(0))
        .unwrap();
    let mut observation: Value = serde_json::from_slice(&original).unwrap();
    observation["exitCode"] = json!(0);
    observation["signal"] = Value::Null;
    db.execute(
        "UPDATE terminations SET observation=?",
        [canonical_bytes(&observation).unwrap()],
    )
    .unwrap();
    drop(db);
    assert_eq!(
        c.call("lookup", Some(&file))["status"],
        "invalid_host_evidence"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn malformed_worker_entry_cannot_reopen_as_stopped() {
    let (_, verifier) = installed_workers();
    let mut c = Case::new();
    let enrollment = enroll(&c, ORIGINAL_KEY, &fault_worker(), verifier);
    let mut packet = pair_packet(&c, enrollment);
    packet["request"]["text"] = json!("diagnostic fault:hang");
    packet_sign(&mut packet);
    c.receipt["packet"] = packet.clone();
    let file = c.file("packet.json", &packet);
    c.stops.set([StopLine::Valid, StopLine::None]);
    assert_eq!(c.call("adopt", Some(&file))["status"], "worker_terminated");
    let db =
        rusqlite::Connection::open(c.dir.path().join("data/automation-pair-host.sqlite3")).unwrap();
    db.execute("UPDATE entries SET observation=?", [b"{}".as_slice()])
        .unwrap();
    drop(db);
    assert_eq!(
        c.call("lookup", Some(&file))["status"],
        "invalid_host_evidence"
    );
}
