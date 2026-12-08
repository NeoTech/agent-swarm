# 381: renew the GitHub sign-in of a console session

Source: NeoTech/agent-swarm#381; the GitHub documents on the OAuth device
flow, on refresh tokens and on `POST /applications/{client_id}/token`.

## 381.1 Where the pair is, and when it rotates

- **Status**: proposed.
- **Chosen**: the refresh token goes into the same seal as the access token
  (`{"a":...,"r":...}`; a bare access token as before). No new column or
  table. The channel object rotates inside the permission check, which is
  already one at a time for each session. It renews when the access token ends
  within 60 minutes, after GitHub refused it, or on `console/renew`. The save
  compares the old seal. One audit entry `console_renew` for each renewal.
- **Why**: the seal key exists only during a request of the session. GitHub
  ends the old pair at once, so two renewals must never use one token.
- **Dropped**: a marker table for a crash between the GitHub answer and the
  save (it can improve the reason text but cannot save the pair); renewal from
  an alarm (the broker cannot open the seal there).

## 381.2 `--refresh` of a console renews first

- **Status**: proposed.
- **Chosen**: `coor login --console --refresh` calls `console/renew`. It signs
  in again only for `409 sign_in_needed` or an older broker (`404`). For an
  ended session (`401`) it stops and names `coor login --console`.
- **Why**: the maintainer asked that a refresh renews the existing session. A
  replacement of an ended session is refused by the broker, so a device code
  for it has no use.
- **Dropped**: a second flag for a forced new sign-in.

## 381.3 A failed renewal never suspends a session with a good access token

- **Status**: proposed.
- **Chosen**: a failure changes the session only when GitHub no longer accepts
  the access token. A refused refresh token is removed from the seal, and a
  mark in the seal keeps the reason.
- **Why**: the next check of a good access token would resume the session, so
  an earlier suspension would flap and fill the audit history. Without the
  mark, the next check would replace the reason with the general one.
- **Dropped**: suspend at the refusal.

## 381.4 No answer of GitHub after the access token ended

- **Status**: proposed.
- **Chosen**: the rules of a permission check with no answer apply: an `admin`
  or `maintain` session stays for at most 24 hours; a session that only the
  allow-list admits, or a forced check, is suspended.
- **Why**: it is the same outage as a check with no answer (#303).
- **Dropped**: suspend at once.
