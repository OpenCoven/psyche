# G2 Schemas

## Registry and decoding

The closed v1 registry is `psyche.identity_snapshot.v1`, `psyche.intent.v1`,
`psyche.surface_event.v1`, `psyche.graph.v1`, `psyche.graph_node.v1`,
`psyche.delegation.v1`, `psyche.budget.v1`, `psyche.approval.v1`,
`psyche.execution_binding.v1`, `psyche.evidence.v1`, `psyche.verdict.v1`,
`psyche.recovery.v1`, `psyche.addon.v1`, `psyche.surface_effect.v1`,
`psyche.delivery.v1`, `psyche.approval_response.v1`,
`psyche.approval_consumption.v1`, `psyche.lease.v1`,
`psyche.lease_revocation.v1`, and `psyche.error.v1`.

Typed G2 records deny unknown fields. An unknown kind, unknown major version,
or unknown enum value is a strict decode failure and becomes a quarantinable
document, never a dispatchable record. `psyche.error.v1` exhaustively decodes
every `ErrorCode::ALL` value but is not persistable. Canonical JSON follows RFC
8785; every digest is SHA-256 over complete canonical typed content, and a
claimed digest is recomputed before authority or persistence accepts it.

## Stored records and identity

`RecordKind` has exactly nineteen identities. An execution binding is the one
`Attempt` record with the `att_` prefix: `SchemaKind::ExecutionBinding ->
RecordKind::Attempt -> att_`. There is no duplicate binding-named record kind.
Delivery is authoritative at `del_`; the related delegation identity is the
distinct derived `dlg_` prefix.

The canonical delivery v1 fields are `schema_version`, `delivery_id`,
`intent_id`, `action_class`, `account_id`, `chat_id`, `topic`, `relationship`,
`effect`, `effect_digest`, `surface_decision`, `logical_response_id`,
`logical_part`, `state`, `attempt_count`, and `telegram_message_id`. Surface
event/effect envelopes are core-owned, bounded, schema-versioned types;
adapters cannot add fields or widen payloads.

The store-owned `Transition` validates record identity, nonempty from/to state,
strictly increasing version, canonical UTC `created_at`, and its canonical
digest. Transition history is append-only.

## Quarantine and retention

`QuarantineId` is the owned strict `qua_` identity with one canonical uppercase
ULID suffix. A resolution records resolver, reason, canonical resolution
details and digest, and resolution time. Exact replay is idempotent and
concurrent resolution has one durable winner. Unresolved quarantine,
execution-binding revisions, transition-history rows, and audit-event rows are
excluded from automated retention. Content referenced by an unresolved or
live record remains retained.

## Cancellation and results

The G2 provisional `CancellationState` vocabulary is core-owned. A claimed O5
acknowledged state requires matching core-owned
`CancellationAcknowledgementEvidence`, including request, session, execution
request, digest, authority evidence, kind, and acknowledgement time. Raw Coven
ledger statuses (`created`, `running`, `idle`, `completed`, `failed`, `killed`,
and `orphaned`) never manufacture that evidence. Unresolved outcomes use the
separate core-owned unresolved evidence contract.

`ResultBundle` owns `session_id`, complete execution correlation, one primary
content reference, and ordered artifacts. Every result/artifact content
reference contains canonical `digest`, `media_type`, `size_bytes`, and
`expires_at`; every artifact repeats the bundle lifetime/correlation and
session. The retention owner is the durable store, not an adapter.

## Deferred owners

G2 deliberately defers routing policy, delivery retry policy, budget policy,
approval policy, evidence/verdict policy, recovery policy, addon policy,
surface-specific presentation, artifact blob transport, and automated
quarantine adjudication to their later named authority owners. The schemas
freeze interoperability; they do not silently assign those decisions to a
boundary adapter.

## Experimental JSON Schema

`psyche.intent.v1` was the first kind with a JSON Schema: `schemas/psyche.intent.v1.schema.json` (Draft 2020-12, experimental, unpublished, #11). It describes what `decode_document` accepts and does not replace it. `crates/psyche-core/tests/intent_schema.rs` runs one corpus, derived from the pinned #50 vector, through both, and fails if the schema rejects a document the decoder accepts. Rules only the decoder enforces, such as duplicate keys, nesting depth, number overflow, UTF-8 byte bounds, calendar validity and the 1 MiB limits, are listed with their cases in [the intent schema notes](protocol/INTENT-SCHEMA.md). [The record schema notes](protocol/RECORD-SCHEMAS.md) cover the other kinds the same way, with `crates/psyche-core/tests/record_schemas/`, and list which kinds have a schema.

## Approval responses and consumption (row 7, experimental)

The #11 owner decision of 30 November 2026 gives row 7 an append-only, experimental representation. `psyche.approval.v1` stays the request, and its free-string `decision` is not authoritative. `psyche.approval_response.v1` (`aps_`) records one answer: the request and node it answers, the responder, a closed `decision` (`approved`, `denied`, `expired` or `withdrawn`), the digests of the approved action, its scope and the owning authority's evidence, and `responded_at`. `psyche.approval_consumption.v1` (`apc_`) records one use by one attempt: the response, the request, the `att_` attempt, the consumed action digest and `consumed_at`. A response correlates the owning authority's decision by digest and never replaces it. Neither record is in the first Build profile kit, and neither is a stable claim.

No single document can state consume-once. `psyche_core::contracts::approval::verify_approval_consumption` checks a consumption against its request, its response and every consumption already recorded, and refuses with one reason code per rule: mismatched request, node or correlation, a decision other than `approved`, a response or consumption outside the request's expiry, a consumption before its response, a different action digest, and any prior consumption of the same response or request. The check is pure and grants nothing, and no refusal permits a retry or a redispatch. The store enforces it (#87, experimental). A consumption is written only through `Store::admit_approval_consumption`, which loads the stored request and response and every stored consumption, runs the check and inserts, all in one `IMMEDIATE` transaction. `Store::ingest` and `Store::insert` refuse the kind with `StoreError::AdmissionDenied` (`admission_kind_requires_admission`). A request or response not stored yet is refused with `admission_reference_missing`, not held as pending. A verifier refusal surfaces with its own `approval_*` code, and nothing is written. Rows already stored are not rewritten or re-checked by `Store::prune`. `Store::audit_admission` lists those that admission would now refuse, and they keep later consumptions of the same approval refused. [Record schema notes](protocol/RECORD-SCHEMAS.md)

## Task and lane projection (row 5, experimental)

The #11 owner decision of 30 November 2026 represents task and lane as named projections, not new kinds: a task is a `psyche.graph.v1` record (`grf_`) and a lane is a `psyche.graph_node.v1` record (`nod_`) whose `graph_id` names its task. Build's native task and lane IDs stay product-local (row 16), never parse as Psyche IDs and never replace them. `profiles/task-lane-projection/projection.v1.json` records this, together with the experimental graph and node transition table that the store enforces on new writes. `crates/psyche-core/tests/task_lane_projection.rs` ties the table to the decoder's state vocabularies and checks the permitted dispositions and their evidence. Planning carries no execution claim. Dispatch requires existing canonical evidence for one attempt on one lane. An indeterminate lane may enter unresolved recovery. Each other exit requires the named prior-attempt evidence. Recovering a lane to `proven_not_adopted` requires non-adoption proof for its previous attempt, after which a fresh attempt may be admitted. Recovery to `failed` requires a terminal fact for the previous attempt. Entering `adopted`, `verified` or `completed` also requires named evidence. Additional retained checks protect failure of a previously adopted lane, aggregate disposition or acknowledgement of every dispatched child, and completed reconciliation on the task’s current dispatched attempt. [Projection profile](../profiles/task-lane-projection/README.md)

The store enforces the table (#87 item C, experimental). `psyche_core::contracts::transition_table` compiles it, and `the_compiled_table_equals_the_profile` keeps the two equal. `Store::append_transition` checks every `graph` and `graph_node` transition inside its `IMMEDIATE` transaction and refuses with `StoreError::AdmissionDenied`:

- Version 1 must enter `draft` (task) or `proposed` (lane) (`transition_initial_state`), and the record must be stored (`admission_reference_missing`) with that `state` (`transition_record_state_mismatch`).
- Every later edge must be listed (`transition_edge_unlisted`).
- `Transition` has an optional `evidence_record_id`, bound into its digest only when present, so a transition without one keeps its v1 digest. An evidence-gated edge must cite a stored record of the right kind (`transition_evidence_missing`, `transition_evidence_kind`, `admission_reference_missing`). Any other edge, and any other kind, must cite nothing (`transition_evidence_unexpected`).
- Dispatch and renewed admission verify the entire binding history is unsubmitted, uncancelled and nonterminal. The store serializes cross-lane claims in the transition writer transaction. A prior adoption invalidates any later non-adoption claim for the same attempt. Old bindings and transitions remain append-only.
- Recovery and indeterminate lane states retain the attempt identity from the lane’s authenticated transition history. A later same-node record cannot supply an absent prior identity. A missing or mismatched prior attempt is refused with `transition_evidence_scope`.
- `coven_adoption`, `coven_non_adoption_proof`, `coven_terminal_state`, `cancellation_acknowledgement` and `fresh_admission` cite an `evd_` Evidence record on the same node. The latest revision of its attempt's binding must show adoption, proven non-adoption, a terminal state, an acknowledged termination, or `not_submitted` respectively (`transition_evidence_unsatisfied`). After a fresh admission, the lane's attempt-backed edges must cite the newly admitted attempt (`transition_evidence_scope`). A fresh admission must name an attempt the lane never cited (`transition_attempt_not_fresh`), so a fence still requires fresh admission and never redispatch.
- `approval_response` cites an `aps_` on the node (or, for a task, on one of its lanes) whose decision is `approved`. `verdict` cites a `vrd_` on the node, with `outcome` exactly `pass` for `verified` and anything else for `failed`. A task's `evidence` cites an `evd_` on one of its lanes, and `reconciliation` cites an `rcv_` whose attempt stored evidence links to one of its lanes. `completed` cites nothing and needs every lane of the task, and at least one, to be `verified` (`transition_nodes_unverified`).

An exact replay of a stored transition is accepted unchanged even if the binding has moved on since. Migration 2 adds the nullable `transitions.evidence_record_id` column; existing rows keep `NULL` and their digests, and the rules apply to new writes only. `Store::audit_transitions` reports stored graph and node history that breaks the structural rules (initial state, record state, edge, citation presence and kind), oldest record first, and repairs nothing. Evidence content is judged only at write time.

## Leases and revocations (row 6, experimental)

The #11 owner decision of 30 November 2026 gives row 6 an append-only, experimental representation. `psyche.lease.v1` (`lse_`) grants one exact `capability` (a reason code) over one `scope_digest` on one `nod_` node to one holder, under a `policy_revision`, at an `epoch` of 1 or more, for `issued_at <= t < expires_at`. A renewal is a new lease that names its predecessor, keeps the holder, node, capability and scope, takes the next epoch and is issued inside the previous window. `psyche.lease_revocation.v1` (`lrv_`) revokes one lease at its epoch, for a closed `reason` (`released`, `superseded`, `authority_revoked` or `policy_changed`). No record is ever rewritten. Expiry needs no record, and fencing (held row 11) is not a revocation reason. Build's product lease generation stays local under row 16, and runtime access still goes to the resource owner. Neither kind is in the first Build profile kit, and neither is a stable claim. `recovery.lease_id` stays a bounded string in v1.

`psyche_core::contracts::lease::verify_lease_presentation` checks what a holder presents, for example after a reconnect, against the lease, every lease recorded for the node and every revocation. Holder, node, revision, epoch, capability and scope must match exactly. Any later lease for the node makes the presentation stale, and any revocation naming the lease refuses it. `verify_lease_renewal` refuses a renewal that widens or changes the grant, skips an epoch, falls outside the previous window or renews a revoked lease. Both are pure, return one reason code per rule and grant nothing.

The store enforces them (#87, experimental). Leases and revocations are written only through `Store::admit_lease` and `Store::admit_lease_revocation`, each inside one `IMMEDIATE` transaction; `Store::ingest` and `Store::insert` refuse both kinds. Epochs are strictly monotonic per node:

- Another lease at the same node and epoch is refused with `lease_epoch_conflict`.
- A renewal must pass `verify_lease_renewal` and be the node's next epoch. A renewal of a lease that is no longer the node's latest is refused with `lease_superseded`.
- A fresh grant must take the next epoch (`lease_epoch_not_next`), and is refused with `lease_live_on_node` when its issuance precedes the expiry of any earlier unrevoked lease on the node. A fresh grant is eligible at the prior lease's exact expiry.
- A revocation must name a stored lease at that lease's node and epoch (`lease_revocation_mismatch`), and a lease is revoked at most once (`lease_already_revoked`).
- A missing predecessor or lease is refused with `admission_reference_missing`.

`Store::verify_lease_presentation` runs the presentation check against stored history in one read transaction. Stored rows are not rewritten, and `Store::audit_admission` replays leases and revocations in insertion order to report those that admission would now refuse. [Record schema notes](protocol/RECORD-SCHEMAS.md)

## First Build profile

The separately negotiated `psyche.build_receipt_binding.v1` wire record binds an execution request to exact native receipt bytes under the Psyche issuer’s signature. Use the first-profile verifier at the Build interchange boundary. Existing G2 journal readers retain their closed storage registry and compatibility behavior. [Schema, golden bytes and verifier](../profiles/build-receipt-binding/README.md) · [Approved ownership](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7117194956)

## Proposed process-attempt fencing consumer profile

**This section is a proposal. It is not a contract.** It is a draft for
producer review under
[Psyche #19](https://github.com/OpenCoven/psyche/issues/19) and
[#12](https://github.com/OpenCoven/psyche/issues/12), written for the
`coven-agents` consumer in
[Coven #804](https://github.com/OpenCoven/coven/issues/804). No producer has
approved it.
[#12 ADR 3](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7117320214)
decided that the graph-owning host issues a fence disposition for this profile,
and only on authenticated containment evidence from the owner of each resource
that can still act. Who enforces a fence in process is not decided, and neither
is the host binding. Until a profile is approved, a consumer keeps
every abandoned-running, termination-unknown and recovery-required invocation
non-dispatchable. Nothing here changes a G2 schema or permits a consumer to
act.

### What the existing validator checks

`ReconciliationDisposition::validate_for` checks a `Returned` or `Fenced` value
against one request. The disposition id and the session id or fence token must
be non-empty and at most 255 bytes. The correlation and the ambiguity digest
must equal the request's. The recorded time must be UTC and not earlier than
the correlation's creation time. `Unresolved` passes without any check.

It does not read the request's `reason_code`, does not call the request's own
`validate`, does not compare the recorded time with `valid_until`, and cannot
tell who issued the value. A passing result alone never permits recovery.

### Proposed consumer obligations

If a producer approves this proposal, a consumer would:

- Take the immutable reconciliation request from the graph-owning host and
  store it unchanged. It must not mint graph, node, attempt or familiar
  identities to satisfy the correlation shape.
- Use its local invocation, attempt and process-instance identifiers only to
  look up that request. A process identifier never keys a retained disposition.
  A request has one local binding, and a second binding is refused.
- Never mint, parse, order or infer a fence token. Never infer fencing from
  process death, a dropped future or an absent live-attempt entry.
- Validate the stored request and ask the bound host to replay the disposition
  for that exact request on every lookup, including after its journal is
  reopened.
- Retain one `Fenced` disposition per request, with its id, token, correlation,
  ambiguity digest and recorded time, in the same atomic step as the
  transition.
- Append to its history and never rewrite it.

The one transition the proposal would permit is from `abandoned-running`,
`termination-unknown` or `recovery-required` to `reconciled-fenced`, exactly
once per request. From any other state a valid `Fenced` value changes nothing
and is not retained. An exact replay of the retained value changes nothing. A
different value for the same request is a conflict: the original stays, and the
conflict is appended to the history.

The invocation stays blocked in every other case:

- the host is unavailable or cannot reproduce its disposition;
- the host returns `Unresolved` or `Returned`;
- the value fails the validator, including a stale one recorded before the
  correlation was created;
- the reply comes from a peer other than the bound one, or there is no binding;
- the stored request no longer decodes or validates;
- the outcome is anything the consumer does not recognise. Unknown stays
  blocked.

Reconciliation would never create an attempt or make one dispatchable. A
`Fenced` disposition resolves the ambiguity of its own attempt only. A new
dispatch needs its own fresh admission that names a new request and attempt for
the same work
([#12 ADR 3](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7117320214)).

### Not decided

- The in-process enforcer of a `Fenced` disposition. ADR 3 returned it to
  [#19](https://github.com/OpenCoven/psyche/issues/19) and
  [Coven #804](https://github.com/OpenCoven/coven/issues/804).
- How a consumer authenticates the issuing host.
- The issuer the suites exercise. C-S6 and C-S11 call `CovenPort::reconcile`,
  where the scripted Coven port issues the disposition. This proposal and
  ADR 3 have the graph-owning host issue it.
- The evidence that the old process, every delegated descendant and every
  already dispatched tool can no longer act. Only the host could establish it,
  and no fixture here does.
- Durable replay of a disposition after the issuing host restarts.

### Decided since this proposal

- The issuer of a `Fenced` disposition. [#12 ADR 3](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7117320214)
  decided that the graph-owning host issues it, for this profile only, on
  authenticated containment evidence from the owner of each resource that can
  still act. Coven is that owner for its sessions. The in-process enforcer is
  still open (see above).
- Redispatch after a fence. [#12 ADR 3](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7117320214)
  decided that a fence resolves only its own attempt and that a new dispatch
  needs its own admission. [PR #72](https://github.com/OpenCoven/psyche/pull/72)
  applied this to the conformance suite: a `Fenced` disposition now yields
  `RedispatchEligibility::AmbiguityResolvedRequiresAdmission` and
  `RedispatchDecision::AmbiguityResolvedRequiresAdmission`, and only a fresh
  admission yields `RedispatchDecision::FreshlyAdmitted`. `docs/TESTING.md`
  states the same rule. This matches the consumer obligation above.

### Evidence and its limits

`crates/psyche-coven/tests/fencing_profile.rs` calls the real Psyche API for
`AdoptionRequest::new`, `correlation()`, `ReconciliationRequest::validate`,
`validate_for` and the `ExecutionCorrelation` serde round-trip. Everything else
in that file is a consumer model written inside the test: the binding, the peer
check, replay, duplicate and conflict handling, the transition, the append-only
history, the dispatch spy and the crash handling. Its "wrong issuer" case
compares two strings and is not issuer authentication. No `coven-agents` code
runs.

In that model a subprocess exits on either side of commit. The parent reopens
the SQLite file, asks for replay and checks the one retained disposition and
the one appended transition. `psyche-test-support` cases C-S6 and C-S11 cover
faults before a disposition, a lost reply after a committed one, exact replay
after restart and changed-request conflicts, all against retained in-memory
fake state.
