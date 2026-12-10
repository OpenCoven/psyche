# Cave observation profile kit

`psyche.experimental.cave-observation.v1` is the experimental, read-only profile that Coven Cave pins to decode and show Psyche orchestration state. It implements the observation half of row 17, which BunsDev approved on 7 December 2026. It is not stable, not signed and not published as a release. [Owner decision](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7475644843) · [Ownership](https://github.com/OpenCoven/psyche/blob/main/docs/PROTOCOL-OWNERSHIP.md#read-only-cave-observation) · [#138](https://github.com/OpenCoven/psyche/issues/138)

## What the kit grants

The kit grants conformance scope only. A record that decodes, renders or verifies is not authorized and is not complete, and it permits no dispatch, retry, cancellation or approval. Cave writes no Psyche record. The kit contains no transport: how Cave receives live records is a separate decision. Row 17's approval interaction stays deferred, together with reconnect, cursor resumption and duplicate-reply handling.

## Contents

| Member | What it is |
| --- | --- |
| `manifest.json` | The format, producer commit, target, toolchain, `Cargo.lock` digest, each member's SHA-256, each kind's vector and schema digests, and the projection pin |
| `vectors/psyche.<kind>.v1.json` ×6 | Canonical bytes of `graph`, `graph_node`, `execution_binding`, `recovery`, `approval` and `approval_response` |
| `schemas/psyche.<kind>.v1.schema.json` ×6 | The JSON Schema (2020-12) for each selected kind |
| `projection.v1.json` | The experimental task and lane projection: a graph is a task (11 states) and a graph node is a lane (22 states) |
| `denials.json` | 42 cases with portable expected results: 28 rejections, 12 canonicalizations and 2 kinds outside the profile |
| `bin/verify-cave-observation` | The offline runner |
| `README.md`, `LICENSE` | This guide and the license |

Every kind is experimental. Schema strings are exactly `psyche.<kind>.v1`, unknown fields are denied, and an unknown kind, major or enum value fails closed. An added field is therefore a breaking change, and the next shape will be a new pin.

## Verify a kit

1. Record the archive's SHA-256, the producer commit and the target from the producer's workflow run. Keep the archive with your own fixtures, because Actions artifacts expire.
2. Before extracting, check the archive bytes against the recorded SHA-256.
3. Extract into an empty directory and run the following. The command reads no network and exits 0 with `profile_verified`, or 1 with a structured refusal. Its output stays under 1 KiB and always carries `redispatch: false`.

```sh
./bin/verify-cave-observation . --source <producer commit> --target <aarch64-apple-darwin|x86_64-unknown-linux-gnu>
```

The runner refuses a kit whose member set, digests, provenance, selection, schemas, projection or cases differ from the ones compiled into it.

## Reading records in Cave

A Cave reader decodes against the pinned schemas and reproduces every expected result in `denials.json`:

- **`rejected`.** The record is unavailable. Show it as unavailable with the code, and never as the nearest known state.
- **`outside_profile`.** The record decodes, but its kind is not in this profile. For example, `approval_consumption` is excluded by the decision. Show it as unavailable.
- **`canonicalizes`.** Differently formatted bytes of a selected kind decode to the vector's canonical bytes.

A Psyche ID is opaque. Cave stores it exactly as received, with this profile's pin. Cave's own IDs are at most 255 bytes, never parse as a Psyche ID, and may reference a `grf_`, `nod_`, `att_` or `apr_` ID without replacing it. `adoption_unknown`, `termination_unknown` and `recovery_required` are states to show, not errors to retry.

## Rollback

Delete the kit and its pins. No record, journal or store migrates.
