# 27. Load targets

Status: proposed - waits for the maintainer

Use the load and time limits in issue #27. Run the local test on each
release and record the results in [Performance](../performance.md). Use the
worst monitor's p95 for the delivery limit. This prevents fast monitors
from hiding slow ones.

Use 100 messages per minute across all ten channels. Put most messages on
the channel with 50 agents and hold all 200 leases there. Run one monitor
on each of the other nine channels. This tests both a busy channel and
channel isolation. A uniform split would send only ten messages per minute
to the busy channel.

Use a separate, opt-in script for the full run. The Worker test suite runs
a short workload with the same checks. The short run checks message
delivery, the lease winner, and replay. It does not enforce the time limits.

Keep the local and deployed time targets from issue #27. Defer the
deployed test until the maintainer selects a throwaway account and plan.
Use the local benchmark to measure time. Use Cloudflare metrics to
measure billed requests and Durable Object duration. The Free plan cannot
support continuous traffic at the proposed rate.
