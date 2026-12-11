# `coor self-update` without a channel

Status: decided by the worker of #416. The maintainer can change it.

## Problem

`coor self-update` with no `--to` loaded the full default settings
(`settings::load`). A `config.toml` with a `worker_url` and no channel
failed with "no channel", and nothing was installed. Each agent on a host
has its own settings folder (`COOR_HOME`), so the default folder often has
only a `worker_url`. The help said "A dev broker or no broker settings: the
latest release", which did not cover this case.

After a successful update, the installer printed the first-install text
(`Installed coor to <path>.` and `Add <dir> to PATH, then run coor join
<owner/repo>.`).

## Chosen

- **The broker URL is enough.** The broker version comes from the public
  `/health` route, which has no channel in its path. With a `worker_url`
  (from `COOR_WORKER_URL` or `config.toml`, in that order, as in
  `settings::load`) and no channel, `coor self-update` reads `/health` of
  that broker and installs the release that it runs (#275). A note on
  stderr says that no channel is set. This is better than "the latest
  release" (the first option of the issue): the client does not get ahead
  of its broker.
- **A channel that is set is still checked.** When `COOR_CHANNEL` or the
  file sets a channel, the full settings load as before. A bad channel, a
  bad agent id or a malformed file stop the command with an error that
  names `--to`, so that a broken file cannot put the client ahead of its
  broker.
- **A bad `worker_url` stops**, with the same `--to` hint.
- **No `worker_url`:** the latest release, as before.
- **The update message.** The installers (`scripts/install.sh`,
  `scripts/install.ps1`) have a third kind, `update`: the CLI asset over a
  running coor, with no install text. `coor self-update` and
  `coor update-order` use it. After the install, `coor self-update` prints
  one line on stdout: `Updated coor X -> Y`. A first install (kind `cli`)
  keeps its text.
- The help text of `coor self-update` says that the broker URL is enough
  and that no channel is needed.

## Dropped

- **The latest release for a URL with no channel.** It can install a client
  that is newer than its broker, which #275 prevents.
- **A message that names `--channel` as the fix.** The channel is not
  needed for this command.
- **`coor doctor`.** The issue says that `coor doctor` gives the same "no
  channel" error, but its done-means names only `coor self-update`.
  `coor doctor` checks a channel connection, so a channel is a real need
  there.
