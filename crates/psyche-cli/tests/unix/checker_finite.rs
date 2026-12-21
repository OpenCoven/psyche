//! Finite agreement, checker evidence, restoration and rehearsal comparison tests.
use super::*;

#[cfg(target_os = "macos")]
#[test]
fn rehearsal_requires_distinct_owner_bound_checks_and_preserved_inputs() {
    use psyche_core::digest::Sha256Digest;
    use psyche_runtime::finite::{Control, Snapshot};
    use psyche_runtime::rehearsal::{Attempt, Conditions, Measurements, Verdict, compare};

    let hash = Sha256Digest::from_raw_bytes;
    let input = r#"{"version":1,"name":"field-notes","account":{"required":true}}"#;
    let original = input.as_bytes();
    let expected = r#"{"mode":"local","name":"field-notes","version":2}"#;
    let check = installed_check(expected, None);
    let transform = |strategy: &str| {
        let body = json!({"profile":"psyche.rehearsal.read-only.v1","scenario":"startup",
            "strategy":strategy,"attempt":hash(strategy.as_bytes()),"input":input,"inputDigest":hash(original)});
        let output =
            assert_cmd::Command::new(assert_cmd::cargo::cargo_bin!("psyche-rehearsal-worker"))
                .env_clear()
                .write_stdin(format!("{body}\n"))
                .assert()
                .success();
        let out: Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
        assert_eq!(out["attempt"], body["attempt"]);
        out["artifact"].as_str().unwrap().to_owned()
    };
    let first = transform("direct");
    let second = transform("staged");
    let proposed = expected.as_bytes();
    let (agreement, a, ra, _) = check(11, &first, None);
    let (_, b, rb, _) = check(12, &second, None);
    let (_, invalid, bad, _) = check(13, input, None);
    let conditions = Conditions {
        original: hash(original),
        inputs: hash(b"snapshot"),
        runtime: hash(b"disposable-read-only-v1"),
        policy: hash(b"staging-only"),
        elapsed_limit_ms: 1000,
        memory_limit_bytes: 65536,
    };
    let snapshot = Snapshot {
        revision: agreement.key(),
        now: OffsetDateTime::now_utc(),
        control: Control::Active,
        checks: 2,
        repairs: 0,
    };
    // Supervisor measurements below are controlled inputs. The worker
    // outputs and the two signed checker settlements are independent.
    let measured = Measurements {
        elapsed_ms: 80,
        peak_bytes: 4096,
        interrupted: hash(b"partial"),
        recovered: hash(proposed),
        recovery_receipt: hash(b"interruption-a"),
    };
    let mut direct = Attempt {
        retained: None,
        conditions: &conditions,
        implementation: hash(b"direct"),
        measurement: measured.clone(),
        history: &a,
        registration: &ra,
        current: Some(&ra.scope),
        bytes: first.as_bytes(),
    };
    let mut staged = Attempt {
        bytes: second.as_bytes(),
        implementation: hash(b"staged"),
        measurement: Measurements {
            interrupted: hash(original),
            recovery_receipt: hash(b"interruption-b"),
            ..measured
        },
        history: &b,
        registration: &rb,
        current: Some(&rb.scope),
        ..direct.clone()
    };
    direct.retained = Some(direct.fingerprint().unwrap());
    assert!(compare(&agreement, &snapshot, [&direct, &staged]).is_err());
    staged.retained = Some(staged.fingerprint().unwrap());
    // A proposal borrows the retained bytes, so temporary attempt
    // wrappers can go away before the caller inspects the comparison.
    let report = compare(&agreement, &snapshot, [&direct.clone(), &staged]).unwrap();
    assert_eq!(
        report.verdicts(),
        [Verdict::OriginalChanged, Verdict::Passed]
    );
    let selected = report.proposal().unwrap();
    assert_eq!(selected.bytes(), proposed);
    assert_eq!(
        selected.key(),
        compare(&agreement, &snapshot, [&staged, &direct])
            .unwrap()
            .proposal()
            .unwrap()
            .key()
    );
    assert!(compare(&agreement, &snapshot, [&staged, &staged]).is_err());
    let mut changed = staged.clone();
    changed.measurement = direct.measurement.clone();
    changed.measurement.recovery_receipt = hash(b"unregistered");
    assert!(compare(&agreement, &snapshot, [&direct, &changed]).is_err());
    changed = staged.clone();
    changed.measurement.recovered = hash(b"wrong");
    changed.retained = Some(changed.fingerprint().unwrap());
    let lost = compare(&agreement, &snapshot, [&direct, &changed]).unwrap();
    assert_eq!(lost.verdicts()[1], Verdict::RecoveryMismatch);
    assert!(lost.proposal().is_none());
    let mut tie = direct.clone();
    tie.measurement.interrupted = hash(original);
    tie.retained = Some(tie.fingerprint().unwrap());
    let tied = compare(&agreement, &snapshot, [&tie, &staged]).unwrap();
    assert_eq!(tied.verdicts(), [Verdict::Passed; 2]);
    assert!(tied.proposal().is_none());
    changed = staged.clone();
    changed.bytes = original;
    assert!(compare(&agreement, &snapshot, [&direct, &changed]).is_err());
    changed = staged.clone();
    changed.current = None;
    assert!(compare(&agreement, &snapshot, [&direct, &changed]).is_err());
    let mut drift = rb.scope.clone();
    drift.dependencies = hash(b"later");
    changed.current = Some(&drift);
    assert!(compare(&agreement, &snapshot, [&direct, &changed]).is_err());
    let mut foreign = conditions.clone();
    foreign.inputs = hash(b"other");
    changed = staged.clone();
    changed.conditions = &foreign;
    changed.retained = Some(changed.fingerprint().unwrap());
    assert!(compare(&agreement, &snapshot, [&direct, &changed]).is_err());
    changed = staged.clone();
    changed.implementation = direct.implementation.clone();
    changed.retained = Some(changed.fingerprint().unwrap());
    assert!(compare(&agreement, &snapshot, [&direct, &changed]).is_err());
    changed = staged.clone();
    changed.measurement.peak_bytes = 65537;
    assert!(compare(&agreement, &snapshot, [&direct, &changed]).is_err());
    changed.retained = Some(changed.fingerprint().unwrap());
    let over = compare(&agreement, &snapshot, [&direct, &changed]).unwrap();
    assert_eq!(over.verdicts()[1], Verdict::OverBudget);
    assert!(over.proposal().is_none());
    let mut mismatch = Attempt {
        history: &invalid,
        registration: &bad,
        current: Some(&bad.scope),
        bytes: original,
        ..staged.clone()
    };
    mismatch.retained = Some(mismatch.fingerprint().unwrap());
    assert_eq!(
        compare(&agreement, &snapshot, [&direct, &mismatch])
            .unwrap()
            .verdicts()[1],
        Verdict::Mismatch
    );
    let exhausted = Snapshot {
        repairs: 1,
        ..snapshot
    };
    assert!(
        compare(&agreement, &exhausted, [&direct, &staged])
            .unwrap()
            .proposal()
            .is_none()
    );
    let paused = Snapshot {
        control: Control::Paused,
        ..snapshot
    };
    assert!(compare(&agreement, &paused, [&direct, &staged]).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn rehearsal_checks_both_fresh_embodiments_under_one_accepted_subject() {
    use psyche_core::digest::Sha256Digest;
    use psyche_runtime::{
        automation::checker::Scope,
        finite::{Control, Mapping, Snapshot},
        rehearsal::{
            Attempt, Conditions, Measurements, SubjectAttempt, Verdict, compare, compare_subject,
        },
    };

    let hash = Sha256Digest::from_raw_bytes;
    let owner = repeated_subject();
    let expected = "account=optional\n";
    let check = installed_check(expected, Some(owner.clone()));
    let (agreement, a, ra, _) = check(21, expected, None);
    let (again, b, rb, _) = check(22, expected, None);
    assert_eq!(agreement.key(), again.key());
    assert_ne!(ra.scope.familiar, rb.scope.familiar);
    let snapshot = Snapshot {
        revision: agreement.key(),
        now: OffsetDateTime::now_utc(),
        control: Control::Active,
        checks: 2,
        repairs: 0,
    };
    // The signed checker evidence is real. The supervisor and active
    // owner reads here are controlled inputs, independent of the worker.
    let conditions = Conditions {
        original: hash(b"account=required\n"),
        inputs: hash(b"snapshot"),
        runtime: hash(b"runtime"),
        policy: hash(b"read-only"),
        elapsed_limit_ms: 1000,
        memory_limit_bytes: 65536,
    };
    let mut direct = Attempt {
        retained: None,
        conditions: &conditions,
        implementation: hash(b"direct"),
        measurement: Measurements {
            elapsed_ms: 80,
            peak_bytes: 4096,
            interrupted: hash(b"partial"),
            recovered: hash(expected.as_bytes()),
            recovery_receipt: hash(b"direct-interruption"),
        },
        history: &a,
        registration: &ra,
        current: Some(&ra.scope),
        bytes: expected.as_bytes(),
    };
    let mut staged = Attempt {
        implementation: hash(b"staged"),
        history: &b,
        registration: &rb,
        current: Some(&rb.scope),
        measurement: Measurements {
            interrupted: conditions.original.clone(),
            recovery_receipt: hash(b"staged-interruption"),
            ..direct.measurement.clone()
        },
        ..direct.clone()
    };
    direct.retained = Some(direct.fingerprint().unwrap());
    staged.retained = Some(staged.fingerprint().unwrap());
    let mapping = |s: &Scope| Mapping {
        packet: s.packet.clone(),
        embodiment: s.familiar.clone(),
        owner: owner.clone(),
    };
    let first = mapping(&ra.scope);
    let second = mapping(&rb.scope);
    let left = SubjectAttempt {
        attempt: &direct,
        registered: &first,
        current: Some(&first),
    };
    let right = SubjectAttempt {
        attempt: &staged,
        registered: &second,
        current: Some(&second),
    };
    assert!(compare(&agreement, &snapshot, [&direct, &staged]).is_err());
    let report = compare_subject(&agreement, &snapshot, [left, right]).unwrap();
    assert_eq!(
        report.verdicts(),
        [Verdict::OriginalChanged, Verdict::Passed]
    );
    let selected = report.proposal().unwrap();
    assert_eq!(selected.bytes(), expected.as_bytes());
    let reversed = compare_subject(&agreement, &snapshot, [right, left]).unwrap();
    assert_eq!(reversed.proposal().unwrap().key(), selected.key());

    let refused = |other| assert!(compare_subject(&agreement, &snapshot, [left, other]).is_err());
    refused(SubjectAttempt {
        current: None,
        ..right
    });
    refused(SubjectAttempt {
        registered: &first,
        ..right
    });
    refused(SubjectAttempt {
        current: Some(&first),
        ..right
    });
    let mut changed = second.clone();
    changed.owner.restrictions = hash(b"other");
    refused(SubjectAttempt {
        current: Some(&changed),
        ..right
    });
    refused(SubjectAttempt {
        registered: &changed,
        current: Some(&changed),
        ..right
    });
    let mut drift = rb.scope.clone();
    drift.dependencies = hash(b"later");
    let stale = Attempt {
        current: Some(&drift),
        ..staged.clone()
    };
    refused(SubjectAttempt {
        attempt: &stale,
        ..right
    });
    let mut altered = staged.clone();
    altered.measurement.peak_bytes += 1;
    refused(SubjectAttempt {
        attempt: &altered,
        ..right
    });
    let paused = Snapshot {
        control: Control::Paused,
        ..snapshot
    };
    assert!(compare_subject(&agreement, &paused, [left, right]).is_err());
    let incomplete = Snapshot {
        checks: 1,
        ..snapshot
    };
    assert!(compare_subject(&agreement, &incomplete, [left, right]).is_err());
    let exhausted = Snapshot {
        repairs: 1,
        ..snapshot
    };
    assert!(
        compare_subject(&agreement, &exhausted, [left, right])
            .unwrap()
            .proposal()
            .is_none()
    );
}

#[cfg(target_os = "macos")]
#[test]
fn repeated_subject_requires_a_fresh_owner_mapping_for_each_embodiment() {
    use psyche_core::digest::Sha256Digest;
    use psyche_runtime::finite::{DispatchIdentity, EvidenceState, Mapping};
    let hash = |s: &str| Sha256Digest::from_raw_bytes(s.as_bytes());
    let owner = repeated_subject();
    let check = installed_check("account=optional\n", Some(owner.clone()));
    let (agreement, failed, prior, _) = check(1, "account=required\n", None);
    let (again, last, next, _) = check(2, "account=optional\n", None);
    assert_eq!(agreement.key(), again.key());
    assert_ne!(prior.scope.familiar, next.scope.familiar);
    let mapping = |s: &psyche_runtime::automation::checker::Scope| Mapping {
        packet: s.packet.clone(),
        embodiment: s.familiar.clone(),
        owner: owner.clone(),
    };
    let old = mapping(&prior.scope);
    let active = mapping(&next.scope);
    let now = OffsetDateTime::now_utc();
    let regression = failed
        .assess_subject(&prior, &old, Some((&prior.scope, &old)), now)
        .unwrap();
    let current = Some((&next.scope, &active));
    let after = last.assess_subject(&next, &active, current, now).unwrap();
    assert!(matches!(
        agreement.observe_after(&after, &regression),
        Ok(EvidenceState::Restored { .. })
    ));
    let unknown = last.assess_subject(&next, &active, None, now).unwrap();
    assert_eq!(
        agreement.observe(&unknown, None),
        Ok(EvidenceState::Unknown)
    );
    let exact = last.assess_bound(&next, Some(&next.scope), now).unwrap();
    assert!(agreement.observe(&exact, None).is_err());
    assert!(last.assess_subject(&next, &old, current, now).is_err());
    let mut substituted = active.clone();
    substituted.embodiment = old.embodiment.clone();
    assert!(
        last.assess_subject(&next, &substituted, current, now)
            .is_err()
    );
    let mut changed = active.clone();
    changed.owner.restrictions = hash("other");
    assert!(
        last.assess_subject(&next, &active, Some((&next.scope, &changed)), now)
            .is_err()
    );
    let foreign = last
        .assess_subject(&next, &changed, Some((&next.scope, &changed)), now)
        .unwrap();
    assert!(agreement.observe(&foreign, None).is_err());
    for change in [
        |s: &mut DispatchIdentity| s.proof.push('x'),
        |s: &mut DispatchIdentity| s.audience.push('x'),
        |s: &mut DispatchIdentity| s.identity.push('x'),
        |s: &mut DispatchIdentity| s.revision += 1,
        |s: &mut DispatchIdentity| s.ceiling -= 1,
    ] {
        let mut forged = active.clone();
        change(&mut forged.owner.dispatch);
        assert!(
            last.assess_subject(&next, &forged, Some((&next.scope, &forged)), now)
                .is_err()
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn restoration_requires_a_later_authenticated_match_on_the_same_target() {
    use psyche_core::digest::Sha256Digest;
    use psyche_runtime::finite::EvidenceState;
    let hash = |s: &str| Sha256Digest::from_raw_bytes(s.as_bytes());
    let check = installed_check("account=optional\n", None);

    let (_, first, initial, _) = check(1, "account=optional\n", None);
    let (agreement, failed, prior, settled) = check(2, "account=required\n", None);
    // A decision at the settlement boundary is ambiguous even with a new receipt.
    let (_, tied, concurrent, _) = check(3, "account=optional\n", Some(settled));
    let (_, last, mut next, _) = check(4, "account=optional\n", None);
    let now = OffsetDateTime::now_utc();
    let before = first
        .assess_bound(&initial, Some(&initial.scope), now)
        .unwrap();
    let regression = failed
        .assess_bound(&prior, Some(&prior.scope), now)
        .unwrap();
    let after = last.assess_bound(&next, Some(&next.scope), now).unwrap();
    let ambiguous = tied
        .assess_bound(&concurrent, Some(&concurrent.scope), now)
        .unwrap();
    assert_eq!(
        agreement.observe_after(&ambiguous, &regression).unwrap(),
        EvidenceState::Stale
    );
    let state = agreement.observe(&regression, None).unwrap();
    let EvidenceState::RegressionObserved {
        ref remediation, ..
    } = state
    else {
        panic!("expected regression")
    };
    assert_eq!(
        agreement.observe_after(&regression, &regression).unwrap(),
        state
    );
    assert_eq!(
        agreement.observe_after(&before, &regression).unwrap(),
        EvidenceState::Stale
    );
    assert_eq!(
        agreement.observe_after(&after, &regression).unwrap(),
        EvidenceState::Restored {
            evidence: after.evidence().clone(),
            remediation: remediation.clone(),
        }
    );
    assert!(agreement.observe_after(&after, &before).is_err());
    let missing = last.assess_bound(&next, None, now).unwrap();
    assert_eq!(
        agreement.observe_after(&missing, &regression).unwrap(),
        EvidenceState::Unknown
    );
    let mut changed = next.scope.clone();
    changed.dependencies = hash("config:2");
    let stale = last.assess_bound(&next, Some(&changed), now).unwrap();
    assert_eq!(
        agreement.observe_after(&stale, &regression).unwrap(),
        EvidenceState::Stale
    );
    next.scope.target = hash("other-target");
    let foreign = last.assess_bound(&next, Some(&next.scope), now).unwrap();
    assert!(agreement.observe_after(&foreign, &regression).is_err());
    next.scope.target = prior.scope.target.clone();
    next.scope.agreement = hash("superseding agreement");
    let superseded = last.assess_bound(&next, Some(&next.scope), now).unwrap();
    assert!(agreement.observe_after(&superseded, &regression).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn checker_requires_preexisting_unchanged_evidence_and_applicable_owner_context() {
    use psyche_core::digest::{Sha256Digest, digest as commitment};
    use psyche_runtime::automation::checker::{Finding, Registration, Scope, reopen};
    use psyche_runtime::finite::{Control, EvidenceState, Response, Snapshot};
    for matches in [true, false] {
        let mut c = Case::new();
        let (digest_path, verifier_path) = installed_workers();
        let enrollment = enroll(&c, OUTCOME_KEY, digest_path, verifier_path);
        let project = c.dir.path().join("psyche-input.txt");
        fs::write(&project, "account=optional\n").unwrap();
        let text = fs::read_to_string(&project).unwrap();
        let expected = text_digest(if matches { &text } else { "account=required\n" });
        let packet = outcome_packet(&c, &enrollment, &text, &expected);
        let binding = &packet["executionBinding"];
        let hash = |s: &str| Sha256Digest::from_raw_bytes(s.as_bytes());
        let mut scope = Scope {
            packet: commitment(&packet).unwrap(),
            principal: commitment(&("psyche.automation.v1", &binding["principal"])).unwrap(),
            familiar: commitment(&binding["familiar"]).unwrap(),
            agreement: hash("first-run:1"),
            boundaries: hash("local:1"),
            criteria: hash("exact-bytes:1"),
            dependencies: hash("config:1,platform:1"),
            target: hash("project:psyche-input.txt:1"),
            artifact: hash(&text),
            expected: Sha256Digest::parse(&expected).unwrap(),
            workers: commitment(&enrollment).unwrap(),
            max_age_seconds: 600.try_into().unwrap(),
        };
        let agreement = finite_agreement(&c, &mut scope, None);
        c.receipt["packet"] = packet.clone();
        let packet_file = c.file("checker.json", &packet);
        let config = psyche_config::load_path(&c.config).unwrap();
        let fabricated = json!({"source":"compat@1", "artifact":digest(b"never checked"), "verdict":"regression"});
        assert!(reopen(&config, &canonical_bytes(&fabricated).unwrap()).is_err());
        assert_eq!(
            pair_count(&c, Some(OUTCOME_PROFILE))["counts"],
            json!([0, 0])
        );
        let first = c.call("adopt", Some(&packet_file));
        assert_eq!(first["status"], "result_available", "{first}");
        let result = &first["result"];
        let terminal = if matches {
            c.settle(result)
        } else {
            c.settle_with(result, Some(&failed_outcome()))
        };
        let bytes = canonical_bytes(&terminal).unwrap();
        // Even a correctly signed terminal cannot bootstrap its own retention.
        assert!(reopen(&config, &bytes).is_err());
        assert_eq!(c.call("lookup", Some(&packet_file)), first);
        let receipt = c.file("checker-receipt.json", &terminal);
        let verified = c.call("verify", Some(&receipt));
        assert_eq!(verified["status"], "verified", "{verified}");
        let mut registration = Registration {
            scope: scope.clone(),
            execution: first["executionId"].as_str().unwrap().to_owned(),
            receipt: verified["receiptId"].as_str().unwrap().to_owned(),
            terminal: commitment(&terminal).unwrap(),
        };
        // A second signature over the same execution cannot replace the first receipt.
        let mut other_id = verified["receiptId"].as_str().unwrap().to_owned();
        let last = other_id.pop().unwrap();
        other_id.push(if last == '1' { '2' } else { '1' });
        c.receipt["baseReceipt"]["receiptId"] = json!(other_id);
        c.receipt["receiptEvidence"]["receiptId"] = json!(other_id);
        let other = if matches {
            c.settle(result)
        } else {
            c.settle_with(result, Some(&failed_outcome()))
        };
        assert!(reopen(&config, &canonical_bytes(&other).unwrap()).is_err());
        assert_eq!(c.call("lookup", Some(&packet_file)), verified);
        let history = reopen(&config, &bytes).unwrap();
        let now = OffsetDateTime::now_utc();
        let finding = history.assess(&registration, Some(&scope), now).unwrap();
        if matches {
            assert_eq!(finding, Finding::Match);
        } else {
            assert!(matches!(finding, Finding::Mismatch(_)));
        }
        let assessment = history
            .assess_bound(&registration, Some(&scope), now)
            .unwrap();
        let state = agreement.observe(&assessment, None).unwrap();
        let snapshot = Snapshot {
            revision: agreement.key(),
            now,
            control: Control::Active,
            checks: 0,
            repairs: 0,
        };
        let eligibility = agreement.eligibility(&state, Some(&snapshot)).unwrap();
        assert_eq!(eligibility.checks_remaining, 3);
        if matches {
            assert!(matches!(state, EvidenceState::Current { .. }));
            assert_eq!(eligibility.response, None);
            let remediation = hash("existing remediation");
            let same_evidence = EvidenceState::RegressionObserved {
                evidence: assessment.evidence().clone(),
                remediation: remediation.clone(),
            };
            assert_eq!(
                agreement
                    .observe(&assessment, Some(&same_evidence))
                    .unwrap(),
                EvidenceState::Stale
            );
            // Summary digests do not prove the order of two observations.
            let unordered_regression = EvidenceState::RegressionObserved {
                evidence: hash("different evidence"),
                remediation: remediation.clone(),
            };
            assert_eq!(
                agreement
                    .observe(&assessment, Some(&unordered_regression))
                    .unwrap(),
                EvidenceState::Stale
            );
        } else {
            assert!(matches!(state, EvidenceState::RegressionObserved { .. }));
            assert_eq!(eligibility.response, Some(Response::RequestAuthorization));
        }
        registration.scope.agreement = hash("different accepted agreement");
        let wrong_agreement = history
            .assess_bound(&registration, Some(&registration.scope), now)
            .unwrap();
        assert!(agreement.observe(&wrong_agreement, Some(&state)).is_err());
        registration.scope = scope.clone();
        let unavailable = history.assess_bound(&registration, None, now).unwrap();
        assert_eq!(
            agreement.observe(&unavailable, Some(&state)).unwrap(),
            EvidenceState::Unknown
        );
        let mut changed_dependency = scope.clone();
        changed_dependency.dependencies = hash("config:2,platform:1");
        let stale = history
            .assess_bound(&registration, Some(&changed_dependency), now)
            .unwrap();
        assert_eq!(
            agreement.observe(&stale, Some(&state)).unwrap(),
            EvidenceState::Stale
        );
        assert_eq!(
            history.assess(&registration, None, now).unwrap(),
            Finding::Inapplicable
        );
        for time in [
            now - time::Duration::hours(1),
            now + time::Duration::minutes(10),
        ] {
            assert_eq!(
                history.assess(&registration, Some(&scope), time).unwrap(),
                Finding::OutsideWindow
            );
        }
        macro_rules! substitute {
            ($($field:ident),+) => {$({
                let mut current = scope.clone();
                current.$field = hash("substituted");
                assert_eq!(history.assess(&registration,Some(&current),now).unwrap(),Finding::Inapplicable);
            })+};
        }
        substitute!(
            packet,
            principal,
            familiar,
            agreement,
            boundaries,
            criteria,
            dependencies,
            target,
            artifact,
            expected,
            workers
        );
        // Even agreement between owner inputs cannot replace signed facts.
        macro_rules! disagree_with_packet {
            ($($field:ident),+) => {$({
                registration.scope.$field=hash("different");
                assert_eq!(history.assess(&registration,Some(&registration.scope),now).unwrap(),Finding::Inapplicable);
                registration.scope=scope.clone();
            })+};
        }
        disagree_with_packet!(packet, principal, familiar, artifact, expected, workers);
        registration.terminal = hash("another receipt");
        assert_eq!(
            history.assess(&registration, Some(&scope), now).unwrap(),
            Finding::Inapplicable
        );
        registration.terminal = commitment(&terminal).unwrap();
        assert_eq!(format!("{registration:?}"), "Registration { .. }");
        let mut altered = terminal.clone();
        altered["result"]["outcome"] = json!(if matches { "failed" } else { "succeeded" });
        assert!(reopen(&config, &canonical_bytes(&altered).unwrap()).is_err());
        let mut forged = terminal.clone();
        forged["packet"]["request"]["text"] = json!("forged");
        assert!(reopen(&config, &canonical_bytes(&forged).unwrap()).is_err());

        let mut conf: Value = toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
        conf["extensions"]["psyche.automation.v1"]["allowFresh"] = json!(false);
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        let restarted = psyche_config::load_path(&c.config).unwrap();
        let replay = reopen(&restarted, &bytes).unwrap();
        assert_eq!(replay.evidence(), history.evidence());
        assert_eq!(
            replay.assess(&registration, Some(&scope), now).unwrap(),
            finding
        );
        registration.execution.push('x');
        assert_eq!(
            replay.assess(&registration, Some(&scope), now).unwrap(),
            Finding::Inapplicable
        );
        registration.execution.pop();
        registration.receipt.push('x');
        assert_eq!(
            replay.assess(&registration, Some(&scope), now).unwrap(),
            Finding::Inapplicable
        );
        registration.receipt.pop();
        registration.scope.packet = hash("another attempt");
        assert_eq!(
            replay.assess(&registration, Some(&scope), now).unwrap(),
            Finding::Inapplicable
        );
        assert_eq!(
            pair_count(&c, Some(OUTCOME_PROFILE))["counts"],
            json!([1, 1])
        );
        assert_eq!(c.call("protected-count", None)["count"], 0);
    }
}
