# Orchestration role definitions (experimental)

**Status:** experimental and unpublished, under [#127](https://github.com/OpenCoven/psyche/issues/127). This is not a stable contract, and downstream repositories must not pin it. Nothing here admits, assigns or dispatches anything. [Ownership boundary](../../docs/PROTOCOL-OWNERSHIP.md#orchestration-role-boundary) · [Representation decision](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7461725758)

An orchestration role is a versioned, closed definition of a position in a task graph. It does not say who performs the role or how a runtime is launched. Familiar Contract owns the familiar's own `ROLE.md`, coven-runtimes owns runtime behaviors, and Coven owns template binding.

A definition is profile vocabulary, not a record. It has no record ID, the store never holds it, and the record registry is unchanged. A definition is pinned by the SHA-256 of its RFC 8785 bytes. A changed definition is a new `version`, never an edit to a pinned one.

## Schema `psyche.experimental.orchestration_role.v1`

The type is `psyche_core::contracts::role::RoleDefinition`. Every field is required and every object is closed.

| Field | Rule |
|---|---|
| `schema_version` | Exactly `psyche.experimental.orchestration_role.v1`. Any other string is refused as `UnsupportedVersion` before any other rule. |
| `key` | Lowercase ASCII words of letters and digits joined by single underscores, starting with a letter. At most 64 bytes. |
| `version` | 1 to 2^32−1. |
| `purpose` | 1–512 bytes with no control characters. It is descriptive and carries no rule. |
| `grant_ceiling.capabilities` | Strictly ascending exact capability tokens from the grant vocabulary Coven signs, such as `analysis.read`. Each token has at least two dot-separated words and at most 128 bytes, and the list holds at most 32 tokens. Psyche compares tokens byte for byte and never expands a pattern. |
| `grant_ceiling.scope` | `none` or `signed_input_read`. Any scope other than `none` needs at least one capability. |
| `required_runtime_behaviors` | Strictly ascending values from `preassigned_session_id`, `speed`, `stream` and `think`, mirroring the coven-runtimes `Capabilities` flags. A behavior is a precondition and grants nothing. |
| `inputs` | Non-empty and strictly ascending values from `predecessor_result` and `signed_input`. `predecessor_result` needs a non-empty `depends_on`. |
| `evidence_obligations` | Strictly ascending values from `entry_acknowledgement` and `terminal_result`. It always includes `terminal_result`. |
| `depends_on` | Strictly ascending role keys, at most 16, never the role's own key. These are the roles whose terminal evidence must be verified before this role is admitted. |
| `separated_from` | Strictly ascending role keys, at most 16, never the role's own key. These are the roles whose assignee in the same execution must be a different enrollment. |
| `cardinality` | `min` and `max` with 1 ≤ `min` ≤ `max` ≤ 16. |
| `indeterminate_disposition` | `hold_for_reconciliation`, the only value. An unknown outcome stays indeterminate until the canonical reconciliation rule permits a disposition. |

Every closed value comes from the approved two-lane flow, `coven.psyche.two-lane-digest.v1`. Its digest worker reads only the signed input under `analysis.read`. Its verifier has no external grant and consumes the signed input and the retained digest. Each worker owes an entry acknowledgement and a terminal result, and the attempt holds for reconciliation when interrupted. A new value needs a cited flow and a new schema version.

Ordering is by the wire spelling, so any language can check the canonical form without knowing the Rust declaration order. Cross-role rules are checked when a catalog is resolved. See [Catalog v1](#catalog-v1).

## Refusals

`RoleDefinition::decode` returns a `RoleError` and never defaults a value:

- `TooLarge`: more than 64 KiB.
- `UnsupportedVersion`: any `schema_version` string other than v1.
- `Shape`: not one strict JSON object of the closed shape. This covers bad JSON, a duplicate key, an unknown or missing field, a wrong type, a positional array, a single-key enum object, or a value outside a closed vocabulary.
- `Invalid { field }`: a rule in the table above is broken. The field is a dotted path.
- `NonCanonical`: returned by `RoleDefinition::decode_canonical` when the bytes are not the definition's own canonical encoding. Pinned files must use that entry point.

## JSON Schema

[`schemas/psyche.experimental.orchestration_role.v1.schema.json`](../../schemas/psyche.experimental.orchestration_role.v1.schema.json) is a Draft 2020-12 structural schema. It accepts every definition the decoder accepts, but passing it does not make a definition valid. Only `RoleDefinition::decode` decides validity. `crates/psyche-core/tests/orchestration_role_schema.rs` runs one corpus through both and pins each verdict. It compiles the schema offline, and its loader refuses every URL.

## Parser-only rules

The decoder refuses these and the schema cannot state them:

| Rule | Why the schema accepts |
|---|---|
| **strictly ascending** | `uniqueItems` refuses a duplicate, but JSON Schema cannot require an order. This applies to capabilities, runtime behaviors, inputs, evidence obligations, `depends_on` and `separated_from`. |
| **never its own key** | A schema cannot compare a list item with the sibling `key`. |
| **min not above max** | A schema cannot compare `cardinality.min` with `cardinality.max`. |
| **byte lengths** | `maxLength` counts code points. The decoder bounds `purpose` in bytes, so a multibyte purpose can pass the schema and fail the decoder. |
| **document size** | The 64 KiB bound applies to the bytes, which a schema never sees. |
| **integral spelling** | A schema treats `1.0` as an integer. The decoder refuses any fractional spelling. |
| **duplicate keys** | An ordinary JSON parser keeps one of the duplicates before the schema runs. The decoder refuses the document. |

## Vector

[`vectors/synthetic-role.v1.json`](vectors/synthetic-role.v1.json) is one synthetic definition that exercises every field. It names no real role and binds nothing. Its canonical bytes have no trailing newline, and its reviewed digest is `sha256:6627471c7ae9b5afc94df9882ed2903f096337b9adeab7cdee73e42d7982bc6f`, pinned as `PINNED_DIGEST` in `crates/psyche-core/tests/orchestration_role.rs`.

Do not edit the vector by hand. Change the typed construction in `construct` in that test, then run:

```sh
PSYCHE_REGENERATE_ROLE_VECTORS=1 cargo test --locked -p psyche-core --test orchestration_role -- --nocapture
```

A run that rewrites the file fails on purpose and prints the new size and digest. Review the diff, re-pin `PINNED_DIGEST`, and re-run without the variable. If the file is already current, the run is an ordinary check. Any value other than exactly `1` fails the run.

## Catalog v1

[`catalog.v1.json`](catalog.v1.json) (`psyche.experimental.orchestration_role_catalog.v1`) pins one version of each role by the SHA-256 of its canonical definition. Definitions are in [`roles/`](roles/):

| Key | Pin | Grant ceiling | Inputs | Depends on | Separated from |
|---|---|---|---|---|---|
| `digest` | `sha256:6028e104728f4943b004dc188c2aedee94fceb7172549c15b9c752cfcb4bf14a` | `analysis.read` over `signed_input_read` | `signed_input` | none | `verifier` |
| `verifier` | `sha256:0bfd6d8eb3745125129d2ef983a9eae9b025c3327802e5207cf6433017ebab32` | none | `predecessor_result`, `signed_input` | `digest` | `digest` |

Each role takes exactly one assignee, owes an entry acknowledgement and a terminal result, and holds for reconciliation. The catalog itself is pinned as `sha256:82a3236df417fa7dfa109838c7af48ceebe76aaa0528361a09f32b40e637e19e`.

`RoleCatalog::resolve` admits a set of definitions only when each listed `(key, version)` is supplied exactly once and matches its pin. Every `depends_on` and `separated_from` key must be listed, every separation must be declared on both sides, and dependencies must be acyclic. Each failure is a `CatalogError` naming the key: `UnlistedDefinition`, `DigestMismatch`, `MissingDefinition`, `UnknownReference`, `AsymmetricSeparation` or `DependencyCycle`. A catalog lists exactly one version per key, so a changed role means a new catalog version.

The two-lane descriptor and worker protocol remain the authority for the live pair, and the catalog does not change them. The same two roles serve `coven.psyche.two-lane-digest.v1` and its v2 outcome profile. v2 commits the same grants, its signed expectation is part of the verifier's signed input, and a failed verdict is still the verifier's terminal result. Two tests hold the catalog equal to the pair under both profiles, so neither side can change alone:

- `crates/psyche-coven/tests/role_catalog_two_lane.rs` checks that each v1 and v2 descriptor worker's capabilities and scopes are exactly its role's ceiling, that there is one worker per role, and that the pair refuses one enrollment for both roles.
- `crates/psyche-runtime/tests/role_catalog_workers.rs` checks that the catalog keys are the worker role spellings, and that each installed worker accepts exactly the predecessor input its role declares, in the original frame and in the versioned outcome frame.

`crates/psyche-core/tests/orchestration_role_catalog.rs` generates the catalog and both role files with the same command as the vector and pins all three digests.

## Not settled here

- A JSON Schema for the catalog document.
- The deterministic assignment resolver and the grant intersection.
- The role-profile pin that Coven templates reference. That needs a named Coven owner first.

Rollback is reverting the change. No record, store table, migration, wire format or consumer depends on this profile.
