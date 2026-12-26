// The Hosts section of the web console (NeoTech/agent-swarm#364, #438): one folded card for each machine (opaque host label) with its agents, the newest snapshot, stale and flag marks, and small history charts; WHATWG DOM and SVG 1.1 APIs; data format in docs/protocol.md, section 29.

/** The Hosts section, folded until the user opens it. It is hidden when no agent sent a host snapshot. */
export const hostsBox = `<details id="section-hosts" class="console-section" hidden><summary><h2 id="hosts-heading">Hosts</h2></summary><div id="hosts-list" aria-label="Host snapshots"></div></details>`;

/** Definitions only: the page puts this script before the view script, so the first render has them. */
export const webConsoleHosts = String.raw`
let hostGroups = [], hostHistory = {};
// The broker sends the groups; an older broker sends none. Each view is checked before use.
const validHostView = view => view && typeof view.agent_id === 'string' && typeof view.host === 'string' && Number.isSafeInteger(view.cores) && typeof view.stale === 'boolean' && Array.isArray(view.flags) && Number.isFinite(view.age_ms);
const validHostGroup = group => group && typeof group.host === 'string' && Array.isArray(group.agents);
// Issue #438: a size in GB or TB (10^9 and 10^12 bytes): two digits below 10, else a whole number.
function hostSize(mb) {
  const tb = mb >= 999500, value = mb / (tb ? 1e6 : 1e3);
  return String(value < 10 ? Number(value.toPrecision(2)) : Math.round(value)) + (tb ? ' TB' : ' GB');
}
function hostAge(ms) {
  const minutes = Math.floor(ms / 60000);
  return minutes < 1 ? 'now' : minutes < 120 ? minutes + ' min ago' : Math.floor(minutes / 60) + ' h ago';
}
// One small line chart of one value over the kept history: one series, one axis from zero, a text title for hover and screen readers. No known value: null.
function hostSpark(points, key, name, show, top) {
  const values = points.map(point => point && Number.isFinite(point[key]) ? point[key] : null);
  const known = values.filter(value => value !== null);
  if (known.length === 0) return null;
  const box = document.createElement('span'); box.className = 'host-spark';
  const high = Math.max(top || 0, ...known, 1e-9), width = 96, height = 24, step = values.length > 1 ? width / (values.length - 1) : 0;
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 ' + width + ' ' + height); svg.setAttribute('width', String(width)); svg.setAttribute('height', String(height));
  svg.setAttribute('role', 'img');
  const last = known[known.length - 1], summary = name + ': now ' + show(last) + ', low ' + show(Math.min(...known)) + ', high ' + show(Math.max(...known)) + ' (' + known.length + ' snapshots)';
  svg.setAttribute('aria-label', summary);
  const title = document.createElementNS('http://www.w3.org/2000/svg', 'title'); title.textContent = summary; svg.append(title);
  const coords = values.map((value, index) => value === null ? null : (index * step).toFixed(1) + ',' + (height - 2 - (value / high) * (height - 4)).toFixed(1)).filter(Boolean);
  const line = document.createElementNS('http://www.w3.org/2000/svg', 'polyline');
  line.setAttribute('points', coords.join(' ')); line.setAttribute('class', 'host-line');
  svg.append(line);
  box.append(text('span', name + ' '), svg);
  return box;
}
function hostCharts(...charts) {
  const shown = charts.filter(Boolean);
  if (shown.length === 0) return [];
  const box = document.createElement('div'); box.className = 'host-charts'; box.append(...shown);
  return [box];
}
// Issue #374: the usage windows of a sub. A window absent from the list is not in the tool profile; one with no percent has no reading.
const USAGE_WINDOW_NAMES = ['session_5h', 'week', 'week_model'];
const validWindow = item => item && USAGE_WINDOW_NAMES.includes(item.window) && (item.percent === null || (Number.isFinite(item.percent) && item.percent >= 0 && item.percent <= 100));
const windowLabel = item => item.window === 'session_5h' ? '5h' : item.window === 'week' ? 'wk' : 'wk ' + (typeof item.model === 'string' ? item.model : 'model');
// Issue #438: each window with a reading, the highest first (wk 99%, 5h 43%); local for a host with no window; the old single usage value from an older broker; '' without a reading.
function hostUsage(view) {
  if (Array.isArray(view.windows) && view.windows.length === 0) return 'local';
  const known = (Array.isArray(view.windows) ? view.windows : []).filter(item => validWindow(item) && item.percent !== null);
  if (known.length > 0) return known.sort((a, b) => b.percent - a.percent).map(item => windowLabel(item) + ' ' + item.percent + '%').join(', ');
  return view.usage && Number.isFinite(view.usage.percent) ? String(view.usage.tool) + ' ' + view.usage.percent + '%' : '';
}
const hostPoints = view => Array.isArray(hostHistory?.[view.agent_id]) ? hostHistory[view.agent_id] : [];
// Issue #438: the machine values of a group come one time, from its newest snapshot.
function hostMachine(group) {
  const views = [...group.agents].sort((a, b) => a.age_ms - b.age_ms), view = views[0];
  const stale = views.every(item => item.stale), fresh = stale ? views : views.filter(item => !item.stale);
  // The flags of the machine are those of the newest snapshot; the usage belongs to an agent, so one agent near its limit is sufficient.
  const flags = view.flags.filter(flag => typeof flag === 'string' && flag !== 'stale' && flag !== 'usage-near-limit');
  if (fresh.some(item => item.flags.includes('usage-near-limit'))) flags.push('usage-near-limit');
  if (stale) flags.push('stale');
  // Issue #677: the setting of the newest snapshot that has one, as the broker reads it (buildSetting, build_limit.ts). Only a number shows.
  const limit = views.find(item => item.build_limit !== null && item.build_limit !== undefined)?.build_limit;
  return {host: group.host, agents: group.agents, view, stale, flags, limit};
}
const buildsRunning = machine => Number.isFinite(machine.view.builds) && machine.view.builds > 0;
// Only a field with a value shows: no "builds 0/-" and no "runner none".
function hostFacts(machine) {
  const {view, limit} = machine, facts = [];
  if (Number.isFinite(view.load_1m)) facts.push('load ' + view.load_1m + '/' + view.cores);
  if (Number.isFinite(view.memory_free_mb)) facts.push(hostSize(view.memory_free_mb) + ' memory free');
  if (Number.isFinite(view.disk_free_mb)) facts.push(hostSize(view.disk_free_mb) + ' disk free');
  if (Number.isFinite(view.builds) && Number.isFinite(limit)) facts.push('builds ' + view.builds + '/' + limit);
  else if (buildsRunning(machine)) facts.push('builds ' + view.builds);
  if (view.runner === 'idle' || view.runner === 'busy') facts.push('runner ' + view.runner);
  return facts;
}
function hostFlags(flags) {
  return flags.map(flag => {
    const badge = text('span', flag); badge.className = 'host-flag host-flag-' + flag;
    badge.title = flag === 'stale' ? 'This snapshot is old: it does not show the current host.' : 'Host flag: ' + flag;
    return badge;
  });
}
// The own values of one agent: its usage, its capacity and the age of its snapshot.
function hostAgentRow(view) {
  const row = document.createElement('div'); row.className = 'host-agent' + (view.stale ? ' host-stale' : ''); row.dataset.agent = view.agent_id;
  const usage = hostUsage(view), facts = [];
  if (usage) facts.push('usage ' + usage);
  if (view.capacity) facts.push('capacity ' + view.capacity);
  facts.push(hostAge(view.age_ms));
  row.append(text('strong', display(view.agent_id)), text('span', ' · ' + facts.join(' · ')));
  const own = view.flags.filter(flag => flag === 'stale' || flag === 'usage-near-limit');
  for (const badge of hostFlags(own)) row.append(' ', badge);
  row.append(...hostCharts(hostSpark(hostPoints(view), 'usage_percent', 'usage', value => value + '%', 100)));
  return row;
}
function hostCard(machine, open) {
  const card = document.createElement('details'); card.className = 'card host-group' + (machine.stale ? ' host-stale' : ''); card.dataset.host = machine.host; card.open = open;
  const summary = document.createElement('summary'), names = text('span', machine.agents.map(view => display(view.agent_id) + (view.stale && !machine.stale ? ' (stale)' : '')).join(', '));
  names.className = 'host-names'; names.title = names.textContent;
  const facts = text('span', hostFacts(machine).join(' · ')); facts.className = 'host-facts';
  summary.append(text('strong', machine.host), names, facts, ...hostFlags(machine.flags));
  const points = hostPoints(machine.view);
  card.append(summary, ...hostCharts(hostSpark(points, 'load_1m', 'load', String, machine.view.cores * 2), hostSpark(points, 'memory_free_mb', 'free memory', hostSize, 0)), ...machine.agents.map(hostAgentRow));
  return card;
}
// Issue #438: the line of the folded section, for example "Hosts: 6 machines · 2 busy · 1 high load". A count of zero does not show. A stale machine counts only as stale.
function hostsSummary(machines) {
  const live = machines.filter(machine => !machine.stale), flagged = flag => live.filter(machine => machine.flags.includes(flag)).length;
  const counts = [
    [live.filter(machine => buildsRunning(machine) || machine.view.runner === 'busy').length, 'busy'],
    [flagged('overloaded'), 'high load'], [flagged('low-memory'), 'low memory'], [flagged('low-disk'), 'low disk'],
    [machines.length - live.length, 'stale'],
  ];
  return ['Hosts: ' + machines.length + (machines.length === 1 ? ' machine' : ' machines'), ...counts.filter(([count]) => count > 0).map(([count, word]) => count + ' ' + word)].join(' · ');
}
// Review of #443: the broker sorts the agents of a group by snapshot age, which changes at each heartbeat; the page sorts them by name.
const byAgentId = (a, b) => (a.agent_id < b.agent_id ? -1 : a.agent_id > b.agent_id ? 1 : 0);
// Review of #443: a redraw replaces the cards; the summary of the card that had the focus gets it back.
function focusedHost(list) {
  const active = document.activeElement;
  return active ? Array.from(list.children).find(card => card === active || card.children?.[0] === active)?.dataset.host : undefined;
}
function renderHosts() {
  const groups = hostGroups.filter(validHostGroup).map(group => ({host: group.host, agents: group.agents.filter(validHostView).sort(byAgentId)})).filter(group => group.agents.length > 0);
  const machines = groups.map(hostMachine);
  el('section-hosts').hidden = machines.length === 0;
  el('hosts-heading').textContent = hostsSummary(machines);
  // The text of an age changes one time in a minute; the age itself changes at each poll and is not in the key.
  const key = groups.map(group => [group.host, group.agents.map(view => [{...view, age_ms: hostAge(view.age_ms)}, display(view.agent_id)])]);
  if (!sectionChanged('hosts', [repository, key, hostHistory])) return;
  const list = el('hosts-list'), open = new Set(Array.from(list.children).filter(card => card.open).map(card => card.dataset.host));
  const focus = focusedHost(list);
  const fresh = machines.map(machine => hostCard(machine, open.has(machine.host)));
  list.replaceChildren(...fresh);
  if (focus !== undefined) fresh.find(card => card.dataset.host === focus)?.children[0]?.focus?.({preventScroll: true});
}
`;

export const webConsoleHostsStyle = String.raw`
.host-group{font-size:13px;margin:4px 0;padding:0 10px}
.host-group>summary{display:flex;flex-wrap:wrap;align-items:center;gap:0 12px;min-height:44px}
.host-group>summary::before{content:'▶';font-size:10px;color:var(--mut)}.host-group[open]>summary::before{content:'▼'}
.host-names{flex:1 1 12rem;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;color:var(--mut)}
.host-agent{margin:2px 0 8px}
.host-stale{color:var(--mut);font-style:italic}
.host-flag{display:inline-block;white-space:nowrap;font-size:11px;font-weight:700;border:1px solid currentColor;border-radius:10px;padding:1px 6px;color:var(--lease-amber)}
.host-flag-stale{color:var(--mut)}
.host-charts{display:flex;flex-wrap:wrap;gap:12px;font-size:11px;color:var(--mut);margin:2px 0 6px}
.host-spark{display:inline-flex;align-items:center;gap:4px}
.host-line{fill:none;stroke:currentColor;stroke-width:2;stroke-linejoin:round;stroke-linecap:round}
@media(max-width:700px){.host-group:not([open])>summary{display:flex;white-space:normal}}
`;
