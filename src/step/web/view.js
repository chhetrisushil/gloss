"use strict";
// The step page's view. It writes the page only with createElement, textContent and setAttribute
// on fixed names, so nothing the traced program printed is ever read as markup.
var GlossView = (function () {
  function mount(doc, model, data) {
    var app = doc.getElementById("app");
    var m = model.load(data);
    var last = data.steps.length;
    function make(tag, cls, text) {
      var el = doc.createElement(tag);
      el.setAttribute("class", cls);
      if (text !== undefined) el.textContent = text;
      app.appendChild(el);
      return el;
    }
    var label = make("p", "position");
    var caption = make("p", "caption");
    var back = make("button", "back", "back");
    var next = make("button", "next", "next");
    function show(to) {
      model.step(m, Math.max(0, Math.min(last, to)));
      label.textContent = "step " + m.pos + " of " + last;
      caption.textContent = m.pos === 0 ? "" : data.steps[m.pos - 1].c;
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
