# Access requests of outside accounts

Status: proposed - an agent decided alone (Autonomous Work Law). The
maintainer can refuse it on the PR.

## Problem

GitHub sign-in gives a token only to an account with `push`, `maintain` or
`admin` on the channel repository, or with read access to a private
repository. Each account has `pull` on a public repository, so an outside
contributor (read access, pull requests from a fork) cannot join. The only
path was a token that an admin issues by hand and hands over (#336).

## Chosen

- **Detection.** `verifyGitHub` gives a new permission `public` for a public
  repository with `pull: true` and `push: false`. Before, this was HTTP 403.
  A private repository keeps `pull` and the sender rule. The collaborator
  rules do not change.
- **Storage.** A new table `access_requests` in the channel object, one row
  for each GitHub account id (not the login: GitHub can give a freed login
  to a new account). The login is kept for the admin commands and follows a
  rename at the next sign-in. States: `pending`, `approved`, `denied`,
  `revoked`. A channel with no rows behaves as before.
- **Request.** The first sign-in records a `pending` row and answers HTTP
  202 with no token. Thus the device flow of `coor login` and `coor join`
  does not change; the CLI prints the approve command and exits 1. A second
  sign-in while pending gets HTTP 409 `access_pending` (the issue asked to
  refuse it). A refresh never records a request.
- **Deny is final for the account.** A denied account gets HTTP 403
  `access_denied` and cannot ask again, so a denied person cannot fill the
  admin's list. An admin can still approve the row later. Dropped: a
  cooldown after deny (more state, no clear need).
- **Approval.** `--role` is required. Threat model section 7 advises
  `reader` for an outside contributor on the main channel; the issue asks
  for `worker` or `sender`. An explicit role keeps both: the admin decides
  for each person. Dropped: a `worker` default. `--agents` (1 to 16,
  default 1) limits the live agent names of the account. `--expires` (1 to
  365 days, default 90) ends the approval. A token of the account ends at
  the latest with the approval, so an expired approval needs no sweep.
- **Revoke.** Ends the approval and revokes each live login token of the
  account (`gh-<id>` and `gh-<id>.<suffix>`, not a console session) in the
  same transaction as the audit entry, then closes the streams. New
  sign-ins get HTTP 403 `access_revoked`.
- **Console.** An approval never gives a console session. The console rule
  still needs write access.
- **Limits.** At most 64 pending rows (HTTP 409 `access_limit`). The
  existing limit of 20 GitHub checks per minute and channel also applies.
  Approved, denied and revoked rows are bounded by admin actions.
- **Login reuse.** One login keeps one row. A request or a rename to a
  login that a different account id holds deletes that row, unless it is a
  live approval: then a request gets HTTP 409 `access_conflict`, and a
  renamed account keeps its old login in the row. Replaced by
  [decision 657](657-one-text-form.md): the row stays with its account id.
- **Agent names.** The token role decides what is a console session, not
  the name: `gh-<id>.consolex` is an agent. It counts for `--agents` and
  `revoke` ends it.
- **Known limits.** Any GitHub account can make one pending row. Many new
  accounts can fill the 64 rows in some minutes (20 checks per minute).
  Then a real contributor gets `access_limit` until an admin denies rows.
  A refresh keeps its agent name and skips the agent count: a token from
  the time when the account had write access can be refreshed under the
  approval. Both are accepted for now.
- **Admin route.** `GET|POST /v1/channels/<owner>/<repo>/login/access`, as
  the console allow-list: a `channel-admin` can list, only the admin secret
  or an `admin` token can decide.
- **Audit.** Four new security operations: `access_request`,
  `access_approve`, `access_deny`, `access_revoke`.
- **CLI error text.** For a known `access_*` code the CLI prints a fixed
  text. Broker error text stays private, as before.

## Dropped

- A separate request command (`coor access request`). The issue asks that
  `coor join` records the request, and a new command adds a second path.
- Approval by login before any request. The row needs the account id that
  only a sign-in proves.
