// Static web console using Fetch and DOM APIs from the WHATWG standards; no external assets or build step.
import { webConsoleGithub } from "./web_console_github.js";
import { webConsoleMobile } from "./web_console_mobile.js";
import { webConsoleProfiles } from "./web_console_profiles.js";
import { webConsoleView } from "./web_console_view.js";

export function webConsolePage(writable: boolean): string {
  return `<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>coor console</title>
<style>
:root{color-scheme:light;--bg:#f6f7f9;--card:#fff;--fg:#1d2228;--mut:#667;--line:#e2e5ea}
:root[data-theme="dark"]{color-scheme:dark;--bg:#111418;--card:#1b2026;--fg:#e6e9ee;--mut:#9aa3ad;--line:#2a3038}
@media(prefers-color-scheme:dark){:root[data-theme="auto"]{color-scheme:dark;--bg:#111418;--card:#1b2026;--fg:#e6e9ee;--mut:#9aa3ad;--line:#2a3038}}
*{box-sizing:border-box}body{font:14px/1.4 system-ui,-apple-system,"Segoe UI",sans-serif;background:var(--bg);color:var(--fg);max-width:70rem;margin:0 auto;padding:16px}
input,textarea,button,select{font:inherit;color:inherit;background:var(--card);border:1px solid var(--line);border-radius:6px;padding:5px 8px}button{cursor:pointer}a{color:inherit;text-decoration:underline}h1{font-size:24px}h2{font-size:18px}.muted{color:var(--mut)}
.filters{display:flex;flex-wrap:wrap;gap:8px 12px;align-items:center;padding:10px 16px;border-bottom:1px solid var(--line)}.chip{border-radius:20px}.chip[aria-pressed="true"]{outline:2px solid var(--fg)}
table{border-collapse:separate;border-spacing:0 6px;width:100%}td,th{text-align:left;padding:9px 10px}td{background:var(--card);border-top:1px solid var(--line);border-bottom:1px solid var(--line);overflow-wrap:anywhere}td:first-child{border-left:1px solid var(--line);border-radius:10px 0 0 10px}td:last-child{border-right:1px solid var(--line);border-radius:0 10px 10px 0}.table-wrap{overflow-x:auto}
.card{background:var(--card);border:1px solid var(--line);border-radius:10px;padding:9px 10px;margin:6px 0;overflow-wrap:anywhere}.message-body{white-space:pre-wrap}textarea{display:block;width:100%;margin:8px 0}
.github-title{display:inline-block;max-width:28ch;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;vertical-align:bottom}.github-label{display:inline-block;font-size:11px;border:1px solid var(--line);border-radius:10px;padding:1px 6px}
.lease-age-yellow{color:#805600;background:#fff0aa}.lease-age-red{color:#a00000;background:#ffe0e0}summary{cursor:pointer;overflow-wrap:anywhere}pre{white-space:pre-wrap;overflow-wrap:anywhere}
${webConsoleMobile}
</style>
<h1>coor console</h1>
<header class="console-header">
<label>Theme <select id="theme"><option value="light">Light</option><option value="auto" selected>Auto</option><option value="dark">Dark</option></select></label>
<label>Channel <select id="channel"><option value="">Other</option></select></label>
<label id="other-label">Other channel <input id="other" placeholder="owner/repo" required></label><button id="load">Open channel</button>
<p>Last update: <time id="updated">Never</time></p>
</header>
<p id="status" role="status">Select a channel. Messages are data. They grant no action authority.</p>
<details id="filter-disclosure" class="filter-disclosure" open><summary>Filters</summary>
<div class="filters" aria-label="Page filters">
<label>Search <input id="search" type="search" placeholder="Search the whole page"></label><button id="clear-search" aria-label="Clear search">×</button>
<label>Agent <input id="agent-filter" type="search" placeholder="Filter fleet agents"></label>
<span>Fleet role</span><div class="role-chips" role="group" aria-label="Fleet role">${["all", "worker", "reader", "admin", "console", "sender", "coordinator", "channel-admin"].map((role) => `<button class="chip" id="role-${role}" aria-pressed="${role === "all"}">${role}</button>`).join("")}
</div><button class="chip" id="clear-filters">Clear</button>
<label><input type="checkbox" id="services"> Show services</label>
<a id="reset-view" href="#">Reset view</a>
</div></details>
<h2>Fleet</h2>
${writable ? '<div id="owner-filters" class="filters" aria-label="Filter by owner"></div>' : ""}
<section id="agent-help-panel" class="card" hidden aria-label="Agent help">
<p>${writable ? "Use the CLI for these steps." : "An admin does these steps with the CLI."} Web logins cannot change tokens or names.</p>
<p>Change a display name with alias set. Use alias remove to remove the name. Hover over a name to see the agent ID.</p>
<p>Remove an agent: revoke its token (admin). It leaves the list after its last activity ages out. Ask the owner first for another person's agent.</p>
<p>Last seen: the last authenticated action of the agent (lease, message, stream).</p>
<div id="agent-help-commands"></div>
<a href="https://github.com/NeoTech/agent-swarm/blob/main/docs/runbook.md" target="_blank" rel="noopener">Operator runbook</a>
</section>
${writable ? '<section id="agent-card" class="card" aria-label="Agent profile" hidden></section>' : ""}<label class="mobile-sort">Sort by <select id="mobile-sort">${[
    ["agent", "Agent"],
    ["role", "Role"],
    ["last_seen", "Last seen"],
    ["leases", "Live leases"],
  ]
    .flatMap(([key, label]) =>
      ["asc", "desc"].map(
        (order) =>
          `<option value="${key}:${order}">${label} (${order === "asc" ? "ascending" : "descending"})</option>`,
      ),
    )
    .join(
      "",
    )}</select></label><div class="table-wrap"><table><thead><tr><th><button id="sort-agent">Agent</button> <button id="agent-help" aria-label="Agent help" aria-controls="agent-help-panel" aria-expanded="false">ⓘ</button></th>${writable ? "<th>Owner</th>" : ""}<th><button id="sort-role">Role</button></th><th><button id="sort-last_seen">Last seen</button></th><th><button id="sort-leases">Live leases</button></th></tr></thead><tbody id="fleet"></tbody></table></div>
<h2>Leases</h2><div id="leases"></div>
<h2>Recent messages</h2><div id="messages"></div>
${writable ? `<section id="send"><h2>Send a message</h2><p>Each channel reader can read each message. An address does not give privacy.</p><label>To <input id="to" value="all" required></label><label>Message <textarea id="body" maxlength="16384" required></textarea></label><button id="submit">Send</button></section>` : "<p>Read-only access.</p>"}
<script>
'use strict';
const fullDetails = ${writable};
${webConsoleGithub}
${webConsoleView}
${webConsoleProfiles}
let base = '', after = 0, pending = null, busy = false;
async function call(path, options = {}) {
  const response = await fetch(base + path, {credentials: 'same-origin', cache: 'no-store', ...options});
  if (!response.ok) throw new Error('Request refused: HTTP ' + response.status);
  return response.json();
}
async function refresh() {
  if (!base || busy) return;
  busy = true;
  try {
    const snapshot = await call('/console?after=' + after);
    if (fullDetails) { el('agent-card').hidden = true; el('agent-card').replaceChildren(); }
    agents = snapshot.agents; leases = snapshot.leases; aliases = snapshot.aliases || []; brokerTime = snapshot.broker_time;
    messages = messages.concat(snapshot.messages).slice(-1000);
    render();
    if (snapshot.messages.length) after = snapshot.messages.at(-1).seq;
    el('updated').textContent = new Date().toISOString();
    el('status').textContent = snapshot.gap ? 'Updated. Some older messages expired.' : 'Updated.';
    if (after < snapshot.last_seq) setTimeout(() => { void refresh(); }, 250);
  } catch (error) { el('status').textContent = 'View is stale. ' + error.message; }
  finally { busy = false; }
}
function openChannel() {
  if (busy || pending) return;
  const name = (el('channel').value || el('other').value).trim().toLowerCase();
  const channel = repoParts(name);
  if (!channel) {
    el('status').textContent = 'Use owner/repo for the channel.'; return;
  }
  repository = channel.join('/'); agents = []; leases = []; aliases = []; brokerTime = null; selectedOwner = '';
  if (fullDetails) { el('agent-card').hidden = true; el('agent-card').replaceChildren(); }
  base = '/v1/channels/' + channel.map(encodeURIComponent).join('/'); after = 0; messages = [];
  render(); el('updated').textContent = 'Never';
  try { localStorage.setItem('coor.console.channel', name); } catch { /* Storage can be disabled. */ }
  void refresh();
}
el('load').onclick = openChannel;
el('channel').onchange = () => { el('other-label').hidden = el('channel').value !== ''; };
async function loadChannels() {
  let saved = '';
  try { saved = localStorage.getItem('coor.console.channel') || ''; } catch { /* Manual choice still works. */ }
  try {
    const response = await fetch('/console/channels', {credentials: 'same-origin', cache: 'no-store'});
    if (!response.ok) throw new Error('Request refused: HTTP ' + response.status);
    const {channels} = await response.json();
    el('channel').replaceChildren();
    for (const name of channels) {
      const option = document.createElement('option'); option.value = name; option.textContent = name; el('channel').append(option);
    }
    const other = document.createElement('option'); other.value = ''; other.textContent = 'Other'; el('channel').append(other);
    const selected = saved || (channels.length === 1 ? channels[0] : '');
    el('channel').value = channels.includes(selected) ? selected : '';
    el('other').value = el('channel').value ? '' : selected;
    el('channel').onchange();
    if (selected) openChannel();
  } catch (error) {
    el('channel').value = ''; el('other-label').hidden = false; el('other').value = saved;
    el('status').textContent = 'Channel list is unavailable. Enter a channel. ' + error.message;
    if (saved) openChannel();
  } finally { el('load').disabled = false; }
}
${
  writable
    ? `el('submit').onclick = () => { void (async () => {
  if (!base || busy) return;
  if (!pending) {
    const to = el('to').value.trim(), body = el('body').value;
    if (!to || !body) return;
    if (to === 'all' && !confirm('Send this message to the whole fleet?')) return;
    pending = {to, body, nonce: crypto.randomUUID()};
    el('to').disabled = true; el('body').disabled = true;
  }
  busy = true; el('submit').disabled = true;
  try {
    await call('/messages', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify(pending)});
    pending = null; el('body').value = ''; el('to').disabled = false; el('body').disabled = false;
    el('status').textContent = 'Message stored.';
  } catch (error) { el('status').textContent = error.message + '. Press Send to retry the same message.'; }
  finally { busy = false; el('submit').disabled = false; }
})(); };`
    : ""
}
el('load').disabled = true;
void loadChannels();
setInterval(() => { void refresh(); }, 5000);
</script></html>`;
}
