# 83: Install the join skill in the project folder

Status: proposed - waits for the maintainer.

## Choice

Use `.claude/skills/coor/SKILL.md` in the current folder for `coor join`.
Use the same default folder and installer as `coor skill install`.
The `--home` option selects the settings folder only.
Keep the existing file and symbolic link checks. A different skill file
still needs `--force`.

This replaces the user-level skill choice in decision
[75-join-onboarding.md](75-join-onboarding.md).

## Reason

A project skill applies to the project that uses the broker. A skill in
the user home folder can direct agents in unrelated projects to use it.
The two install commands must have the same default folder.

## Dropped options

- Keep the user-level default: it affects unrelated projects.
- Add a prompt or a user-level flag: issue #83 permits the existing
  project default. A second destination is not needed for this fix.
- Remove an old user-level skill: that file can contain user changes.
  The install guide gives the path so the user can remove it.

## Checks

The onboarding test runs in a child process with a temporary current
folder and a separate temporary user home. It checks the project skill
contents. It checks that neither the user home nor the selected settings
folder contains the skill. Sign-in and doctor use local test functions.
