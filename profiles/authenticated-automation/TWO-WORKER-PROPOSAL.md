# Two dependent digest workers (proposal for #98)

Coven and Psyche have not adopted this profile. The current signed adapter supports one bounded read-only digest. The proposal lets the owners test a second worker while retaining the original principal, Familiar binding, Threads decision, occurrence, run and attempt. The existing signed digest request and result retain their exact shapes. [Owning issue](https://github.com/OpenCoven/psyche/issues/98) · [Coven authority](https://github.com/OpenCoven/coven/issues/857) · [Store enforcement](https://github.com/OpenCoven/psyche/issues/87)

## Decision for the two owners

The Coven automation owner and Psyche runtime owner would opt into the distinct request profile `coven.psyche.two-lane-digest.v1`. The requested operation would be `sha256-then-verify` with the same bounded public text and the original exact R0 read grant. Coven would require the pinned Psyche host to advertise this profile before reserving a pair. The producer would sign the complete request, retain the original authenticated binding and settle the separately signed receipt using the existing key policy. Other producers and hosts would continue to read the one-digest profile. Unknown profiles, unavailable worker evidence and failed verification would keep the result unsettled.

| Worker | Input and permitted work | Evidence |
|---|---|---|
| Digest | The bounded public input and the original single `analysis.read` capability and exact scope. | An enrolled worker records its attempt, grant and output digest. |
| Verify | The public request bytes already present in the signed invocation and the retained predecessor observation. With empty external capabilities and scopes, it recomputes the public digest and verifies the predecessor's result. | A different enrolled worker records its attempt, predecessor attempt, input digest and verification decision. |

Psyche would validate both assignments against the signed parent grant and each worker's descriptor before entry. Its two store admissions would use #87's retained transitions, leases and approval rules. Psyche would create the second assignment only after it authenticates the required predecessor evidence. Each of the two acting hosts would retain one independently observable worker entry with its role, worker attempt, original binding digest and effective grants. The proposed read-only `psyche automation worker-observations --packet PACKET` would authenticate the original packet and read the two host observations for its exact attempt and execution. A signed aggregate result would include the two worker attempt IDs and two observation digests in dependency order. The verifier would check those commitments, the retained host evidence and the original terminal receipt. Coven would remain the sole owner of the automation attempt and settlement.

## Run the first acceptance test

Build the real Coven and Psyche binaries from the revisions under review. Use macOS or Linux with Python 3, curl and ssh-keygen. The runner creates and removes its own disposable homes, identities and public input. It reads the producer attempt count from its temporary SQLite database and the host count from the installed Psyche command.

```sh
python3 -B profiles/authenticated-automation/qualify_two_workers.py --coven /path/to/coven --psyche /path/to/psyche
python3 -B profiles/authenticated-automation/qualify_two_workers.py --coven /path/to/coven --psyche /path/to/psyche --require-two-workers
```

The first command submits two dependent read-only descriptors under the legacy request. It requires refusal with zero attempts and zero host entries, repeats the request after restart, then runs the original unmodified one-worker control in the same home. It checks the public digest, disables fresh admission, restarts the daemon, reconciles the original receipt, stops the daemon and verifies that receipt offline.

The second command first checks legacy refusal. It then requests the proposed profile. On the current digest-only pair it exits nonzero at producer definition registration with `VALIDATION_FAILED` and both counts at zero. A pair-capable implementation would need two real entries under one original attempt, distinct worker attempts, a verified predecessor correlation, a narrower second grant, signed result commitments and the same authenticated host observations after restart. The positive path awaits an implemented pair. A separate recovery test that interrupts *between* the two workers, dependency failure, proposal-only work, new approval, wrong artifact bytes and delivery acknowledgement loss remain under #98.
