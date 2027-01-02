# Offline approval answers for Cave #7264

Candidate only, tracked by [Psyche #219](https://github.com/OpenCoven/psyche/issues/219). The feature is disabled by default. Use a dedicated disposable Psyche database per owner and producer. The old six-kind observation pin, IPC and production authority are unchanged.

## Wire and trust

Require the exact profile `psyche.experimental.owner-answer.v1`, canonical JSON, at most 8,192 bytes per packet, integer Unix seconds and the closed fields in `crates/psyche-store/src/owner_decision.rs`. No fallback to the legacy free-string decision. The request has no legacy decision. Derive each apr, aps and apc identity from the first 128 bits of SHA-256 over the canonical tuple of profile, canonical prefix including underscore, producer and native approval reference digest, encoded as ULID. Retain the entire signed proposal and compare its commitment. A producer must never recycle a native reference for another revision.

The verifier pins separate public keys and owner and producer identifiers outside the input. Ed25519 signatures cover the canonical array of profile, role, approval ID, time and fact. Every required role signs exactly that array with its own role name.

| Fact | Required signers in order | Commitment |
|---|---|---|
| request | identity, threads, coven, measurement_passed, independent_passed | Familiar identity, entitled owner, original dispatch, successful measurement and independent review over one exact proposal |
| answer | threads | Authenticated owner, original request packet digest and closed decision |
| acknowledge | threads | Observed original answer digest |
| consume | threads, coven | One use of that answer for its exact action and attempt |
| revoke | coven | Invalidate future eligibility for that request without erasing history |

New requests, non-expired answers and uses also require Threads and Coven signatures over a fresh challenge inside the transaction. Signers must independently check active scope, revision, expiry, cancellation, authority and the original producer fence before signing. No live signer is supplied. Refuse missing proofs. An expired disposition requires signed evidence at or after expiry. Revocation and expiry never create a grant.

## Recovery and failure

The dedicated adjunct uses the existing SQLite schema and canonical v1 records. Its audit packets are validation evidence for these rows. Do not mix with a quarantine database. Each IMMEDIATE transaction appends a canonical row when applicable and its signed evidence, or neither. Lost replies require read-only recovery. Exact replay returns the original packet digest with the latest separate recovery view. Conflicts and storage failures never authorize retries, except for redelivering the same signed revocation as described below. A missing acknowledgement is unknown. An absent effect, receipt or settlement proof remains unknown. Never automatically resubmit, redispatch, infer consent from observation, or treat a use as execution.

A fresh trusted local process may inspect an exact ID with historical pins. Discovery verifies a fresh Threads session challenge for the owner and producer and returns at most 32 requests, refusing overflow and mixed domains. Neither function is a remote endpoint. Retain historical pins and all canonical rows and audit evidence together. A rotated key cannot replace any historical verifier, even for discovery. If the original session signer is retired, authenticated discovery is unavailable until a separately authorized migration exists. Local historical inspection still requires the original public pins. A restored snapshot cannot prove no later use or revocation. A prior challenge response cannot authorize a new use against a restored copy. Keep it read-only until independent producer reconciliation. Roll back by disabling the feature, retaining the adjunct and preserving the observation pin.

The opt-in local `explanation::inspect` reader returns `psyche.experimental.owner-history.v1` alongside the unchanged decision view. It reports the verification domain and at most five validated events in database order. Each event cites the original packet and retained evidence digests, signed time, local clock sample and whether the two-party challenge was verified at admission. The sequence is a local locator. A clock sample is neither a transaction completion time nor an acknowledgement. Missing evidence grants nothing. This profile is not a Cave observation kind.

## Reproduction

Run from the Psyche root. The fixture keys are deterministic synthetic keys. Never configure them as live authority.

```sh
cargo test --locked -p psyche-store --features owner-decision-candidate,test-fault-injection --test owner_decision
node profiles/owner-answer/verify.mjs /absolute/path/to/disposable/cave
node profiles/owner-answer/mission.mjs /absolute/path/to/phase4/journey
```

The JavaScript verifier pins the ordered fixture keys, checks the exact negative controls and derives all three canonical records independently of Rust. It tests every projected field for substitution and omission. Key changes require separate review of the verifier pin. Its optional Cave argument exercises the actual typed reader with a deliberately permissive decode callback. The mission check consumes trusted outputs of the corrected Phase 4 journey only. It cannot mint approval from those outputs. Regenerate vectors only with the following commands and review the checksum change separately.

```sh
REGENERATE_OWNER_ANSWER=1 cargo test --locked -p psyche-store --features owner-decision-candidate --test owner_decision vectors
(cd profiles/owner-answer && shasum -a 256 vectors.json > SHA256SUMS)
```

## Independent effect evidence

The optional read-only `effects::inspect` adapter verifies `psyche.experimental.owner-effect.v1` fixture evidence in Psyche's existing automation reservation, host and terminal stores. Use an independently pinned host key distinct from every other role. It requires a producer permit over the exact consumption proof and host pin, an independent signed host result bound to the original reservation, then a separate producer settlement bound to those receipt bytes. The inner decision alone always leaves execution unknown. A missing outer proof is uncertainty, including after the fixture marker has survived host death. There is no production writer. The test-only synthetic process enters the existing host only on first consumption and first reservation. Historic protected-step packets and Phase 4 evidence cannot establish these new commitments.

## Store and ordering limits

Call `initialize(path, pins)` on a new private path exactly once. The first audit row marks this store and commits to its owner, producer and historical verification keys. This marker separates storage domains and grants no authority. Initialization checks the principal names and independent verification keys before creating any files. Only the original creator can initialize a path. Initialization rejects existing files. Inspect an interrupted initialization separately. Admission refuses missing, foreign or unmarked stores before opening a writer and rechecks the marker under the lock. Earlier experimental stores with signed history remain readable with their original pins. Readers check the domain, audit routing, sequence continuity and SQLite sequence high water alongside the canonical documents. A missing tail or sequence gap requires investigation. These local checks do not detect a consistent rollback of the whole database. Do not retrofit a marker, import their approvals into a new store or mix in quarantine and retention workflows.

The limit is 32 lifetime requests per adjunct, including completed ones. At capacity the writer refuses a new request under the same lock that would register it. Existing requests can still receive answers, uses, acknowledgements and revocations. Keep full stores and their pins discoverable. Never move an existing native reference to another store. An external producer must enforce unique routing and fence restored, rotated or competing stores. This candidate implements no automatic rollover.

Database sequence orders a matching producer revocation even when its timestamp predates a committed acknowledgement or use. A delayed revocation cannot undo a use.

A revocation takes effect only once it is recorded. Its deliverer must keep the original signed bytes and redeliver them until `admit` returns `Ok`, either as the first admission or as a replay. `NotYetValid` means the packet is dated after the local clock and nothing was written. `Unavailable` can mean that another writer held the lock, including for as long as a pending signer takes to answer. It does not establish whether the revocation was recorded, so treat the request as unrevoked and redeliver. Redelivery is safe because an exact replay changes nothing. It never needs a new signature, and it does not extend to requests, answers or uses. Until the revocation is recorded, Coven must decline eligibility for that request, since a use that already holds the lock can still commit. Any other refusal of a revocation needs investigation.

`NotYetValid` applies to every packet kind and grants nothing. An answer must follow its request. Acknowledgement and consumption must each be dated at or after the answer and may arrive in either order. A fresh eligibility challenge cannot predate a retained challenge for that request. Clock regression during signing also fails closed. Historical replay remains available. Discovery holds one read snapshot across authentication and all validation queries. A concurrent commit appears on the next read. The low-level callbacks run inside a transaction. They must be non-reentrant and enforce their own deadlines. The writer checks expiry again after signing. A policy denial is separate from unavailable storage. Unknown database versions are unsupported. A conflicting new submission or effect association is a conflict. Incompatible transitions already persisted in the same signed history indicate corruption. A storage error that the automation reader cannot classify remains unavailable. None authorizes resubmission beyond that redelivery of a signed revocation.

Use the optional Rust signer adapter for a potentially blocking proof provider. Supply a bounded sync channel and an absolute monotonic deadline to `signer::admit` or `signer::discover`. The adapter never starts a worker. It refuses a full or disconnected queue with `SignerUnavailable` and caps waiting for signatures at 30 seconds or the caller deadline, whichever comes first. A timeout returns `SignerTimeout` and releases the transaction. This deadline bounds the signer wait only. A late proof cannot complete another challenge. The caller owns the provider lifecycle and must discard expired work. No automatic retry is permitted. Historical replay, acknowledgement and narrowing revocation do not depend on a current eligibility signer.

Run the optional Cave and Phase 4 commands above separately. The repository gate uses the independent offline vectors without external checkouts. Process exit tests do not simulate loss of storage power.

## Historical reader compatibility

Use a reviewed committed HEAD with the older source object available locally. Run from the repository root on macOS or Linux with the locked dependencies already cached. Supply a fresh absolute output path outside the checkout. The harness builds Git archives in distinct Cargo targets and saves the exact revisions, executable hashes, disposable databases and comparison logs. It compares the fixture helpers before exercising either reader.

```sh
bash profiles/owner-answer/historical.sh "$new_private_output"
(cd "$new_private_output" && shasum -a 256 -c SHA256SUMS)
```

| Disposable history | Observed result with the legacy reader at 315b763d9fd86aaf94383158c8a4ae2fc9f80aaa and the candidate |
| --- | --- |
| Ordinary approval, consumption, later acknowledgement and revocation | Both readers produce the same decision projection in either write direction. |
| Legacy writer loses an approval reply | The candidate replays the answer, consumes once and replays consumption. The legacy reader sees the same projection. |
| Acknowledgement arrives after consumption with an earlier signed time | Legacy read and admission return `Stale`. Reopening with the candidate retains the original evidence and one consumption. |

For this last ordering, keep a compatible reader available during rollback. Preserve the original store and verification pins. Do not reorder events, discard an acknowledgement or request fresh consent to make an older reader succeed. Even a consistent restored snapshot needs an independent current producer fence before a new effect can be considered.

## Private qualification on macOS or Linux

Use a clean committed checkout and a private directory outside the worktree. Build the exact locked Rust test target above with `--no-run --message-format=json`. Verify the emitted test executable, copy it into the private directory and retain the source commit, tree, compiler version, build output and binary SHA-256 independently. The normal test path embeds the pinned vectors. Only run a reviewed local executable. Set binary, pin and out to its absolute path, SHA-256 and a new output directory. Keep the listing outside that directory. Run from the repository root.

```sh
python3 -B profiles/owner-answer/check_campaign_test.py
python3 -B profiles/owner-answer/qualify_test.py
"$binary" --list > "$listing"
python3 -IB profiles/owner-answer/qualify.py "$binary" "$pin" "$out"
python3 -IB profiles/owner-answer/check_campaign.py "$out" "$source" "$tree" "$pin" "$last" "$listing"
```

The output parent must already exist, belong to the invoking user and grant no group or other access. Supply a regular executable rather than a symlink. The runner checks its identity and content and samples the clean source around each pass. Keep the independently captured listing byte-for-byte. New version 2 rows bind its digest, the pass index as property seed, one test thread, the 300-second limit and the final completion flag. The first row records platform and Python details. Preserve separate compiler and build evidence. The checker continues to read complete original unversioned archives with the expected libtest transcript.

Treat an `INCOMPLETE` marker, interrupted receipt, leftover log or nonzero exit as failed collection. Keep the whole directory private. A partial log may contain sensitive process output. Use the pass number, reason and digest from `interrupted.json` when available. Never delete a marker or append another run. If the checker reports a timing gap, inspect host load and clock synchronization before repeating. Each monotonic gap and cumulative wall clock divergence must stay within five seconds. Each pass has a 1 MiB log limit. The manifest is bounded to 16 MiB, 32,768 rows and 4 KiB per row. Keep all operator notes and pins outside the campaign directory.

Keep the last row digest printed by the successful runner as the independent `last` pin. Each pass uses a fresh home, temporary directory, process and property seed derived from its index. Ten clean passes precede a continuous hour of complete mixed passes. A timeout, failure, missing control, manifest mismatch, gap over five seconds or candidate change invalidates the run. Preserve failures separately and start a new directory. The checker verifies local consistency against supplied pins. It cannot attest that an executable was built from a particular tree or that an external producer has fenced an effect. Neither a partial run nor a synthetic checker test constitutes acceptance.
