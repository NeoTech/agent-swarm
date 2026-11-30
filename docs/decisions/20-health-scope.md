# 20. Scope of the broker health check

Status: proposed - waits for the maintainer (implemented and tested locally)

The public `/health` route checks a fixed Durable Object. It keeps the build
fields from #23 and reads the sequence number and time from the object.
The fixed key is outside the set of work channel keys.

Use the authenticated channel route to check a specific channel. It uses
the same read permission as replay. A public channel selector would let
any caller create objects and read message counts from private channels.
A Worker-only check would miss storage failures.

The probe uses the CLI for its round trip so it tests the same send and
replay paths as agents. It writes transition events to stdout. The service
manager can collect those events without putting alert credentials in the
probe. Direct mailbox and dashboard delivery need the host setup.

Status of outage lease reconciliation: proposed - waits for the maintainer

Keep GitHub claims as the record of who can work. Follow the rule in #20
that GitHub wins when there is a difference. Report a difference and require
the coordinator to resolve it. The current broker rule sends leases to
GitHub through #8. It does not allow broker lease changes from GitHub claims.
An automatic change from a GitHub claim needs a decision on that rule and
the mirror from #8.

The [recovery decision](20-recovery.md) adds explicit broker-time outage
markers and a read-only GitHub comparison. It retains the coordinator
resolution rule above. It does not change leases from GitHub claims.
