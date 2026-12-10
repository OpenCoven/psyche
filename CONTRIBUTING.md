# Contributing to Psyche

Psyche is a protocol and durable-state repository. Contributions are welcome, but compatibility and failure behavior matter as much as the happy path.

## Branch and worktree lifecycle

Run the [worktree inventory and capacity check](docs/WORKTREE-LIFECYCLE.md) before allocating a new lane. Use the task helper to allocate, publish and retire it. Record release and recovery evidence on the owning issue.

## Before starting

1. Read `README.md`, `AGENTS.md`, and `docs/ROADMAP.md`.
2. Find the issue that owns the outcome, or use the issue chooser for an ordinary defect or change request. Define the acceptance criteria, dependencies, non-goals and evidence required. [Issue chooser](https://github.com/OpenCoven/psyche/issues/new/choose)
3. For cross-repository work, read `docs/PROTOCOL-OWNERSHIP.md`.
4. Classify the change using the risk classes in `AGENTS.md`.

Do not begin an R3/R4 contract change from an unreviewed implementation assumption.

## Setup

```sh
git clone https://github.com/OpenCoven/psyche.git
cd psyche
./scripts/agent-bootstrap
./scripts/agent-check fast
```

Run both helpers in Bash. The first bootstrap needs a network connection to fill the Cargo cache. On a warm cache use `PSYCHE_BOOTSTRAP_OFFLINE=1 ./scripts/agent-bootstrap`. The pinned Rust version is declared in `rust-toolchain.toml`. Use the locked Cargo dependency graph.

## Development loop

Keep each pull request focused on one contract or capability boundary.

```sh
./scripts/agent-check fast
# make a bounded change
./scripts/agent-check fast
# run the directly affected conformance/migration/fault tests
./scripts/agent-check full
```

Fast and full accept pre-existing staged, unstaged and untracked edits and verify that checks preserve the Git-visible contents. Run one verification at a time and save concurrent edits until it finishes.

Add behavior-level tests before changing canonical records, transitions, persistence, dispatch, or recovery.

## Pull request contract

A pull request should include:

- the owning issue;
- objective and non-goals;
- current behavior and invariant;
- risk class;
- public records, schemas, migrations, or consumers affected;
- exact commands and results;
- negative, crash, restart, ambiguity, and downgrade coverage where relevant;
- generated artifacts and generator command;
- migration and rollback;
- security/privacy impact;
- remaining proof gaps;
- exact final head SHA.

A merged source diff is not enough to close a runtime or compatibility outcome. Link retained evidence.

## Compatibility

Do not:

- change a stable record or ID without versioning;
- accept unknown versions/enums by guessing;
- silently widen capabilities;
- reuse process/UI/provider identifiers as protocol IDs;
- remove compatibility reads before migration evidence exists;
- convert ambiguous or indeterminate effects into success;
- modify golden bytes without an explicit compatibility decision.

Cross-repository changes must identify producers, consumers, release order, immutable canary pins, and rollback.

## Generated files

Use canonical generators. Never hand-edit generated schemas, fixtures, packed artifacts, or evidence summaries to make a check pass.

After generation:

```sh
git diff --check
git status --short
```

Review every generated change.

## Security and protected data

Send suspected vulnerabilities to the Psyche maintainers through GitHub’s private reporting form. If the form is unavailable, use the OpenCoven/coven private advisory intake and identify OpenCoven/psyche as affected. [Report privately](https://github.com/OpenCoven/psyche/security/advisories/new) · [Security policy and fallback](SECURITY.md#reporting-a-vulnerability)

Public issues, PRs, fixtures, and evidence must not contain secrets, credentials, private keys, raw prompts, unrestricted terminal output, private repository contents, full environment dumps, infrastructure details, or unnecessary personal paths.

## Review

R2–R4 changes require review from the owner of each affected path before merge. In the ownership file, the last matching rule identifies the reviewer. [CODEOWNERS](.github/CODEOWNERS)

Resolve every current review finding and rerun required checks on the exact final head.

Keep changes reversible until compatibility and runtime evidence is complete.

### Qualify the head for delivery

For a protected change, record the source as a candidate in the current G2 scope evidence and let the ordinary PR CI qualify that exact head. A successful candidate run supplies the source SHA and immutable run URL for a follow-up commit that changes only the scope evidence to `passed`. Push the evidence-only commit to the same PR and wait for the checks on its new head. For a change covered by the manifest’s permitted paths, file modes and operations, retain the existing passed record. CI verifies whether the new tree can inherit it. [Scope manifest](scripts/g2-attestation-scope.json) · [Scope evidence](docs/G2-SCOPE-EVIDENCE.md)

The separate `Delivery readiness` commit status evaluates completed `CI` runs for ordinary pull requests and pushes to `main`. A candidate can pass qualification CI while delivery readiness fails. To deliver it, finish the evidence-only transition above. A failed CI run or invalid evidence also fails delivery readiness. Follow the status’s target URL and repair the first failed condition. After a head or base update, inspect the current proposal again. If the status is absent, confirm that the default branch contains the publisher and that CI finished for the exact head and event. These read-only commands show GitHub’s check runs and commit statuses separately. Replace `HEAD_SHA` with the full recorded SHA.

```sh
gh api --paginate repos/OpenCoven/psyche/commits/HEAD_SHA/check-runs --jq '.check_runs[] | [.name, .status, .conclusion]'
gh api --paginate repos/OpenCoven/psyche/commits/HEAD_SHA/statuses --jq '.[] | [.context, .state, .target_url]'
```

GitHub requires the ten qualification checks (Rust and contributor commands on all three platforms, dependency audit, secret guard, and npm distribution on Node 20 and 22) plus the separate delivery-readiness status. The main ruleset requires an up-to-date PR, permits squash only, and has no administrator bypass. While BunsDev is the sole eligible CODEOWNER, GitHub requires zero formal approvals. Record affected-owner review for R2–R4 changes on the PR. Changes to workflows and status-writing permissions also require that review. [Observed blocked and eligible revisions](https://github.com/OpenCoven/psyche/pull/67) · [Owner decision](https://github.com/OpenCoven/psyche/issues/25#issuecomment-7159416225)

### Hold the delivery lane

The current delivery convention gives one PR the `g2-delivery-lane` label. Check the live queue before preparing a protected delivery. BunsDev selected immediate exclusion at merge time. A label is a request to the controller. A transfer takes effect when the controller commits the new owner under its lock. [Owner decision](https://github.com/OpenCoven/psyche/issues/80#issuecomment-7277883137)

The proposed controller runs from reviewed, pinned code on one service-owned POSIX host. An operator authorizes each transfer and each exact-head squash after affected-owner review. Use one local durable state directory and one dedicated GitHub App credential accessible only to that controller. Keep directories private, protect the backup, fence a failed host before restoring, and prevent concurrent service replicas. The App needs repository contents write, pull requests read, commit statuses write, Actions read and administration read. Repository administration stays with BunsDev. CI runs the status and controller tests with read-only permissions.

Before activation, pause delivery. Record the App ID, App bot user ID and installation scope, audit prior statuses, install the reviewed source and set `PSYCHE_DELIVERY_DIRECTORY`, `PSYCHE_DELIVERY_APP_ID` and `PSYCHE_LANE_STATUS_CREATOR_ID` in the service. Supply `GH_TOKEN` through its installation-token broker. `scripts/delivery-broker.sh` mints a token limited to this repository, refuses any other scope or permission set, runs one controller command and revokes the token on exit. It also reads `PSYCHE_DELIVERY_KEY`, `PSYCHE_DELIVERY_SOURCE` and `PSYCHE_DELIVERY_INSTALLATION_ID`. Under a separately approved settings change, add a branch update restriction allowing only that App through pull requests, and add the App-bound `Delivery lane` context to the existing strict, bypass-free G2 ruleset. Exercise the resulting restriction with a second authorized test actor and inspect both rulesets before resuming delivery. Provisioning and live enforcement are tracked on #80.

Run `python3 scripts/delivery_controller.py init` once against the provisioned empty state. Use `release` to seed blocking statuses and inspect all open heads. After applying the intended label, run `transfer --number NUMBER --head SHA`. Perform the qualification and protected-owner review below. Use `merge --number NUMBER --head SHA` for the authorized squash. An explicit GitHub refusal of the exact-head merge is recorded in the controller database and the holder can release or transfer. A pending merge freezes transfers. Run `recover` to inspect GitHub and release the lane after the delivered parent, tree, CI, three G2 relationship steps, contributor checks and readiness pass. If a write is indeterminate, retain the journals, stop other issuers and reconcile the original operation. Reinitializing or restoring an earlier journal can invalidate exclusion.

For an orderly rollback, pause new work and retain the journals. With the sole controller still provisioned, reconcile any pending merge and withdraw its grants using `recover` and `release` as applicable. Stop the service and broker, revoke installation tokens and prevent new issuance. If emergency revocation comes first, BunsDev must use independent read-only access to inspect the exact PR, main parent and tree, push runs, and status history against the retained journals. Keep delivery frozen while any request is indeterminate. A closed unmerged PR alone does not settle an in-flight write. Once all outcomes are established and the former issuer is fenced, BunsDev can remove the separate update restriction and App-bound context under a supervised change, verify the original eleven strict contexts and resume the label convention.

### Deliver the qualified head

Before controller activation, the authorized maintainer uses GitHub’s **Squash and merge**. After activation, the controller submits the exact-head squash. The G2 push verifier requires the previous tip of `main` to be the delivered commit’s only parent and the delivered tree to match the reviewed PR head.

1. Read the PR’s `head.sha`, `base.sha`, and proposed `merge_commit_sha` from `gh api repos/OpenCoven/psyche/pulls/NUMBER`. Record the full SHAs. Confirm the base equals the current `main` tip and that required check runs and commit statuses passed on the recorded head.
2. Fetch the head and proposed merge with `git fetch origin refs/pull/NUMBER/head refs/pull/NUMBER/merge`. Use `git show -s --format='%P %T' SHA` to confirm the proposed merge’s parents are the recorded base and head in that order, and its tree equals the head’s tree. Refresh the PR and `main` immediately before merging. If either SHA changed or the trees differ, qualify the updated proposal first.
3. Before activation, the authorized maintainer can squash-merge the tested head with `gh api --method PUT repos/OpenCoven/psyche/pulls/NUMBER/merge -f merge_method=squash -f sha=HEAD_SHA`, substituting the PR number and recorded head. Fetch the returned commit and inspect its parents and tree with the same Git command. Confirm its sole parent is the recorded base and its tree equals the tested head’s tree. Follow the push CI for that delivered SHA and confirm the G2 evidence step passes on Linux, macOS, and Windows.
