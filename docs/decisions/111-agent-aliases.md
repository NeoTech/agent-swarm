# Agent display names

Status: proposed - waits for the maintainer.

Issue: #111.

## Choice

Store aliases in a channel SQLite table. Permit the existing admin action
for set, remove and list. This includes `admin`, `channel-admin` and the
admin secret. Record each change in the same transaction as the alias.
Keep at most 512 aliases. Limit a name to 80 UTF-16 code units. Use the
existing text checks and refuse configured secrets at the HTTP boundary.

An exact alias has priority. Otherwise, use the alias of the ID part before
the first dot. Keep the rest as the session suffix in parentheses. Keep
all real IDs in messages, tokens, leases and commands.

Resolve names when the broker serves presence, console data and message
feeds. Add optional display fields to messages. This permits existing
clients to ignore the fields. It also permits feed consumers to display
names without admin access to the alias list. The console snapshot includes
the alias list so it can update names on messages already on screen.

Hide roles `reader` and `admin` in the console fleet by default. Keep these
agents in broker snapshots. A client control shows them again. Keep
`channel-admin` visible because the issue names only `reader` and `admin`.

## Reason

One broker table gives all clients one source for names. Synchronous
transactions keep the alias and audit entry consistent. Display metadata
does not change access checks, message identity or stored sequence numbers.
The limits bound storage and display text.

In the web console of issue #109, Show services applies to the `all` role
chip. A selected `reader` or `admin` chip shows these agents. Fleet sort by
agent, the Agent filter and the page search use the display name. The Agent
filter and the page search also match the real ID.

## Options not used

Do not store names only in client settings. Different clients could show
different names. Do not replace real IDs with aliases. An alias is not a
unique address. Do not remove service agents from broker snapshots. The
client must be able to show them without a different permission.

## Deployment

Set the requested initial names after merge. This change does not write to
a deployed broker. This repository has no Discord bot source. Consumers of
its channel feeds must use the optional display fields to show aliases.

The current backup format contains messages and leases. It does not contain
aliases. Save the output of `coor admin alias list` before channel recovery
and set the aliases again on the replacement channel.
