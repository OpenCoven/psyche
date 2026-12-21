# Authenticated Coven automation

The owner-local v1 exchange accepts a single operation, SHA-256 of up to 4096 UTF-8 bytes of public input. Coven obtains and consumes the live Threads permit for the activated revision, selects the familiar, fences the occurrence and signs the exact invocation. Psyche assigns a durable local execution ID, runs the digest once and verifies Coven's terminal receipt against the local host result. The cooperating candidate is tracked in [Coven #1879](https://github.com/OpenCoven/coven/issues/1879) and paired installed qualification in [Psyche #18](https://github.com/OpenCoven/psyche/issues/18).

## Enable the operator path

Install the paired binaries in a disposable owner-private home. Use the producer's owner-local `coven.automations.psyche.pin.v1` operation to export its dispatch-authority public key independently of the invocation. Copy the exported identity, exact SPKI DER hex and timestamps into the Psyche configuration used by that installation. A command packet supplies no trusted key or verifier location. The producer authenticates its local child using an owner-private installation manifest with the executable path and SHA-256.

Append the following structure to the existing `psyche.config.v1` TOML file. Replace each placeholder with a value from the independent export. Preserve `validUntil` and `revokedAt` when present. A missing TOML value represents the producer's explicit null in the export. Retain historical pins when rotating keys and ensure each instance, key ID and proof reference selects exactly one record.

```toml
[extensions."psyche.automation.v1"]
allowFresh = true

[[extensions."psyche.automation.v1".pins]]
producerInstance = "<exported instance>"
role = "dispatch-authority"
keyId = "<exported key ID>"
proofRef = "<exported proof reference>"
publicKeyDerHex = "<exported lowercase Ed25519 SPKI DER hex>"
validFrom = "<exported RFC 3339 timestamp>"
```

Fresh execution begins through Coven's owner-local `coven.automations.psyche.dispatch.v1` operation. Coven negotiates `freshAdmission: coven.psyche.host-admission.v1` and launches its pinned Psyche binary using `adopt --packet FILE --live` with private standard input and output. The following operator commands inspect a dispatched attempt using private regular files. Linux and macOS use descriptor-bound file reads capped at 1 MiB. Non-Unix builds report `unsupported_platform` during negotiation. Read the real producer's signed packet from its entitled owner-local projection. A synthetic test pin belongs only in a disposable test configuration.

```sh
psyche --config "$CONFIG" automation host-count
psyche --config "$CONFIG" automation adopt --packet "$PACKET"
psyche --config "$CONFIG" automation lookup --packet "$PACKET"
psyche --config "$CONFIG" automation verify --receipt "$RECEIPT"
psyche --config "$CONFIG" automation lookup --packet "$PACKET"
psyche --config "$CONFIG" automation host-count
```

The first command reports the negotiated profile, audience, live admission capability and host entry count. After Coven dispatches the attempt, a file-only adoption of the original mapping returns `result_available`, an opaque `psyche-execution:<ULID>`, the complete result and the digest of the configured pin. The caller can drop that acknowledgement and redeliver the same packet in a fresh process. Coven's independent lookup precedes its terminal settlement. Supply its complete `{packet,result,baseReceipt,receiptEvidence}` response to verification. The final lookup rechecks the retained receipt offline, returns `verified` and its receipt ID, and the host count is one. An available result without a producer receipt remains `result_available`.

## Disposable checkout enrollment

The installed runners create a new private checkout and query the disposable daemon’s owner-local health endpoint. When `capabilities.projectsV1` is true, the fixture runs `coven project create --name Digest --root <fixture-project>` before registering the routine. Older daemons that omit the flag or return false use the existing setup. Invalid health or failed enrollment stops qualification. Never supply a user checkout for this step.

Run the fixture tests with `python3 -B profiles/authenticated-automation/test_project_enrollment.py`. `./scripts/agent-check full` and every Contributor qualification run on Linux, macOS and Windows run them too. On a Projects-capable pair, run `python3 -B profiles/authenticated-automation/qualify_project_mismatch.py --coven "$COVEN" --psyche "$PSYCHE"`. This control replaces the enrolled directory with a new directory at the same path and requires HTTP 403, `ProjectMismatch` and zero worker entries.

The protected-close runner copies the stopped producer, user and consumer state while keeping the original checkout in place. Its `--case issued` control must reach the copied-store refusal (HTTP 422, `AMBIGUOUS_RETRY_FORBIDDEN`). An earlier checkout refusal would leave the store check untested.

While a copied case runs, the original directories wait in a private `psyche-copied-home-*` directory beside the run's scratch directory, never inside it. That directory holds `copied-home-recovery.json`, which names each original path and the owning process. At the end the runner moves each working copy aside before deleting anything and renames each original back to its path. That rename never replaces anything a lingering process has recreated at the path. Where the platform offers no atomic no-replace rename, the original stays held. A normal run leaves no extra files. If an original cannot be restored, the runner exits nonzero with `CopiedStoresNotRestored` and names the directory it kept. That directory survives the scratch cleanup with owner-only permissions. It holds only the originals that were not restored, and its record has the status `retained`. An empty `originals` list means every store was restored and only the holding directory could not be removed. The record is replaced only once a new one is complete, so a failed update leaves the previous record in place. A record that still says `holding` belongs to a run that was interrupted or is still running. A cleanup failure is never reported as success, and the case's own failure is kept as the cause. The scratch home is deleted when the run exits, so inspect the kept stores in place, for example with read-only SQLite, or copy them into a new disposable home. Never move them over an existing directory. Once no qualification process is using them, remove the directory with `rm -rf`. It is in `/tmp`, so copy anything you need to keep before restarting the machine. A failed run's directory is never read by a later run.

## Authority and durable recovery

The signed invocation binds the request, occurrence fence, run, attempt, consumed decision, familiar revision, R0 read grant, runtime descriptor and the five-minute grant. For a previously unseen attempt, Psyche emits a fresh 256-bit challenge on the private child channel. Coven rechecks the durable grant while holding its transaction and signs the challenge nonce, issuer, audience, attempt, invocation key and digest, binding digest, request digest and issuance timestamp in the distinct host-admission signature domain. Psyche authenticates that response under its independent dispatch-authority pin. A bare packet submitted to `adopt` returns `live_authorization_required` for an unseen attempt. A closed channel or mismatched proof preserves the empty mapping. The permit expires after ten seconds or earlier at the grant, familiar freshness, familiar validity or key boundary. Psyche checks freshness inside the reservation transaction and again at actual host entry. Apply an observed key revocation through the local owner configuration. A revoked pin denies both admission and a current verified verdict. An expired dispatch grant can reopen the already reserved mapping. An expired producer pin can verify evidence within its signing windows when its historical identity and public key remain configured. On nonrevoking rotation, retain the original key alongside its successor. Verification reapplies the revised old-key validity to the binding, live admission and receipt. A shortened interval that still covers all signing times preserves the verified result.

Psyche commits the original canonical packet, exact independent pin, signed live proof, UTC admission time and local execution in one SQLite reservation transaction. Per-producer invocation and attempt uniqueness both apply. A differently signed request for the same key or a second key for the same attempt yields `correlation_conflict`. The effect host opens a separate ledger, rechecks the immutable reservation and fresh grant, commits its entry, computes the digest and commits the correlated result. Subsequent deliveries only read the original observation. Missing or temporarily unreadable host evidence returns `indeterminate` with the execution ID and a nonzero process exit. A restored host result permits recovery. Newly presented and previously retained terminal evidence must pass the same signature and result checks.

In a disposable qualification home, block a host result lookup after one successful adoption by taking an exclusive SQLite lock on `automation-host.sqlite3` in rollback-journal mode. A lookup during the lock returns `indeterminate`. Release the lock and confirm the original execution, result and single host count. The CLI integration suite also kills a separate process after observing its committed reservation while host entry is blocked. Reopening that store observes zero host entries and an indeterminate execution.

## Read the authenticated event stream

Negotiate event support by reading the `eventProfile` field from `automation host-count`. Subscription requires the exact value `psyche.automation.events.page.v1`. The original digest profile negotiates its existing invocation, audience and fresh admission fields independently. The event page profile applies to the single-digest invocation. A pair invocation sent to the events command returns `unsupported_event_profile`. After obtaining the execution ID through owner-local lookup, use the same signed invocation packet with the read-only events command. The query file uses `psyche.automation.events.request.v1` and includes the execution ID, a required `cursor` and a page `limit` from 1 to 8. Supply JSON null for the first page or for an explicit reset. The successful response is a `psyche.automation.events.page.v1` object. A refusal contains only the `status` code and the CLI exits unsuccessfully. The existing trust pin, original reservation, signed permit, result and receipt checks apply on each read. [Query, page and refusal schema](events/events.v1.schema.json) · [Golden query and page from the installed pair](events/golden.json)

```sh
psyche --config "$CONFIG" automation events --packet "$PACKET" --query "$QUERY"
```

Coven owns the occurrence, attempt, invocation and signed terminal evidence. Psyche owns this event stream. Its `streamId` is `sha256:` followed by the lowercase SHA-256 of the RFC 8785 serialization of the five string members in `stream`. Those members bind the producer instance, invocation key, attempt ID, Psyche execution ID and complete signed request digest. Each event carries only that stream ID, its sequence and its kind. Queries are limited to 4096 bytes, pages to 8192 bytes and signed packet input to 1 MiB. All lengths are UTF-8 JSON bytes before the CLI’s newline. The decoder requires every field, refuses duplicate and unknown members and accepts unsigned integer wire values through 2^53−1, subject to the narrower field bounds in the schema.

| Sequence | Event kind | Durable evidence |
|---|---|---|
| 1 | `reserved` | The same transaction records the exact authenticated packet, original pin, live permit and assigned execution. |
| 2 | `result_available` | The independent host committed the result for the original entry. The reader rechecks its correlation and digest before returning the event. |
| 3 | `receipt_verified` | The ledger committed the separately verified terminal receipt. Each read verifies its producer signature, decision time and match to the host result. The signed receipt remains authoritative for settlement. |

The immutable rows above are the event records. Writers commit each observation with its corresponding state in one transaction. A read uses the retained reservation snapshot, then reads the independent host result. A receipt already visible in the reservation snapshot requires its matching host result. A missing mapping returns `not_found`. With a valid reservation and no host result or receipt the stream ends at sequence 1. Inconsistent or unavailable evidence produces a structured refusal. The earlier v1 databases already contain these records, so the new reader can serve their history without a write or migration. Older binaries can still perform their original lookup and signed receipt verification. Disable the subscriber before rolling back the binary.

A subscriber verifies the page’s correlation against its own retained signed invocation and execution, then checks the stream ID, exact event kinds, consecutive sequence numbers, cursor and page bounds. It records accepted observations and their acknowledgement together before requesting the next page. The `after` member echoes the previous sequence and the returned cursor names the last event in this page, or `after` for an empty page. `hasMore` describes the committed facts available at that read. Each event identity is the pair of stream ID and sequence. Retries after restart may repeat an identity. An identical observation applies once. A changed duplicate, gap or foreign event leaves the prior acknowledged position intact.

The cursor’s `epoch` is the current UTC Unix day. At the next UTC day the reader returns `cursor_expired`. Reset explicitly with a null cursor and compare the replay with the subscriber’s retained observations. A cursor grants no authority. A future epoch or malformed query returns `invalid_event_request`, a foreign stream or execution returns `correlation_conflict`, a position beyond retained history returns `cursor_ahead` and an unknown event profile returns `unsupported_event_profile`. All three facts remain available across a cursor reset. The supported local transport, invocation profile, result format and signed receipt remain those documented above.

## Require owner approval for a protected step

The opt-in `coven.psyche.protected-step.v1` profile supports one owner-local operation, appending the fixed fixture marker to the owner's evidence store. The definition binds its evidence scope to the owner principal and automation. The protected operation accepts no caller-supplied path, command or marker content. Enable the profile only in the disposable qualification home.

```toml
[extensions."psyche.automation.protected-step.v1"]
enabled = true
```

In the proposal case, the owner calls `coven.automations.psyche.protected.prepare.v1` for the proposal-safe protected definition. Coven uses a Familiar historical-verification binding for identity and returns the signed Threads proposal. The proposal issues no dispatch-purpose or session-creation binding. Exact replay and `coven.automations.psyche.protected.lookup.v1` recover the same reference after restart. The existing R0 two-worker definition can receive a permit with `proposalSafe: true`. The authenticated decision determines which path applies.

For an additional step, the definition names the original pair's adoption key. Both enrolled workers must have returned their correlated results on that attempt, and the parent must still await settlement. Prepare binds the waiting graph, verifier assignment, step and scope to the approval requirement. Through the owner socket, `coven.automations.psyche.protected.approve.v1` authorizes one use of that requirement. Psyche records approval consumption and the protected write in one transaction. The producer holds parent settlement until a readback confirms the operation. Use lookup after a lost response and retain an indeterminate outcome whenever positive host evidence is missing.

Stop the issuing daemon before taking a matched backup. Keep the Coven store, authority keys, installation configuration, Psyche reservation store, pair-host ledger and protected-step database together, including SQLite sidecars. Disable fresh admission for recovery. The first protected continuation upgrades the participating parent store. Keep its continuation commitments and the protected-step database in the same recovery set. A predecessor that encounters an unfamiliar schema refuses to open it. To run the earlier digest reader, restore a compatible checkpoint in a separate private directory and keep the upgraded data for the current reader.

Run both installed controls from the Psyche checkout on macOS arm64. Supply the two current binaries, both enrolled worker binaries from that Psyche revision, and the two previous digest readers. The expiry control waits for the signed deadline on the issuer’s clock.

```sh
python3 -B profiles/authenticated-automation/qualify_protected.py --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" --previous-coven "$PREVIOUS_COVEN" --previous-psyche "$PREVIOUS_PSYCHE"
python3 -B profiles/authenticated-automation/qualify_protected.py --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" --previous-coven "$PREVIOUS_COVEN" --previous-psyche "$PREVIOUS_PSYCHE" --expiry-only
```

## Admit each worker assignment

For a pair execution the host permit admits the reservation and enters no worker. Before each worker, Psyche writes one request on the private child channel and waits for one answer.

```json
{"status":"worker_admission_challenge","nonce":"<64 lowercase hex>","executionId":"psyche-execution:<ULID>","role":"digest","assignmentDigest":"sha256:<hex>","dependency":null}
```

`role` is `digest` or `verifier`. `assignmentDigest` is the worker's existing assignment digest, which already commits the profile, execution, attempt, signed request, binding, enrolled grant and predecessor. `dependency` is `null` for the digest worker and the retained digest outcome for the verifier. Coven answers with a `coven.psyche.worker-admission.v1` permit signed by the dispatch-authority key in its own signature domain, `opencoven:coven-psyche-worker-admission:v1`. The permit repeats the host permit's issuer, audience, attempt, invocation key and digest, binding digest and request digest, and names the nonce, execution, role, assignment, dependency and issuance time.

Psyche accepts only the exact permit for the assignment it asked about. It refuses the host permit, a host-domain signature, a permit for the other role, assignment, dependency or execution, a replayed first-lane permit and a wrong nonce. The permit expires after ten seconds or earlier at the grant, familiar or key boundary, and Psyche rechecks it inside the worker's reservation and again at entry. A worker whose admission is withheld, unanswered, malformed or expired never enters. The execution then reports `indeterminate` with its execution ID. Later deliveries reopen the original mapping and never ask again, so a withheld verifier stays at zero entries after restart, including with `allowFresh = false`.

The original pair, `coven.psyche.two-lane-digest.v2` and `coven.psyche.role-catalog.v1` all use this exchange. A role-catalog lane is admitted under the binding its first admission recorded. The single-digest profile is unchanged. `pair-host-count` advertises `workerAdmission: coven.psyche.worker-admission.v1`. No store schema, record, digest or denial code changes.

Install a producer that implements the exchange before this host. An earlier producer closes the channel after the host permit, so a fresh pair execution against it reports `indeterminate` with both entry counts at zero. Existing mappings, results and receipts read as before. To roll back, reinstall the previous Psyche. A producer that implements the exchange uses the earlier single-permit pair exchange with a host that does not advertise `workerAdmission`.

```sh
cargo build --locked -p psyche-cli --example psyche-fault-worker
cargo test --locked -p psyche-cli --test automation admission
```

## Stop a running worker

While an admitted pair worker runs, Coven may stop it after an owner stop has committed (#99 row 15). It writes one line on the same channel, unasked. The line is a `coven.psyche.worker-stop.v1` permit, signed by the dispatch-authority key in its own signature domain, `opencoven:coven-psyche-worker-stop:v1`. The permit repeats the worker admission permit's issuer, audience, attempt, invocation key and digest, binding digest and request digest, and names the execution, role and assignment digest, the nonce of that worker's own `worker_admission_challenge` and the issuance time. It has no dependency field. It expires like the admission permit.

Psyche reads the channel while the worker runs. A permit for exactly the running worker kills it, waits for its exit and commits one row in `automation-pair-host.sqlite3`: execution, role, assignment, the exit observation (the stop permit's digest, exit code and signal) and the time. Psyche then reports:

```json
{"status":"worker_terminated","executionId":"psyche-execution:<ULID>","role":"digest","assignmentDigest":"sha256:<hex>"}
```

The process exits with code 4, like `indeterminate`. A termination is never a result and never a receipt. After a digest termination the verifier is never admitted. Replay, `lookup` and `adopt` with `allowFresh = false` report the same four fields from the row and enter nothing.

Any other line while the worker runs kills it as an unexpected exchange. That includes the admission permit sent again, a worker-admission signature, another role, assignment or execution, a wrong nonce and an expired permit. The execution then stays `indeterminate` with no row. Once the worker's terminal frame has been read, Psyche reads nothing more for that worker, so a result committed before the stop wins. The ledger enforces this: a result and a termination for the same worker exclude each other.

The first termination moves the worker ledger from `user_version` 1 to 2 in its own transaction. It adds the `terminations` table and two exclusion triggers, `terminations_after_result` and `results_after_termination`. Ledgers that never record a termination stay at version 1. An earlier Psyche cannot open a version 2 ledger. Its `lookup`, `adopt` and `pair-host-count` exit 5 with `{"status":"storage_unavailable"}` and leave the ledger unchanged, so roll back from an isolated pre-upgrade backup. On that backup the earlier reader returns the original `indeterminate` execution. An earlier Coven does not start on a store that recorded a termination. No ID prefix, record, digest or denial code changes.

## Compatibility and rollback

Existing operator commands and the main Psyche database continue to use their original schemas. The exchange creates two version-1 adjuncts under the private `data_dir`, `automation.sqlite3` and `automation-host.sqlite3`. Initialization is transactional. Unknown schema versions, foreign tables, incomplete schemas and mismatched commitments fail closed. Set `allowFresh = false` to stop new reservations while retaining the read paths. Stop both programs before taking a consistent backup of both adjuncts, their SQLite sidecars, the producer store and the owner trust configuration. Restore a matched checkpoint into a new private data directory. Preserve indeterminate attempts for reconciliation.

## Reproduce the shared vector

The five embedded schema files are byte-for-byte copies of the Coven v1 base and authority schemas under `spec/coven-automations` at commit `82c187fb0db677ee115a86be99966cf025c9e4e7`. The upstream MIT notice is included in the schema directory. [Immutable producer sources](https://github.com/OpenCoven/coven/tree/82c187fb0db677ee115a86be99966cf025c9e4e7/spec/coven-automations)

The deterministic cross-language fixture tests validate the three offline signature domains. Live challenge tests sign newly generated nonces using the test seed. The installed canary provisions the actual new owner-local producer key. The vector generator adapts the upstream authority fixture, signs with a deterministic public test seed and emits a complete pin and terminal exchange. With the exact Coven checkout at `$COVEN_SOURCE`, the following commands reproduce the shared file with SHA-256 `b317e0318af799405ea82bf525e49638ac422528c71dc8718b9076d78537d59a`.

```sh
node profiles/authenticated-automation/make-vector.cjs "$COVEN_SOURCE/spec/coven-automations/authority/v1/test-vectors.json" /tmp/psyche-paired-vector.json
cmp /tmp/psyche-paired-vector.json crates/psyche-coven/tests/fixtures/automation/paired.json
cargo test --locked -p psyche-coven --test automation
cargo build --locked -p psyche-cli --example psyche-fault-worker
cargo test --locked -p psyche-cli --test automation
```

The second command builds the diagnostic worker that the incomplete-observation controls enroll. A default `cargo test -p psyche-cli` builds it without that step.

## Recover an abandoned protected step

A producer and host enrolled in `coven.psyche.protected-step.v2` can settle the original pair after a never-approved step expires or the current owner withdraws it. The producer signs the pending digest and original correlation. Before asking the worker to reserve issuance, the producer durably records the signed approval, matching Threads consent and reservation for that attempt. The worker can then reserve the exact approval. If the signed deadline passes while the worker acknowledges the reservation, the original consent stays readable and the producer refuses late execution. An issued approval excludes either closure. For a verified expiry or withdrawal, the protected continuation graph ends in `failed` because its approval prerequisite was unmet, and its blocked node becomes `skipped`. Both original read-only results remain available for successful parent settlement. An unknown worker effect after issuance keeps the parent unresolved.

Enable the protected-step extension above and the following host extension in the disposable home before enrolling the producer definition in v2.

```toml
[extensions."psyche.automation.protected-close.v1"]
enabled = true
```

On the owner socket, call `coven.automations.psyche.protected.expire.v1` after the signed deadline, or `coven.automations.psyche.protected.withdraw.v1` with the current authority for the original activation grant. Supply the original adoption key, attempt, scope digest and approval reference. Recover both original results and the signed aggregate receipt with fresh admission disabled. Verify the signed receipt against the retained host ledgers and compare the two worker-entry counts, approval consumption count and protected marker count before and after recovery.

Preserve the producer continuity journal alongside the owner-private home. A pending snapshot alone cannot establish whether approval was issued later. For a qualified rollback to the earlier reader, restore its matched pre-opt-in backup. Whole-machine rollback that also rewinds the continuity witness requires an independent trusted history to establish what happened after that snapshot.

Run the following from the Psyche checkout. Supply the two prior v1-capable binaries for the rollback case. Each case creates a private disposable home, and the expiry case waits for the real signed deadline.

```sh
for scenario in expiry expiry-race withdrawal approval race issued rollback; do
  python3 -B profiles/authenticated-automation/qualify_protected_close.py --case "$scenario" --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" --previous-coven "$PREVIOUS_COVEN" --previous-psyche "$PREVIOUS_PSYCHE" || exit 1
done
```

## Settle a terminal verifier failure

The opt-in `coven.psyche.two-lane-digest.v2` profile adds one signed member to the pair request, `expectedDigest`. The digest worker hashes the signed text as before. The verifier recomputes the hash, requires the retained predecessor digest to equal it and then compares it with the signed expectation. A mismatch is the terminal failure `expectation_mismatch`. The worker grants are the same as in the original pair, and the descriptor version is `sha256-then-verify.2`. [Approved contract](https://github.com/OpenCoven/psyche/issues/120#issuecomment-7457397826) · [Receipt outcome amendment](https://github.com/OpenCoven/psyche/issues/120#issuecomment-7460318953)

Enroll the two workers for this profile under its own key in the disposable home. Enrollment of the original pair does not admit this profile, and this enrollment does not admit the original pair.

```toml
[extensions."psyche.automation.two-lane.v2"]
digestExecutable = "/absolute/psyche-digest-worker"
verifierExecutable = "/absolute/psyche-verifier-worker"

[extensions."psyche.automation.two-lane.v2".enrollment.digest]
id = "<owner-assigned digest worker ID>"
executableDigest = "sha256:<lowercase SHA-256 of that executable>"

[extensions."psyche.automation.two-lane.v2".enrollment.verifier]
id = "<owner-assigned verifier worker ID>"
executableDigest = "sha256:<lowercase SHA-256 of that executable>"
```

`psyche automation pair-host-count --profile coven.psyche.two-lane-digest.v2` advertises the profile, the enrollment and the two observed entry counts. Without `--profile` the command reports the original pair. An unknown or unenrolled profile returns `trust_unavailable`.

Both workers answer with one `psyche.automation.worker-outcome.v1` frame whose `outcome` is `succeeded` or `failed`. The aggregate uses `psyche.automation.two-lane-result.v2`. It carries `outcome`, both retained lane outcomes in dependency order and, on failure, `failedDependency` with the verifier's role and assignment digest. The operator status values are unchanged. A failed aggregate reads as `result_available` and, once its receipt is retained, `verified`.

A failure is terminal only when the enrolled executable matched before launch, the entry frame answered the fresh challenge before any input was sent, the worker wrote exactly one well-formed frame and exited zero inside the deadline, and the runtime recomputed the same outcome from the signed request. A missing, crossed or malformed frame, a nonzero exit, a timeout and a reported failure the signed request does not imply all stay `indeterminate`. An indeterminate attempt keeps its entry counts and is never re-entered. The digest worker has no deterministic failure, so a faulty first lane never admits the verifier.

To settle a failed aggregate, the producer signs its existing base receipt and authority sidecar with this exact outcome. It names no `failureClass`. The producer keeps a closed class vocabulary for its own attempts, and the verifier entry carries the cause. A succeeded aggregate keeps `disposition: succeeded`. Any other pairing is refused with `correlation_conflict`, and so is a `failed` receipt on the original pair or the single-digest profile.

```json
{"disposition":"failed","partialFailures":[{"step":"verifier","reason":"expectation_mismatch","recovered":false}],"recoveryDisposition":"not_required"}
```

No store schema changes. The failed outcome is retained as the verifier's response in the existing pair-host ledger. A protected step cannot continue a pair of this profile. To roll back, remove the v2 enrollment and the v2 definition. An earlier reader refuses a v2 packet at its request profile and still verifies original-pair and single-digest receipts from the same stores. Take the matched backup described above before enrolling.

The CLI suite drives the real workers through failure, exact replay, restart with fresh admission disabled, complete and incomplete restore, and every refused receipt pairing. A diagnostic worker built as an example target exercises the incomplete observations. It is never installed.

```sh
cargo build --locked -p psyche-cli --example psyche-fault-worker
cargo test --locked -p psyche-cli --test automation
cargo test --locked -p psyche-runtime pair_worker
```

## Run the role-catalog pair

The experimental opt-in `coven.psyche.role-catalog.v1` profile runs catalog v1's digest and verifier roles as the same two lanes, with the same workers and grants. The producer pins the role catalog by digest and signs an enrollment of one worker per role, each with an explicit familiar restriction. Admission, binding and result rules are in [the orchestration role profile](../orchestration-roles/README.md#coven-role-catalog-profile).

Enroll the two workers under this profile's own key. The signed enrollment must equal this one exactly. Neither two-lane enrollment admits this profile, and this one admits neither of them.

```toml
[extensions."psyche.automation.role-catalog.v1"]
digestExecutable = "/absolute/psyche-digest-worker"
verifierExecutable = "/absolute/psyche-verifier-worker"

[extensions."psyche.automation.role-catalog.v1".enrollment]
catalogDigest = "sha256:82a3236df417fa7dfa109838c7af48ceebe76aaa0528361a09f32b40e637e19e"

[[extensions."psyche.automation.role-catalog.v1".enrollment.workers]]
role = "digest"
id = "<owner-assigned digest worker ID>"
executableDigest = "sha256:<lowercase SHA-256 of that executable>"
familiarRestriction = "unrestricted"

[[extensions."psyche.automation.role-catalog.v1".enrollment.workers]]
role = "verifier"
id = "<owner-assigned verifier worker ID>"
executableDigest = "sha256:<lowercase SHA-256 of that executable>"
familiarRestriction = "unrestricted"
```

An enrollment for another catalog, or without exactly one digest and one verifier worker, makes every automation command report `trust_unavailable`.

`psyche automation pair-host-count --profile coven.psyche.role-catalog.v1` advertises the profile, the enrollment, `supportedCatalogs` and the two observed entry counts.

The first admission binds the admitted assignments to the execution in `automation-role-host.sqlite3` before either lane enters. Later commands reopen the original execution under that binding and never recreate it. Lane evidence without its binding reads as `storage_unavailable`. A different bound set reads as `correlation_conflict`. The aggregate uses `psyche.automation.role-catalog-result.v1` and carries `catalogDigest` and `admittedDigest`. Receipts settle as for the original pair. Events and protected steps are not offered for this profile.

To roll back, remove the enrollment: fresh role-catalog admissions then report `trust_unavailable`, and existing executions still reopen and verify. Back up `automation-role-host.sqlite3` with the other stores. A restore without it leaves role-catalog executions `storage_unavailable` until the matching copy returns.

```sh
cargo build --locked -p psyche-cli --example psyche-fault-worker
cargo test --locked -p psyche-cli --test automation role_catalog
cargo test --locked -p psyche-coven --test role_catalog_packet
```

## Run the working roles

The experimental opt-in `coven.psyche.role-catalog.v2` profile runs catalog v2's `implementer` and `reviewer` roles as two lanes. The implementer proposes, and its result settles only with the reviewer's approval of that exact proposal, from a different enrollment. Admission, the operation and the result are in [the orchestration role profile](../orchestration-roles/README.md#coven-role-catalog-v2-profile).

Enroll the two workers under this profile's own key. The signed enrollment must equal this one exactly. No other enrollment admits this profile, and this one admits no other profile.

```toml
[extensions."psyche.automation.role-catalog.v2"]
implementerExecutable = "/absolute/psyche-implementer-worker"
reviewerExecutable = "/absolute/psyche-reviewer-worker"

[extensions."psyche.automation.role-catalog.v2".enrollment]
catalogDigest = "sha256:d4a8dc99c987a9fddbc267b1682d3b20c1b0cc0d65b15e877329d89b12acedf1"

[[extensions."psyche.automation.role-catalog.v2".enrollment.workers]]
role = "implementer"
id = "<owner-assigned implementer worker ID>"
executableDigest = "sha256:<lowercase SHA-256 of that executable>"
familiarRestriction = "unrestricted"

[[extensions."psyche.automation.role-catalog.v2".enrollment.workers]]
role = "reviewer"
id = "<owner-assigned reviewer worker ID>"
executableDigest = "sha256:<lowercase SHA-256 of that executable>"
familiarRestriction = "unrestricted"
```

The two workers must have different IDs and different executables. An enrollment that gives one of them both lanes, names another catalog, lacks exactly one implementer and one reviewer, or carries any other member, such as a worker's own grant, makes every automation command report `trust_unavailable`.

`psyche automation pair-host-count --profile coven.psyche.role-catalog.v2` advertises the profile, the enrollment, `supportedCatalogs` and the observed entry counts in implementer and reviewer order.

| Signed text | Report | Aggregate | Receipt outcome that settles it |
|---|---|---|---|
| Not empty | `result_available` | `succeeded` | `succeeded` |
| Empty | `result_available` | `failed`, `failedDependency` names the reviewer | `failed` with one partial failure: step `reviewer`, reason `review_rejected`, `recovered` false, and `recoveryDisposition` `not_required` |
| Any, with a lane that did not complete | `indeterminate` | none | none |

- The first admission binds the admitted assignments in `automation-role-host.sqlite3` before either lane enters. Each lane then needs its own worker admission and is claimed in `automation-lane-host.sqlite3`.
- A packet that signs one enrollment into both roles, names a role outside catalog v2, or commits a descriptor that grants a worker more than its role ceiling is `grant_denied` before any store is created.
- Later commands reopen the original execution, binding and lanes. A lane that was claimed and retained nothing is never entered again.
- Lane evidence without its binding reads as `storage_unavailable`. A different bound set reads as `correlation_conflict`. A binding without its lane evidence reads as `indeterminate`.
- Events and protected steps are not offered for this profile.

To roll back, remove the enrollment: fresh admissions of this profile then report `trust_unavailable`, and existing executions still reopen and verify. Back up `automation-role-host.sqlite3` and `automation-lane-host.sqlite3` with the other stores.

```sh
cargo build --locked -p psyche-cli --example psyche-fault-worker --example psyche-fault-reviewer
cargo test --locked -p psyche-cli --test automation
cargo test --locked -p psyche-coven --test role_review_packet --test role_review_profile
cargo test --locked -p psyche-runtime review_worker
```

`psyche-fault-reviewer` is a diagnostic reviewer for negative controls. It approves an empty proposal and forges other verdicts on request. It is an example target, is never installed, and runs only when a test enrolls its exact bytes.

## Qualify the installed pair

Check out the two signed candidate commits named in the paired PRs or their immutable #18 qualification record. From each clean checkout, build the locked CLI binaries with the repository's pinned toolchain, then install them into a new owner-private directory.

```sh
install_root="$(mktemp -d)"
git -C "$COVEN_SOURCE" verify-commit "$COVEN_SHA"
git -C "$PSYCHE_SOURCE" verify-commit "$PSYCHE_SHA"
test "$(git -C "$COVEN_SOURCE" rev-parse HEAD)" = "$COVEN_SHA"
test "$(git -C "$PSYCHE_SOURCE" rev-parse HEAD)" = "$PSYCHE_SHA"
(cd "$COVEN_SOURCE" && cargo build --locked -p coven-cli --bin coven --target-dir "$install_root/coven-target")
(cd "$PSYCHE_SOURCE" && cargo build --locked -p psyche-cli --bin psyche --target-dir "$install_root/psyche-target")
install -m 500 "$install_root/coven-target/debug/coven" "$install_root/coven"
install -m 500 "$install_root/psyche-target/debug/psyche" "$install_root/psyche"
```

Use the trusted maintainer signing identity when verifying the commits. Run the canary with both installed native executables on macOS or Linux. Supply a new private output directory. It starts three disposable producer homes and exercises a dropped acknowledgement, changed correlation with withdrawal and exported-packet refusal on a second empty consumer store, and interrupted recovery. Each scenario restarts the producer against the same stores and verifies the independent host count. The saved data includes the public producer pin, synthetic signed receipt, verifier configuration and consistent SQLite backups. The temporary producer home owns the signing keys and is discarded.

```sh
python3 -IB profiles/authenticated-automation/qualify_installed.py --coven /absolute/coven --psyche /absolute/psyche --evidence-dir /new/private-dir
/absolute/psyche --config /new/private-dir/verify.toml automation verify --receipt /new/private-dir/receipt.json
```

The second command reopens the saved public evidence and local host result with fresh admissions disabled. It must return `status: verified` for the original execution while Coven is offline. After copying this evidence directory elsewhere, set `data_dir` in its `verify.toml` to the new absolute path of the copied `data` directory, retain owner-private permissions and pass the copied config and receipt paths. Offline verification reads the locally pinned key and requires no socket connection. [Installed qualification runner](qualify_installed.py)

## Qualify terminal failure and interruption on the installed pair

Both runners are macOS only, because the two workers run under the macOS sandbox. Each creates its producer home, keys, stores and worker ledger under a new temporary directory and removes it on exit. Neither changes the installed binaries or touches any other state. Pass absolute paths to the four installed executables.

`qualify_outcome.py` needs a pair that implements `coven.psyche.two-lane-digest.v2`. It first settles one single-digest and one original-pair receipt and copies the stopped home as the matched pre-opt-in backup. It then enrolls the outcome profile and drives one authenticated verifier failure with a retained digest success.

```sh
python3 -B profiles/authenticated-automation/qualify_outcome.py \
  --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" \
  --previous-coven "$PREVIOUS_COVEN" --previous-psyche "$PREVIOUS_PSYCHE"
python3 -B profiles/authenticated-automation/qualify_outcome.py --lose-dispatch-ack \
  --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER"
python3 -B profiles/authenticated-automation/qualify_outcome.py --expectation match \
  --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER"
```

The runner recomputes both lane outcomes, the dependency and the failed dependency from the signed packet and the independently read worker ledger. It requires one new entry per worker on one producer attempt, the exact failed receipt outcome, a failed attempt and run with a null failure class, and identical bytes on exact replay. A changed assignment, dependency, entry, outcome, expectation, profile or revision is refused by the producer. A packet with a changed request, worker enrollment or attempt is refused by the consumer. After restart and after a complete restore, both with fresh admission disabled, the same aggregate and receipt verify with unchanged entry counts.

Two incomplete restores are observed. Without the worker ledger, `verify`, `lookup` and `adopt` return `indeterminate`. Without the execution store, they return `not_found`, `not_found` and `admissions_disabled`. Neither restore returns a result or enters a worker.

With both previous executables, the previous Psyche still verifies the earlier receipts in the opted-in stores and refuses the outcome packet and receipt. The previous pair is then started on a copy of the opted-in home, where the outcome definition, attempt and receipt are still stored. It reopens both earlier receipts, refuses the outcome key and leaves the outcome attempt and every entry count unchanged. Last, the previous pair reopens both earlier receipts from the matched pre-opt-in backup.

`qualify_interrupt.py` runs scenario 12 against unmodified binaries with the `before-verifier-result` qualification checkpoint enabled only in the disposable profile. The runner checks that the verifier has exited, both entries exist and only the digest result is retained. For `after`, it locks the data directory before releasing the checkpoint and waits for the verifier result to commit. A missing checkpoint or an unexpected ledger state fails the run. The checkpoint grants no authority.

```sh
for scenario in before after control; do
  python3 -B profiles/authenticated-automation/qualify_interrupt.py --case "$scenario" \
    --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" || exit 1
done
```

- `before` commits the verifier's entry, lets the worker exit, and kills Psyche while it waits to commit the terminal result. The execution, both lane claims, both entries, the digest result and the original worker attempt are retained byte for byte. The lane stays `indeterminate` through reopen, restart with fresh admission disabled and complete restore. Dispatch replay is refused and no worker is entered again.
- `after` kills Psyche after the terminal result commits and before it reads the result back. A fresh process recovers both results and the aggregate under the same execution and attempt. The producer settles it, and the receipt verifies after restart and complete restore.
- `control` holds the same commit and releases it without a kill. The dispatch completes normally.

Add `--expectation mismatch` on a pair that implements the outcome profile to hold the terminal failure write instead. A failure whose write was interrupted stays `indeterminate`. It becomes a terminal failure only once the authenticated outcome is committed. Containment of a worker that survives its host remains with the execution host. [Scenario table](../../conformance/automation-adoption/SCENARIOS.md) · [Outcome runner](qualify_outcome.py) · [Interruption runner](qualify_interrupt.py)

## Qualify an owner stop on the installed pair

`qualify_stop.py` sends the owner's `coven.automations.attempt.cancel.v1` for the exact attempt at three points of a live pair execution. It needs a pair that implements worker admission, and it is macOS only like the runners above. After advertising the ordinary owner enrollment, the runner adds one qualification checkpoint to that disposable profile's private configuration. The runtime records a marker in a fresh mode-0700 directory and waits for the runner's release before issuing the host challenge, after retaining the digest entry, or before retaining the verifier result. The checkpoint can only delay or fail the local consumer; it cannot grant authority, alter a protocol frame or synthesize evidence. The installed binaries run unmodified.

```sh
for scenario in before between race; do
  python3 -B profiles/authenticated-automation/qualify_stop.py --case "$scenario" \
    --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" || exit 1
done
```

- `before` stops the Psyche process before it prints its host challenge. The stop commits as `CANCEL_PENDING`, the producer withholds the host permit and both entry counts stay zero. The same stop then answers `cancelled`, and reconciliation reports `confirmed_no_entry`. After restart with fresh admission disabled the answers are the same, there is no mapping and no receipt.
- `between` stops the digest worker after its entry commits. The stop commits while that worker is still running, with counts `[1, 0]`. The producer withholds the verifier's admission and the dispatch answers `CANCEL_PENDING`. The digest claim, entry and result are retained, and no verifier claim exists. The execution stays `indeterminate` and the stop stays pending through reopen, restart with fresh admission disabled and complete restore. Dispatch replay is refused and the verifier count stays zero.
- `race` holds the verifier's terminal write after both workers were admitted, commits the stop and releases the write. Exactly one outcome is retained. The producer settles it on the original attempt, the receipt verifies after restart and complete restore, and a later stop is refused with `ILLEGAL_TRANSITION`.

`--case rollback` takes `--previous-coven` and `--previous-psyche` and sends no stop. The candidate pair settles one single-digest and one pair receipt through worker admission. The previous pair is then started on a copy of that home. It must reopen and verify both receipts with unchanged entry and attempt counts, and the candidate pair must read them again afterwards. A producer store that holds an owner stop is not covered: an earlier producer refuses that store, as the producer's contract states.

A stop that commits after a worker entered does not undo that worker. Its outcome stays pending until the original result is retained or the execution host authenticates containment. Add `--expectation mismatch` to stop the outcome profile's failing pair instead. A missing, stale, unsafe or unreleased qualification checkpoint fails closed; do not interpret that failure as stop evidence. [Stop runner](qualify_stop.py)

## Qualify a worker timeout and a lost effect reply on the installed pair

`qualify_timeout.py` runs two cases on a pair that implements worker admission, macOS only like the runners above. The binaries run unmodified. Both cases keep the original R0 read grant and the runner grants nothing.

```sh
cargo build --locked -p psyche-cli --example psyche-fault-worker
python3 -B profiles/authenticated-automation/qualify_timeout.py --case timeout \
  --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" \
  --fault-worker "$PWD/target/debug/examples/psyche-fault-worker" || exit 1
python3 -B profiles/authenticated-automation/qualify_timeout.py --case ambiguous \
  --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" || exit 1
```

- `timeout` enrolls the diagnostic worker as the verifier. The signed request text and the granted project file both carry `fault:hang`, so the verifier enters and then outlives the runtime's worker deadline. The runtime ends it, and no worker process from the disposable home survives. The digest claim, entry and result and the verifier claim and entry are retained, both counts are one and the execution is `indeterminate`. The runner then waits until the signed grant and the run deadline have both passed. Through that wait, restart with fresh admission disabled and complete restore, lookup stays `indeterminate` with the original execution ID. Dispatch replay is refused, reconciliation reports no result and no receipt, no worker enters and the producer keeps one attempt.
- `ambiguous` holds the verifier's terminal write as `qualify_interrupt.py --case after` does, so the worker's result commits and Psyche is killed before the producer reads it. Reconciliation reports `result_available` with no receipt. Before settlement, after restart with fresh admission disabled and after settlement, `coven.automations.attempt.retry.v1` naming the attempt `ambiguous` is refused with `AMBIGUOUS_RETRY_FORBIDDEN`. Naming `timed_out` or `failed` is refused with `AUTHORITY_REQUIRED`, because a Psyche run is never retried through the generic route. A second request for the same automation is refused with `OVERLAP_FORBIDDEN` and opens no attempt. Exact replay returns the original result on the original attempt, which settles once. Its receipt verifies after complete restore.

Neither case establishes containment of a worker that outlives its host process. That evidence belongs to the execution host. [Timeout and ambiguity runner](qualify_timeout.py)

## Qualify the role-catalog pair on the installed pair

Three runners cover the `coven.psyche.role-catalog.v1` profile on installed binaries. They need a pair that implements worker admission and the role-catalog profile, and they are macOS only like the runners above. Each creates its producer home, keys and stores under a new temporary directory and removes it on exit. The binaries run unmodified and the runners grant nothing.

`qualify_role.py` swaps a role-catalog lane into the pair and owner-stop runners. The lane pins catalog v1 in the request, declares `psycheFamiliarRestrictions` for both roles and enrolls one worker per role. It recomputes the admitted set and both assignment digests from the signed packet and the catalog v1 pins.

```sh
for scenario in pair before between race; do
  python3 -B profiles/authenticated-automation/qualify_role.py --case "$scenario" \
    --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" || exit 1
done
```

- `pair` requires the host to advertise worker admission and catalog v1, one entry per worker on one attempt, identical bytes on exact replay and a verified receipt. After restart with fresh admission disabled the result and receipt are unchanged.
- `before`, `between` and `race` are the [owner-stop cases](#qualify-an-owner-stop-on-the-installed-pair) on this lane, with the same hold points and the same window refusals.

`qualify_role_interrupt.py` runs the delivered interruption runner on the same lane and adds a lost acknowledgement.

```sh
for scenario in before control lost-ack; do
  python3 -B profiles/authenticated-automation/qualify_role_interrupt.py --case "$scenario" \
    --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" || exit 1
done
```

- `before` and `control` are the [scenario 12 cases](#qualify-terminal-failure-and-interruption-on-the-installed-pair). The complete restore includes `automation-role-host.sqlite3`.
- `lost-ack` lets both lanes commit and never reads the dispatch reply. After restart with fresh admission disabled, reconcile reports `result_available` on the original execution and attempt. The recomputed role assignments match, the result settles once and the receipt verifies. A second restart and a complete restore change nothing, and the worker ledger rows stay byte-identical.

There is no `after` case for this profile. The interruption runner holds Psyche after the terminal commit with the data-directory lock. Psyche takes that lock only for a packet that can carry a protected step, and a role-catalog packet cannot. `lost-ack` is the recovery case for a committed result. A kill between the terminal commit and the read-back is not qualified for this profile.

`qualify_m5_upgrade.py` reads receipts from a previous pair on the current one. Pass the previous pair's own workers.

```sh
python3 -B profiles/authenticated-automation/qualify_m5_upgrade.py \
  --coven "$COVEN" --psyche "$PSYCHE" \
  --previous-coven "$PREVIOUS_COVEN" --previous-psyche "$PREVIOUS_PSYCHE" \
  --digest "$PREVIOUS_DIGEST_WORKER" --verifier "$PREVIOUS_VERIFIER_WORKER"
```

The previous pair settles one single-digest and one original-pair receipt, and the stopped home is copied as the matched backup. On a copy, the current Psyche verifies both receipts offline with fresh admission disabled, and its output must equal the previous Psyche's byte for byte. The current pair then serves both receipts with no new attempt and unchanged entry counts, also after a restart. The backup's stores must be unchanged, and the previous pair must still serve both receipts from a fresh copy of it. A previous producer may refuse a store that a newer producer has opened, so roll back from the matched backup. [Role-catalog runner](qualify_role.py) · [Interruption and lost acknowledgement](qualify_role_interrupt.py) · [Previous-pair receipts](qualify_m5_upgrade.py)

## Qualify the working roles on the installed pair

`qualify_review.py` covers the `coven.psyche.role-catalog.v2` profile on installed binaries. It needs a pair that implements the working roles, and it is macOS only like the runners above. It creates its producer home, keys and stores under a new temporary directory and removes it on exit. The binaries run unmodified and the runner grants nothing.

```sh
for scenario in approve reject refuse lost-ack; do
  python3 -B profiles/authenticated-automation/qualify_review.py --case "$scenario" \
    --coven "$COVEN" --psyche "$PSYCHE" \
    --implementer "$IMPLEMENTER_WORKER" --reviewer "$REVIEWER_WORKER" || exit 1
done
```

Every case recomputes the whole aggregate from the signed packet and the catalog v2 pins: the admitted set, both assignment digests, both lane frames and the outcome. Only the two entry digests come from the retained result. It also requires the two signed workers to differ in ID and executable, and the lane ledger to name two different workers on the one attempt.

- `approve` signs a proposal. The implementer's result with no review, with itself twice, as a self-approval and with the opposite verdict is each refused at settlement with `ADOPTION_REPLAY_MISMATCH` and leaves no receipt. The honest aggregate then settles and verifies. After a restart with fresh admission disabled the result, receipt, entry counts and lane rows are unchanged.
- `reject` signs an empty proposal. The aggregate is `failed` and names the reviewer, and it settles only with one partial failure: step `reviewer`, reason `review_rejected`.
- `refuse` shows each refusal as a structured denial with no attempt and no role or lane store:

  | Refused | Surface | Consumer | Producer |
  |---|---|---|---|
  | Widened grant | A definition that asks for more than `analysis.read` | | `VALIDATION_FAILED` |
  | Unknown role | A definition restriction for a role outside catalog v2 | | `VALIDATION_FAILED` |
  | Self-review | One worker ID, one executable, or the implementer role, in both lanes | `trust_unavailable` | `CAPABILITY_UNSUPPORTED` |
  | Unknown role | An enrolled role outside catalog v2, or a catalog v1 role | `trust_unavailable` | `CAPABILITY_UNSUPPORTED` |
  | Widened grant | A reviewer enrollment that carries its own grant | `trust_unavailable` | `CAPABILITY_UNSUPPORTED` |

  The same home then runs the honest enrollment through `approve`. The signed-packet forms of these refusals (`grant_denied`) need a producer key and are covered by `crates/psyche-cli/tests/automation.rs`, not by this runner.
- `lost-ack` lets both lanes commit and never reads the dispatch reply. After a restart with fresh admission disabled, reconcile reports `result_available` on the original execution and attempt. The recomputed assignments match, the result settles once and the receipt verifies. A second restart and a complete restore of the three stores change nothing, and the lane rows stay byte-identical.

`readback` reads a catalog v1 receipt from a previous pair on the current one. Pass the previous pair's binaries and its own digest and verifier workers.

```sh
python3 -B profiles/authenticated-automation/qualify_review.py --case readback \
  --coven "$COVEN" --psyche "$PSYCHE" \
  --implementer "$IMPLEMENTER_WORKER" --reviewer "$REVIEWER_WORKER" \
  --previous-coven "$PREVIOUS_COVEN" --previous-psyche "$PREVIOUS_PSYCHE" \
  --digest "$PREVIOUS_DIGEST_WORKER" --verifier "$PREVIOUS_VERIFIER_WORKER"
```

The previous pair settles one `coven.psyche.role-catalog.v1` receipt, and the stopped home is copied as the matched backup. On a copy, the current Psyche, which also enrolls the working roles, verifies that receipt offline with fresh admission disabled, and its output must equal the previous Psyche's byte for byte. The current pair then serves the receipt with no new attempt, unchanged catalog v1 entry counts and no working-role entry, also after a restart. The backup's stores must be unchanged, and the previous pair must still serve the receipt from a fresh copy of it.

There is no kill between a lane's terminal commit and its read-back, for the [reason given for the role-catalog pair](#qualify-the-role-catalog-pair-on-the-installed-pair): this runner has no way to hold that point with unmodified binaries. `lost-ack` is the recovery case for a committed result. An owner stop between the two lanes is covered at the producer by Coven's test `a_stop_between_the_working_lanes_withholds_the_reviewer`, not on the installed pair.

## Placed review pair

The experimental `coven.psyche.role-catalog.v3` request reuses catalog v2 and the same operation. Enable it only in a disposable home under the separate `psyche.automation.role-catalog.v3` extension. The descriptor version is `role-catalog.3`. Neither earlier extension authorizes v3. The signed invocation retains the exact owner enrollment and adds two `familiarSelections` in implementer then reviewer order. Each choice commits its position, worker ID, exact role ID and canonical snapshot digest. A snapshot binds producer instance, stable familiar ID, identity digest, Order and a bounded membership list including role/skill digests. The selected active entry must agree with the declared specialization, restriction and pinned vocabulary. The producer vouches for the supplied snapshot. Psyche never opens local identity files.

The admitted schema `psyche.experimental.role_assignment.v2` adds `familiar_selections` to the old assignment fields. The durable role store retains the complete bytes. Both lane digests and `psyche.automation.role-catalog-result.v3` commit the new admitted digest. Replay checks the original signed selection. Changes to current policy can stop fresh entry and cannot replace historical roles. The existing grant intersection, attempt fence, proposal dependency and revocation rules remain in effect.

Run the working-role command above with `--placement a` or `--placement b` and case `approve`, `reject` or `lost-ack`. The runner checks the durable bytes against its independent reconstruction, then disables new submissions and changes current membership before restart. Generate the two deterministic cross-repository byte vectors with `python3 placement/generate.py` from this directory. The only independent difference is the first role ID. Changes of attempt, instance or enrollment are unnecessary.

For the integrated lifecycle qualification, place the exact candidate `coven`, `psyche`, `psyche-implementer-worker` and `psyche-reviewer-worker` binaries in one private directory. Run `python3 -B profiles/authenticated-automation/qualify_placement.py "$BINARIES" CASE`, where `CASE` is `switch`, `host`, `first`, `between`, `claimed`, `crash`, `definition`, `worker`, `executable` or `unrelated`. `switch` retains one disposable installation while it moves A to B, revokes A, verifies B, rejects stale A, restores A, loses one acknowledgement and inspects every historical receipt. The interrupt cases hold the named admission boundary, change the current owner authorization or kill the adopter, and prove the original attempt remains correlated and cannot be redispatched. The reservation cases cover active, disabled and missing selection files while preserving a disjoint generic workload.

| Route | Required behavior for isolated qualification |
|---|---|
| Fresh owner dispatch, scheduled or definition-driven execution | Require the exact authorized request, automation revision, enrollment and selection at signing. No generic override or fallback. |
| Host reservation and both worker challenges | Recheck the owner projection and existing live authority before fresh entry. |
| Direct adapter input | Require the signed binding, producer pin, exact enrollment, independently valid selections and live permits. No caller-provided generic flag. |
| Replay, lost acknowledgement and historical verification | Use original admitted bytes and execution. Do not reacquire a different choice or enter twice. |
| Rollback | Keep the owner reservation disabled, disable fresh admission and retain the signed packets, original verifier and matched stores for reconciliation. |

Before broader enforcement, the owner must confirm route coverage across all installations and legacy producers. Disable any fresh familiar route lacking trustworthy classification. Ordinary legacy workloads keep their existing reader and profile. This qualification exercises deterministic workers only.

The producer label `local-authority` can repeat across installations. Each membership projection therefore pins the trusted dispatch key ID as `authorityKeyId`. Signing compares it against the binding, admission against the verified pin, and historical checking against the original authentication. Rotate the owner projection before new work under a replacement key. Key rotation never creates a distinct familiar for separation.
