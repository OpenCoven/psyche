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

## Working roles

`implementer` and `reviewer` are the first roles whose result someone acts on ([#157](https://github.com/OpenCoven/psyche/issues/157), [owner decisions](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7625691187)). Their definitions are pinned in [`roles/`](roles/), and [catalog v2](#catalog-v2) lists them. [`coven.psyche.role-catalog.v2`](#coven-role-catalog-v2-profile) admits them, and the runtime runs them as two lanes through the [lane ledger](#lane-ledger). Catalog v1 refuses each as `UnlistedDefinition`.

| Key | Pin | Grant ceiling | Inputs | Depends on | Separated from |
|---|---|---|---|---|---|
| `implementer` | `sha256:a26367d4acffe61019221a89b7fc149a0cba1fd7e812a53b30cc48fd901c1d09` | `analysis.read` over `signed_input_read` | `signed_input` | none | `reviewer` |
| `reviewer` | `sha256:232266dbd48771a7920d0e872548663faf5c4ffbd032b904295d7478fea931f0` | none | `predecessor_result`, `signed_input` | `implementer` | `implementer` |

The implementer reads the signed input and returns one bounded proposed artifact. It changes nothing outside its own result. The reviewer holds no grant, consumes the signed input and the retained proposal, and approves or rejects it. The reviewer must be a different enrollment from the implementer.

Both definitions use only the v1 vocabulary. The implementer's ceiling equals the digest role's and the reviewer's equals the verifier's, so neither adds authority. A role that writes needs a new scope value, a new schema version and its own owner decision. Each role takes exactly one assignee, owes an entry acknowledgement and a terminal result, and holds for reconciliation.

The same test and command generate both files, and `the_first_working_roles_are_pinned_and_add_no_authority`, `catalog_v1_admits_neither_working_role` and `a_changed_working_role_no_longer_matches_its_pin` hold these rules.

## Catalog v2

[`catalog.v2.json`](catalog.v2.json) uses the same catalog schema with `catalog_version` 2, and lists exactly `implementer` and `reviewer` at the pins above.

**Catalog v2 pin:** `sha256:d4a8dc99c987a9fddbc267b1682d3b20c1b0cc0d65b15e877329d89b12acedf1`

Catalog v2 does not replace catalog v1. They are two pins over disjoint roles, and catalog v1's bytes and pin are unchanged. Catalog v2 refuses a `digest` or `verifier` definition as `UnlistedDefinition`, as catalog v1 refuses the working roles.

`coven.psyche.role-catalog.v1` supports only catalog v1 and refuses the catalog v2 pin with `UnsupportedCatalog` before it reads any role. Only [`coven.psyche.role-catalog.v2`](#coven-role-catalog-v2-profile) admits catalog v2, and it refuses the catalog v1 pin the same way.

The same test and command generate the file. `catalog_v2_lists_exactly_the_working_roles`, `catalog_v2_admits_neither_two_lane_role` and `catalog_v1_stays_readable_beside_catalog_v2` hold these rules in `psyche-core`, and `this_profile_refuses_catalog_v2` holds the refusal in `psyche-coven`.

Admission over catalog v2 is the same pure function. `crates/psyche-core/tests/orchestration_role_admission.rs` holds its cases: the working pair is admitted with exactly its ceilings, a self-review is `assignment_separation_violated`, any grant to the reviewer or a write for the implementer is `assignment_grant_exceeds_ceiling`, each catalog refuses the other's roles as `assignment_unknown_role`, and a property test holds the implementer's effective grant to the intersection of every bound.

## Assignment admission

A planner, human or model, may propose who takes which role in one execution. A proposal is never authority. `psyche_core::contracts::role::assignment::admit` checks it against a resolved catalog and returns either the admitted assignments or every structured denial it found ([owner decision](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7470338174)). It is a pure function: it reads no clock, store or environment, and the result does not depend on the order of the proposal.

Each assignment names a role key and an enrollment, the behaviors its runtime declares, and one bound from each authority. Each authority's own adapter authenticates its bound, and Psyche never parses a Coven descriptor, a Threads payload or a familiar `ROLE.md`:

| Authority | Bound | Rule |
|---|---|---|
| Coven definition grant | `coven_grant` | Must lie within the role ceiling. A wider grant is refused, never clipped. |
| Delegation | `delegation` | Narrows. A wider bound adds nothing. |
| Threads decision | `threads_decision` | Narrows. A wider bound adds nothing. |
| Familiar `ROLE.md` | `familiar` | `unrestricted`, a restriction bound that narrows, or uninterpretable, which is refused. |

Every bound is required, so a missing bound is a denial, never "unrestricted". The effective grant is the role ceiling intersected with every bound. Its capabilities are the ceiling's tokens that every bound lists, and its scope is the narrowest. A grant left with no capability keeps no scope. Runtime behaviors are preconditions: the assignee's runtime must declare each behavior the role requires, and a behavior grants nothing.

Across the proposal, each role present must have between `min` and `max` distinct enrollments, every role it depends on must be assigned, and no enrollment may hold two roles that are separated. A role the proposal does not use is not required. The proposal must name the catalog digest it was planned against.

An admitted set (`psyche.experimental.role_assignment.v1`) lists each assignment with its role version, its role pin, its enrollment and its effective grant, in ascending order by role and then enrollment, together with the catalog pin. Its digest is the SHA-256 of its RFC 8785 bytes. The two-lane pair with the descriptor's grants admits as `sha256:f4fda8c831174cee4b33da0d31c760977f93eb3df513bf28e17d9e6c3da98b04`.

Denials are returned in ascending order without repeats. Each has a stable code:

| Code | Meaning |
|---|---|
| `assignment_empty_proposal` | No assignment. |
| `assignment_too_many` | More than 64 assignments. Nothing else is checked. |
| `assignment_catalog_mismatch` | Planned against a different catalog. |
| `assignment_malformed` | A role key, enrollment or bound is malformed. The denial names the position and field and never echoes the value. |
| `assignment_unknown_role` | The role key is not in the catalog. |
| `assignment_duplicate` | One enrollment is proposed twice for one role. |
| `assignment_cardinality_below`, `assignment_cardinality_above` | Too few or too many distinct enrollments for a role. |
| `assignment_missing_dependency` | A role depends on a role the proposal does not assign. |
| `assignment_separation_violated` | One enrollment holds two separated roles. |
| `assignment_missing_behavior` | The runtime does not declare a required behavior. |
| `assignment_missing_bound` | An authority's bound is absent. |
| `assignment_uninterpretable_restriction` | Familiar Contract could not interpret the restriction. |
| `assignment_grant_exceeds_ceiling` | Coven's grant asks for more than the role ceiling. |

An enrollment is 1–128 printable, non-space ASCII bytes.

## Assignment binding

An admitted set is persisted per execution by `psyche_store::automation::role::bind`, in its own host database, `automation-role-host.sqlite3` (`user_version` 1) ([owner decision](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7470892871)). The two-lane pair host database is unchanged.

| Table | Holds |
|---|---|
| `assignments` | One row per execution: the catalog pin, the admitted-set pin and the set's canonical bytes. |
| `claims` | One row per `(execution, role, enrollment)`. `CHECK`s hold the role-key format, not a list of roles, and the enrollment's 1–128 byte length. |
| `separations` | The catalog's separated pairs among the bound roles, lower key first. |

The trigger `claims_separated` refuses a claim whose enrollment already holds a role separated from it in the same execution. The store enforces separation of duty itself, even for a set that never passed the resolver.

`bind` runs in one immediate transaction:

- If no set is bound yet, it writes every row and returns `first: true`.
- If the identical set is already bound, it returns the original with `first: false`. Recovery rebinds this way after a restart.
- If a different set is already bound, it returns `Conflict`. A mid-flight role change is a new attempt behind the canonical reconciliation rule, never a rewrite.

`bind` also refuses a set for another catalog, an unlisted role, a role at another version or pin, an empty set, a duplicate claim and a malformed execution identity (1–128 printable, non-space ASCII bytes). `lookup` reads the original without creating a store. A stored set that no longer hashes to its pin or exceeds 64 KiB, or a changed schema, is `Storage`, never a binding.

## Lane ledger

`psyche_store::automation::lane` holds the entry and result evidence of each lane of a bound execution, in its own host database, `automation-lane-host.sqlite3` (`user_version` 1) ([owner decision](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7625691187), [rules](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7627791953)). The pair host database names `digest` and `verifier` in a `CHECK`. This ledger holds any role key, so the working roles need no migration, and the pair host database and the role host database are unchanged. Only [`coven.psyche.role-catalog.v2`](#coven-role-catalog-v2-profile) uses it.

| Table | Holds |
|---|---|
| `plans` | One row per execution: the catalog pin and the admitted-set pin of the original binding. |
| `separations` | The catalog's separated pairs among the bound roles, lower key first. |
| `dependencies` | Each bound role and a role whose retained result it consumes. |
| `claims` | One row per `(execution, role)`: the assigned worker, its signed enrollment bytes and the original producer, invocation, attempt and packet. A `CHECK` holds the role-key format, not a list of roles. |
| `entries` | The worker's entry acknowledgement. It needs its claim. |
| `results` | The worker's retained result. It needs its entry. |

The store enforces two rules itself, for any writer:

- The trigger `claims_separated` refuses a claim whose worker already holds a role separated from it in the execution. A reviewer can never be the implementer's worker.
- The trigger `claims_dependent` refuses a claim until every role it depends on has a retained result. With the entry and result keys, a reviewer result cannot exist without the implementer's.

`reserve` takes an immediate transaction on the parent database before checking the reservation. It holds that writer lock through the lane transaction’s commit or rollback. Receipt retention and protected continuation take the same parent lock, so a closure that wins first prevents the claim. If the claim wins first, it commits before closure can proceed. Both locks are released before worker I/O. A failed freshness check returns `Expired`. The store refuses with `Conflict` unless all of these hold:

- The parent reservation is the original one, with no receipt and no continuation.
- The caller's admitted set is byte for byte the set bound to the execution in `automation-role-host.sqlite3`, under the same catalog. Recovery claims under the original binding or not at all.
- That set assigns the lane's role to exactly one worker.
- The lane has no claim yet. A claim is the one opportunity to start a worker, and a claim with no entry or result stays unresolved and is never claimed again.
- A role with a dependency names the exact retained result of that role. A role with none names no predecessor.

The first claim of an execution writes its `plans`, `separations` and `dependencies` rows, and every later claim must name the same pins. A lane that consumes more than one predecessor is outside this ledger and is refused.

Tests: `crates/psyche-store/tests/automation_lane.rs` runs catalog v2 through the ledger, writes directly against the database to show both triggers refuse without the store's interface, and holds two properties over arbitrary write orders and worker pairs. `crates/psyche-store/tests/crash.rs` kills the process before and after a claim commits.

Rollback is not creating the file: nothing reads it until a profile uses it, and an earlier binary never opens it.

## Coven role-catalog profile

`psyche_coven::automation::role_catalog::admit` admits the experimental opt-in profile `coven.psyche.role-catalog.v1` (M4a). It follows [the carrier decision](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7551248811) and [the familiar bound decision](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7551750612). The Coven side is tracked in OpenCoven/coven#1964.

- **Request.** Exactly `profile`, `operation` (`sha256-then-verify`), `text` (at most 4,096 bytes) and `catalogDigest`.
- **Enrollment.** The signed invocation enrollment is `{catalogDigest, workers}`. Each worker gives exactly `role`, `id`, `executableDigest` and `familiarRestriction`.
  - Its catalog must equal the request's.
  - It lists 1–64 workers.
  - Each `id` follows the pair's identity rule. Each enrollment runs exactly one executable, and each executable stands behind exactly one enrollment.
  - Anything else is `Invalid`.
- **Catalog.** Psyche supports only catalog v1 (`supported_catalogs`). Any other pin is `UnsupportedCatalog`, refused before admission.
- **Bounds.**
  - The Coven grant is each role's ceiling, which the descriptor commits.
  - The delegation and the Threads decision are both the capabilities the signed execution binding grants the attempt, over its signed input.
  - The familiar restriction is only the signed `"unrestricted"`. A missing value is `assignment_missing_bound` (`familiar_restriction`). Any other value is `assignment_uninterpretable_restriction`.
- **Result.** Admission denials come back unchanged as `Denied`. With catalog v1, the pair admits to the same pinned set as the pure resolver.
- **Descriptor.** It carries the same worker grants as the two-lane descriptor, adds `catalogDigest`, and is ordered by role and then enrollment. Its version is `role-catalog.1`.

**Signed packets (M4b-1).** `psyche_coven::automation::Packet::verify` accepts the profile.
- **Order:** it admits only after both producer signatures verify, using the capabilities the signed binding grants.
- **Descriptor:** the binding must commit descriptor version `role-catalog.1` and the exact role-catalog descriptor.
- **Refusals:** an enrollment outside the profile is `invalid_packet`. Every admission refusal is `grant_denied`, following [the owner decision](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7553204078). The exact codes are covered by the pure tests.
- **Result:** a verified packet exposes the admitted set through `Packet::role_catalog`.
- **Runtime:** until M4b-2, the runtime refused such a packet with `trust_unavailable` before any store read or reservation.

**Runtime (M4b-2).** The runtime runs catalog v1's digest and verifier lanes through the two-lane executor. Configuration, operator commands and rollback are in [the automation profile](../authenticated-automation/README.md#run-the-role-catalog-pair).
- **Enrollment:** a separate owner key, `psyche.automation.role-catalog.v1`. A packet runs only if its signed enrollment equals the owner's exactly. Neither two-lane key admits this profile, and this key admits neither two-lane profile.
- **Binding:** the first admission binds the admitted set to the execution in the role host store before either lane enters. Every later adopt, lookup and receipt verification reads that original binding and requires the packet's admitted set to equal it. It never recreates a lost binding. Lane evidence without its binding is `storage_unavailable`, and a different bound set is `correlation_conflict`.
- **Result:** `psyche.automation.role-catalog-result.v1`, following [the owner decision](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7559560506). It has the two-lane result's shape and adds `catalogDigest` and `admittedDigest`. Each assignment digest commits both, with this profile and its descriptor entry. Two-lane results, assignment digests and worker evidence keys are unchanged.

Until Coven sends `familiarRestriction`, every request is denied.

## Coven role-catalog v2 profile

`psyche_coven::automation::role_review::admit` admits the experimental opt-in profile `coven.psyche.role-catalog.v2` ([#157](https://github.com/OpenCoven/psyche/issues/157)). It follows [the wire contract](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7627791953) and [the owner's decisions on it](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7628110593). It is a separate profile, not a new version of a v1 byte: `coven.psyche.role-catalog.v1` keeps its request, descriptor, result and assignment digests.

- **Request.** Exactly `profile`, `operation` (`propose-then-review`), `text` (at most 4,096 bytes) and `catalogDigest`.
- **Enrollment.** The same shape and rules as the v1 profile's. It must name exactly one `implementer` and one `reviewer`.
- **Catalog.** Only catalog v2 (`role_review::supported_catalogs`). Any other pin, catalog v1 included, is `UnsupportedCatalog`. The v1 profile still refuses catalog v2.
- **Bounds.** The same four bounds as the v1 profile. The effective grant is their intersection: the implementer gets at most `analysis.read` over its signed input, and the reviewer gets nothing.
- **Refusals.**
  - A self-review is `assignment_separation_violated`. One enrollment cannot hold both roles.
  - A role outside catalog v2 is `assignment_unknown_role`, including `digest` and `verifier`.
  - A worker cannot carry its own grant. Any enrollment field outside the shape is `Invalid`.
  - A reviewer without its implementer is denied. An implementer without a reviewer is `Invalid`, because nothing would gate its proposal.
- **Descriptor.** Each worker with exactly its role ceiling, plus `catalogDigest`, under this profile and operation. Its version is `role-catalog.2`.
- **Signed packets.** `Packet::verify` admits only after both producer signatures verify. The binding must commit `role-catalog.2` and the exact descriptor, so a binding that grants a worker more than its ceiling is `grant_denied`. A verified packet exposes the admitted set through `Packet::role_review`, and `Packet::role_catalog` stays empty.

**Operation.** `propose-then-review` is deterministic, so a consumer can recompute its result from the signed request alone.
- The implementer's proposal is the signed text, verbatim. Its digest is the result's `outputDigest`.
- The reviewer approves the proposal exactly when it is not empty. An empty proposal is rejected.

**Result.** `psyche.automation.role-catalog-result.v2` has the outcome result's shape and adds `catalogDigest` and `admittedDigest`. Each lane frame has the profile `psyche.automation.review-outcome.v1`. Each assignment digest commits this profile, its descriptor entry, the catalog and the admitted set, and the reviewer's also commits the digest of the implementer's frame.

| Review | Implementer lane | Reviewer lane | Aggregate |
|---|---|---|---|
| Approved | `succeeded`, with `outputDigest` | `succeeded`, with `predecessorDigest` and the same `outputDigest` | `succeeded` |
| Rejected | `succeeded`, with `outputDigest` | `failed`, with `predecessorDigest` and `failure` `{code: "review_rejected", proposalDigest}` | `failed`, with `failedDependency` naming the reviewer |

- An implementer result never settles alone. `Packet::review_result` builds the aggregate only from the implementer's frame and the reviewer's frame over that exact proposal digest. Anything else is `correlation_conflict`.
- A rejection settles only with the receipt outcome `failed` whose one partial failure is step `reviewer`, reason `review_rejected`.
- An outcome the host cannot determine is never written as either row. The execution stays indeterminate.

**Runtime.** The runtime runs the implementer lane and then the reviewer lane. Configuration, operator commands and rollback are in [the automation profile](../authenticated-automation/README.md#run-the-working-roles).
- **Enrollment:** a separate owner key, `psyche.automation.role-catalog.v2`. A packet runs only if its signed enrollment equals the owner's exactly. No other key admits this profile, and this key admits no other profile. The owner cannot enroll one identity or one executable in both lanes.
- **Binding:** as for the v1 profile, the first admission binds the admitted set in the role host store before either lane enters, and every later read requires that original binding.
- **Lanes:** each lane needs its own live admission from the producer and its own claim in the lane ledger. The reviewer's admission and claim both name the implementer's retained frame. The ledger refuses a reviewer claim by the implementer's worker, and any reviewer claim before the proposal is retained.
- **Workers:** `psyche-implementer-worker` and `psyche-reviewer-worker` are the reference executables. Each runs sandboxed with no grant of its own, announces its role, and receives only its assignment digest, the signed text and, for the reviewer, the proposal digest. The reviewer derives the proposal from the signed text on its own.
- **Verdicts:** the runtime recomputes each frame from the signed input and retains only a frame that matches. An approval or rejection the input does not imply, a verdict on another proposal or assignment, and the implementer's frame in the reviewer's place are all discarded.
- **Indeterminate:** a lane that was claimed and did not retain a frame is never claimed, asked for or entered again. The execution stays `indeterminate` on its original assignment, with the proposal retained and unsettled.
- **Recovery:** replay, lookup and receipt verification reopen the original execution, binding and lane evidence. Lane evidence without its binding is `storage_unavailable`. A binding without its lane evidence is `indeterminate`.

Rollback is removing the `psyche.automation.role-catalog.v2` enrollment, which refuses fresh admissions of this profile with `trust_unavailable`. Existing executions still reopen and verify. Reverting the code also refuses those packets, and leaves `automation-lane-host.sqlite3` and their role bindings unread. No migration exists.

## Not settled here

- A JSON Schema for the catalog document.
- Whether the two-lane profiles also bind through the role host store. They keep their own store until M5 decides.
- Binding each authority's bound to an existing digest commitment, such as `Delegation.scope_digest`.
- A reviewer that judges an opaque proposal. `propose-then-review` is deterministic so that a consumer can recompute it. A non-deterministic proposal needs its own proposal and owner decision.
- The Coven validator for `psyche.automation.role-catalog-result.v2`.
- The Coven validator for `psyche.automation.role-catalog-result.v1` (OpenCoven/coven#1964).

Rollback is removing the `psyche.automation.role-catalog.v1` enrollment, which refuses fresh role-catalog admissions with `trust_unavailable`. Existing role-catalog executions still reopen and verify without the enrollment. Reverting the code also refuses those packets, and leaves `automation-role-host.sqlite3` and their pair-host evidence unread. No migration exists, and no other profile reads the role host store.
