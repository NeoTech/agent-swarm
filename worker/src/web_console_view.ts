// Web console rendering with WHATWG DOM APIs; repository links and filters from issue #109, display names and service filter from issue #111.
export const webConsoleView = String.raw`
const el = id => document.getElementById(id);
let agents = [], leases = [], messages = [], aliases = [], repository = '', role = 'all', sort = 'agent', direction = 1;
const roles = ['all', 'worker', 'reader', 'admin', 'console', 'sender', 'coordinator', 'channel-admin'];
const services = ['reader', 'admin'];
function display(agent) {
  if (typeof agent !== 'string') return String(agent);
  const exact = aliases.find(alias => alias.agent_id === agent);
  if (exact) return exact.name;
  const dot = agent.indexOf('.');
  const base = dot < 0 ? null : aliases.find(alias => alias.agent_id === agent.slice(0, dot));
  return base ? base.name + ' (' + agent.slice(dot + 1) + ')' : agent;
}
const text = (tag, value) => { const node = document.createElement(tag); node.textContent = value; return node; };
function repoParts(value) {
  const parts = value.split('/');
  return parts.length === 2 && /^[a-z0-9][a-z0-9-]{0,38}$/i.test(parts[0]) && /^[a-z0-9._-]{1,100}$/i.test(parts[1]) && !['.', '..'].includes(parts[1]) ? parts : null;
}
function link(label, repo, number, kind = 'issues') {
  const parts = repoParts(repo);
  if (!parts) return text('span', label);
  const node = text('a', label);
  node.href = 'https://github.com/' + parts.map(encodeURIComponent).join('/') + '/' + kind + '/' + number;
  node.target = '_blank'; node.rel = 'noopener';
  return node;
}
function leaseLink(key) {
  const issue = /^issue:([1-9][0-9]*)$/.exec(key);
  if (issue) return link(key, repository, issue[1]);
  const pr = /^file:(.+)\/pr-([1-9][0-9]*)$/.exec(key);
  if (pr) {
    const repo = pr[1].includes('/') ? pr[1] : repository.split('/')[0] + '/' + pr[1];
    return link(key, repo, pr[2], 'pull');
  }
  return text('span', key);
}
function messageBody(value) {
  const node = document.createElement('span');
  let offset = 0;
  for (const match of value.matchAll(/(^|[^a-z0-9_])#([1-9][0-9]*)\b/gi)) {
    const start = match.index + match[1].length;
    node.append(text('span', value.slice(offset, start)), link('#' + match[2], repository, match[2]));
    offset = start + match[2].length + 1;
  }
  node.append(text('span', value.slice(offset)));
  return node;
}
function time(value) {
  const date = new Date(value), ms = date.getTime();
  if (!Number.isFinite(ms)) return text('span', String(value ?? 'Unknown'));
  const node = document.createElement('time');
  node.dateTime = date.toISOString(); node.title = date.toISOString();
  const delta = Date.now() - ms, minutes = Math.floor(Math.abs(delta) / 60000);
  const duration = minutes < 60 ? minutes + ' min' : minutes < 1440 ? Math.floor(minutes / 60) + ' hr' : Math.floor(minutes / 1440) + ' days';
  node.textContent = minutes < 1 ? 'just now' : delta < 0 ? 'in ' + duration : duration + ' ago';
  return node;
}
const holder = lease => lease.holder ?? lease.agent;
const held = agent => leases.filter(lease => holder(lease) === agent.agent_id);
const matches = (value, query) => JSON.stringify(value).toLowerCase().includes(query);
function render() {
  const query = el('search').value.trim().toLowerCase(), agentQuery = el('agent-filter').value.trim().toLowerCase();
  const shown = agent => role === 'all' ? el('services').checked || !services.includes(agent.role) : agent.role === role;
  const named = agent => (agent.agent_id + '\n' + display(agent.agent_id)).toLowerCase().includes(agentQuery);
  const filtered = agents.filter(agent => (!selectedOwner || agent.owner === selectedOwner) && shown(agent) && named(agent) && matches([agent, display(agent.agent_id), held(agent)], query));
  const sortValue = agent => sort === 'leases' ? held(agent).length : sort === 'last_seen' ? Date.parse(agent.last_seen) || 0 : sort === 'role' ? agent.role : display(agent.agent_id);
  filtered.sort((a, b) => {
    const av = sortValue(a), bv = sortValue(b);
    const result = typeof av === 'number' ? av - bv : av.localeCompare(bv);
    return direction * result || a.agent_id.localeCompare(b.agent_id);
  });
  renderOwners();
  el('fleet').replaceChildren();
  for (const agent of filtered) {
    const row = document.createElement('tr');
    row.title = agent.agent_id;
    row.onclick = () => { el('status').textContent = display(agent.agent_id) + ' | Agent ID: ' + agent.agent_id + ' | Role: ' + agent.role; profileCard(agent); };
    if (fullDetails) { row.onmouseenter = () => profileCard(agent); row.tabIndex = 0; row.onfocus = () => profileCard(agent); row.onkeydown = event => { if (event.key === 'Enter') row.onclick(); }; }
    row.append(text('td', display(agent.agent_id)));
    if (fullDetails) row.append(text('td', agent.owner || 'Unknown'));
    row.append(text('td', agent.role));
    const seen = document.createElement('td'); seen.append(time(agent.last_seen)); row.append(seen);
    const cell = document.createElement('td');
    for (const lease of held(agent)) { if (cell.childNodes.length) cell.append(text('span', ', ')); cell.append(leaseLink(lease.key)); }
    row.append(cell); el('fleet').append(row);
  }
  el('leases').replaceChildren();
  for (const lease of leases.filter(lease => matches(lease, query))) {
    const card = document.createElement('div'); card.className = 'card';
    card.title = holder(lease);
    card.append(leaseLink(lease.key), text('span', ' · ' + display(holder(lease))));
    if (lease.expires_ms !== undefined) card.append(text('span', ' · expires '), time(lease.expires_ms));
    el('leases').append(card);
  }
  el('messages').replaceChildren();
  for (const message of messages.filter(message => matches([message, display(message.from), display(message.to)], query))) {
    const card = document.createElement('div'); card.className = 'card';
    const meta = text('div', '#' + message.seq + ' · ' + display(message.from) + ' → ' + display(message.to) + ' · ');
    meta.title = message.from + ' → ' + message.to;
    meta.className = 'muted'; meta.append(time(message.ts));
    const body = document.createElement('div'); body.className = 'message-body'; body.append(messageBody(message.body));
    card.append(meta, body); el('messages').append(card);
  }
  for (const key of ['agent', 'role', 'last_seen', 'leases']) {
    el('sort-' + key).parentElement.setAttribute('aria-sort', sort === key ? direction === 1 ? 'ascending' : 'descending' : 'none');
  }
  for (const value of roles) el('role-' + value).setAttribute('aria-pressed', String(role === value));
}
for (const key of ['agent', 'role', 'last_seen', 'leases']) el('sort-' + key).onclick = () => {
  direction = sort === key ? -direction : 1; sort = key; render();
};
for (const value of roles) el('role-' + value).onclick = () => { role = value; render(); };
el('search').oninput = render; el('agent-filter').oninput = render; el('services').onchange = render;
el('clear-search').onclick = () => { el('search').value = ''; render(); el('search').focus(); };
el('clear-filters').onclick = () => { el('search').value = ''; el('agent-filter').value = ''; role = 'all'; selectedOwner = ''; render(); };
function applyTheme(value) {
  const theme = ['light', 'dark'].includes(value) ? value : 'auto';
  el('theme').value = theme;
  document.documentElement.setAttribute('data-theme', theme);
}
try { applyTheme(localStorage.getItem('theme')); } catch { applyTheme('auto'); }
el('theme').onchange = () => {
  applyTheme(el('theme').value);
  try { localStorage.setItem('theme', el('theme').value); } catch { /* Theme still applies when storage is disabled. */ }
};
setInterval(render, 60000);
`;
