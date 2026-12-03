// Console preflight status of each agent (NeoTech/agent-swarm#265), using WHATWG DOM APIs; the result format is in docs/protocol.md, section 25.
export const webConsolePreflightStyle = `.preflight{display:block;font-size:12px}.preflight-wait{color:var(--lease-amber)}.preflight-ready{color:var(--mut)}`;
export const webConsolePreflight = String.raw`
// The text of the last preflight result, for example "WAIT: no build slot (2 min ago)", or '' without a result.
function preflightText(agent) {
  const status = agent.preflight;
  if (!status || (status.result !== 'ready' && status.result !== 'wait')) return '';
  const what = status.result === 'wait' ? 'WAIT: ' + String(status.reason || 'unknown') : 'READY ' + String(status.level || 'full');
  return what + ' (' + timeLabel(status.at) + ')';
}
function preflightTag(agent) {
  const label = preflightText(agent);
  if (!label) return null;
  const node = text('span', label);
  node.className = 'preflight preflight-' + agent.preflight.result;
  node.title = 'Last coor preflight result' + (agent.preflight.retry ? '; retry after ' + agent.preflight.retry + ' s' : '');
  return node;
}
`;
