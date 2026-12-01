// Console view rendering and preferences using WHATWG DOM and Web Storage standards.
export function webConsoleViewScript(): string {
  return `
const LEASE_YELLOW_MS = 2 * 60 * 60 * 1000;
const LEASE_RED_MS = 4 * 60 * 60 * 1000;
const defaults = {theme: 'auto', search: '', role: '', services: false, sort: 'agent', direction: 'asc'};
let view = {...defaults}, snapshotView = null;
try {
  const saved = JSON.parse(localStorage.getItem('coor.console.view') || '{}');
  if (saved && typeof saved === 'object') {
    if (['auto', 'light', 'dark'].includes(saved.theme)) view.theme = saved.theme;
    if (typeof saved.search === 'string') view.search = saved.search;
    if (['', 'worker', 'reader', 'sender', 'admin', 'channel-admin', 'coordinator', 'console'].includes(saved.role)) view.role = saved.role;
    if (typeof saved.services === 'boolean') view.services = saved.services;
    if (['agent', 'role', 'seen', 'leases'].includes(saved.sort)) view.sort = saved.sort;
    if (['asc', 'desc'].includes(saved.direction)) view.direction = saved.direction;
  }
} catch { /* Invalid or disabled storage leaves the default view. */ }
function saveView() {
  try { localStorage.setItem('coor.console.view', JSON.stringify(view)); } catch { /* The current view still works. */ }
}
function leaseAge(taken, now) {
  const age = Math.max(0, now - taken);
  if (!Number.isFinite(age)) return {text: 'age unknown', tone: ''};
  const minutes = Math.floor(age / 60000);
  return {text: Math.floor(minutes / 60) + 'h ' + minutes % 60 + 'm',
    tone: age >= LEASE_RED_MS ? 'lease-age-red' : age >= LEASE_YELLOW_MS ? 'lease-age-yellow' : ''};
}
function textNode(tag, text) {
  const node = document.createElement(tag); node.textContent = text; return node;
}
function issueLink(key, channel) {
  if (!/^[a-z0-9][a-z0-9-]{0,38}\\/[a-z0-9._-]{1,100}$/i.test(channel) || ['.', '..'].includes(channel.split('/')[1])) return textNode('span', key);
  const match = /^issue:([1-9][0-9]*)$/.exec(key);
  if (!match) return textNode('span', key);
  const link = textNode('a', key);
  link.href = 'https://github.com/' + channel + '/issues/' + match[1];
  link.target = '_blank'; link.rel = 'noopener'; return link;
}
function nameOf(id) {
  const agent = snapshotView?.agents.find(agent => agent.agent_id === id);
  return agent?.display_name || id || 'broker';
}
function hasSearch(text) { return String(text).toLowerCase().includes(view.search.toLowerCase()); }
function renderView() {
  document.documentElement.dataset.theme = view.theme;
  el('theme').value = view.theme; el('search').value = view.search;
  el('role').value = view.role; el('services').checked = view.services;
  for (const column of ['agent', 'role', 'seen', 'leases']) {
    el('sort-' + column).textContent = {agent: 'Agent', role: 'Role', seen: 'Last seen', leases: 'Live leases'}[column] +
      (view.sort === column ? (view.direction === 'asc' ? ' ▲' : ' ▼') : '');
  }
  if (!snapshotView) return;
  const snapshot = snapshotView;
  const channel = base.slice('/v1/channels/'.length).split('/').map(decodeURIComponent).join('/');
  el('fleet').replaceChildren();
  const rows = snapshot.agents.map(agent => ({agent, leases: snapshot.leases.filter(lease => lease.holder === agent.agent_id || lease.agent === agent.agent_id)}))
    .filter(({agent, leases}) => (!view.role || agent.role === view.role) &&
      (view.services || !['reader', 'admin'].includes(agent.role)) &&
      hasSearch([agent.agent_id, agent.display_name || '', agent.role, ...leases.map(lease => lease.key)].join(' ')));
  const sortValue = row => view.sort === 'agent' ? nameOf(row.agent.agent_id).toLowerCase() :
    view.sort === 'role' ? row.agent.role : view.sort === 'seen' ? Date.parse(row.agent.last_seen) || 0 : row.leases.length;
  rows.sort((a, b) => {
    const x = sortValue(a), y = sortValue(b);
    const order = x < y ? -1 : x > y ? 1 : a.agent.agent_id.localeCompare(b.agent.agent_id);
    return view.direction === 'asc' ? order : -order;
  });
  for (const {agent, leases} of rows) {
    const row = document.createElement('tr');
    const name = textNode('td', nameOf(agent.agent_id)); name.title = agent.agent_id;
    row.append(name, textNode('td', agent.role), textNode('td', agent.last_seen));
    const cell = document.createElement('td');
    for (const lease of leases.filter(lease => hasSearch(lease.key) || hasSearch(agent.agent_id) || hasSearch(nameOf(agent.agent_id)) || hasSearch(agent.role))) {
      const age = leaseAge(lease.taken_ms, snapshot.broker_time);
      const item = document.createElement('div'); item.className = age.tone;
      item.append(issueLink(lease.key, channel), textNode('span', ' · ' + age.text)); cell.append(item);
    }
    row.append(cell); el('fleet').append(row);
  }
  const expanded = new Set(Array.from(el('messages').children).filter(node => node.open).map(node => node.dataset.seq));
  el('messages').replaceChildren();
  for (const message of messages) {
    if (!hasSearch([message.from, nameOf(message.from), message.body, message.lease?.key || ''].join(' '))) continue;
    const details = document.createElement('details'), summary = document.createElement('summary');
    details.dataset.seq = String(message.seq); details.open = expanded.has(String(message.seq));
    const date = new Date(message.ts);
    const time = Number.isNaN(date.getTime()) ? '' : date.toLocaleTimeString();
    summary.append(textNode('span', time + ' · ' + nameOf(message.from) + ' · '));
    if (message.kind === 'lease' && message.lease) {
      const verbs = {take: 'took', release: 'released', expire: 'expired', renew: 'renewed'};
      summary.append(textNode('span', (verbs[message.lease.op] || message.lease.op) + ' '), issueLink(message.lease.key, message.channel || channel));
    } else summary.append(textNode('span', String(message.body || '').replace(/\\s+/g, ' ')));
    details.append(summary, textNode('pre', JSON.stringify(message, null, 2))); el('messages').append(details);
  }
}
for (const id of ['theme', 'search', 'role', 'services']) {
  const change = () => {
    view[id] = id === 'services' ? el(id).checked : el(id).value;
    saveView(); renderView();
  };
  if (id === 'search') el(id).oninput = change;
  else el(id).onchange = change;
}
for (const column of ['agent', 'role', 'seen', 'leases']) el('sort-' + column).onclick = () => {
  view.direction = view.sort === column && view.direction === 'asc' ? 'desc' : 'asc';
  view.sort = column; saveView(); renderView();
};
el('reset-view').onclick = event => {
  event.preventDefault();
  if (busy || pending) { el('status').textContent = 'Wait for the request or retry the pending message before reset.'; return; }
  try { localStorage.removeItem('coor.console.view'); localStorage.removeItem('coor.console.channel'); } catch { /* Reset the current view even without storage. */ }
  view = {...defaults}; base = ''; after = 0; messages = []; snapshotView = null;
  el('channel').value = ''; el('other').value = ''; el('other-label').hidden = false;
  el('fleet').replaceChildren(); el('messages').replaceChildren(); el('updated').textContent = 'Never';
  el('status').textContent = 'Select a channel.'; renderView();
};
renderView();
`;
}
