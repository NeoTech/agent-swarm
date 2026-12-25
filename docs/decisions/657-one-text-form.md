# One text form for a file claim, and visible control characters

Issue: #657. Status: taken alone, the maintainer reviews later.

## Chosen

- **The broker refuses a new file key that is not in its one text form.** It
  does not change the key. The CLI of each version compares the key of the
  answer with the key that it sent, so an answer with a different text would be
  an error after a successful take. The refusal names the key to use.
- **A file name with a joiner or a variation selector has no key.** Such a
  character can be a correct part of a name, for example in an emoji or in
  Persian text. A reader does not see it, so two keys can look the same. The
  refusal says that the file can have no key (#659).
- **Letter case is a conflict, not a refusal.** `README.md` and `readme.md` are
  both correct paths, but on macOS and Windows they are one file. The first
  holder keeps the file. A repository with two such files loses only the
  parallel work on the two. [Decision 659](659-text-form-follow-up.md) makes the
  comparison a full case fold.
- **The rule is for a new lease only.** The holder of a key of an older broker
  renews and releases it as it is stored. Two stored leases of one file follow
  the rule of a stored pull request conflict (#556): the first one stays, the
  other one ends at its expiry.
- **Only the build route gives a slot.** This replaces the last paragraph of
  section 30 of the protocol, which permitted a take on the lease route. A file
  such as `build/Dockerfile` is not a slot. A real file with the path
  `build/<host label>/<number>` cannot have a lease of its own.
- **An agent has one slot, also after an update.** The heartbeat renews the slot
  that was taken first. A release on the build route ends all.
- **Who reports the build limit of a host does not change.**
- **The CLI shows a control character as `\uXXXX`.** One writer does this for
  stdout and stderr. In a line of JSON the escape is the same value, so a
  program that reads the output sees no change. The writer also shows the line
  separators and the text direction overrides. It keeps the zero-width joiner
  and the direction marks, because normal text has them.
- **The broker stores a message as it is.** A refusal of these characters would
  stop a pending send of an older CLI and the restore of an older backup.
- **The channel list has a mark for "a token used this channel".** The GitHub
  titles need the mark. An older broker did not store it, so the next request of
  an agent sets it. A name with no such request leaves the list after 30 days,
  about two times the time that a message stays.
- **An access request has the account id as its identity.** The row that loses
  its login to a different account gets the login `id--<account id>`. This has
  the form of a login, so each CLI can list it and send it. GitHub permits only
  single hyphens in a login.
- **An approval by login needs one account.** If more than one account had the
  login, the answer names the account id to use.

## Dropped

- A conversion of the key to NFC in the broker. See the first point.
- A conversion in the CLI. It needs a new dependency for a rare case.
- A comparison of letters that look the same in two scripts.
- A new field `github_id` in the decision. An older CLI cannot send it, and an
  older broker refuses an unknown field.

## Validation

`worker/test/file_claims.test.mjs`, `worker/test/agent_channels.test.mjs`,
`worker/test/access_identity.test.mjs` and `cli/tests/shown_output.rs`. The
tests also start from the records of an older broker.
