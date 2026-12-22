//! Working-role (catalog v2) implementer and reviewer lane tests.
#[cfg(target_os = "macos")]
use super::role_catalog::{
    CATALOG_V1, ROLE_KEY, ROLE_PROFILE, configured_role_catalog, role_bindings,
};
use super::*;

const REVIEW_PROFILE: &str = "coven.psyche.role-catalog.v2";
const CATALOG_V2: &str = "sha256:d4a8dc99c987a9fddbc267b1682d3b20c1b0cc0d65b15e877329d89b12acedf1";

/// A catalog v2 enrollment of one implementer and one reviewer worker.
fn review_enrollment(implementer: &str, reviewer: &str) -> Value {
    json!({"catalogDigest": CATALOG_V2, "workers": [
        {"role": "implementer", "id": "test:implementer", "executableDigest": implementer, "familiarRestriction": "unrestricted"},
        {"role": "reviewer", "id": "test:reviewer", "executableDigest": reviewer, "familiarRestriction": "unrestricted"}
    ]})
}

/// A signed `coven.psyche.role-catalog.v2` packet for catalog v2 (#157).
fn review_packet(case: &Case, enrollment: &Value, text: &str) -> Value {
    let lane = |role: &str| {
        let worker = enrollment["workers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["role"] == role)
            .unwrap();
        json!({"id": worker["id"], "executableDigest": worker["executableDigest"]})
    };
    let descriptor = json!({
        "profile": REVIEW_PROFILE, "runtime": "psyche", "operation": "propose-then-review",
        "maxTextBytes": 4096, "catalogDigest": CATALOG_V2,
        "workers": [
            {"role": "implementer", "enrollment": lane("implementer"),
             "capabilities": ["analysis.read"],
             "scopes": [{"kind": "filesystem", "root": "project", "path": "psyche-input.txt",
                         "access": "read", "recursive": false}]},
            {"role": "reviewer", "enrollment": lane("reviewer"),
             "capabilities": [], "scopes": []}
        ]
    });
    let mut packet = case.receipt["packet"].clone();
    packet["request"] = json!({"profile": REVIEW_PROFILE, "operation": "propose-then-review",
        "text": text, "catalogDigest": CATALOG_V2});
    packet["invocation"]["profile"] = json!(REVIEW_PROFILE);
    packet["invocation"]["workerEnrollment"] = enrollment.clone();
    let runtime = &mut packet["executionBinding"]["runtime"];
    runtime["descriptorVersion"] = json!("role-catalog.2");
    runtime["descriptorDigest"]["value"] = json!(digest_of(&descriptor));
    packet_sign(&mut packet);
    packet
}

#[test]
fn an_unenrolled_host_refuses_a_working_role_packet_before_any_storage() {
    let c = Case::new();
    let executable = |n: char| format!("sha256:{}", n.to_string().repeat(64));
    let enrollment = review_enrollment(&executable('a'), &executable('b'));
    let packet = review_packet(&c, &enrollment, "public proposal");
    let p = c.file("packet.json", &packet);
    // The packet verifies, so this is the host's refusal and not a decode failure.
    assert_eq!(c.call("adopt", Some(&p))["status"], "trust_unavailable");
    assert_eq!(c.call("lookup", Some(&p))["status"], "not_found");
    assert_eq!(
        pair_count(&c, Some(REVIEW_PROFILE))["status"],
        "trust_unavailable"
    );
    // A self-review is refused as a grant denial before the host is consulted.
    let mut own = review_enrollment(&executable('a'), &executable('a'));
    own["workers"][1]["id"] = json!("test:implementer");
    let p = c.file("self.json", &review_packet(&c, &own, "public proposal"));
    assert_eq!(c.call("adopt", Some(&p))["status"], "grant_denied");
    assert!(!c.dir.path().join("data").exists());
}

#[cfg(target_os = "macos")]
const REVIEW_KEY: &str = "psyche.automation.role-catalog.v2";
/// Pin of the admitted pair for enrollments `test:implementer` and `test:reviewer`.
/// Executable digests are not part of an admitted set, so it holds for any worker build.
#[cfg(target_os = "macos")]
const REVIEW_ADMITTED: &str =
    "sha256:d3eec52fbd9aeb64052d7bd92083c5ded224a9f2addce9ad761de808a4d12e3b";
#[cfg(target_os = "macos")]
const LANE_DB: &str = "automation-lane-host.sqlite3";

#[cfg(target_os = "macos")]
fn review_workers() -> (&'static Path, &'static Path) {
    (
        Path::new(assert_cmd::cargo::cargo_bin!("psyche-implementer-worker")),
        Path::new(assert_cmd::cargo::cargo_bin!("psyche-reviewer-worker")),
    )
}

/// The diagnostic reviewer. Built as an example, like the diagnostic two-lane worker.
#[cfg(target_os = "macos")]
fn fault_reviewer() -> PathBuf {
    let path = fault_worker().with_file_name("psyche-fault-reviewer");
    assert!(
        path.is_file(),
        "build the diagnostic reviewer first: cargo build --locked -p psyche-cli --example psyche-fault-reviewer"
    );
    path
}

/// Enrolls the installed implementer and the given reviewer under the working-roles key
/// only, and signs a packet for that enrollment.
#[cfg(target_os = "macos")]
fn configured_review(c: &Case, reviewer: &Path, text: &str) -> (Value, Value, Value) {
    let (implementer, _) = review_workers();
    let of = |path: &Path| format!("sha256:{}", digest(&fs::read(path).unwrap()));
    let enrollment = review_enrollment(&of(implementer), &of(reviewer));
    let mut conf: Value = toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
    conf["extensions"][REVIEW_KEY] = json!({"enrollment": enrollment,
        "implementerExecutable": implementer, "reviewerExecutable": reviewer});
    let packet = review_packet(c, &enrollment, text);
    (conf, enrollment, packet)
}

/// Every lane claim, read independently of the runtime: role, worker, and whether its
/// entry and its result are retained.
#[cfg(target_os = "macos")]
fn lane_rows(data: &Path) -> Vec<(String, String, bool, bool)> {
    let db = rusqlite::Connection::open_with_flags(
        data.join(LANE_DB),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let mut rows = db
        .prepare(
            "SELECT c.role, c.worker,
                    EXISTS(SELECT 1 FROM entries e WHERE e.execution=c.execution AND e.role=c.role),
                    EXISTS(SELECT 1 FROM results r WHERE r.execution=c.execution AND r.role=c.role)
             FROM claims c ORDER BY c.role",
        )
        .unwrap();
    rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[cfg(target_os = "macos")]
fn rejected_outcome() -> Value {
    json!({
        "disposition": "failed",
        "partialFailures": [
            {"step": "reviewer", "reason": "review_rejected", "recovered": false}
        ],
        "recoveryDisposition": "not_required"
    })
}

/// #157. An implementer result settles only with a reviewer approval from a different
/// enrollment, and recovery reopens the original assignment.
#[cfg(target_os = "macos")]
#[test]
fn an_implementer_result_settles_only_with_the_reviewers_approval() {
    let mut c = Case::new();
    let (_, reviewer) = review_workers();
    let text = "public proposal";
    let (conf, enrollment, packet) = configured_review(&c, reviewer, text);
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    c.receipt["packet"] = packet.clone();
    let p = c.file("review.json", &packet);
    let counts = |c: &Case| pair_count(c, Some(REVIEW_PROFILE))["counts"].clone();
    let advertised = pair_count(&c, Some(REVIEW_PROFILE));
    assert_eq!(advertised["status"], "observed", "{advertised}");
    assert_eq!(advertised["profile"], REVIEW_PROFILE);
    assert_eq!(advertised["workerEnrollment"], enrollment);
    assert_eq!(advertised["supportedCatalogs"], json!([CATALOG_V2]));
    assert_eq!(advertised["counts"], json!([0, 0]));
    // The working-roles key enrolls no other profile.
    assert_eq!(pair_count(&c, None)["status"], "trust_unavailable");
    assert_eq!(
        pair_count(&c, Some(ROLE_PROFILE))["status"],
        "trust_unavailable"
    );

    let first = c.call("adopt", Some(&p));
    assert_eq!(first["status"], "result_available", "{first}");
    let result = &first["result"];
    let proposal = text_digest(text);
    let lanes = result["workers"].as_array().unwrap();
    assert_eq!(
        result["profile"],
        "psyche.automation.role-catalog-result.v2"
    );
    assert_eq!(result["outcome"], "succeeded");
    assert_eq!(result["outputDigest"], proposal);
    assert_eq!(result["catalogDigest"], CATALOG_V2);
    assert_eq!(result["admittedDigest"], REVIEW_ADMITTED);
    assert!(result.get("failedDependency").is_none());
    assert_eq!(
        lanes[0],
        json!({"profile": "psyche.automation.review-outcome.v1", "outcome": "succeeded",
               "role": "implementer", "assignmentDigest": lanes[0]["assignmentDigest"],
               "outputDigest": proposal, "entryDigest": lanes[0]["entryDigest"]})
    );
    assert_eq!(
        lanes[1],
        json!({"profile": "psyche.automation.review-outcome.v1", "outcome": "succeeded",
               "role": "reviewer", "assignmentDigest": lanes[1]["assignmentDigest"],
               "outputDigest": proposal, "predecessorDigest": proposal,
               "entryDigest": lanes[1]["entryDigest"]})
    );
    assert_ne!(lanes[0]["assignmentDigest"], lanes[1]["assignmentDigest"]);
    assert_ne!(lanes[0]["entryDigest"], lanes[1]["entryDigest"]);

    // Each lane was admitted on its own, and the reviewer's admission names the
    // retained proposal frame it depends on.
    let asked = c.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0]["role"], "implementer");
    assert_eq!(asked[0]["assignmentDigest"], lanes[0]["assignmentDigest"]);
    assert_eq!(asked[0]["dependency"], Value::Null);
    assert_eq!(asked[1]["role"], "reviewer");
    assert_eq!(asked[1]["assignmentDigest"], lanes[1]["assignmentDigest"]);
    assert_eq!(
        asked[1]["dependency"],
        json!(format!("sha256:{}", digest_of(&lanes[0])))
    );

    // The two lanes are different enrollments, held in the lane ledger and nowhere else.
    let data = c.dir.path().join("data");
    let execution = first["executionId"].as_str().unwrap().to_owned();
    let bound = vec![(execution, CATALOG_V2.to_owned(), REVIEW_ADMITTED.to_owned())];
    assert_eq!(role_bindings(&data), bound);
    assert_eq!(
        lane_rows(&data),
        [
            (
                "implementer".to_owned(),
                "test:implementer".to_owned(),
                true,
                true
            ),
            (
                "reviewer".to_owned(),
                "test:reviewer".to_owned(),
                true,
                true
            )
        ]
    );
    assert!(!data.join("automation-pair-host.sqlite3").exists());
    assert_eq!(counts(&c), json!([1, 1]));

    // Readmission and lookup reopen the original assignment. No lane reruns or is asked for.
    assert_eq!(c.call("adopt", Some(&p)), first);
    assert!(c.asked.lock().unwrap().is_empty());
    assert_eq!(c.call("lookup", Some(&p)), first);
    assert_eq!(counts(&c), json!([1, 1]));
    assert_eq!(
        c.events(&p, &json!({}))["status"],
        "unsupported_event_profile"
    );

    // A rejection receipt cannot settle an approval, and neither can a changed aggregate.
    let refused = c.file(
        "rejected.json",
        &c.settle_with(result, Some(&rejected_outcome())),
    );
    assert_eq!(
        c.call("verify", Some(&refused))["status"],
        "correlation_conflict"
    );
    let mut alone = result.clone();
    alone["workers"].as_array_mut().unwrap().pop();
    let mut doubled = result.clone();
    doubled["workers"][1] = doubled["workers"][0].clone();
    for (name, changed) in [("alone", alone), ("doubled", doubled)] {
        let refused = c.file(name, &c.settle(&changed));
        assert_eq!(
            c.call("verify", Some(&refused))["status"],
            "correlation_conflict",
            "{name}"
        );
    }
    assert_eq!(c.call("lookup", Some(&p)), first);

    let receipt = c.file("receipt.json", &c.settle(result));
    let verified = c.call("verify", Some(&receipt));
    assert_eq!(verified["status"], "verified", "{verified}");
    assert_eq!(verified["result"], *result);

    // Restart with fresh admission disabled reopens the same result and receipt.
    let mut restarted = conf.clone();
    restarted["extensions"]["psyche.automation.v1"]["allowFresh"] = json!(false);
    fs::write(&c.config, toml::to_string(&restarted).unwrap()).unwrap();
    let reopened = c.call("lookup", Some(&p));
    assert_eq!(reopened["status"], "verified");
    assert_eq!(reopened["result"], *result);
    assert_eq!(c.call("adopt", Some(&p)), reopened);
    assert_eq!(role_bindings(&data), bound);
    assert_eq!(counts(&c), json!([1, 1]));

    // Rollback: without the enrollment the original execution still reopens, and
    // nothing fresh is admitted.
    let mut removed = conf.clone();
    removed["extensions"]
        .as_object_mut()
        .unwrap()
        .remove(REVIEW_KEY);
    fs::write(&c.config, toml::to_string(&removed).unwrap()).unwrap();
    assert_eq!(c.call("lookup", Some(&p))["status"], "verified");
    // A host without the key has its own store and admits nothing fresh.
    let other = Case::new();
    let fresh = other.file("fresh.json", &review_packet(&other, &enrollment, text));
    assert_eq!(
        other.call("adopt", Some(&fresh))["status"],
        "trust_unavailable"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_rejected_proposal_fails_the_aggregate_and_settles_only_as_review_rejected() {
    let mut c = Case::new();
    let (_, reviewer) = review_workers();
    let (conf, _, packet) = configured_review(&c, reviewer, "");
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    c.receipt["packet"] = packet.clone();
    let p = c.file("review.json", &packet);
    let first = c.call("adopt", Some(&p));
    assert_eq!(first["status"], "result_available", "{first}");
    let result = &first["result"];
    let proposal = text_digest("");
    let lanes = result["workers"].as_array().unwrap();
    assert_eq!(result["outcome"], "failed");
    assert_eq!(result["outputDigest"], proposal);
    // The implementer's proposal is retained beside the rejection.
    assert_eq!(lanes[0]["outcome"], "succeeded");
    assert_eq!(lanes[0]["outputDigest"], proposal);
    assert_eq!(
        lanes[1],
        json!({"profile": "psyche.automation.review-outcome.v1", "outcome": "failed",
               "role": "reviewer", "assignmentDigest": lanes[1]["assignmentDigest"],
               "predecessorDigest": proposal, "entryDigest": lanes[1]["entryDigest"],
               "failure": {"code": "review_rejected", "proposalDigest": proposal}})
    );
    assert_eq!(
        result["failedDependency"],
        json!({"role": "reviewer", "assignmentDigest": lanes[1]["assignmentDigest"]})
    );
    let data = c.dir.path().join("data");
    assert_eq!(
        lane_rows(&data),
        [
            (
                "implementer".to_owned(),
                "test:implementer".to_owned(),
                true,
                true
            ),
            (
                "reviewer".to_owned(),
                "test:reviewer".to_owned(),
                true,
                true
            )
        ]
    );
    assert_eq!(c.call("adopt", Some(&p)), first);
    assert_eq!(c.call("lookup", Some(&p)), first);

    // Only the exact rejection outcome settles it.
    let mut classed = rejected_outcome();
    classed["failureClass"] = json!("runtime_error");
    let mut other_step = rejected_outcome();
    other_step["partialFailures"][0]["step"] = json!("implementer");
    let mut other_reason = rejected_outcome();
    other_reason["partialFailures"][0]["reason"] = json!("expectation_mismatch");
    let mut recovered = rejected_outcome();
    recovered["partialFailures"][0]["recovered"] = json!(true);
    for (name, outcome) in [
        ("succeeded", json!({"disposition": "succeeded"})),
        ("bare", json!({"disposition": "failed"})),
        ("class", classed),
        ("step", other_step),
        ("reason", other_reason),
        ("recovered", recovered),
    ] {
        let refused = c.file(name, &c.settle_with(result, Some(&outcome)));
        assert_eq!(
            c.call("verify", Some(&refused))["status"],
            "correlation_conflict",
            "{name}"
        );
    }
    // A promoted aggregate is not this packet's result.
    let mut promoted = result.clone();
    promoted["outcome"] = json!("succeeded");
    promoted.as_object_mut().unwrap().remove("failedDependency");
    let refused = c.file("promoted.json", &c.settle(&promoted));
    assert_eq!(
        c.call("verify", Some(&refused))["status"],
        "correlation_conflict"
    );
    assert_eq!(c.call("lookup", Some(&p)), first);

    let receipt = c.file(
        "rejected.json",
        &c.settle_with(result, Some(&rejected_outcome())),
    );
    let verified = c.call("verify", Some(&receipt));
    assert_eq!(verified["status"], "verified", "{verified}");
    assert_eq!(&verified["result"], result);
    assert_eq!(c.call("lookup", Some(&p))["status"], "verified");
}

/// A reviewer's claim alone never approves or rejects. Whatever it reports that the
/// signed input does not imply leaves the proposal unsettled, on the original assignment.
#[cfg(target_os = "macos")]
#[test]
fn a_forged_or_missing_review_never_settles_an_implementer_result() {
    let fault = fault_reviewer();
    for mode in [
        // The diagnostic reviewer approves the empty proposal.
        "",
        "forged-rejection",
        "other-proposal",
        "crossed",
        "self-approval",
        "exit-nonzero",
        "silent",
    ] {
        let mut c = Case::new();
        let text = if mode.is_empty() {
            String::new()
        } else {
            format!("diagnostic fault:{mode}")
        };
        let (conf, _, packet) = configured_review(&c, &fault, &text);
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        c.receipt["packet"] = packet.clone();
        let p = c.file("review.json", &packet);
        let first = c.call("adopt", Some(&p));
        assert_eq!(first["status"], "indeterminate", "{mode}: {first}");
        assert_eq!(first.as_object().unwrap().len(), 2, "{mode}");
        let data = c.dir.path().join("data");
        // The proposal is retained. The reviewer entered once and retained nothing.
        let rows = [
            (
                "implementer".to_owned(),
                "test:implementer".to_owned(),
                true,
                true,
            ),
            (
                "reviewer".to_owned(),
                "test:reviewer".to_owned(),
                true,
                false,
            ),
        ];
        assert_eq!(lane_rows(&data), rows, "{mode}");
        let counts = |c: &Case| pair_count(c, Some(REVIEW_PROFILE))["counts"].clone();
        assert_eq!(counts(&c), json!([1, 1]), "{mode}");

        // No receipt settles the retained proposal on its own.
        let proposal = text_digest(&text);
        let i = &packet["invocation"];
        let alone = json!({"profile": "psyche.automation.role-catalog-result.v2",
            "producerInstance": i["producerInstance"], "invocationKey": i["invocationKey"],
            "attemptId": i["attemptId"], "requestDigest": i["requestDigest"],
            "executionId": first["executionId"], "outputDigest": proposal,
            "outcome": "succeeded"});
        let receipt = c.file("alone.json", &c.settle(&alone));
        assert_ne!(
            c.call("verify", Some(&receipt))["status"],
            "verified",
            "{mode}"
        );

        // Replay and lookup reopen the same unresolved assignment. The reviewer is
        // never asked for or entered again, with fresh admission on or off.
        for allow_fresh in [true, false] {
            let mut config = conf.clone();
            config["extensions"]["psyche.automation.v1"]["allowFresh"] = json!(allow_fresh);
            fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
            assert_eq!(c.call("adopt", Some(&p)), first, "{mode}");
            assert!(c.asked.lock().unwrap().is_empty(), "{mode}");
            assert_eq!(c.call("lookup", Some(&p)), first, "{mode}");
            assert_eq!(counts(&c), json!([1, 1]), "{mode}");
            assert_eq!(lane_rows(&data), rows, "{mode}");
        }
    }
}

/// A lane the producer does not admit is never claimed or entered, and a withheld
/// review leaves the proposal unsettled.
#[cfg(target_os = "macos")]
#[test]
fn each_working_lane_needs_its_own_admission() {
    let (_, reviewer) = review_workers();
    for (answers, expected) in [
        ([Lane::Withhold, Lane::Admit], [0, 0]),
        ([Lane::Admit, Lane::Withhold], [1, 0]),
        ([Lane::Admit, Lane::ReplayFirst], [1, 0]),
        ([Lane::Admit, Lane::OtherRole], [1, 0]),
        ([Lane::Admit, Lane::OtherDependency], [1, 0]),
    ] {
        let name = format!("{answers:?}");
        let mut c = Case::new();
        let (conf, _, packet) = configured_review(&c, reviewer, "public proposal");
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        c.receipt["packet"] = packet.clone();
        let p = c.file("review.json", &packet);
        c.lanes.set(answers);
        let first = c.call("adopt", Some(&p));
        assert_eq!(first["status"], "indeterminate", "{name}: {first}");
        let view = inspect_review(
            &c,
            &p,
            first["executionId"].as_str().unwrap(),
            &text_digest("public proposal"),
            4,
        );
        assert_eq!(view["status"], "indeterminate");
        assert_eq!(view.get("proposalDigest").is_some(), expected == [1, 0]);
        if expected == [1, 0] {
            assert_eq!(view["proposalDigest"], text_digest("public proposal"));
            assert!(view["implementerAssignment"].is_string());
        }
        for field in ["reviewerAssignment", "reviewOutcome", "receiptId"] {
            assert!(view.get(field).is_none());
        }
        let counts = |c: &Case| pair_count(c, Some(REVIEW_PROFILE))["counts"].clone();
        assert_eq!(counts(&c), json!(expected), "{name}");
        let data = c.dir.path().join("data");
        if expected == [0, 0] {
            assert!(!data.join(LANE_DB).exists(), "{name}");
        } else {
            assert_eq!(
                lane_rows(&data),
                [(
                    "implementer".to_owned(),
                    "test:implementer".to_owned(),
                    true,
                    true
                )],
                "{name}"
            );
        }
        // A producer that would now admit is never asked again.
        c.lanes.set([Lane::Admit; 2]);
        assert_eq!(c.call("adopt", Some(&p)), first, "{name}");
        assert!(c.asked.lock().unwrap().is_empty(), "{name}");
        assert_eq!(counts(&c), json!(expected), "{name}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_self_review_an_unknown_role_and_a_widened_grant_enter_no_lane() {
    let c = Case::new();
    let (implementer, reviewer) = review_workers();
    let (conf, enrollment, packet) = configured_review(&c, reviewer, "public proposal");
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    let data = c.dir.path().join("data");
    let refused = |name: &str, packet: &Value, status: &str| {
        let p = c.file(name, packet);
        assert_eq!(c.call("adopt", Some(&p))["status"], status, "{name}");
        assert_eq!(c.call("lookup", Some(&p))["status"], status, "{name}");
        assert!(!data.join(LANE_DB).exists(), "{name}");
        assert!(
            !data.join("automation-role-host.sqlite3").exists(),
            "{name}"
        );
        assert!(!data.join("automation.sqlite3").exists(), "{name}");
    };
    // Self-review: the implementer's enrollment signed into both roles.
    let mut own = enrollment.clone();
    own["workers"][1]["id"] = own["workers"][0]["id"].clone();
    own["workers"][1]["executableDigest"] = own["workers"][0]["executableDigest"].clone();
    refused(
        "self",
        &review_packet(&c, &own, "public proposal"),
        "grant_denied",
    );
    // Unknown roles, catalog v1's included.
    for role in ["approver", "verifier"] {
        let mut unknown = enrollment.clone();
        unknown["workers"][1]["role"] = json!(role);
        let mut signed = packet.clone();
        signed["invocation"]["workerEnrollment"] = unknown;
        packet_sign(&mut signed);
        refused(role, &signed, "grant_denied");
    }
    // A widened grant: the binding commits a descriptor that lets the reviewer read.
    let mut wide = packet.clone();
    let lane = |index: usize| {
        let worker = &enrollment["workers"][index];
        json!({"id": worker["id"], "executableDigest": worker["executableDigest"]})
    };
    let read = json!([{"kind": "filesystem", "root": "project", "path": "psyche-input.txt",
        "access": "read", "recursive": false}]);
    let descriptor = json!({
        "profile": REVIEW_PROFILE, "runtime": "psyche", "operation": "propose-then-review",
        "maxTextBytes": 4096, "catalogDigest": CATALOG_V2,
        "workers": [
            {"role": "implementer", "enrollment": lane(0),
             "capabilities": ["analysis.read"], "scopes": read},
            {"role": "reviewer", "enrollment": lane(1),
             "capabilities": ["analysis.read"], "scopes": read}
        ]
    });
    wide["executionBinding"]["runtime"]["descriptorDigest"]["value"] =
        json!(digest_of(&descriptor));
    packet_sign(&mut wide);
    refused("wide-descriptor", &wide, "grant_denied");
    let mut granted = packet.clone();
    let more = json!(["analysis.read", "artifact.write"]);
    granted["executionBinding"]["capabilities"]["requested"] = more.clone();
    granted["executionBinding"]["capabilities"]["granted"] = more;
    packet_sign(&mut granted);
    refused("wide-binding", &granted, "grant_denied");
    // Catalog v1 under this profile.
    let mut other = packet.clone();
    other["request"]["catalogDigest"] = json!(CATALOG_V1);
    other["invocation"]["workerEnrollment"]["catalogDigest"] = json!(CATALOG_V1);
    packet_sign(&mut other);
    refused("catalog-v1", &other, "grant_denied");

    // An enrollment the owner did not configure is refused before any lane.
    let p = c.file("signed.json", &packet);
    let unconfigured = |mutate: &dyn Fn(&mut Value)| {
        let mut changed = conf.clone();
        mutate(&mut changed["extensions"][REVIEW_KEY]);
        fs::write(&c.config, toml::to_string(&changed).unwrap()).unwrap();
        assert_eq!(c.call("adopt", Some(&p))["status"], "trust_unavailable");
        assert!(!data.join(LANE_DB).exists());
        assert!(!data.join("automation-role-host.sqlite3").exists());
    };
    unconfigured(&|k| k["enrollment"]["workers"][1]["id"] = json!("test:other-reviewer"));
    unconfigured(&|k| k["enrollment"]["workers"][0]["familiarRestriction"] = json!("restricted"));
    unconfigured(&|k| k["reviewerExecutable"] = k["implementerExecutable"].clone());
    // An owner enrollment outside catalog v2's two lanes is no enrollment at all. One
    // executable in both lanes is a self-review the owner cannot configure.
    let implementer_pin = format!("sha256:{}", digest(&fs::read(implementer).unwrap()));
    let broken: [&dyn Fn(&mut Value); 9] = [
        // A widened grant: no worker carries its own grant, and no enrollment adds one.
        &|e| e["workers"][1]["capabilities"] = json!(["analysis.read"]),
        &|e| e["workers"][0]["grant"] = json!({"capabilities": ["artifact.write"]}),
        &|e| e["grant"] = json!(["analysis.read"]),
        &|e| e["catalogDigest"] = json!(CATALOG_V1),
        &|e| {
            e["workers"].as_array_mut().unwrap().pop();
        },
        &|e| e["workers"][1]["role"] = json!("implementer"),
        &|e| e["workers"][1]["id"] = json!("test:implementer"),
        &|e| e["workers"][1]["executableDigest"] = json!(implementer_pin),
        &|e| {
            let mut third = e["workers"][1].clone();
            third["id"] = json!("test:second-reviewer");
            e["workers"].as_array_mut().unwrap().push(third);
        },
    ];
    for mutate in broken {
        let mut changed = conf.clone();
        mutate(&mut changed["extensions"][REVIEW_KEY]["enrollment"]);
        fs::write(&c.config, toml::to_string(&changed).unwrap()).unwrap();
        assert_eq!(
            pair_count(&c, Some(REVIEW_PROFILE))["status"],
            "trust_unavailable"
        );
        assert_eq!(c.call("adopt", Some(&p))["status"], "trust_unavailable");
        assert!(!data.join(LANE_DB).exists());
    }
    // Neither role-catalog key admits the other profile's packet.
    let mut v1 = conf.clone();
    let (v1_conf, _, v1_packet) = configured_role_catalog(&c);
    v1["extensions"][ROLE_KEY] = v1_conf["extensions"][ROLE_KEY].clone();
    v1["extensions"].as_object_mut().unwrap().remove(REVIEW_KEY);
    fs::write(&c.config, toml::to_string(&v1).unwrap()).unwrap();
    assert_eq!(c.call("adopt", Some(&p))["status"], "trust_unavailable");
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    let v1_file = c.file("v1.json", &v1_packet);
    assert_eq!(
        c.call("adopt", Some(&v1_file))["status"],
        "trust_unavailable"
    );
    assert!(!data.join(LANE_DB).exists());
}

#[cfg(target_os = "macos")]
#[test]
fn working_role_recovery_reads_only_the_original_binding_and_lanes() {
    let mut c = Case::new();
    let (_, reviewer) = review_workers();
    let (mut conf, _, packet) = configured_review(&c, reviewer, "public proposal");
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    c.receipt["packet"] = packet.clone();
    let p = c.file("review.json", &packet);
    let first = c.call("adopt", Some(&p));
    assert_eq!(first["status"], "result_available", "{first}");
    let terminal = c.file("receipt.json", &c.settle(&first["result"]));
    let home = c.dir.path().join("data");
    let role_db = "automation-role-host.sqlite3";

    // Lane evidence without its binding is not a result, and recovery never recreates it.
    let restored = c.dir.path().join("restore");
    psyche_store::prepare_data_dir(&restored).unwrap();
    for name in ["automation.sqlite3", LANE_DB] {
        database_snapshot(&home.join(name), &restored.join(name));
    }
    conf["data_dir"] = json!(restored);
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    for cmd in ["adopt", "lookup"] {
        assert_eq!(
            c.call(cmd, Some(&p))["status"],
            "storage_unavailable",
            "{cmd}"
        );
    }
    assert_eq!(
        c.call("verify", Some(&terminal))["status"],
        "storage_unavailable"
    );
    assert!(!restored.join(role_db).exists());

    // Another admitted set bound to the original execution is a conflict, never a rebind.
    database_snapshot(&home.join(role_db), &restored.join(role_db));
    {
        let db = rusqlite::Connection::open(restored.join(role_db)).unwrap();
        let admitted: Vec<u8> = db
            .query_row("SELECT admitted FROM assignments", [], |r| r.get(0))
            .unwrap();
        let other = String::from_utf8(admitted)
            .unwrap()
            .replace("test:reviewer", "test:other-reviewer");
        db.execute(
            "UPDATE assignments SET admitted=?, digest=?",
            rusqlite::params![
                other.as_bytes(),
                format!("sha256:{}", digest(other.as_bytes()))
            ],
        )
        .unwrap();
    }
    for cmd in ["adopt", "lookup"] {
        assert_eq!(
            c.call(cmd, Some(&p))["status"],
            "correlation_conflict",
            "{cmd}"
        );
    }
    assert_eq!(
        c.call("verify", Some(&terminal))["status"],
        "correlation_conflict"
    );

    // The binding without its lane evidence is an unresolved execution, never a result.
    fs::remove_file(restored.join(role_db)).unwrap();
    database_snapshot(&home.join(role_db), &restored.join(role_db));
    let lanes = restored.join(LANE_DB);
    let held = c.dir.path().join("held-lanes.sqlite3");
    fs::rename(&lanes, &held).unwrap();
    let unresolved = c.call("adopt", Some(&p));
    assert_eq!(unresolved["status"], "indeterminate", "{unresolved}");
    assert_eq!(unresolved["executionId"], first["executionId"]);
    assert!(c.asked.lock().unwrap().is_empty());
    assert!(!lanes.exists());

    // The original binding and lanes restore the original result and receipt.
    fs::rename(&held, &lanes).unwrap();
    assert_eq!(c.call("adopt", Some(&p)), first);
    assert_eq!(c.call("verify", Some(&terminal))["status"], "verified");
    assert_eq!(c.call("lookup", Some(&p))["status"], "verified");
}

#[cfg(target_os = "macos")]
fn inspect_review(c: &Case, packet: &Path, execution: &str, proposal: &str, code: i32) -> Value {
    let output = Command::new(assert_cmd::cargo::cargo_bin!("psyche"))
        .arg("--config")
        .arg(&c.config)
        .args(["automation", "review-inspect", "--packet"])
        .arg(packet)
        .args(["--execution-id", execution, "--proposal-digest", proposal])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[cfg(target_os = "macos")]
#[test]
fn review_inspection_requires_the_original_execution_and_proposal() {
    for text in ["wrong but nonempty repair", ""] {
        let mut c = Case::new();
        let (_, reviewer) = review_workers();
        let (mut config, _, packet) = configured_review(&c, reviewer, text);
        fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
        c.receipt["packet"] = packet.clone();
        let path = c.file("packet.json", &packet);
        let proposal = text_digest(text);
        assert_eq!(
            inspect_review(&c, &path, "missing", &proposal, 5)["status"],
            "not_found"
        );
        let first = c.call("adopt", Some(&path));
        let id = first["executionId"].as_str().unwrap();
        let pending = inspect_review(&c, &path, id, &proposal, 0);
        assert_eq!(pending["status"], "result_available");
        assert!(pending.get("receiptId").is_none());
        assert_eq!(pending["attemptId"], packet["invocation"]["attemptId"]);
        assert_eq!(pending["executionId"], id);
        assert_eq!(pending["proposalDigest"], proposal);
        assert_eq!(
            pending["reviewOutcome"],
            if text.is_empty() {
                "failed"
            } else {
                "succeeded"
            }
        );
        assert_eq!(
            pending["reviewerAssignment"],
            first["result"]["workers"][1]["assignmentDigest"]
        );
        assert!(!pending.to_string().contains("wrong but nonempty"));
        let rejection = text.is_empty().then(rejected_outcome);
        let receipt = c.file(
            "receipt.json",
            &c.settle_with(&first["result"], rejection.as_ref()),
        );
        let verified = c.call("verify", Some(&receipt));
        assert_eq!(verified["status"], "verified", "{verified}");
        config["extensions"]["psyche.automation.v1"]["allowFresh"] = json!(false);
        fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
        let settled = inspect_review(&c, &path, id, &proposal, 0);
        assert_eq!(settled["status"], "verified");
        assert_eq!(settled["reviewOutcome"], pending["reviewOutcome"]);
        assert_eq!(settled["receiptId"], verified["receiptId"]);
        for (execution, digest) in [
            ("different", proposal.clone()),
            (id, text_digest("revision")),
        ] {
            assert_eq!(
                inspect_review(&c, &path, execution, &digest, 5),
                json!({"status":"correlation_conflict"})
            );
        }
        assert_eq!(inspect_review(&c, &path, id, &proposal, 0), settled);
        assert_eq!(
            pair_count(&c, Some(REVIEW_PROFILE))["counts"],
            json!([1, 1])
        );
    }
}
