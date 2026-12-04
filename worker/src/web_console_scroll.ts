// Scroll anchoring of console redraws with WHATWG DOM and CSSOM View (getBoundingClientRect, scrollBy); issues #149 and #296.
export const webConsoleScroll = String.raw`
const FIELD_TAGS = ['INPUT', 'TEXTAREA', 'SELECT'];
function onScreen(node) {
  if (!node || typeof node === 'string' || node.isConnected === false || typeof node.getBoundingClientRect !== 'function') return null;
  const box = node.getBoundingClientRect();
  return box.bottom > box.top && box.bottom > 0 && box.top < window.innerHeight ? box : null;
}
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
// Issue #296: the anchor is, in this order, the focused field, the Send form when the user scrolled to it,
// the first visible row (#149), then the first visible page section. The old scrollY is the last choice:
// with no anchor on the screen it moved the Send form when the content above it changed.
function scrollAnchor() {
  if (typeof window === 'undefined' || typeof window.scrollBy !== 'function') return null;
  const active = document.activeElement;
  if (active && FIELD_TAGS.includes(active.tagName)) {
    const box = onScreen(active);
    // A redraw can replace the field (an inbox reply); the field that has the focus after the redraw takes its place.
    if (box) return {top: box.top, find: () => active.isConnected === false && FIELD_TAGS.includes(document.activeElement?.tagName) ? document.activeElement : active};
  }
  const send = el('section-send'), sendBox = onScreen(send);
  if (sendBox && sendBox.top < window.innerHeight / 2) return {top: sendBox.top, find: () => send};
  const row = rowAnchor();
  if (row) return row;
  for (const id of ['section-fleet', 'section-leases', 'section-messages', 'section-send', 'section-admin']) {
    const node = el(id), box = onScreen(node);
    if (box) return {top: box.top, find: () => node};
  }
  return null;
}
function keepScroll(draw) {
  const anchor = scrollAnchor(), y = typeof window === 'undefined' ? null : window.scrollY;
  draw();
  // After the redraw the anchor can be off the screen; only a detached or hidden anchor falls back to scrollY.
  const node = anchor && anchor.find();
  const box = node && node.isConnected !== false && typeof node.getBoundingClientRect === 'function' ? node.getBoundingClientRect() : null;
  if (box && box.bottom > box.top) {
    const shift = box.top - anchor.top;
    if (shift) window.scrollBy(0, shift);
  } else if (y !== null && typeof window.scrollTo === 'function' && window.scrollY !== y) window.scrollTo(0, y);
}
`;
