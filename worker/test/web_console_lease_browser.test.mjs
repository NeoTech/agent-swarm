// Lease grid and contrast checks from W3C CSS Grid and WCAG; Playwright uses local HTTP stubs.
import assert from "node:assert/strict";
import { test } from "node:test";
import { pathToFileURL } from "node:url";
import { webConsolePage } from "../dist/web_console_page.js";

const modulePath = process.env.COOR_PLAYWRIGHT_PATH;
const now = Date.parse("2026-01-01T12:00:00Z");
const metadata = {
  title: "A long issue title ".repeat(12),
  labels: ["enhancement", "area:post", "source:agent", "effort:high", "P6", "claimed", "in-review", "blocked"].map(
    (name) => ({ name, color: "abcdef" }),
  ),
};
const snapshot = {
  agents: [{ agent_id: "worker", display_name: "Sarge (sarges_main-1)", role: "worker", last_seen: now - 900000 }],
  leases: [1, 2, 3].map((n) => ({ key: "issue:" + n, holder: "worker", taken_ms: now - n * 7200000 })),
  messages: [],
  last_seq: 0,
  broker_time: now,
};

// Issue #305: a long login and an outdated client show the Version column and leave the leases little room.
const outdated = {
  ...snapshot,
  agents: [
    { agent_id: "h1-mk", owner: "a-very-long-github-login-name", role: "worker", last_seen: now, client_version: "0.1.5" },
  ],
  leases: ["issue:5694", "file:build/h1/1"].map((key) => ({ key, holder: "h1-mk", taken_ms: now - 2700000 })),
  broker: { latest_release: "0.1.6" },
};

test("an outdated client keeps each key on one line and dashboard full width", { skip: !modulePath }, async () => {
  const { chromium } = await import(pathToFileURL(modulePath).href);
  const browser = await chromium.launch({ headless: true });
  try {
    for (const query of ["", "?dashboard=1"]) {
      const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
      await page.route("**/*", (route) => {
        const url = new URL(route.request().url());
        if (url.pathname.startsWith("/console/github/")) return route.fulfill({ json: metadata });
        if (url.pathname === "/") return route.fulfill({ contentType: "text/html", body: webConsolePage(true) });
        return route.fulfill({
          json: url.pathname === "/console/channels" ? { channels: ["example/repo"] } : outdated,
        });
      });
      await page.goto("https://console.test/" + query);
      await page.waitForSelector("#fleet .version-amber, #fleet .version-red");
      const layout = await page.evaluate(() => ({
        maxWidth: getComputedStyle(document.body).maxWidth,
        keys: [...document.querySelectorAll("#fleet .lease-key")].map((node) => node.getBoundingClientRect().height),
      }));
      if (query) assert.equal(layout.maxWidth, "none");
      else assert.notEqual(layout.maxWidth, "none");
      assert.equal(layout.keys.length, 2);
      // A fleet link is at least 24px high; two lines of 20px are 40px.
      for (const height of layout.keys) assert.ok(height < 40, `key height ${height}`);
      await page.close();
    }
  } finally {
    await browser.close();
  }
});

test("lease rows fit desktop and phones with AA age text in both themes", { skip: !modulePath }, async () => {
  const { chromium } = await import(pathToFileURL(modulePath).href);
  const browser = await chromium.launch({ headless: true });
  try {
    for (const width of [1280, 375, 412]) {
      for (const colorScheme of ["light", "dark"]) {
        const page = await browser.newPage({ viewport: { width, height: 900 }, colorScheme });
        try {
          await page.route("**/*", (route) => {
            const url = new URL(route.request().url());
            if (url.pathname.startsWith("/console/github/")) return route.fulfill({ json: metadata });
            if (url.pathname === "/") return route.fulfill({ contentType: "text/html", body: webConsolePage(false) });
            return route.fulfill({
              json: url.pathname === "/console/channels" ? { channels: ["example/repo"] } : snapshot,
            });
          });
          await page.goto("https://console.test/");
          await page.waitForFunction(() => {
            const titles = [...document.querySelectorAll(".github-title")];
            return titles.length === 6 && titles.every((node) => node.textContent.length > 0);
          });
          const layout = await page.evaluate(() => {
            const rect = (node) => {
              const r = node.getBoundingClientRect();
              return { x: r.x, y: r.y, width: r.width, height: r.height };
            };
            const luminance = (color) => {
              const rgb = color
                .match(/\d+/g)
                .slice(0, 3)
                .map((v) => {
                  const c = Number(v) / 255;
                  return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
                });
              return rgb[0] * 0.2126 + rgb[1] * 0.7152 + rgb[2] * 0.0722;
            };
            const contrast = (a, b) => {
              const x = luminance(a),
                y = luminance(b);
              return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
            };
            const rows = [...document.querySelectorAll(".lease-line")].map((row) => {
              const style = getComputedStyle(row),
                age = row.querySelector(".lease-age"),
                title = row.querySelector(".github-title");
              let parent = row.parentElement,
                bg;
              do {
                bg = getComputedStyle(parent).backgroundColor;
                parent = parent.parentElement;
              } while (bg === "rgba(0, 0, 0, 0)" && parent);
              return {
                ...rect(row),
                display: style.display,
                border: style.borderLeftWidth,
                background: style.backgroundColor,
                chips: row.querySelectorAll(".github-label").length,
                ageContrast: contrast(getComputedStyle(age).color, bg),
                normalTitle: getComputedStyle(title).color === getComputedStyle(document.body).color,
                titleWidth: title.clientWidth,
                titleScroll: title.scrollWidth,
                parts: [...row.children].map(rect),
              };
            });
            return {
              rows,
              overflow: document.documentElement.scrollWidth > innerWidth,
              headers: [...document.querySelectorAll("th")].map((n) => ({ nowrap: getComputedStyle(n).whiteSpace })),
              cells: [...document.querySelectorAll("#fleet td")]
                .slice(0, 3)
                .map((n) => ({ nowrap: getComputedStyle(n).whiteSpace, ...rect(n) })),
            };
          });
          assert.equal(layout.overflow, false);
          assert.equal(layout.rows.length, 6);
          for (const [index, row] of layout.rows.entries()) {
            // Issue #305: the three fleet rows are flex lines on a desktop; the cards and the phone keep the grid.
            assert.equal(row.display, width === 1280 && index < 3 ? "flex" : "grid");
            assert.equal(row.chips, 3);
            assert.equal(row.border, "3px");
            assert.equal(row.background, "rgba(0, 0, 0, 0)");
            assert.ok(row.ageContrast >= 4.5, `${colorScheme}: contrast ${row.ageContrast}`);
            assert.equal(row.normalTitle, true);
            assert.ok(
              row.titleWidth > 0,
              `${width}px ${colorScheme}: title width ${row.titleWidth}, row width ${row.width}`,
            );
            assert.ok(row.titleScroll > row.titleWidth);
            for (const part of row.parts) assert.ok(part.x + part.width <= row.x + row.width + 1);
            if (width === 1280)
              assert.ok(row.parts.every((part) => part.y >= row.y && part.y + part.height <= row.y + row.height + 1));
            else assert.ok(row.parts[1].y >= row.parts[0].y + row.parts[0].height);
          }
          assert.ok(layout.rows[1].y >= layout.rows[0].y + layout.rows[0].height);
          if (width === 1280) {
            assert.ok(layout.headers.every((n) => n.nowrap === "nowrap"));
            assert.ok(layout.cells.every((n) => n.nowrap === "nowrap"));
          }
        } finally {
          await page.close();
        }
      }
    }
  } finally {
    await browser.close();
  }
});
