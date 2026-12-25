# Owner-local recovery of a placed review pair

This experimental #213 reader has no daemon operation. It covers one pair dispatch and the historical observation of a closed interval measurement. Main can prepare the reference and refuse unsupported packets. Authentication of the placed v3 pair depends on #205. The joint reader compiles in a private assembly with #215, #216 and #217. Keep it disabled for user work.

## Before the first request

Use an independently authorized coordinator. Persist the intent, task graph, two nodes, identity snapshots, one reserved pair budget, delegation to the reviewer, execution binding and dispatch evidence through the canonical store. The implementer lane owns the aggregate attempt. Its dispatch transition cites evidence containing its node ID, attempt ID and the canonical producer request digest. The dependent reviewer remains blocked at the graph level. Its actual worker entry is a separate observed fact.

The Plan in crates/psyche-runtime/src/automation/mission.rs names those records and commits the immutable base, verifier, digest of the ordered pair [familiarSelections, workerEnrollment] and original canonical public pin. All digests use Psyche canonical JSON except hashes of raw bytes. Constrain the intent to the exact base, verifier, placement, operation propose-then-review and application false. Require measurement, independent_review and owner_acceptance in that order. Set the intent digest to the canonical hash of [requested_outcome, constraints, required_evidence] for this profile. The one-unit review_pair budget and cascade delegation narrow the scope. The delegation commits the constraints and required evidence independently.

Call prepare on that durable snapshot. Keep the returned anchor and plan outside the stores. For an already authorized disposable dispatch use invocation(anchor) as the adoption key. Coven authenticates that key as an opaque replay key in the binding and invocation. It does not interpret the objective or authorize a repair by signing it. Older packets cannot be retrofitted. The owner must independently authenticate the original request, authority, issuer pin and scope. Never select a new key after an ambiguous response.

## Recovery

Call recover with the canonical database, original automation store directory, plan, anchor, owner-supplied trust, producer instance and optionally a previously retained checkpoint. The lookup finds the producer reservation without a dispatch response. It checks the original permit, enrollment, host outcomes and retained receipt. The store rechecks each claimed worker against its admitted role and verifies the complete dependency and separation rules, catalog and assignment set in both the role and lane stores before reporting a claim. A missing reservation yields unobserved. Missing evidence never establishes non-entry. A partial claim reports only locally retained entry evidence. A verified deterministic pair can coexist with an unresolved orchestration attempt. The reader does not write a terminal or infer a fence.

Each canonical inspection uses one SQLite read transaction. Reads of the append-only adjuncts are bracketed and repeated. Changed evidence requires reconciliation. Keep matched quiescent backups and retain checkpoints outside the rollback set. A checkpoint is an equality check for replay, not an acknowledgement or proof that an older backup is current. On mismatch retain both observations and reconcile with the issuer. The automation event reader excludes pair profiles. Its cursor and daily epoch cannot resume this reader.

The recovery scope is the fixed dispatch prefix with up to 32 binding revisions. Unknown profiles, later unsupported state changes and missing, inconsistent or stale observations fail closed. The owner-local report includes IDs and digests. Resolve a private objective via the exact intent under existing read authority. Only the known interval objective receives a public short name. Never send the report or raw producer packet to Cave.

## Joint historical inspection

Run from the committed source root with Rust 1.89.0, the locked offline dependencies and the four draft objects available. Choose a new absolute private output directory outside this checkout.

```sh
bash profiles/mission-recovery/assemble.sh "$OUT"
"$OUT/source/target/debug/examples/inspect_mission" "$ROOT" < "$REFERENCE"
```

ROOT is an absolute private directory containing canonical.sqlite3, the restored automation stores under restored/ and the #216 cache under measure/data/. No worker binaries, daemon, controller, summaries or conversation are used. Supply a trusted reference of at most 8192 bytes via standard input. See Reference in inspect.rs and Witness in measurement.rs. For initial observation send op = observe with exactly plan, pin and anchor. This requires only the canonical database and any available restored automation stores. It works before a worker enters, with a partial claim and before settlement. Retain the returned checkpoint independently. For an exact read after interruption send op = replay with that checkpoint and the original plan, pin and anchor. A missing checkpoint cannot silently downgrade replay to an initial observation. Neither operation reads the repair cache or certifies measurement. Keep the highest trusted checkpoint and reconcile mismatches before replacing it.

For joint historical measurement send op = measure with plan, pin, anchor, checkpoint and witness. Retain the original reviewed producer pin, pre-dispatch plan and anchor, observed producer checkpoint, independently selected measurement subject and tip, supervisor program digest and six host checksums. Do not learn the expected subject or tip from the cache under examination.

The reader checks the origin-specific signer identities, enrollment and verifier assignment. It replays the signed cache with #216, recomputes the #217 source from the authenticated workers, checks the exact original receipt and packet, and joins the legacy task field to the root intent. It returns a historical qualification and no authority. A failed measurement stays failed. A passing measurement awaits independent review. Qualification keys cannot prove that a person or familiar exercised independent judgment. The joint reader refuses a #216 review admission and any later verdict, approval, receipt or acknowledgement as unsupported. The producer has no separate assignment for judgment on a completed measurement. Repeating the deterministic assignment cannot supply that relationship. Inspect the original signed #216 history separately under its own subject and tip. A revised proposal requires a separate authenticated producer commitment. A single v3 assignment covers only the original bytes. Refusals exit 5 without payloads.

Rollback by discontinuing the reader and keeping the stores, original pins, references and compatible readers. No new schema, migration, public transport, permission, client pin or execution path is installed.
