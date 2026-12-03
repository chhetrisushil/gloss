"use strict";
// Checks the step page's model (src/step/web/model.js). `--self-test` runs a built-in example.
const assert = require("assert");
const path = require("path");
const GlossModel = require(path.join(__dirname, "..", "..", "src", "step", "web", "model.js"));

const n = (x) => ({ number: String(x) });
const rec = (x) => ({ record: "P", fields: { x: n(x) } });
const f = (i, name, p = []) => [["f", i], name, p];
const cur = (line) => [line, "start", 0];
const line = (a, b) => ["line", cur(a), cur(b)];
const xs = (...p) => f(0, "xs", p);
const frame1 = (p) => ({ f: "g", c: 3, v: [["p", n(p)]] });
const cond = [4, "x is 1", [["x", n(1)]], 1];
const people = [["t", 0], "people", []];
const wide = String.fromCodePoint(0x1f600);
const bad = String.fromCodePoint(0xfffd);

// Each step is { c, l, d, ch } as in the page data.
const loopTurn = [
  line(2, 3),
  ["set", f(0, "it"), null, rec(1)],
  ["set", f(0, "it", [["f", "x"]]), n(1), n(5)],
  ["set", xs(["i", 1], ["f", "x"]), n(1), n(5)],
  ["mark", 0, xs(), null, 1],
];
const steps = [
  [line(1, 2), ["set", xs(), null, { list: [rec(1), rec(2)] }], ["set", f(0, "n"), null, n(5)],
    ["set", f(0, "tmp"), null, n(7)]],
  [["forget", 0, 1, "n", n(5)]],
  [line(2, 2), ["set", xs(["i", 3]), null, rec(3)]],
  loopTurn,
  [["mark", 0, xs(), 1, 2]],
  [["mark", 0, xs(), 2, null], ["cond", null, cond], ["forget", 0, 2, "it", rec(5)]],
  [line(3, 4), ["push", frame1(1)]],
  [["set", f(1, "p"), n(1), n(2)], ["set", people, { list: [] }, { list: [n(9)] }],
    ["mark", 1, people, null, 1], ["out", ["hi", 0]]],
  [["pop", frame1(2)], ["fail", [2, "boom"]], ["out", ["Bo", 1]]],
].map((ch, i) => ({ c: "step " + (i + 1), l: i + 1, d: 0, ch }));

function data() {
  return { title: "t", source: [], features: [{ name: "start", line: 1 }], tables: ["people"], steps };
}

function selfTest() {
  const m = GlossModel.load(data());
  const start = GlossModel.dump(m.state);
  assert.deepStrictEqual(start, {
    cursor: [1, "start", 0], frames: [{ f: "start", c: null, v: [] }],
    tables: [["people", { list: [] }]], marks: [], cond: null, out: [], fail: null,
  });
  const seen = [start];
  for (let p = 1; p <= steps.length; p++) {
    GlossModel.step(m, p);
    seen.push(GlossModel.dump(m.state));
  }
  const end = m.state;
  assert.deepStrictEqual(end.frames.map((x) => x.f), ["start"]);
  assert.deepStrictEqual(end.frames[0].v.map((p) => p[0]), ["xs", "tmp"]);
  assert.deepStrictEqual(end.frames[0].v[0][1].list.map((r) => r.fields.x), [n(5), n(2), n(3)]);
  assert.deepStrictEqual(end.tables, [["people", { list: [n(9)] }]]);
  assert.deepStrictEqual(end.marks, [[1, people, 1]]);
  assert.deepStrictEqual([end.cond, end.out.length, end.fail], [cond, 2, [2, "boom"]]);
  // Going forward again after a full undo gives the same states; undo restores each exactly.
  for (let p = steps.length - 1; p >= 0; p--) {
    GlossModel.step(m, p);
    assert.deepStrictEqual(GlossModel.dump(m.state), seen[p], "undo to " + p);
  }
  assert.deepStrictEqual(GlossModel.dump(m.state), start);
  GlossModel.step(m, steps.length);
  assert.deepStrictEqual(GlossModel.dump(m.state), seen[steps.length]);
  assert.deepStrictEqual(steps, data().steps, "the data was not mutated");
  assert.throws(() => GlossModel.step(m, steps.length + 1), RangeError);

  // Applying a step's changes in reverse on the way forward fails the multi-change loop turn.
  const wrong = GlossModel.load(data());
  GlossModel.step(wrong, 3);
  assert.throws(() => {
    for (const c of loopTurn.slice().reverse()) GlossModel.apply(wrong.state, c);
  }, /no it/);
  const right = GlossModel.load(data());
  GlossModel.step(right, 4);
  assert.deepStrictEqual(right.state.marks, [[0, xs(), 1]]);

  // Marks keep the Rust order whatever the insert order, with names by code point.
  assert.ok(wide < bad, "UTF-16 order would put the emoji first");
  const locs = [[0, f(0, "a")], [0, f(0, "a", [["f", "z"]])], [0, f(0, "a", [["i", 2]])],
    [0, f(0, "a", [["i", 2], ["f", "f"]])], [0, f(0, "a", [["i", 10]])], [0, f(0, "é")],
    [0, f(0, bad)], [0, f(0, wide)], [0, [["t", 0], "zz", []]], [0, [["t", 1], "a", []]], [1, f(1, "a")]];
  for (const order of [locs, locs.slice().reverse()]) {
    const s = GlossModel.load(data());
    order.forEach(([fr, at], i) => GlossModel.apply(s.state, ["mark", fr, at, null, i + 1]));
    assert.deepStrictEqual(s.state.marks.map((k) => [k[0], k[1]]), locs);
  }
  console.log("self-test ok");
}

try {
  if (process.argv[2] === "--self-test") selfTest();
  else throw new Error("usage: check.js --self-test");
} catch (e) {
  console.error(e.message);
  process.exit(1);
}
