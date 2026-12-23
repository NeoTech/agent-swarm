# 598: a failed read of the last commit gives a note

Issue: NeoTech/agent-swarm#598.

## Chosen

- The fallback to `updatedAt` stays, and one `note:` line names each PR
  whose commits gave no time. A read that succeeds but has no date gives the
  same note: the effect on the list is the same.
- With `--json`, `--jq` and `--take`, the notes go to stderr. Before, these
  forms dropped each note, so an agent that uses them did not see the hidden
  takeover. `docs/agent-reference.md` says that diagnostics go to stderr.
- A failed write to stderr is ignored. With a closed stderr, `eprintln!`
  panicked, and the run gave no answer (review of PR 611). The line about a
  lease that was not released uses the same write.
- The read of the times moved from `digest_help.rs` to `digest_github.rs`
  (`read_last_commits`), because `digest_help.rs` was at the 400-line limit.

## Dropped

- A `notes` field in the JSON object: a new field of the output that the
  issue does not ask for. It can come later without a break.
- A PR in the list with an unknown idle time: the takeover rule needs the
  idle time, and a wrong takeover disturbs an author who works.
- A second try of the read: the note is necessary also after a second
  failure, and the next run reads again.
