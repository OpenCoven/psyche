//! Protected continuation, approval consumption and signed closure tests.
use super::*;

#[cfg(target_os = "macos")]
#[test]
fn signed_no_effect_closure_is_exclusive_and_bound_to_the_parent_receipt() {
    for mode in ["withdrawn", "expired", "issued", "race"] {
        let mut c = Case::new();
        let (mut config, packet) = configured_pair(&c);
        config["extensions"]["psyche.automation.protected-close.v1"] = json!({"enabled":true});
        fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
        c.receipt["packet"] = packet.clone();
        let packet_file = c.file("pair.json", &packet);
        let pair = c.call("adopt", Some(&packet_file));
        assert_eq!(pair["status"], "result_available");
        let i = &packet["invocation"];
        let now = OffsetDateTime::now_utc();
        let lifetime = if mode == "expired" { 2 } else { 90 };
        let deadline = now + time::Duration::seconds(lifetime);
        let mut pending = json!({"profile":"coven.psyche.protected-step.v2","producerInstance":i["producerInstance"],"invocationId":i["invocationKey"],"attemptId":i["attemptId"],"graphId":pair["executionId"],"laneId":pair["result"]["workers"][1]["assignmentDigest"],"stepId":"test:close","operation":"record-fixture-marker","scopeDigest":"ab".repeat(32),"requestDigest":"cd".repeat(32),"approvalRef":"test:request","decisionRef":null,"phase":"pending","issuedAt":timestamp(now),"expiresAt":timestamp(deadline),"authentication":i["authentication"],"integrity":i["integrity"]});
        let v2 = "opencoven:coven-psyche-protected-step:v2";
        seal(&mut pending, v2);
        let request = c.file("pending.json", &pending);
        assert_eq!(
            c.call("protected-step", Some(&request))["status"],
            "pending"
        );
        let mut bind = pending.clone();
        for key in ["decisionRef", "phase", "issuedAt", "expiresAt"] {
            bind.as_object_mut().unwrap().remove(key);
        }
        bind["pendingDigest"] = json!(format!("sha256:{}", digest_of(&pending)));
        let mut reserve = bind.clone();
        reserve["profile"] = json!("coven.psyche.protected-issuance.v1");
        reserve["reservedAt"] = json!(timestamp(now));
        seal(&mut reserve, "opencoven:coven-psyche-protected-issuance:v1");
        let reservation = c.file("reserve.json", &reserve);
        let mut closure = bind;
        closure["profile"] = json!("coven.psyche.protected-close.v1");
        closure["outcome"] = json!(if mode == "expired" {
            "expired"
        } else {
            "withdrawn"
        });
        closure["closedAt"] = json!(timestamp(now));
        let domain = "opencoven:coven-psyche-protected-close:v1";
        seal(&mut closure, domain);
        if mode == "expired" {
            let early = c.file("too-early.json", &closure);
            assert_eq!(
                c.call("protected-close", Some(&early))["status"],
                "grant_expired"
            );
            if let Ok(wait) = (deadline - OffsetDateTime::now_utc()).try_into() {
                thread::sleep(wait);
            }
            closure["closedAt"] = json!(timestamp(OffsetDateTime::now_utc()));
            seal(&mut closure, domain);
        }
        let close = c.file("close.json", &closure);
        let mut approved = pending.clone();
        approved["phase"] = json!("approved");
        approved["decisionRef"] = json!("owner:signed-once");
        seal(&mut approved, v2);
        let approval = c.file("approval.json", &approved);
        if mode != "expired" {
            assert_eq!(
                c.call("protected-step", Some(&approval))["status"],
                "correlation_conflict"
            );
        }
        if mode == "race" {
            let reserve_child = c.spawn("protected-reserve-approval", Some(&reservation));
            let close_child = c.spawn("protected-close", Some(&close));
            let reserved = report(reserve_child.wait_with_output().unwrap());
            let closed = report(close_child.wait_with_output().unwrap());
            assert!(matches!(
                (reserved["status"].as_str(), closed["status"].as_str()),
                (Some("reserved"), Some("correlation_conflict"))
                    | (Some("correlation_conflict"), Some("closed"))
            ));
            assert_eq!(c.call("protected-count", None)["count"], 0);
            continue;
        }
        if mode == "issued" {
            assert_eq!(
                c.call("protected-reserve-approval", Some(&reservation))["status"],
                "reserved"
            );
            assert_eq!(
                c.call("protected-lookup", Some(&request))["status"],
                "reserved"
            );
            assert_eq!(
                c.call("protected-close", Some(&close))["status"],
                "correlation_conflict"
            );
            let premature = c.file("ordinary.json", &c.settle(&pair["result"]));
            assert_eq!(
                c.call("verify", Some(&premature))["status"],
                "correlation_conflict"
            );
            assert_eq!(
                c.call("protected-step", Some(&approval))["status"],
                "applied"
            );
            assert_eq!(
                c.call("protected-step", Some(&approval))["status"],
                "approval_already_consumed"
            );
            assert_eq!(c.call("protected-count", None)["count"], 1);
            continue;
        }
        config["extensions"]["psyche.automation.v1"]["allowFresh"] = json!(false);
        fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
        let home = c.dir.path().join("data");
        let stale = c.dir.path().join("pre-closure.sqlite3");
        database_snapshot(&home.join("automation-protected-step.sqlite3"), &stale);
        let closed = c.call("protected-close", Some(&close));
        assert_eq!(closed["status"], "closed", "{closed}");
        assert_eq!(closed["outcome"], mode);
        assert_eq!(closed, c.call("protected-close", Some(&close)));
        assert_eq!(closed, c.call("protected-lookup", Some(&request)));
        let mut conflicting = closure.clone();
        conflicting["pendingDigest"] = json!(format!("sha256:{}", "00".repeat(32)));
        seal(&mut conflicting, domain);
        let other = c.file("conflicting.json", &conflicting);
        assert_eq!(
            c.call("protected-close", Some(&other))["status"],
            "correlation_conflict"
        );
        let closure_digest = format!("sha256:{}", digest_of(&closure));
        assert_eq!(closed["closureDigest"], closure_digest);
        let persisted = c.call("lookup", Some(&packet_file));
        assert_eq!(persisted["closureDigest"], closure_digest);
        assert_eq!(persisted["result"], pair["result"]);
        let mut receipt = c.settle(&pair["result"]);
        let bare = c.file("bare.json", &receipt);
        assert_eq!(
            c.call("verify", Some(&bare))["status"],
            "correlation_conflict"
        );
        let mut ext = json!({"profile":"coven.psyche.protected-close-receipt.v1","producerInstance":i["producerInstance"],
            "receiptId":receipt["baseReceipt"]["receiptId"],"receiptDigest":format!("sha256:{}",digest_of(&receipt)),
            "closureDigest":closure_digest,"authentication":i["authentication"],"integrity":i["integrity"]});
        seal(
            &mut ext,
            "opencoven:coven-psyche-protected-close-receipt:v1",
        );
        receipt["protectedClosure"] = ext;
        let terminal = c.file("terminal.json", &receipt);
        let verified = c.call("verify", Some(&terminal));
        assert_eq!(verified["status"], "verified", "{verified}");
        assert_eq!(verified["result"], pair["result"]);
        assert_eq!(
            c.call("verify", Some(&bare))["status"],
            "correlation_conflict"
        );
        assert_eq!(c.call("protected-close", Some(&close)), closed);
        assert_eq!(c.call("pair-host-count", None)["counts"], json!([1, 1]));
        assert_eq!(c.call("protected-count", None)["count"], 0);
        let restored = c.dir.path().join("restore");
        psyche_store::prepare_data_dir(&restored).unwrap();
        for name in ["automation.sqlite3", "automation-pair-host.sqlite3"] {
            database_snapshot(&home.join(name), &restored.join(name));
        }
        config["data_dir"] = json!(restored);
        fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(
            c.call("verify", Some(&terminal))["status"],
            "storage_unavailable"
        );
        assert_eq!(
            c.call("protected-close", Some(&close))["status"],
            "storage_unavailable"
        );
        let adjunct = restored.join("automation-protected-step.sqlite3");
        fs::copy(&stale, &adjunct).unwrap();
        assert_eq!(
            c.call("lookup", Some(&packet_file))["status"],
            "storage_unavailable"
        );
        assert_eq!(
            c.call("protected-close", Some(&close))["status"],
            "storage_unavailable"
        );
        fs::remove_file(&adjunct).unwrap();
        database_snapshot(&home.join("automation-protected-step.sqlite3"), &adjunct);
        assert_eq!(c.call("verify", Some(&terminal))["status"], "verified");
        assert_eq!(c.call("protected-close", Some(&close)), closed);
        assert_eq!(c.call("pair-host-count", None)["counts"], json!([1, 1]));
        assert_eq!(c.call("protected-count", None)["count"], 0);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn protected_continuation_recovers_its_original_lane_and_consumes_once() {
    let mut c = Case::new();
    let (mut conf, packet) = configured_pair(&c);
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    c.receipt["packet"] = packet.clone();
    let packet_file = c.file("original.json", &packet);
    let damaged_dir = c.dir.path().join("damaged");
    psyche_store::prepare_data_dir(&damaged_dir).unwrap();
    let damaged = damaged_dir.join("automation-protected-step.sqlite3");
    fs::write(&damaged, b"unavailable protected state").unwrap();
    let mut damaged_config = conf.clone();
    damaged_config["data_dir"] = json!(damaged_dir);
    fs::write(&c.config, toml::to_string(&damaged_config).unwrap()).unwrap();
    assert_eq!(
        c.call("adopt", Some(&packet_file))["status"],
        "storage_unavailable"
    );
    assert_eq!(c.call("pair-host-count", None)["counts"], json!([0, 0]));
    fs::remove_file(damaged).unwrap();
    assert_eq!(
        c.call("adopt", Some(&packet_file))["status"],
        "indeterminate"
    );
    assert_eq!(c.call("pair-host-count", None)["counts"], json!([0, 0]));
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    let pair = c.call("adopt", Some(&packet_file));
    assert_eq!(pair["status"], "result_available", "{pair}");
    let parent_path = c.dir.path().join("data/automation.sqlite3");
    let parent_version = || {
        rusqlite::Connection::open(&parent_path)
            .unwrap()
            .pragma_query_value::<u32, _>(None, "user_version", |r| r.get(0))
            .unwrap()
    };
    assert_eq!(parent_version(), 1);
    let receipt = c.file("settle.json", &c.settle(&pair["result"]));
    let i = &packet["invocation"];
    let now = OffsetDateTime::now_utc();
    let mut pending = json!({"profile":"coven.psyche.protected-step.v1","producerInstance":i["producerInstance"],"invocationId":i["invocationKey"],"attemptId":i["attemptId"],"graphId":pair["executionId"],"laneId":pair["result"]["workers"][1]["assignmentDigest"],"stepId":"test:marker","operation":"record-fixture-marker","scopeDigest":"ab".repeat(32),"requestDigest":"cd".repeat(32),"approvalRef":"test:request","decisionRef":null,"phase":"pending","issuedAt":timestamp(now),"expiresAt":timestamp(now+time::Duration::minutes(2)),"authentication":i["authentication"],"integrity":i["integrity"]});
    let domain = "opencoven:coven-psyche-protected-step:v1";
    seal(&mut pending, domain);
    let p = c.file("pending.json", &pending);
    assert_eq!(c.call("protected-step", Some(&p))["status"], "pending");
    assert_eq!(c.call("protected-count", None)["count"], 0);
    assert_eq!(
        c.call("verify", Some(&receipt))["status"],
        "correlation_conflict"
    );
    assert_eq!(parent_version(), 2);
    let protected_name = "automation-protected-step.sqlite3";
    let home = c.dir.path().join("data");
    let pending_snapshot = c.dir.path().join("pending-snapshot.sqlite3");
    database_snapshot(&home.join(protected_name), &pending_snapshot);
    let commitment = format!("sha256:{}", digest_of(&pending));
    assert_eq!(
        c.call("lookup", Some(&packet_file))["protectedStepDigest"],
        commitment
    );
    let mut approved = pending.clone();
    approved["phase"] = json!("approved");
    approved["decisionRef"] = json!("owner:allow-one");
    seal(&mut approved, domain);
    for (field, value) in [
        ("graphId", "other-graph"),
        ("laneId", "other-assignment"),
        ("attemptId", "other-attempt"),
        ("scopeDigest", &"11".repeat(32)),
        ("stepId", "other-step"),
        ("approvalRef", "other-request"),
    ] {
        let mut changed = approved.clone();
        changed[field] = json!(value);
        seal(&mut changed, domain);
        let file = c.file("changed.json", &changed);
        assert!(matches!(
            c.call("protected-step", Some(&file))["status"].as_str(),
            Some("correlation_conflict" | "not_found")
        ));
    }
    let approval = c.file("approved.json", &approved);
    let first = c.spawn("protected-step", Some(&approval));
    let second = c.spawn("protected-step", Some(&approval));
    let mut results = [first, second].map(|child| {
        report(child.wait_with_output().unwrap())["status"]
            .as_str()
            .unwrap()
            .to_owned()
    });
    results.sort();
    assert_eq!(results, ["applied", "approval_already_consumed"]);
    assert_eq!(c.call("protected-count", None)["count"], 1);
    assert_eq!(
        c.call("protected-lookup", Some(&p))["decisionRef"],
        "owner:allow-one"
    );
    assert_eq!(
        c.call("protected-step", Some(&approval))["status"],
        "approval_already_consumed"
    );
    assert_eq!(
        c.call("verify", Some(&receipt))["status"],
        "correlation_conflict"
    );
    // A positive parent approval fence with a pre-consumption adjunct can never reopen
    // as eligible, including after offline restoration before aggregate settlement.
    let restored = c.dir.path().join("restored");
    psyche_store::prepare_data_dir(&restored).unwrap();
    for name in ["automation.sqlite3", "automation-pair-host.sqlite3"] {
        database_snapshot(&home.join(name), &restored.join(name));
    }
    fs::copy(&pending_snapshot, restored.join(protected_name)).unwrap();
    let mut recovery = conf.clone();
    recovery["data_dir"] = json!(restored);
    fs::write(&c.config, toml::to_string(&recovery).unwrap()).unwrap();
    assert_eq!(
        c.call("protected-step", Some(&approval))["status"],
        "storage_unavailable"
    );
    assert_eq!(c.call("protected-count", None)["count"], 0);
    // Hold a live writer between its parent and adjunct commits using the same split
    // snapshot. Both a duplicate writer and a parent reader must wait for its outcome.
    let writer = fs::File::open(&restored).unwrap();
    writer.lock().unwrap();
    let mut duplicate = c.spawn("protected-step", Some(&approval));
    let mut reader = c.spawn("lookup", Some(&packet_file));
    thread::sleep(Duration::from_millis(200));
    assert!(duplicate.child.try_wait().unwrap().is_none());
    assert!(reader.child.try_wait().unwrap().is_none());
    let committed = restored.join("committed.sqlite3");
    database_snapshot(&home.join(protected_name), &committed);
    fs::rename(committed, restored.join(protected_name)).unwrap();
    drop(writer);
    assert_eq!(
        report(duplicate.wait_with_output().unwrap())["status"],
        "approval_already_consumed"
    );
    assert_eq!(
        report(reader.wait_with_output().unwrap())["protectedStepDigest"],
        commitment
    );
    assert_eq!(c.call("protected-count", None)["count"], 1);
    fs::copy(&pending_snapshot, restored.join(protected_name)).unwrap();
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    let receipt = c.file("approved-terminal.json", &c.settle(&pair["result"]));
    assert_eq!(c.call("verify", Some(&receipt))["status"], "verified");
    let parent_db = rusqlite::Connection::open(&parent_path).unwrap();
    let commitments = parent_db
        .prepare("SELECT digest FROM protected_commitments WHERE execution=? ORDER BY phase")
        .unwrap()
        .query_map([pair["executionId"].as_str().unwrap()], |r| {
            r.get::<_, String>(0)
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    let terminal: Value = serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
    assert_eq!(
        commitments,
        [
            commitment.clone(),
            format!("sha256:{}", digest_of(&approved)),
            format!("sha256:{}", digest_of(&terminal))
        ]
    );
    drop(parent_db);
    conf["extensions"]["psyche.automation.protected-step.v1"]["enabled"] = json!(false);
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    assert_eq!(c.call("protected-lookup", Some(&p))["status"], "applied");
    assert_eq!(c.call("protected-count", None)["count"], 1);
    assert_eq!(
        c.call("protected-step", Some(&p))["status"],
        "admissions_disabled"
    );
    // Cold restore with a missing or older adjunct refuses the stored terminal even
    // though both authenticated workers and the original aggregate receipt are intact.
    fs::remove_file(restored.join("automation.sqlite3")).unwrap();
    database_snapshot(
        &home.join("automation.sqlite3"),
        &restored.join("automation.sqlite3"),
    );
    recovery["extensions"]["psyche.automation.protected-step.v1"]["enabled"] = json!(false);
    fs::write(&c.config, toml::to_string(&recovery).unwrap()).unwrap();
    assert_eq!(
        c.call("lookup", Some(&packet_file))["status"],
        "storage_unavailable"
    );
    assert_eq!(
        c.call("verify", Some(&receipt))["status"],
        "storage_unavailable"
    );
    fs::remove_file(restored.join(protected_name)).unwrap();
    assert_eq!(
        c.call("lookup", Some(&packet_file))["status"],
        "storage_unavailable"
    );
    assert_eq!(
        c.call("verify", Some(&receipt))["status"],
        "storage_unavailable"
    );
    assert!(!restored.join(protected_name).exists());
    database_snapshot(&home.join(protected_name), &restored.join(protected_name));
    assert_eq!(
        c.call("lookup", Some(&packet_file))["protectedStepDigest"],
        commitment
    );
    assert_eq!(c.call("verify", Some(&receipt))["status"], "verified");
    assert_eq!(c.call("protected-count", None)["count"], 1);
}
