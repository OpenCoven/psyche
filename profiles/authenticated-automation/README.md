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

## Authority and durable recovery

The signed invocation binds the request, occurrence fence, run, attempt, consumed decision, familiar revision, R0 read grant, runtime descriptor and the five-minute grant. For a previously unseen attempt, Psyche emits a fresh 256-bit challenge on the private child channel. Coven rechecks the durable grant while holding its transaction and signs the challenge nonce, issuer, audience, attempt, invocation key and digest, binding digest, request digest and issuance timestamp in the distinct host-admission signature domain. Psyche authenticates that response under its independent dispatch-authority pin. A bare packet submitted to `adopt` returns `live_authorization_required` for an unseen attempt. A closed channel or mismatched proof preserves the empty mapping. The permit expires after ten seconds or earlier at the grant, familiar freshness, familiar validity or key boundary. Psyche checks freshness inside the reservation transaction and again at actual host entry. Apply an observed key revocation through the local owner configuration. A revoked pin denies both admission and a current verified verdict. An expired dispatch grant can reopen the already reserved mapping. An expired producer pin can verify evidence within its signing windows when its historical identity and public key remain configured. On nonrevoking rotation, retain the original key alongside its successor. Verification reapplies the revised old-key validity to the binding, live admission and receipt. A shortened interval that still covers all signing times preserves the verified result.

Psyche commits the original canonical packet, exact independent pin, signed live proof, UTC admission time and local execution in one SQLite reservation transaction. Per-producer invocation and attempt uniqueness both apply. A differently signed request for the same key or a second key for the same attempt yields `correlation_conflict`. The effect host opens a separate ledger, rechecks the immutable reservation and fresh grant, commits its entry, computes the digest and commits the correlated result. Subsequent deliveries only read the original observation. Missing or temporarily unreadable host evidence returns `indeterminate` with the execution ID and a nonzero process exit. A restored host result permits recovery. Newly presented and previously retained terminal evidence must pass the same signature and result checks.

In a disposable qualification home, block a host result lookup after one successful adoption by taking an exclusive SQLite lock on `automation-host.sqlite3` in rollback-journal mode. A lookup during the lock returns `indeterminate`. Release the lock and confirm the original execution, result and single host count. The CLI integration suite also kills a separate process after observing its committed reservation while host entry is blocked. Reopening that store observes zero host entries and an indeterminate execution.

## Compatibility and rollback

Existing operator commands and the main Psyche database continue to use their original schemas. The exchange creates two version-1 adjuncts under the private `data_dir`, `automation.sqlite3` and `automation-host.sqlite3`. Initialization is transactional. Unknown schema versions, foreign tables, incomplete schemas and mismatched commitments fail closed. Set `allowFresh = false` to stop new reservations while retaining the read paths. Stop both programs before taking a consistent backup of both adjuncts, their SQLite sidecars, the producer store and the owner trust configuration. Restore a matched checkpoint into a new private data directory. Preserve indeterminate attempts for reconciliation.

## Reproduce the shared vector

The five embedded schema files are byte-for-byte copies of the Coven v1 base and authority schemas under `spec/coven-automations` at commit `82c187fb0db677ee115a86be99966cf025c9e4e7`. The upstream MIT notice is included in the schema directory. [Immutable producer sources](https://github.com/OpenCoven/coven/tree/82c187fb0db677ee115a86be99966cf025c9e4e7/spec/coven-automations)

The deterministic cross-language fixture tests validate the three offline signature domains. Live challenge tests sign newly generated nonces using the test seed. The installed canary provisions the actual new owner-local producer key. The vector generator adapts the upstream authority fixture, signs with a deterministic public test seed and emits a complete pin and terminal exchange. With the exact Coven checkout at `$COVEN_SOURCE`, the following commands reproduce the shared file with SHA-256 `b317e0318af799405ea82bf525e49638ac422528c71dc8718b9076d78537d59a`.

```sh
node profiles/authenticated-automation/make-vector.cjs "$COVEN_SOURCE/spec/coven-automations/authority/v1/test-vectors.json" /tmp/psyche-paired-vector.json
cmp /tmp/psyche-paired-vector.json crates/psyche-coven/tests/fixtures/automation/paired.json
cargo test --locked -p psyche-coven --test automation
cargo test --locked -p psyche-cli --test automation
```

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
