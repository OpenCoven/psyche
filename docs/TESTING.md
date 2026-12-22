# G2 Testing

G2 tests use deterministic fake scripts at adapter-neutral boundaries. A
fixture advertises availability, consumes an exact script, exposes typed fault
points, supports restart, and reports durable observations. Positive paths
must return `Verified`; negative paths reject malformed, widened, stale,
unordered, or non-durable behavior. `ExpectedUnsupported` is only a diagnostic
for a real adapter and never counts as passed scripted evidence.

Property runs set `PROPTEST_CASES` and `PROPTEST_RNG_SEED`; CI fixes them to
2048 cases and the all-zero seed. The state-machine models compare durable
store state after each operation. Crash tests inject named before/after-commit
points, kill a writer, reopen the database, and observe only committed state.
The C-S6 matrix covers immutable correlation, durable return, durable fence,
fault injection, restart, and a no-redispatch decision. A fence resolves the
ambiguity of its own attempt only. A new dispatch also needs a fresh admission
that names a new request and attempt for the same work
([#12 ADR 3](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7117320214)).

The full-request digest suite constructs digests only through
`AdoptionRequest::new`, forces both owners to recompute them, and retains a
stale digest while mutating every typed field. Launch and input goldens require
RFC3339 string timestamps, byte-for-byte canonical JSON, no trailing newline,
and pinned SHA-256. `scripts/g2-test-manifest.json` maps each allowlisted atomic
matrix command to an exact test name. The checker lists every Cargo target and
rejects zero tests, missing names, substring filters, or unused entries.

O5 tests reject raw statuses `created`, `running`, `idle`, `completed`,
`failed`, `killed`, and `orphaned` as cancellation acknowledgement. Immutable Coven
blob URLs and SHA-256 values bind the evidence to the reviewed sources.

## Reusable conformance matrix

- C-S1 positive: exact contract/capability negotiation; negative: version or
  capability widening is a structured denial.
- C-S2 positive: session lifecycle is correlation-stable; negative: invalid
  request/session transitions do not persist.
- C-S3 positive: snapshot and Attempt binding agree; negative: mismatched
  snapshot, attempt, project, or graph correlation is rejected.
- C-S4 positive: stable adoption replays one disposition; negative: every
  full-request digest mutation and post-commit ambiguity is rejected/reconciled.
- C-S5 positive: durable non-adoption proof permits the modeled decision;
  negative: unknown or adopted dispositions never masquerade as proof.
- C-S6 positive: immutable correlation yields durable return or durable fence;
  negative: faults, restart, unresolved state, and no-redispatch without fence
  remain blocked. A fence, its replay and its restart only resolve the old
  attempt. They never admit a new one, and neither does a stale or mismatched
  correlation.
- C-S7 positive: cursor pages are ordered and restart-stable; negative: gaps,
  duplicates, drift, and before/after-page faults are rejected.
- C-S8 positive: typed terminal authority persists before use; negative: raw
  terminal strings and unpersisted terminal observations are non-authoritative.
- C-S9 positive: core-owned O5 acknowledgement/unresolved evidence persists;
  negative: every raw status, correlation mismatch, and lifetime violation is
  rejected.
- C-S10 positive: strict result/artifact digest, media type, size, expiry,
  correlation, and lifetime match; negative: each independent mutation fails.
- C-S11 positive: durable state survives every declared crash point and
  restart; negative: volatile observations reset and indeterminate persistence
  cannot claim success.
- C-S12 positive: known denials preserve the canonical structured error;
  negative: unknown enums/kinds/majors quarantine rather than dispatch.

## Canonical document vectors

The canonical vector suite, `crates/psyche-core/tests/canonical_vectors.rs`,
pins one document for each of the twenty registered schema kinds under
`crates/psyche-core/tests/fixtures/vectors/`: the nineteen durable record kinds
and the error envelope. Each `psyche.<kind>.v1.json` file is byte-for-byte the
RFC 8785 output of `canonical_bytes` for a typed synthetic document, with no
trailing newline, and its SHA-256 is a literal in the test. The suite fails
when a file, a typed construction, the encoder, or a literal drifts, when a
kind has no file, and when the directory holds a file no kind claims. Beyond
the drift checks it has three acceptance controls and four denials. The
acceptance controls show that a non-canonical spelling (for surface_event's
free-form content, also respelled numbers) and a trailing newline decode and re-encode to the pinned bytes and
digest, and that a one-byte value change still decodes but no longer carries
the pinned digest. The denials cover an unknown field, an unknown major, an
unknown schema name, and a duplicate key. The vectors are experimental inputs
to #11, not a published artifact or store-acceptable records, and the suite is
not a G2 matrix row. The directory README gives the one regeneration command;
a default test run never writes a file, and a regenerating run that creates
or changes a file always fails.

## Intent schema parity

`crates/psyche-core/tests/intent_schema.rs` compares the experimental `schemas/psyche.intent.v1.schema.json` with `decode_document` on one corpus derived from the pinned intent vector. Each case pins the decoder's exact error and the schema's verdict. Positive: the vector keeps its bytes and digest, and every accepted case and its canonical re-encoding pass both. Negative: unknown members, missing members, unsupported majors, wrong ID prefixes, malformed ULIDs, digests and timestamps, bound violations and malformed input fail both. An exhaustive single-character sweep over the IDs, the digest and `created_at` requires that the schema never rejects a value the decoder accepts. Parser-only rules fail only the decoder and must be listed in `docs/protocol/INTENT-SCHEMA.md`. The test is offline: the validator refuses every URL load. It is not a G2 matrix row.

`crates/psyche-core/tests/record_schemas/` applies the same checks, through the shared harness `crates/psyche-core/tests/schema_parity/mod.rs`, to each other #50 kind that has a schema, one module per kind. Each kind also pins its cross-member rules, nested closed objects and enum vocabularies. Parser-only rules must be listed in `docs/protocol/RECORD-SCHEMAS.md`. Run it with `cargo test --locked -p psyche-core --test record_schemas`.

A consumer can verify an offline copy with the generated `SHA256SUMS` index and a standard SHA-256 tool. The suite checks every entry against the exact fixture bytes. [Offline verification](../crates/psyche-core/tests/fixtures/vectors/README.md#verify-an-offline-copy)

## First Build profile prerelease kit

`crates/psyche-test-support/tests/first_build_profile.rs` checks each of the
80 generated cases in `profiles/first-build-profile/denials.json` against
`decode_document`. It covers unknown and older majors and an unknown field
for every selected kind, global shape, schema, enum and unsafe-integer
rejections, and reordered or re-spaced spellings that must re-encode to the
pinned vector. It then runs the `verify-profile` runner end to end on
assembled kits. The intact kit passes. Tampered, missing, extra or linked
members, re-pinned non-canonical vectors, older and newer profile majors,
unknown profiles, widened manifest fields, undispositioned kinds,
mismatched provenance, a laundered denial and an identity canonicalization
case are each refused with their own code. The workflow
`.github/workflows/first-build-profile.yml` builds the kit on five native
targets and runs its consumer smoke. That smoke includes the ADR 4 binding
dispositions and the network-isolated receipt-replay restart witness on
Linux and macOS. The kit is an experimental prerelease, not a G2 matrix row.

The external intent regression `runner_checks_external_intent_at_the_correct_layer` runs the same binary for an exact vector, invalid JSON, unknown fields, wrong ID prefixes, unsupported majors, duplicate keys and two valid changed byte sequences. It also exercises a repinned schema and a previous kit that predates this command. The archive smoke uses network isolation and requires exit 0 for the exact vector and exit 1 with distinct codes for structural and digest refusals. [Archived consumer instructions](../profiles/first-build-profile/CONSUMER.md#check-a-pinned-intent-record)

## Cave observation profile kit

`crates/psyche-test-support/tests/cave_observation_profile.rs` checks the 42 generated cases in `profiles/cave-observation/denials.json` against `decode_document`. The cases cover:

- unknown and older majors, an unknown field, and two re-spellings that must re-encode, for each of the six selected kinds;
- a state or decision outside its closed set for `graph`, `graph_node` and `approval_response`;
- seven global shape and schema rejections;
- `approval_consumption` and `delegation`, which decode but are outside the profile.

The suite also checks that every state in the task and lane projection decodes in its kind. It then runs the `verify-cave-observation` runner on assembled kits. The intact kit passes. Each of these is refused with its own code:

- tampered, missing, extra or linked members;
- a widened or narrowed selection;
- a class other than experimental;
- a changed or repinned schema or projection;
- non-canonical, repinned and foreign vectors;
- older and newer profile majors;
- widened manifest fields;
- mismatched provenance;
- an unapproved target;
- a laundered denial;
- a selected kind presented as outside the profile;
- an identity canonicalization case.

The workflow `.github/workflows/cave-observation-profile.yml` builds the kit on `aarch64-apple-darwin` and `x86_64-unknown-linux-gnu`. It runs the consumer smoke with networking denied. The kit is an experimental prerelease, not a G2 matrix row.

## First Build profile producer checks

For #11, replay the signed Familiar Contract fixtures against the experimental Psyche identity snapshot. The same snapshot passes the Draft 2020-12 schema and typed Rust decoder. A separately verified direct-session binding names the same familiar, principal and revision but a different execution target. The correlation check must refuse that substitution. The guide identifies the snapshot fields that still need resolver evidence. [Offline prerequisites and command](../profiles/identity-snapshot-proof/README.md)

For surface events, run `cargo test --offline --locked -p psyche-core --test record_schemas surface_event -- --nocapture` to check the Psyche consumer, including malformed actor and locator values and the document byte limit. To qualify a supplying adapter, its owner must name the adapter revision and replay those inputs at its ingress. [Publication selection](protocol/PUBLICATION-SURFACE.md)

## Rows 5–7 experimental representations

These cover the #11 owner decision of 30 November 2026. None of them is a G2 matrix row, and none is in the first Build profile kit.

- Row 7: `cargo test --locked -p psyche-core --test approval_records` decodes the approval response and consumption fixtures and refuses widened decisions, wrong prefixes, unknown members and other majors. It then runs `verify_approval_consumption`. Positive: one first consumption of an approved, unexpired response for the approved action, including at the expiry boundary. Negative: one refusal code per rule, including consume-once against a replay, a second attempt and a prior consumption through another response.
- Row 6: `cargo test --locked -p psyche-core --test lease_records` decodes the lease and revocation fixtures and refuses a zero epoch, a self-predecessor, an empty window and an unknown or `fenced` revocation reason. Positive: an exact presentation inside the window, and a renewal at the next epoch. Negative: a stale, wider or different presentation after reconnect, a superseded or revoked lease, and a renewal that widens the grant, skips an epoch or falls outside the previous window.
- Row 5: `cargo test --locked -p psyche-core --test task_lane_projection` checks the task and lane projection and its experimental transition table against the decoder's vocabularies. It checks that dispatch binds the lane to its canonical attempt, recovery preserves the prior attempt’s disposition, renewed admission requires a fresh attempt, both unknown states remain protected, and success requires named evidence. Negative controls exercise missing or mismatched disposition evidence, required retained checks for terminal outcomes and reconciliation, and weakened projection rules.
- `crates/psyche-store/tests/records.rs` ingests, reloads, re-ingests and prunes each new kind. An approval consumption goes through admission instead, because the generic path refuses it.
- Store admission (#87): `cargo test --locked -p psyche-store --test admission`.
  - Positive: the linked vectors admit one first consumption, which survives restart and prune, and an exact replay is `AlreadyPresent`.
  - Negative: the generic paths refuse the kind and write nothing. Missing references are refused. A second attempt, a second response and an identity reused with other content are refused. Every verifier refusal reaches the caller and writes nothing. Of two concurrent writers, exactly one is admitted. Stored history that admission would refuse is reported by the audit and keeps the approval consumed.
  - Crash: `cargo test --locked -p psyche-store --features test-fault-injection --test crash killed_` aborts after a consumption or a lease is written but before commit. After reopening, nothing is stored and the same record is admitted once.
- Transition table (#87 item C): `cargo test --locked -p psyche-store --test transition_rules`.
  - Positive: a lane goes from `proposed` to `verified` citing an adoption and a passing verdict, across a restart, and its task then completes.
  - Recovery tests retain the bound attempt across restart, distinguish its disposition from another attempt on the same node, refuse an unattributable prior attempt and admit a new one only after proven non-adoption. A terminal fact for the prior attempt can close a recovering lane as failed. Two concurrent lanes contest the same fresh attempt, task cancellation requires a dispatched lane, and conflicting adoption revisions block a later dispatch.
  - Negative: each refusal code is reached and writes nothing: a wrong first state or record state, an unlisted edge, a missing, unexpected or wrong-kind citation, evidence on another node, task or attempt, a binding that does not show the edge's fact, a reused attempt at fresh admission, a denied approval, a non-`pass` verdict for `verified`, a `pass` verdict for `failed`, and a task whose lanes are not all verified. An exact replay is accepted after the binding moves on, and the same version with another citation conflicts. Of two concurrent successors, exactly one is recorded. A rewritten or removed citation reads as corruption. The audit reports stored history that breaks the table, in order, and changes nothing.
  - Crash: `killed_transition_append_leaves_the_lane_unadopted_and_appendable_once` aborts after an evidence-gated transition is written but before commit; after reopening the lane is still `dispatching` and the same transition appends once.
  - Migration: `cargo test --locked -p psyche-store --test migrations` upgrades a v1 database with a stored transition to version 2 and keeps its digest. It refuses a forged v1 that already has the column and a version 2 database missing its ledger row or column, and reads a v1 database without upgrading it.
- Orchestration role admission and binding (#127): `cargo test --locked -p psyche-core --test orchestration_role_admission` and `cargo test --locked -p psyche-store --test automation_role`.
  - Positive: the two-lane pair admits with exactly its ceilings and a pinned digest. A bound set survives restart, and an identical rebind returns the original.
  - Negative: each denial code is reached. Properties hold that the effective grant is exactly the intersection, separated roles never share an admitted enrollment, an unknown role or missing bound is always denied, and the result does not depend on proposal order. The store refuses a forged set that gives separated roles one enrollment, a changed set for a bound execution, and a set that does not match its catalog. A tampered or oversized stored set, or a dropped trigger, reads as corruption.
  - Crash: `cargo test --locked -p psyche-store --features test-fault-injection --test crash role_binding` aborts before and after the binding commits. After reopening, an uncommitted binding is absent and binds once, and a committed one rebinds unchanged and refuses a changed set.
  - Coven profile: `cargo test --locked -p psyche-coven --test role_catalog_profile` admits the pair through `coven.psyche.role-catalog.v1` to the same pinned set. It refuses an unsupported catalog, a request or enrollment outside the profile, and a missing or uninterpretable familiar restriction, and it never widens a worker past its ceiling.
  - Signed packets: `cargo test --locked -p psyche-coven --test role_catalog_packet` verifies a re-signed fixture packet and admits the pair. Every admission refusal is `grant_denied`, an out-of-profile enrollment is `invalid_packet`, and the binding must commit the role-catalog descriptor. A role-catalog result commits the catalog and the bound admitted set, and any other result is `correlation_conflict`.
  - Runtime (M4b-2): `cargo test --locked -p psyche-cli --test automation role_catalog` (macOS for the enrolled cases; build the fault worker first). An enrolled pair binds its admitted set before either lane enters, runs both lanes, advertises catalog v1 and settles a receipt. Replay and lookup reopen the original binding without rerunning a lane. A restore without the binding is `storage_unavailable` and never rebinds, a different bound set is `correlation_conflict`, and a faulty verifier leaves the attempt indeterminate under its original binding. An owner enrollment that differs from the signed one, names another catalog or lacks one lane is `trust_unavailable`, and an unenrolled host refuses before any storage.
  - Working roles (#157): `cargo test --locked -p psyche-coven --test role_review_profile --test role_review_packet` and `cargo test --locked -p psyche-runtime review_worker` hold admission, the signed packet path, the result and the worker frames without a process. `cargo test --locked -p psyche-cli --test automation` runs the installed lanes on macOS (build both diagnostic examples first).
    - Positive: `an_implementer_result_settles_only_with_the_reviewers_approval` runs both lanes as different enrollments, checks each lane's own admission, the lane ledger rows, replay, restart with fresh admission off, the receipt and the rollback. `a_rejected_proposal_fails_the_aggregate_and_settles_only_as_review_rejected` settles an empty proposal only with the exact rejection outcome.
    - Negative: `a_self_review_an_unknown_role_and_a_widened_grant_enter_no_lane` refuses each with `grant_denied` before any store exists, and refuses an owner enrollment that differs from the signed one or gives one worker both lanes. `a_forged_or_missing_review_never_settles_an_implementer_result` covers seven reviewer faults, including an approval of the empty proposal and the implementer's frame in the reviewer's place. Each leaves the proposal retained, the execution indeterminate and the reviewer never entered again. `each_working_lane_needs_its_own_admission` withholds or misdirects each lane's admission.
    - Recovery: `working_role_recovery_reads_only_the_original_binding_and_lanes` restores without the binding (`storage_unavailable`), with a different bound set (`correlation_conflict`) and without the lane evidence (`indeterminate`), then returns the original result and receipt.
- Lease admission (#87): `cargo test --locked -p psyche-store --test lease_admission`.
  - Positive: a renewal chain is admitted, presented and survives restart and prune. A revoked lease frees its node.
  - Negative: the generic paths refuse both kinds. Each of the following is refused with its own code: an epoch conflict, a skipped epoch, a grant while a lease is live, a renewal of a superseded lease, a wider or late renewal, a missing predecessor, a stale, wider or expired presentation, a revocation that does not match its lease, and a second revocation. Of two concurrent grants for one node, exactly one is admitted. The audit reports forked epochs and inconsistent revocations in insertion order.

## Owner-local authenticated event replay

Run the following from the Psyche repository root. The CLI tests start fresh processes against private test homes, perform live admission with the paired test issuer, verify the independent host result and receipt and then exercise event pagination, bad correlation, revocation, expiry, explicit reset and read-only rollback behavior. The schema test checks the installed golden and rejects changed event fields. The query unit test exercises strict JSON wire types.

```sh
cargo build --locked -p psyche-cli --example psyche-fault-worker --example psyche-fault-reviewer
cargo test --locked -p psyche-cli --test automation -p psyche-coven --test automation
cargo test --locked -p psyche-runtime event_queries_require_closed
```

The first command builds the diagnostic two-lane worker and the diagnostic reviewer. Naming one test target skips example targets, and the incomplete-observation control refuses to run without it. On macOS the same CLI suite covers the `coven.psyche.two-lane-digest.v2` terminal failure: `signed_expectation_mismatch_is_a_terminal_failure_recovered_on_the_original_attempt` for the failed aggregate, replay, restart and restore, `incomplete_worker_observations_stay_indeterminate_and_never_reenter` for nine worker faults across both pair profiles, and `outcome_profile_needs_its_own_enrollment_and_leaves_the_original_pair_unchanged` for separate enrollment and the unchanged original result. `cargo test --locked -p psyche-runtime pair_worker` checks the frame rules without a process. [Profile and receipt outcome](../profiles/authenticated-automation/README.md#settle-a-terminal-verifier-failure)

For an installed pair, run `python3 -IB profiles/authenticated-automation/qualify_installed.py --coven "$COVEN_BIN" --psyche "$PSYCHE_BIN" --evidence-dir "$NEW_PROOF_DIR"` with a new evidence directory. This exercises the original digest protocol and preserves closed-store backups, the signed receipt and the independent public pin. For event qualification, use the public receipt’s packet and execution ID, verify the host’s advertised `eventProfile`, and invoke the documented events command with a null cursor and a limit of one. Reopen a new process with each returned cursor, repeat a page, verify all three kind/sequence pairs, and explicitly reset after crossing an epoch. Compare the original lookup, verified receipt and host count before and after. The scenario matrix records the installed subscriber and older-reader checks. [Wire fields and operator command](../profiles/authenticated-automation/README.md#read-the-authenticated-event-stream) · [Scenario evidence](../conformance/automation-adoption/SCENARIOS.md#owner-local-event-replay-evidence)

## Repair evidence

Run the [repair controls](../profiles/repair/README.md) with Python 3 and Node 20 or later on PATH. The CLI suite uses disposable keys, fresh processes, conflicting writers and matched and incomplete backups. The separate store test exits a child on both sides of each commit in a revision sequence. Only the CLI suite checks signed semantics. Both run under the workspace test gate.
