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
    var back = make(app, "button", "back", "back");
    var next = make(app, "button", "next", "next");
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
      label.textContent = "step " + m.pos + " of " + last;
      caption.textContent = m.pos === 0 ? "" : data.steps[m.pos - 1].c;
      render();
    }
    back.addEventListener("click", function () { show(m.pos - 1); });
    next.addEventListener("click", function () { show(m.pos + 1); });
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
