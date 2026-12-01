// Isolated browser behavior from WHATWG DOM, Fetch and Web Storage APIs; no network or private files.
import { runInNewContext } from "node:vm";
import { webConsolePage } from "../../dist/web_console_page.js";

export async function browser({
  channels = [],
  saved = "",
  savedView,
  storage = new Map(),
  storageFails = false,
  listFails = false,
  writable = false,
  snapshot,
} = {}) {
  if (saved) storage.set("coor.console.channel", saved);
  if (savedView !== undefined)
    storage.set("coor.console.view", typeof savedView === "string" ? savedView : JSON.stringify(savedView));
  const elements = new Map();
  const node = (tag = "") => {
    let text = "";
    const element = {
      tagName: tag.toUpperCase(),
      value: "",
      children: [],
      attributes: {},
      dataset: {},
      className: "",
      hidden: false,
      disabled: false,
      checked: false,
      get textContent() {
        return text + this.children.map((child) => (typeof child === "string" ? child : child.textContent)).join("");
      },
      set textContent(value) {
        text = String(value);
        this.children = [];
      },
      append(...children) {
        this.children.push(...children);
      },
      replaceChildren(...children) {
        text = "";
        this.children = children;
      },
      setAttribute(key, value) {
        this.attributes[key] = value;
      },
      addEventListener(event, handler) {
        this["on" + event] = handler;
      },
    };
    element.classList = {
      add(...names) {
        element.className = [element.className, ...names].filter(Boolean).join(" ");
      },
      contains(name) {
        return element.className.split(" ").includes(name);
      },
    };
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
    document: {
      getElementById: el,
      createElement: node,
      createTextNode: (text) => String(text),
      documentElement: root,
    },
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
    },
    crypto: { randomUUID: () => "test-browser-nonce" },
    confirm: () => true,
    matchMedia: () => ({ matches: false, addEventListener() {} }),
  };
  const html = webConsolePage(writable);
  runInNewContext(html.match(/<script>([\s\S]*)<\/script>/)[1], context);
  const settle = () => new Promise((resolve) => setImmediate(resolve));
  await settle();
  return { el, root, requests, intervals, timeouts, stored, storage, settle, html, context };
}

export function descendants(element, tag) {
  return element.children.flatMap((child) =>
    typeof child === "string"
      ? []
      : [...(child.tagName === tag.toUpperCase() ? [child] : []), ...descendants(child, tag)],
  );
}
