# Repository progress site plan

A contributor arriving from AGENTS.md should be able to answer three questions from one page. STATE.md supplies the verified handoff, the roadmap orders milestones, and the existing issue ledger supplies live owners and next actions. The page can be reviewed in Markdown before a generator or host is chosen. [Handoff](../STATE.md) · [Milestones](ROADMAP.md#progress-site-milestones) · [Live ledger](https://github.com/OpenCoven/psyche/issues/9#issuecomment-7277857173)

| Page section | Fields and authoritative source |
|---|---|
| What shipped? | Take the outcome and scope from STATE.md. Verify the PR’s squash SHA on main and link the owning issue’s acceptance receipt and main-push run. |
| What is qualified and awaiting action? | Read PR title, number, draft state and exact head from GitHub. Match the owning issue’s test receipt and check runs to that head. Take the pending decision and owner from #9. |
| What is blocked, and who owns the next step? | Read the dependency, owner and next test from #9. Link the owning thread for its decision and the roadmap for its milestone. |
| Snapshot header | Show the observed main SHA and UTC time of the last successful refresh. Link that revision and the source ledger comment. |

## Worked example for the preview

**Shipped — experimental native package qualification (#31).** Main contains squash `070f8c74`. Two unpublished package sets passed on five native hosts. The receipt identifies the candidate, twelve packages and offline replay command. The main-push receipt binds the delivered revision to the checks. [Squash](https://github.com/OpenCoven/psyche/commit/070f8c74357c1d78bfbcc59745034c1b48b028ec) · [Package receipt](https://github.com/OpenCoven/psyche/pull/31#issuecomment-7281733409) · [Main-push evidence](https://github.com/OpenCoven/psyche/issues/79#issuecomment-7282366681)

**Historical qualified snapshot — receipt reader compatibility (#88).** The Windows and Linux matrix and Cody’s replay cover head `a221c5e1`. At 05:37 UTC on 3 December 2026, main was `32814a62` and the PR had advanced to `13a61173`. At that observation the page would show the new head awaiting qualification. A subsequent refresh moves #88 to shipped after observing [the delivered squash](https://github.com/OpenCoven/psyche/commit/872b5259ae06c50936b1cb80df78c4a50c877443) and links the main-push result. [Candidate](https://github.com/OpenCoven/psyche/pull/88) · [Qualification](https://github.com/OpenCoven/psyche/issues/79#issuecomment-7284019439)

**Qualified example.** The #83 source and evidence-only child were qualified separately. The delivery receipt now identifies which tree reached main. For another candidate, the page must match checks and review to its current head. [Delivered control and evidence](https://github.com/OpenCoven/psyche/pull/83) · [Current queue](https://github.com/OpenCoven/psyche/issues/9#issuecomment-7277857173)

**Deferred by the owner (#80).** BunsDev chose to retain the current protected delivery process. The dedicated Psyche-only App is reserved for a future cutover. When activation resumes, BunsDev will choose the operator, durable host, token broker and pause window. The selected operator will test a live transfer, stale-grant withdrawal and competing-actor refusal. [Owner decision](https://github.com/OpenCoven/psyche/issues/80#issuecomment-7369700118)

## Refresh and failure behavior

Refresh inputs together for each generated snapshot. Display the evidence link beside each claim. If the head changes, show “awaiting qualification” until a receipt matches. If a source cannot be read, mark its section “unavailable” and date any retained observation. If main advances or the scheduled refresh is missed, label the previous snapshot “stale” and keep its original timestamp. An empty result is meaningful only after a successful read. Keep private cleanup paths and recovery archives outside the public inputs.

## Reproduce the local preview

From the repository root, fetch current main and capture the live queue with GitHub CLI read access. The build writes the preview to `site/dist/progress/index.html`. Keep its input outside the published site.

```sh
git fetch origin main
npm ci --prefix site
snapshot_dir=$(mktemp -d)
python3 -B site/progress.py "$snapshot_dir/progress.md"
PSYCHE_PROGRESS_SNAPSHOT="$snapshot_dir/progress.md" npm --prefix site run check
```

Run the renderer controls to verify that the reviewed head qualifies, a changed head loses that qualification, and unavailable inputs produce an explicit unknown state. Passing these checks leaves the existing preview available for inspection.

```sh
python3 -B -m unittest discover -s site -p test_progress.py -v
```
