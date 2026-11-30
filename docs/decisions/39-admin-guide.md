# 39. Broker admin guide

Status: proposed - waits for the maintainer

Use the bootstrap token flow from #40. The deploy token has access to
one account and can expire on its own. The admin creates only the
bootstrap token in the dashboard.

Use the issue form for manual token requests until #43 supplies login.
The form offers reader, sender and worker. The admin checks repository
access before issue. Team administrators use the separate team setup
procedure.

Describe the manual probe and Cloudflare recovery feature. Automated
probes and portable backup and restore stay in #20. The first live test
account deploy still needs an operator.
