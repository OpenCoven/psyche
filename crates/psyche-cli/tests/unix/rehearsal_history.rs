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

fn trial(register: bool) {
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
