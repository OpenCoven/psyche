# Task and lane projection (row 5, experimental)

**Status:** experimental and unpublished, under [#11](https://github.com/OpenCoven/psyche/issues/11). This is not a release and not a stable contract. It is not in the first Build profile kit, and nothing in it authorizes a dispatch, retry or redispatch. [Owner decision of 30 November 2026](https://github.com/OpenCoven/psyche/issues/11#issuecomment-7277786828)

Row 5 of the approved ownership matrix covers graph, node, task, lane, attempt, delegation and budget. Psyche is the producer. The registry already has kinds for all of these except task and lane, and the owner chose to represent those two as named projections of existing kinds rather than as new kinds with new prefixes. That avoids giving one fact two identities.

## The projection

[`projection.v1.json`](projection.v1.json) is the machine-readable form (`psyche.experimental.task-lane-projection.v1`).

| Role | Projects onto | Identity | State | Link |
|---|---|---|---|---|
| Task | `psyche.graph.v1` | `grf_` `graph_id` | `graph.state` | `root_intent_id` names the intent the task serves |
| Lane | `psyche.graph_node.v1` | `nod_` `node_id` | `graph_node.state` | `graph_id` names the lane's task |

An attempt within a lane remains `psyche.execution_binding.v1` (`att_`), delegation remains `dlg_`, and budget remains `bud_`.

## Build's native IDs

Build keeps its own task and lane IDs as product-local data under row 16. A native ID:

- is at most 255 bytes;
- must not parse as a Psyche record ID (`RecordId::parse_any` must refuse it);
- may reference a `grf_` or `nod_` ID, and never replaces one.

A Psyche ID is always the durable identity. Build may look one up by its native ID, but it does not derive the Psyche ID from it, and a native ID that changes never moves a Psyche record.

## Experimental transition table

The table lists, for each graph state and each node state, the states it may move to. It stays experimental. Since #87 item C, `psyche-core` compiles it as `contracts::transition_table` (held equal to this file by `the_compiled_table_equals_the_profile`), and `psyche-store` refuses new graph and node transitions that break it. Rows stored before then are only reported, by `Store::audit_transitions`. [Store enforcement](../../docs/SCHEMAS.md#task-and-lane-projection-row-5-experimental) Each edge may name the evidence it requires from a closed list: `approval_response`, `cancellation_acknowledgement`, `coven_adoption`, `coven_non_adoption_proof`, `coven_terminal_state`, `dispatch_attempt`, `evidence`, `fresh_admission`, `reconciliation`, `verdict` and `verified_nodes`. Coven owns the adoption, non-adoption and terminal facts (row 9). Psyche records them and does not invent them.

`crates/psyche-core/tests/task_lane_projection.rs` holds the table to these invariants and shows a refused edit for each one:

- The state lists equal the decoder's vocabularies (11 graph states and 22 node states), and every listed state decodes in its kind.
- Terminal states have no outgoing edge, and every other state has one. Every state is reachable from `draft` or `proposed`, and every non-terminal state can reach a terminal one. There are no self-transitions or duplicate edges.
- **No redispatch without fresh admission.** Once a lane is `dispatching`, it can only reach `dispatching` again through `admitted`. After the first admission, only a lane with authenticated non-adoption proof for its prior attempt may re-enter `admitted`, and each admission requires a fresh attempt. A lane in recovery may enter `failed` only with validated terminal evidence for its prior attempt. An uncertain or unattributable attempt stays blocked. Only `reserved` leads to `dispatching`. That edge cites `dispatch_attempt`, existing evidence that binds the lane to its canonical execution attempt. Planning does not claim an attempt. A claimed attempt belongs to one lane across restart. Contradictory adoption history cannot authorize non-adoption.
- **Unknown never becomes success silently.** Leaving `adoption_unknown` or `termination_unknown` for any state other than `recovery_required` requires named evidence, and neither unknown state is terminal. Entering `adopted`, `verified` or the graph's `completed` always requires evidence.
- Every evidence name is from the closed list.

## What this does not settle

- Portable stale-correlation, ambiguity, crash and restart cases for `execution_binding`. Those wait on held row 11 (fencing) and deferred row 12 (termination acknowledgement and unresolved outcomes).
- Build's adoption of the projection, which is a Build decision under #13.

Changing an edge means changing this file and `crates/psyche-core/src/contracts/transition_table.rs` together. No record, vector or schema depends on the table, and stored transitions keep their digests if it changes; a narrower table only makes `Store::audit_transitions` report more stored rows.

## Retained checks for dispatch and terminal outcomes

An edge’s `retained_check` supplements its individual evidence citation. When an adopted lane fails, the retained binding for its exact attempt must have an authenticated terminal state. A non-passing verdict still has to be cited when failing from verification. A task can fail only after every dispatched attempt has a terminal state, a termination acknowledgement or consistent proof of non-adoption. A task with no dispatched lane can fail through recovery. To cancel a task, the cited acknowledgement must belong to a dispatched lane, and each dispatched attempt must have an acknowledgement or consistent proof of non-adoption. A failed or cancelled task rejects further dispatch. The store checks these facts in the same transaction as the transition.

A reconciliation references a previously dispatched, currently bound attempt on that task. The recovery record must have a positive reconciliation count and the authenticated binding must show adoption with no pending cancellation, consistent non-adoption, termination acknowledgement or a terminal state. A planning link, unresolved binding or free-form operator text alone does not establish a completed reconciliation.

## Store rollback

Before enabling a writer that can add transition evidence, take and verify a consistent SQLite backup. A subsequent write can migrate the store from v1 to v2. Earlier readers refuse v2. To resume an earlier deployment, keep the newer store intact and restore the verified v1 backup to a separate location. The older snapshot contains history only through its backup point. Any later graph or lane transitions and their evidence remain in the preserved v2 store. Reopen that store with the compatible writer and audit the retained transitions before resuming from it. [Historical reader and restore procedure](../../conformance/receipt-store-compatibility/README.md)
