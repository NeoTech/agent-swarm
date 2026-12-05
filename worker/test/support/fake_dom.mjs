// Minimal WHATWG DOM element stand-in for console page tests; no browser or network.
export class Element {
  constructor(tag = "div") {
    this.tagName = tag.toUpperCase();
    this.children = [];
    this.attributes = {};
    this.dataset = {};
    this.value = "";
    this.style = {};
    this.parentElement = { setAttribute() {} };
    this.classList = { toggle() {}, add() {}, remove() {} };
  }
  set textContent(value) {
    this.children = [String(value)];
  }
  get textContent() {
    return this.children.map((child) => (typeof child === "string" ? child : child.textContent)).join("");
  }
  get childNodes() {
    return this.children;
  }
  append(...children) {
    this.children.push(...children);
  }
  appendChild(child) {
    this.append(child);
    return child;
  }
  replaceChildren(...children) {
    this.children = children;
  }
  setAttribute(name, value) {
    this.attributes[name] = String(value);
  }
  removeAttribute(name) {
    delete this.attributes[name];
  }
  getAttribute(name) {
    return this.attributes[name];
  }
  addEventListener(name, callback) {
    this["on" + name] = callback;
  }
  focus() {
    this.focused = true;
  }
  scrollIntoView() {
    this.scrolled = true;
  }
  setSelectionRange(start, end) {
    this.selectionStart = start;
    this.selectionEnd = end;
  }
  querySelectorAll(selector) {
    return descendants(this).filter((node) => node.tagName.toLowerCase() === selector);
  }
}
export function descendants(element) {
  return element.children
    .filter((child) => typeof child !== "string")
    .flatMap((child) => [child, ...descendants(child)]);
}
