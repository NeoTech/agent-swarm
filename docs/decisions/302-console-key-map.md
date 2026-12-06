# 302: console key map

Status: decided without the maintainer. The source is the design comment on
NeoTech/agent-swarm#302. That research had no branch, so the first part
(#311) records its decisions.

## Chosen

- Number keys select the views (#309). The console does not copy the `g` jump
  prefix of the web console, because `g` already shows gone agents.
- Each current letter key keeps its meaning. The two changes are in search:
  `/` keeps the old text, and Esc clears it (#311).
- Copy and links use the terminal sequences OSC 52 and OSC 8 (#312). The
  console does not start a browser, so it needs no platform code.

## Dropped

- A `g` prefix for views, as in the web console.
- New letters for the current actions.
- A program that opens the browser.
