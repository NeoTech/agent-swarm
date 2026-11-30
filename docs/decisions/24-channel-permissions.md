# Channel permissions

Status: proposed - waits for the maintainer.

- Let a coordinator release a lease of a different agent with a reason.
  Record the actor and the reason. An admin can also release the lease.
  This lets a coordinator clear a stale assignment during work. The
  other option limits forced release to admins.
- Give outside contributors a `reader` token on the main channel. Use
  a separate channel for contributions that need write access. This
  follows the threat model in [#19](19-threat-model.md#7-outside-agents-and-forks)
  and limits outsider access to the main channel. The other option gives
  outside contributors write access on the main channel.
- Keep the default token lifetime at 90 days and the maximum at 365 days.
  This gives admins time to plan rotation. An admin can set a shorter
  lifetime. See [Token rotation](../tokens.md).
- Store the latest 1,000 audit entries for each channel in its Durable
  Object. Let coordinators and admins of that channel read them. This
  puts audit access under the same channel and token checks as other
  broker routes. A fixed entry limit bounds storage even during bursts
  of token changes. The account holder can use Workers Logs for exports.
