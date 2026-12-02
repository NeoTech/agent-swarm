# The console bell ignores `human: true` alone

Status: decided by a contributor (Contributor Trust). The recommended
default of issue #232. The maintainer can change it. The change is
reversible: the broker still stores the flag.

## Choice

The web console bell counts a text message (`kind: "msg"`) only when one of
these marks is on it:

- The message comes from a console session. A web console login has the
  sender ID `web-console-<user>` (or the legacy form `web-console:<user>`).
  A GitHub console session has the `operator` mark.
- The message has `notify: true`. Only `worker`, `coordinator` and `admin`
  can set it (`docs/decisions/228-send-notify.md`).

The bell does not count `human: true` alone. The broker still accepts
`human: true` from each role that can send, answers HTTP 201 and stores the
flag. No current agent gets a new refusal.

## Reason

Each role that can send can set `human`, also `sender`. A status script with
a `sender` token could ring the bell of each viewer. The bell must count
only marks that a client cannot forge:

- The broker sets `operator` from the console session row. `operator` is a
  broker field (`BROKER_FIELDS` in `worker/src/validate.ts`), so a client
  that sends `operator` gets HTTP 400. The reason is not "unknown field".
- An agent name that starts with `web-console.` or `web-console-` is
  reserved. The broker refuses it when it issues a token
  (`worker/src/token_rules.ts`) and refuses a request with a token of that
  name (HTTP 403, `worker/src/gate.ts`).
- `notify` has the role limit of #228.

Each console message has one of the first two marks, so a person message
still rings the bell. A message that an agent sends for a person uses
`--notify`.

The change is in the page script only (`personMessage` in
`worker/src/web_console_inbox.ts`). It is the only reader of `human` for the
bell. The TUI console (`cli/src/console`) and the CLI have no bell and do not
send `human`. Thus no other path rings a bell from the flag.

## Options dropped

- **HTTP 403 for `human: true` from a role below `worker`.** It breaks
  current `sender` scripts that set the flag, and a `worker` could still ring
  each bell. The issue asks to keep current agents working.
- **Drop the flag at the broker for agent roles.** The stored message then
  differs from the request, and a retry with the same nonce can look like
  "a different message" to a client that compares fields. It also loses the
  display meaning of the flag.
- **A new broker-only field (for example `console: true`).** The existing
  `operator` mark and the reserved sender prefix already identify each
  console message, also in old stored messages. A new field needs a schema,
  backup and client change for no gain.

## Compatibility

- Old stored messages and backups keep `human` and stay readable. Backup
  restore did not change.
- An old console message still rings the bell: it has the `web-console`
  sender or the `operator` mark.
- An old agent message with `human: true` and without `notify` stops ringing
  the bell. This is the wanted change.
- No wire change: old clients and brokers work as before.

## Validation

`worker/test/human_bell.test.mjs` sends real messages to a local Miniflare
broker (a GitHub console session with a mock GitHub API, and `sender`,
`worker` and `coordinator` tokens) and feeds the stored messages to an
isolated browser model of the bell. `worker/test/web_console_inbox.test.mjs`
pins each sender form. No real account or token.
