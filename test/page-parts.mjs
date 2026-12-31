// What the tests of the page share: its files, and a way to run parts of it without a browser.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import vm from "node:vm";

const ASSETS = new URL("../crates/jeo-bot-orch/assets/", import.meta.url);
/* These two are cut into parts. The server joins them by name, see page_files.rs. */
const PARTS = { "app.js": "app/", "app.css": "css/" };

// Git on Windows may check the files out with CRLF.
const read = (path) => readFileSync(new URL(path, ASSETS), "utf8").replaceAll("\r\n", "\n");

/* The parts of a file by their names. macOS may leave a .DS_Store there. */
const partsOf = (folder) => readdirSync(new URL(folder, ASSETS)).filter((file) => !file.startsWith(".")).sort().map((file) => folder + file);

export function asset(name) {
  return PARTS[name] ? partsOf(PARTS[name]).map(read).join("") : read(name);
}

/* The part in which the letter `at` of a joined file stands. */
export function partAt(name, at) {
  let end = 0;
  return PARTS[name] ? partsOf(PARTS[name]).find((part) => (end += read(part).length) > at) : name;
}

/* Just enough of a DOM node to build a card, read it and press its buttons. */
export class FakeNode {
  constructor(tag) {
    Object.assign(this, { tag, children: [], attributes: {}, listeners: {}, text: "", value: "", disabled: false, hidden: false });
  }
  get localName() { return this.tag; }
  get childNodes() { return this.children; }
  get classList() {
    const names = () => new Set((this.className ?? "").split(" ").filter(Boolean));
    const set = (name, on) => { const all = names(); all[on ? "add" : "delete"](name); this.className = [...all].join(" "); };
    return { add: (name) => set(name, true), remove: (name) => set(name, false), toggle: (name, on) => set(name, on ?? !names().has(name)), contains: (name) => names().has(name) };
  }
  get firstChild() { return this.children[0]; }
  get lastChild() { return this.children.at(-1); }
  get textContent() { return this.text + this.children.map((c) => c.textContent).join(""); }
  set textContent(value) { this.text = value; this.children = []; }
  appendChild(node) {
    node.parentNode?.removeChild(node);
    node.parentNode = this;
    this.children.push(node);
    return node;
  }
  replaceChild(node, old) {
    node.parentNode?.removeChild(node);
    node.parentNode = this;
    this.children[this.children.indexOf(old)] = node;
    old.parentNode = null;
  }
  removeChild(node) {
    this.children.splice(this.children.indexOf(node), 1);
    node.parentNode = null;
  }
  setAttribute(name, value) { this.attributes[name] = String(value); }
  getAttribute(name) { return this.attributes[name] ?? null; }
  removeAttribute(name) { delete this.attributes[name]; }
  insertBefore(node, next) {
    if (next === node) return node;
    // A node stands in one place: when it is moved it leaves the old one.
    node.parentNode?.removeChild(node);
    node.parentNode = this;
    this.children.splice(next ? this.children.indexOf(next) : this.children.length, 0, node);
    return node;
  }
  get nextSibling() { return this.parentNode?.children[this.parentNode.children.indexOf(this) + 1]; }
  addEventListener(type, run) { this.listeners[type] = run; }
  contains(node) { return this === node || this.children.some((c) => c.contains(node)); }
  focus() { FakeNode.focused = this; }
  click() { if (!this.disabled) return this.listeners.click(); }
  dispatchEvent(event) { this.listeners[event.type]?.(event); }
  remove() { this.parentNode?.removeChild(this); }
  all(test) { return [this, ...this.children].flatMap((n, i) => (i === 0 ? (test(n) ? [n] : []) : n.all(test))); }
  action(name) { return this.all((n) => n.attributes["data-action"] === name)[0]; }
}

/* Takes these functions out of app.js. What they call comes from `world`, or else only makes an empty node. */
export function pageParts(names, world, lang = "en") {
  const source = asset("app.js");
  const texts = {};
  const dicts = {};
  // A later block may replace a text of an earlier one, as in the page.
  for (const [, name] of source.matchAll(/^  const ((?:\w+_)?I18N) = \{$/gm)) {
    const from = source.indexOf(`  const ${name} = {`);
    dicts[name] = vm.runInNewContext(`${source.slice(from, source.indexOf("\n  };", from) + 5)}\n${name}`);
    Object.assign(texts, dicts[name][lang]);
  }
  const code = names.map((name) => {
    const from = source.search(new RegExp(`^  (async )?function ${name}\\(`, "m"));
    assert.ok(from >= 0, `app.js has no function ${name}`);
    return source.slice(from, source.indexOf("\n  }\n", from) + 5);
  });
  const stubs = {};
  for (const [, name] of source.matchAll(/^  (?:async )?function (\w+)\(/gm)) stubs[name] = () => new FakeNode("div");
  const context = vm.createContext({
    ...stubs,
    ...dicts,
    document: { createElement: (tag) => new FakeNode(tag), createDocumentFragment: () => new FakeNode("#fragment"), activeElement: null },
    t: (key) => { assert.ok(texts[key], `no text ${key}`); return texts[key]; },
    ...world
  });
  vm.runInContext(code.join("\n"), context);
  return { page: context, texts };
}

/* A `const` of the script that needs nothing else of it. */
export function pageConst(name) {
  const found = asset("app.js").match(new RegExp(`^  const ${name} = [\\s\\S]*?;$`, "m"));
  assert.ok(found, `app.js has no const ${name}`);
  return vm.runInNewContext(`${found[0]}\n${name}`);
}

export const BASICS = ["el", "clearNode", "safeStr", "tf", "makeButton"];
/* What takes tasks off the page. */
export const GONE = ["setBots", "dropTask", "isTaskGone"];

export const HANGUL = /[\uac00-\ud7a3]/;

/* The declarations of one CSS rule, the last one that has this selector and this indent. */
export function cssRule(selector, indent = "") {
  const css = asset("app.css");
  const from = css.lastIndexOf(`\n${indent}${selector} {\n`);
  assert.ok(from >= 0, `app.css has no rule ${selector}`);
  return css.slice(from, css.indexOf(`\n${indent}}`, from));
}
