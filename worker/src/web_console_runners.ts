// The Runners box of the web console (NeoTech/agent-swarm#304): the runner hosts, the live runners and the runners on GitHub with their labels; read-only; WHATWG DOM API; data format in docs/protocol.md, section 31.

/** The Runners box. It is hidden when the channel has no runner host and no runner. */
export const runnersBox = `<details id="section-runners" class="console-section" hidden><summary><h2 id="runners-heading">Runners (0)</h2></summary><div id="runners-list" class="card" aria-label="Runner hosts and runners"></div></details>`;

/** Definitions only: the page puts this script before the view script. Each value goes into the page as text. */
export const webConsoleRunners = String.raw`
let runnerState = null;
const runnerRows = key => {
  const rows = key === 'github' ? runnerState?.github?.runners : runnerState?.[key];
  return Array.isArray(rows) ? rows.filter(row => row && typeof row === 'object') : [];
};
const runnerLabels = labels => Array.isArray(labels) && labels.length ? labels.join(', ') : 'no label';
function renderRunners() {
  const hosts = runnerRows('hosts'), runners = runnerRows('runners').filter(row => row.state !== 'ended'), github = runnerRows('github');
  el('section-runners').hidden = hosts.length + runners.length + github.length === 0;
  el('runners-heading').textContent = 'Runners (' + (github.length || runners.length) + ')';
  if (!sectionChanged('runners', [repository, hosts, runners, github, hosts.map(row => display(String(row.host)))])) return;
  const lines = [];
  for (const row of hosts) lines.push(text('div', 'Host ' + display(String(row.host)) + ' · ' + row.state + ' · ' + runnerLabels([...(row.labels || []), ...(row.protected_labels || []).map(label => label + ' (protected)')])));
  for (const row of runners) lines.push(text('div', 'Runner ' + row.name + ' · ' + row.state + ' · ' + runnerLabels(row.labels)));
  for (const row of github) lines.push(text('div', 'GitHub ' + row.name + ' · ' + row.status + (row.busy ? ', busy' : '') + ' · ' + runnerLabels(row.labels)));
  el('runners-list').replaceChildren(...lines);
}
`;
