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
  "aria-label", "data-line", "data-end", "data-feature", "data-action", "aria-live"]);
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

// Every attempt to write markup, kept because the view's own guard may swallow the throw (R22).
const markupWrites = [];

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
  // As in a browser: the tag name is upper case; an input's type defaults to text.
  el.tagName = tag.toUpperCase();
  Object.defineProperty(el, "type", { get: () => (tag === "input" ? el.attrs.type || "text" : undefined) });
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
  // As in a browser, a node that has a parent moves out of it.
  el.appendChild = (c) => {
    if (c.parent) c.parent.children.splice(c.parent.children.indexOf(c), 1);
    c.parent = el;
    el.children.push(c);
    return c;
  };
  el.removeChild = (c) => {
    const at = el.children.indexOf(c);
    assert.ok(at >= 0, "removeChild: a known child");
    el.children.splice(at, 1);
    c.parent = null;
    return c;
  };
  el.replaceChild = (c, old) => {
    const at = el.children.indexOf(old);
    assert.ok(at >= 0 && !c.parent, "replaceChild: a known child, a new one");
    c.parent = el;
    old.parent = null;
    el.children[at] = c;
    return old;
  };
  listen(el);
  el.scrollIntoView = (opts) => { el.scrolled.push(opts); };
  // Every descendant that matches, in document order (parents first).
  el.querySelectorAll = (sel) => {
    const m = /^#(.+)$|^\.(.+)$|^\[(data-[a-z-]+)(?:="?([^"\]]*)"?)?\]$/.exec(sel);
    assert.ok(m, "selector not supported: " + sel);
    const hit = (n) => (m[1] !== undefined ? n.attrs.id === m[1] : m[2] !== undefined ?
      n.classList.contains(m[2]) : m[3] in n.attrs && (m[4] === undefined || n.attrs[m[3]] === m[4]));
    const found = [];
    const find = (n) => { for (const c of n.children) { if (hit(c)) found.push(c); find(c); } };
    find(el);
    return found;
  };
  el.querySelector = (sel) => el.querySelectorAll(sel)[0] || null;
  // Markup can only be written through these; the view must never touch them.
  for (const name of ["innerHTML", "outerHTML", "insertAdjacentHTML"]) {
    Object.defineProperty(el, name, { set() { markupWrites.push(name); throw new Error("markup written: " + name); },
      get() { throw new Error("markup read: " + name); } });
  }
  return el;
}

// A strict reader of the page's chart divs (page.rs) and their rect and polygon shapes, in order.
// It keeps the shapes by their data-* attributes only, and refuses a chart with no data-line.
function loadCharts(html) {
  const unescape = (s) => s.replace(/&(amp|lt|gt|quot|#39);/g, (_, e) =>
    ({ amp: "&", lt: "<", gt: ">", quot: '"', "#39": "'" })[e]);
  const found = [...html.matchAll(/<div class="chart" data-feature="([^"]*)">([\s\S]*?)<\/div>/g)];
  assert.ok(found.length > 0, "the page holds no chart");
  assert.strictEqual(found.length, html.split('<div class="chart"').length - 1, "every chart read");
  return found.map(([, name, svg]) => {
    const chart = element("div");
    chart.setAttribute("class", "chart");
    chart.setAttribute("data-feature", unescape(name));
    for (const [, tag, rest] of svg.matchAll(/<(rect|polygon)\b([^>]*)>/g)) {
      const shape = element(tag);
      for (const [, k, v] of rest.matchAll(/ (data-line|data-end)="([^"]*)"/g)) shape.setAttribute(k, v);
      chart.appendChild(shape);
    }
    const shapes = chart.children, ends = shapes.filter((s) => "data-end" in s.attrs);
    assert.ok(shapes.some((s) => "data-line" in s.attrs), "no data-line in chart " + name);
    assert.ok(ends.length === 1 && "data-line" in ends[0].attrs, "one end box with a line in chart " + name);
    return chart;
  });
}

function fakeDocument(dataText, charts = []) {
  const app = element("div");
  const holder = element("div");
  charts.forEach((c) => holder.appendChild(c));
  const doc = { createElement: element, getElementById: (id) => {
    if (id === "app") return app;
    if (id === "charts") return holder;
    if (id === "gloss-data") return { textContent: dataText };
    const found = app.querySelector("#" + id);
    if (!found) throw new Error("unexpected id " + id);
    return found;
  } };
  listen(doc);
  app.parent = doc;
  return { app, doc };
}

// The toolbar's buttons by action, with the labels the brief fixes.
const ACTIONS = [["first", "|<"], ["back", "<"], ["next", ">"], ["over", ">>"], ["out", "^"],
  ["last", ">|"]];

// The elements the view makes, after checking they carry text and only fixed attributes.
function parts(app, last) {
  assert.deepStrictEqual(markupWrites, [], "markup written");
  assert.deepStrictEqual(app.children.map((c) => c.tag), ["p", "p", "div", "div"]);
  const [label, caption, bar, cols] = app.children;
  assert.deepStrictEqual(cols.attrs, { class: "columns" });
  const [left, right] = cols.children;
  assert.deepStrictEqual([cols.children.length, left.attrs, right.attrs],
    [2, { class: "column left" }, { class: "column right" }]);
  // B1/B2: each panel is a section with a heading; source and chart on the left, the rest right.
  const layout = [[left, [["Source", ["ol"]], ["Chart", ["div"]]]],
    [right, [["Calls", ["ol"]], ["Values", ["div"]], ["Condition", ["div"]], ["Output", ["pre", "div"]]]]];
  const found = {};
  for (const [col, panelList] of layout) {
    assert.deepStrictEqual(col.children.map((s) => [s.tag, s.attrs]), panelList.map(() => ["section", { class: "panel" }]));
    col.children.forEach((s, i) => {
      const [title, tags] = panelList[i];
      const [h, ...rest] = s.children;
      assert.deepStrictEqual([h.tag, h.attrs, h.textContent, h.children.length], ["h2", { class: "heading" }, title, 0]);
      assert.deepStrictEqual(rest.map((c) => c.tag), tags);
      found[title] = rest;
    });
  }
  const [source] = found.Source, [chart] = found.Chart, [calls] = found.Calls, [values] = found.Values;
  const [cond] = found.Condition, [output, failure] = found.Output;
  assert.deepStrictEqual(chart.attrs, { class: "chartpanel", id: "chart" });
  assert.deepStrictEqual(cond.attrs, { class: "condition", id: "condition" });
  assert.deepStrictEqual(output.attrs, { class: "output", id: "output" });
  assert.deepStrictEqual(Object.keys(failure.attrs), ["class", "id"]);
  for (const [id, el] of [["chart", chart], ["condition", cond], ["output", output], ["failure", failure]]) {
    assert.strictEqual(app.querySelector("#" + id), el);
  }
  assert.deepStrictEqual(calls.attrs, { class: "calls", id: "calls" });
  assert.deepStrictEqual(values.attrs, { class: "values", id: "values" });
  assert.strictEqual(app.querySelector("#calls"), calls);
  assert.strictEqual(app.querySelector("#values"), values);
  for (const c of [label, bar]) assert.deepStrictEqual(Object.keys(c.attrs), ["class"]);
  assert.deepStrictEqual(caption.attrs, { class: "caption", "aria-live": "polite" });
  assert.deepStrictEqual(Object.keys(source.attrs), ["class", "id"]);
  assert.strictEqual(app.querySelector("#source"), source);
  assert.deepStrictEqual(bar.children.map((c) => c.tag), Array(6).fill("button").concat(["input", "input", "button", "input"]));
  const buttons = {};
  ACTIONS.forEach(([name, text], i) => {
    const b = bar.children[i];
    assert.deepStrictEqual([b.textContent, b.attrs["data-action"], b.attrs.type], [text, name, "button"]);
    assert.strictEqual(b.attrs["aria-label"], ["first step", "previous step", "next step", "step over",
      "step out", "last step"][i]);
    buttons[name] = b;
  });
  const [slider, stepbox, play, speed] = bar.children.slice(6);
  assert.deepStrictEqual([play.textContent, play.attrs["data-action"], play.attrs.type], ["play", "play", "button"]);
  assert.deepStrictEqual(speed.attrs, { class: "speed", type: "range", id: "speed", min: "1", max: "10",
    value: "5", "aria-label": "speed" });
  assert.strictEqual(app.querySelector("#speed"), speed);
  assert.strictEqual(app.querySelector("#slider"), slider);
  assert.strictEqual(app.querySelector("#stepbox"), stepbox);
  assert.deepStrictEqual([slider.attrs.type, slider.attrs.min, slider.attrs.max], ["range", "0", String(last)]);
  assert.strictEqual(stepbox.attrs.type, "text");
  return { label, caption, buttons, back: buttons.back, next: buttons.next, slider, stepbox, play, speed, source,
    calls, values, chart, cond, output, failure, sel: null, most: 0 };
}

// The condition panel: the text, each value as `name = value`, then yes or no; empty with none.
function condText(el) {
  if (el.children.length === 0) return "";
  const [text, ...rest] = el.children;
  assert.strictEqual(text.attrs.class, "text");
  const result = rest.pop();
  assert.strictEqual(result.attrs.class, "result");
  const vars = rest.map((one) => {
    assert.deepStrictEqual([one.attrs.class, one.children.length, one.children[0].attrs.class],
      ["var", 2, "key"]);
    return one.children[0].textContent + " " + read(one.children[1]);
  });
  return [text.textContent, vars, result.textContent];
}
const condWant = (c) => (c === null ? "" :
  [c[1], c[2].map(([n, v]) => n + " = " + say(v, [["c", 0], n, []], [])), c[3] ? "yes" : "no"]);

// The output panel's lines, each a span; answers are class `answer`. The failure box.
function outputCheck(p0, state) {
  assert.deepStrictEqual(p0.output.children.map((s) => [s.tag, s.attrs.class, s.children.length, s.textContent]),
    state.out.map(([t, a]) => ["span", a ? "answer" : "line", 0, t]), "the output lines");
  const f = state.fail;
  assert.strictEqual(p0.failure.textContent, f === null ? "" : "failure " + f[0] + ": " + f[1], "failure text");
  assert.strictEqual(p0.failure.classList.contains("hidden"), f === null, "failure hidden");
}

// The one shown chart is `feature`'s; the lit shapes are those `light` (a cursor) names, by identity.
function chartCheck(p0, feature, light, what) {
  const all = p0.chart.querySelectorAll(".chart");
  const shown = all.filter((c) => !c.classList.contains("hidden"));
  const want = all.filter((c) => c.attrs["data-feature"] === feature);
  assert.deepStrictEqual(shown.map((c) => c.attrs["data-feature"]), want.map((c) => c.attrs["data-feature"]),
    what + ": the shown chart");
  const wantLit = want.length === 0 || !light ? [] : want[0].querySelectorAll("[data-line]").filter((s) =>
    light[2] ? "data-end" in s.attrs : s.attrs["data-line"] === String(light[0]) && !("data-end" in s.attrs));
  const got = p0.chart.querySelectorAll(".running");
  assert.ok(got.length === wantLit.length && got.every((s, i) => s === wantLit[i]),
    what + ": lit boxes " + got.map((s) => s.attrs["data-line"]) + " want " + wantLit.map((s) => s.attrs["data-line"]));
  if (light && light[2]) assert.strictEqual(got.length, 1, what + ": an end cursor lights exactly one box");
}

// call_recursion's leaves (positions 7 to 9) light exactly the end box of gcd's chart, though on
// 7 and 8 the cursor's line 5 is also gcd's last statement and its recursive call.
function leaveCheck(GlossModel, GlossView, data, html) {
  const { app, doc } = fakeDocument("", loadCharts(html));
  GlossView.mount(doc, GlossModel, data);
  const p0 = parts(app, data.steps.length);
  [7, 8, 9].forEach((p) => {
    p0.slider.value = String(p);
    p0.slider.dispatch("input");
    const lit = p0.chart.querySelectorAll(".running");
    assert.deepStrictEqual(lit.map((s) => [s.parent.attrs["data-feature"], "data-end" in s.attrs]),
      [["gcd", true]], "leave position " + p);
  });
}

// A value as the text the panel must show, from the state's JSON (`show`'s forms, text whole).
// A list of more than 12 cells is cut to 5 + 5 around `… N more`; the marked cell (`marks` has
// one for this exact Loc) is written `*cell` and kept, with a `more` on each side that hides any.
const say = (v, loc, marks) => {
  const sub = (seg) => [loc[0], loc[1], loc[2].concat([seg])];
  if (v.number !== undefined) return v.number;
  if (v.text !== undefined) return '"' + v.text.split('"').join('""') + '"';
  if (v.truth !== undefined) return v.truth;
  if (v.nothing !== undefined) return "nothing";
  if (v.list !== undefined) {
    const n = v.list.length, key = JSON.stringify(loc);
    const at = [...new Set(marks.filter((k) => JSON.stringify(k[1]) === key).map((k) => k[2]))]
      .filter((i) => i >= 1 && i <= n).sort((a, b) => a - b);
    const cell = (i) => (at.includes(i) ? "*" : "") + say(v.list[i - 1], sub(["i", i]), marks);
    const nums = (a, b) => Array.from({ length: Math.max(0, b - a + 1) }, (_, i) => a + i);
    const gap = (c) => (c > 0 ? ["… " + c + " more"] : []);
    const mids = at.filter((i) => i > 5 && i <= n - 5);
    const middle = [];
    let prev = 5;
    for (const i of mids) { middle.push(...gap(i - 1 - prev), cell(i)); prev = i; }
    const cells = n <= 12 ? nums(1, n).map(cell)
      : nums(1, 5).map(cell).concat(middle, gap(n - 5 - prev), nums(n - 4, n).map(cell));
    return "[" + cells.join(", ") + "]";
  }
  return v.record + "{" + Object.entries(v.fields).map(([k, x]) => k + ": " + say(x, sub(["f", k]), marks)).join(", ") + "}";
};

// The same text read back from the boxes, checking the boxes' classes and nesting on the way.
function read(el) {
  const cls = el.attrs.class;
  if (["num", "text", "truth", "nothing"].includes(cls)) {
    assert.strictEqual(el.children.length, 0, cls + " has no children");
    return el.textContent;
  }
  if (cls === "list") {
    return "[" + el.children.map((cell) => {
      if (cell.attrs.class === "more") {
        assert.strictEqual(cell.children.length, 0, "a more cell is text");
        return cell.textContent;
      }
      assert.ok(["cell", "cell marker"].includes(cell.attrs.class), "a cell: " + cell.attrs.class);
      assert.strictEqual(cell.children.length, 1, "a cell holds one value");
      return (cell.attrs.class === "cell marker" ? "*" : "") + read(cell.children[0]);
    }).join(", ") + "]";
  }
  assert.strictEqual(cls, "record", "a value's box");
  const [name, ...rows] = el.children;
  assert.strictEqual(name.attrs.class, "name");
  return name.textContent + "{" + rows.map((row) => {
    assert.deepStrictEqual([row.attrs.class, row.children.length], ["field", 2]);
    assert.strictEqual(row.children[0].attrs.class, "key");
    return row.children[0].textContent + " " + read(row.children[1]);
  }).join(", ") + "}";
}

// A labelled box: a key span, then the value's box.
function pair(el, cls) {
  assert.strictEqual(el.attrs.class, cls);
  assert.strictEqual(el.children[0].attrs.class, "key");
  assert.strictEqual(el.children.length, 2);
  return [el.children[0].textContent, read(el.children[1])];
}

// The calls panel is the frames start first; the values panel is the selected frame (the top
// one when nothing is selected) and then the tables.
function panels(p0, state) {
  const { calls, values } = p0;
  const frames = state.frames, sel = p0.sel;
  assert.strictEqual(calls.children.length, frames.length, "one call row per frame");
  p0.most = Math.max(p0.most, frames.length);
  calls.children.forEach((row, i) => {
    assert.strictEqual(row.tag, "li");
    assert.strictEqual(row.attrs.class, i === sel ? "frame selected" : "frame", "call row " + i + " classes");
    const kids = row.children.map((c) => [c.attrs.class, c.textContent]);
    assert.deepStrictEqual(kids, [["name", frames[i].f]].concat(i > 0 ? [["at", "line " + frames[i].c]] : []));
  });
  const shown = frames[sel === null ? frames.length - 1 : sel];
  const [box, ...tables] = values.children;
  assert.strictEqual(box.attrs.class, "box frame");
  assert.deepStrictEqual(box.children[0].attrs, { class: "title" });
  assert.strictEqual(box.children[0].textContent, shown.f, "the shown frame's name");
  assert.deepStrictEqual(box.children.slice(1).map((e) => pair(e, "var")),
    shown.v.map(([n, v]) => [n, say(v, [["f", sel === null ? frames.length - 1 : sel], n, []], state.marks)]),
    "the shown frame's variables");
  assert.deepStrictEqual(tables.map((e) => pair(e, "box table")),
    state.tables.map(([n, v], i) => [n, say(v, [["t", i], n, []], state.marks)]), "the tables");
  assert.deepStrictEqual(condText(p0.cond), condWant(state.cond), "the condition");
  outputCheck(p0, state);
  const cur = state.cursor;
  if (sel === null) chartCheck(p0, cur[1], cur, "chart");
  else chartCheck(p0, frames[sel].f, sel === frames.length - 1 && frames[sel].f === cur[1] ? cur : null,
    "chart of frame " + sel);
}

// Checks the rendered text at position p; `states` is the Rust model's dump per position.
function verify(p, p0, data, states) {
  const { label, caption, source } = p0;
  assert.strictEqual(p0.slider.value, String(p), "slider shows the position");
  assert.strictEqual(p0.stepbox.value, String(p), "step box shows the position");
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
  panels(p0, state);
  const mine = rows[current - 1];
  // JSON text, because an object made inside the page's vm context has another prototype.
  if (mine) assert.strictEqual(JSON.stringify(mine.scrolled[mine.scrolled.length - 1]),
    '{"block":"nearest"}', "scroll");
}

// Walks forwards over every position, one more next at the end, then back to 0 and one more back.
function walk(app, data, states) {
  assert.strictEqual(states.states.length, data.steps.length + 1, "one state per position");
  const last = data.steps.length;
  const p0 = parts(app, last);
  const at = (p, what = "") => {
    try {
      if (markupWrites.length > 0) throw new Error("markup written: " + markupWrites);
      verify(p, p0, data, states);
    } catch (e) {
      throw new Error("view differs at position " + p + what + ": " + e.message);
    }
  };
  at(0);
  for (let p = 1; p <= last; p++) { p0.next.dispatch("click"); at(p); }
  p0.next.dispatch("click");
  at(last);
  for (let p = last - 1; p >= 0; p--) { p0.back.dispatch("click"); at(p); }
  p0.back.dispatch("click");
  at(0);
  controls(p0, data, states, at);
  selecting(p0, data, states, at);
  return p0.most;
}

// From every position, clicks each call row: it alone is selected and the values are that
// frame's. Then one move (next, or back at the end) puts the selection back to none, so the
// values are the top frame's again.
function selecting(p0, data, states, at) {
  const last = data.steps.length;
  for (let p = 0; p <= last; p++) {
    for (let i = 0; i < states.states[p].frames.length; i++) {
      p0.sel = null;
      p0.slider.value = String(p);
      p0.slider.dispatch("input");
      at(p, " (slider)");
      p0.calls.children[i].dispatch("click");
      p0.sel = i;
      // A click redraws the two panels only: the source does not scroll.
      const line = states.states[p].cursor[0];
      if (p0.rows[line - 1]) p0.scrolls[line - 1] -= 1;
      at(p, " after clicking call row " + i);
      p0.next.dispatch("click");
      p0.sel = null;
      at(Math.min(last, p + 1), " after a move from a click on call row " + i);
    }
  }
  p0.slider.value = "0";
  p0.slider.dispatch("input");
  p0.sel = null;
  at(0, " (slider)");
}

// Every button and key from every position lands where Rust's arrays say; the whole view is
// redrawn each time. Expected positions never come from the JS model.
function controls(p0, data, states, at) {
  const last = data.steps.length;
  assert.deepStrictEqual([states.over.length, states.out.length], [last + 1, last + 1]);
  const goTo = (p) => { p0.slider.value = String(p); p0.slider.dispatch("input"); at(p, " (slider)"); };
  const want = (name, p) => ({ first: 0, back: Math.max(0, p - 1), next: Math.min(last, p + 1),
    over: states.over[p], out: states.out[p], last }[name]);
  const keys = { first: ["g"], back: ["b", "ArrowLeft"], next: ["n", "ArrowRight"], over: ["o"],
    out: ["u"], last: ["G"] };
  for (let p = 0; p <= last; p++) {
    for (const [name] of ACTIONS) {
      goTo(p);
      p0.buttons[name].dispatch("click");
      at(want(name, p), " after " + name + " from " + p + " (" + name + ")");
      // Shift and a held (repeating) key still move; a slider gets the letters, not the arrows.
      for (const key of keys[name]) {
        for (const init of [{}, { shiftKey: true }, { repeat: true }]) {
          goTo(p);
          const e = p0.buttons.next.dispatch("keydown", { key, ...init });
          assert.ok(e.defaultPrevented, "handled key " + key + " is prevented");
          at(want(name, p), " after key " + key + " from " + p + " (" + name + ")");
          if (key.length > 1) continue;
          goTo(p);
          p0.slider.dispatch("keydown", { key });
          at(want(name, p), " after key " + key + " on the slider from " + p + " (" + name + ")");
        }
      }
    }
  }
  // Modified keys, unhandled keys and keys typed into the box or slider move nothing.
  const mid = Math.floor(last / 2);
  const textarea = element("textarea");
  textarea.parent = p0.stepbox.parent;
  const still = (target, init) => {
    goTo(mid);
    // An ignored key redraws nothing, so no row scrolls: take back the scroll the check expects.
    const line = states.states[mid].cursor[0];
    if (p0.rows[line - 1]) p0.scrolls[line - 1] -= 1;
    const e = target.dispatch("keydown", init);
    assert.ok(!e.defaultPrevented, "not prevented: " + JSON.stringify(init));
    at(mid, " after ignored key " + init.key);
  };
  for (const key of ["n", "ArrowRight", "b", "ArrowLeft", "o", "u", "g", "G"]) {
    for (const mod of ["ctrlKey", "altKey", "metaKey"]) still(p0.buttons.next, { key, [mod]: true });
    still(p0.stepbox, { key });
    still(textarea, { key });
    if (key.length > 1) still(p0.slider, { key });
  }
  for (const key of ["x", "N", "Enter"]) still(p0.buttons.next, { key });
  still(p0.buttons.next, { key: "N", shiftKey: true });
  const enter = (text, to, why) => {
    goTo(mid);
    p0.stepbox.value = text;
    p0.stepbox.dispatch("keydown", { key: "Enter" });
    at(to, " after Enter on " + JSON.stringify(text) + " (" + why + ")");
  };
  enter("0", 0, "zero");
  enter(String(last), last, "last");
  enter("-3", 0, "negative");
  enter(String(last + 5), last, "above N");
  enter("  1  ", Math.min(1, last), "spaces are trimmed");
  for (const bad of ["", "   ", "abc", "1x", "1.5", "1 2"]) enter(bad, mid, "not a number");
  goTo(0);
}

const step = (c) => ({ c, d: 0, ch: [] });
const hostile = "<b>x</b>";

function moduleCheck(GlossModel, GlossView) {
  const data = { source: ["feature start"], features: [{ name: "start", line: 1 }],
    tables: [], steps: [step("one"), step(hostile)] };
  const { app, doc } = fakeDocument("");
  assert.ok(!("write" in doc));
  GlossView.mount(doc, GlossModel, data);
  const { label, caption, back, next } = parts(app, 2);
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

// Every kind of value is drawn, with text written as `show` writes it: each quote doubled, the
// rest (a newline, markup) as it is, and all of it only through textContent.
function valueCheck(GlossModel, GlossView) {
  const hard = 'say "hi"\n<b>"x"</b>';
  const R = { record: "R", fields: { z: { number: "1" }, b: { list: [{ text: "x" }, { nothing: "T" }] },
    c: { record: "Q", fields: {} } } };
  const set = (name, v) => ["set", [["f", 0], name, []], null, v];
  const data = { source: ["feature start"], features: [{ name: "start", line: 1 }],
    tables: ["T"], steps: [{ c: "", d: 0, ch: [set("t", { text: hard }), set("y", { truth: "yes" }),
      set("n", { nothing: "T" }), set("r", R), set("e", { list: [] }),
      set("g", { list: [{ list: [{ number: "1" }] }, { list: [] }] })] }] };
  const { app, doc } = fakeDocument("");
  GlossView.mount(doc, GlossModel, data);
  const p0 = parts(app, 1);
  p0.next.dispatch("click");
  const [box, table] = p0.values.children;
  const shown = box.children.slice(1).map((e) => pair(e, "var"));
  assert.deepStrictEqual(shown, [["t", '"say ""hi""\n<b>""x""</b>"'], ["y", "yes"], ["n", "nothing"],
    ["r", 'R{z: 1, b: ["x", nothing], c: Q{}}'], ["e", "[]"], ["g", "[[1], []]"]]);
  assert.strictEqual(box.children[1].children[1].textContent, '"say ""hi""\n<b>""x""</b>"');
  assert.deepStrictEqual(pair(table, "box table"), ["T", "[]"]);
}

// A table's box is redrawn only when the step set it (P19); a jump redraws all; values stay right.
function tableCheck(GlossModel, GlossView) {
  const num = (n) => ({ list: [{ number: String(n) }] });
  // A table is always there, so its set has an old value; a frame variable's first set has none.
  const set = (at, name, v) => ["set", [at, name, []], at[0] === "t" ? { list: [] } : null, v];
  const mk = (...ch) => ({ c: "", d: 0, ch });
  const data = { source: ["feature start"], features: [{ name: "start", line: 1 }],
    tables: ["A", "B"], steps: [mk(set(["f", 0], "x", { number: "1" })), mk(set(["t", 0], "A", num(1))),
      mk(set(["t", 1], "B", num(2))), mk(set(["f", 0], "x", { number: "3" }))] };
  const { app, doc } = fakeDocument("");
  GlossView.mount(doc, GlossModel, data);
  const p0 = parts(app, 4);
  const boxes = () => p0.values.children.slice(1);
  const shows = (a, b) => assert.deepStrictEqual(boxes().map((e) => pair(e, "box table")),
    [["A", a], ["B", b]]);
  const same = (was, flags, what) => boxes().forEach((e, i) =>
    assert.strictEqual(e === was[i], flags[i], what + ", table " + i));
  let was = boxes();
  assert.strictEqual(was.length, 2);
  p0.next.dispatch("click");
  same(was, [true, true], "a frame variable's step keeps the boxes");
  was = boxes();
  p0.next.dispatch("click");
  same(was, [false, true], "setting A redraws only A");
  shows("[1]", "[]");
  was = boxes();
  p0.next.dispatch("click");
  same(was, [true, false], "setting B redraws only B");
  shows("[1]", "[2]");
  was = boxes();
  p0.back.dispatch("click");
  same(was, [true, false], "going back over B's step redraws only B");
  shows("[1]", "[]");
  was = boxes();
  p0.slider.value = "4";
  p0.slider.dispatch("input");
  same(was, [false, false], "a jump redraws every table");
  shows("[1]", "[2]");
}

// Long lists: cut to their ends with `… N more`, a click opens one, the loop's cell is kept and
// marked, the open state survives a table's redraw and ends on a push or a pop.
function listCheck(GlossModel, GlossView) {
  const nums = (n) => ({ list: Array.from({ length: n }, (_, i) => ({ number: String(i + 1) })) });
  const full = (n, at) => "[" + nums(n).list.map((c, i) => (i + 1 === at ? "*" : "") + c.number).join(", ") + "]";
  const set = (f, name, v) => ["set", [f, name, []], f[0] === "t" ? { list: [] } : null, v];
  const mark = (at, was, now) => ["mark", at[0][0] === "f" ? at[0][1] : 0, at, was, now];
  const [x, grid, T, y] = [[["f", 0], "x", []], [["f", 0], "grid", [["i", 2]]], [["t", 0], "T", []],
    [["f", 1], "y", []]];
  const mk = (...ch) => ({ c: "", d: 0, ch });
  const data = { source: ["feature start"], features: [{ name: "start", line: 1 }],
    tables: ["T"], steps: [
      mk(set(["f", 0], "x", nums(40)), set(["f", 0], "grid", { list: [nums(20), nums(20)] }),
        set(["f", 0], "small", nums(12)), set(["t", 0], "T", nums(40))),
      mk(mark(x, null, 20)), mk(mark(grid, null, 15)), mk(mark(T, null, 20)), mk(mark(x, 20, 2)),
      mk(["push", { f: "g", c: 1, v: [] }]), mk(set(["f", 1], "y", nums(40))), mk(mark(y, null, 20))] };
  const { app, doc } = fakeDocument("");
  GlossView.mount(doc, GlossModel, data);
  const p0 = parts(app, 8);
  const go = (p) => { p0.slider.value = String(p); p0.slider.dispatch("input"); };
  const vars = () => Object.fromEntries(p0.values.children[0].children.slice(1).map((e) => pair(e, "var")));
  const table = () => pair(p0.values.children[1], "box table")[1];
  const tail = ", 36, 37, 38, 39, 40]";
  go(1);
  assert.strictEqual(vars().x, "[1, 2, 3, 4, 5, … 30 more" + tail, "a long list: its ends and the count");
  assert.strictEqual(vars().small, full(12), "twelve cells are all shown");
  const inner = "[1, 2, 3, 4, 5, … 10 more, 16, 17, 18, 19, 20]";
  assert.strictEqual(vars().grid, "[" + inner + ", " + inner + "]");
  go(2);
  assert.strictEqual(vars().x, "[1, 2, 3, 4, 5, … 14 more, *20, … 15 more" + tail, "the marked cell is drawn");
  const cells = p0.values.children[0].querySelector(".marker");
  assert.strictEqual(cells.textContent, "20");
  go(3);
  const grids = vars().grid;
  assert.ok(grids.includes("[1, 2, 3, 4, 5, … 9 more, *15, 16, 17, 18, 19, 20]"), "inner list 2: " + grids);
  assert.strictEqual(grids.split("*").length, 2, "only the inner list the mark's path names");
  assert.strictEqual(vars().x, "[1, 2, 3, 4, 5, … 14 more, *20, … 15 more" + tail);
  const tableMore = () => p0.values.children[1].querySelector(".more");
  tableMore().dispatch("click");
  assert.strictEqual(table(), full(40), "a click opens the table's list");
  p0.next.dispatch("click");
  assert.strictEqual(table(), full(40, 20), "an opened table survives its own redraw");
  assert.strictEqual(vars().x.startsWith("[1, 2, 3, 4, 5, … 14 more, *20"), true, "x stays cut");
  p0.values.children[0].querySelector(".more").dispatch("click");
  assert.strictEqual(vars().x, full(40, 20));
  p0.next.dispatch("click");
  assert.strictEqual(vars().x, full(40, 2), "an opened list stays open through a mark's move");
  assert.strictEqual(table(), full(40, 20));
  p0.next.dispatch("click");
  assert.strictEqual(table(), "[1, 2, 3, 4, 5, … 14 more, *20, … 15 more" + tail, "a push closes it");
  p0.back.dispatch("click");
  assert.strictEqual(vars().x, "[1, *2, 3, 4, 5, … 30 more" + tail, "and a pop does not reopen it");
  go(8);
  assert.deepStrictEqual(vars(), { y: "[1, 2, 3, 4, 5, … 14 more, *20, … 15 more" + tail });
  p0.calls.children[0].dispatch("click");
  assert.strictEqual(vars().x, "[1, *2, 3, 4, 5, … 30 more" + tail, "another frame's mark is ignored");
}

// More list cases: several marks on one list, one name in two frames, edge lengths, a list in a
// record, a move that does not move, a jump, and a list that shrinks.
// R7: the source panel shows the file of the cursor's line: the callee's while it runs, the
// caller's again at the leave step (whose own `u` is the caller's, 0 for the main file).
function filesCheck(GlossModel, GlossView) {
  const frame = { f: "hello of greet.gloss", c: 3, v: [] };
  const data = { source: ["feature start", "  show 1", "  run hello of greet.gloss"],
    files: [{ path: "greet.gloss", source: ["feature hello", "  show 2"] }],
    features: [{ name: "start", line: 1 }, { name: "hello of greet.gloss", line: 1, unit: 1 }],
    tables: [],
    steps: [
      { c: "", d: 0, ch: [["line", [1, "start", 0], [1, "hello of greet.gloss", 0]], ["push", frame]] },
      { c: "", d: 1, u: 1, ch: [["line", [1, "hello of greet.gloss", 0], [2, "hello of greet.gloss", 0]]] },
      { c: "", d: 0, ch: [["line", [2, "hello of greet.gloss", 0], [3, "hello of greet.gloss", 1]], ["pop", frame]] },
    ] };
  const { app, doc } = fakeDocument("");
  GlossView.mount(doc, GlossModel, data);
  const p = parts(app, 3);
  const heading = () => p.source.parent.children[0].textContent;
  const shown = () => p.source.children.map((r) => r.children[1].textContent + "|" + r.attrs.class);
  assert.deepStrictEqual([heading(), shown()],
    ["Source", ["feature start|row current", "  show 1|row", "  run hello of greet.gloss|row"]]);
  p.next.dispatch("click");
  assert.deepStrictEqual([heading(), shown()],
    ["Source greet.gloss", ["feature hello|row current", "  show 2|row"]], "inside the used file");
  p.next.dispatch("click");
  assert.deepStrictEqual([heading(), shown()],
    ["Source greet.gloss", ["feature hello|row", "  show 2|row current"]]);
  p.next.dispatch("click");
  assert.deepStrictEqual([heading(), shown()],
    ["Source", ["feature start|row", "  show 1|row", "  run hello of greet.gloss|row current"]],
    "the leave step shows the call line in the main file");
  // A frame's call line waits in the caller's file: not in the file shown inside the callee, and
  // not any more once the frame is gone.
  const go = (n) => { p.slider.value = String(n); p.slider.dispatch("input"); };
  go(2);
  assert.deepStrictEqual([heading(), shown()],
    ["Source greet.gloss", ["feature hello|row", "  show 2|row current"]], "no waiting row in the used file");
  go(0);
  assert.deepStrictEqual([heading(), shown()],
    ["Source", ["feature start|row current", "  show 1|row", "  run hello of greet.gloss|row"]],
    "the call line does not wait after a jump back");
  go(1);
  go(3);
  assert.deepStrictEqual(shown()[2], "  run hello of greet.gloss|row current");
}

// The real data of a program in several files (written by Rust): `states.heads[p]` is the heading
// the source panel must have after p steps. A renamed key on either side leaves the main file's.
function realFilesCheck(GlossModel, GlossView, data, states, page) {
  const { app, doc } = fakeDocument("", loadCharts(fs.readFileSync(page, "utf8")));
  GlossView.mount(doc, GlossModel, data);
  const p = parts(app, data.steps.length);
  const heading = () => p.source.parent.children[0].textContent;
  const seen = [];
  for (let at = 0; at < states.heads.length; at++) {
    p.slider.value = String(at);
    p.slider.dispatch("input");
    assert.strictEqual(heading(), states.heads[at], "the source heading after " + at + " steps");
    seen.push(heading());
  }
  assert.ok(seen.some((h) => h !== "Source"), "a used file's heading shows: " + JSON.stringify(seen));
  console.log("real files ok");
}

function listCheck2(GlossModel, GlossView) {
  const nums = (n) => ({ list: Array.from({ length: n }, (_, i) => ({ number: String(i + 1) })) });
  const full = (n, at) => "[" + nums(n).list.map((c, i) => (i + 1 === at ? "*" : "") + c.number).join(", ") + "]";
  const mk = (...ch) => ({ c: "", d: 0, ch });
  const set = (f, name, v, was) => ["set", [f, name, []], was || (f[0] === "t" ? { list: [] } : null), v];
  const mark = (frame, at, was, now) => ["mark", frame, at, was, now];
  const mount = (steps) => {
    const data = { source: ["feature start"], features: [{ name: "start", line: 1 }],
      tables: ["T"], steps };
    const { app, doc } = fakeDocument("");
    GlossView.mount(doc, GlossModel, data);
    const p0 = parts(app, steps.length);
    const go = (p) => { p0.slider.value = String(p); p0.slider.dispatch("input"); };
    const box = () => p0.values.children[0];
    const vars = () => Object.fromEntries(box().children.slice(1).map((e) => pair(e, "var")));
    const table = () => pair(p0.values.children[1], "box table")[1];
    return { p0, go, vars, table, box };
  };
  const tail = ", 36, 37, 38, 39, 40]", head = "[1, 2, 3, 4, 5, ";
  const T = [["t", 0], "T", []], push = ["push", { f: "g", c: 1, v: [] }];
  // Two loops over one table, in two frames: both cells are kept, each between its own gaps.
  const t = mount([mk(set(["t", 0], "T", nums(40))), mk(push), mk(mark(0, T, null, 8)),
    mk(mark(1, T, null, 20)), mk(mark(0, T, 8, 6)), mk(mark(1, T, 20, 7))]);
  t.go(4);
  assert.strictEqual(t.table(), head + "… 2 more, *8, … 11 more, *20, … 15 more" + tail, "two marks");
  t.go(6);
  assert.strictEqual(t.table(), head + "*6, *7, … 28 more" + tail, "adjacent marks");
  // One name in two frames: a mark and an opened list belong to their own frame.
  const f0 = [["f", 0], "x", []], f1 = [["f", 1], "x", []];
  const n = mount([mk(set(["f", 0], "x", nums(40))), mk(push), mk(set(["f", 1], "x", nums(40))),
    mk(mark(0, f0, null, 20)), mk(mark(1, f1, null, 8))]);
  n.go(5);
  const cut20 = head + "… 14 more, *20, … 15 more" + tail;
  assert.strictEqual(n.vars().x, head + "… 2 more, *8, … 27 more" + tail, "frame 1's x");
  n.box().querySelector(".more").dispatch("click");
  assert.strictEqual(n.vars().x, full(40, 8), "frame 1's x opened");
  n.p0.calls.children[0].dispatch("click");
  assert.strictEqual(n.vars().x, cut20, "frame 0's x is its own: cut, its own mark");
  n.go(3);
  n.go(5);
  assert.strictEqual(n.vars().x, head + "… 2 more, *8, … 27 more" + tail, "a jump closes it");
  // Edge lengths: 12 is whole; 13 to 15 cut at 5 and n - 5; a mark at 5, 6, n - 5 or n - 4.
  for (const len of [12, 13, 14, 15]) {
    for (const at of [0, 5, 6, len - 5, len - 4]) {
      const e = mount([mk(set(["t", 0], "T", nums(len))), ...(at ? [mk(mark(0, T, null, at))] : [])]);
      e.go(at ? 2 : 1);
      const text = e.table();
      assert.strictEqual(text.includes("more"), len > 12, "length " + len + " cut");
      if (len === 12) assert.strictEqual(text, full(12, at));
      assert.strictEqual(text.split("*").length - 1, at ? 1 : 0, "length " + len + " mark " + at);
    }
  }
  const e13 = (at) => { const e = mount([mk(set(["t", 0], "T", nums(13))), mk(mark(0, T, null, at))]);
    e.go(2); return e.table(); };
  assert.strictEqual(e13(5), "[1, 2, 3, 4, *5, … 3 more, 9, 10, 11, 12, 13]");
  assert.strictEqual(e13(6), "[1, 2, 3, 4, 5, *6, … 2 more, 9, 10, 11, 12, 13]");
  assert.strictEqual(e13(8), "[1, 2, 3, 4, 5, … 2 more, *8, 9, 10, 11, 12, 13]");
  assert.strictEqual(e13(9), "[1, 2, 3, 4, 5, … 3 more, *9, 10, 11, 12, 13]");
  // A list in a record keeps its own Loc, its mark and its opened state; a zero move keeps it open.
  const R = (l) => ({ record: "R", fields: { l } });
  const rl = [["f", 0], "r", [["f", "l"]]];
  const r = mount([mk(set(["f", 0], "r", R(nums(20)))), mk(mark(0, rl, null, 10)),
    mk(set(["f", 0], "q", { number: "1" })), mk(set(["f", 0], "q", { number: "2" }, { number: "1" }))]);
  r.go(4);
  assert.strictEqual(r.vars().r, "R{l: " + head + "… 4 more, *10, … 5 more, 16, 17, 18, 19, 20]}");
  r.box().querySelector(".more").dispatch("click");
  r.p0.next.dispatch("click");
  assert.strictEqual(r.vars().r, "R{l: " + full(20, 10) + "}", "a move that does not move keeps it open");
  r.go(3);
  assert.strictEqual(r.vars().r, "R{l: " + full(20, 10) + "}", "one step back keeps it open");
  r.go(1);
  assert.strictEqual(r.vars().r, "R{l: " + head + "… 10 more, 16, 17, 18, 19, 20]}", "a jump closes it");
  // A list that shrinks to 12 or fewer forgets that it was opened.
  const s = mount([mk(set(["f", 0], "x", nums(40))), mk(set(["f", 0], "x", nums(5), nums(40))),
    mk(set(["f", 0], "x", nums(40), nums(5)))]);
  s.go(1);
  s.box().querySelector(".more").dispatch("click");
  assert.strictEqual(s.vars().x, full(40));
  s.p0.next.dispatch("click");
  s.p0.next.dispatch("click");
  assert.strictEqual(s.vars().x, head + "… 30 more" + tail, "it starts cut again");
}

// Hand-made charts: a leave shows the callee with its end box (it shares a line with the last
// statement), a selected frame below the top lights nothing; loadCharts refuses no chart.
function chartPanelCheck(GlossModel, GlossView) {
  const box = (line, end) => '<rect x="0" data-line="' + line + '"' + (end ? ' data-end="1"' : "") + "/>";
  const div = (name, ...shapes) => '<div class="chart" data-feature="' + name +
    '"><svg><rect width="100%" height="100%"/>' + shapes.join("") + "</svg></div>";
  assert.throws(() => loadCharts("<div></div>"), /no chart/);
  const charts = loadCharts(div("start", box(1), box(2), box(3), box(3, true)) +
    div("g", box(4), '<polygon points="0,0" data-line="5"/>', box(5, true)));
  assert.deepStrictEqual(charts.map((c) => c.children.length), [5, 4]);
  const line = (a, b) => ["line", a, b], g = (n, e = 0) => [n, "g", e];
  const fr = (f, c) => ({ f, c, v: [] }), mk = (...ch) => ({ c: "", d: 0, ch });
  const data = { source: ["a", "b", "c", "d", "e"], tables: [],
    features: [{ name: "start", line: 1 }, { name: "g", line: 4 }],
    steps: [mk(line([1, "start", 0], g(4)), ["push", fr("g", 2)]), mk(line(g(4), g(5))),
      mk(line(g(5), g(4)), ["push", fr("g", 5)]), mk(line(g(4), g(5))),
      mk(line(g(5), g(5, 1)), ["pop", fr("g", 5)]), mk(line(g(5, 1), g(2, 1)), ["pop", fr("g", 2)]),
      mk(line(g(2, 1), [3, "start", 0]))] };
  const { app, doc } = fakeDocument("", charts);
  GlossView.mount(doc, GlossModel, data);
  const p0 = parts(app, 7);
  const see = () => [p0.chart.querySelectorAll(".chart").filter((c) => !c.classList.contains("hidden"))
    .map((c) => c.attrs["data-feature"]).join(), p0.chart.querySelectorAll(".running")
    .map((s) => s.attrs["data-line"] + ("data-end" in s.attrs ? "e" : "")).join()];
  const go = (p) => { p0.slider.value = String(p); p0.slider.dispatch("input"); };
  const want = [["start", "1"], ["g", "4"], ["g", "5"], ["g", "4"], ["g", "5"], ["g", "5e"],
    ["g", "5e"], ["start", "3"]];
  // Lit on mount: that shape scrolled once, no other shape scrolled.
  const scrolls = charts.flatMap((c) => c.children).map((s) => s.scrolled.map((o) => JSON.stringify(o)));
  assert.deepStrictEqual(scrolls.filter((s) => s.length), [['{"block":"nearest"}']], "the lit box scrolls once");
  want.forEach((w, p) => { go(p); assert.deepStrictEqual(see(), w, "position " + p); });
  // Frames start, g, g at position 4: only the top frame lights a box.
  go(4);
  [["start", ""], ["g", ""], ["g", "5"]].forEach((w, i) => {
    p0.calls.children[i].dispatch("click");
    assert.deepStrictEqual(see(), w, "frame " + i + " selected");
  });
  p0.next.dispatch("click");
  assert.deepStrictEqual(see(), ["g", "5e"], "a move puts the selection back");
  // After the leave at 6 the top frame is start, but the cursor is g's: the caller lights nothing.
  go(6);
  p0.calls.children[0].dispatch("click");
  assert.deepStrictEqual(see(), ["start", ""], "a selected caller after a leave");
}

// The condition shows its values and result, the output its lines (answers apart), a failure its
// box; going back takes each away again.
function textPanelsCheck(GlossModel, GlossView) {
  const mk = (...ch) => ({ c: "", d: 0, ch });
  const xs = { list: [{ number: "1" }, { text: 'a"b' }] };
  const cond = (old, vars, yes) => ["cond", old, [3, "n is less than 2", vars, yes]];
  const first = [3, "n is less than 2", [["n", { number: "0" }], ["xs", xs]], 1];
  const data = { source: ["a", "b", "c"], features: [{ name: "start", line: 1 }], tables: [],
    steps: [mk(cond(null, first[2], 1)), mk(cond(first, [["n", { number: "2" }]], 0)),
      mk(["out", ["Name?", 0]]), mk(["out", ["Bo", 1]]), mk(["fail", [2, "no item 7"]])] };
  const { app, doc } = fakeDocument("");
  GlossView.mount(doc, GlossModel, data);
  const p0 = parts(app, 5);
  const go = (p) => { p0.slider.value = String(p); p0.slider.dispatch("input"); };
  const lines = () => p0.output.children.map((s) => [s.attrs.class, s.textContent]);
  const failing = () => [p0.failure.textContent, p0.failure.classList.contains("hidden")];
  const one = ["n is less than 2", ["n = 0", 'xs = [1, "a""b"]'], "yes"];
  go(0);
  assert.deepStrictEqual([condText(p0.cond), lines(), failing()], ["", [], ["", true]]);
  go(1);
  assert.deepStrictEqual(condText(p0.cond), one);
  go(2);
  assert.deepStrictEqual(condText(p0.cond), ["n is less than 2", ["n = 2"], "no"]);
  go(4);
  assert.deepStrictEqual([lines(), failing()], [[["line", "Name?"], ["answer", "Bo"]], ["", true]]);
  go(5);
  assert.deepStrictEqual(failing(), ["failure 2: no item 7", false]);
  go(3);
  assert.deepStrictEqual([lines(), failing()], [[["line", "Name?"]], ["", true]]);
  go(1);
  assert.deepStrictEqual([condText(p0.cond), lines()], [one, []]);
}

// Markup in the output or failure is text: no element is made from it.
function markupCheck(GlossModel, GlossView) {
  const hostile = "</script><b>x";
  const data = { source: ["a"], features: [{ name: "start", line: 1 }], tables: [],
    steps: [{ c: "", d: 0, ch: [["out", [hostile, 0]], ["fail", [1, "<b>y</b>"]]] }] };
  const { app, doc } = fakeDocument("");
  const made = [], create = doc.createElement;
  doc.createElement = (tag) => { made.push(tag); return create(tag); };
  GlossView.mount(doc, GlossModel, data);
  const p0 = parts(app, 1);
  p0.next.dispatch("click");
  assert.strictEqual(p0.output.textContent, hostile, "the output is the text");
  assert.strictEqual(p0.failure.textContent, "failure 1: <b>y</b>");
  assert.ok(!made.includes("b"), "no element b was created: " + made);
  assert.deepStrictEqual(made.filter((t) => !["p", "div", "button", "input", "ol", "li", "span", "pre", "section", "h2"].includes(t)), []);
}

// A scheduler that never ticks by itself. It logs every call and refuses a second live timer.
function fakeScheduler() {
  const s = { log: [], live: new Map(), n: 0 };
  s.setTimer = (fn, ms) => {
    assert.strictEqual(s.live.size, 0, "a second timer started");
    s.live.set(++s.n, fn);
    s.log.push(["set", ms]);
    return s.n;
  };
  s.clearTimer = (id) => { assert.ok(s.live.delete(id), "cleared a timer that is not live"); s.log.push(["clear"]); };
  s.tick = () => { assert.strictEqual(s.live.size, 1, "tick with no timer"); [...s.live.values()][0](); };
  return s;
}

// What a browser does with one key press: keydown, and on a button the space then clicks it,
// whether or not the keydown was prevented.
function press(target, key, init = {}) {
  const e = target.dispatch("keydown", { key, ...init });
  if (target.tagName === "BUTTON" && key === " ") target.dispatch("click");
  return e;
}

function playCheck(GlossModel, GlossView) {
  const data = { source: ["feature start"], features: [{ name: "start", line: 1 }],
    tables: [], steps: [step("one"), step("two"), step("three")] };
  const make = () => {
    const sched = fakeScheduler();
    const { app, doc } = fakeDocument("");
    GlossView.mount(doc, GlossModel, data, sched);
    return { sched, doc, p: parts(app, 3), app };
  };
  const pos = (p) => p.label.textContent;
  // Play ticks one step each and stops at the end with exactly one clear.
  let { sched, p } = make();
  assert.deepStrictEqual(sched.log, []);
  p.play.dispatch("click");
  assert.deepStrictEqual([p.play.textContent, sched.log], ["pause", [["set", 200]]]);
  for (const n of [1, 2]) { sched.tick(); assert.deepStrictEqual([pos(p), p.play.textContent], ["step " + n + " of 3", "pause"]); }
  sched.tick();
  assert.deepStrictEqual([pos(p), p.play.textContent, sched.live.size], ["step 3 of 3", "play", 0]);
  assert.deepStrictEqual(sched.log, [["set", 200], ["clear"]]);
  // Play at the end starts from 0.
  p.play.dispatch("click");
  assert.deepStrictEqual([pos(p), p.play.textContent], ["step 0 of 3", "pause"]);
  sched.tick();
  assert.strictEqual(pos(p), "step 1 of 3");
  // A manual move keeps playing; a manual jump to the end stops it, once.
  p.next.dispatch("click");
  p.buttons.back.dispatch("click");
  assert.deepStrictEqual([pos(p), p.play.textContent, sched.live.size], ["step 1 of 3", "pause", 1]);
  p.buttons.last.dispatch("click");
  assert.deepStrictEqual([pos(p), p.play.textContent, sched.live.size], ["step 3 of 3", "play", 0]);
  assert.deepStrictEqual(sched.log.slice(2), [["set", 200], ["clear"]]);
  // Speed: the interval is 1000 / speed rounded, a change while playing restarts the timer, a
  // change while paused starts none, and + and - clamp to 1..10 (shift or not).
  ({ sched, p } = make());
  const speed = (v) => { p.speed.value = String(v); p.speed.dispatch("input"); };
  speed(10);
  assert.deepStrictEqual(sched.log, []);
  p.play.dispatch("click");
  speed(3);
  speed(3);
  p.speed.dispatch("keydown", { key: "-" });
  press(p.slider, "+", { shiftKey: true });
  assert.deepStrictEqual(sched.log, [["set", 100], ["clear"], ["set", 333], ["clear"], ["set", 500],
    ["clear"], ["set", 333]]);
  for (let i = 0; i < 12; i++) press(p.slider, "-");
  assert.strictEqual(p.speed.value, "1");
  assert.deepStrictEqual(sched.log.slice(-2), [["clear"], ["set", 1000]]);
  const n = sched.log.length;
  press(p.slider, "-");
  assert.strictEqual(sched.log.length, n, "a clamped speed restarts nothing");
  for (let i = 0; i < 12; i++) press(p.slider, "+");
  assert.deepStrictEqual([p.speed.value, sched.log.slice(-1)[0]], ["10", ["set", 100]]);
  assert.strictEqual(sched.live.size, 1);
  // Where floor and round differ: 1000 / 6 is 166.67, so 167. An empty or odd value is ignored.
  speed(6);
  assert.deepStrictEqual(sched.log.slice(-2), [["clear"], ["set", 167]]);
  const kept = sched.log.length;
  for (const bad of ["", "abc"]) {
    p.speed.value = bad;
    p.speed.dispatch("input");
  }
  assert.strictEqual(sched.log.length, kept, "a NaN speed changes nothing");
  press(p.slider, "+");
  assert.deepStrictEqual(sched.log.slice(-1), [["set", 143]]);
  // Space toggles; elsewhere it is prevented (no scroll). On a button the browser's click
  // toggles, and the key itself must not, or one press would toggle twice.
  ({ sched, p } = make());
  assert.ok(press(p.slider, " ").defaultPrevented);
  assert.deepStrictEqual([p.play.textContent, sched.log], ["pause", [["set", 200]]]);
  // A held space (auto-repeat) is prevented but toggles nothing.
  assert.ok(press(p.slider, " ", { repeat: true }).defaultPrevented);
  assert.deepStrictEqual([p.play.textContent, sched.log], ["pause", [["set", 200]]]);
  assert.ok(press(p.source, " ").defaultPrevented);
  assert.deepStrictEqual([p.play.textContent, sched.log], ["play", [["set", 200], ["clear"]]]);
  for (const b of [p.play, p.next]) {
    const was = sched.log.length;
    assert.ok(!press(b, " ").defaultPrevented);
    if (b === p.play) assert.deepStrictEqual([p.play.textContent, sched.log.length - was], ["pause", 1]);
    else assert.deepStrictEqual([pos(p), p.play.textContent], ["step 1 of 3", "pause"]);
  }
  // Text fields keep space, + and -.
  for (const key of [" ", "+", "-"]) {
    const was = sched.log.length;
    assert.ok(!press(p.stepbox, key).defaultPrevented);
    assert.strictEqual(sched.log.length, was);
  }
  // Ticks over tables redraw exactly what `next` does: the same text, the same boxes replaced.
  const num = (n) => ({ list: [{ number: String(n) }] });
  const set = (at, name, v) => ["set", [at, name, []], at[0] === "t" ? { list: [] } : null, v];
  const mk = (...ch) => ({ c: "", d: 0, ch });
  const tdata = { ...data, tables: ["A", "B"], steps: [mk(set(["f", 0], "x", { number: "1" })),
    mk(set(["t", 0], "A", num(1))), mk(set(["t", 1], "B", num(2))), mk(set(["f", 0], "x", { number: "3" }))] };
  const run = (move) => {
    const s = fakeScheduler(), d = fakeDocument("");
    GlossView.mount(d.doc, GlossModel, tdata, s);
    const q = parts(d.app, 4);
    let before = q.values.children.slice(1);
    const seen = [];
    for (let i = 0; i < 4; i++) {
      move(q, s);
      const now = q.values.children.slice(1);
      seen.push([q.values.textContent, q.label.textContent, now.map((b, k) => b !== before[k])]);
      before = now;
    }
    return seen;
  };
  const viaNext = run((q) => q.next.dispatch("click"));
  const viaTicks = run((q, s) => { if (s.live.size === 0) q.play.dispatch("click"); s.tick(); });
  assert.deepStrictEqual(viaTicks, viaNext);
  assert.deepStrictEqual(viaNext.map((s) => s[2]), [[false, false], [true, false], [false, true], [false, false]]);
  // A trace with no steps has nothing to play.
  const e = fakeScheduler(), fd = fakeDocument("");
  GlossView.mount(fd.doc, GlossModel, { ...data, steps: [] }, e);
  parts(fd.app, 0).play.dispatch("click");
  assert.deepStrictEqual(e.log, []);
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
  const { app, doc } = fakeDocument(dataText, loadCharts(html));
  // A browser has structuredClone, which the model needs; a bare vm context does not.
  // The page's own mount line takes the context's timers: a fake, so no real interval can start.
  const sched = fakeScheduler();
  // As in a browser, they throw "Illegal invocation" when called as a method of another object.
  const bound = (fn) => function (...a) {
    if (this !== undefined && this !== context) throw new TypeError("Illegal invocation");
    return fn(...a);
  };
  const context = vm.createContext({ document: doc, structuredClone, setInterval: bound(sched.setTimer),
    clearInterval: bound(sched.clearTimer) });
  for (const code of scripts) vm.runInContext(code, context);
  assert.deepStrictEqual(JSON.parse(dataText), data, "the page carries the case's data");
  walk(app, data, states);
  assert.deepStrictEqual(sched.log, [], "walking the page starts no timer");
  if (data.steps.length > 0) {
    const play = parts(app, data.steps.length).play;
    play.dispatch("click");
    assert.deepStrictEqual(sched.log, [["set", 200]]);
    play.dispatch("click");
    assert.deepStrictEqual(sched.log, [["set", 200], ["clear"]]);
  }
}

// P19: the output panel keeps the line elements it has. A move adds or removes lines at the end
// only, so an existing line is the same node after a move, forwards or back, and a jump.
function outputIdentityCheck(GlossModel, GlossView) {
  const mk = (...ch) => ({ c: "", d: 0, ch });
  const data = { source: ["a"], features: [{ name: "start", line: 1 }], tables: [],
    steps: [mk(["out", ["one", 0]]), mk(["out", ["two", 1]]), mk(["fail", [1, "boom"]]), mk(),
      mk(["out", ["three", 0]])] };
  const { app, doc } = fakeDocument("");
  GlossView.mount(doc, GlossModel, data);
  const p = parts(app, 5);
  const go = (n) => { p.slider.value = String(n); p.slider.dispatch("input"); };
  const lines = () => p.output.children.slice();
  const texts = () => lines().map((s) => s.textContent);
  p.next.dispatch("click");
  const [one] = lines();
  p.next.dispatch("click");
  const [one2, two] = lines();
  assert.ok(one2 === one, "the first line is the same node after a move");
  p.next.dispatch("click");
  p.next.dispatch("click");
  assert.ok(lines()[0] === one && lines()[1] === two, "a failure and a quiet step keep the lines");
  assert.strictEqual(p.failure.textContent, "failure 1: boom");
  p.next.dispatch("click");
  assert.ok(lines()[0] === one && lines()[1] === two, "a new line keeps the old ones");
  assert.deepStrictEqual(texts(), ["one", "two", "three"]);
  p.back.dispatch("click");
  p.back.dispatch("click");
  p.back.dispatch("click");
  assert.deepStrictEqual([lines().length, lines()[0] === one, lines()[1] === two, p.failure.textContent],
    [2, true, true, ""], "going back drops from the end");
  p.back.dispatch("click");
  assert.ok(lines().length === 1 && lines()[0] === one, "going back over a line removes it");
  go(5);
  assert.ok(lines()[0] === one, "a jump keeps the lines it can");
  assert.deepStrictEqual(texts(), ["one", "two", "three"]);
  go(0);
  assert.deepStrictEqual(texts(), []);
}

// M8: a push or a pop adds or drops one call row at the end and keeps the others as they are;
// a source line stays `waiting` while any frame still waits on it (two frames, one call line).
function callRowsCheck(GlossModel, GlossView) {
  const mk = (...ch) => ({ c: "", d: 0, ch });
  const g = { f: "g", c: 2, v: [] };
  const data = { source: ["a", "b", "c"], features: [{ name: "start", line: 1 }], tables: [],
    steps: [mk(["push", g]), mk(["push", g]), mk(["pop", g]), mk(["pop", g])] };
  const { app, doc } = fakeDocument("");
  GlossView.mount(doc, GlossModel, data);
  const p = parts(app, 4);
  const go = (n) => { p.slider.value = String(n); p.slider.dispatch("input"); };
  const rows = () => p.calls.children.slice();
  const waiting = () => p.source.children.map((r) => r.classList.contains("waiting"));
  const same = (a, b, what) => assert.ok(a.length === b.length && a.every((r, i) => r === b[i]), what);
  const r0 = rows();
  assert.deepStrictEqual([r0.length, waiting()], [1, [false, false, false]]);
  p.next.dispatch("click");
  const r1 = rows();
  same(r1.slice(0, 1), r0, "a push keeps the rows below");
  assert.deepStrictEqual([r1.length, waiting()], [2, [false, true, false]]);
  p.next.dispatch("click");
  const r2 = rows();
  same(r2.slice(0, 2), r1, "a second push keeps them");
  assert.deepStrictEqual([r2.length, waiting()], [3, [false, true, false]]);
  p.next.dispatch("click");
  same(rows(), r2.slice(0, 2), "a pop drops the last row only");
  assert.deepStrictEqual(waiting(), [false, true, false], "one frame still waits on line 2");
  p.next.dispatch("click");
  same(rows(), r2.slice(0, 1), "the last pop leaves the start row");
  assert.deepStrictEqual(waiting(), [false, false, false]);
  p.back.dispatch("click");
  same(rows().slice(0, 1), r0, "going back over a pop keeps the rows below");
  assert.deepStrictEqual([rows().length, waiting()], [2, [false, true, false]]);
  p.calls.children[1].dispatch("click");
  p.back.dispatch("click");
  assert.deepStrictEqual(rows().map((r) => r.attrs.class), ["frame", "frame", "frame"], "a move clears the selection");
  go(0);
  assert.deepStrictEqual([rows().length, waiting()], [1, [false, false, false]]);
  go(3);
  assert.deepStrictEqual([rows().length, waiting()], [2, [false, true, false]]);
}

// R22: data that makes the model throw stops the page. The reason is shown, play stops, and no
// later move, key or jump does anything; data that does not parse leaves the reason in #app.
function corruptCheck(GlossModel, GlossView, page) {
  const mk = (...ch) => ({ c: "", d: 0, ch });
  const data = { source: ["a", "b"], features: [{ name: "start", line: 1 }], tables: [],
    steps: [mk(["push", { f: "g", c: 1, v: [] }]), mk(["pop", { f: "h", c: 1, v: [] }]),
      mk(["out", ["late", 0]])] };
  const sched = fakeScheduler(), { app, doc } = fakeDocument("");
  GlossView.mount(doc, GlossModel, data, sched);
  const p = parts(app, 3);
  p.play.dispatch("click");
  sched.tick();
  assert.strictEqual(p.label.textContent, "step 1 of 3");
  sched.tick();
  const msg = "the page data is corrupt: the top frame is not the one to remove";
  const shown = () => [p.failure.textContent, p.failure.classList.contains("hidden"), p.label.textContent,
    p.play.textContent, sched.live.size];
  const want = [msg, false, "step 1 of 3", "play", 0];
  assert.deepStrictEqual(shown(), want, "the error is shown and play stopped");
  const logged = sched.log.length;
  p.next.dispatch("click");
  p.buttons.last.dispatch("click");
  p.slider.value = "3";
  p.slider.dispatch("input");
  p.next.dispatch("keydown", { key: "n" });
  p.stepbox.value = "3";
  p.stepbox.dispatch("keydown", { key: "Enter" });
  p.play.dispatch("click");
  press(p.slider, " ");
  assert.deepStrictEqual(shown(), want, "later moves do nothing");
  assert.strictEqual(sched.log.length, logged, "no timer was started");
  assert.strictEqual(p.output.children.length, 0, "the later output line is not drawn");
  const valuesBefore = p.values.children.length;
  const row = p.calls.children[p.calls.children.length - 1];
  row.dispatch("click");
  assert.ok(!row.classList.contains("selected"), "a call row click after the failure selects nothing");
  assert.strictEqual(p.values.children.length, valuesBefore, "a call row click does not redraw the values");
  assert.deepStrictEqual(shown(), want, "a call row click leaves the error shown");
  // Data that does not parse at all: the page's own scripts leave the reason in #app.
  const html = fs.readFileSync(page, "utf8");
  const scripts = html.split("<script>").slice(1).map((s) => s.slice(0, s.indexOf("</script>")));
  for (const bad of ["{not json", ""]) {
    const d = fakeDocument(bad, loadCharts(html));
    const context = vm.createContext({ document: d.doc, structuredClone, setInterval() {}, clearInterval() {} });
    for (const code of scripts) vm.runInContext(code, context);
    assert.ok(d.app.textContent.startsWith("the page data is corrupt: "), JSON.stringify(d.app.textContent));
    assert.strictEqual(d.app.children.length, 0);
  }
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
  valueCheck(GlossModel, GlossView);
  tableCheck(GlossModel, GlossView);
  if (states.heads) {
    // The generic walk reads the main file's rows at every position; a program in several files
    // is checked on its own terms instead.
    realFilesCheck(GlossModel, GlossView, data, states, page);
    console.log("view ok");
    return;
  }
  const { app, doc } = fakeDocument("", loadCharts(fs.readFileSync(page, "utf8")));
  GlossView.mount(doc, GlossModel, data);
  const most = walk(app, data, states);
  pageWalk(page, data, states);
  if (data.features.some((f) => f.name === "gcd") && data.steps.length === 10) {
    leaveCheck(GlossModel, GlossView, data, fs.readFileSync(page, "utf8"));
  }
  chartPanelCheck(GlossModel, GlossView);
  textPanelsCheck(GlossModel, GlossView);
  markupCheck(GlossModel, GlossView);
  playCheck(GlossModel, GlossView);
  corruptCheck(GlossModel, GlossView, page);
  outputIdentityCheck(GlossModel, GlossView);
  callRowsCheck(GlossModel, GlossView);
  listCheck(GlossModel, GlossView);
  listCheck2(GlossModel, GlossView);
  filesCheck(GlossModel, GlossView);
  console.log("frames most " + most);
  console.log("view ok");
}

main();
