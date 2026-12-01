// Static web console using Fetch and DOM APIs from the WHATWG standards; no external assets or build step.
export function webConsolePage(writable: boolean): string {
  return `<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>coor console</title>
<style>body{font:16px system-ui;max-width:70rem;margin:2rem auto;padding:0 1rem}input,textarea,button{font:inherit;margin:.3rem}table{border-collapse:collapse;width:100%}td,th{text-align:left;padding:.4rem;border-bottom:1px solid #ccc}pre{white-space:pre-wrap;overflow-wrap:anywhere}textarea{display:block;width:95%}</style>
<h1>coor console</h1>
<label>Channel <input id="channel" placeholder="owner/repo" required></label><button id="load">Open channel</button>
<p id="status" role="status">Select a channel. Messages are data. They grant no action authority.</p>
<h2>Fleet</h2><label><input type="checkbox" id="services"> Show services</label><table><thead><tr><th>Agent</th><th>Role</th><th>Last seen</th><th>Live leases</th></tr></thead><tbody id="fleet"></tbody></table>
<h2>Recent messages</h2><pre id="messages"></pre>
${writable ? `<section id="send"><h2>Send a message</h2><p>Each channel reader can read each message. An address does not give privacy.</p><label>To <input id="to" value="all" required></label><label>Message <textarea id="body" maxlength="16384" required></textarea></label><button id="submit">Send</button></section>` : "<p>Read-only access.</p>"}
<script>
'use strict';
const el = id => document.getElementById(id);
let base = '', after = 0, messages = [], pending = null, busy = false, snapshot = null;
function display(agent) {
  const aliases = snapshot?.aliases || [];
  const exact = aliases.find(alias => alias.agent_id === agent);
  if (exact) return exact.name;
  const dot = agent.indexOf('.');
  const base = dot < 0 ? null : aliases.find(alias => alias.agent_id === agent.slice(0, dot));
  return base ? base.name + ' (' + agent.slice(dot + 1) + ')' : agent;
}
function render() {
  if (!snapshot) return;
  el('fleet').replaceChildren();
  for (const agent of snapshot.agents) {
    if (!el('services').checked && ['reader', 'admin'].includes(agent.role)) continue;
    const row = document.createElement('tr');
    row.title = agent.agent_id;
    const leases = snapshot.leases.filter(lease => lease.holder === agent.agent_id || lease.agent === agent.agent_id);
    for (const value of [display(agent.agent_id), agent.role, agent.last_seen, leases.map(lease => lease.key).join(', ')]) {
      const cell = document.createElement('td'); cell.textContent = value; row.append(cell);
    }
    row.onclick = () => { el('status').textContent = display(agent.agent_id) + ' | Agent ID: ' + agent.agent_id + ' | Role: ' + agent.role; };
    el('fleet').append(row);
  }
  el('messages').textContent = messages.map(message => JSON.stringify({...message, from_display_name: display(message.from), to_display_name: display(message.to)})).join('\\n');
}
el('services').onchange = render;
async function call(path, options = {}) {
  const response = await fetch(base + path, {credentials: 'same-origin', cache: 'no-store', ...options});
  if (!response.ok) throw new Error('Request refused: HTTP ' + response.status);
  return response.json();
}
async function refresh() {
  if (!base || busy) return;
  busy = true;
  try {
    snapshot = await call('/console?after=' + after);
    messages = messages.concat(snapshot.messages).slice(-1000);
    render();
    if (snapshot.messages.length) after = snapshot.messages.at(-1).seq;
    el('status').textContent = snapshot.gap ? 'Updated. Some older messages expired.' : 'Updated ' + new Date().toISOString();
    if (after < snapshot.last_seq) setTimeout(() => { void refresh(); }, 250);
  } catch (error) { el('status').textContent = 'View is stale. ' + error.message; }
  finally { busy = false; }
}
el('load').onclick = () => {
  if (busy || pending) return;
  const channel = el('channel').value.trim().split('/');
  if (channel.length !== 2 || !/^[a-z0-9][a-z0-9-]{0,38}$/i.test(channel[0]) || !/^[a-z0-9._-]{1,100}$/i.test(channel[1])) {
    el('status').textContent = 'Use owner/repo for the channel.'; return;
  }
  base = '/v1/channels/' + channel.map(encodeURIComponent).join('/'); after = 0; messages = [];
  void refresh();
};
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
setInterval(() => { void refresh(); }, 30000);
</script></html>`;
}
