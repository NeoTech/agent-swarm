// Checks that the tmux commands of docs/wrap.md ask the tmux server that started the session (#521, `-L` socket names).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const doc = readFileSync(new URL("../docs/wrap.md", import.meta.url), "utf8");

// A `wrap-<name>` session starts in its own server (`tmux -L wrap-<name>`).
// A check without `-L` asks the default server, finds no session and a
// supervisor starts a second agent.
test("each tmux command on a wrap-<name> session names its -L server (#521)", () => {
  const commands = doc.match(/tmux [^`\n]*-t wrap-[^`\s]*/g) ?? [];
  assert.ok(commands.length > 0, "docs/wrap.md has no tmux command on a wrap-<name> session");
  for (const command of commands) {
    assert.match(command, /^tmux -L wrap-/, `no -L server: ${command}`);
  }
});
