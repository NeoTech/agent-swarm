// Browser lease metadata from GitHub REST issues/rate-limit docs and WHATWG Fetch/Web Storage APIs.
export const webConsoleGithub = String.raw`
const githubCache = new Map();
const GITHUB_TTL = 10 * 60 * 1000;
const githubPauseKey = 'coor.github.pause';
let githubLoading = false, githubPause = 0;
function githubRead(key) {
  try { return JSON.parse(localStorage.getItem(key) || 'null'); } catch { return null; }
}
function githubWrite(key, value) {
  try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* Memory cache still works. */ }
}
function leaseTarget(lease, repo = repository) {
  const key = lease.key;
  if (key === 'review') return repoParts(repo) && Number.isSafeInteger(lease.pr) && lease.pr > 0 ? repo.toLowerCase() + '/issues/' + lease.pr : null;
  const issue = /^issue:([1-9][0-9]*)$/.exec(key);
  const pr = /^file:(.+)\/pr-([1-9][0-9]*)$/.exec(key);
  if (!issue && !pr) return null;
  const target = issue ? repo : pr[1].includes('/') ? pr[1] : repo.split('/')[0] + '/' + pr[1];
  if (!repoParts(target)) return null;
  return target.toLowerCase() + '/issues/' + (issue ? issue[1] : pr[2]);
}
function githubData(value) {
  if (!value || typeof value.title !== 'string' || !Array.isArray(value.labels)) return null;
  return {title: value.title, labels: value.labels.filter(label => label && typeof label.name === 'string').map(label => ({
    name: label.name, color: typeof label.color === 'string' && /^[a-f0-9]{6}$/i.test(label.color) ? label.color : null
  }))};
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
  const node = document.createElement('span');
  node.append(key === 'review' && leaseTarget(lease) ? link(key, repository, lease.pr, 'pull') : leaseLink(key));
  const target = leaseTarget(lease), data = target && githubCached(target)?.data;
  if (!data) return node;
  const title = text('span', data.title); title.className = 'github-title'; title.title = data.title;
  node.append(text('span', ' · '), title);
  const priority = name => /^P[1-9]$/.test(name) ? Number(name.slice(1)) : 10;
  for (const label of [...data.labels].sort((a, b) => priority(a.name) - priority(b.name))) {
    const chip = text('span', label.name); chip.className = 'github-label';
    if (label.color) {
      chip.style.backgroundColor = '#' + label.color;
      const rgb = [0, 2, 4].map(offset => parseInt(label.color.slice(offset, offset + 2), 16));
      chip.style.color = rgb[0] * 0.299 + rgb[1] * 0.587 + rgb[2] * 0.114 > 150 ? '#000' : '#fff';
    }
    node.append(text('span', ' '), chip);
  }
  return node;
}
async function loadLeaseMetadata() {
  const savedPause = githubRead(githubPauseKey);
  if (Number.isFinite(savedPause)) githubPause = Math.max(githubPause, savedPause);
  if (githubLoading || Date.now() < githubPause) return;
  githubLoading = true;
  let changed = false;
  const attempted = new Set();
  try {
    while (Date.now() >= githubPause) {
      const target = leases.map(lease => leaseTarget(lease)).find(target => target && !attempted.has(target) && !githubCached(target));
      if (!target) break;
      attempted.add(target);
      let data = null;
      try {
        const response = await fetch('https://api.github.com/repos/' + target, {
          credentials: 'omit', referrerPolicy: 'no-referrer', redirect: 'error',
          headers: {Accept: 'application/vnd.github+json'}, signal: AbortSignal.timeout(10000)
        });
        if (response.status === 403 || response.status === 429) {
          const reset = Number(response.headers.get('x-ratelimit-reset')) * 1000;
          const retry = response.headers.get('retry-after');
          const retryTime = retry === null ? 0 : /^\d+$/.test(retry) ? Date.now() + Number(retry) * 1000 : Date.parse(retry);
          githubPause = Math.max(Date.now() + 60000, Number.isFinite(reset) ? reset : 0, Number.isFinite(retryTime) ? retryTime : 0);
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
    if (changed) render();
  }
}
`;
