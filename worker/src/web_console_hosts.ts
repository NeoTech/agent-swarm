// The Hosts box of the web console (NeoTech/agent-swarm#364): agents grouped by opaque host label, the newest snapshot, stale and flag marks, and small history charts; WHATWG DOM and SVG 1.1 APIs; data format in docs/protocol.md, section 29.

/** The Hosts box. It is hidden when no agent sent a host snapshot. */
export const hostsBox = `<details id="section-hosts" class="console-section" open hidden><summary><h2 id="hosts-heading">Hosts (0)</h2></summary><div id="hosts-list" class="card" aria-label="Host snapshots"></div></details>`;

/** Definitions only: the page puts this script before the view script, so the first render has them. */
export const webConsoleHosts = String.raw`
let hostGroups = [], hostHistory = {};
// The broker sends the groups; an older broker sends none. Each view is checked before use.
const validHostView = view => view && typeof view.agent_id === 'string' && typeof view.host === 'string' && Number.isSafeInteger(view.cores) && typeof view.stale === 'boolean' && Array.isArray(view.flags) && Number.isFinite(view.age_ms);
const validHostGroup = group => group && typeof group.host === 'string' && Array.isArray(group.agents);
const hostValue = (value, unit) => Number.isFinite(value) ? String(value) + unit : '-';
function hostAge(ms) {
  const minutes = Math.floor(ms / 60000);
  return minutes < 1 ? 'now' : minutes < 120 ? minutes + ' min ago' : Math.floor(minutes / 60) + ' h ago';
}
// One small line chart of one value over the kept history: one series, one axis from zero, a text title for hover and screen readers.
function hostSpark(points, key, name, unit, top) {
  const values = points.map(point => point && Number.isFinite(point[key]) ? point[key] : null);
  const known = values.filter(value => value !== null);
  const box = document.createElement('span'); box.className = 'host-spark';
  if (known.length === 0) { box.append(text('span', name + ' -')); return box; }
  const high = Math.max(top || 0, ...known, 1e-9), width = 96, height = 24, step = values.length > 1 ? width / (values.length - 1) : 0;
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 ' + width + ' ' + height); svg.setAttribute('width', String(width)); svg.setAttribute('height', String(height));
  svg.setAttribute('role', 'img');
  const last = known[known.length - 1], summary = name + ': now ' + last + unit + ', low ' + Math.min(...known) + unit + ', high ' + Math.max(...known) + unit + ' (' + known.length + ' snapshots)';
  svg.setAttribute('aria-label', summary);
  const title = document.createElementNS('http://www.w3.org/2000/svg', 'title'); title.textContent = summary; svg.append(title);
  const coords = values.map((value, index) => value === null ? null : (index * step).toFixed(1) + ',' + (height - 2 - (value / high) * (height - 4)).toFixed(1)).filter(Boolean);
  const line = document.createElementNS('http://www.w3.org/2000/svg', 'polyline');
  line.setAttribute('points', coords.join(' ')); line.setAttribute('class', 'host-line');
  svg.append(line);
  box.append(text('span', name + ' '), svg);
  return box;
}
// Issue #374: the usage windows of a sub. A window absent from the list is not in the tool profile (na); one with no percent has no reading (-).
const USAGE_WINDOW_NAMES = ['session_5h', 'week', 'week_model'];
const validWindow = item => item && USAGE_WINDOW_NAMES.includes(item.window) && (item.percent === null || (Number.isFinite(item.percent) && item.percent >= 0 && item.percent <= 100));
const windowLabel = item => item.window === 'session_5h' ? '5h' : item.window === 'week' ? 'wk' : 'wk ' + (typeof item.model === 'string' ? item.model : 'model');
// The highest window and its name (wk 99%); local for a host with no window; the old single usage value from an older broker.
function hostUsage(view) {
  if (Array.isArray(view.windows) && view.windows.length === 0) return 'local';
  const known = (Array.isArray(view.windows) ? view.windows : []).filter(item => validWindow(item) && item.percent !== null);
  if (known.length > 0) { const top = known.reduce((a, b) => b.percent > a.percent ? b : a); return windowLabel(top) + ' ' + top.percent + '%'; }
  return view.usage && Number.isFinite(view.usage.percent) ? String(view.usage.tool) + ' ' + view.usage.percent + '%' : '-';
}
// Every window: 5h na, wk 99%, wk fable 34%. null when the view has no window list.
function hostWindows(view) {
  if (!Array.isArray(view.windows) || view.windows.length === 0) return null;
  const items = view.windows.filter(validWindow), parts = [];
  for (const name of USAGE_WINDOW_NAMES) {
    const of = items.filter(item => item.window === name);
    if (of.length === 0) parts.push((name === 'session_5h' ? '5h' : 'wk' + (name === 'week_model' ? ' model' : '')) + ' na');
    for (const item of of) parts.push(windowLabel(item) + ' ' + (item.percent === null ? '-' : item.percent + '%'));
  }
  return parts.join(', ');
}
function hostRow(view) {
  const row = document.createElement('div'); row.className = 'host-agent' + (view.stale ? ' host-stale' : ''); row.dataset.agent = view.agent_id;
  const usage = hostUsage(view), windows = hostWindows(view);
  row.append(text('strong', display(view.agent_id)), text('span', ' · load ' + hostValue(view.load_1m, '') + '/' + view.cores + ' · mem ' + hostValue(view.memory_free_mb, ' MB') + ' · disk ' + hostValue(view.disk_free_mb, ' MB') + ' · builds ' + hostValue(view.builds, '') + '/' + hostValue(view.build_limit, '') + ' · runner ' + (view.runner || '-') + ' · usage ' + usage + ' · capacity ' + (view.capacity || '-') + ' · ' + hostAge(view.age_ms)));
  for (const flag of view.flags.filter(flag => typeof flag === 'string')) {
    const badge = text('span', flag); badge.className = 'host-flag host-flag-' + flag;
    badge.title = flag === 'stale' ? 'This snapshot is old: it does not show the current host.' : 'Host flag: ' + flag;
    row.append(' ', badge);
  }
  if (windows !== null) { const detail = text('div', 'usage windows: ' + windows); detail.className = 'host-windows'; row.append(detail); }
  const points = Array.isArray(hostHistory[view.agent_id]) ? hostHistory[view.agent_id] : [];
  const charts = document.createElement('div'); charts.className = 'host-charts';
  charts.append(hostSpark(points, 'load_1m', 'load', '', view.cores * 2), hostSpark(points, 'memory_free_mb', 'free memory', ' MB', 0), hostSpark(points, 'usage_percent', 'usage', '%', 100));
  row.append(charts);
  return row;
}
function renderHosts() {
  const groups = hostGroups.filter(validHostGroup).map(group => ({host: group.host, agents: group.agents.filter(validHostView)})).filter(group => group.agents.length > 0);
  el('section-hosts').hidden = groups.length === 0;
  el('hosts-heading').textContent = 'Hosts (' + groups.length + ')';
  if (!sectionChanged('hosts', [repository, groups, hostHistory, groups.map(group => group.agents.map(view => display(view.agent_id)))])) return;
  el('hosts-list').replaceChildren();
  for (const group of groups) {
    const node = document.createElement('div'); node.className = 'host-group'; node.dataset.host = group.host;
    const stale = group.agents.every(view => view.stale), flags = new Set(group.agents.flatMap(view => view.flags));
    const head = text('h3', 'Host ' + group.host + (stale ? ' (stale)' : flags.has('overloaded') ? ' (overloaded)' : ''));
    node.append(head, ...group.agents.map(hostRow));
    el('hosts-list').append(node);
  }
}
`;

export const webConsoleHostsStyle = String.raw`
.host-group h3{font-size:14px;margin:6px 0 2px}
.host-agent{margin:2px 0 8px;font-size:13px}
.host-stale{color:var(--mut);font-style:italic}
.host-flag{display:inline-block;white-space:nowrap;font-size:11px;font-weight:700;border:1px solid currentColor;border-radius:10px;padding:1px 6px;color:var(--lease-amber)}
.host-flag-stale{color:var(--mut)}
.host-windows{font-size:12px;color:var(--mut)}
.host-charts{display:flex;flex-wrap:wrap;gap:12px;font-size:11px;color:var(--mut)}
.host-spark{display:inline-flex;align-items:center;gap:4px}
.host-line{fill:none;stroke:currentColor;stroke-width:2;stroke-linejoin:round;stroke-linecap:round}
`;
