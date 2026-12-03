"use strict";
// Checks the step page's view (src/step/web/view.js) on a tiny fake document.
// Part 1 loads view.js as a module on a small hand-made data. Part 2, given a written page as
// argv[2], runs that page's own scripts the way a browser does: model.js, then view.js, in one
// context that has a `document` and no `module`.
const assert = require("assert");
const fs = require("fs");
const path = require("path");
const vm = require("vm");
const web = path.join(__dirname, "..", "..", "src", "step", "web");

function element(tag) {
  const el = { tag, attrs: {}, children: [], handlers: {}, textContent: "" };
  el.setAttribute = (k, v) => { el.attrs[k] = v; };
  el.appendChild = (c) => { el.children.push(c); return c; };
  el.addEventListener = (type, fn) => { el.handlers[type] = fn; };
  // Markup can only be written through these; the view must never touch them.
  for (const name of ["innerHTML", "outerHTML", "insertAdjacentHTML"]) {
    Object.defineProperty(el, name, { set() { throw new Error("markup write: " + name); },
      get() { throw new Error("markup read: " + name); } });
  }
  return el;
}

function fakeDocument(dataText) {
  const app = element("div");
  const doc = { createElement: element, getElementById: (id) => {
    if (id === "app") return app;
    if (id === "gloss-data") return { textContent: dataText };
    throw new Error("unexpected id " + id);
  } };
  return { app, doc };
}

// The four elements the view makes, after checking they carry text and only a class.
function parts(app) {
  assert.deepStrictEqual(app.children.map((c) => c.tag), ["p", "p", "button", "button"]);
  for (const c of app.children) assert.deepStrictEqual(Object.keys(c.attrs), ["class"]);
  const [label, caption, back, next] = app.children;
  assert.deepStrictEqual([back.textContent, next.textContent], ["back", "next"]);
  return { label, caption, back, next };
}

const step = (c) => ({ c, l: 1, d: 0, ch: [] });
const hostile = "<b>x</b>";

function moduleCheck() {
  const GlossModel = require(path.join(web, "model.js"));
  const GlossView = require(path.join(web, "view.js"));
  const data = { title: "t", source: ["feature start"], features: [{ name: "start", line: 1 }],
    tables: [], steps: [step("one"), step(hostile)] };
  const { app, doc } = fakeDocument("");
  assert.ok(!("write" in doc));
  GlossView.mount(doc, GlossModel, data);
  const { label, caption, back, next } = parts(app);
  const texts = () => [label.textContent, caption.textContent];
  const click = (b) => b.handlers.click();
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

function pageCheck(file) {
  const html = fs.readFileSync(file, "utf8");
  const open = '<script type="application/json" id="gloss-data">';
  const from = html.indexOf(open) + open.length;
  assert.ok(from > open.length, "a data block");
  const dataText = html.slice(from, html.indexOf("</script>", from));
  const scripts = html.split("<script>").slice(1).map((s) => s.slice(0, s.indexOf("</script>")));
  assert.strictEqual(scripts.length, 2, "two plain scripts: model.js and view.js");
  const { app, doc } = fakeDocument(dataText);
  const context = vm.createContext({ document: doc });
  for (const code of scripts) vm.runInContext(code, context);
  const data = JSON.parse(dataText);
  const { label, caption, next } = parts(app);
  const last = data.steps.length;
  assert.ok(last >= 1, "the page has a step to take");
  assert.deepStrictEqual([label.textContent, caption.textContent], ["step 0 of " + last, ""]);
  next.handlers.click();
  assert.deepStrictEqual([label.textContent, caption.textContent],
    ["step 1 of " + last, data.steps[0].c]);
}

moduleCheck();
if (process.argv[2]) pageCheck(process.argv[2]);
console.log("view ok");
