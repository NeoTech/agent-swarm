# 548: a ruleset of GitHub keeps a branch from the prune

Status: taken by an agent for issue #548. Not an owner decision.

## Chosen

1. **`Ref.rules` of the GraphQL API.** It gives the rules of the active
   rulesets of the repository and of its organization that apply to the
   branch. The two queries of `coor repo prune` ask for its count. Thus the
   list and the second read before a delete see a ruleset with no more calls.
2. **Each rule keeps the branch.** A ruleset can permit a delete, for example
   when it blocks only a force push. It still says that the owner cares for
   the branch, as a branch protection rule does. A ruleset for all branches
   of a fork thus keeps all of them.
3. **No count is an error.** Then the command cannot know if a ruleset covers
   the branch, and it deletes nothing.
4. **An own reason in the output**, `in an active ruleset on GitHub`, so that
   the user looks in the correct place of the settings.

## Dropped

- The REST endpoint `GET /repos/{owner}/{repo}/rules/branches/{branch}`: it
  needs one more call for each branch, and a name with `/` or `%` must be
  encoded.
- To keep a branch only when a rule blocks the delete: GitHub refuses that
  delete itself, so the case of the issue would stay open.
- A ruleset that is disabled or in evaluate mode: GitHub does not enforce it,
  and it does not keep a branch.
