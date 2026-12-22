// Console client version indicators for issue #132, using SemVer precedence and WHATWG DOM APIs.
export const webConsoleVersions = String.raw`
let latestRelease = null, outdated = false;
function versionState(value) {
  if (!value) return {label: 'unknown', tone: 'muted', old: false};
  if (/^[0-9]+\.[0-9]+\.[0-9]+-dev(?:\.|$)/.test(value)) return {label: 'dev', tone: 'muted', old: false};
  const core = version => /^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:[-+]|$)/.exec(version || '');
  const prerelease = version => version.split('+')[0].includes('-');
  const current = core(value), latest = core(latestRelease);
  let order = 0;
  if (current && latest) {
    for (let i = 1; i <= 3 && !order; i++) order = current[i].length - latest[i].length || current[i].localeCompare(latest[i]);
    if (!order && prerelease(value) && !prerelease(latestRelease)) order = -1;
  }
  const old = order < 0 && !prerelease(latestRelease);
  // Issue #275: the label drops the build metadata of the target, as coor who does.
  return {label: old ? 'update: v' + value + ' → v' + latestRelease.split('+')[0] : 'v' + value,
    tone: old ? current[1] !== latest[1] || current[2] !== latest[2] ? 'version-red' : 'version-amber' : '', old};
}
// Issue #199: a current, dev or unknown version shows nothing; only an outdated client gets the update mark.
function versionCell(agent) {
  const state = versionState(agent.client_version);
  const cell = document.createElement('td');
  if (state.old) {
    // Issue #532: a pin older than the target holds the agent back: an update does not help.
    const held = agent.pinned_version && versionState(agent.pinned_version).old;
    const chip = text('span', state.label + (held ? ' (pinned at v' + agent.pinned_version + ')' : ''));
    chip.className = 'chip ' + state.tone;
    chip.title = held ? 'Raise pinned_version in config.toml of the agent to update it.' : 'Run ' + String.fromCharCode(96) + 'coor self-update' + String.fromCharCode(96) + ' on that machine.';
    cell.append(chip);
  }
  // Issue #517: an agent whose recorded process read is behind the channel.
  if (agent.process_behind) {
    const behind = text('span', 'rules');
    behind.className = 'chip version-amber';
    const read = agent.process_read == null ? 'none' : String(agent.process_read);
    const channel = agent.process_version == null ? 'newer' : String(agent.process_version);
    behind.title = 'Process read ' + read + ' is behind channel version ' + channel + '. The agent re-reads the process files before its next lease.';
    cell.append(behind);
  }
  return cell;
}
`;
