# Multi-channel monitor and token administration

**Status** `proposed - waits for the maintainer`.

## Channel selection and credentials

**Chosen.** Use one monitor session per channel. Keep each cursor and
reconnect loop. Use the existing JSON `channel` field. Repeated monitor
flags replace the channel list in the settings file. The environment
override selects one channel. Commands that change broker state retain the
single-channel setting.

**Why.** A broker stores each channel in a separate Durable Object. Its
token table accepts only tokens it issued. The `[tokens]` table gives the
CLI one credential per channel and preserves the existing `token` field.
With `--once`, the process stops after it prints and saves the first line.
This is the same completion rule as for a monitor of one channel.

**Dropped.** A token shared by channels requires a change to token scope
and revocation. Selecting a write channel from the monitor list can send
a command to the wrong repository.

## Delegation

**Chosen.** Give `channel-admin` direct access to the token routes only.
It can issue agent tokens from `reader` through `coordinator`. The broker
admin secret or an existing `admin` token can issue a `channel-admin` token.
The kill switch revokes every token in the selected channel.

**Why.** The team can add and remove agents with a credential that works
only in its channel. The audit line gives the channel, actor and affected
token IDs.

**Dropped.** Inheriting the agent roles gives direct access to messages
and leases. Giving a team the broker admin secret gives it token access
in every channel.
