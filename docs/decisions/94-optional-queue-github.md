# 94: optional GitHub checks for queues

**Status**: superseded by [decision 96](96-remove-github-app.md).

Issue #96 removed the GitHub App. The queue always uses agent mode. The
list response keeps `mode: "agent"`. The following text is historical.

## Queue mode

Use the optional App as issue #94 requests. Without App settings, accept
PR, full head and base from an authenticated agent. Keep all broker lease,
role, capacity, generation, expiry and manual hold checks. The agent must
check GitHub head, reviews, checks and repository rules before each merge.
It must check the head before each review post.

With the App configured, keep fresh GitHub reads, automatic holds and void
entries. A failed read must refuse the operation. It must not switch mode.
Release, cancel and manual controls remain available during an outage.
Drop the requirement to install an App to use a queue.

## Mode field and incomplete settings

Status: proposed - waits for the maintainer.

Add `mode` to the queue list response. Use `agent` without App settings
and `github` with the extra checks. This states which checks the broker
performs. Do not infer mode from empty PR facts. An empty GitHub result
must not permit an unchecked lease.

Refuse admission when App settings are incomplete or belong to another
channel. Drop silent fallback for these cases. This preserves the refusal
for a configured source that cannot verify a PR. Remove all App settings
to select agent mode.

When App settings are removed, clear automatic priority on the next queue
operation. Keep explicit admin priority overrides and manual holds.
Drop old automatic priority because agent mode has no current hold facts.
No dependency or storage migration is needed.
