# Read-only rehearsal

[Issue #175](https://github.com/OpenCoven/psyche/issues/175) covers an opt-in worker and an owner-side comparison of two alternatives. This component proposes bytes only. There is no runtime enrollment, staging grant, promotion command or change to existing worker profiles. macOS enrollment remains deferred pending containment evidence. Run the tests with synthetic inputs only.

## Reproduce

```sh
cargo test --locked -p psyche-cli --test rehearsal
# On macOS with the existing signed digest worker prerequisites
cargo test --locked -p psyche-cli --test automation unix::checker_finite::rehearsal_requires_distinct_owner_bound_checks_and_preserved_inputs -- --exact
```

The first command runs both strategies for three controlled inputs and rejects malformed or widened requests. The second checks the independent startup outputs using installed digest and verifier workers, signed settlements and a reopened intent. Its supervisor measurements are controlled test data. Neither command proves isolation, resource enforcement or production acceptance.

## Worker

Build with `cargo build --locked -p psyche-cli --bin psyche-rehearsal-worker`. The worker reads one strict JSON line from stdin, emits one candidate on stdout and exits. Use a fresh process for each attempt. The supervisor must pin the binary, allocate a unique attempt, enforce read-only containment and deadlines, and retain its own measurements. No credentials, ambient project access, networking, subprocesses or live writes are permitted. Without a qualified host, refuse scheduling. A standalone process with an empty environment provides no such isolation.

Supply exactly `profile` (`psyche.rehearsal.read-only.v1`), `attempt` (owner-issued SHA-256 commitment), `strategy` (`direct` or `staged`), `scenario`, `input` (up to 4096 UTF-8 bytes) and `inputDigest` (SHA-256 of those bytes). The reply echoes the bindings, replacing the input string with `artifact` and `artifactDigest`. Verify every binding and independently hash and check the returned bytes. Refusal yields no candidate. Worker output cannot attest to its own execution or recovery.

- `startup` converts a version-one notebook requiring an account to local version two while preserving its name.
- `schema` converts distinct numeric row IDs and exact two-place unsigned dollar amounts to integer cents without rounding. Both strategies reject overflow.
- `compatibility` retains the revision of pending simulator evidence and emits an unverified, unpublishable result. A new proof revision invalidates the old comparison.

Direct transformation edits the parsed document or joins decimal digits. Staged transformation builds a new document or uses checked integer arithmetic. Neither writes a file. Only a trusted supervisor can exercise interrupted writes in disposable storage.

## Compare and recover

Use `psyche_runtime::rehearsal::compare` with a current [finite agreement](FINITE-INTENT.md), owner snapshot and two retained attempts. Independently register the full scope before dispatch. Retain each signed terminal, exact bytes, resource observations and interruption trace with the corresponding reservation. Record `Attempt::fingerprint` at settlement. Reopen the signed history and load the retained fingerprint and current scope independently before comparing. Never calculate a replacement fingerprint for submitted data. The checker authenticates artifact observations. Only the trusted supervisor can establish the provenance of runtime measurements.

Missing or inconsistent evidence invalidates the comparison. A budget overrun, wrong output, exposed partial original or failed recovery disqualifies that candidate. A unique passing result can produce a proposal under applicable terms with remaining repair capacity. A tie yields no automatic choice. Invalidate the comparison on drift and obtain new evidence. The proposal carries no approval or transferable runtime identity. [Coven #2011](https://github.com/OpenCoven/coven/issues/2011) requires a separate human decision per application.

To roll back, stop invoking this optional worker and comparison and retain the original supervisor records and signed terminals. Existing receipt readers and storage layouts are unchanged.

## Rehearsing under a repeated finite subject

An intent with the [opt-in subject constraint](PROTOCOL-OWNERSHIP.md#repeated-finite-checks-under-one-accepted-identity) requires `psyche_runtime::rehearsal::compare_subject`. Give it one `SubjectAttempt` per alternative. Each wraps the retained `Attempt`, the owner's original packet-to-embodiment `Mapping` and a separately resolved current mapping. Resolve the current scopes, mappings and budget snapshot together. The two signed checks must have distinct embodiments and the owner must account for at least two checks. Each must still match its own packet, settlement and owner registration under the same accepted subject. Never derive a mapping or supervisor fingerprint from submitted output.

A missing or changed mapping for either check makes the whole comparison unavailable. Preserve both histories and ask the owner to recheck current authority or obtain fresh evidence. Keep using `compare` for an agreement pinned to one exact embodiment. Neither function falls back to the other. On rollback, stop comparing subject-bound alternatives and retain the original constraint, mappings and signed receipts. A proposal grants no permission to apply it.

On macOS, run `cargo test --locked -p psyche-cli --test automation rehearsal` to exercise the original and subject-bound paths. The tests run the signed checker pair and use controlled owner records and supervisor observations. Runtime enrollment and containment remain separate.

## Retaining a historical observation

Use the internal Rust module `psyche_runtime::rehearsal::history` only with a trusted, read-only supervisor and an independently reopened subject agreement. Capture and sealing are host APIs. Historical inspection uses a separate read-only command. Refuse a launch when the host lacks a qualified supervisor. The local test fixture exercises the APIs with synthetic measurements and a disposable signing identity.

1. Before checker dispatch, supply a fresh host attempt, exact implementation, original input and target commitments, resource limits, measurements and an interruption receipt. Keep the original host trace separately. Use `Interruption::fingerprint` for the receipt commitment and `Observation::invocation` for the adoption key. The key is `dispatch:rehearsal:` followed by the SHA-256 commitment of the versioned canonical observation and accepted agreement. Reuse it only for that same check.
2. While its original reservation is open, call `record` with the independently resolved owner mapping, execution ID and exact sample. The store takes the parent writer lock before the observation lock so a terminal cannot close the reservation between validation and registration. This operation cannot attest to the instant of worker entry.
3. After normal settlement, call `seal`. It verifies the signed packet, original key, canonical terminal, both checker workers and the sample before retaining the complete attempt fingerprint. Each step commits separately. After an interrupted acknowledgement, repeat only the exact step while its prerequisites hold. Never reconstruct a missing registration from a closed check.
4. Use `reopen` to read a sealed attempt. It returns the original mapping, measured observation and exact checked bytes with no current scope. The signed key proves which sample the issuer committed. The supervisor supplies the measurements and the stop trace. A signature cannot establish resource enforcement, trustworthy supervision or a real-world outcome.

The opt-in `automation-rehearsal.sqlite3` file uses local schema version 1 with immutable captures and seals. A capture contains a bounded canonical record of digests and resource counts, limited to 4096 bytes. The original signed packet supplies the candidate bytes. Existing automation and pair-host ledgers keep their prior schemas. A missing or incomplete observation, unknown version, changed mapping or conflicting evidence leaves this historical projection unavailable. Preserve the original records for reconciliation. Earlier toolchains and checks without a capture retain the ordinary `automation::checker::reopen` path. No backfill is required or supported.

To roll back, stop requesting observations and retain the adjunct alongside the original ledgers, canonical intent, trusted pins and independent supervisor trace. Preserve a compatible reader for saved observations. History can remain readable after a pause or budget exhaustion. It never supplies current eligibility, restoration, enrollment or an approval.

Run `cargo test --locked -p psyche-store --test automation_rehearsal` and `cargo test --locked -p psyche-store --lib terminal_cannot_race_an_open_parent_observation` for storage and concurrency checks. On macOS use `cargo test --locked -p psyche-cli --test automation rehearsal_history` for signed settlement, an unregistered attempt and damaged restore controls.

## Compare two saved attempts

To inspect an earlier rehearsal after a restart, keep the agreement chain and both references returned at settlement. Use the same owner’s configuration and complete, consistent copies of the four stores. Send the pinned request on standard input.

```sh
psyche --config psyche.toml rehearsal-inspect < pair.json
```

The request is one strict JSON object of at most 16 KiB including whitespace. Supply exactly three fields.

| Field | Value |
| --- | --- |
| `profile` | `psyche.rehearsal-readback.v1` |
| `chain` | An ordered array of 1 to 32 objects with only `intent` and `fingerprint`, from the root through the requested finite revision |
| `attempts` | Exactly two objects in display order, each containing only the original `execution` ID and the `fingerprint` returned by `history::seal` |

The reader reopens the agreement, both sealed records, the original signed packets, the worker observations and the verified terminals. The attempts must share the same owner subject, inputs, dependencies, target, criteria, runtime, policy and limits. They must have distinct embodiments, implementations, attempts, interruption traces and checker records. Missing or conflicting evidence, a changed pin, a malformed request or unavailable configuration returns `{"status":"unavailable"}` and exit 4. Restore a consistent set of stores and the original trusted configuration before retrying. Never reconstruct missing pins from the current project.

On success, exit 0 returns a single JSON document with `status` set to `historical`. Compare `same_output` and each artifact digest with `matches_expected`. Inspect each attempt’s `reported` fields independently. For example, two implementations can produce identical final bytes while only one keeps the original target visible through interruption.

- `partial` identifies unfinished scratch output. `interrupted` identifies the visible target when the process stopped. `original_preserved` compares that target with the original.
- `recovered` identifies the visible target after recovery. `reproduced_artifact` compares it with the uninterrupted result. `trace` and `recovery_receipt` identify the host evidence.
- `elapsed_ms` and `peak_bytes` are observations supplied by the host. `time_exceeded` and `memory_exceeded` compare those values with the recorded limits. A reported peak cannot demonstrate enforcement of a hard memory cap.

A signed checker record binds a digest comparison. The supervisor remains responsible for the truth of its measurements. The command returns no raw candidate, current eligibility, preference, proposal or authority. It performs no migration, admission, settlement or worker launch. SQLite may open or create shared-memory and empty write-ahead log files for existing WAL databases. A missing database stays missing.

To roll back the reader, stop invoking it and keep the four stores, configuration and pins together. A compatible older runtime can still read each sealed record through `history::reopen`. Recheck current constraints with the owner before making a new decision.

Run `cargo test --locked -p psyche-cli --test rehearsal_readback` for missing stores and malformed inputs. On macOS also run `cargo test --locked -p psyche-cli --test automation rehearsal_history` for repeated signed reads, reversed order, unavailable records, mismatched conditions and restoration.
