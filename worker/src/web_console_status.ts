// The Fleet "Status" column of NeoTech/agent-swarm#268: the loop state with its age and the last session result; WHATWG DOM (textContent only), the shared cases of schema/agent-status-cases.json.

/** The style of the Status cell. The cell keeps one line for each part; the title holds the full text. */
export const webConsoleStatusStyle = String.raw`
th.col-status{width:13rem}
.agent-status,.agent-result{display:block;overflow:hidden;text-overflow:ellipsis}
.agent-result{color:var(--mut);font-size:12px}
.status-stale{color:var(--mut);font-style:italic}
.status-stopped,.status-limited,.status-stalled{font-weight:600}
.status-stalled{color:var(--lease-red,#c0392b)}
@media(max-width:700px){#fleet td.col-status{grid-column:1/-1;white-space:normal}#fleet td.col-status:empty{display:none}}
`;

/** The script part. `statusTexts` is a pure function: the tests of the shared cases call it directly. */
export const webConsoleStatus = String.raw`
const STATUS_LABELS = {session: 'in session', sleeping: 'sleeping', limited: 'usage limit', stopped: 'stopped', waiting: 'waiting', ready: 'ready'};
function statusAge(ms) {
  const minutes = Math.max(0, Math.floor(ms / 60000));
  return minutes < 60 ? minutes + ' min' : Math.floor(minutes / 60) + ' h ' + (minutes % 60) + ' min';
}
// Issue #387: the prefix "stalled 34m: " or "stalled 2h 4m: ", counted from progress_at by the broker time; the same text as the TUI.
function stalledPrefix(status, now) {
  const progress = Date.parse(status.progress_at);
  if (status.stalled !== true || !Number.isFinite(progress)) return '';
  const minutes = Math.max(0, Math.floor((now - progress) / 60000));
  return 'stalled ' + (minutes < 60 ? minutes + 'm' : Math.floor(minutes / 60) + 'h ' + (minutes % 60) + 'm') + ': ';
}
// Issue #268: the same line and result as the TUI for each case of schema/agent-status-cases.json.
function statusTexts(status, now, clock) {
  if (!status || typeof status !== 'object') return {line: '', result: ''};
  const since = Date.parse(status.since), until = typeof status.until === 'string' ? Date.parse(status.until) : NaN;
  let line = '';
  if (Object.prototype.hasOwnProperty.call(STATUS_LABELS, status.state) && Number.isFinite(since)) {
    const note = typeof status.text === 'string' && status.text ? ': ' + status.text : '';
    const time = Number.isFinite(until) ? ' until ' + clock(until, now) : ' since ' + clock(since, now);
    line = stalledPrefix(status, now) + (status.stale === true ? 'stale: ' : '') + STATUS_LABELS[status.state] + note + time + ' (' + statusAge(now - since) + ')';
  }
  const result = typeof status.last_result === 'string' && status.last_result ? 'last: ' + status.last_result : '';
  return {line, result};
}
// The time zone of the viewer.
// A time on a different local day than the broker time also shows the date.
function statusClock(ms, now) {
  const date = new Date(ms), options = {hour: '2-digit', minute: '2-digit', hourCycle: 'h23'};
  if (date.toDateString() !== new Date(now).toDateString()) Object.assign(options, {month: 'short', day: '2-digit'});
  return date.toLocaleString([], options);
}
// Issue #420: one line for each stalled job of the agent: "stalled job build-1: log did not grow for 20 min" or "... ran past its limit of 60 min".
function jobLines(jobs) {
  if (!Array.isArray(jobs)) return [];
  return jobs.filter(job => job && job.stalled === true && typeof job.name === 'string').map(job =>
    'stalled job ' + job.name + ': ' + (job.reason === 'over_time' ? 'ran past its limit of ' + job.limit_min + ' min' : 'log did not grow for ' + job.stall_min + ' min'));
}
function statusKey(agent) {
  const {line, result} = statusTexts(agent.status, brokerTime ?? 0, statusClock);
  return line + '\n' + result + '\n' + jobLines(agent.jobs).join('\n');
}
function statusCell(agent) {
  const cell = document.createElement('td');
  const {line, result} = statusTexts(agent.status, brokerTime ?? 0, statusClock);
  if (line) {
    const state = text('span', line); state.className = 'agent-status status-' + (agent.status.stalled === true ? 'stalled' : agent.status.stale === true ? 'stale' : agent.status.state);
    cell.append(state);
  }
  if (result) { const last = text('span', result); last.className = 'agent-result'; cell.append(last); }
  const jobs = jobLines(agent.jobs);
  for (const job of jobs) { const row = text('span', job); row.className = 'agent-status status-stalled'; cell.append(row); }
  if (line || result || jobs.length) cell.title = [line, result, ...jobs].filter(Boolean).join('\n');
  return cell;
}
`;
