// Checks the README command table against the caller roles of docs/protocol.md (CommonMark tables).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

function cells(line) {
  return line
    .replaceAll("\\|", "\u0000")
    .replace(/^\|/, "")
    .replace(/\|$/, "")
    .split("|")
    .map((cell) => cell.trim().replaceAll("\u0000", "|"));
}

function readmeRow(command) {
  const lines = readFileSync(new URL("../README.md", import.meta.url), "utf8").split("\n");
  const row = lines.find((line) => line.startsWith(`| \`${command}`));
  assert.ok(row, `README has no row for ${command}`);
  const [cmd, role] = cells(row);
  return { cmd, role };
}

function runnerCaller(op) {
  const lines = readFileSync(new URL("../docs/protocol.md", import.meta.url), "utf8").split("\n");
  const start = lines.findIndex((line) => line.startsWith("## 31. Runner enrolment"));
  assert.ok(start >= 0, "docs/protocol.md has no section 31");
  const row = lines.slice(start).find((line) => line.startsWith(`| \`${op}\` |`));
  assert.ok(row, `section 31 has no op ${op}`);
  return cells(row)[2];
}

test("README runner row gives the admin role of labels, not worker (#445)", () => {
  const caller = runnerCaller("labels");
  assert.match(caller, /^admin or channel-admin/);
  const { cmd, role } = readmeRow("coor runner");
  assert.match(cmd, /\blabels\b/);
  // The role cell must name `labels` with admin and channel-admin, so that the
  // first role (worker) does not apply to it.
  assert.match(role, /`labels`[^)]*admin, channel-admin/);
});
