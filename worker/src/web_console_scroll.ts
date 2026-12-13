// Scroll anchoring of console redraws with WHATWG DOM and CSSOM View (getBoundingClientRect, scrollBy); issues #149 and #296.
export const webConsoleScroll = String.raw`
const FIELD_TAGS = ['INPUT', 'TEXTAREA', 'SELECT'];
function onScreen(node) {
  if (!node || typeof node === 'string' || node.isConnected === false || typeof node.getBoundingClientRect !== 'function') return null;
  const box = node.getBoundingClientRect();
  return box.bottom > box.top && box.bottom > 0 && box.top < window.innerHeight ? box : null;
}
const typingField = node => ['send-mode', 'to', 'template', 'body'].some(id => el(id) === node) || /^Reply to message /.test(node.getAttribute?.('aria-label') || '');
function rowAnchor() {
  for (const id of ['fleet', 'leases', 'messages']) {
    for (const node of Array.from(el(id).children)) {
      if (typeof node === 'string' || !node.dataset?.anchor) continue;
      const box = onScreen(node), key = node.dataset.anchor;
      if (box) return {top: box.top, find: () => Array.from(el(id).children).find(item => typeof item !== 'string' && item.dataset?.anchor === key)};
    }
  }
  return null;
}
// Issue #296: the anchor is, in this order, the focused Send or reply field and the Send form when the user is at
// them (their top in the upper half of the screen; on a phone the keyboard covers the lower half), the first
// visible row (#149), the focused field or the first visible page section. The old scrollY is the last choice:
// with no anchor on the screen it moved the Send form when the content above it changed.
// Issue #438: the first snapshot of a channel fills an empty page. Only a focused Send or reply field anchors it:
// the empty Send form is then in the upper half of the screen, and anchoring it scrolled Fleet out of view.
function scrollAnchor(first) {
  if (typeof window === 'undefined' || typeof window.scrollBy !== 'function') return null;
  const upper = box => box.top < window.innerHeight / 2;
  // A focused filter field does not anchor (#149 keeps the rows): only a field of the Send form or an inbox reply does.
  const active = document.activeElement;
  const fieldBox = active && FIELD_TAGS.includes(active.tagName) && typingField(active) ? onScreen(active) : null;
  // A redraw can replace the field (an inbox reply); the field that has the focus after the redraw takes its place.
  const field = fieldBox && {top: fieldBox.top, find: () => {
    if (active.isConnected !== false) return active;
    const now = document.activeElement;
    return now && FIELD_TAGS.includes(now.tagName) && typingField(now) ? now : null;
  }};
  if (first) return field || null;
  if (field && upper(fieldBox)) return field;
  const send = el('section-send'), sendBox = onScreen(send);
  if (sendBox && upper(sendBox)) return {top: sendBox.top, find: () => send};
  const row = rowAnchor();
  if (row || field) return row || field;
  for (const id of ['section-fleet', 'section-leases', 'section-messages', 'section-send', 'section-admin']) {
    const node = el(id), box = onScreen(node);
    if (box) return {top: box.top, find: () => node};
  }
  return null;
}
function keepScroll(draw, first = false) {
  const anchor = scrollAnchor(first), y = typeof window === 'undefined' ? null : window.scrollY;
  draw();
  // After the redraw the anchor can be off the screen; only a detached or hidden anchor falls back to scrollY.
  const node = anchor && anchor.find();
  const box = node && node.isConnected !== false && typeof node.getBoundingClientRect === 'function' ? node.getBoundingClientRect() : null;
  if (box && box.bottom > box.top) {
    const shift = box.top - anchor.top;
    if (shift) window.scrollBy(0, shift);
  } else if (y !== null && typeof window.scrollTo === 'function' && window.scrollY !== y) window.scrollTo(0, y);
}
// Issue #296: the status line is above the page sections; a new status text keeps the screen position.
function setStatus(value) { keepScroll(() => { el('status').textContent = value; }); }
`;
