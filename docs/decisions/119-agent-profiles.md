# Agent profiles and console detail access

Status: proposed - waits for the maintainer.

## Choice

Store profiles in each channel. Keep display names in the existing alias
table. Store owner, contact, purpose and profile groups separately. These
fields do not change token roles, inbox subscriptions or lease authority.
Use the full web credential to permit profile detail in console snapshots.
The viewer response omits private profile and token fields in the Durable
Object. Keep both web credentials unable to change profiles or tokens.

Store a verified GitHub account and login beside each new agent login token.
Use that login to permit contact and purpose changes for agents with the
same profile owner. An admin owner change transfers this limited edit scope.
It grants no other broker access. Do not trust an agent ID, request field or
admin-issued token as proof of the caller's GitHub identity. Existing login
tokens need a fresh login or refresh. Preserve admin owner changes when a
GitHub token refreshes. Do not create fleet profiles for console sessions.

Set the owner of the existing fleet to `mkinney` once, as #119 requests.
Seed current token holders and agents with retained activity, at most 512.
Do not apply this default to future agents or empty installations. New
GitHub agent logins initialize owner from verified login data. Admin token
issue can set owner with `--owner`. Other new profiles have no default owner.

Permit at most 512 profiles per channel. Refuse a new profile when full.
Keep profiles until channel deletion. Backups keep their existing format;
operators must recreate profile data after a restore. Audit each owner
initialization and profile edit in the same transaction. Record changed
field names without contact or purpose values.

Show all retained tokens in the admin card because one agent can have
several tokens. Show the last ten retained message, lease and connection
events. Keep heartbeat updates in Last seen. Use text nodes for every profile
value. Provide owner chips and a CLI help panel for both web logins.

## Reason

The owner asked for detailed admin inspection and a basic viewer fleet.
Broker-side field omission prevents disclosure through a direct HTTP call.
Separate profile groups preserve the existing delivery and access rules.
Existing alias storage prevents two sources for display names. Bounds and
transactions prevent unbounded profile growth and partial ownership writes.

## Dropped

- Hide private fields only in the page: the viewer could read the response.
- Let web logins change profiles or tokens: the owner asked for CLI steps.
- Treat a claimed login or agent name as caller proof: agents can choose
  names for manually issued tokens.
- Replace owner on each login: this discards an admin owner change.
- Show one arbitrary token: an agent can have several live tokens.
- Apply a default owner to every new agent: it gives incorrect ownership.
- Add profile fields to channel messages or public audit values: readers
  do not need personal contact data.
