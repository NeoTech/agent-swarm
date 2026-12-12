#!/bin/sh
# The post-merge check of the red main bisect demo (NeoTech/agent-swarm#367, docs/red-main-bisect-demo.md): the gate, then a smoke check that the gate does not have (red when a file in smoke/ has the line RED).
sh gate.sh || exit 1
if grep -rqx RED smoke; then
  echo "smoke: red"
  exit 1
fi
echo "smoke: green"
