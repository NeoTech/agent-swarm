// Person-message alerts and explicit receipts using WHATWG DOM, Web Storage and Notifications APIs; issues #131 and #228.
/** The bell in the top bar (web_console_bar.ts). */
export const bellButton = `<button id="bell" title="Person messages" aria-expanded="false" aria-controls="inbox">🔔 0</button>`;

export const webConsoleInboxPanel = `
<section id="inbox" hidden aria-label="Person messages"><h2>Person messages</h2>
<p>Seen ✓ confirms that you saw a message. Opening a message does not send a confirmation.</p>
<p>Seen, all clears each unread message. If you can send messages, it also confirms each one.</p>
<button id="seen-all" disabled>Seen, all</button>
<button id="notifications">Enable browser notifications</button>
<label><input type="checkbox" id="stalled-bell" checked> Ring when an agent becomes stalled</label><div id="inbox-messages"></div></section>
<div id="toasts" aria-live="polite"></div>`;

export const webConsoleInbox = String.raw`
let viewer = '';
let inboxScope = '', readMessages = new Set(), announced = new Set(), dismissed = new Set();
const receiptRequests = new Map(), replyDrafts = new Map();
// Issue #627: the open list shows each message, so a toast with the same text does not stand below it.
let notificationsEnabled = false, inboxOpen = false;
// The bell counts only marks that a client cannot forge (#232): a console sender (the broker sets operator for a
// GitHub session; tokens cannot use the web-console prefix) or notify, which only worker and up can set (#228).
// Each role can set human: true, so the flag alone does not ring the bell.
const personMessage = message => message.kind === 'msg' && (message.notify === true || Boolean(message.operator) || /^web-console[:.-]/.test(message.from));
// A stored message can still have the legacy colon sender of the same console user (#130).
const isViewer = id => viewer !== '' && (id === viewer || id === viewer.replace(/^web-console-/, 'web-console:'));
// Issue #387: an agent that changes to stalled rings once. The first snapshot of a channel only sets the start state; an
// agent that stays stalled does not ring again; an older broker sends no stalled, so nothing rings. Default: on, as the person bell.
let agentsLoaded = false, stalledKnown = null, stallAlerts = new Set(), stalledBell = true;
function stallSwitchKey() { return 'coor.console.stalledbell'; }
function noteStalled() {
  // Only a received snapshot of this channel sets the start state; the empty list after a channel switch does not.
  if (!agentsLoaded) return;
  const now = new Set(agents.filter(agent => agent.status && agent.status.stalled === true).map(agent => agent.agent_id));
  if (stalledKnown && stalledBell) for (const id of now) if (!stalledKnown.has(id)) stallAlerts.add(id);
  for (const id of [...stallAlerts]) if (!now.has(id)) stallAlerts.delete(id);
  // A toast click or the switch removes the alert, not the key: forget the key of each agent that is not stalled now.
  for (const key of [...announced]) if (typeof key === 'string' && key.startsWith('stalled:') && !now.has(key.slice(8))) announced.delete(key);
  stalledKnown = now;
}
function inboxKey() { return 'coor.console.unread.' + repository + '.' + viewer; }
function saveRead() {
  try { localStorage.setItem(inboxKey(), JSON.stringify([...readMessages].slice(-2000))); } catch { /* The current session still works. */ }
}
function showMessage(message, scope = inboxScope) {
  if (scope !== inboxScope) { setStatus('This notification is from a different channel. Open its channel to read it.'); return; }
  readMessages.add(message.seq); dismissed.add(message.seq); saveRead();
  el('search').value = ''; render();
  // A reply card is nested in its thread card: open each card on the path.
  const path = parent => {
    for (const node of Array.from(parent.children || [])) {
      if (typeof node === 'string') continue;
      if (node.dataset?.seq === String(message.seq)) return [node];
      const inner = path(node);
      if (inner.length) return [node, ...inner];
    }
    return [];
  };
  const cards = path(el('messages'));
  for (const node of cards) if (node.tagName === 'DETAILS') node.open = true;
  cards.at(-1)?.scrollIntoView?.({block: 'center'});
}
function receiptText(message) {
  const acks = messages.filter(item => item.kind === 'ack' && item.reply_to === message.seq);
  if (acks.length) return acks.map(item => 'seen by ' + display(item.from) + ' · ' + new Date(item.ts).toLocaleString()).join('\n');
  return isViewer(message.from) && personMessage(message) && Date.now() - Date.parse(message.ts) >= 30 * 60000 ? 'not seen yet' : '';
}
// One request for each message and kind: a retry keeps its nonce, so the broker stores it one time.
function inboxRequest(message, kind, body) {
  const key = base + ':' + message.seq + ':' + kind;
  let request = receiptRequests.get(key);
  if (!request) {
    request = {payload: {kind, body, to: message.from, reply_to: message.seq, nonce: crypto.randomUUID()}, busy: false, done: false};
    receiptRequests.set(key, request);
  }
  return request;
}
function postRequest(request) {
  return call('/messages', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify(request.payload)});
}
function markRead(message) { readMessages.add(message.seq); dismissed.add(message.seq); saveRead(); }
function ackDone(message) {
  return messages.some(item => item.kind === 'ack' && item.reply_to === message.seq && isViewer(item.from)) || receiptRequests.get(base + ':' + message.seq + ':ack')?.done === true;
}
function inboxMessages() {
  return messages.filter(message => personMessage(message) && !isViewer(message.from) && (message.to === 'all' || isViewer(message.to))).slice().reverse();
}
// Issue #627: the same as Seen ✓ on each unread card, oldest first. A refusal (for example the send rate) stops it:
// the messages before it stay seen, and the next press continues. A login that cannot send only clears the bell.
async function seenAll() {
  if (busy) { setStatus('The page is busy. Press Seen, all again.'); return; }
  const unread = inboxMessages().filter(message => !readMessages.has(message.seq)).reverse();
  if (!unread.length) return;
  if (!inboxWritable) { for (const message of unread) markRead(message); renderInbox(); return; }
  busy = true; el('seen-all').disabled = true;
  let done = 0;
  try {
    for (const message of unread) {
      if (!ackDone(message)) { const request = inboxRequest(message, 'ack', ''); await postRequest(request); request.done = true; }
      markRead(message); done++;
    }
  } catch (error) { setStatus(error.message + '. ' + done + ' of ' + unread.length + ' messages are seen. Press Seen, all to continue.'); }
  finally { busy = false; }
  if (done === unread.length) await refresh();
  renderInbox();
}
async function inboxSend(message, kind, body, button) {
  if (busy) return;
  const key = base + ':' + message.seq + ':' + kind;
  const request = inboxRequest(message, kind, body);
  if (request.busy || request.done) return;
  request.busy = true; busy = true; button.disabled = true;
  try {
    await postRequest(request);
    request.done = true;
    if (kind === 'ack') markRead(message);
    // Issue #296: a sent reply changes no part of the inbox key, so force the redraw that empties the field.
    // Else a second Reply press sends the same text again as a new message. A failed send keeps the text.
    else { receiptRequests.delete(key); replyDrafts.delete(key); drawn.delete('inbox'); }
    busy = false;
    await refresh(); renderInbox();
  } catch (error) { setStatus(error.message + '. Press the button to retry.'); }
  finally { busy = false; request.busy = false; button.disabled = request.done && kind === 'ack'; }
}
function renderInbox() {
  const scope = repository + ':' + viewer;
  if (scope !== inboxScope) {
    inboxScope = scope; announced = new Set(); dismissed = new Set(); readMessages = new Set(); stalledKnown = null; stallAlerts = new Set();
    try {
      const saved = JSON.parse(localStorage.getItem(inboxKey()) || '[]');
      if (Array.isArray(saved)) readMessages = new Set(saved.filter(Number.isSafeInteger));
    } catch { /* Invalid storage leaves all messages unread. */ }
  }
  const inbox = inboxMessages();
  const unread = inbox.filter(message => !readMessages.has(message.seq));
  if (inboxOpen) for (const message of unread) dismissed.add(message.seq);
  el('seen-all').disabled = unread.length === 0;
  noteStalled();
  const count = unread.length + stallAlerts.size;
  el('bell').textContent = '🔔 ' + count;
  document.title = (count ? '(' + count + ') ' : '') + 'coor console';
  el('toasts').replaceChildren();
  for (const id of stallAlerts) {
    const toast = text('button', display(id) + ' is stalled');
    toast.onclick = () => { stallAlerts.delete(id); renderInbox(); };
    el('toasts').append(toast);
    if (!announced.has('stalled:' + id)) {
      announced.add('stalled:' + id);
      if (notificationsEnabled && typeof Notification !== 'undefined' && Notification.permission === 'granted') {
        try { new Notification('coor console', {body: display(id) + ' is stalled'}); }
        catch { setStatus('Browser notification is unavailable.'); }
      }
    }
  }
  for (const message of unread) {
    // A message that this person marked as seen in a different tab or browser gets no toast here.
    if (!dismissed.has(message.seq) && !ackDone(message)) {
      const toast = text('button', display(message.from) + ': ' + message.body);
      toast.onclick = () => showMessage(message); el('toasts').append(toast);
    }
    if (!announced.has(message.seq)) {
      announced.add(message.seq);
      if (notificationsEnabled && typeof Notification !== 'undefined' && Notification.permission === 'granted') {
        try { const notice = new Notification('coor console', {body: display(message.from) + ': ' + message.body}); notice.onclick = () => showMessage(message, scope); }
        catch { setStatus('Browser notification is unavailable.'); }
      }
    }
  }
  // Issue #296: the reply fields are drawn again only when the inbox changes. A new field would lose the focus,
  // close the phone keyboard and cut an IME input. A redraw gives the focus back after the card is in the page.
  const pendingReply = message => receiptRequests.get(base + ':' + message.seq + ':msg')?.payload.body ?? null;
  if (!sectionChanged('inbox', [scope, inboxWritable, inbox.map(message => [message.seq, display(message.from), message.ts, message.body, receiptText(message), ackDone(message), pendingReply(message)])])) return;
  const active = document.activeElement, typing = active?.tagName === 'INPUT' && /^Reply to message /.test(active.getAttribute?.('aria-label') || '') ? {label: active.getAttribute('aria-label'), start: active.selectionStart, end: active.selectionEnd} : null;
  let restore = null;
  el('inbox-messages').replaceChildren();
  for (const message of inbox) {
    // Issue #627: the list has the messages to this person and to all, so each card says which one it is.
    const card = text('article', display(message.from) + ' · ' + (message.to === 'all' ? 'to everyone' : 'to you') + ' · ' + new Date(message.ts).toLocaleString()); card.className = 'card';
    const jump = text('button', String(message.body)); jump.onclick = () => showMessage(message); card.append(jump);
    const receipts = text('p', receiptText(message)); receipts.className = 'muted'; card.append(receipts);
    if (inboxWritable) {
      const seen = text('button', 'Seen ✓');
      seen.disabled = ackDone(message);
      seen.onclick = () => { void inboxSend(message, 'ack', '', seen); };
      const replyKey = base + ':' + message.seq + ':msg';
      const reply = document.createElement('input'); reply.maxLength = 1000; reply.setAttribute('aria-label', 'Reply to message ' + message.seq);
      reply.value = replyDrafts.get(replyKey) || ''; reply.oninput = () => replyDrafts.set(replyKey, reply.value);
      reply.disabled = receiptRequests.has(replyKey);
      if (reply.disabled) reply.value = receiptRequests.get(replyKey).payload.body;
      const send = text('button', 'Reply'); send.onclick = () => { if (reply.value.trim()) void inboxSend(message, 'msg', reply.value, send); };
      card.append(seen, reply, send);
      if (typing?.label === reply.getAttribute('aria-label') && !reply.disabled) restore = reply;
    }
    el('inbox-messages').append(card);
  }
  if (restore) {
    restore.focus({preventScroll: true});
    if (Number.isInteger(typing.start) && Number.isInteger(typing.end)) restore.setSelectionRange(typing.start, typing.end);
  }
}
function setupInbox() {
  el('bell').onclick = () => {
    const panel = el('inbox'); panel.hidden = !panel.hidden; el('bell').setAttribute('aria-expanded', String(!panel.hidden));
    // Issue #438: the bell is in the sticky bar, so a person can press it while the panel is above the screen.
    if (!panel.hidden) panel.scrollIntoView?.({block: 'nearest'});
    inboxOpen = !panel.hidden; renderInbox();
  };
  el('seen-all').onclick = () => { void seenAll(); };
  try { stalledBell = localStorage.getItem(stallSwitchKey()) !== 'off'; } catch { /* The default is on. */ }
  el('stalled-bell').checked = stalledBell;
  el('stalled-bell').onchange = () => {
    stalledBell = el('stalled-bell').checked;
    if (!stalledBell) stallAlerts.clear();
    try { localStorage.setItem(stallSwitchKey(), stalledBell ? 'on' : 'off'); } catch { /* The page keeps the choice. */ }
    renderInbox();
  };
  el('notifications').onclick = () => { void (async () => {
    if (typeof Notification === 'undefined') { setStatus('Browser notifications are unavailable.'); return; }
    try { notificationsEnabled = await Notification.requestPermission() === 'granted'; el('notifications').textContent = notificationsEnabled ? 'Browser notifications enabled' : 'Enable browser notifications'; }
    catch { setStatus('Browser notification permission is unavailable.'); }
  })(); };
}
`;
