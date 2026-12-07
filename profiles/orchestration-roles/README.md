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

Ordering is by the wire spelling, so any language can check the canonical form without knowing the Rust declaration order. Cross-role rules are not checked here. These include whether every referenced key exists, whether dependencies are acyclic and whether separation is symmetric. They belong to the catalog.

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

## Not settled here

- The catalog: digest and verifier entries that reproduce today's behavior, with the cross-role rules.
- The deterministic assignment resolver and the grant intersection.
- The role-profile pin that Coven templates reference. That needs a named Coven owner first.

Rollback is reverting the change. No record, store table, migration, wire format or consumer depends on this profile.
