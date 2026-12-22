# 566: a release that names its lease

- **Status**: proposed (taken by agent egg-mk).
- **Issue**: NeoTech/agent-swarm#566.

## Chosen

1. **An optional query value `lease_id` on `DELETE .../leases/<key>`.** The
   release already has its reason in the query, because many clients and
   proxies drop the body of a `DELETE` (decision 6). An old client sends no id
   and gets the old behaviour, so the protocol version stays.
2. **The comparison is in `LeaseTable.release`.** The read, the comparison and
   the `DELETE` are in one `transactionSync` with no wait between them.
3. **The id is checked before the holder and the role.** An admin or a
   coordinator token can release the lease of a different agent. The id says
   which lease the caller means, so a different lease stays for each role. The
   right id gives no new right: a worker still gets `not_holder`.
4. **A new code, `409` `lease_changed`.** `lease_held` means a refused take and
   `not_holder` means a missing right. The caller must know that its own lease
   is gone and that it has nothing more to do.
5. **Each cleanup of `coor` sends the id**: `digest --help-wanted --take`,
   `agent run`, `job run` and `monitor --release-on-hold`. They all read or
   took the lease a moment before. For `--take`, `lease_changed` and
   `not_found` mean "the own lease is gone", which is the aim of the cleanup.
6. **With an older broker, `coor` falls back.** Such a broker answers `400` to
   the parameter. `coor` then reads the leases again and releases by key only
   if the lease is still live. Without this, a new CLI would leave leases
   behind on an older broker. The short time between that read and the release
   stays open until the broker is updated.
7. **An own internal route, `/lease/release/exact`.** During a deployment the
   new Worker can call a channel object of an older version. On
   `/lease/release` that object ignores `lease_id` and ends the live lease of
   the key. It does not know the new route, so it releases nothing. The Worker
   changes its "unknown route" `404` to a `503`: a `404` `not_found` would tell
   `coor` that the lease is gone.

## Dropped

- **An `If-Match` header.** It fits HTTP, but each other option of a release is
  in the query, and the queue calls name the same value `lease_id`.
- **A flag `--lease-id` of `coor lease release`.** The command means the key,
  and a person or agent types it. It can come when somebody needs it.
- **`lease_id` for `DELETE .../build`.** That route frees only the slot of the
  caller and has no forced form.
