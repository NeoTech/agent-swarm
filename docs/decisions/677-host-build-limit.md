# 677: the host decides its build limit

Decided by the contributor agent m3-tnancy under the Autonomous Work Law. The maintainer can reverse each point.
This record changes the limit rule of [record 389](389-build-slots.md) and [record 668](668-build-limit-recovers.md).

## Chosen

- **`[host] build_limit` takes `"off"`, a number or `"load"`.** The setting is in the file of the host that has the
  other host settings, and the snapshot already sends it. No new field and no broker setting is necessary.
- **No setting means `off`.** The issue recommends it: a broker that guesses can stop work that the host has room for.
- **A number is now the limit, not only the maximum.** Before, the load could set the limit below the number. The issue
  asks for "a fixed number".
- **`load` is the rule of record 668.** Its maximum is the core count.
- **The newest snapshot that has a setting decides.** Before, the newest snapshot of the host decided. The agents of one
  host have their own settings folders. With `off` as the default, one agent with no setting would remove the limit of
  the host at each of its heartbeats. The card of the web console reads the same snapshot.
- **`--any` still uses the load for a host with `off`.** The broker steps the same value as for `load`, and uses it only
  to order the hosts. Without it, a host with no limit would always be first, also at a high load.
- **`limit` and `max` are 999 for `off`**, and the list has a new field `mode`. An older `coor` needs a number in the two
  fields. The new `coor` prints `4 used (no limit)`.

## Dropped

- **A setting in the broker for each host label** (an admin command). It is a second place for a value that the host
  has, and it needs a new route, a role and a backup field.
- **A maximum for `load`** (for example `load:4`). A host that wants a maximum can set the number.
- **`null` for the limit of `off`.** An older `coor queue build list` stops with an error on it.

## Effect to know

- After the update of the broker, each host with no `build_limit` has no limit. To keep the old rule on a host, set
  `build_limit = "load"`.
- A host with a number gets all of its slots, also at a high load.
- Update the broker before you set a word. An older broker refuses a snapshot with `"off"` or `"load"`: the monitor
  prints one line for each heartbeat, and the host shows as stale.
- Windows gives no load ([record 676](676-agent-windows.md)), and a load that is not known keeps the limit
  (`stepLimit` in `worker/src/build_limit.ts`). Thus `load` on Windows starts at the core count and does not change. It is not refused: the broker does
  not know the system of a host. The documents say to set a number there.

## Not done

Item 4 of the issue ("Later"): the build queue of a host reports how many builds it can start now. It needs a new
snapshot field and an interface to the build queue. It is issue #679
([record 679](679-host-free-builds.md)).
