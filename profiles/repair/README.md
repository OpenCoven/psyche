# Historical repair evidence v1

## Decision for #213

A deterministic worker can approve a nonempty response even when the replacement double-counts a nested interval. A signed placement establishes the selected parties and scope. The working-role result identifies output, finite agreement compares observations and a receipt records disposition. None of these proves the output solved the objective. Preserve those readers and ceilings. Add a separate opt-in observation profile with independently reproducible measurements, using the existing canonical encoder, record identifiers, signature verifier and versioned SQLite helpers. No catalog, lane ledger, dispatch, application or live receipt operation changes.

The unit of work is a single immutable file with one permitted whole-file replacement per proposal. The nine source-controlled files and the measurement program are part of the version. Keep their exact LF bytes available for historical reads. Changing a procedure, corpus, base or accepted artifact requires another version and compatibility evidence. Unknown artifacts and profiles fail closed. No submitted program, command, location or unrestricted output enters this interface.

## Wire and trust

Use Psyche canonical JSON and SHA-256 digests. The independently selected subject is the hash of `["psyche.repair.v1",terms]`. Never derive a trusted configuration from a submitted packet. Terms commit to mission, intent, graph, delegation, ordered implementer and review graph nodes, original attempt, execution and placement commitments, objective, base, verifier, environment, timeout, historical validity window and five parties. Each party has distinct identity and enrollment commitments and a distinct lowercase hex Ed25519 public key. The issuer must already have checked these references against the canonical records. This offline reader checks typed IDs and signed relationships. It cannot authenticate underlying enrollment, issuer honesty, key custody or a live grant.

Each envelope chains to the complete preceding envelope digest, starting at the subject. The actor signs `[profile,subject,previous,at,body]`. The issuer endorses `["psyche.repair.endorse.v1",digest(message),signature]`. Historical integer times are nondecreasing in the issuer's time domain within `[valid_from,expires)`. Timeouts are positive milliseconds up to 15000. The Rust enums in `crates/psyche-core/src/repair.rs` define the closed fields. The independent Node encoder in `qualify.mjs` produces signed examples with ephemeral test keys.

| Event | Actor and required evidence |
|---|---|
| open | Issuer commits the complete terms. |
| propose | Implementer signs a permitted replacement digest and unused assignment. Each revision requires a revise verdict and different bytes. |
| reserve | Issuer binds a fresh verifier assignment to the signed proposal. |
| measure | Supervisor binds artifact, reservation, elapsed time, comparisons, failures and trace. Replay must agree exactly. |
| admit_review | Issuer binds a fresh reviewer assignment to that measurement. |
| review | Reviewer binds the admission and replacement to approve, reject or revise and commits the rationale digest. A failed measurement remains failed even with approval. |
| accept | Owner signs the exact approved verdict and approval ID after zero failures. |
| receipt | Issuer names the verdict and receipt digest. Success needs acceptance. Failure needs failed verification or rejection plus a verdict. |
| acknowledge | Owner confirms the exact observed receipt. Acknowledgement creates no new receipt. |
| cancel, revoke, interrupted | Issuer cancellation or revocation, or supervisor interruption of an outstanding verification, stops extension with indeterminate disposition. Preserve the host fence requirement. |

## Reproduction and limits

Run from the repository root with Python 3 and Node 20 or later. The optional last argument creates a new directory with signed JSON Lines and expected views. No private key is exported.

```sh
cargo build --locked -p psyche-cli --bin psyche
python3 -I -B -S profiles/repair/measure.py
node profiles/repair/qualify.mjs target/debug/psyche
cargo test --locked -p psyche-cli --test repair
cargo test --locked -p psyche-store --lib automation::repair
```

The initial run tests every control including each baseline. After reservation the harness launches only the selected repository control with isolated Python flags and a bounded process timeout. The environment commitment covers the interpreter digest, version, platform and flags. The procedure fixes the inputs and hashes the canonical array of reservation digest, artifact digest and ordered observed outputs. Rust independently reconstructs the trace and counts. Supervisor testimony covers environment and elapsed time. Reproduction establishes consistency and bounded behavior, without proving physical process provenance or general correctness. One harness controls all keys. Separate signatures test role separation without demonstrating independent familiar judgment.

| Objective | Input domain | Required behavior |
|---|---|---|
| interval | Empty, singleton and ordered triples of half-open spans with endpoints from −2 to 3 | Count covered integer units once across all 9,283 comparisons. |
| lower | Sorted lists of length 0 through 5 over 0 through 3, keys −1 through 4 | Return the first insertion index across 756 comparisons, including duplicates. |
| floor | Integers −20 through 20 and widths 1 through 7 | Round down across 287 comparisons, including negatives. |

## Recovery and consumers

The optional local cache stores up to 64 signed events per subject and eight revisions, subject to the smaller artifact set. Every read revalidates the chain. An immediate transaction compares the entire prefix and constrains execution, attempt and receipt uniqueness within that database. Replaying an exact observation returns the current validated snapshot. A concurrent conflicting extension must be reconciled through inspection. Only the configured subject and an independently retained tip identify a historical snapshot. A missing suffix cannot be detected when both the database and trusted tip are rolled back together. Never combine independently restored writers or infer a surviving worker's disposition from this cache.

Coven must supply authenticated selection, assignments, revocation and receipts under a separately reviewed producer contract. Familiar Contract owns the role vocabulary and exclusions. Hosts must contain the disposable project, restrict verification, attest the environment and fence ambiguous effects. Nova and Cave may display a pinned historical view with explicit uncertainty. No component may infer application authority, live completion, current eligibility or a retry decision from it. Block activation until protected owners approve those mappings and the exact execution profile.

Disable recording before backup. Preserve the quiescent data directory including SQLite sidecars, trusted subject, external tip and exact version together. Restore into an isolated home and compare the complete view. Roll back by removing the extension and retaining the cache for that version. Earlier binaries ignore the separate file. Existing databases require no migration.
