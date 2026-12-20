# 534: a default priority for an issue with no priority label

Issue: #534. The agent took each choice below alone. The maintainer can
overrule each entry.

## 534.1 One optional key of the Pick order file

- **Status**: proposed.
- **Chosen**: the key `default_priority` of the Pick order file. Its value
  is `"last"` or a label of `priorities`. `"last"` ranks an issue with no
  priority label after each priority label. A label ranks the issue as
  that label. Any other value (also an empty text) refuses the file with
  exit code 2. Without the key, the Pick does not change: such an issue is
  not given, with the note as before. The built-in file does not set the
  key; its comment shows it.
- **Why**: the issue names both forms. A small repository with no priority
  labels sets `"last"`; a repository that wants unlabelled work to compete
  with one level sets that label. A key in the file, not a command line
  option, keeps the Pick order as data (#9).
- **Dropped**: a `--default-priority` option (each agent would have to
  give the same option); a free label that is not in `priorities` (it has
  no rank).

## 534.2 The note and the dry run

- **Status**: proposed.
- **Chosen**: when one or more issues get the default, one note on stderr
  says `<n> free issue(s) have no priority label and got the default
  priority '<value>'`. The dry run shows `<value>` as the `priority` of
  such an issue (`"last"` or the label).
- **Why**: the issue asks for the count. The value tells a reader why the
  issue is at that place.

## 534.3 The lane order does not change

- **Status**: proposed.
- **Chosen**: the default is a priority rank only. The other order keys of
  a lane still apply in their order. In the built-in `enhancement` lane,
  `user_filed` comes before `priority`, so an issue that a user filed with
  no priority label comes before an issue that an agent filed with a
  priority label. A skip label (`P?`, `claimed`, ...) still removes the
  issue.
- **Why**: the lane order is the process of the repository. A repository
  that wants a different order edits its `order` lists.
