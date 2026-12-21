# Declared dependency impact projection

[Issue #173](https://github.com/OpenCoven/psyche/issues/173) tracks identifying downstream orchestration work that needs rechecking from canonical Psyche graph declarations. This bounded read-only consumer lives in `crates/psyche-runtime/src/impact.rs` and adds no daemon route, persistence authority, wire kind, worker admission, background job, or schema migration.

## Scope and boundaries

- **Psyche owns** declared orchestration dependencies (`GraphNode.dependencies`) and deterministic demand ordering over owner-visible canonical nodes.
- **Coven owns** (`OpenCoven/coven#1952`) recorded source corrections, privacy-scoped ancestry, client visibility enforcement, cursor behavior, and authoritative current revisions.
- **No inference or certification.** A declared dependency never proves a recorded read. Optional owner-supplied captured-copy edges are tagged separately (`captured_copy`) and never overwrite declared edges (`declared`). Every projection sets `certifies_current_verification: false` and `missing_capture_evidence: true`.

## Hidden-intermediate rule

To keep restricted and absent paths indistinguishable, `identify_affected` and `inspect_affected` never query, load, or count any record outside the caller's explicit `visible_nodes` set:

- If visible node `C` declares a dependency on node `B` outside `visible_nodes`, `B` is ignored identically whether `B` exists under another scope/familiar in SQLite or does not exist at all.
- Every projection emits the uniform coverage scope `"visible_declared_dependencies_only"`. `depth_limited` reflects only whether a visible edge from the `max_depth` frontier leads to an unreached visible node.
- Missing records and out-of-scope records both return `Refusal::ScopeMismatch` before traversal begins.

## Bounds and deterministic ordering

| Bound | Limit | Excess behavior |
|---|---|---|
| Visible nodes (`MAX_VISIBLE_NODES`) | 128 | `Refusal::InvalidInput` |
| Visible edges (`MAX_EDGES`, declared + captured) | 8,192 | `Refusal::InvalidInput` |
| Authenticated transitions (`MAX_TRANSITIONS`) | 8,192 | `Refusal::HistoryUnavailable` |
| Traversal depth (`MAX_DEPTH`) | 128 (`1..=128`) | `Refusal::InvalidInput` |

Scope validation checks `Graph.owner_principal_id`, `Graph.policy_revision`, `Graph.version`, each visible `GraphNode.graph_id`, and each visible node's `IdentitySnapshot` (`principal_id`, `familiar_id`, `revision`) before following any edge.

Reachable downstream visible dependents (`distance >= 1`) are ordered by `(priority, distance, node_id)`:

1. `pending_decision`: effective node state (from the latest authenticated transition or initial `GraphNode.state`) is `waiting_approval`, `awaiting_verification`, or `escalation_required`.
2. `requested_work`: node is explicitly named in `Request::requested_work` and is not a pending decision.
3. `historical_dependent`: any other reachable visible downstream dependent.

Shortest explanations choose the lexicographically smallest shortest path (comparing origin root, hop target IDs, and preferring `declared` over `captured_copy`).

## Missing Coven guarantees (`OpenCoven/coven#1952`)

Until `OpenCoven/coven#1952` supplies its producer contract, callers must observe these limits:

| Missing guarantee | Owner | Current Psyche consumer behavior |
|---|---|---|
| Authoritative recorded source corrections and read ancestry | `OpenCoven/coven#1952` | Follows only canonical `GraphNode.dependencies` and optional owner-supplied captured copies; always sets `missing_capture_evidence: true`. |
| Privacy-scoped live visibility and client permission checks | `OpenCoven/coven#1952` | Accepts only an already owner-visible node list and verifies stored graph/principal/familiar/revision scope; never makes permission decisions. |
| Authoritative current revisions and freshness certification | `OpenCoven/coven#1952` | Checks caller-pinned revisions against stored snapshots only; always sets `certifies_current_verification: false`. |

## Verification and rollback

```sh
cargo test --locked -p psyche-runtime --test impact
```

To roll back, stop invoking `psyche_runtime::impact` or revert this module. No schema, migration, wire format, or stored record changes.
