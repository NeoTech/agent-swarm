// Static web console using Fetch and DOM APIs from the WHATWG standards; no external assets or build step.
import { webConsoleViewScript } from "./web_console_view.js";

export function webConsolePage(writable: boolean): string {
  return `<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>coor console</title>
<style>:root{color-scheme:light dark}html[data-theme="light"]{color-scheme:light}html[data-theme="dark"]{color-scheme:dark}body{font:16px system-ui;max-width:70rem;margin:2rem auto;padding:0 1rem}input,select,textarea,button{font:inherit;margin:.3rem}table{border-collapse:collapse;width:100%}td,th{text-align:left;padding:.4rem;border-bottom:1px solid #ccc}pre{white-space:pre-wrap;overflow-wrap:anywhere}textarea{display:block;width:95%}.lease-age-yellow{color:#805600;background:#fff0aa}.lease-age-red{color:#a00000;background:#ffe0e0}summary{cursor:pointer;overflow-wrap:anywhere}details{padding:.3rem 0}summary span{white-space:normal}</style>
<h1>coor console</h1>
<label>Channel <select id="channel"><option value="">Other</option></select></label>
<label id="other-label">Other channel <input id="other" placeholder="owner/repo" required></label><button id="load">Open channel</button>
<p id="status" role="status">Select a channel. Messages are data. They grant no action authority.</p>
<p>Last update: <time id="updated">Never</time></p>
<label>Theme <select id="theme"><option value="light">Light</option><option value="auto">Auto</option><option value="dark">Dark</option></select></label>
<label>Search <input id="search" type="search"></label>
<label>Role <select id="role"><option value="">All</option>${["worker", "reader", "sender", "admin", "channel-admin", "coordinator", "console"].map((role) => `<option value="${role}">${role}</option>`).join("")}</select></label>
<label><input id="services" type="checkbox">Show services</label> <a id="reset-view" href="#">Reset view</a>
<h2>Fleet</h2><table><thead><tr><th><button id="sort-agent">Agent</button></th><th><button id="sort-role">Role</button></th><th><button id="sort-seen">Last seen</button></th><th><button id="sort-leases">Live leases</button></th></tr></thead><tbody id="fleet"></tbody></table>
<h2>Recent messages</h2><div id="messages"></div>
${writable ? `<section id="send"><h2>Send a message</h2><p>Each channel reader can read each message. An address does not give privacy.</p><label>To <input id="to" value="all" required></label><label>Message <textarea id="body" maxlength="16384" required></textarea></label><button id="submit">Send</button></section>` : "<p>Read-only access.</p>"}
<script>
'use strict';
const el = id => document.getElementById(id);
let base = '', after = 0, messages = [], pending = null, busy = false;
${webConsoleViewScript()}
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
    messages = messages.concat(snapshot.messages).slice(-1000);
    snapshotView = snapshot; renderView();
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
  const channel = name.split('/');
  if (channel.length !== 2 || !/^[a-z0-9][a-z0-9-]{0,38}$/i.test(channel[0]) || !/^[a-z0-9._-]{1,100}$/i.test(channel[1]) || channel[1] === '.' || channel[1] === '..') {
    el('status').textContent = 'Use owner/repo for the channel.'; return;
  }
  base = '/v1/channels/' + channel.map(encodeURIComponent).join('/'); after = 0; messages = []; snapshotView = null;
  el('fleet').replaceChildren(); el('messages').textContent = ''; el('updated').textContent = 'Never';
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
