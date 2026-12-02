# One coordinator lease, `coordinator:main`, gives the coordinator powers

Status: proposed - waits for the maintainer. Issues: #192 and #189. The
design is the decision of the maintainer in #156 ("no coordinator role, the
workers choose"). Changed after the review of PR #200 (blocker B1).

## Chosen

- **One channel-wide key.** The lease `coordinator:main` with the new lease
  kind `coordinator`. It has no modules, no `pr` and no hard limit. Each
  token that can take a lease (`worker` and up) can take it. The lease
  table gives it to one agent at a time, the heartbeat keeps it, and it
  expires when the heartbeat stops. Failover is the normal lease expiry: no
  new clock and no election code.
- **No other coordinator key exists.** The broker and the CLI refuse each
  `coordinator:` key except `coordinator:main` (HTTP 400). The merge hold and
  the typed commands are for the whole channel. A power for the whole
  channel must come from one key for the whole channel. With a key for each
  base, a worker could take a free key such as `coordinator:x` and clear the
  hold of the real coordinator (review of PR #200, B1).
- **Refuse, not ignore.** Refusing the other keys is simpler than accepting
  them and giving them no power: an agent never holds a lease that looks
  like a coordinator lease and does nothing, and no code must decide which
  key counts. The name `main` is fixed. The channel has no configured
  default base to use instead.
- **The merge hold (#189).** The holder of `coordinator:main` can set and
  clear the manual merge hold. The hold request has no `base`. The queue
  route admits the hold with the `lease` permission. The desk then checks
  the lease (or the role) in the same transaction as the write: an expired
  lease cannot set a hold. Without the lease the answer is HTTP 403
  `forbidden`.
- **The holder needs a token that can hold a lease.** The broker matches the
  lease by agent name and also checks `permits(role, "lease")`. A `sender`,
  `reader` or `console` token with the same agent name gets no power.
- **A reason is necessary.** The parser and the desk refuse a hold or a
  clear with no reason or with only spaces (HTTP 400). The docs say "with a
  reason", and now the broker enforces it at both layers.
- **Outside the lease limit.** The coordinator lease does not count against
  the lease limit of the token (take, `coor next` and the queue). A
  coordinator with `leases: 1` can still work one issue. Taking the
  coordinator lease ignores the limit.
- **A hold outlives its setter.** When the lease is released or expires,
  the hold stays. The next holder or an admin clears it. A hold that ends by
  itself when a coordinator stops could let a merge pass during a cut.
- **Typed commands.** The holder of `coordinator:main` can send
  `kind: "command"` messages, as a `coordinator` token can.
- **Admin only, not changed.** The forced release of the lease of a
  different agent, the `fix-hold` priority and the queue limits stay with
  the admin. The lease gives no forced release. An admin takes the lease
  away with a forced release and can always set or clear the hold.
- **Audit.** Each hold change writes the audit line `merge_hold` (`who`,
  `hold on|off as holder of coordinator:main` or `as <role>`, the reason).
  The `merge_hold` event in the channel log names the actor too. The CLI
  `coor admin audit --op merge_hold` reads them.
- **Compatibility: the role `coordinator` stays, deprecated.** A token with
  the role keeps its powers (forced release with a reason, audit read, hold,
  typed commands) without the lease. Removing the role now would break the
  tokens that are in use. It is not unsafe to keep: an admin issued each of
  these tokens on purpose, and the role has the same powers as before. The
  docs and the console tip say "deprecated". A later issue removes the role.
- **Cleared hold answer.** A clear answers `{"hold": false}`, as `list`
  does. Before, it answered JSON `null`, and `coor queue merge hold --hold
  false` failed with "bad broker data".
- **CLI.** `coor lease take coordinator:main` works with no `--kind`.
  `coor queue merge hold` takes no `--base`.

## Why

- The maintainer decided in #156 that the workers choose the coordinator
  and that no list of eligible agents exists.
- The recommendation in #156 gives the lease only reversible powers. A
  hostile or confused worker that wins the race can hold merges and send
  orders. An admin can undo both. Only one agent at a time can do this,
  and it must win the race for the one key.
- The lease table already guarantees one holder for each key and expiry by
  the broker clock (Prime Directive: no double lease).

## Dropped

- **A key for each base (`coordinator:<base>`), with `base` in the hold
  request.** The first version of this PR. The hold is for the whole
  channel, so each worker could take a free key and clear it (B1).
- **A hold for each base.** It changes the stored queue state, the gauges
  and the consoles. A cut freezes all merges, so one hold is enough now. If
  a hold for each base comes later, a key for each base can come with it.
- **Accept other `coordinator:` keys with no power.** More code paths and a
  lease that looks like a power but has none.
- **Option B of #156 (an admin names the coordinator).** The maintainer
  chose the fleet. The admin keeps the forced release as an override.
- **A flag of eligible tokens.** The maintainer refused a list of eligible
  agents.
- **Forced release for the lease holder.** It is not reversible: it ends
  the work of a different agent. It stays admin only.
- **Remove the role `coordinator` now.** It breaks tokens in use.
- **The queue order published by the coordinator.** Part of #186.
