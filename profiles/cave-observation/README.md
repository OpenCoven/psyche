# Experimental Cave observation profile

This directory produces the offline kit that Coven Cave pins to decode and render Psyche orchestration state read-only. The format is `psyche.experimental.cave-observation.v1`. It carries the observation half of row 17, approved on 7 December 2026, and is owned by [#138](https://github.com/OpenCoven/psyche/issues/138). It is not stable, not signed and not published as a release. [Consumer guide](CONSUMER.md) · [Owner decision](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7475644843) · [Ownership](../../docs/PROTOCOL-OWNERSHIP.md#read-only-cave-observation)

It is separate from the [first Build profile kit](../first-build-profile/README.md). That kit's runner, selection and members are unchanged.

## Selection

| Kind | Role for Cave |
| --- | --- |
| `graph` | A task, through the [task and lane projection](../task-lane-projection/README.md) |
| `graph_node` | A lane |
| `execution_binding` | An attempt |
| `recovery` | A recovery record |
| `approval` | An approval request |
| `approval_response` | Whether and how a request was answered |

Every kind is experimental. `approval_consumption` is excluded by the decision. The runner reports it, and every other registered kind outside the selection, as `outside_profile`. The profile adds no kind, prefix, field, state or transport.

## Produce and qualify

From a clean checkout at the commit to package, on the native host for the target:

```sh
python3 profiles/cave-observation/kit.py build --source "$(git rev-parse HEAD)" --target <triple> --archive /abs/path/cave-observation-<triple>.tar.gz
```

The supported targets are `aarch64-apple-darwin` and `x86_64-unknown-linux-gnu`.

The builder follows the first Build kit's reproducible-build rules:

- It requires the pinned Rust toolchain.
- It drops compiler, wrapper, flag and linker overrides from the environment, and refuses any ambient `.cargo/config`.
- It remaps build paths.
- It refuses a dirty checkout or a stale `denials.json`.

It then runs `smoke`. Smoke authenticates the archive digest before reading a member, extracts the archive into a fresh directory, and runs the runner with networking denied. It runs it against the intact kit and seven fail-closed controls:

- a tampered vector;
- a tampered schema;
- an older format major;
- a newer format major;
- an extra member;
- a missing member;
- a different producer commit.

Finally it re-verifies the intact kit. The workflow `.github/workflows/cave-observation-profile.yml` runs this on both targets and retains each archive. The producer commit is the pull request head the workflow built. Psyche squash-merges, so that commit stays reachable through `refs/pull/<n>/head`.

Regenerate the cases after changing a vector or the selection with `python3 -I profiles/cave-observation/make_denials.py`. `cargo test --locked -p psyche-test-support --test cave_observation_profile` checks every case against the Rust decoder. It also runs the runner against:

- tampered, missing and extra members;
- linked members;
- a widened or narrowed selection;
- changed schemas and projection;
- repinned and foreign vectors;
- other profile majors;
- weakened cases.

## Rollback

Delete the kit and its pins. No record, journal or store migrates. Reverting this directory, its workflow, the runner and its test removes the producer.
