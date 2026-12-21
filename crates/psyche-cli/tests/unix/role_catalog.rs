//! Role-catalog v1 enrollment, binding, recovery and admission tests.
use super::*;

pub(super) const ROLE_PROFILE: &str = "coven.psyche.role-catalog.v1";
#[cfg(target_os = "macos")]
pub(super) const ROLE_KEY: &str = "psyche.automation.role-catalog.v1";
pub(super) const CATALOG_V1: &str =
    "sha256:82a3236df417fa7dfa109838c7af48ceebe76aaa0528361a09f32b40e637e19e";
/// Pin of the admitted pair for enrollments `test:digest` and `test:verifier`. Executable
/// digests are not part of an admitted set, so it holds for any worker build.
#[cfg(target_os = "macos")]
const ADMITTED: &str = "sha256:d61525bc21a87ff2f0508f8da64516935e35c0c5c34436bd392ec97c610a15b8";

/// A catalog v1 enrollment of one digest and one verifier worker.
fn role_enrollment(digest: &str, verifier: &str) -> Value {
    json!({"catalogDigest": CATALOG_V1, "workers": [
        {"role": "digest", "id": "test:digest", "executableDigest": digest, "familiarRestriction": "unrestricted"},
        {"role": "verifier", "id": "test:verifier", "executableDigest": verifier, "familiarRestriction": "unrestricted"}
    ]})
}

/// A signed `coven.psyche.role-catalog.v1` packet for catalog v1 (#127, M4b).
fn role_catalog_packet(case: &Case, enrollment: &Value) -> Value {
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
        "profile": ROLE_PROFILE, "runtime": "psyche", "operation": "sha256-then-verify",
        "maxTextBytes": 4096, "catalogDigest": CATALOG_V1,
        "workers": [
            {"role": "digest", "enrollment": lane("digest"),
             "capabilities": ["analysis.read"],
             "scopes": [{"kind": "filesystem", "root": "project", "path": "psyche-input.txt",
                         "access": "read", "recursive": false}]},
            {"role": "verifier", "enrollment": lane("verifier"),
             "capabilities": [], "scopes": []}
        ]
    });
    let mut packet = case.receipt["packet"].clone();
    let text = packet["request"]["text"].clone();
    packet["request"] = json!({"profile": ROLE_PROFILE, "operation": "sha256-then-verify",
        "text": text, "catalogDigest": CATALOG_V1});
    packet["invocation"]["profile"] = json!(ROLE_PROFILE);
    packet["invocation"]["workerEnrollment"] = enrollment.clone();
    let runtime = &mut packet["executionBinding"]["runtime"];
    runtime["descriptorVersion"] = json!("role-catalog.1");
    runtime["descriptorDigest"]["value"] = json!(digest_of(&descriptor));
    packet_sign(&mut packet);
    packet
}

#[test]
fn an_unenrolled_host_refuses_a_role_catalog_packet_before_any_storage() {
    let c = Case::new();
    let executable = |n: char| format!("sha256:{}", n.to_string().repeat(64));
    let packet = role_catalog_packet(&c, &role_enrollment(&executable('a'), &executable('b')));
    let p = c.file("packet.json", &packet);
    assert_eq!(c.call("adopt", Some(&p))["status"], "trust_unavailable");
    assert_eq!(c.call("lookup", Some(&p))["status"], "not_found");
    assert_eq!(
        pair_count(&c, Some(ROLE_PROFILE))["status"],
        "trust_unavailable"
    );
    assert!(!c.dir.path().join("data").exists());
}

/// Catalog v1's digest and verifier lanes, enrolled under the role-catalog key only.
#[cfg(target_os = "macos")]
pub(super) fn configured_role_catalog(c: &Case) -> (Value, Value, Value) {
    let digest_path = Path::new(assert_cmd::cargo::cargo_bin!("psyche-digest-worker"));
    let verifier_path = Path::new(assert_cmd::cargo::cargo_bin!("psyche-verifier-worker"));
    let of = |path: &Path| format!("sha256:{}", digest(&fs::read(path).unwrap()));
    let enrollment = role_enrollment(&of(digest_path), &of(verifier_path));
    let mut conf: Value = toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
    conf["extensions"][ROLE_KEY] = json!({"enrollment": enrollment,
        "digestExecutable": digest_path, "verifierExecutable": verifier_path});
    let packet = role_catalog_packet(c, &enrollment);
    (conf, enrollment, packet)
}

/// Every committed role binding: execution, catalog pin and admitted-set pin.
#[cfg(target_os = "macos")]
pub(super) fn role_bindings(data: &Path) -> Vec<(String, String, String)> {
    let db = rusqlite::Connection::open(data.join("automation-role-host.sqlite3")).unwrap();
    let mut rows = db
        .prepare("SELECT execution,catalog,digest FROM assignments ORDER BY execution")
        .unwrap();
    rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[cfg(target_os = "macos")]
#[test]
fn an_enrolled_role_catalog_binds_its_admitted_set_and_runs_both_lanes() {
    let mut c = Case::new();
    let (conf, enrollment, packet) = configured_role_catalog(&c);
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    c.receipt["packet"] = packet.clone();
    let p = c.file("role.json", &packet);
    let advertised = pair_count(&c, Some(ROLE_PROFILE));
    assert_eq!(advertised["status"], "observed", "{advertised}");
    assert_eq!(advertised["profile"], ROLE_PROFILE);
    assert_eq!(advertised["workerEnrollment"], enrollment);
    assert_eq!(advertised["supportedCatalogs"], json!([CATALOG_V1]));
    assert_eq!(advertised["counts"], json!([0, 0]));
    // The role-catalog key enrolls neither two-lane profile.
    assert_eq!(pair_count(&c, None)["status"], "trust_unavailable");

    let first = c.call("adopt", Some(&p));
    assert_eq!(first["status"], "result_available", "{first}");
    let result = &first["result"];
    assert_eq!(
        result["profile"],
        "psyche.automation.role-catalog-result.v1"
    );
    assert_eq!(result["catalogDigest"], CATALOG_V1);
    assert_eq!(result["admittedDigest"], ADMITTED);
    assert_eq!(result["workers"][0]["role"], "digest");
    assert_eq!(result["workers"][1]["role"], "verifier");
    let data = c.dir.path().join("data");
    let execution = first["executionId"].as_str().unwrap().to_owned();
    let bound = vec![(execution, CATALOG_V1.to_owned(), ADMITTED.to_owned())];
    assert_eq!(role_bindings(&data), bound);
    assert_eq!(pair_count(&c, Some(ROLE_PROFILE))["counts"], json!([1, 1]));

    // Readmission and lookup reopen the original execution and binding. No lane reruns.
    assert_eq!(c.call("adopt", Some(&p)), first);
    assert_eq!(c.call("lookup", Some(&p)), first);
    assert_eq!(pair_count(&c, Some(ROLE_PROFILE))["counts"], json!([1, 1]));
    assert_eq!(
        c.events(&p, &json!({}))["status"],
        "unsupported_event_profile"
    );
    let receipt = c.file("receipt.json", &c.settle(result));
    let verified = c.call("verify", Some(&receipt));
    assert_eq!(verified["status"], "verified", "{verified}");
    assert_eq!(verified["result"], *result);
    assert_eq!(c.call("lookup", Some(&p))["status"], "verified");
    assert_eq!(role_bindings(&data), bound);
}

#[cfg(target_os = "macos")]
#[test]
fn role_catalog_recovery_reads_only_the_original_binding() {
    let mut c = Case::new();
    let (mut conf, _, packet) = configured_role_catalog(&c);
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    c.receipt["packet"] = packet.clone();
    let p = c.file("role.json", &packet);
    let first = c.call("adopt", Some(&p));
    assert_eq!(first["status"], "result_available", "{first}");
    let terminal = c.file("receipt.json", &c.settle(&first["result"]));
    let home = c.dir.path().join("data");
    let role_db = "automation-role-host.sqlite3";

    // Worker evidence without its binding is not a result, and recovery never recreates it.
    let restored = c.dir.path().join("restore");
    psyche_store::prepare_data_dir(&restored).unwrap();
    for name in ["automation.sqlite3", "automation-pair-host.sqlite3"] {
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
            .replace("test:verifier", "test:other-verifier");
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

    // The original binding restores the original result and receipt.
    fs::remove_file(restored.join(role_db)).unwrap();
    database_snapshot(&home.join(role_db), &restored.join(role_db));
    assert_eq!(c.call("adopt", Some(&p)), first);
    assert_eq!(c.call("verify", Some(&terminal))["status"], "verified");
    assert_eq!(c.call("lookup", Some(&p))["status"], "verified");
}

#[cfg(target_os = "macos")]
#[test]
fn an_incomplete_role_catalog_lane_keeps_its_binding_and_never_reenters() {
    let (digest_path, _) = installed_workers();
    let fault = fault_worker();
    let mut c = Case::new();
    let of = |path: &Path| format!("sha256:{}", digest(&fs::read(path).unwrap()));
    let enrollment = role_enrollment(&of(digest_path), &of(&fault));
    let mut conf: Value = toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
    conf["extensions"][ROLE_KEY] = json!({"enrollment": enrollment,
        "digestExecutable": digest_path, "verifierExecutable": fault});
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    let mut packet = role_catalog_packet(&c, &enrollment);
    packet["request"]["text"] = json!("diagnostic fault:exit-nonzero");
    packet_sign(&mut packet);
    c.receipt["packet"] = packet.clone();
    let file = c.file("packet.json", &packet);
    let first = c.call("adopt", Some(&file));
    assert_eq!(first["status"], "indeterminate", "{first}");
    let data = c.dir.path().join("data");
    let execution = first["executionId"].as_str().unwrap().to_owned();
    let bound = vec![(execution, CATALOG_V1.to_owned(), ADMITTED.to_owned())];
    assert_eq!(role_bindings(&data), bound);
    assert_eq!(retained_roles(&data), ["digest"]);
    // Replay and lookup reopen the same unresolved attempt under its original binding.
    assert_eq!(c.call("adopt", Some(&file)), first);
    assert_eq!(c.call("lookup", Some(&file)), first);
    assert_eq!(pair_count(&c, Some(ROLE_PROFILE))["counts"], json!([1, 1]));
    assert_eq!(retained_roles(&data), ["digest"]);
    assert_eq!(role_bindings(&data), bound);
}

#[cfg(target_os = "macos")]
#[test]
fn a_role_catalog_enrollment_the_owner_did_not_configure_is_refused() {
    let c = Case::new();
    let (conf, enrollment, packet) = configured_role_catalog(&c);
    let p = c.file("role.json", &packet);
    let data = c.dir.path().join("data");
    let refused = |mutate: &dyn Fn(&mut Value)| {
        let mut changed = conf.clone();
        mutate(&mut changed["extensions"][ROLE_KEY]);
        fs::write(&c.config, toml::to_string(&changed).unwrap()).unwrap();
        assert_eq!(c.call("adopt", Some(&p))["status"], "trust_unavailable");
        assert!(!data.join("automation-role-host.sqlite3").exists());
        assert!(!data.join("automation-pair-host.sqlite3").exists());
    };
    // Another enrollment, restriction or executable than the signed one.
    refused(&|k| k["enrollment"]["workers"][1]["id"] = json!("test:other-verifier"));
    refused(&|k| k["enrollment"]["workers"][0]["familiarRestriction"] = json!("restricted"));
    refused(&|k| {
        k["verifierExecutable"] = k["digestExecutable"].clone();
    });
    // An owner enrollment outside catalog v1's two lanes is no enrollment at all.
    let broken: [&dyn Fn(&mut Value); 4] = [
        &|e| e["catalogDigest"] = json!(format!("sha256:{}", "c".repeat(64))),
        &|e| {
            e["workers"].as_array_mut().unwrap().pop();
        },
        &|e| e["workers"][1]["role"] = json!("digest"),
        &|e| {
            let mut third = e["workers"][1].clone();
            third["id"] = json!("test:reader");
            third["role"] = json!("reader");
            e["workers"].as_array_mut().unwrap().push(third);
        },
    ];
    for mutate in broken {
        let mut changed = conf.clone();
        mutate(&mut changed["extensions"][ROLE_KEY]["enrollment"]);
        fs::write(&c.config, toml::to_string(&changed).unwrap()).unwrap();
        assert_eq!(
            pair_count(&c, Some(ROLE_PROFILE))["status"],
            "trust_unavailable"
        );
    }
    // A two-lane packet for the same workers is not admitted by the role-catalog key.
    fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
    let (_, pair) = configured_pair(&c);
    let pair = c.file("pair.json", &pair);
    assert_eq!(c.call("adopt", Some(&pair))["status"], "trust_unavailable");
    assert_eq!(enrollment["catalogDigest"], CATALOG_V1);
}

/// #99. A role-catalog lane runs through the same executor and needs the same admission.
#[cfg(target_os = "macos")]
#[test]
fn a_role_catalog_lane_needs_its_own_admission_under_the_original_binding() {
    for (answers, counts) in [
        ([Lane::Withhold, Lane::Admit], [0, 0]),
        ([Lane::Admit, Lane::Withhold], [1, 0]),
    ] {
        let mut c = Case::new();
        let (conf, _, packet) = configured_role_catalog(&c);
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        c.receipt["packet"] = packet.clone();
        let p = c.file("role.json", &packet);
        let advertised = pair_count(&c, Some(ROLE_PROFILE));
        assert_eq!(
            advertised["workerAdmission"],
            "coven.psyche.worker-admission.v1"
        );
        c.lanes.set(answers);
        let first = c.call("adopt", Some(&p));
        assert_eq!(first["status"], "indeterminate", "{answers:?}: {first}");
        let asked = c.asked.lock().unwrap().clone();
        assert_eq!(asked.len(), if counts == [0, 0] { 1 } else { 2 });
        assert_eq!(asked[0]["role"], "digest");
        assert_eq!(asked[0]["executionId"], first["executionId"]);
        let data = c.dir.path().join("data");
        let bound = role_bindings(&data);
        assert_eq!(bound.len(), 1);
        assert_eq!(pair_count(&c, Some(ROLE_PROFILE))["counts"], json!(counts));
        // The binding stays, and the withheld lane is never asked for or entered again.
        c.lanes.set([Lane::Admit; 2]);
        assert_eq!(c.call("adopt", Some(&p)), first);
        assert!(c.asked.lock().unwrap().is_empty());
        assert_eq!(c.call("lookup", Some(&p)), first);
        assert_eq!(pair_count(&c, Some(ROLE_PROFILE))["counts"], json!(counts));
        assert_eq!(role_bindings(&data), bound);
    }
}
