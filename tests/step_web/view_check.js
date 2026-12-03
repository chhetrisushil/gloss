"use strict";
// Checks the step page's view (src/step/web/view.js) on a small fake document.
//   node view_check.js <data.json> <states.json> <page.html> [model.js] [view.js]
// Part 1 mounts view.js as a module on a hand-made data. Part 2 mounts it on the case's data and
// walks every position forwards and back. Part 3 runs the written page's own scripts the way a
// browser does (model.js, then view.js, in one context with a `document` and no `module`) and
// walks the same way. states.json is the Rust model's state at every position.
const assert = require("assert");
const fs = require("fs");
const path = require("path");
const vm = require("vm");
const web = path.join(__dirname, "..", "..", "src", "step", "web");

// The attribute names the view may set; any other name is a failure.
const NAMES = new Set(["class", "id", "type", "min", "max", "value", "title", "hidden",
  "aria-label", "data-line", "data-feature"]);
const camel = (name) => name.slice(5).replace(/-(.)/g, (_, c) => c.toUpperCase());

// Gives `node` addEventListener and dispatch. A dispatched event goes to the node, then up its
// parent chain (the page's document last), as a browser's bubbling events do.
function listen(node) {
  node.handlers = {};
  node.addEventListener = (type, fn) => { (node.handlers[type] = node.handlers[type] || []).push(fn); };
  node.dispatch = (type, init = {}) => {
    let stopped = false;
    const event = { type, target: node, key: undefined, defaultPrevented: false,
      preventDefault() { event.defaultPrevented = true; },
      stopPropagation() { stopped = true; }, ...init };
    for (let n = node; n && !stopped; n = n.parent) {
      event.currentTarget = n;
      (n.handlers[type] || []).slice().forEach((fn) => fn(event));
    }
    return event;
  };
}

function token(c) {
  if (c === "" || /\s/.test(c)) throw new SyntaxError("bad class token: " + JSON.stringify(c));
  return c;
}

function element(tag) {
  const el = { tag, attrs: {}, children: [], parent: null, dataset: {}, value: "", max: "",
    scrolled: [] };
  // As in a browser: reading gives the text of the element and its descendants; writing drops
  // the children and sets the text.
  let own = "";
  Object.defineProperty(el, "textContent", {
    get: () => own + el.children.map((c) => c.textContent).join(""),
    set: (v) => { el.children.length = 0; own = String(v); } });
  const names = () => (el.attrs.class || "").split(/\s+/).filter(Boolean);
  const put = (list) => { el.attrs.class = list.join(" "); };
  el.setAttribute = (k, v) => {
    assert.ok(NAMES.has(k), "attribute name not fixed: " + k);
    el.attrs[k] = String(v);
    if (k.startsWith("data-")) el.dataset[camel(k)] = String(v);
  };
  el.getAttribute = (k) => (k in el.attrs ? el.attrs[k] : null);
  Object.defineProperty(el, "className", { get: () => el.attrs.class || "",
    set: (v) => { el.attrs.class = v; } });
  el.classList = {
    add: (c) => { if (!names().includes(token(c))) put(names().concat(c)); },
    remove: (c) => put(names().filter((x) => x !== token(c))),
    contains: (c) => names().includes(c),
    toggle: (c, force) => {
      const on = force === undefined ? !names().includes(token(c)) : !!force;
      if (on) el.classList.add(c); else el.classList.remove(c);
      return on;
    },
  };
  el.appendChild = (c) => { c.parent = el; el.children.push(c); return c; };
  listen(el);
  el.scrollIntoView = (opts) => { el.scrolled.push(opts); };
  el.querySelector = (sel) => {
    const m = /^#(.+)$|^\.(.+)$|^\[(data-[a-z-]+)(?:="?([^"\]]*)"?)?\]$/.exec(sel);
    assert.ok(m, "selector not supported: " + sel);
    const hit = (n) => (m[1] !== undefined ? n.attrs.id === m[1] : m[2] !== undefined ?
      n.classList.contains(m[2]) : m[3] in n.attrs && (m[4] === undefined || n.attrs[m[3]] === m[4]));
    const find = (n) => {
      for (const c of n.children) { if (hit(c)) return c; const f = find(c); if (f) return f; }
      return null;
    };
    return find(el);
  };
  // Markup can only be written through these; the view must never touch them.
  for (const name of ["innerHTML", "outerHTML", "insertAdjacentHTML"]) {
    Object.defineProperty(el, name, { set() { throw new Error("markup written: " + name); },
      get() { throw new Error("markup read: " + name); } });
  }
  return el;
}

function fakeDocument(dataText) {
  const app = element("div");
  const doc = { createElement: element, getElementById: (id) => {
    if (id === "app") return app;
    if (id === "gloss-data") return { textContent: dataText };
    const found = app.querySelector("#" + id);
    if (!found) throw new Error("unexpected id " + id);
    return found;
  } };
  listen(doc);
  app.parent = doc;
  return { app, doc };
}

// The five elements the view makes, after checking they carry text and only fixed attributes.
function parts(app) {
  assert.deepStrictEqual(app.children.map((c) => c.tag), ["p", "p", "button", "button", "ol"]);
  const [label, caption, back, next, source] = app.children;
  for (const c of [label, caption, back, next]) assert.deepStrictEqual(Object.keys(c.attrs), ["class"]);
  assert.deepStrictEqual(Object.keys(source.attrs), ["class", "id"]);
  assert.strictEqual(app.querySelector("#source"), source);
  assert.deepStrictEqual([back.textContent, next.textContent], ["back", "next"]);
  return { label, caption, back, next, source };
}

// Checks the rendered text at position p; `states` is the Rust model's dump per position.
function verify(p, p0, data, states) {
  const { label, caption, source } = p0;
  assert.strictEqual(label.textContent, "step " + p + " of " + data.steps.length, "label");
  assert.strictEqual(caption.textContent, p === 0 ? "" : data.steps[p - 1].c, "caption");
  // P4: the cursor's line is current; every open frame but start waits on its call line.
  const state = states.states[p];
  const current = state.cursor[0];
  const waiting = state.frames.slice(1).map((f) => f.c);
  assert.strictEqual(source.children.length, data.source.length, "one row per source line");
  source.children.forEach((row, i) => {
    const [no, code] = row.children;
    assert.deepStrictEqual([no.textContent, code.textContent], [String(i + 1), data.source[i]],
      "row " + (i + 1) + " text");
    const want = ["row"].concat(waiting.includes(i + 1) ? ["waiting"] : [],
      i + 1 === current ? ["current"] : []);
    const got = row.attrs.class.split(" ").sort();
    assert.deepStrictEqual(got, want.sort(),
      "row " + (i + 1) + " classes (current " + current + ", waiting " + waiting + ")");
  });
  // The rows are made once and redrawn in place: the same elements at every position.
  const rows = source.children.slice();
  if (p0.rows === undefined) p0.rows = rows;
  rows.forEach((row, i) => assert.ok(row === p0.rows[i], "row " + (i + 1) + " is rebuilt"));
  // Each render scrolls exactly the current row, once, and no other row.
  const now = rows.map((row) => row.scrolled.length);
  const before = p0.scrolls || rows.map(() => 0);
  const want = now.map((_, i) => before[i] + (i + 1 === current ? 1 : 0));
  assert.deepStrictEqual(now, want, "scrollIntoView calls per row");
  p0.scrolls = now;
  const mine = rows[current - 1];
  // JSON text, because an object made inside the page's vm context has another prototype.
  if (mine) assert.strictEqual(JSON.stringify(mine.scrolled[mine.scrolled.length - 1]),
    '{"block":"nearest"}', "scroll");
}

// Walks forwards over every position, one more next at the end, then back to 0 and one more back.
function walk(app, data, states) {
  assert.strictEqual(states.states.length, data.steps.length + 1, "one state per position");
  const p0 = parts(app);
  const at = (p) => {
    try { verify(p, p0, data, states); } catch (e) {
      throw new Error("view differs at position " + p + ": " + e.message);
    }
  };
  const last = data.steps.length;
  at(0);
  for (let p = 1; p <= last; p++) { p0.next.dispatch("click"); at(p); }
  p0.next.dispatch("click");
  at(last);
  for (let p = last - 1; p >= 0; p--) { p0.back.dispatch("click"); at(p); }
  p0.back.dispatch("click");
  at(0);
}

const step = (c) => ({ c, l: 1, d: 0, ch: [] });
const hostile = "<b>x</b>";

function moduleCheck(GlossModel, GlossView) {
  const data = { title: "t", source: ["feature start"], features: [{ name: "start", line: 1 }],
    tables: [], steps: [step("one"), step(hostile)] };
  const { app, doc } = fakeDocument("");
  assert.ok(!("write" in doc));
  GlossView.mount(doc, GlossModel, data);
  const { label, caption, back, next } = parts(app);
  const texts = () => [label.textContent, caption.textContent];
  const click = (b) => b.dispatch("click");
  assert.deepStrictEqual(texts(), ["step 0 of 2", ""]);
  click(next);
  assert.deepStrictEqual(texts(), ["step 1 of 2", "one"]);
  click(next);
  assert.deepStrictEqual(texts(), ["step 2 of 2", hostile]);
  click(next);
  assert.deepStrictEqual(texts(), ["step 2 of 2", hostile]);
  click(back);
  assert.deepStrictEqual(texts(), ["step 1 of 2", "one"]);
  click(back);
  click(back);
  assert.deepStrictEqual(texts(), ["step 0 of 2", ""]);
}

// The fake document behaves as a browser's does where a later task will rely on it.
function fakeCheck() {
  const { app, doc } = fakeDocument("");
  const ul = element("ul"), li = element("li");
  li.textContent = "a";
  ul.appendChild(li);
  app.appendChild(ul);
  assert.strictEqual(ul.textContent, "a");
  ul.textContent = "b";
  assert.deepStrictEqual([ul.children.length, ul.textContent, li.parent], [0, "b", ul]);
  for (const bad of ["", "a b"]) assert.throws(() => li.classList.add(bad), SyntaxError);
  const seen = [];
  doc.addEventListener("keydown", (e) => { seen.push([e.type, e.key, e.target]); e.preventDefault(); });
  const e = ul.dispatch("keydown", { key: "ArrowRight" });
  assert.deepStrictEqual(seen, [["keydown", "ArrowRight", ul]]);
  assert.ok(e.defaultPrevented);
  assert.ok(doc.dispatch("keydown", { key: "x" }).defaultPrevented);
  assert.strictEqual(seen.length, 2);
}

function pageWalk(file, data, states) {
  const html = fs.readFileSync(file, "utf8");
  const open = '<script type="application/json" id="gloss-data">';
  const from = html.indexOf(open) + open.length;
  assert.ok(from > open.length, "a data block");
  const dataText = html.slice(from, html.indexOf("</script>", from));
  const scripts = html.split("<script>").slice(1).map((s) => s.slice(0, s.indexOf("</script>")));
  assert.strictEqual(scripts.length, 2, "two plain scripts: model.js and view.js");
  const { app, doc } = fakeDocument(dataText);
  // A browser has structuredClone, which the model needs; a bare vm context does not.
  const context = vm.createContext({ document: doc, structuredClone });
  for (const code of scripts) vm.runInContext(code, context);
  assert.deepStrictEqual(JSON.parse(dataText), data, "the page carries the case's data");
  walk(app, data, states);
}

function main() {
  const [dataFile, statesFile, page, modelFile, viewFile] = process.argv.slice(2);
  assert.ok(dataFile && statesFile && page,
    "usage: view_check.js <data.json> <states.json> <page.html> [model.js] [view.js]");
  const GlossModel = require(path.resolve(modelFile || path.join(web, "model.js")));
  const GlossView = require(path.resolve(viewFile || path.join(web, "view.js")));
  const read = (f) => JSON.parse(fs.readFileSync(f, "utf8"));
  const data = read(dataFile), states = read(statesFile);
  fakeCheck();
  moduleCheck(GlossModel, GlossView);
  const { app, doc } = fakeDocument("");
  GlossView.mount(doc, GlossModel, data);
  walk(app, data, states);
  pageWalk(page, data, states);
  console.log("view ok");
}

main();
