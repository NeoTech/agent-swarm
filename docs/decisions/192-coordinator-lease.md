# The coordinator lease `coordinator:<base>` gives the coordinator powers

Status: proposed - waits for the maintainer. Issues: #192 and #189. The
design is the decision of the maintainer in #156 ("no coordinator role, the
workers choose").

## Chosen

- **A new lease key family.** `coordinator:<base>` with the new lease kind
  `coordinator`. `<base>` has the form of the queue field `base`. The key
  has no modules, no `pr` and no hard limit. Each token that can take a
  lease (`worker` and up) can take it. The lease table gives it to one
  agent at a time, the heartbeat keeps it, and it expires when the heartbeat
  stops. Failover is the normal lease expiry: no new clock and no election
  code.
- **The merge hold (#189).** The holder of `coordinator:<base>` can set and
  clear the manual merge hold. The hold request has an optional `base`
  (default `main`) that names the lease. The queue route now admits the hold
  with the `lease` permission. The desk then checks the lease (or the role)
  in the same transaction as the write: an expired lease cannot set a hold.
  Without the lease the answer is HTTP 403 `forbidden`.
- **The hold stays one hold for the channel.** It holds the merges of each
  base, as before. `base` only selects the lease that gives the right.
- **A hold outlives its setter.** When the lease is released or expires,
  the hold stays. The next holder or an admin clears it. A hold that ends by
  itself when a coordinator stops could let a merge pass during a cut.
- **Typed commands.** The holder of a live coordinator lease of any base can
  send `kind: "command"` messages, as a `coordinator` token can. A command
  names no base.
- **Admin only, not changed.** The forced release of the lease of a
  different agent, the `fix-hold` priority and the queue limits stay with
  the admin. The lease gives no forced release. An admin takes the lease
  away with a forced release and can always set or clear the hold.
- **Audit.** Each hold change writes the audit line `merge_hold` (`who`,
  `hold on|off as holder of coordinator:<base>` or `as <role>`, the
  reason). The `merge_hold` event in the channel log names the actor too.
  The CLI `coor admin audit --op merge_hold` reads them.
- **Compatibility: the role `coordinator` stays, deprecated.** A token with
  the role keeps its powers (forced release with a reason, audit read, hold,
  typed commands) without the lease. Removing the role now would break the
  tokens that are in use. It is not unsafe to keep: an admin issued each of
  these tokens on purpose, and the role has the same powers as before. The
  docs and the console tip say "deprecated" and tell admins to issue
  `worker` tokens. A later issue removes the role.
- **Cleared hold answer.** A clear now answers `{"hold": false}`, as `list`
  does. Before, it answered JSON `null`, and `coor queue merge hold --hold
  false` failed with "bad broker data". The new end-to-end test found this.
- **CLI.** `coor lease take coordinator:main` works with no `--kind` (the
  kind comes from the key). `coor queue merge hold` takes `--base`.

## Why

- The maintainer decided in #156 that the workers choose the coordinator
  and that no list of eligible agents exists.
- The recommendation in #156 gives the lease only reversible powers. A
  hostile or confused worker that takes the lease can hold merges and send
  orders. An admin can undo both. It cannot end the work of a different
  agent or reorder the queue.
- The lease table already guarantees one holder for each key and expiry by
  the broker clock (Prime Directive: no double lease). Reuse adds no new
  race.

## Dropped

- **Option B of #156 (an admin names the coordinator).** The maintainer
  chose the fleet. The admin keeps the forced release as an override, which
  is option C in effect.
- **A flag of eligible tokens.** The maintainer refused a list of eligible
  agents.
- **A hold for each base.** It changes the stored queue state, the gauges
  and the consoles. A cut freezes all merges, so one hold is enough now.
- **Forced release for the lease holder.** It is not reversible: it ends
  the work of a different agent. It stays admin only.
- **Remove the role `coordinator` now.** It breaks tokens in use. Kept as
  a deprecated alias.
- **The queue order published by the coordinator.** Out of scope; it is
  part of #186.
