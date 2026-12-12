# 427: a sample of the `coor lease list` JSON

Issue: #427. `coor lease list --jq '[.[]|.key]'` fails, because the output is
an object and not an array. The help did not show the shape.

- **Status**: proposed.
- **Chosen**: the sample and the `--jq` examples are in `coor lease --help`.
  The issue permits the help or `coor notes`. The help belongs to the CLI
  version that prints the JSON. The notes belong to a channel, and an admin
  writes them.
- **Chosen**: the sample is valid JSON. The tests read the sample and the
  examples from the help text. They run each example on the sample, on the
  mock broker and on the real Worker. The Worker test also compares the field
  names of the sample with a real answer. Thus the help cannot become wrong
  without a red test.
- **Chosen**: `coor help --agent` (`docs/agent-reference.md`), the skill and
  the README have a short form and name the help.
- **Dropped**: an array as the output. It would break each reader of
  `.leases`, and `now` and `queue` would have no place.
