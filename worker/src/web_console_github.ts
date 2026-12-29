// Browser lease metadata from GitHub REST issues/rate-limit docs and WHATWG Fetch/Web Storage APIs.
export const webConsoleGithub = String.raw`
const githubCache = new Map();
const GITHUB_TTL = 10 * 60 * 1000;
const githubPauseKey = 'coor.github.pause';
let githubLoading = false, githubPause = 0;
const LEASE_WORKFLOW_LABELS = ['claimed', 'in-review', 'blocked', 'merge-ready', 'needs-rework', 'conflicts', 'needs-maintainer', 'held-for-merge'];
function githubRead(key) {
  try { return JSON.parse(localStorage.getItem(key) || 'null'); } catch { return null; }
}
function githubWrite(key, value) {
  try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* Memory cache still works. */ }
}
// Issue #425: the pull request that a file: lease names, for example file:pr/<N> of the agent that drives PR N.
// It is a pull request of the channel repository, so it wins over a repository in the key.
function filePr(lease) {
  return lease.key.startsWith('file:') && Number.isSafeInteger(lease.pr) && lease.pr > 0 ? lease.pr : null;
}
function leaseTarget(lease, repo = repository) {
  const key = lease.key;
  if (key === 'review') return repoParts(repo) && Number.isSafeInteger(lease.pr) && lease.pr > 0 ? repo.toLowerCase() + '/issues/' + lease.pr : null;
  if (filePr(lease)) return repoParts(repo) ? repo.toLowerCase() + '/issues/' + lease.pr : null;
  const issue = /^issue:([1-9][0-9]*)$/.exec(key);
  const pr = /^file:(.+)\/pr-([1-9][0-9]*)$/.exec(key);
  if (!issue && !pr) return null;
  const target = issue ? repo : pr[1].includes('/') ? pr[1] : repo.split('/')[0] + '/' + pr[1];
  if (!repoParts(target)) return null;
  return target.toLowerCase() + '/issues/' + (issue ? issue[1] : pr[2]);
}
// Issue #263: the pull request that an issue lease names, for the Doing column.
function linkedPrTarget(lease, repo = repository) {
  return /^issue:[1-9][0-9]*$/.test(lease.key) && Number.isSafeInteger(lease.pr) && lease.pr > 0 && repoParts(repo) ? repo.toLowerCase() + '/issues/' + lease.pr : null;
}
// Issue #293: the issues that a PR body closes or names (schema/pr-lease-refs.json).
function prRefs(body) {
  const refs = [];
  if (typeof body !== 'string') return refs;
  for (const match of body.matchAll(/\b(?:close[sd]?|fix(?:e[sd])?|resolve[sd]?|refs?):?\s+#([1-9][0-9]{0,9})\b/gi)) {
    const number = Number(match[1]);
    if (!refs.includes(number)) refs.push(number);
    if (refs.length === 10) break;
  }
  return refs;
}
function githubData(value) {
  if (!value || typeof value.title !== 'string' || !Array.isArray(value.labels)) return null;
  // Issue #293: GitHub answers a PR number with a pull_request field; the cache keeps pr and refs.
  const pr = value.pr === true || (value.pull_request !== undefined && value.pull_request !== null);
  const refs = Array.isArray(value.refs) ? value.refs.filter(ref => Number.isSafeInteger(ref) && ref > 0).slice(0, 10) : prRefs(value.body);
  return {title: value.title, state: value.state === 'closed' ? 'closed' : 'open', pr, refs: pr ? refs : [], labels: value.labels.filter(label => label && typeof label.name === 'string').map(label => ({
    name: label.name, color: typeof label.color === 'string' && /^[a-f0-9]{6}$/i.test(label.color) ? label.color : null
  }))};
}
// Issue #293: the PR number of an issue:N lease when GitHub says that N is a pull request.
function prNumber(key, repo = repository) {
  const issue = /^issue:([1-9][0-9]*)$/.exec(key);
  if (!issue || !repoParts(repo)) return null;
  return githubCached(repo.toLowerCase() + '/issues/' + issue[1])?.data?.pr ? Number(issue[1]) : null;
}
// Issue #293: a PR lease follows the issue lease of the same holder that it references (the
// refs of its body or the pr of the issue lease). Returns the order and the grouped PR leases.
function groupLeases(list) {
  const grouped = new Set(), after = new Map();
  for (const lease of list) {
    const number = prNumber(lease.key);
    if (number === null) continue;
    const refs = githubCached(repository.toLowerCase() + '/issues/' + number)?.data?.refs || [];
    const anchor = list.find(other => other !== lease && holder(other) === holder(lease) && prNumber(other.key) === null &&
      /^issue:[1-9][0-9]*$/.test(other.key) && (refs.includes(Number(other.key.slice(6))) || other.pr === number));
    if (!anchor) continue;
    grouped.add(lease);
    after.set(anchor, [...(after.get(anchor) || []), lease]);
  }
  const order = [];
  for (const lease of list) if (!grouped.has(lease)) order.push(lease, ...(after.get(lease) || []));
  return {order, grouped};
}
function githubCached(target) {
  const key = 'coor.github.issue.' + target;
  const saved = githubCache.get(target) || githubRead(key);
  if (!saved || !Number.isFinite(saved.expires) || saved.expires <= Date.now() || saved.expires > Date.now() + GITHUB_TTL) return null;
  const entry = {expires: saved.expires, data: githubData(saved.data)};
  githubCache.set(target, entry);
  return entry;
}
function liveLeaseLink(lease) {
  const key = lease.key;
  const node = document.createElement('span'); node.className = 'lease-line';
  const target = leaseTarget(lease), data = target && githubCached(target)?.data;
  let keyNode = key === 'review' && leaseTarget(lease) ? link(key, repository, lease.pr, 'pull') : leaseLink(key, repository, lease.pr);
  // Issue #394: an issue lease that names a PR shows pr:<N> with its link also when GitHub data is missing.
  if (!data && linkedPrTarget(lease)) keyNode = link('pr:' + lease.pr, repository, lease.pr, 'pull');
  keyNode.className = 'lease-key'; keyNode.title = filePr(lease) ? key + ' · pull request ' + lease.pr : key; node.append(keyNode);
  const title = text('span', data?.title || ''); title.className = 'github-title'; title.title = data?.title || '';
  const chips = document.createElement('span'); chips.className = 'lease-chips';
  node.append(title, chips);
  if (!data) return node;
  node.title = data.title + '\nLabels: ' + data.labels.map(label => label.name).join(', ');
  const priority = data.labels.find(label => /^P[1-9?]$/.test(label.name));
  const workflow = data.labels.filter(label => LEASE_WORKFLOW_LABELS.includes(label.name)).slice(0, 2);
  for (const label of [...(priority ? [priority] : []), ...workflow]) {
    const chip = text('span', label.name); chip.className = 'github-label';
    if (label.color) {
      chip.style.backgroundColor = '#' + label.color;
      const rgb = [0, 2, 4].map(offset => {
        const value = parseInt(label.color.slice(offset, offset + 2), 16) / 255;
        return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
      });
      const luminance = rgb[0] * 0.2126 + rgb[1] * 0.7152 + rgb[2] * 0.0722;
      chip.style.color = luminance > 0.179 ? '#000' : '#fff';
    }
    chips.append(chip);
  }
  return node;
}
// Issue #394: say when a paused lookup tries again (the reset time of the limit).
function showGithubPause() {
  const note = el('github-status');
  if (!note) return;
  const paused = Date.now() < githubPause;
  note.hidden = !paused;
  note.textContent = paused ? 'GitHub data is paused by a rate limit. The next try is at ' + new Date(githubPause).toLocaleTimeString() + '.' : '';
}
async function loadLeaseMetadata() {
  const savedPause = githubRead(githubPauseKey);
  if (Number.isFinite(savedPause)) githubPause = Math.max(githubPause, savedPause);
  showGithubPause();
  if (githubLoading || Date.now() < githubPause) return;
  githubLoading = true;
  let changed = false;
  const attempted = new Set();
  try {
    while (Date.now() >= githubPause && !pageHidden()) {
      const target = leases.flatMap(lease => [leaseTarget(lease), linkedPrTarget(lease)]).find(target => target && !attempted.has(target) && !githubCached(target));
      if (!target) break;
      attempted.add(target);
      let data = null;
      try {
        // Issue #394: the broker reads GitHub once for all tabs (cache of a few minutes), so the per-IP limit of the browser does not apply.
        const response = await fetch('/console/github/' + target, {
          credentials: 'same-origin', referrerPolicy: 'no-referrer', redirect: 'error', signal: AbortSignal.timeout(10000)
        });
        if (response.status === 429) {
          let retryAt = 0;
          try { retryAt = Number((await response.json()).retry_at); } catch { /* Use the header or the minimum. */ }
          const retry = Number(response.headers.get('retry-after'));
          githubPause = Math.max(Date.now() + 60000, Number.isFinite(retryAt) ? retryAt : 0, Number.isFinite(retry) && retry > 0 ? Date.now() + retry * 1000 : 0);
          githubWrite(githubPauseKey, githubPause);
          break;
        }
        if (response.ok) data = githubData(await response.json());
      } catch { /* Public metadata is optional. Keep the plain lease key. */ }
      const entry = {expires: Date.now() + GITHUB_TTL, data};
      githubCache.set(target, entry); githubWrite('coor.github.issue.' + target, entry);
      changed = true;
    }
  } finally {
    githubLoading = false;
    showGithubPause();
    if (changed) keepScroll(render);
  }
}
`;
