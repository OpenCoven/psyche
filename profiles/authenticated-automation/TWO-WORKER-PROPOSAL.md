# Two dependent digest workers (proposal for #98)

Coven and Psyche have not adopted this profile. The installed producer accepts one bounded read-only digest. The decision below would allow a second worker under the original principal, Familiar binding, Threads decision, occurrence, run and attempt. Existing one-digest inputs, signatures and durable result formats stay valid. [Owning issue](https://github.com/OpenCoven/psyche/issues/98) · [Coven authority](https://github.com/OpenCoven/coven/issues/857) · [Psyche store admission](https://github.com/OpenCoven/psyche/issues/87)

## Decision for the two owners

The Coven automation and Psyche runtime owners would opt into the separate request profile `coven.psyche.two-lane-digest.v1`, with operation `sha256-then-verify`, the same bounded public text and the original R0 read grant. Coven would require the pinned Psyche host to advertise this specific profile before reserving an attempt. The producer would sign the complete request and retain ownership of fresh admission and final settlement. Psyche would authenticate both assignments against the signed parent grant and separately enrolled worker descriptors, then persist the dependencies, leases, approvals and results under the one original execution. A later implementation must preserve legacy reads through rollback.

| Worker | Input and permitted work | Evidence required from the enrolled host |
|---|---|---|
| Digest | Bounded public request bytes, one `analysis.read` capability and the original exact scope. | Record the enrolled worker and descriptor, distinct worker attempt, original binding, input and resulting digest. |
| Verify | The signed request bytes already supplied by the host and the retained predecessor observation. With empty external capabilities and scopes, recompute the public digest and compare it with the predecessor output. | Record a different enrolled worker, its descriptor, attempt, upstream observation and verification decision. |

Before worker two enters, the runtime must authenticate worker one's terminal evidence and validate the dependency. The accepting pair must support an independent host witness for both enrolled workers, observation digests recomputed under the selected canonical profile, and verification that the signed aggregate commits to those exact observations. A receipt remains unsettled if required evidence is unavailable, mismatched or unauthenticated. The owners must select the witness format and trust anchors before admitting pair execution. A role label, aggregate count or successful registration alone cannot establish those facts.

## Run the producer registration gate

Build the real Coven and Psyche binaries from the revisions under review. Use macOS or Linux with Python 3, curl and ssh-keygen. The runner creates and removes its own disposable homes, identities and public input. It reads the producer attempt count from the temporary SQLite database and reads the host counter via the installed Psyche command.

```sh
python3 -B profiles/authenticated-automation/qualify_two_workers.py --coven /path/to/coven --psyche /path/to/psyche
python3 -B profiles/authenticated-automation/qualify_two_workers.py --coven /path/to/coven --psyche /path/to/psyche --require-pair-registration
```

Both commands test a renamed but otherwise identical single-worker definition, including a readback of its saved revision and grant. They compare two unknown legacy request shapes: one extra field and two dependent read-only descriptors. The signed digest-only producer returns the same generic HTTP 400 `VALIDATION_FAILED` for both. The first blocking component is the producer's closed definition schema. The refused definitions never create an attempt or enter a host. After restart, the renamed valid definition replays. Each invalid definition is refused under both the original adoption key and a fresh key. A readback through the owner socket finds no stored definition for the refused ID. The unchanged single-worker control then produces a host result matching the dispatch reply. It disables fresh admission, restarts, reconciles the original signed receipt and verifies it offline with one retained host entry.

The second command separately submits the proposed fixed profile in a new home. Exit 3 means the exact HTTP 400 `VALIDATION_FAILED` was observed both before and after restart, with zero attempts and zero host entries. The test also submits the proposed definition with a fresh adoption key after restart and verifies that the producer saved no refused definition. Unexpected HTTP responses, environment failures, teardown errors and changed counters fail separately. Exit 0 for this gate would require explicit creation, replay of the same definition, readback of its identity and grants and zero dispatches. It would certify registration only.

## After the owners adopt a pair

Prove two actual enrolled workers enter exactly once under one original attempt, including a restart between assignments and a restart after settlement with fresh admission disabled. Compare producer results with the independently read host records and verify each worker's original binding, descriptor, effective grant and the canonical digest of its observed inputs and outputs. The verifier's activity needs observed enforcement of its empty external grant. Exercise a mismatched predecessor and a changed signed worker evidence commitment: neither may produce verified settlement. Retain the authenticated original receipt and unchanged worker-specific entry counts across recovery. Dependency failure, proposal-only work, newly required approval, wrong artifact bytes and lost delivery acknowledgement remain separate scenarios under #98.
