"use strict";
// The step page's view. It writes the page only with createElement, textContent and setAttribute
// on fixed names, so nothing the traced program printed is ever read as markup.
var GlossView = (function () {
  function mount(doc, model, data) {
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
    // The source: one row per line, a number cell and a text cell, built once.
    var source = make(app, "ol", "source");
    source.setAttribute("id", "source");
    var rows = data.source.map(function (line, i) {
      var row = make(source, "li", "row");
      make(row, "span", "no", String(i + 1));
      make(row, "span", "code", line);
      return row;
    });
    var marked = [];
    function mark(line, cls) {
      var row = rows[line - 1];
      if (row === undefined) return undefined;
      row.classList.add(cls);
      marked.push(row);
      return row;
    }
    // The calls: one row per frame, start first. A click selects the frame; a move clears it (X12).
    var calls = make(app, "ol", "calls");
    calls.setAttribute("id", "calls");
    var selected = null;
    // The values: the selected frame (the top one when none is), then the tables.
    var values = make(app, "div", "values");
    values.setAttribute("id", "values");
    // A value as nested boxes; text is written as `show` writes it, with each quote doubled.
    function draw(parent, v) {
      if (v.number !== undefined) return make(parent, "span", "num", v.number);
      if (v.text !== undefined) return make(parent, "span", "text", '"' + v.text.replace(/"/g, '""') + '"');
      if (v.truth !== undefined) return make(parent, "span", "truth", v.truth);
      if (v.nothing !== undefined) return make(parent, "span", "nothing", "nothing");
      if (v.list !== undefined) {
        var box = make(parent, "div", "list");
        v.list.forEach(function (item) { draw(make(box, "div", "cell"), item); });
        return box;
      }
      if (v.fields !== undefined) {
        var rec = make(parent, "div", "record");
        make(rec, "span", "name", v.record);
        Object.keys(v.fields).forEach(function (k) {
          var row = make(rec, "div", "field");
          make(row, "span", "key", k + ":");
          draw(row, v.fields[k]);
        });
        return rec;
      }
      throw new Error("unknown value");
    }
    function panels() {
      var frames = m.state.frames;
      var shown = selected === null ? frames.length - 1 : selected;
      calls.textContent = "";
      values.textContent = "";
      m.state.frames.forEach(function (f, i) {
        var row = make(calls, "li", i === selected ? "frame selected" : "frame");
        make(row, "span", "name", f.f);
        if (i > 0) make(row, "span", "at", "line " + f.c);
        row.addEventListener("click", function () { selected = i; panels(); });
      });
      var box = make(values, "div", "box frame");
      make(box, "span", "title", frames[shown].f);
      frames[shown].v.concat(m.state.tables).forEach(function (p, i) {
        var one = i < frames[shown].v.length ? make(box, "div", "var") : make(values, "div", "box table");
        make(one, "span", "key", p[0]);
        draw(one, p[1]);
      });
    }
    // The cursor's line is current; every open frame but start waits on its call line (P4).
    function render() {
      marked.forEach(function (row) {
        row.classList.remove("current");
        row.classList.remove("waiting");
      });
      marked = [];
      var frames = m.state.frames;
      for (var i = 1; i < frames.length; i++) mark(frames[i].c, "waiting");
      var current = mark(m.state.cursor[0], "current");
      if (current !== undefined) current.scrollIntoView({ block: "nearest" });
    }
    function show(to) {
      model.step(m, Math.max(0, Math.min(last, to)));
      selected = null;
      label.textContent = "step " + m.pos + " of " + last;
      caption.textContent = m.pos === 0 ? "" : data.steps[m.pos - 1].c;
      slider.value = String(m.pos);
      stepbox.value = String(m.pos);
      render();
      panels();
    }
    // Where each action goes; over and out come from the model (P3), first and last are 0 and N.
    function act(name) {
      var to = { first: 0, back: m.pos - 1, next: m.pos + 1, last: last,
        over: model.over(data, m.pos), out: model.out(data, m.pos) }[name];
      show(to);
    }
    // The terminal's keys (D83); play's keys come with play.
    var KEYS = { n: "next", ArrowRight: "next", b: "back", ArrowLeft: "back", o: "over", u: "out",
      g: "first", G: "last" };
    doc.addEventListener("keydown", function (e) {
      if (e.ctrlKey || e.altKey || e.metaKey) return;
      // A text field keeps all its keys; a range input keeps the arrows but not the letters.
      var t = e.target;
      if (t && (t.tagName === "TEXTAREA" || (t.tagName === "INPUT" && t.type === "text"))) return;
      if (t && t.tagName === "INPUT" && t.type === "range" && e.key.indexOf("Arrow") === 0) return;
      if (!Object.prototype.hasOwnProperty.call(KEYS, e.key)) return;
      e.preventDefault();
      act(KEYS[e.key]);
    });
    slider.addEventListener("input", function () { show(Number(slider.value)); });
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
  return { mount: mount };
})();
if (typeof document !== "undefined") {
  GlossView.mount(document, GlossModel, JSON.parse(document.getElementById("gloss-data").textContent));
} else {
  module.exports = GlossView;
}
