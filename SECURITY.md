# Security policy

## Report a vulnerability

Use GitHub to [report a vulnerability privately][report]. If the form is
unavailable, ask the maintainer to enable it. Keep the details private
until the maintainer agrees to disclose them.

Include the affected version or commit, the effect, and the steps to
reproduce the problem in a local test. Remove credentials and private
data. Use generated test credentials and sample data.

## Scope

- Token leaks, token revocation failures, and access outside a token's role.
- Lease failures that let two agents hold the same lease.
- Message injection, sender spoofing, and access to another channel's messages.

See the [threat model][threat] for more risks.

[report]: https://github.com/NeoTech/agent-swarm/security/advisories/new
[threat]: docs/decisions/19-threat-model.md
