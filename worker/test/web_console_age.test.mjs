// Console lease age, message details and saved view checks for issue #115, from WHATWG DOM and Web Storage APIs.
import assert from "node:assert/strict";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import { browser, descendants } from "./helpers/web_console_browser.mjs";

const hour = 3_600_000;
const now = Date.parse("2026-01-01T12:00:00Z");
const agent = (agent_id, role = "worker") => ({ agent_id, role, last_seen: "2026-01-01T11:00:00Z" });
const snapshot = (data) => async () => ({
  ok: true,
  json: async () => ({ agents: [], leases: [], messages: [], last_seq: 0, broker_time: now, ...data }),
});

test("lease age uses the short-kind boundaries", async () => {
  const ui = await browser();
  const age = (duration) => runInNewContext(`leaseAge(${now - duration}, ${now})`, ui.context);
  assert.equal(age(1.5 * hour - 1).tone, "");
  assert.equal(age(1.5 * hour).tone, "lease-age-yellow");
  assert.equal(age(3 * hour - 1).tone, "lease-age-yellow");
  assert.equal(age(3 * hour).tone, "lease-age-red");
  assert.equal(age(2 * hour + 24 * 60_000).text, "2h 24m");
  assert.equal(age(-hour).text, "0m");
  assert.equal(age(59 * 60_000).text, "59m");
  assert.equal(runInNewContext("leaseAge(undefined, 0).text", ui.context), "age unknown");
});

test("an old issue lease with a linked pull request shows PR open and no age warning (issue #410)", async () => {
  const ui = await browser({
    channels: ["example/repo"],
    snapshot: snapshot({
      agents: [agent("worker")],
      leases: [
        { key: "issue:1", holder: "worker", kind: "work", taken_ms: now - 18 * hour, pr: 7, branch: "issue/1-x" },
        { key: "issue:2", holder: "worker", kind: "work", taken_ms: now - 18 * hour },
      ],
    }),
  });
  const fleet = ui.el("fleet");
  const lines = descendants(fleet, "span").filter((node) => String(node.className).includes("lease-age"));
  const texts = lines.map((node) => node.textContent);
  assert.ok(texts.includes("PR open"));
  assert.ok(
    texts.some((t) => t.includes("18h 0m")),
    "a lease with no PR keeps its age",
  );
  const redLines = ["a", "div", "span", "li"]
    .flatMap((tag) => descendants(fleet, tag))
    .filter((node) => /lease-line/.test(String(node.className)) && /lease-age-red/.test(String(node.className)));
  assert.equal(redLines.length, 1, "only the lease with no PR is red");
});

test("issue references cannot create links outside a GitHub repository", async () => {
  const ui = await browser();
  for (const [key, channel] of [
    ["issue:1", "javascript:alert(1)"],
    ["issue:1", "example/.."],
    ["issue:1", "example/repo/extra"],
    ["issue:1", "example/repo?x=1"],
    ["issue:1<script>", "example/repo"],
    ["file:issue:1", "example/repo"],
  ]) {
    const node = runInNewContext(`leaseLink(${JSON.stringify(key)}, ${JSON.stringify(channel)})`, ui.context);
    assert.equal(node.tagName, "SPAN");
    assert.equal(node.textContent, key);
  }
});

test("both logins show lease ages and issue links using broker time", async () => {
  for (const writable of [false, true]) {
    const ui = await browser({
      writable,
      channels: ["example/repo"],
      snapshot: snapshot({
        agents: [agent("worker")],
        leases: [
          { key: "issue:1", holder: "worker", taken_ms: now - hour },
          { key: "issue:2", holder: "worker", taken_ms: now - 2 * hour - 24 * 60_000 },
          { key: "issue:3", holder: "worker", taken_ms: now - 4 * hour },
        ],
      }),
    });
    const fleet = ui.el("fleet");
    assert.match(fleet.textContent, /issue:1.*1h 0m/);
    assert.match(fleet.textContent, /issue:2.*2h 24m/);
    assert.match(fleet.textContent, /issue:3.*4h 0m/);
    const tones = descendants(fleet, "span").flatMap((node) => node.className.split(" "));
    assert.ok(tones.includes("lease-age-yellow"));
    assert.ok(tones.includes("lease-age-red"));
    assert.deepEqual(
      // Issue #263: the Doing cell links the same issues; this test checks the lease links.
      descendants(fleet, "a")
        .filter((link) => !link.className.includes("doing"))
        .map((link) => link.href),
      [
        "https://github.com/example/repo/issues/1",
        "https://github.com/example/repo/issues/2",
        "https://github.com/example/repo/issues/3",
      ],
    );
  }
});

test("recent messages have local time, agent, readable lease events and raw details", async () => {
  for (const writable of [false, true]) {
    const messages = [
      { seq: 1, ts: "2026-01-01T11:12:13Z", from: "worker", kind: "msg", body: "<img src=x onerror=alert(1)>" },
      {
        seq: 2,
        ts: "2026-01-01T11:13:14Z",
        from: "worker",
        kind: "lease",
        body: "worker took issue:4",
        lease: { op: "take", key: "issue:4" },
      },
      {
        seq: 3,
        ts: "2026-01-01T11:14:15Z",
        from: "worker",
        kind: "lease",
        body: "worker released issue:4",
        lease: { op: "release", key: "issue:4" },
      },
    ];
    const ui = await browser({ writable, channels: ["example/repo"], snapshot: snapshot({ messages, last_seq: 3 }) });
    const feed = ui.el("messages");
    assert.equal(descendants(feed, "details").length, 3);
    const summaries = descendants(feed, "summary");
    // Issue #227: the newest message is first.
    assert.match(summaries[2].textContent, /worker.*<img src=x onerror=alert\(1\)>/);
    assert.ok(summaries[2].textContent.includes(new Date(messages[0].ts).toLocaleTimeString()));
    assert.match(summaries[1].textContent, /took issue:4/);
    assert.match(summaries[0].textContent, /released issue:4/);
    assert.equal(descendants(feed, "img").length, 0);
    const raw = descendants(feed, "pre");
    assert.deepEqual(
      raw.map((node) => JSON.parse(node.textContent)),
      [...messages].reverse(),
    );
    assert.deepEqual(
      descendants(feed, "a").map((node) => node.href),
      ["https://github.com/example/repo/issues/4", "https://github.com/example/repo/issues/4"],
    );
  }
});

test("view controls filter and sort the fleet then survive a new tab", async () => {
  for (const writable of [false, true]) {
    const options = {
      writable,
      channels: ["example/one", "example/two"],
      saved: "example/two",
      snapshot: snapshot({ agents: [agent("alpha"), agent("zulu"), agent("admin", "admin")] }),
    };
    const ui = await browser(options);
    assert.equal(ui.el("fleet").children.length, 2);
    ui.el("theme").value = "dark";
    ui.el("theme").onchange();
    ui.el("search").value = "alpha";
    ui.el("search").oninput();
    ui.el("agent-filter").value = "al";
    ui.el("agent-filter").oninput();
    ui.el("role-worker").onclick();
    ui.el("services").checked = true;
    ui.el("services").onchange();
    ui.el("sort-role").onclick();
    ui.el("sort-role").onclick();
    assert.equal(ui.el("fleet").children.length, 1);
    const restored = await browser({ ...options, saved: "", storage: ui.storage });
    assert.equal(restored.el("channel").value, "example/two");
    assert.equal(restored.el("theme").value, "dark");
    assert.equal(restored.root.getAttribute("data-theme"), "dark");
    assert.equal(restored.el("search").value, "alpha");
    assert.equal(restored.el("agent-filter").value, "al");
    assert.equal(restored.el("role-worker").getAttribute("aria-pressed"), "true");
    assert.equal(restored.el("services").checked, true);
    const view = JSON.parse(restored.storage.get("coor.console.view"));
    assert.equal(view.sort, "role");
    assert.equal(view.direction, "desc");
    assert.equal(restored.el("fleet").children.length, 1);
    restored.el("reset-view").onclick({ preventDefault() {} });
    assert.equal(restored.storage.has("coor.console.view"), false);
    assert.equal(restored.storage.has("coor.console.channel"), false);
    assert.equal(restored.storage.has("theme"), false);
    assert.equal(restored.el("theme").value, "auto");
    assert.equal(restored.el("search").value, "");
    assert.equal(restored.el("agent-filter").value, "");
    assert.equal(restored.el("role-all").getAttribute("aria-pressed"), "true");
    assert.equal(restored.el("services").checked, false);
  }
});

test("saved custom channels take priority over a single discovered channel", async () => {
  const ui = await browser({ channels: ["example/one"], saved: "example/custom" });
  assert.equal(ui.el("channel").value, "");
  assert.equal(ui.el("other").value, "example/custom");
  assert.match(ui.requests.at(-1).path, /example\/custom\/console/);
});

test("sort controls order each fleet column and service choice changes visible rows", async () => {
  const ui = await browser({
    channels: ["example/repo"],
    snapshot: snapshot({
      agents: [
        { ...agent("alpha", "worker"), display_name: "Zulu", last_seen: "2026-01-01T10:00:00Z" },
        { ...agent("bravo", "coordinator"), display_name: "Alpha", last_seen: "2026-01-01T11:00:00Z" },
        agent("service", "reader"),
      ],
      leases: [{ key: "issue:1", holder: "bravo", taken_ms: now - hour }],
      messages: [{ seq: 1, ts: "2026-01-01T11:00:00Z", from: "bravo", body: "Ready" }],
      last_seq: 1,
    }),
  });
  const names = () => ui.el("fleet").children.map((row) => row.children[0].textContent);
  assert.deepEqual(names(), ["Alpha", "Zulu"]);
  assert.match(descendants(ui.el("messages"), "summary")[0].textContent, /Alpha.*Ready/);
  ui.el("sort-agent").onclick();
  assert.deepEqual(names(), ["Alpha", "Zulu"]);
  ui.el("sort-agent").onclick();
  assert.deepEqual(names(), ["Zulu", "Alpha"]);
  ui.el("sort-role").onclick();
  assert.deepEqual(names(), ["Alpha", "Zulu"]);
  ui.el("sort-last_seen").onclick();
  assert.deepEqual(names(), ["Zulu", "Alpha"]);
  ui.el("sort-leases").onclick();
  assert.deepEqual(names(), ["Zulu", "Alpha"]);
  ui.el("sort-leases").onclick();
  assert.deepEqual(names(), ["Alpha", "Zulu"]);
  ui.el("services").checked = true;
  ui.el("services").onchange();
  assert.equal(names().length, 3);
  ui.el("role-reader").onclick();
  assert.deepEqual(names(), ["service"]);
});

test("open raw details and the saved sort survive a refresh", async () => {
  let first = true;
  const ui = await browser({
    channels: ["example/repo"],
    savedView: { sort: "last_seen", direction: "desc" },
    snapshot: async () => {
      const messages = first ? [{ seq: 1, ts: "2026-01-01T11:00:00Z", from: "alpha", body: "Ready" }] : [];
      first = false;
      return {
        ok: true,
        json: async () => ({
          broker_time: now,
          agents: [
            { ...agent("alpha"), last_seen: "2026-01-01T10:00:00Z" },
            { ...agent("bravo"), last_seen: "2026-01-01T11:00:00Z" },
          ],
          leases: [],
          messages,
          last_seq: 1,
        }),
      };
    },
  });
  descendants(ui.el("messages"), "details")[0].open = true;
  ui.intervals.find((interval) => interval.ms === 5000).fn();
  await ui.settle();
  const details = descendants(ui.el("messages"), "details");
  assert.equal(details.length, 1);
  assert.equal(details[0].open, true);
  assert.deepEqual(
    ui.el("fleet").children.map((row) => row.children[0].textContent),
    ["bravo", "alpha"],
  );
  assert.equal(JSON.parse(ui.storage.get("coor.console.view")).direction, "desc");
});

test("invalid or unavailable saved settings leave the view usable", async () => {
  for (const savedView of [
    "{",
    "null",
    { theme: "invalid", search: [], role: 5, services: "yes", sort: "invalid", direction: 3 },
  ]) {
    const ui = await browser({ channels: ["example/one"], savedView });
    assert.equal(ui.el("theme").value, "auto");
    assert.equal(ui.el("search").value, "");
    assert.equal(ui.el("services").checked, false);
    assert.match(ui.requests.at(-1).path, /example\/one\/console/);
  }
  const ui = await browser({ channels: ["example/one"], storageFails: true });
  ui.el("search").value = "worker";
  ui.el("search").oninput();
  ui.el("reset-view").onclick({ preventDefault() {} });
  assert.equal(ui.el("search").value, "");
});
