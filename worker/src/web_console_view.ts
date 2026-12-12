// Web console rendering with WHATWG DOM and Web Storage APIs; links and filters from issue #109, display names from issue #111, lease ages and saved views from issue #115, ended-token filter from issue #150, compact fleet from issue #199, live state from issue #238; the role list of web_console_roles.ts (#190).
import { FLEET_ROLES } from "./web_console_roles.js";

export const webConsoleView = String.raw`
const el = id => document.getElementById(id);
let agents = [], leases = [], messages = [], aliases = [], repository = '', role = 'all', sort = 'leases', direction = -1, brokerTime = null, selectedOwner = '', retired = false, gone = false;
const roles = ${JSON.stringify(FLEET_ROLES)};
const services = ['reader', 'admin'];
const sorts = ['agent', 'role', 'last_seen', 'leases'];
function display(agent) {
  if (typeof agent !== 'string') return String(agent);
  const exact = aliases.find(alias => alias.agent_id === agent);
  if (exact) return exact.name;
  const listed = agents.find(item => item.agent_id === agent && typeof item.display_name === 'string' && item.display_name);
  if (listed) return listed.display_name;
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
function leaseLink(key, repo = repository, linked = null) {
  const issue = /^issue:([1-9][0-9]*)$/.exec(key);
  // Issue #293: an issue:N lease on a pull request shows as pr:N with its /pull/ link.
  if (issue) return prNumber(key, repo) === null ? link(key, repo, issue[1]) : link('pr:' + issue[1], repo, issue[1], 'pull');
  // Issue #425: a file: lease that names a pull request links to it. The key stays as the text.
  if (filePr({key, pr: linked})) return link(key, repo, linked, 'pull');
  const pr = /^file:(.+)\/pr-([1-9][0-9]*)$/.exec(key);
  if (pr) {
    const target = pr[1].includes('/') ? pr[1] : repo.split('/')[0] + '/' + pr[1];
    return link(key, target, pr[2], 'pull');
  }
  return text('span', key);
}
function leaseAge(taken, now, kind) {
  const [amber, red] = LEASE_AGES[kind] || LEASE_AGES.short;
  const age = Math.max(0, new Date(now).getTime() - new Date(taken).getTime());
  if (taken === undefined || taken === null || !Number.isFinite(age)) return {text: 'age unknown', tone: ''};
  const minutes = Math.floor(age / 60000);
  return {text: minutes < 60 ? minutes + 'm' : Math.floor(minutes / 60) + 'h ' + minutes % 60 + 'm',
    tone: age >= red * 3600000 ? 'lease-age-red' : age >= amber * 3600000 ? 'lease-age-yellow' : ''};
}
// Issue #357: the holder of a lease works in a session (a status session that is not stale): no age warning.
function holderWorking(lease) {
  const holder = agents.find(item => item.agent_id === lease.holder);
  return !!holder && !!holder.status && holder.status.state === 'session' && holder.status.stale !== true && holder.status.stalled !== true;
}
function agedLease(lease, grouped = false) {
  const age = leaseAge(lease.taken_ms, brokerTime, lease.kind);
  if (holderWorking(lease)) age.tone = '';
  const node = liveLeaseLink(lease);
  if (age.tone) node.className += ' ' + age.tone;
  if (grouped) node.className += ' lease-grouped';
  // Issue #199: the kind (work, review, fixup) is on the lease line.
  // Issue #264: a churning key has a badge beside its label chips.
  const badge = churnBadge(lease.key), chips = Array.from(node.children).find(child => child.className === 'lease-chips');
  if (badge && chips) chips.replaceChildren(badge, ...Array.from(chips.children));
  const kind = text('span', typeof lease.kind === 'string' ? lease.kind : ''); kind.className = 'lease-kind';
  node.append(kind);
  const ageNode = text('span', (age.tone ? '⏳ ' : '') + age.text); ageNode.className = 'lease-age';
  const limits = LEASE_AGES[lease.kind] || LEASE_AGES.short;
  ageNode.title = 'Held age: amber after ' + limits[0] + ' h; red after ' + limits[1] + ' h.';
  // Issue #410: an issue lease with a linked pull request waits for review: "PR open", no age warning.
  if (/^issue:[1-9][0-9]*$/.test(lease.key) && Number.isSafeInteger(lease.pr) && lease.pr > 0) {
    node.className = node.className.split(' ').filter(name => name !== age.tone).join(' ');
    ageNode.textContent = 'PR open'; ageNode.title = 'The pull request of this issue is open. Held ' + age.text + '.';
  }
  node.append(ageNode);
  return node;
}
function leaseExpiry(expires) {
  const remaining = new Date(expires).getTime() - new Date(brokerTime).getTime();
  if (expires === undefined || !Number.isFinite(remaining)) return {text: 'expiry unknown', tone: ''};
  return {text: remaining <= 0 ? 'expired' : 'expires in ' + Math.ceil(remaining / 60000) + ' min',
    tone: remaining < 120000 ? 'lease-age-red' : remaining < 300000 ? 'lease-age-yellow' : ''};
}
// Issue #295: the To combobox of web_console_send.ts reads recipientChoices; a read-only page has no To box.
let recipientChoices = [], recipientKey = '', activeRecipient = -1, recipientReady = false;
function recipients() {
  const box = el('to');
  if (!box || box.disabled) return;
  // The recipient that the text selects now (id or exact name), from the list before this refresh.
  const previous = typeof resolveRecipient === 'function' ? resolveRecipient(box.value) : null;
  const list = [{value: 'all', label: 'all (fleet)', role: 'fleet'}];
  const add = (value, label, role) => { if (!list.some(choice => choice.value === value)) list.push({value, label, role}); };
  const groups = new Set(agents.flatMap(agent => agent.groups || []));
  for (const message of messages) {
    if (typeof message.to === 'string' && /^group:[a-z][a-z0-9-]{0,31}$/.test(message.to)) groups.add(message.to.slice(6));
  }
  for (const group of [...groups].sort()) add('group:' + group, 'group:' + group, 'group');
  const role = agent => typeof agent.role === 'string' ? agent.role : '';
  // Issue #162: a retired agent is not a recipient until Retired is selected.
  for (const agent of agents.filter(listed)) add(agent.agent_id, display(agent.agent_id), role(agent));
  // Issue #238: a chosen recipient that turns gone stays chosen, so a refresh does not clear the draft address.
  const kept = agents.find(agent => agent.agent_id === previous);
  if (previous && kept && !list.some(choice => choice.value === previous)) add(previous, display(previous), role(kept));
  recipientChoices = list;
  // A chosen recipient that leaves the list is cleared; a partial text that the user types stays.
  if (previous && !list.some(choice => choice.value === previous)) box.value = '';
  if (typeof drawRecipients === 'function') drawRecipients();
}
function count(id, label, shown, total) {
  el(id).textContent = label + ' (' + shown + (shown === total ? '' : ' of ' + total) + ')';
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
function time(value, short = false) {
  const date = new Date(value), ms = date.getTime();
  if (!Number.isFinite(ms)) return text('span', String(value ?? 'Unknown'));
  const node = document.createElement('time');
  node.dateTime = date.toISOString(); node.title = date.toISOString();
  node.textContent = short ? shortTime(value) : timeLabel(value);
  if (short) node.setAttribute('aria-label', timeLabel(value));
  node.tabIndex = 0;
  node.onclick = event => { event.stopPropagation(); setStatus(node.dateTime); };
  node.onkeydown = event => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); node.onclick(event); } };
  return node;
}
function timeLabel(value) {
  const ms = new Date(value).getTime();
  if (!Number.isFinite(ms)) return String(value ?? 'Unknown');
  const delta = Date.now() - ms, minutes = Math.floor(Math.abs(delta) / 60000);
  const duration = minutes < 60 ? minutes + ' min' : minutes < 1440 ? Math.floor(minutes / 60) + ' hr' : Math.floor(minutes / 1440) + ' days';
  return minutes < 1 ? 'just now' : delta < 0 ? 'in ' + duration : duration + ' ago';
}
// Issue #199: the fleet table uses short ages ("2m", "4h", "3d") to keep its columns narrow.
function shortTime(value) {
  const ms = new Date(value).getTime();
  if (!Number.isFinite(ms)) return String(value ?? 'Unknown');
  const minutes = Math.floor(Math.abs(Date.now() - ms) / 60000);
  return minutes < 1 ? 'now' : minutes < 60 ? minutes + 'm' : minutes < 1440 ? Math.floor(minutes / 60) + 'h' : Math.floor(minutes / 1440) + 'd';
}
// Issue #149: a section is drawn again only when the text it shows changes.
const drawn = new Map();
function sectionChanged(section, key) {
  const value = JSON.stringify(key);
  if (drawn.get(section) === value) return false;
  drawn.set(section, value); return true;
}
function leaseShown(lease) {
  const target = leaseTarget(lease);
  return [lease.key, lease.pr, lease.kind, holder(lease), leaseAge(lease.taken_ms, brokerTime, lease.kind), holderWorking(lease), target && githubCached(target)?.data, churnOf(lease.key)];
}
// Issue #149: a redraw that the user did not start keeps the screen position (keepScroll, web_console_scroll.ts).
function localTime(value) {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? '' : date.toLocaleTimeString() + ' · ';
}
const holder = lease => lease.holder ?? lease.agent;
const held = agent => leases.filter(lease => holder(lease) === agent.agent_id);
const matches = (value, query) => JSON.stringify(value).toLowerCase().includes(query);
// Issue #238: the live state of the broker; an older broker sends only "connected", and no field means unknown.
const stateOf = agent => ['live', 'idle', 'gone'].includes(agent.live_state) ? agent.live_state : agent.connected === true ? 'live' : agent.connected === false ? 'gone' : '';
// Issue #150: an agent whose tokens are all revoked or expired is retired; it is hidden until Retired is selected.
const isRetired = agent => agent.token_state === 'ended';
const holdsLiveLease = agent => held(agent).some(lease => typeof lease.expires_ms === 'number' && lease.expires_ms > (brokerTime ?? 0));
// Issue #238: a gone agent that is not retired is hidden until Gone is selected, unless it holds a live lease.
// A retired agent is always gone, so only Retired decides on it. Every agent list uses this rule (schema/fleet-list-cases.json).
const goneHidden = agent => !isRetired(agent) && stateOf(agent) === 'gone' && !holdsLiveLease(agent);
const listed = agent => isRetired(agent) ? retired : gone || !goneHidden(agent);
// Issue #199: ?dashboard=1 hides the filters and the help for a screen that stays open; it ignores the saved filters.
const dashboard = typeof location !== 'undefined' && /(?:^|[?&])dashboard=1(?:&|$)/.test(location.search || '');
if (dashboard) document.documentElement.setAttribute('data-dashboard', '1');
function saveView() {
  if (dashboard) return;
  const view = {search: el('search').value, agent: el('agent-filter').value, role, doing, services: el('services').checked, outdated, retired, gone, sort, direction: direction === 1 ? 'asc' : 'desc'};
  try { localStorage.setItem('coor.console.view', JSON.stringify(view)); } catch { /* The current view still works. */ }
}
function loadView() {
  if (dashboard) return;
  try {
    const saved = JSON.parse(localStorage.getItem('coor.console.view') || '{}');
    if (!saved || typeof saved !== 'object') return;
    if (typeof saved.search === 'string') el('search').value = saved.search;
    if (typeof saved.agent === 'string') el('agent-filter').value = saved.agent;
    if (roles.includes(saved.role)) role = saved.role;
    if (['all', ...DOING_VALUES].includes(saved.doing)) doing = saved.doing;
    if (typeof saved.services === 'boolean') el('services').checked = saved.services;
    if (typeof saved.outdated === 'boolean') outdated = saved.outdated;
    if (typeof saved.retired === 'boolean') retired = saved.retired;
    if (typeof saved.gone === 'boolean') gone = saved.gone;
    if (sorts.includes(saved.sort)) sort = saved.sort;
    if (['asc', 'desc'].includes(saved.direction)) direction = saved.direction === 'asc' ? 1 : -1;
  } catch { /* Invalid or disabled storage leaves the default view. */ }
}
function render() {
  if (typeof renderInbox === 'function') renderInbox();
  renderChurn();
  renderHosts(); renderRunners();
  renderFilterSummary();
  void loadLeaseMetadata();
  const query = el('search').value.trim().toLowerCase(), agentQuery = el('agent-filter').value.trim().toLowerCase();
  const shown = agent => role === 'all' ? el('services').checked || !services.includes(agent.role) : agent.role === role;
  const named = agent => (agent.agent_id + '\n' + display(agent.agent_id)).toLowerCase().includes(agentQuery);
  const fleet = agents.filter(listed);
  const filtered = fleet.filter(agent => ownerShown(agent) && shown(agent) && doingShown(agent) && (!outdated || versionState(agent.client_version).old) && named(agent) && matches([agent, display(agent.agent_id), held(agent)], query));
  const seenValue = agent => Date.parse(agent.last_seen) || 0;
  const sortValue = agent => sort === 'last_seen' ? seenValue(agent) : sort === 'role' ? agent.role : display(agent.agent_id);
  // Issue #199: the Live leases order puts agents with live leases first, then the others by last seen.
  const compare = (a, b) => {
    if (sort === 'leases') return Math.sign(held(a).length) - Math.sign(held(b).length) || seenValue(a) - seenValue(b);
    const av = sortValue(a), bv = sortValue(b);
    return typeof av === 'number' ? av - bv : av.localeCompare(bv);
  };
  filtered.sort((a, b) => {
    const result = compare(a, b);
    return direction * result || a.agent_id.localeCompare(b.agent_id);
  });
  renderOwners();
  recipients();
  count('fleet-heading', 'Fleet', filtered.length, fleet.length);
  const fleetKey = [fullDetails, latestRelease, filtered.map(agent => [agent.agent_id, display(agent.agent_id), agent.owner, agent.role, shortTime(agent.last_seen), stateOf(agent), statusKey(agent), agent.streams, agent.client_version, preflightText(agent), held(agent).map(leaseShown), doingOf(agent)])];
  const drawFleet = sectionChanged('fleet', fleetKey);
  if (drawFleet) el('fleet').replaceChildren();
  for (const agent of drawFleet ? filtered : []) {
    const row = document.createElement('tr'); row.className = 'fleet-row' + (held(agent).length ? ' fleet-busy' : '');
    row.title = agent.agent_id; row.dataset.anchor = agent.agent_id;
    // A kept row shows the newest snapshot of its agent.
    const current = () => agents.find(item => item.agent_id === agent.agent_id) || agent;
    // Issue #149: only a click or Enter opens the card; hover and focus do not, so a wheel scroll over the rows changes nothing.
    row.onclick = () => { const now = current(); setStatus(display(now.agent_id) + ' | Agent ID: ' + now.agent_id + ' | Role: ' + now.role); openProfile(now); };
    const name = text('td', display(agent.agent_id));
    // Issue #238: sessions that share one agent name (one gh-<id>) show their stream count.
    if (Number.isSafeInteger(agent.streams) && agent.streams > 1) {
      const warn = text('span', agent.streams + ' sessions use this name'); warn.className = 'name-warn'; name.append(warn);
    }
    row.append(name);
    if (fullDetails) row.append(text('td', agent.owner || 'Unknown'));
    const roleCell = text('td', agent.role); roleTip(roleCell, agent.role); row.append(roleCell);
    const seen = document.createElement('td'); seen.append(time(agent.last_seen, true)); row.append(seen);
    if (stateOf(agent)) { const state = text('span', stateOf(agent)); state.className = 'live-state live-' + stateOf(agent); seen.append(state); }
    // Issue #265: the last preflight result of the agent and its age.
    const preflight = preflightTag(agent); if (preflight) seen.append(preflight);
    row.append(statusCell(agent));
    const cell = document.createElement('td'), group = groupLeases(held(agent));
    for (const lease of group.order) cell.append(agedLease(lease, group.grouped.has(lease)));
    row.append(doingCell(agent), cell, versionCell(agent));
    (fullDetails ? ['agent', 'owner', 'role', 'seen', 'status', 'doing', 'leases', 'version'] : ['agent', 'role', 'seen', 'status', 'doing', 'leases', 'version']).forEach((name, index) => { row.children[index].className = 'col-' + name; });
    (fullDetails ? ['Agent', 'Owner', 'Role', 'Last seen', 'Status', 'Doing', 'Live leases', 'Version'] : ['Agent', 'Role', 'Last seen', 'Status', 'Doing', 'Live leases', 'Version']).forEach((label, index) => row.children[index].setAttribute('data-label', label));
    row.tabIndex = 0;
    row.onkeydown = event => { if (event.target === row && (event.key === 'Enter' || event.key === ' ')) { event.preventDefault(); row.onclick(); } };
    el('fleet').append(row);
  }
  const expandedLeases = new Set(Array.from(el('leases').children).filter(node => node.open).map(node => node.dataset.key));
  const filteredLeases = leases.filter(lease => matches(lease, query));
  count('leases-heading', 'Leases', filteredLeases.length, leases.length);
  const drawLeases = sectionChanged('leases', [repository, filteredLeases.map(lease => [leaseShown(lease), display(holder(lease)), leaseExpiry(lease.expires_ms), lease.expires_ms === undefined ? null : timeLabel(lease.expires_ms)])]);
  if (drawLeases) el('leases').replaceChildren();
  const leaseGroup = groupLeases(drawLeases ? filteredLeases : []);
  for (const lease of leaseGroup.order) {
    const card = document.createElement('details'); card.className = 'card lease-card';
    card.dataset.key = lease.key; card.dataset.anchor = lease.key; card.open = expandedLeases.has(lease.key);
    const summary = document.createElement('summary');
    card.title = holder(lease);
    summary.append(agedLease(lease, leaseGroup.grouped.has(lease)));
    const expiry = leaseExpiry(lease.expires_ms);
    const expiryNode = text('span', ' · ' + expiry.text); expiryNode.className = 'lease-expiry ' + expiry.tone;
    card.append(summary, text('p', display(holder(lease)) + ' · Agent ID: ' + holder(lease)), expiryNode);
    if (lease.expires_ms !== undefined) card.append(text('span', ' · expires '), time(lease.expires_ms));
    el('leases').append(card);
  }
  const expanded = new Set(expandedMessages(el('messages')));
  const threads = messageThreads(query);
  const filteredMessages = threads.flat();
  count('messages-heading', 'Recent messages', filteredMessages.length, messages.length);
  const receiptOf = message => typeof receiptText === 'function' ? receiptText(message) : '';
  const drawMessages = sectionChanged('messages', [repository, threads.map(thread => thread.map(message => [message.seq, display(message.from), display(message.to), timeLabel(message.ts), receiptOf(message), message.kind === 'lease' && typeof message.lease?.key === 'string' ? prNumber(message.lease.key, typeof message.channel === 'string' ? message.channel : repository) : null]))]);
  if (drawMessages) el('messages').replaceChildren();
  const messageCard = message => {
    const card = document.createElement('details'); card.className = 'card';
    card.dataset.seq = String(message.seq); card.open = expanded.has(String(message.seq));
    const summary = document.createElement('summary');
    const meta = text('span', '#' + message.seq + ' · ' + localTime(message.ts) + display(message.from) + ' → ' + display(message.to) + ' · ' + (message.kind === 'command' ? 'Command · ' : ''));
    meta.title = message.from + ' → ' + message.to;
    meta.className = 'muted'; meta.append(time(message.ts));
    const body = document.createElement('span'); body.className = 'message-body';
    if (message.kind === 'lease' && message.lease && typeof message.lease.key === 'string') {
      const verbs = {take: 'took', release: 'released', expire: 'expired', renew: 'renewed'};
      body.append(text('span', (verbs[message.lease.op] || String(message.lease.op)) + ' '), leaseLink(message.lease.key, typeof message.channel === 'string' ? message.channel : repository, message.lease.pr));
      if (typeof message.lease.reason === 'string') body.append(text('span', ' - ' + message.lease.reason));
    } else body.append(messageBody(String(message.body ?? '')));
    if (typeof message.from !== 'string' || message.from === 'all' || !/^[a-z0-9][a-z0-9._-]{0,63}$/.test(message.from)) {
      summary.append(text('p', 'Warning: the stored sender is not a valid agent id.'));
    }
    summary.append(meta, text('span', ' · '), body);
    const receipt = text('p', receiptOf(message)); receipt.className = 'muted';
    card.append(summary, receipt, jsonDetails(message)); return card;
  }
  for (const thread of drawMessages ? threads : []) {
    const card = messageCard(thread[0]); card.dataset.anchor = String(thread[0].seq);
    for (const reply of thread.slice(1)) card.append(messageCard(reply));
    el('messages').append(card);
  }
  updateNavCounts(filtered.length, filteredLeases.length);
  el('mobile-sort').value = sort + ':' + (direction === 1 ? 'asc' : 'desc');
  for (const key of sorts) {
    el('sort-' + key).parentElement.setAttribute('aria-sort', sort === key ? direction === 1 ? 'ascending' : 'descending' : 'none');
  }
  el('outdated').setAttribute('aria-pressed', String(outdated));
  el('retired').setAttribute('aria-pressed', String(retired));
  el('gone').setAttribute('aria-pressed', String(gone));
  const goneCount = agents.filter(goneHidden).length;
  el('gone').textContent = goneCount ? 'Gone (' + goneCount + ')' : 'Gone';
  for (const value of roles) el('role-' + value).setAttribute('aria-pressed', String(role === value));
  renderDoingChips();
}
const update = () => { saveView(); render(); };
el('mobile-sort').onchange = () => {
  const [key, order] = el('mobile-sort').value.split(':');
  if (sorts.includes(key) && ['asc', 'desc'].includes(order)) { sort = key; direction = order === 'asc' ? 1 : -1; update(); }
  else render();
};
for (const key of sorts) el('sort-' + key).onclick = () => {
  direction = sort === key ? -direction : 1; sort = key; update();
};
for (const value of roles) el('role-' + value).onclick = () => { role = value; update(); };
el('outdated').onclick = () => { outdated = !outdated; update(); };
el('retired').onclick = () => { retired = !retired; update(); };
el('gone').onclick = () => { gone = !gone; update(); };
el('search').oninput = update; el('agent-filter').oninput = update; el('services').onchange = update;
el('clear-search').onclick = () => { el('search').value = ''; update(); el('search').focus(); };
el('clear-agent').onclick = () => { el('agent-filter').value = ''; update(); el('agent-filter').focus(); };
el('clear-filters').onclick = () => { el('search').value = ''; el('agent-filter').value = ''; role = 'all'; doing = 'all'; outdated = false; retired = false; gone = false; selectedOwner = ''; el('services').checked = false; update(); };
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
el('reset-view').onclick = event => {
  event.preventDefault();
  if (busy || pending) { setStatus('Wait for the request or retry the pending message before reset.'); return; }
  try { for (const key of ['coor.console.view', 'coor.console.channel', 'coor.console.sections', 'coor.console.filters', 'theme']) localStorage.removeItem(key); } catch { /* Reset the current view even without storage. */ }
  resetSections(); setFilterDisclosure(); applyTheme('auto'); el('search').value = ''; el('agent-filter').value = ''; el('services').checked = false;
  role = 'all'; doing = 'all'; outdated = false; retired = false; gone = false; latestRelease = null; sort = 'leases'; direction = -1; selectedOwner = '';
  hideProfile();
  base = ''; after = 0; repository = ''; agents = []; agentsLoaded = false; leases = []; queueEntries = []; churn = []; hostGroups = []; hostHistory = {}; runnerState = null; aliases = []; messages = []; brokerTime = null;
  el('channel').value = ''; el('other').value = ''; el('other-label').hidden = false; updatedAt = null; updateClock();
  el('status').textContent = 'Select a channel.'; render();
};
loadView();
render();
setInterval(() => keepScroll(render), 60000);
`;
