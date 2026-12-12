// Static web console using Fetch and DOM APIs from the WHATWG standards; no external assets or build step.
import leaseAges from "./lease_age_data.js";
import roleHelp from "./role_help_data.js";
import { webConsoleFeedback, webConsoleFeedbackStyle } from "./web_console_feedback.js";
import { churnBox, webConsoleChurn, webConsoleChurnStyle } from "./web_console_churn.js";
import { hostsBox, webConsoleHosts, webConsoleHostsStyle } from "./web_console_hosts.js";
import { runnersBox, webConsoleRunners } from "./web_console_runners.js";
import { doingChips, webConsoleDoing, webConsoleDoingSetup, webConsoleDoingStyle } from "./web_console_doing.js";
import { roleHelpButton, roleHelpPanel, webConsoleFilters, webConsoleFiltersStyle } from "./web_console_filters.js";
import { webConsoleCommands } from "./web_console_commands.js";
import { webConsoleInbox, webConsoleInboxPanel } from "./web_console_inbox.js";
import { webConsoleGithub } from "./web_console_github.js";
import { webConsoleHelp, webConsoleHelpScript, ownerHelpPanel } from "./web_console_help.js";
import { webConsoleLeases } from "./web_console_leases.js";
import { webConsoleStatus, webConsoleStatusStyle } from "./web_console_status.js";
import { webConsoleMobile } from "./web_console_mobile.js";
import { webConsoleProfiles } from "./web_console_profiles.js";
import { webConsoleSend, webConsoleSendPanel, webConsoleSendStyle } from "./web_console_send.js";
import { webConsoleVersions } from "./web_console_versions.js";
import { webConsolePreflight, webConsolePreflightStyle } from "./web_console_preflight.js";
import { webConsoleView } from "./web_console_view.js";
import { webConsoleScroll } from "./web_console_scroll.js";
import { FLEET_ROLES } from "./web_console_roles.js";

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
summary{cursor:pointer;overflow-wrap:anywhere}pre{white-space:pre-wrap;overflow-wrap:anywhere}
${webConsoleLeases}
${webConsoleStatusStyle}
${webConsoleMobile}
${webConsoleFeedbackStyle}
${webConsolePreflightStyle}
${webConsoleFiltersStyle}
${webConsoleDoingStyle}
${webConsoleChurnStyle}
${webConsoleHostsStyle}
${writable ? webConsoleSendStyle : ""}
.version-amber{color:var(--lease-amber);border:1px solid currentColor;padding:2px 6px}.version-red{color:var(--lease-red);border:1px solid currentColor;padding:2px 6px}
</style>
<h1>coor console</h1>
${webConsoleInboxPanel}

<header class="console-header">
<label>Theme <select id="theme"><option value="light">Light</option><option value="auto" selected>Auto</option><option value="dark">Dark</option></select></label>
<label>Channel <select id="channel"><option value="">Other</option></select></label>
<label id="other-label">Other channel <input id="other" placeholder="owner/repo" required></label><button id="load">Open channel</button>
<time id="updated"></time>
</header>
<p id="status" role="status"></p>
<p id="github-status" role="status" class="muted" hidden></p>
<nav class="console-nav" aria-label="Page sections"><a id="jump-fleet" href="#section-fleet">Fleet (0)</a><a id="jump-leases" href="#section-leases">Leases (0)</a><a id="jump-messages" href="#section-messages">Messages</a>${writable ? '<a id="jump-send" href="#section-send">Send</a><a id="jump-admin" href="#section-admin">Admin help</a>' : ""}</nav>
<p id="new-version" hidden><a href="">New version deployed - reload</a></p>
<details id="filter-disclosure" class="filter-disclosure" open><summary id="filter-toggle">Filters<span id="filter-summary" class="muted"></span></summary>
<div class="filters" aria-label="Page filters">
<label>Search <span class="clear-field"><input id="search" type="search" placeholder="Search the whole page"><button id="clear-search" aria-label="Clear search">×</button></span></label>
<label>Agent <span class="clear-field"><input id="agent-filter" type="search" placeholder="Filter fleet agents"><button id="clear-agent" aria-label="Clear agent">×</button></span></label>
<span>Fleet role ${roleHelpButton}</span><div class="role-chips" role="group" aria-label="Fleet role">${FLEET_ROLES.map((role) => `<button class="chip" id="role-${role}" aria-pressed="${role === "all"}">${role}</button>`).join("")}
</div>${doingChips}<button class="chip" id="clear-filters">Clear filters</button>
<button class="chip" id="outdated" aria-pressed="false">Outdated</button>
<button class="chip" id="retired" aria-pressed="false" title="Show agents whose tokens are all revoked or expired">Retired</button>
<button class="chip" id="gone" aria-pressed="false" title="Show agents with no live stream; the broker keeps them 14 days">Gone</button>
<label><input type="checkbox" id="services"> Show services</label>
</div>${writable ? '<div id="owner-filters" class="filters" aria-label="Filter by owner"></div>' : ""}</details>
<p id="role-tip" role="status" title="Tap to close"></p>${roleHelpPanel}
${churnBox}
${hostsBox}
${runnersBox}
<details id="section-fleet" class="console-section" open><summary><h2 id="fleet-heading">Fleet (0)</h2></summary>
<section id="agent-help-panel" class="card" hidden aria-label="Agent help">
<p>${writable ? "Use the CLI for these steps." : "An admin does these steps with the CLI."} Web logins cannot change tokens or names.</p>
<p>Change a display name with alias set. Use alias remove to remove the name. Hover over a name to see the agent ID.</p>
<p>Remove an agent: revoke its token (admin). It leaves the list after its last activity ages out. Ask the owner first for another person's agent.</p>
<p>Last seen: the last authenticated action of the agent (lease, message, stream).</p>
<div id="agent-help-commands"></div>
<a href="https://github.com/NeoTech/agent-swarm/blob/main/docs/operator-runbook.md" target="_blank" rel="noopener noreferrer">Operator runbook</a>
</section>
${writable ? ownerHelpPanel : ""}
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
    )}</select></label><div class="table-wrap"><table><thead><tr><th class="col-agent"><button id="sort-agent">Agent</button> <button id="agent-help" aria-label="Agent help" aria-controls="agent-help-panel" aria-expanded="false">ⓘ</button></th>${writable ? '<th class="col-owner">Owner <button id="owner-help" aria-label="Owner help" aria-controls="owner-help-panel" aria-expanded="false">ⓘ</button></th>' : ""}<th class="col-role"><button id="sort-role">Role</button></th><th class="col-seen"><button id="sort-last_seen">Last seen</button></th><th class="col-status">Status</th><th class="col-doing">Doing</th><th class="col-leases"><button id="sort-leases">Live leases</button></th><th class="col-version">Version</th></tr></thead><tbody id="fleet"></tbody></table></div>
</details><details id="section-leases" class="console-section" open><summary><h2 id="leases-heading">Leases (0)</h2></summary><div id="leases"></div></details>
<details id="section-messages" class="console-section"><summary><h2 id="messages-heading">Recent messages (0)</h2></summary><div id="messages"></div></details>
${writable ? webConsoleSendPanel + webConsoleHelp : "<p>Read-only access.</p>"}
<footer><p id="broker-version" class="muted"></p><p id="health-status" role="status"></p><a id="reset-view" href="#" title="Reset filters, sort, open sections, theme and saved channel">Reset view</a><p id="keys-help" class="muted">Keys: / Search · g f Fleet · g l Leases · g m Messages · g s Send</p></footer>
<button id="top" hidden>↑ Top</button>
<script>
'use strict';
const fullDetails = ${writable};
const LEASE_AGES = ${JSON.stringify(leaseAges)};
const ROLE_HELP = ${JSON.stringify(roleHelp)};
${webConsoleGithub}
const inboxWritable = ${writable};
${webConsoleInbox}
${webConsoleVersions}
${webConsolePreflight}
${webConsoleDoing}
${webConsoleChurn}
${webConsoleHosts}
${webConsoleRunners}
${webConsoleView}
${webConsoleScroll}
${webConsoleStatus}
${webConsoleProfiles}
${webConsoleCommands}
${webConsoleFeedback}
${webConsoleFilters}
${webConsoleDoingSetup}
setupInbox();
${writable ? webConsoleHelpScript : ""}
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
    viewer = snapshot.viewer || '';
    latestRelease = snapshot.broker?.latest_release || snapshot.broker?.version || null;
    agents = snapshot.agents; agentsLoaded = true; leases = snapshot.leases; queueEntries = Array.isArray(snapshot.queue?.entries) ? snapshot.queue.entries : []; churn = Array.isArray(snapshot.churn) ? snapshot.churn : []; hostGroups = Array.isArray(snapshot.hosts) ? snapshot.hosts : []; hostHistory = snapshot.host_history && typeof snapshot.host_history === 'object' ? snapshot.host_history : {}; runnerState = snapshot.runners && typeof snapshot.runners === 'object' ? snapshot.runners : null; aliases = snapshot.aliases || []; brokerTime = snapshot.broker_time;
    messages = messages.concat(snapshot.messages).slice(-1000);
    // Issue #296: the status line is above the page sections, so it changes inside keepScroll too.
    keepScroll(() => { render(); refreshProfile(); el('status').textContent = snapshot.gap ? 'Some older messages expired.' : ''; });
    if (snapshot.messages.length) after = snapshot.messages.at(-1).seq;
    updatedAt = Date.now(); updateClock();
    if (after < snapshot.last_seq) setTimeout(() => { void refresh(); }, 250);
  } catch (error) { setStatus('Update failed: ' + error.message + ', retrying'); }
  finally { busy = false;${writable ? " updateComposer();" : ""} }
}
function openChannel() {
  if (busy || pending) return;
  const name = (el('channel').value || el('other').value).trim().toLowerCase();
  const channel = repoParts(name);
  if (!channel) {
    setStatus('Use owner/repo for the channel.'); return;
  }
  repository = channel.join('/'); agents = []; agentsLoaded = false; leases = []; queueEntries = []; churn = []; hostGroups = []; hostHistory = {}; runnerState = null; clearedHere.clear(); aliases = []; brokerTime = null; latestRelease = null; selectedOwner = '';
  hideProfile();
  base = '/v1/channels/' + channel.map(encodeURIComponent).join('/'); after = 0; messages = [];
  render(); updatedAt = null; updateClock();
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
${writable ? webConsoleSend : ""}
el('load').disabled = true;
void loadChannels();
setInterval(() => { void refresh(); }, 5000);
</script></html>`;
}
