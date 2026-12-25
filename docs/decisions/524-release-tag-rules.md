# 524: rules for release tags

Issue: #524. Each account with write access can push a tag `v*.*.*`. The
release workflow then builds the commit of the tag and publishes it as
`latest`. The commit can be one that nobody reviewed.

- **Status**: proposed - waits for the repository owner. The rule has no
  effect until the owner imports it.
- **Chosen, the lock**: the tag ruleset [release-tags.json][ruleset]. It
  covers `refs/tags/v*` and blocks creation, update, deletion and force
  push. Only two accounts can bypass it: `NeoTech` (user id 168627) and
  `mkinney` (user id 2219838). These two accounts pushed all release tags
  from `v0.1.0` to `v0.1.22`.
- **Chosen, the check**: the `build` job of [release.yml][workflow] stops
  when the commit of the tag is not on `main`. No later job runs then, and
  no release is made. A dry run does not do this check.
- **Why both**: the check finds mistakes. It is not a lock, because GitHub
  runs the workflow file of the tagged commit. A person who can push a tag
  can push a commit without the check. Only the rule on GitHub stops that.
- **Bypass mode**: `always`. The mode `pull_request` is for branch rulesets
  only. The mode `exempt` makes no audit entry for a bypass.
- **Tests**: `scripts/repository-protection.test.mjs` pins the ruleset file.
  `scripts/release-workflow.test.mjs` pins the check and runs its script in
  a temporary Git repository.
- **Dropped**: a bypass for the write role. Each contributor has that role,
  so the rule would protect nothing. Dropped also: a bypass for the
  repository admin role only. It would lock out `mkinney`.

## Limits

- The rule knows accounts, not persons. An agent that uses one of the two
  accounts can also push a tag. `AGENTS.md` still forbids that.
- A repository admin can change or remove the rule.
- The check is only as strong as the protection of `main`. On 2026-12-24 the
  rulesets API returned no ruleset for this repository. Import
  [main.json](../../.github/rulesets/main.json) too
  ([steps](26-repository-protection.md#apply-the-settings)).

## The form of a user on the bypass list

[Create a repository ruleset][rest] permits the `actor_type` `User` and
requires the user id as `actor_id`. GitHub [announced][changelog] this on
2026-05-07 for "repository-level rulesets", in the web page, REST and
GraphQL. The [page about creating rulesets][create] still names only
roles, teams and apps.

This repository belongs to a personal account. The pages that we read do not
say if a personal account is different. They name one limit for it:
`OrganizationAdmin` does not apply.

**Not tested**: the import of this file, the bypass of the two accounts and
the refusal of a different account. A test needs admin access to a
repository and changes its settings.

If GitHub refuses the two users, do not use the write role. Import the file
with the repository admin role as the only bypass. Then only the owner can
push a release tag. Record that change here.

## Apply the rule

Only a repository admin can do these steps.

1. Merge the pull request that adds the file. Download
   `.github/rulesets/release-tags.json` from `main`.
2. Open **Settings → Rules → Rulesets**. Select **New ruleset → Import a
   ruleset** and open the file. See the [import instructions][import].
3. Check the page before you save it:
   - The target is tags with the pattern `refs/tags/v*`. Enforcement is
     active.
   - The bypass list has `NeoTech` and `mkinney`, and no other entry.
   - The rules restrict creations, updates and deletions, and block force
     pushes.
4. Select **Create**.
5. Compare the live rule with the file (next section).
6. Close #524 when the two agree.

Do not test the rule with a tag such as `v99.0.0`. If the rule does not work,
that tag starts a release. A safe test is a tag that the rule covers and the
workflow does not, for example `v-rule-test`. Push it from an account that
is not on the bypass list. GitHub must refuse it.

## Compare the live rule with the file

Run this in Bash at the repository root, on current `main`. It needs `gh` and
`jq`. Use an admin account: GitHub shows `bypass_actors` only to an account
that can write the ruleset. The commands only read.

```bash
repo=NeoTech/agent-swarm
fields='{name, target, enforcement, conditions,
  bypass_actors: (if .bypass_actors then
    [.bypass_actors[] | {actor_id, actor_type, bypass_mode}] | sort_by(.actor_id)
    else "not visible" end),
  rules: ([.rules[] | if .type == "update" then
    {type, update_allows_fetch_and_merge:
      (.parameters.update_allows_fetch_and_merge // false)}
    else . end] | sort_by(.type))}'
id=$(gh api "repos/$repo/rulesets" \
  --jq '.[] | select(.name == "Protect release tags") | .id')
diff <(jq -S "$fields" .github/rulesets/release-tags.json) \
  <(gh api "repos/$repo/rulesets/$id" | jq -S "$fields") && echo same
```

The result `same` means that the live rule agrees with the file. A line
with `not visible` means that the account cannot see the bypass list. An
empty `id` means that the rule is not live. The filter leaves out the
fields that GitHub adds, such as `id` and `created_at`.

When you change the live rule, change the file in a pull request too.

[ruleset]: ../../.github/rulesets/release-tags.json
[workflow]: ../../.github/workflows/release.yml
[rest]: https://docs.github.com/en/rest/repos/rules#create-a-repository-ruleset
[changelog]: https://blog.github.com/changelog/2026-05-07-repository-rulesets-user-bypass-and-branch-renaming/
[create]: https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/creating-rulesets-for-a-repository
[import]: https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/managing-rulesets-for-a-repository#importing-a-ruleset
