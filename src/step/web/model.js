// The step page's model: the JavaScript twin of src/step/model.rs. The state has the JSON
// shapes of Model::dump, so `dump` of it equals the Rust dump at every position.
// Needs structuredClone: node 17 or later, or a browser from 2022 or later.
var GlossModel = (function () {
  "use strict";
  var has = Object.prototype.hasOwnProperty;

  // The only list append in this file; every growing list goes through it.
  function appendItem(list, v) {
    list.push(v);
  }
  function copy(v) {
    return structuredClone(v);
  }
  // A list or record is edited in place once it is in the state, so it must not be the data's
  // object. A scalar leaf is only ever replaced, so it is shared.
  function own(v) {
    return v.list === undefined && v.fields === undefined ? v : copy(v);
  }
  function same(a, b) {
    return JSON.stringify(a) === JSON.stringify(b);
  }

  // Compares by Unicode code point, as Rust's str Ord does; `<` would compare UTF-16 units.
  function cmpStr(a, b) {
    var i = 0, j = 0;
    while (i < a.length && j < b.length) {
      var x = a.codePointAt(i), y = b.codePointAt(j);
      if (x !== y) return x < y ? -1 : 1;
      i += x > 0xffff ? 2 : 1;
      j += y > 0xffff ? 2 : 1;
    }
    return i < a.length ? 1 : j < b.length ? -1 : 0;
  }
  function cmpNum(a, b) {
    return a < b ? -1 : a > b ? 1 : 0;
  }
  function cmpSeg(a, b) {
    if (a[0] !== b[0]) return a[0] === "f" ? -1 : 1;
    return a[0] === "i" ? cmpNum(a[1], b[1]) : cmpStr(a[1], b[1]);
  }
  // Frame, root kind (frame before table), root index, name, path segments, shorter path first.
  function cmpLoc(a, b) {
    var c = cmpNum(a[0][0] === "f" ? 0 : 1, b[0][0] === "f" ? 0 : 1) ||
      cmpNum(a[0][1], b[0][1]) || cmpStr(a[1], b[1]);
    for (var i = 0; c === 0 && i < a[2].length && i < b[2].length; i++) {
      c = cmpSeg(a[2][i], b[2][i]);
    }
    return c || cmpNum(a[2].length, b[2].length);
  }
  function cmpMark(m, frame, at) {
    return cmpNum(m[0], frame) || cmpLoc(m[1], at);
  }
  // Refuses, as Rust does, a frame that does not exist and a loc on another frame.
  function setMark(state, frame, at, item) {
    if (!state.frames[frame]) throw new Error("no frame " + frame);
    if (at[0][0] === "f" && at[0][1] !== frame) {
      throw new Error("a mark's frame and its loc's frame differ");
    }
    var lo = 0, hi = state.marks.length;
    while (lo < hi) {
      var mid = (lo + hi) >> 1;
      if (cmpMark(state.marks[mid], frame, at) < 0) lo = mid + 1; else hi = mid;
    }
    var found = lo < state.marks.length && cmpMark(state.marks[lo], frame, at) === 0;
    if (found && item !== null) state.marks[lo][2] = item;
    else if (found) state.marks.splice(lo, 1);
    else if (item !== null) state.marks.splice(lo, 0, [frame, at, item]);
  }

  function written(name, path, n) {
    var s = name;
    for (var i = 0; i < n; i++) {
      s = (path[i][0] === "i" ? "item " + path[i][1] : path[i][1]) + " of " + s;
    }
    return s;
  }
  // A Gloss field name is an identifier, so a record's JSON object has no duplicate or
  // integer-like keys and key order never matters here.
  function stepOf(v, seg) {
    if (seg[0] === "i" && v.list !== undefined) return v.list[seg[1] - 1];
    if (seg[0] === "f" && v.fields !== undefined && has.call(v.fields, seg[1])) {
      return v.fields[seg[1]];
    }
    return undefined;
  }
  function putPath(root, at, v) {
    var path = at[2], cur = root, last = path[path.length - 1], n;
    for (n = 0; n < path.length - 1; n++) {
      cur = stepOf(cur, path[n]);
      if (cur === undefined) throw new Error("no " + written(at[1], path, n + 1));
    }
    if (last[0] === "i" && cur.list !== undefined) {
      var l = cur.list, k = last[1];
      if (v !== null && k >= 1 && k <= l.length) { l[k - 1] = v; return; }
      if (v !== null && k === l.length + 1) { appendItem(l, v); return; }
      if (v === null && k >= 1 && k === l.length) { l.pop(); return; }
    } else if (last[0] === "f" && v !== null && stepOf(cur, last) !== undefined) {
      cur.fields[last[1]] = v;
      return;
    }
    var text = written(at[1], path, path.length);
    throw new Error((v === null && stepOf(cur, last) !== undefined ? "cannot remove " : "no ") + text);
  }
  // Replaces, creates or removes (null) the spot `at` names. The messages are Rust's.
  function put(state, at, v) {
    var kind = at[0][0], i = at[0][1], name = at[1], path = at[2];
    if (v !== null) v = own(v);
    var holder = kind === "t" ? state.tables : (state.frames[i] || {}).v;
    if (holder === undefined || (kind === "t" && !holder[i])) {
      throw new Error("no " + written(name, path, path.length));
    }
    if (kind === "t" && holder[i][0] !== name) throw new Error("no " + name);
    var vars = kind === "t" ? [holder[i]] : holder;
    var index = vars.findIndex(function (p) { return p[0] === name; });
    if (path.length > 0) {
      if (index < 0) throw new Error("no " + name);
      return putPath(vars[index][1], at, v);
    }
    if (index >= 0 && v !== null) vars[index][1] = v;
    else if (index >= 0 && kind === "f") vars.splice(index, 1);
    else if (index < 0 && v !== null) appendItem(vars, [name, v]);
    else throw new Error(index >= 0 ? "cannot remove " + name : "no " + name);
  }

  function popFrame(state, f) {
    if (!same(state.frames[state.frames.length - 1], f)) {
      throw new Error("the top frame is not the one to remove");
    }
    state.frames.pop();
  }
  function varsOf(state, frame) {
    if (!state.frames[frame]) throw new Error("no frame " + frame);
    return state.frames[frame].v;
  }

  function apply(state, c) {
    switch (c[0]) {
      case "line": state.cursor = c[2]; break;
      case "push": appendItem(state.frames, copy(c[1])); break;
      case "pop": popFrame(state, c[1]); break;
      case "set": put(state, c[1], c[3]); break;
      case "forget":
        var vs = varsOf(state, c[1]);
        if (!vs[c[2]] || vs[c[2]][0] !== c[3]) throw new Error("no " + c[3]);
        vs.splice(c[2], 1);
        break;
      case "mark": setMark(state, c[1], c[2], c[4]); break;
      case "cond": state.cond = c[2]; break;
      case "out": appendItem(state.out, c[1]); break;
      case "fail": state.fail = c[1]; break;
      default: throw new Error("unknown change " + c[0]);
    }
  }
  function undo(state, c) {
    switch (c[0]) {
      case "line": state.cursor = c[1]; break;
      case "push": popFrame(state, c[1]); break;
      case "pop": appendItem(state.frames, copy(c[1])); break;
      case "set": put(state, c[1], c[2]); break;
      case "forget":
        var vs = varsOf(state, c[1]);
        if (c[2] > vs.length) throw new Error("no place for " + c[3]);
        vs.splice(c[2], 0, [c[3], own(c[4])]);
        break;
      case "mark": setMark(state, c[1], c[2], c[3]); break;
      case "cond": state.cond = c[1]; break;
      case "out":
        if (!same(state.out[state.out.length - 1], c[1])) {
          throw new Error("the last output is not the one to remove");
        }
        state.out.pop();
        break;
      case "fail":
        if (!same(state.fail, c[1])) throw new Error("the failure is not the one to remove");
        state.fail = null;
        break;
      default: throw new Error("unknown change " + c[0]);
    }
  }

  // Position 0: one start frame, empty tables, the cursor on start's line.
  function load(data) {
    var start = data.features.filter(function (f) { return f.name === "start"; })[0];
    return {
      data: data,
      pos: 0,
      state: {
        cursor: [start ? start.line : 1, "start", 0],
        frames: [{ f: "start", c: null, v: [] }],
        tables: data.tables.map(function (t) { return [t, { list: [] }]; }),
        marks: [], cond: null, out: [], fail: null
      }
    };
  }
  // Moves m.pos to `to`: forwards applies a step's changes in order, back undoes them in reverse.
  // m.pos moves only after a whole step, so a throw leaves it unchanged and rethrows. Rust built
  // the data, so a throw means the page data is corrupt and the model is not used again.
  function step(m, to) {
    var steps = m.data.steps, i;
    if (!Number.isInteger(to) || to < 0 || to > steps.length) throw new RangeError("no position " + to);
    while (m.pos < to) {
      var ch = steps[m.pos].ch;
      for (i = 0; i < ch.length; i++) apply(m.state, ch[i]);
      m.pos++;
    }
    while (m.pos > to) {
      var back = steps[m.pos - 1].ch;
      for (i = back.length - 1; i >= 0; i--) undo(m.state, back[i]);
      m.pos--;
    }
    return m;
  }
  // Clones the whole state: for tests and the comparison script only, never per step in a view.
  function dump(state) {
    return copy(state);
  }

  // P3: each step carries the depth `d` of its event; position p has the depth of step p.
  function depthAt(data, pos) {
    var n = data.steps.length;
    return pos <= 0 ? 0 : data.steps[Math.min(pos, n) - 1].d;
  }
  // The first position after `from` whose depth passes `ok` against the depth at `from`, else the end.
  function nextWhere(data, from, ok) {
    var n = data.steps.length, here = depthAt(data, from);
    for (var q = Math.min(Math.max(from, 0), n) + 1; q <= n; q++) {
      if (ok(depthAt(data, q), here)) return q;
    }
    return n;
  }
  function over(data, pos) {
    return nextWhere(data, pos, function (d, here) { return d <= here; });
  }
  function out(data, pos) {
    return nextWhere(data, pos, function (d, here) { return d < here; });
  }

  return {
    load: load, apply: apply, undo: undo, step: step, dump: dump,
    depthAt: depthAt, over: over, out: out
  };
})();
if (typeof module !== "undefined") module.exports = GlossModel;
