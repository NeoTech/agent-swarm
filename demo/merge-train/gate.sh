#!/bin/sh
# The demo gate of the merge train (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md section 13, stage 3): red when a file under src/ has a line "RED", else green. POSIX sh only.
set -eu
if grep -rqx 'RED' src; then
  echo "gate: red: a file under src/ has the line RED:"
  grep -rlx 'RED' src
  exit 1
fi
echo "gate: green: $(find src -type f | wc -l | tr -d ' ') files under src/"
