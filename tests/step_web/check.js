"use strict";
// Checks the step page's model (src/step/web/model.js). `--self-test` runs a built-in example.
const assert = require("assert");
const fs = require("fs");
const path = require("path");
const util = require("util");
// The optional third argument is another model.js, so a test can show a changed one is caught.
const GlossModel = require(process.argv[4] ? path.resolve(process.argv[4]) :
  path.join(__dirname, "..", "..", "src", "step", "web", "model.js"));

const n = (x) => ({ number: String(x) });
const rec = (x) => ({ record: "P", fields: { x: n(x) } });
const f = (i, name, p = []) => [["f", i], name, p];
const cur = (line) => [line, "start", 0];
const line = (a, b) => ["line", cur(a), cur(b)];
const xs = (...p) => f(0, "xs", p);
const frame1 = (p) => ({ f: "g", c: 3, v: [["p", n(p)]] });
const cond = [4, "x is 1", [["x", n(1)]], 1];
const cond2 = [5, "x is 2", [["x", n(2)]], 0];
const people = [["t", 0], "people", []];
const wide = String.fromCodePoint(0x1f600);
const bad = String.fromCodePoint(0xfffd);

// Each step is { c, d, ch } as in the page data.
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
  [line(3, 4), ["push", frame1(1)], ["cond", cond, cond2]],
  [["set", f(1, "p"), n(1), n(2)], ["set", people, { list: [] }, { list: [n(9)] }],
    ["mark", 1, people, null, 1], ["out", ["hi", 0]]],
  [["pop", frame1(2)], ["fail", [2, "boom"]], ["out", ["Bo", 1]]],
].map((ch, i) => ({ c: "step " + (i + 1), d: 0, ch }));
const SRC = JSON.stringify({ source: [], features: [{ name: "start", line: 1 }],
  tables: ["people"], steps });
// Fresh data per call, so a model that edits the data cannot hide behind a shared object.
const data = () => JSON.parse(SRC);

// The model at position p, after a change that must be refused with exactly `msg`.
function refuses(p, fn, c, msg) {
  const m = GlossModel.load(data());
  GlossModel.step(m, p);
  assert.throws(() => GlossModel[fn](m.state, c), { message: msg }, JSON.stringify(c));
}

function errors() {
  const rec0 = rec(0);
  refuses(0, "undo", ["out", ["x", 0]], "the last output is not the one to remove");
  refuses(8, "undo", ["out", ["zz", 0]], "the last output is not the one to remove");
  refuses(0, "undo", ["fail", [2, "boom"]], "the failure is not the one to remove");
  refuses(9, "undo", ["fail", [3, "x"]], "the failure is not the one to remove");
  refuses(3, "apply", ["pop", frame1(2)], "the top frame is not the one to remove");
  refuses(8, "apply", ["pop", frame1(1)], "the top frame is not the one to remove");
  refuses(7, "undo", ["push", frame1(9)], "the top frame is not the one to remove");
  refuses(3, "apply", ["forget", 0, 0, "zz", n(1)], "no zz");
  refuses(3, "apply", ["forget", 0, 5, "tmp", n(1)], "no tmp");
  refuses(3, "undo", ["forget", 0, 9, "q", n(1)], "no place for q");
  refuses(3, "apply", ["forget", 7, 0, "a", n(1)], "no frame 7");
  refuses(3, "undo", ["set", xs(["i", 1]), null, rec0], "cannot remove item 1 of xs");
  refuses(3, "undo", ["set", xs(["i", 1], ["f", "x"]), null, n(0)], "cannot remove x of item 1 of xs");
  refuses(3, "apply", ["set", xs(["i", 0]), null, rec0], "no item 0 of xs");
  refuses(3, "apply", ["set", xs(["i", 5]), null, rec0], "no item 5 of xs");
  refuses(3, "undo", ["set", xs(["i", 4]), null, rec0], "no item 4 of xs");
  refuses(3, "apply", ["set", xs(["i", 1], ["f", "y"]), null, n(0)], "no y of item 1 of xs");
  refuses(3, "apply", ["set", xs(["i", 9], ["i", 1]), null, n(0)], "no item 9 of xs");
  refuses(3, "apply", ["set", f(5, "a", [["i", 1]]), null, n(1)], "no item 1 of a");
  refuses(3, "apply", ["set", f(0, "nope", [["i", 1]]), null, n(1)], "no nope");
  refuses(3, "undo", ["set", f(0, "nope"), null, n(1)], "no nope");
  refuses(3, "apply", ["set", [["t", 4], "people", []], null, n(1)], "no people");
  refuses(3, "apply", ["set", [["t", 0], "other", []], null, n(1)], "no other");
  refuses(3, "undo", ["set", people, null, n(1)], "cannot remove people");
  const differ = "a mark's frame and its loc's frame differ";
  refuses(3, "apply", ["mark", 5, people, null, 1], "no frame 5");
  refuses(3, "undo", ["mark", 5, people, 1, null], "no frame 5");
  refuses(3, "apply", ["mark", 0, f(1, "a"), null, 1], differ);
  refuses(3, "undo", ["mark", 0, f(1, "a"), 1, null], differ);
  refuses(3, "apply", ["zap"], "unknown change zap");
  refuses(3, "undo", ["zap"], "unknown change zap");
  // A throw in the middle of a step leaves the position where it was.
  const d = data();
  d.steps[1].ch = [["forget", 0, 0, "zz", n(1)]];
  const m = GlossModel.step(GlossModel.load(d), 1);
  assert.throws(() => GlossModel.step(m, 2), { message: "no zz" });
  assert.strictEqual(m.pos, 1);
}

function selfTest() {
  errors();
  const d0 = data();
  const before = JSON.stringify(d0.steps);
  const m = GlossModel.load(d0);
  const start = GlossModel.dump(m.state);
  assert.deepStrictEqual(start, {
    cursor: [1, "start", 0], frames: [{ f: "start", c: null, v: [] }],
    tables: [["people", { list: [] }]], marks: [], cond: null, out: [], fail: null,
  });
  // With no start feature the cursor begins on line 0, as Timeline::initial does.
  const noStart = GlossModel.load({ source: [], features: [], tables: [], steps: [] });
  assert.deepStrictEqual(GlossModel.dump(noStart.state).cursor, [0, "start", 0]);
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
  assert.deepStrictEqual([end.cond, end.out.length, end.fail], [cond2, 2, [2, "boom"]]);
  // Going forward again after a full undo gives the same states; undo restores each exactly.
  for (let p = steps.length - 1; p >= 0; p--) {
    GlossModel.step(m, p);
    assert.deepStrictEqual(GlossModel.dump(m.state), seen[p], "undo to " + p);
  }
  assert.deepStrictEqual(GlossModel.dump(m.state), start);
  GlossModel.step(m, steps.length);
  assert.deepStrictEqual(GlossModel.dump(m.state), seen[steps.length]);
  assert.strictEqual(JSON.stringify(d0.steps), before, "the data was not mutated");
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
    s.state.frames.push(frame1(0));
    order.forEach(([fr, at], i) => GlossModel.apply(s.state, ["mark", fr, at, null, i + 1]));
    assert.deepStrictEqual(s.state.marks.map((k) => [k[0], k[1]]), locs);
  }
  console.log("self-test ok");
}

// Walks the case forwards then back, and compares every position with Rust's states, depth,
// over and out.
function compare(dataFile, statesFile) {
  const data = JSON.parse(fs.readFileSync(dataFile, "utf8"));
  const want = JSON.parse(fs.readFileSync(statesFile, "utf8"));
  const n = data.steps.length;
  for (const k of ["states", "depth", "over", "out"]) {
    assert.strictEqual(want[k].length, n + 1, k + " has one entry per position 0.." + n);
  }
  const m = GlossModel.load(data);
  const differs = (p, way, got, exp) => {
    if (!util.isDeepStrictEqual(got, exp)) {
      throw new Error("case differs at position " + p + " (" + way + ")\njs:   " +
        JSON.stringify(got) + "\nrust: " + JSON.stringify(exp));
    }
  };
  for (let p = 0; p <= n; p++) {
    GlossModel.step(m, p);
    differs(p, "forward", GlossModel.dump(m.state), want.states[p]);
  }
  for (let p = n; p >= 0; p--) {
    GlossModel.step(m, p);
    differs(p, "back", GlossModel.dump(m.state), want.states[p]);
  }
  for (let p = 0; p <= n; p++) {
    differs(p, "depth", GlossModel.depthAt(data, p), want.depth[p]);
    differs(p, "over", GlossModel.over(data, p), want.over[p]);
    differs(p, "out", GlossModel.out(data, p), want.out[p]);
  }
  // A single jump over every position gives the same states as walking.
  GlossModel.step(m, n);
  differs(n, "jump forward", GlossModel.dump(m.state), want.states[n]);
  GlossModel.step(m, 0);
  differs(0, "jump back", GlossModel.dump(m.state), want.states[0]);
  // P3 clamps a position past the end to n and one before the start to 0.
  const clamps = [[n + 5, n], [-1, 0]];
  for (const [at, as] of clamps) {
    differs(at, "depth clamp", GlossModel.depthAt(data, at), want.depth[as]);
    differs(at, "over clamp", GlossModel.over(data, at), want.over[as]);
    differs(at, "out clamp", GlossModel.out(data, at), want.out[as]);
  }
  console.log("case ok");
}

try {
  if (process.argv[2] === "--self-test") selfTest();
  else if (process.argv.length === 4 || process.argv.length === 5) compare(process.argv[2], process.argv[3]);
  else throw new Error("usage: check.js --self-test | check.js <data.json> <states.json> [model.js]");
} catch (e) {
  console.error(e.message);
  process.exit(1);
}
