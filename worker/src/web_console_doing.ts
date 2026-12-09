// The "Doing" column of the web console Fleet table (issue #263): one word for each agent from the broker leases, the queue entries and the browser GitHub reader; WHATWG DOM APIs.

/** The values of the Doing column, in display order. `issue?` is `issue` without GitHub data. */
export const DOING_VALUES = ["review", "fixup", "issue", "merge", "idle"] as const;

/** The Doing filter chips of the filter area: `all` and each value. */
export const doingChips = `<span>Doing</span><div class="role-chips" role="group" aria-label="Doing">${[
  "all",
  ...DOING_VALUES,
]
  .map((value) => `<button class="chip" id="doing-${value}" aria-pressed="${value === "all"}">${value}</button>`)
  .join("")}</div>`;

/** Definitions only: the page puts this script before the view script, so the first render has them. */
export const webConsoleDoing = String.raw`
const DOING_VALUES = ${JSON.stringify(DOING_VALUES)};
const DOING_ORDER = ['review', 'fixup', 'issue', 'issue?', 'merge', 'idle'];
// The labels of an open PR that mean "the author must fix it" (issue #263).
const FIXUP_LABELS = ['needs-rework', 'conflicts'];
let doing = 'all', queueEntries = [];
// A queue entry is a review slot or the merge lease of a base while it is active and not expired on the broker clock.
const activeEntry = entry => entry && entry.state === 'active' && typeof entry.agent === 'string' && Number.isSafeInteger(entry.pr) && entry.pr > 0 && typeof entry.expires_at === 'number' && entry.expires_at > (brokerTime ?? 0);
const linkedPr = lease => Number.isSafeInteger(lease.pr) && lease.pr > 0 ? lease.pr : null;
/** The Doing items of one agent: [{value, number, kind}], kind 'pull' or 'issues' for the link. */
function doingOf(agent) {
  const items = [];
  const add = (value, number, kind) => { if (!items.some(item => item.value === value && item.number === number)) items.push({value, number, kind}); };
  for (const entry of queueEntries) {
    if (entry?.agent === agent.agent_id && activeEntry(entry) && (entry.kind === 'review' || entry.kind === 'merge')) add(entry.kind, entry.pr, 'pull');
  }
  for (const lease of held(agent)) {
    const pr = linkedPr(lease);
    // The old review lock (docs/protocol.md, section 9) is also a review.
    if (lease.key === 'review') { add('review', pr, 'pull'); continue; }
    const issue = /^issue:([1-9][0-9]*)$/.exec(lease.key);
    if (!issue) continue; // A file: or coordinator: lease alone is not work.
    const number = Number(issue[1]);
    if (lease.kind === 'review' || lease.kind === 'fixup') { add(lease.kind, pr ?? number, pr ? 'pull' : 'issues'); continue; }
    // A work lease: the labels of its linked PR, or of the issue when the lease names no PR.
    const target = pr ? linkedPrTarget(lease) : leaseTarget(lease);
    const data = target ? githubCached(target)?.data : null;
    // Issue #394: a lease that names a PR is known work without GitHub data: the value is issue, with the same issue link as with data. The word issue? is for no PR and no data.
    if (!data) { add(pr ? 'issue' : 'issue?', number, 'issues'); continue; }
    const fixup = data.state !== 'closed' && data.labels.some(label => FIXUP_LABELS.includes(label.name));
    if (fixup) add('fixup', pr ?? number, pr ? 'pull' : 'issues'); else add('issue', number, 'issues');
  }
  if (!items.length) items.push({value: 'idle', number: null, kind: null});
  return items.sort((a, b) => DOING_ORDER.indexOf(a.value) - DOING_ORDER.indexOf(b.value));
}
const doingShown = agent => doing === 'all' || doingOf(agent).some(item => item.value.replace('?', '') === doing);
function doingCell(agent) {
  const cell = document.createElement('td');
  doingOf(agent).forEach((item, index) => {
    if (index) cell.append(text('span', ', '));
    const node = item.number ? link(item.value, repository, item.number, item.kind) : text('span', item.value);
    node.className = 'doing doing-' + (item.value === 'issue?' ? 'unknown' : item.value);
    if (item.value === 'issue?') node.title = 'No GitHub data for this issue now (rate limit or error).';
    cell.append(node);
  });
  return cell;
}
function renderDoingChips() {
  for (const value of ['all', ...DOING_VALUES]) el('doing-' + value).setAttribute('aria-pressed', String(doing === value));
}
`;

/** The chip handlers: the page puts this script after the view script, which defines `update`. */
export const webConsoleDoingSetup = String.raw`
for (const value of ['all', ...DOING_VALUES]) el('doing-' + value).onclick = () => { doing = value; update(); };
`;

export const webConsoleDoingStyle = String.raw`
th.col-doing{width:6.5rem}
#fleet td.col-doing{white-space:normal}
.doing{font-size:12px;font-weight:600}
.doing-idle{color:var(--mut);font-weight:400}
.doing-unknown{color:var(--lease-amber)}
@media(max-width:700px){#fleet td.col-doing{grid-column:1/-1}}
`;
