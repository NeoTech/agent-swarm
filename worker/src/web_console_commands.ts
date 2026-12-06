// Command templates and reply threads from docs/protocol.md; WHATWG DOM APIs render all input as text.
export const webConsoleCommands = String.raw`
const commandTemplates = ['review #<N>', 'pause <agent>', 'resume <agent>', 'status', 'metrics <agent>', 'update all'];
function composerCommand(body) {
  const parts = body.trim().split(/\s+/), cmd = parts.shift();
  if (cmd === 'status' && parts.length === 0) return {cmd, args: []};
  if (cmd === 'review' && parts.length === 1 && /^#?[1-9][0-9]*$/.test(parts[0]) && Number.isSafeInteger(Number(parts[0].replace(/^#/, ''))))
    return {cmd, args: [parts[0].replace(/^#/, '')]};
  // Issue #364: ask one agent for a fresh host snapshot.
  if (['pause', 'resume', 'metrics'].includes(cmd) && parts.length === 1 && /^[a-z0-9][a-z0-9._-]{0,63}$/.test(parts[0]))
    return {cmd, args: parts};
  // The update order (#274): the broker accepts it only from the full console login or an admin token.
  if (['update', 'UPDATE'].includes(cmd) && parts.length === 1 && /^(all|[a-z0-9][a-z0-9._-]{0,63})$/.test(parts[0]))
    return {cmd: 'update', args: parts};
  return null;
}
function expandedMessages(parent) {
  return Array.from(parent.children).filter(node => typeof node !== 'string').flatMap(node => [
    ...(node.tagName === 'DETAILS' && node.open ? [node.dataset.seq] : []),
    ...expandedMessages(node)
  ]);
}
function messageThreads(query) {
  const bySeq = new Map(messages.map(message => [message.seq, message]));
  const root = message => {
    const seen = new Set([message.seq]);
    while (bySeq.has(message.reply_to) && message.reply_to < message.seq && !seen.has(message.reply_to)) {
      seen.add(message.reply_to); message = bySeq.get(message.reply_to);
    }
    return message.seq;
  };
  const groups = new Map();
  for (const message of messages) {
    const key = root(message);
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(message);
  }
  // Issue #227: the newest thread is first; a thread ranks by its newest message. A thread keeps its own order (parent first, then replies).
  const newest = thread => Math.max(...thread.map(message => message.seq));
  return [...groups.values()]
    .filter(thread => thread.some(message => matches([message, display(message.from), display(message.to)], query)))
    .sort((a, b) => newest(b) - newest(a));
}
`;
