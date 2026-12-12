// The client kind of each live stream in the web Fleet (NeoTech/agent-swarm#463), with WHATWG DOM APIs; the TUI has the same rule (cli/src/client_kind.rs) and both test schema/console-view-cases.json.
export const webConsoleClients = String.raw`
function clientLabel(client) {
  if (!client || typeof client !== 'object') return 'unknown';
  if (client.kind === 'monitor' || client.kind === 'agent-run') return client.kind;
  if (client.kind !== 'wrap') return 'unknown';
  return 'wrap (' + (typeof client.tool === 'string' ? client.tool : 'no tool') + ', nudges ' + (client.nudges === true ? 'on' : 'off') + ')';
}
// One label for each kind, in the order of the broker. An agent with no live stream has no label.
function clientsText(agent) {
  const labels = [];
  for (const client of Array.isArray(agent.clients) ? agent.clients : []) {
    const label = clientLabel(client);
    if (!labels.includes(label)) labels.push(label);
  }
  return labels.join(', ');
}
function clientTag(agent) {
  const label = clientsText(agent);
  if (!label) return null;
  const tag = text('span', label); tag.className = 'client-kind';
  tag.title = 'The client of each live stream. Only coor wrap types a direct message into the tool.';
  return tag;
}
`;

export const webConsoleClientsStyle = ".client-kind{display:block;color:var(--mut);font-size:12px}";
