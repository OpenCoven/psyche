# Branch and worktree lifecycle

Psyche follows Coven’s bounded allocation and owner-released retirement model. The budgets are 15 linked worktrees, 32 local topic branches, 48 origin topic branches, and zero tracking refs in unconfigured namespaces. The worktree budget includes detached, locked and missing registrations. Branch budgets exclude `main` and the symbolic `origin/HEAD`. Configured non-origin remotes have their own namespaces.

## Ownership and handoff

Each active lane has one accountable owner and one owning issue. The owner records the branch, exact tip, PR and dependency links, next verification step, and any evidence that lives outside Git. Keep local paths and recovery manifests in the private handoff. Use the owning issue for a sanitized record that another maintainer can check.

The current owner may release the lane at an exact SHA or transfer it to a named successor who accepts the handoff. If the owner cannot be reached, the repository maintainer must resolve ownership from the recorded claim and dependencies before authorizing any cleanup. Silence, age, and a squash merge alone leave the lane retained. An ownership transfer identifies the exact tips and checkout, the status of outstanding edits and processes, the evidence location, and the next action. Retirement also requires explicit authorization to remove the specified refs or checkout.

When multiple lanes contain related work, check each exact tip against delivered main, active PR heads and bases, and dependent consumers. Use patch comparison to locate duplicates and preserve differences until their owner explains them. An exact merged PR and its integration commit establish squash delivery. Keep one canonical lane for each intended change and link superseded records to the evidence that replaced them.

## Start, allocate and publish

1. Run `python3 -IB scripts/task-worktree.py inventory` at session start and after delivery. Add `--live` for current origin heads and paginated GitHub PR evidence. Add `--json` to retain a snapshot with exact refs and registered paths. The live inventory and retirement need GitHub CLI access to the repository. The strict live capacity check uses Git’s live origin head listing.
2. Before allocating, run `git fetch --prune origin` and `./scripts/agent-check hygiene --live`. Review existing lanes and use an existing owned worktree where possible. Inspect open PRs, ownership and the issue before allocation.
3. Allocate through `python3 -IB scripts/task-worktree.py create --issue 108 --branch chore/108-example --path /absolute/path/psyche-108-example`. It checks projected counts before creating a lane at the verified origin main. Record the lane on the owning issue.
4. Publish from that worktree with `python3 -IB scripts/task-worktree.py publish --issue 108`. New origin branches must fit capacity. If work needs one over-capacity publication, supply `--capacity-reason` with the reason on the open owning issue. The helper records the exact source, observed count and projected count there before it attempts that one push. Record the outcome on the issue. Existing branches can be updated above capacity when the update is a fast-forward, using the observed origin SHA as a lease. The allocator and publisher share a lock in the common Git directory. Inspect the lock’s `owner.json` and confirm the recorded process has exited before recovering a leftover lock.

The strict hygiene command exits nonzero on excess. Fast and full checks surface local pressure while allowing existing work to reach delivery. Required Contributor qualification exercises the strict gate and lifecycle against disposable repositories, including over-capacity cases. Shared developer checkouts retain their own capacity decisions. Raw Git and independent clones can bypass the shared lock, so coordinate across sessions before changing the same lane.

## Retire a released lane

1. Refresh origin, inspect the live inventory, and identify the exact tip. `delivery_candidates` lists exact merged origin tips with merge ancestry in main and no open PR reference. The 30-day inventory signal is based on locally available commit dates. It helps route old work to its owner. Recent changes, branch-name reuse and different fork repositories are checked by identity.
2. Record the worktree, tip, issue, delivery proof and owner release on the owning issue. Check pending handoffs, dependent PRs, claims, running processes and build logs. Inspect the full worktree status, including ignored and untracked files. Move required evidence out of the worktree and stop only your own processes. Retain ambiguous ownership and any checkout still in use.
3. Use the retirement command to preview one exact candidate. Supply the full SHA and a recovery directory outside every registered worktree. Add `--apply` after reviewing the preview. The helper verifies the bundle by restoring the exact tip into an independent repository. It writes the branch, bundle ref, SHA, issue and delivery proof to `manifest.json`. It repeats the checks before removal.
4. Record the successful retirement and recovery path on the issue. Refresh origin with `git fetch --prune origin` and rerun `./scripts/agent-check hygiene --live`. Report any remaining pressure, with the owner and next action for each retained group.

```sh
python3 -IB scripts/task-worktree.py retire --branch fix/42-example \
  --worktree /absolute/path/psyche-42 --expect "$topic_tip" \
  --release-issue 42 --archive /absolute/path/psyche-recovery

python3 -IB scripts/task-worktree.py retire --branch fix/42-example \
  --remote --expect "$origin_tip" --release-issue 42 \
  --archive /absolute/path/psyche-recovery
```

Pass `--worktree` without `--branch` for a released detached checkout whose commit is already in main. Pass `--branch` alone for a released local branch with no checkout. A local squash-merged branch requires an exact same-repository merged PR and an integration commit contained in live main. Origin retirement requires that proof even when the tip itself is an ancestor of main. The origin branch must also be unprotected and absent from open PR heads and bases. Remote deletion uses an expected-SHA lease. Keep your ownership decision current because PR state and Git ref updates have no shared transaction.

Retirement stops on dirty, ignored, locked, missing, nested or currently selected worktrees. It also refuses worktree-specific refs under `refs/worktree/`, `refs/bisect/`, and `refs/rewritten/`. Preserve the refs and their target objects and resolve their ownership before retrying. It also stops if a reflog being removed holds commits outside the bundled tip, main and named local recovery refs. For explicitly abandoned local work, record the owner’s abandonment on the issue and add `--abandoned` to the retirement command. The same checkout checks and recovery verification apply. An old or closed GitHub branch still requires an exact merged PR for automated origin deletion. A Git bundle preserves the named tip and history. Any extra checkout files, runtime data and issue evidence require their own preservation. For missing registrations, use `git worktree prune --dry-run --verbose` to inspect. Reconcile the exact missing path with its owner and storage before running Git’s registration prune. For stray tracking refs, resolve the owner and either configure the correct remote or preview `python3 -IB scripts/task-worktree.py retire-tracking --ref refs/remotes/review/42 --expect "$review_tip" --release-issue 42 --archive /absolute/path/psyche-recovery`. Add `--apply` for an approved direct ref. Inspect symbolic refs individually and use exact no-dereference removal after recording their target and recovery needs. Use `git fetch origin refs/pull/<number>/head` for ephemeral review objects to avoid stray namespaces.

To restore, fetch the `bundle_ref` from the manifest into a new local branch. The restoration works after a squash because the bundle contains the original commit history.

```sh
git fetch --no-tags /absolute/path/to/tip.bundle "$bundle_ref:refs/heads/restored/42"
git rev-parse refs/heads/restored/42
```
