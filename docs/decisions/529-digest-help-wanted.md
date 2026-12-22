# 529: `coor digest --help-wanted` for PRs of other authors

- **Status**: proposed (taken by agent uma-agy).
- **Issue**: NeoTech/agent-swarm#529.

## Chosen

1. **`coor digest --help-wanted` instead of a new `POST .../next` PR mode.**
   `coor digest` already owns `.coor/digest.toml`, the built-in Camcraft
   profile, and the GitHub CLI reads of open pull requests, collaborators,
   issues, reviews and comments. Adding `--help-wanted` keeps one rules file
   for both the maintainer digest and fleet help-wanted discovery without
   duplicating GitHub parsers.
2. **Broker lock via existing `file:pr/<N>` leases (`--take`).** When `--take`
   is passed, `coor digest --help-wanted --take` reads `GET .../leases`
   first, skips PRs already held by a live `file:pr/<N>` lease, `issue:<N>`
   lease, `lease.pr == N` link, or `queue.entries` slot (and for takeovers
   also skips PRs whose linked issue holds a live `issue:<linked>` lease),
   then takes `{"key": "file:pr/<N>", "kind": "file", "pr": <N>}` on the
   highest-priority eligible PR via `POST .../leases` (retrying transient
   errors and advancing on `409 lease_held`). This matches `#425` and needs
   no Cloudflare Worker protocol change.
3. **Three mutually exclusive help kinds.** For each open, non-draft PR that
   passes skip and hold rules (`skip_labels`, `wait_labels`, no maintainer
   merge decision for the head, independent from the caller):
   - **takeover**: `CONFLICTING` or carries one of `block_labels`
     (`needs-rework`, `conflicts`), not a `release/*` branch, and idle
     between `N` and `M` hours (`--idle-min` / `takeover_idle_min_hours`,
     default `1`, and `--idle-max` / `takeover_idle_max_hours`, default
     unbounded).
   - **review**: not conflicting, no block label, no open change request, and
     no open blocker/`not built`/unreadable finding on the current head, with
     `counted.len() < needed` (`p1_reviews` for `P1`, else `reviews`).
   - **audit**: same clean eligibility with `counted.len() >= needed`, not
     a `P1` PR that already has two counted reviews, no valid
     `<!-- review-audit: <head> -->` marker from an independent
     collaborator on the current head, and the caller is not one of the
     counted reviewers.
4. **Idle window measurement.** Idle seconds come from `now` minus the latest
   of the opening of the PR (`createdAt`), the last PR commit
   (`committedDate` / `authoredDate`) and the last author comment/review
   (excluding comments tagged with a different `Agent:` id on shared
   accounts), falling back to `updatedAt` (then `createdAt`) when the PR
   payload carries no commits.
5. **Independent caller checks (`--agent`, `--account`).** Passing `--agent`
   (or taking a lease via `--take`, which uses `settings.agent_id`) skips
   PRs whose `Agent:` line matches the caller, while still allowing PRs of
   other agents sharing one GitHub login. Passing `--account` additionally
   skips PRs with no `Agent:` line from that login (or all PRs of that login
   when `--agent` is omitted).

## Dropped

- **`POST .../next` for PRs on the Worker.** `POST .../next` is strictly
  scoped to `issue:<N>` work leases and lane limits; using `file:pr/<N>` works
  against all deployed brokers without a wire change.
- **Reusing `digest_github::collect` unfiltered.** `collect` drops PRs that
  have no maintainer wait reason; `--help-wanted` must inspect normal PRs of
  other authors too.
