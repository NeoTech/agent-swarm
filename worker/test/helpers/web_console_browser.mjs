// Isolated browser behavior from WHATWG DOM, Fetch and Web Storage APIs; no network or private files.
import { runInNewContext } from "node:vm";
import { webConsolePage } from "../../dist/web_console_page.js";
import { Element } from "../support/fake_dom.mjs";

export async function browser({
  channels = [],
  saved = "",
  savedView,
  storage = new Map(),
  storageFails = false,
  listFails = false,
  writable = false,
  snapshot,
  clipboard,
  notification,
  health,
  location,
  now,
  phone = false,
  // Issue #438: the system theme. A test can change `system.matches` and call `system.change()`.
  dark = false,
  // Issue #691: more fields of `document`, for example `visibilityState`.
  document = {},
} = {}) {
  const system = {
    matches: dark,
    addEventListener(_name, callback) {
      this.change = callback;
    },
  };
  if (saved) storage.set("coor.console.channel", saved);
  if (savedView !== undefined)
    storage.set("coor.console.view", typeof savedView === "string" ? savedView : JSON.stringify(savedView));
  const elements = new Map();
  const node = (tag) => {
    const element = new Element(tag);
    Object.assign(element, { className: "", hidden: false, disabled: false, checked: false, open: false });
    return element;
  };
  const el = (id) => {
    if (!elements.has(id)) elements.set(id, node());
    return elements.get(id);
  };
  const requests = [],
    intervals = [],
    timeouts = [],
    stored = [];
  let sequence = 0;
  const root = node("html");
  const context = {
    window: {
      scrollY: 0,
      innerHeight: 800,
      addEventListener(name, callback) {
        this["on" + name] = callback;
      },
      scrollTo() {},
    },
    navigator: { clipboard },
    Notification: notification,
    AbortSignal,
    TextEncoder,
    document: Object.assign(document, {
      addEventListener(name, callback) {
        this["on" + name] = callback;
      },
      getElementById: el,
      createElement: node,
      // Issue #364: the host charts are SVG elements.
      createElementNS: (_namespace, tag) => node(tag),
      createTextNode: (text) => String(text),
      documentElement: root,
    }),
    localStorage: {
      getItem(key) {
        if (storageFails) throw new Error("Storage disabled");
        return storage.get(key) ?? null;
      },
      setItem(key, value) {
        if (storageFails) throw new Error("Storage disabled");
        stored.push([key, value]);
        storage.set(key, value);
      },
      removeItem(key) {
        if (storageFails) throw new Error("Storage disabled");
        storage.delete(key);
      },
    },
    fetch: async (path, options) => {
      requests.push({ path, options });
      if (path === "/console/channels")
        return { ok: !listFails, status: listFails ? 503 : 200, json: async () => ({ channels }) };
      if (path === "/health" && health) return health();
      if (path === "/health")
        return { ok: true, json: async () => ({ version: "0.1.1", commit: "abc1234", deployed_at: null }) };
      if (snapshot) return snapshot(path, options);
      sequence++;
      return {
        ok: true,
        json: async () => ({
          agents: [],
          leases: [],
          messages: [{ seq: sequence, body: path }],
          last_seq: sequence,
          gap: true,
        }),
      };
    },
    setInterval(fn, ms) {
      intervals.push({ fn, ms });
    },
    setTimeout(fn, ms) {
      timeouts.push({ fn, ms });
      return timeouts.length;
    },
    clearTimeout(id) {
      if (timeouts[id - 1]) timeouts[id - 1].fn = () => {};
    },
    crypto: { randomUUID: () => "test-browser-nonce" },
    confirm: () => true,
    matchMedia: (query) => {
      if (!query.includes("prefers-color-scheme")) return { matches: phone, addEventListener() {} };
      return system;
    },
    ...(location ? { location } : {}),
    // Issue #219: a test clock. With `now` (a time, or a function of the test), the page reads the test time, so its relative times do not depend on the runner speed.
    ...(now === undefined ? {} : { Date: fixedDate(now) }),
  };
  const html = webConsolePage(writable);
  runInNewContext(html.match(/<script>([\s\S]*)<\/script>/)[1], context);
  const settle = () => new Promise((resolve) => setImmediate(resolve));
  await settle();
  return { el, root, requests, intervals, timeouts, stored, storage, settle, html, context, system };
}

/** Select an option of a filter select, as a person does. */
export function choose(ui, id, value) {
  ui.el(id).value = value;
  ui.el(id).onchange();
}

/**
 * A Date whose clock is `now`: a fixed time (ms), or a function that gives the time, so that a test
 * can move the clock explicitly. A date with an explicit value is a normal Date.
 */
function fixedDate(now) {
  const read = typeof now === "function" ? now : () => now;
  return class extends Date {
    constructor(...value) {
      super(...(value.length === 0 ? [read()] : value));
    }
    static now() {
      return read();
    }
  };
}

export function descendants(element, tag) {
  return element.children.flatMap((child) =>
    typeof child === "string"
      ? []
      : [...(child.tagName === tag.toUpperCase() ? [child] : []), ...descendants(child, tag)],
  );
}
