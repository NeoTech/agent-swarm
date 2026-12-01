// Manual real-browser check for issue #149: drive the web console in headless Chromium over the Chrome DevTools Protocol.
// Usage: npm run build && node scripts/console_scroll_check.mjs [path-to-chrome]
// Needs a local Chrome, Brave or Chromium binary (CHROME env or argument). No network and no npm dependency.
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { webConsolePage } from "../dist/web_console_page.js";

const CANDIDATES = [
  process.argv[2],
  process.env.CHROME,
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
  "/Applications/Chromium.app/Contents/MacOS/Chromium",
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
  "/usr/bin/chromium-browser",
];
const chrome = CANDIDATES.find((path) => path && existsSync(path));
if (!chrome) {
  console.log("SKIP: no Chrome, Brave or Chromium binary. Set CHROME=<path>.");
  process.exit(0);
}

// Fake broker: a fleet with an agent that has many tokens and events, so its profile card is tall.
const now = Date.now();
const agent = (id, tokens, events) => ({
  agent_id: id,
  role: "worker",
  owner: id.startsWith("fleet-") ? "ops" : "dev",
  last_seen: new Date(now - 90_000).toISOString(),
  client_version: "0.1.2",
  tokens: Array.from({ length: tokens }, (_, i) => ({ token_id: id + "-t" + i, role: "worker", state: "active" })),
  events: Array.from({ length: events }, (_, i) => ({ event: "lease", ts: new Date(now - i * 60_000).toISOString() })),
  live_leases: [],
});
const state = {
  agents: Array.from({ length: 40 }, (_, i) =>
    agent((i % 2 ? "fleet-" : "dev-") + String(i).padStart(2, "0"), 1 + (i % 4), 3),
  ),
  leases: [],
  messages: [],
  release: "0.1.2",
  health: { version: "0.1.2-dev.4", commit: "346f65c0", deployed_at: new Date(now).toISOString() },
};
const server = createServer((request, response) => {
  const url = new URL(request.url, "http://localhost");
  const json = (value) => {
    response.writeHead(200, { "Content-Type": "application/json", "Cache-Control": "no-store" });
    response.end(JSON.stringify(value));
  };
  if (url.pathname === "/") {
    response.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
    response.end(webConsolePage(true));
  } else if (url.pathname === "/health") json(state.health);
  else if (url.pathname === "/console/channels") json({ channels: ["example/repo"] });
  else if (url.pathname.endsWith("/console"))
    json({
      viewer: "web-console-ops",
      agents: state.agents,
      leases: state.leases,
      aliases: [],
      messages: [],
      last_seq: 0,
      broker_time: Date.now(),
      broker: { version: state.release, latest_release: state.release },
    });
  else {
    response.writeHead(404);
    response.end();
  }
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const origin = "http://127.0.0.1:" + server.address().port;

const profile = mkdtempSync(join(tmpdir(), "coor-149-"));
const browser = spawn(
  chrome,
  ["--headless=new", "--remote-debugging-port=0", "--user-data-dir=" + profile, "--no-first-run", "about:blank"],
  { stdio: ["ignore", "ignore", "pipe"] },
);
const wsUrl = await new Promise((resolve, reject) => {
  let text = "";
  browser.stderr.on("data", (chunk) => {
    text += chunk;
    const match = /DevTools listening on (ws:\/\/\S+)/.exec(text);
    if (match) resolve(match[1]);
  });
  browser.on("exit", () => reject(new Error("browser exited: " + text)));
});
const socket = new WebSocket(wsUrl);
await new Promise((resolve) => socket.addEventListener("open", resolve, { once: true }));
let id = 0;
const waiting = new Map();
socket.addEventListener("message", (event) => {
  const message = JSON.parse(event.data);
  if (message.id && waiting.has(message.id)) {
    const { resolve, reject } = waiting.get(message.id);
    waiting.delete(message.id);
    if (message.error) reject(new Error(JSON.stringify(message.error)));
    else resolve(message.result);
  }
});
let session;
const send = (method, params = {}, sessionId = session) =>
  new Promise((resolve, reject) => {
    waiting.set(++id, { resolve, reject });
    socket.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
  });
const { targetId } = await send("Target.createTarget", { url: "about:blank" }, null);
({ sessionId: session } = await send("Target.attachToTarget", { targetId, flatten: true }, null));
await send("Emulation.setDeviceMetricsOverride", { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
await send("Page.enable");
// A desktop browser with a mouse: the console opens a profile card on hover only under (hover: hover).
await send("Emulation.setEmulatedMedia", {
  features: [
    { name: "hover", value: "hover" },
    { name: "pointer", value: "fine" },
  ],
});
// Record every programmatic scroll call and every scroll position change.
await send("Page.addScriptToEvaluateOnNewDocument", {
  source: `window.__log = [];
for (const name of ['scrollBy', 'scrollTo']) { const original = window[name].bind(window); window[name] = (...args) => { window.__log.push([name, JSON.stringify(args), Math.round(scrollY)]); original(...args); }; }
const into = Element.prototype.scrollIntoView; Element.prototype.scrollIntoView = function (...args) { window.__log.push(['scrollIntoView', this.id || this.tagName, Math.round(scrollY)]); into.apply(this, args); };
addEventListener('scroll', () => window.__log.push(['scroll', Math.round(scrollY)]));`,
});
await send("Page.navigate", { url: origin + "/" });
const evaluate = async (expression) =>
  (await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true })).result.value;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
for (let i = 0; i < 50 && !(await evaluate("document.querySelectorAll('#fleet tr').length")); i++) await sleep(100);

// The operator state: rows of the table are on screen and the mouse rests on a row.
const view = () =>
  evaluate(`(() => {
  const rows = [...document.querySelectorAll('#fleet tr')];
  const first = rows.find(row => row.getBoundingClientRect().bottom > 0);
  return {scrollY: Math.round(scrollY), first: first?.dataset.anchor, firstTop: first && Math.round(first.getBoundingClientRect().top), card: (profileAgent || 'none') + ' h=' + document.getElementById('agent-card').offsetHeight, page: document.documentElement.scrollHeight, log: window.__log.splice(0)};
})()`);
const result = { chrome, steps: [] };
const step = async (name, action) => {
  const before = await view();
  await action();
  await sleep(1600);
  const after = await view();
  const row = after.first === before.first ? after.firstTop - before.firstTop : "row changed";
  result.steps.push({
    name,
    before: before.scrollY,
    after: after.scrollY,
    firstRow: before.first + " -> " + after.first,
    card: before.card + " -> " + after.card,
    page: before.page + " -> " + after.page,
    rowMove: row,
    log: after.log,
  });
};
const target = process.env.POSITION === "card" ? "#fleet tr:nth-child(1)" : "#fleet tr:nth-child(10)";
await evaluate(`window.scrollTo(0, document.querySelector('${target}').getBoundingClientRect().top + scrollY - 300)`);
await sleep(300);
const rowBox = await evaluate(
  "(() => { const b = document.querySelector('#fleet tr:nth-child(12)').getBoundingClientRect(); return {x: b.left + 40, y: b.top + b.height / 2}; })()",
);
if (process.env.MOUSE !== "off")
  await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: rowBox.x, y: rowBox.y });
await sleep(300);
await view();
const checks = [];
const check = (name, ok, detail) => checks.push((ok ? "PASS " : "FAIL ") + name + " (" + detail + ")");
// The operator's report: a wheel scroll over the rows hovers each row in turn.
const wheel = async () => {
  for (let i = 0; i < 5; i++) {
    await send("Input.dispatchMouseEvent", { type: "mouseWheel", x: rowBox.x, y: rowBox.y, deltaX: 0, deltaY: 100 });
    await sleep(120);
  }
};
await step("wheel scroll of 5 x 100 px over the rows, no card open", wheel);
let last = result.steps.at(-1);
check(
  "a wheel scroll over the rows does not open a card",
  last.card.startsWith("none") && last.card.includes("-> none"),
  last.card,
);
await step("click a row: the profile card opens", () =>
  evaluate(
    "document.querySelectorAll('#fleet tr')[[...document.querySelectorAll('#fleet tr')].findIndex(row => row.getBoundingClientRect().top > 200)].click()",
  ),
);
last = result.steps.at(-1);
check(
  "opening the card keeps the row position",
  last.rowMove === 0,
  "row move " + last.rowMove + ", scrollY " + last.before + " -> " + last.after + ", card " + last.card,
);
await step("wheel scroll of 5 x 100 px over the rows, card open", wheel);
last = result.steps.at(-1);
check(
  "a wheel scroll over the rows keeps the open card",
  last.card.split(" -> ")[0] === last.card.split(" -> ")[1],
  last.card,
);
await step("poll, no change", () => evaluate("refresh()"));
await step("poll, card agent gets 3 more events", async () => {
  const cardAgent = await evaluate("profileAgent");
  state.agents.find((item) => item.agent_id === cardAgent).events.unshift(...agent("x", 0, 3).events);
  await evaluate("refresh()");
});
await step("health shows a new version (banner above the table)", async () => {
  state.health = { ...state.health, commit: "ee45f607", deployed_at: new Date().toISOString() };
  await evaluate("refreshHealth()");
});
await step("poll, card agent gets 4 more tokens", async () => {
  const cardAgent = await evaluate("profileAgent");
  state.agents.find((item) => item.agent_id === cardAgent).tokens.push(...agent("y", 4, 0).tokens);
  await evaluate("refresh()");
});
await step("poll after deploy: new release redraws every fleet row", async () => {
  state.release = "0.1.3";
  await evaluate("refresh()");
});
await step("poll, card agent last seen label and events change", async () => {
  for (const item of state.agents) item.last_seen = new Date(Date.now() - 400_000).toISOString();
  await evaluate("refresh()");
});
await step("smooth scroll of 200 px runs while a poll grows the card by 2 tokens", async () => {
  const cardAgent = await evaluate("profileAgent");
  state.agents.find((item) => item.agent_id === cardAgent).tokens.push(...agent("w", 2, 0).tokens);
  await evaluate("(window.__target = scrollY + 200, window.scrollBy({top: 200, behavior: 'smooth'}), refresh())");
});
await step("60 s timer redraw", () => evaluate("keepScroll(render)"));
if (process.env.FUZZ) {
  // Random fleet changes at the re-poll cadence (250 ms) with the mouse resting on a row.
  let seed = Number(process.env.FUZZ) || 1;
  const random = (n) => (seed = (seed * 1103515245 + 12345) % 2147483648) % n;
  const start = await view();
  const trace = [];
  for (let i = 0; i < 40; i++) {
    for (let k = 0; k < 3; k++) {
      const item = state.agents[random(state.agents.length)];
      const kind = random(4);
      if (kind === 0)
        item.tokens = agent("z", random(8), 0).tokens.map((t, j) => ({ ...t, token_id: item.agent_id + "-z" + j }));
      else if (kind === 1) item.events = agent("z", 0, random(10)).events;
      else if (kind === 2) item.connected = !item.connected;
      else item.last_seen = new Date(Date.now() - random(3) * 120_000).toISOString();
    }
    if (i === 10) state.health = { ...state.health, commit: "ee45f607" };
    if (i === 12) state.release = "0.1.3";
    if (i === 10) await evaluate("refreshHealth()");
    await evaluate("refresh()");
    await sleep(250);
    const now = await view();
    trace.push([i, now.scrollY, now.first, now.firstTop, now.card.slice(0, 6) + now.card.slice(-7)]);
  }
  result.fuzz = { start: [start.scrollY, start.first, start.firstTop], trace };
}
console.log(JSON.stringify(result, null, 1));
console.log(checks.join("\n"));
process.exitCode = checks.some((line) => line.startsWith("FAIL")) ? 1 : 0;
socket.close();
browser.kill();
server.close();
await new Promise((resolve) => browser.once("exit", resolve));
rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
