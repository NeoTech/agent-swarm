# Require review and merge leases in the fleet process

Destination: NeoTech/Camcraft. Source: NeoTech/agent-swarm#82.
Status: ready for the wrapper to file. This task permits no GitHub writes.
Suggested labels: P4, effort:high, source:agent.

## Problem

The repository process permits one review at a time. It does not require
a merge lease. The broker now has review reservations and merge order.
The process must require these controls before agents rely on them.

## Requested change

- Require a `review:<pr>` queue lease for the current head before a review.
  Use the same opaque host ID for agents on the same build host.
- Require an exact lease check immediately before each review post.
- Require one `merge:<base>` queue lease for each merge. Permit only the
  selected PR and reviewed head. Check GitHub head, reviews, checks and
  human approval immediately before the merge. Use merge commits only.
- Require a channel hold while main is red or a required post-merge run
  is pending. Permit only a verified fix during the hold. Record each
  manual hold, clear and priority override with a reason.
- Release the exact lease after the action. Stop after an ownership check
  fails. Do not treat an event or queue entry as approval.
- Define the GitHub fallback when the broker or its GitHub reader is down.
  Keep merges that need a human with the human.
- Update the agent instructions, review skill and merge skill in one
  process PR. Follow the repository rules for the process version.

## Done means

Two different PR reviews can run within the channel and host limits.
Each review post uses an exact PR, head and generation check. Each merge
uses one base lease and the selected queue entry. A main hold stops normal
merges. A documented fallback works without the broker. Tests or a recorded
trial show that each agent follows these rules.
