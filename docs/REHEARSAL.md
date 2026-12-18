# Read-only rehearsal

[Issue #175](https://github.com/OpenCoven/psyche/issues/175) covers an opt-in worker and an owner-side comparison of two alternatives. This component proposes bytes only. There is no runtime enrollment, staging grant, promotion command or change to existing worker profiles. macOS enrollment remains deferred pending containment evidence. Run the tests with synthetic inputs only.

## Reproduce

```sh
cargo test --locked -p psyche-cli --test rehearsal
# On macOS with the existing signed digest worker prerequisites
cargo test --locked -p psyche-cli --test automation unix::rehearsal_requires_distinct_owner_bound_checks_and_preserved_inputs -- --exact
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
