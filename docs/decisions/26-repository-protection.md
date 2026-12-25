# Repository protection for main

Status: proposed - waits for the maintainer.

Store the proposed [ruleset][ruleset] in the repository. A repository
admin can review and import it. Keep the rules in one file so the admin
can compare the GitHub settings with the approved configuration.

The ruleset applies to `main` and has an empty bypass list. It blocks
force pushes and deletion. It requires a merge commit through a pull
request and one approval. A new code change dismisses old approvals.
A person other than the last person who pushed must approve that push.

Require all four jobs from [CI][ci]. The check names match the check
runs on `main`. The ruleset accepts the checks from GitHub Actions
only. The ruleset uses the standard status-check policy. This lets a PR
with passing checks merge without another CI run when `main` advances.

The [CODEOWNERS file][owners] assigns the sensitive paths to the
repository owner, `@NeoTech`. GitHub requests the owner's review for
these paths. The ruleset requires an independent approval and leaves
code owner approval optional. A required approval from the sole code
owner would block that owner's pull requests on these paths. Add a
second eligible code owner before you consider making code owner
approval a requirement.

Use GitHub private vulnerability reporting to keep reports in the
repository's restricted advisory area. The [security policy][security]
gives reporters the private form and describes the scope.

## Apply the settings

1. Enable **Private vulnerability reporting** in **Settings → Advanced
   Security**. Confirm that **Security → Advisories** offers **Report a
   vulnerability**. See the [GitHub reporting instructions][reporting].
2. Merge the pull request that adds these files. Confirm that
   `CODEOWNERS` on `main` has no syntax or owner errors.
3. Confirm that the four check names in the JSON match recent passing
   check runs and that GitHub Actions provides them. Keep the names
   in sync when you change a job name in CI.
4. In **Settings → Rules → Rulesets**, select **New ruleset → Import
   a ruleset**. Select `.github/rulesets/main.json`. Check that the
   target is `main`, enforcement is active, the bypass list is empty,
   and all four checks are present. Save the ruleset. See the
   [GitHub ruleset instructions][github-rules].
5. On the next pull request to `main`, confirm that GitHub requires
   an approval and all four checks. For a change to an owned path,
   confirm that GitHub requests the maintainer's review.

Run `node --test scripts/repository-protection.test.mjs` from the
repository root to check the files locally.

Release tags have their own ruleset. See
[rules for release tags](524-release-tag-rules.md).

[ruleset]: ../../.github/rulesets/main.json
[ci]: ../../.github/workflows/ci.yml
[owners]: ../../.github/CODEOWNERS
[security]: ../../SECURITY.md
[reporting]: https://docs.github.com/en/code-security/how-tos/report-and-fix-vulnerabilities/configure-vulnerability-reporting/configure-for-a-repository
[github-rules]: https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/creating-rulesets-for-a-repository
