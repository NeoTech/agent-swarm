#!/bin/sh
# The gate of the red main bisect demo (NeoTech/agent-swarm#367, docs/red-main-bisect-demo.md): red when a file in src/ has the line RED.
if grep -rqx RED src; then
  echo "gate: red"
  exit 1
fi
echo "gate: green"
