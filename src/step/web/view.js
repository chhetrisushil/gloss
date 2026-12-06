"use strict";
// The step page's view. It writes the page only with createElement, textContent and setAttribute
// on fixed names, so nothing the traced program printed is ever read as markup.
const SHOWN_ENDS = 5;
const SHOWN_MAX = 12;
var GlossView = (function () {
  // The scheduler is {setTimer, clearTimer}; the page passes its own, a test passes a fake.
  function mount(doc, model, data, scheduler) {
    var sched = scheduler || { setTimer: function () { return null; }, clearTimer: function () {} };
    var app = doc.getElementById("app");
    var m = model.load(data);
    var last = data.steps.length;
    function make(parent, tag, cls, text) {
      var el = doc.createElement(tag);
      el.setAttribute("class", cls);
      if (text !== undefined) el.textContent = text;
      parent.appendChild(el);
      return el;
    }
    var label = make(app, "p", "position");
    var caption = make(app, "p", "caption");
    caption.setAttribute("aria-live", "polite");
    // The toolbar: six buttons, the slider and the step box.
    var bar = make(app, "div", "toolbar");
    var ACTIONS = [["first", "|<"], ["back", "<"], ["next", ">"], ["over", ">>"], ["out", "^"],
      ["last", ">|"]];
    var LABELS = { first: "first step", back: "previous step", next: "next step", over: "step over",
      out: "step out", last: "last step" };
    ACTIONS.forEach(function (a) {
      var button = make(bar, "button", "btn " + a[0], a[1]);
      button.setAttribute("type", "button");
      button.setAttribute("data-action", a[0]);
      button.setAttribute("aria-label", LABELS[a[0]]);
      button.addEventListener("click", function () { act(a[0]); });
    });
    var slider = make(bar, "input", "slider");
    slider.setAttribute("type", "range");
    slider.setAttribute("id", "slider");
    slider.setAttribute("min", "0");
    slider.setAttribute("max", String(last));
    slider.setAttribute("aria-label", "step");
    var stepbox = make(bar, "input", "stepbox");
    stepbox.setAttribute("type", "text");
    stepbox.setAttribute("id", "stepbox");
    stepbox.setAttribute("aria-label", "go to step");
    var playBtn = make(bar, "button", "btn play", "play");
    playBtn.setAttribute("type", "button");
    playBtn.setAttribute("data-action", "play");
    playBtn.setAttribute("aria-label", "play or pause");
    playBtn.addEventListener("click", function () { toggle(); });
    var speedBox = make(bar, "input", "speed");
    speedBox.setAttribute("type", "range");
    speedBox.setAttribute("id", "speed");
    speedBox.setAttribute("min", "1");
    speedBox.setAttribute("max", "10");
    speedBox.setAttribute("value", "5");
    speedBox.setAttribute("aria-label", "speed");
    // Play: one timer at most. A tick is a step forward; the last step stops it.
    var playing = false, timer = null, speed = 5;
    // Set when the data proves corrupt (R22): every later move does nothing.
    var broken = false;
    function stopTimer() {
      if (timer !== null) sched.clearTimer(timer);
      timer = null;
    }
    function startTimer() {
      stopTimer();
      timer = sched.setTimer(function () { show(m.pos + 1); }, Math.round(1000 / speed));
    }
    function setPlaying(on) {
      playing = on;
      playBtn.textContent = on ? "pause" : "play";
      if (on) startTimer(); else stopTimer();
    }
    function toggle() {
      if (broken) return;
      if (playing) return setPlaying(false);
      if (last === 0) return;
      if (m.pos >= last) show(0);
      setPlaying(true);
    }
    function setSpeed(to) {
      if (isNaN(to)) return;
      var next = Math.max(1, Math.min(10, to));
      if (next === speed) return;
      speed = next;
      speedBox.value = String(speed);
      if (playing) startTimer();
    }
    // Two columns (side by side when the window is wide), each panel under a heading:
    // source and chart on the left, calls, values, condition and output on the right.
    var cols = make(app, "div", "columns");
    var left = make(cols, "div", "column left"), right = make(cols, "div", "column right");
    function panel(parent, title, keep) {
      var section = make(parent, "section", "panel");
      var heading = make(section, "h2", "heading", title);
      if (keep) keep(heading);
      return section;
    }
    // The source: one row per line, a number cell and a text cell, built once.
    // A program in several files has one set of rows per file, all built now; the panel shows the
    // file of the cursor's line (R7) and its heading says which, `Source` for the main file.
    var sourceHeading = null;
    var sourcePanel = panel(left, "Source", function (h) { sourceHeading = h; });
    var source = make(sourcePanel, "ol", "source");
    source.setAttribute("id", "source");
    var files = [{ path: null, lines: data.source }].concat((data.files || []).map(function (f) {
      return { path: f.path, lines: f.source };
    }));
    var fileRows = files.map(function (file) {
      return file.lines.map(function (line, i) {
        var row = doc.createElement("li");
        row.setAttribute("class", "row");
        make(row, "span", "no", String(i + 1));
        make(row, "span", "code", line);
        return row;
      });
    });
    var rows = fileRows[0], shownUnit = 0;
    rows.forEach(function (row) { source.appendChild(row); });
    // The unit of each feature, by its shown name; 0 (the main file) when the data has none.
    var unitOf = Object.create(null);
    data.features.forEach(function (f) { unitOf[f.name] = f.unit || 0; });
    function showFile(unit) {
      if (unit === shownUnit) return;
      rows.forEach(function (row) { source.removeChild(row); });
      rows = fileRows[unit];
      rows.forEach(function (row) { source.appendChild(row); });
      shownUnit = unit;
      sourceHeading.textContent = unit === 0 ? "Source" : "Source " + files[unit].path;
    }
    // The calls: one row per frame, start first. A click selects the frame; a move clears it (X12).
    // A move of one step adds or drops rows at the end only, so the rest are kept (M8).
    var calls = make(panel(right, "Calls"), "ol", "calls");
    calls.setAttribute("id", "calls");
    var selected = null, callRows = [], callLines = [], callUnits = [], waits = Object.create(null), current = null;
    // Rows of the source that frames wait on, counted: two frames may wait on one line of a file.
    function wait(unit, line, by) {
      var key = unit + ":" + line;
      var n = (waits[key] || 0) + by, row = fileRows[unit][line - 1];
      waits[key] = n;
      if (row === undefined) return;
      if (n > 0) row.classList.add("waiting"); else row.classList.remove("waiting");
    }
    function addFrame(i) {
      var f = m.state.frames[i];
      var row = make(calls, "li", "frame");
      make(row, "span", "name", f.f);
      // A frame's call line is in the file of the frame below it.
      var unit = i > 0 ? unitOf[m.state.frames[i - 1].f] || 0 : 0;
      if (i > 0) {
        make(row, "span", "at", "line " + f.c);
        wait(unit, f.c, 1);
      }
      row.addEventListener("click", function () {
        guarded(function () {
          if (selected !== null && callRows[selected] !== undefined) callRows[selected].classList.remove("selected");
          selected = i;
          row.classList.add("selected");
          frameValues();
          chart();
        });
      });
      callRows.push(row);
      callLines.push(f.c);
      callUnits.push(unit);
    }
    function dropFrame() {
      var row = callRows.pop(), line = callLines.pop(), unit = callUnits.pop();
      calls.removeChild(row);
      if (callRows.length > 0) wait(unit, line, -1);
    }
    // The values: the selected frame (the top one when none is), then the tables.
    var values = make(panel(right, "Values"), "div", "values");
    values.setAttribute("id", "values");
    // The item a loop is on in the list at `loc`, or 0: a mark belongs to a list by its exact Loc,
    // path included (P8). A frame's mark is found only while that frame is the one shown.
    // All marks on the list (loops in two frames can mark one table), sorted, each once, in range.
    function markedItems(key, n) {
      var items = [];
      m.state.marks.forEach(function (k) {
        if (JSON.stringify(k[1]) === key && k[2] >= 1 && k[2] <= n && items.indexOf(k[2]) < 0) {
          items.push(k[2]);
        }
      });
      return items.sort(function (a, b) { return a - b; });
    }
    // Rust's charts (P10) move in once and show one at a time; the view builds no SVG.
    var chartBox = make(panel(left, "Chart"), "div", "chartpanel");
    chartBox.setAttribute("id", "chart");
    var charts = Object.create(null), shownChart = null, lit = [];
    doc.getElementById("charts").querySelectorAll(".chart").forEach(function (c) {
      c.classList.add("hidden");
      charts[c.getAttribute("data-feature")] = c;
      chartBox.appendChild(c);
    });
    // An end cursor lights the end box only; a line lights its boxes, never the end box (P4).
    function showChart(feature, at) {
      var c = charts[feature];
      if (shownChart !== c) {
        if (shownChart) shownChart.classList.add("hidden");
        if (c) c.classList.remove("hidden");
        shownChart = c;
      }
      lit.forEach(function (s) { s.classList.remove("running"); });
      lit = [];
      if (!c || at === null) return;
      var query = at[2] ? "[data-end]" : '[data-line="' + at[0] + '"]';
      c.querySelectorAll(query).forEach(function (s) {
        if (!at[2] && s.getAttribute("data-end") !== null) return;
        s.classList.add("running");
        lit.push(s);
      });
      if (lit.length > 0) lit[0].scrollIntoView({ block: "nearest" });
    }
    // The cursor's feature, or the selected frame's; boxes light only on the cursor's own
    // feature's chart, and never for a frame below the top (X12, R27).
    function chart() {
      var frames = m.state.frames, cur = m.state.cursor;
      if (selected === null) showChart(cur[1], cur);
      else {
        var f = frames[selected].f;
        showChart(f, selected === frames.length - 1 && f === cur[1] ? cur : null);
      }
    }
    // The condition, the output and the failure: text only, redrawn on every move.
    var cond = make(panel(right, "Condition"), "div", "condition");
    cond.setAttribute("id", "condition");
    var outPanel = panel(right, "Output");
    var output = make(outPanel, "pre", "output");
    output.setAttribute("id", "output");
    var failure = make(outPanel, "div", "failure hidden");
    failure.setAttribute("id", "failure");
    function condition() {
      cond.textContent = "";
      var c = m.state.cond;
      if (c === null) return;
      make(cond, "span", "text", c[1]);
      c[2].forEach(function (p) {
        var one = make(cond, "span", "var");
        make(one, "span", "key", p[0] + " =");
        draw(one, p[1], [["c", 0], p[0], []]);
      });
      make(cond, "span", "result", c[3] ? "yes" : "no");
    }
    // The output only grows or shrinks at its end, so only the lines that differ are touched
    // (P19), and the failure is written only when its text changes.
    var outLines = [], failText = null;
    function showFailure(text) {
      failText = text;
      failure.textContent = text === null ? "" : text;
      if (text === null) failure.classList.add("hidden"); else failure.classList.remove("hidden");
    }
    function outputs() {
      var out = m.state.out;
      while (outLines.length > out.length) output.removeChild(outLines.pop());
      for (var i = outLines.length; i < out.length; i++) {
        outLines.push(make(output, "span", out[i][1] ? "answer" : "line", out[i][0]));
      }
      var f = m.state.fail, text = f === null ? null : "failure " + f[0] + ": " + f[1];
      if (text !== failText) showFailure(text);
    }
    // Lists the reader opened, by Loc: it holds the frame's index for a frame's list.
    var expanded = {}, frameSet = "";
    function redraw(root) {
      if (root[0] === "f") frameValues(); else if (root[0] === "c") condition(); else tableValues(root[1]);
    }
    // A value as nested boxes; text is written as `show` writes it, with each quote doubled.
    // `loc` is where the value is, as the model writes it: [root, name, path].
    function draw(parent, v, loc) {
      if (v.number !== undefined) return make(parent, "span", "num", v.number);
      if (v.text !== undefined) return make(parent, "span", "text", '"' + v.text.replace(/"/g, '""') + '"');
      if (v.truth !== undefined) return make(parent, "span", "truth", v.truth);
      if (v.nothing !== undefined) return make(parent, "span", "nothing", "nothing");
      if (v.list !== undefined) {
        var box = make(parent, "div", "list");
        var key = JSON.stringify(loc), n = v.list.length, at = markedItems(key, n);
        // A list of 12 or fewer forgets that it was opened, so one that grows again starts cut.
        if (n <= SHOWN_MAX) delete expanded[key];
        var cut = n > SHOWN_MAX && expanded[key] !== true;
        // The plan: item numbers, and a negative number for a `more` cell hiding that many. The
        // marked item in the hidden middle stays, with a `more` cell on each side that hides any.
        var plan = [], lo = SHOWN_ENDS, hi = n - SHOWN_ENDS;
        var span = function (a, b) { for (var k = a; k <= b; k++) plan.push(k); };
        var gap = function (c) { if (c > 0) plan.push(-c); };
        if (!cut) span(1, n);
        else {
          span(1, lo);
          var prev = lo;
          at.forEach(function (k) {
            if (k > lo && k <= hi) { gap(k - 1 - prev); plan.push(k); prev = k; }
          });
          gap(hi - prev);
          span(hi + 1, n);
        }
        plan.forEach(function (k) {
          if (k < 0) {
            var more = make(box, "div", "more", "… " + -k + " more");
            more.addEventListener("click", function () { expanded[key] = true; redraw(loc[0]); });
            return;
          }
          draw(make(box, "div", at.indexOf(k) >= 0 ? "cell marker" : "cell"), v.list[k - 1],
            [loc[0], loc[1], loc[2].concat([["i", k]])]);
        });
        return box;
      }
      if (v.fields !== undefined) {
        var rec = make(parent, "div", "record");
        make(rec, "span", "name", v.record);
        Object.keys(v.fields).forEach(function (k) {
          var row = make(rec, "div", "field");
          make(row, "span", "key", k + ":");
          draw(row, v.fields[k], [loc[0], loc[1], loc[2].concat([["f", k]])]);
        });
        return rec;
      }
      throw new Error("unknown value");
    }
    // A box is made apart and put in its old place, so the order of the values panel is kept.
    var frameBox = null, tableBoxes = [];
    function box(cls, old) {
      var el = doc.createElement("div");
      el.setAttribute("class", cls);
      if (old) values.replaceChild(el, old); else values.appendChild(el);
      return el;
    }
    function frameValues() {
      var frames = m.state.frames;
      var shown = selected === null ? frames.length - 1 : selected;
      frameBox = box("box frame", frameBox);
      make(frameBox, "span", "title", frames[shown].f);
      frames[shown].v.forEach(function (p) {
        var one = make(frameBox, "div", "var");
        make(one, "span", "key", p[0]);
        draw(one, p[1], [["f", shown], p[0], []]);
      });
    }
    // Table i is drawn again only when the step crossed a change at it (P19): a table can be large.
    function tableValues(i) {
      var t = m.state.tables[i];
      tableBoxes[i] = box("box table", tableBoxes[i]);
      make(tableBoxes[i], "span", "key", t[0]);
      draw(tableBoxes[i], t[1], [["t", i], t[0], []]);
    }
    // `full` rebuilds the call rows (a jump); otherwise they differ at the end only.
    function panels(dirty, full) {
      var frames = m.state.frames;
      while (callRows.length > (full ? 0 : frames.length)) dropFrame();
      while (callRows.length < frames.length) addFrame(callRows.length);
      frameValues();
      m.state.tables.forEach(function (_table, i) {
        if (dirty === null || dirty.indexOf(i) >= 0) tableValues(i);
      });
    }
    // The tables a step touches: the root of every set and marker change, `["t", index]`.
    function touched(step) {
      return data.steps[step].ch.reduce(function (list, c) {
        var at = c[0] === "set" ? c[1] : c[0] === "mark" ? c[2] : null;
        if (at !== null && at[0][0] === "t") list.push(at[0][1]);
        return list;
      }, []);
    }
    // The cursor's line is current; every open frame but start waits on its call line (P4).
    function render() {
      if (current !== null) current.classList.remove("current");
      // The file of the cursor's line (R7): at a leave the step's own, else the cursor feature's.
      var cur = m.state.cursor;
      showFile(cur[2] && m.pos > 0 ? data.steps[m.pos - 1].u || 0 : unitOf[cur[1]] || 0);
      current = rows[m.state.cursor[0] - 1] || null;
      if (current !== null) {
        current.classList.add("current");
        current.scrollIntoView({ block: "nearest" });
      }
    }
    function move(to) {
      var from = m.pos;
      model.step(m, Math.max(0, Math.min(last, to)));
      var d = Math.abs(m.pos - from);
      var moved = d === 1 ? touched(Math.min(from, m.pos)) : null;
      if (selected !== null) {
        if (callRows[selected] !== undefined) callRows[selected].classList.remove("selected");
        selected = null;
      }
      label.textContent = "step " + m.pos + " of " + last;
      caption.textContent = m.pos === 0 ? "" : data.steps[m.pos - 1].c;
      slider.value = String(m.pos);
      stepbox.value = String(m.pos);
      // A push or a pop (or a jump, which may do either) closes every list the reader opened.
      // One step changes the top of the stack only, so its depth and top frame tell (M8).
      var frames = m.state.frames, top = frames[frames.length - 1];
      var set = frames.length + ":" + top.f + ":" + top.c;
      if (set !== frameSet || d > 1) {
        // A table's box that is not touched is not redrawn, so an opened one must be, to close.
        if (Object.keys(expanded).length > 0) moved = null;
        expanded = {};
      }
      frameSet = set;
      render();
      chart();
      condition();
      outputs();
      panels(moved, d > 1);
      if (playing && m.pos >= last) setPlaying(false);
    }
    // Corrupt page data makes the model throw part-way through a step (R22). The page stops:
    // no timer, no move, and the reason is shown in the failure box.
    function guarded(fn) {
      if (broken) return;
      try {
        fn();
      } catch (e) {
        broken = true;
        setPlaying(false);
        showFailure("the page data is corrupt: " + (e && e.message !== undefined ? e.message : String(e)));
      }
    }
    function show(to) { guarded(function () { move(to); }); }
    // Where each action goes; over and out come from the model (P3), first and last are 0 and N.
    function act(name) {
      guarded(function () {
        var to = { first: 0, back: m.pos - 1, next: m.pos + 1, last: last,
          over: model.over(data, m.pos), out: model.out(data, m.pos) }[name];
        show(to);
      });
    }
    // The terminal's keys (D83), then play's: space toggles, + and - move the speed by 1.
    var KEYS = { n: "next", ArrowRight: "next", b: "back", ArrowLeft: "back", o: "over", u: "out",
      g: "first", G: "last" };
    doc.addEventListener("keydown", function (e) {
      if (e.ctrlKey || e.altKey || e.metaKey) return;
      // A text field keeps all its keys; a range input keeps the arrows but not the letters.
      var t = e.target;
      if (t && (t.tagName === "TEXTAREA" || (t.tagName === "INPUT" && t.type === "text"))) return;
      if (t && t.tagName === "INPUT" && t.type === "range" && e.key.indexOf("Arrow") === 0) return;
      if (e.key === "+" || e.key === "-") {
        e.preventDefault();
        setSpeed(speed + (e.key === "+" ? 1 : -1));
        return;
      }
      if (e.key === " ") {
        // A focused button is clicked by the browser: toggling here too would toggle twice.
        if (t && t.tagName === "BUTTON") return;
        e.preventDefault();
        if (e.repeat) return;
        toggle();
        return;
      }
      if (!Object.prototype.hasOwnProperty.call(KEYS, e.key)) return;
      e.preventDefault();
      act(KEYS[e.key]);
    });
    slider.addEventListener("input", function () { show(Number(slider.value)); });
    speedBox.addEventListener("input", function () { setSpeed(parseFloat(speedBox.value)); });
    // Enter jumps to the number in the box, spaces around it ignored; anything else is rewritten.
    stepbox.addEventListener("keydown", function (e) {
      if (e.key !== "Enter") return;
      e.preventDefault();
      var text = String(stepbox.value).trim();
      show(/^-?[0-9]+$/.test(text) ? Number(text) : m.pos);
    });
    show(0);
    return { show: show, model: m };
  }
  // The data could not be read at all (R22): the page says so in place of the view.
  function unreadable(doc, e) {
    doc.getElementById("app").textContent = "the page data is corrupt: " + (e && e.message !== undefined ? e.message : String(e));
  }
  return { mount: mount, unreadable: unreadable };
})();
if (typeof document !== "undefined") {
  try {
  GlossView.mount(document, GlossModel, JSON.parse(document.getElementById("gloss-data").textContent), typeof setInterval === "function" ? { setTimer: function (f, ms) { return setInterval(f, ms); }, clearTimer: function (id) { clearInterval(id); } } : undefined);
  } catch (e) { GlossView.unreadable(document, e); }
} else {
  module.exports = GlossView;
}
