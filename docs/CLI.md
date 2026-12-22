# Psyche command line

Two binaries ship from one crate: `psyche`, the operator-facing command, and
`psyched`, the daemon. Everything below describes what this build actually does.
Where a command cannot do something, it says so and this page says so — a
command that reports success it did not achieve is treated as a defect here, not
as a rough edge.

## `psyche` and `psyched`

`psyche start` and `psyched` are the same daemon. They parse arguments
separately and then call one shared run path, so they cannot come to mean
different things; their flag sets are asserted equal by a test. Prefer `psyched`
in a unit file, where the extra subcommand word buys nothing.

Both run in the foreground and shut down gracefully on **SIGTERM** or **SIGINT**:
intake stops, in-flight work drains, then the process exits 0. Handlers are
installed before the runtime starts, so a signal arriving during startup is
honoured rather than killing the process at its default disposition. There is no
forced-exit path — a caller wanting one terminates the process itself.

Neither binary daemonises, writes a pidfile, or guards against a second instance.
A concurrent-daemon guard belongs with the lease work in the runtime and is not
in this build.

## Subcommands

| Command | Does |
|---|---|
| `psyche start` | Runs the daemon in the foreground. Equivalent to `psyched`. |
| `psyche stop` | **Nothing.** There is no daemon IPC in this build. Exits 4. |
| `psyche status` | Reports that it could not observe a state, and why. |
| `psyche doctor` | Runs local, credential-free environment checks. |
| `psyche finite-inspect` | Reopens a pinned chain of [historical finite terms](FINITE-INTENT.md) from standard input. |
| `psyche rehearsal-inspect` | Compares [two sealed attempts](REHEARSAL.md#compare-two-saved-attempts) using owner-local evidence and exact references from standard input. |
| `psyche verification submit` | Registers the canonical request, independently observed Build context and operator-selected issuer policy. Prints a local verification ID. |
| `psyche verification supply ID` | Runs the pinned experimental verifier against the registered inputs and candidate evidence. Prints the resulting decision and original receipt digest. |
| `psyche verification show ID` | Reads the latest decision and original evidence digest from the local store in a fresh process. |
| `psyche verification list [--limit N] [--after ID]` | Lists saved verifications in the configured store with their native context and current decision. |
| `psyche verification history ID` | Shows the initial registration, ordered evidence observations, and the current summary with the retained original receipt digest. |

The verification commands print JSON. A successful registration or lookup exits 0. Supplying evidence exits 0 for a verified binding and 5 for an unknown, denied or quarantined result. The native outcome comes from the original Build context. `original_result` and `original_receipt_digest` identify the first authenticated receipt, including an ambiguous receipt. Each disposition leaves dispatch disabled. The five-minute walkthrough includes a signed conflict, a lost acknowledgment, restart and a native handler witness. [Run the operator demo](../profiles/operator-demo/README.md)

Give the next operator the path to the saved session's configuration. From a fresh shell with the `psyche` binary on PATH, list the saved requests, then use a returned `verification_id` to inspect its evidence history.

```sh
psyche --config "$config" verification list
psyche --config "$config" verification history "$id"
```

List returns an `entries` array in verification-ID order. Each entry identifies the request, native task and operation, and includes the native outcome, current decision and retained receipt digest. The default page size is 20. Use `--limit` from 1 to 100 and pass the returned `next_after` value to `--after` for the next page. A null cursor marks the end. Each command reads a single consistent snapshot. A missing database or an initialized store with no saved verifications returns an empty list.

History reports the initial `registration`, followed by `observations` in one-based sequence order and a final `summary`. In each observation, `verifier_code` records the verifier's decision and `code` records the effective decision after comparing it with any retained original. Use `missing_evidence` to identify missing inputs and `summary.original_receipt_digest` to identify the first authenticated receipt. An ambiguous native outcome can have an authenticated receipt and still require reconciliation. A missing verification ID or damaged selected history returns an error without a partial report.

List and history open the configured database read-only. They work with saved sessions from the original operator walkthrough. SQLite may use WAL coordination files when reading an existing database. Inspection leaves the logical store unchanged and cannot dispatch an action. Reports contain correlation metadata and digests. The raw receipt bytes, binding, signature, and trusted signer policy remain private.

Older Windows and POSIX packages can disagree about a receipt store written on another host. Verify the installed reader against a disposable copy before rollback. The compatibility rehearsal includes six checkpoints and a restoration command that preserves the newer store. [Receipt store compatibility](../conformance/receipt-store-compatibility/README.md)

`missing_evidence` lists the files the operator still needs to supply for the latest submission. On registration these are `receipt`, `binding` and `signature`. An empty receipt also counts as missing. A malformed binding or signature can be present and still fail verification.

`psyche stop` is listed as unimplemented rather than quietly returning 0 because
`psyche stop && deploy` would otherwise read "the old daemon is gone" when
nothing had been asked to stop.

`doctor` never reads a credential or touches the network, so it is usable on a
machine that has never been given a Telegram token. It does not contact the
Coven socket at this gate — it only reports the configured path.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | The command did what it was asked. |
| 1 | Unexpected. Deliberately unassigned, so it stays a signal. |
| 2 | Usage error — unknown flag, missing argument, bad subcommand. Emitted by clap. |
| 3 | Configuration is missing, unreadable, too large, or invalid. |
| 4 | A required daemon or historical record is unavailable. The two local inspection commands also return this code for invalid input or configuration. |
| 5 | A check ran to completion and failed. |

Both binaries use the same space, so a unit file does not have to know which one
it invoked.

`doctor` distinguishes 3 from 5 deliberately: **3 means your configuration file
is wrong; 5 means the file was fine and something it describes is not.** An
operator scripting `doctor` could not previously tell those apart.

## Configuration path resolution

In order, first match wins:

1. `--config <path>`
2. `$PSYCHE_CONFIG`
3. `./psyche.toml`

`--config` is accepted on either side of the subcommand: `psyche --config X
status` and `psyche status --config X` are the same command.

The default is relative to the working directory. A systemd system unit defaults
to `WorkingDirectory=/`, so a service without an explicit path resolves
`/psyche.toml` — set `PSYCHE_CONFIG` or pass `--config` there. The error names
the path that was actually tried.

There is no XDG or `/etc` lookup chain. That is deferred to the packaging work,
not rejected.

## Logging

Logs are JSON, one object per line, on **stderr** — never stdout, so a
`--json` document piped into a parser cannot be corrupted by a log line.

`PSYCHE_LOG` sets the filter, using `tracing-subscriber`'s `EnvFilter` syntax.
Unset means `info`. A filter that does not parse produces a one-line warning on
stderr and falls back to `info`, rather than silently behaving as though nothing
had been set.

One thing that warning cannot catch: a bare word is valid `EnvFilter` syntax for
a *target* filter. `PSYCHE_LOG=trce` — the obvious typo for `trace` — parses
successfully, enables a target named `trce`, and produces no output at all. If
logging goes silent after setting `PSYCHE_LOG`, check the spelling of the level.

## `psyche.status.v1`

`psyche status --json` writes one document to stdout:

    {"schema":"psyche.status.v1","observed":false,"state":null,"reason":"no-ipc"}

| Field | Type | Meaning |
|---|---|---|
| `schema` | string | Always `psyche.status.v1` in this build. |
| `observed` | bool | Whether a daemon was actually reached. |
| `state` | string or null | `running`, `draining`, or `stopped`. Non-null only when `observed` is true. |
| `reason` | string or null | Why nothing was observed. Non-null only when `observed` is false. |

**In this build `observed` is always `false` and `state` is always `null`.**
`status` runs in a different process from the daemon and there is no IPC, so it
cannot see a running `psyched` even when one is running. It does not guess:
reporting `stopped` here would be a false statement on exactly the hosts where
the answer matters.

`reason` is a closed vocabulary. `no-ipc` is the only value this build produces.
The daemon-IPC work is expected to add `socket-absent` (nothing is at the
configured path), `connect-refused` (the path exists but nothing is listening —
a stale socket) and `permission-denied` (a daemon may be running; this caller
cannot ask). Treat an unrecognised `reason` as "not observed" rather than as an
error.

The human rendering carries the same caveat and likewise names no state.

## `psyche.doctor.v1`

`psyche doctor --json` writes one document to stdout:

    {"schema":"psyche.doctor.v1",
     "checks":[{"name":"config","status":"ok","detail":"..."}],
     "failed":0}

| Field | Type | Meaning |
|---|---|---|
| `schema` | string | Always `psyche.doctor.v1` in this build. |
| `checks` | array | One entry per check, in a stable order. |
| `checks[].name` | string | Stable identifier: `config`, `data_dir`, `coven_socket_path`, `extensions`. |
| `checks[].status` | string | `ok`, `warn`, `fail`, `info`, or `skipped`. |
| `checks[].detail` | string | Operator-facing explanation. Not a stable format. |
| `failed` | number | How many checks have status `fail`. |

Statuses:

| Status | Meaning |
|---|---|
| `ok` | Checked, and in the state it needs to be. |
| `warn` | Checked, usable, worth knowing about. Does not fail the command. |
| `fail` | Checked, and wrong. Any one of these fails the command. |
| `info` | Not a check. Reported because it is useful in a bug report; cannot fail. |
| `skipped` | Not run, because something it needed was unavailable. |

The check list has the same four entries whatever happens, including when the
configuration does not load — a shorter list would read as though the missing
checks had passed. The same statuses appear in the non-JSON rendering, one
`name: status (detail)` line per check, using the same words.

`coven_socket_path` and `extensions` are `info`: neither contacts anything or
validates anything, so neither can fail.

### The checks

- **`config`** — whether the configuration loaded, and which schema it declares.
  On failure the detail names the path and the reason. `fail` here means the
  command exits 3.
- **`data_dir`** — prepares the directory with the same safety contract used by
  runtime startup, then writes and removes a probe file inside it. A missing
  directory is created owner-only on Unix and reported as `warn`; an existing
  Unix directory must have exactly mode `0700`, with no special permission
  bits. An insecure existing directory (including a writable mode-`0755`
  directory or mode `01700`) is left unchanged: `doctor`
  exits 5 and runtime startup also fails closed rather than auto-`chmod`ing
  operator data. `ok` means the directory already existed, passed those safety
  checks, and the probe write succeeded. On Windows, the platform's ACL and
  directory semantics apply; no Unix mode assertion is made.
- **`coven_socket_path`** — reports the configured path. Nothing is contacted at
  this gate.
- **`extensions`** — reports how many extension tables are present. Values are
  never printed: extension tables are untyped and a future one may hold a
  credential.

## Output discipline

- Logs go to stderr. `--json` documents go to stdout, one whole document.
- `doctor`'s report is its output and goes to stdout in full, including the
  reason a configuration failed to load.
- A configuration is never rendered with `{:?}`, and an extension value is never
  printed. Both are pinned by tests.

## Authenticated automation

`psyche automation host-count` negotiates the bounded digest profile. Coven launches the negotiated `adopt --packet FILE --live` process and signs its one-use challenge before fresh execution. For a pair profile the same process then asks for one signed admission per worker assignment, and `pair-host-count` advertises `workerAdmission`. File-only `adopt` can reopen an existing mapping. `lookup --packet FILE` reads the correlated host result and rechecks any retained receipt. `verify --receipt FILE` authenticates and retains the producer's terminal packet. Each command prints JSON. An indeterminate execution exits nonzero with its local ID. A worker terminated under a verified producer stop reports `worker_terminated` with its execution, role and assignment and exits with the same code. `pair-host-count` advertises the original two-lane profile, and `pair-host-count --profile ID` advertises another separately enrolled pair profile. For `coven.psyche.role-catalog.v1` and `coven.psyche.role-catalog.v2` the report also lists `supportedCatalogs`. An unknown or unenrolled profile reports `trust_unavailable`. [Configuration, responses and recovery](../profiles/authenticated-automation/README.md)

## Inspect a retained deterministic review

Run `psyche --config CONFIG automation review-inspect --packet PACKET --execution-id EXECUTION --proposal-digest sha256:HEX` with the original signed packet, an independently retained execution ID and the lower-case SHA-256 of the exact expected UTF-8 replacement bytes. Do not normalize newlines. This owner-local command uses the existing trust configuration and lookup path. It cannot launch, settle, grant access or create a receipt.

Read `psyche.automation.review-inspection.v1` as historical evidence. Exit 4 (`indeterminate`) may include a validated implementer assignment and proposal digest when only the first result is retained. Absence of these fields proves no absence of effects. Exit 0 can mean `result_available` (no verified receipt) or `verified` (original receipt ID present). Check `reviewOutcome` separately. The rule `nonempty_signed_text` can succeed for broken code. Exit 5 covers missing, conflicting or invalid evidence. Never treat the exit code alone as permission to retry, apply a change or report mission success. See the [repair controls and remaining profile decisions](../profiles/authenticated-automation/REPAIR.md).
