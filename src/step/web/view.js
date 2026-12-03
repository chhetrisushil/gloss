"use strict";
// The step page's view. It writes the page only with createElement, textContent and setAttribute
// on fixed names, so nothing the traced program printed is ever read as markup.
var GlossView = (function () {
  function mount(doc, model, data) {
    var app = doc.getElementById("app");
    var label = doc.createElement("p");
    label.textContent = "step 0 of " + data.steps.length;
    app.appendChild(label);
    return label;
  }
  return { mount: mount };
})();
if (typeof document !== "undefined") {
  GlossView.mount(document, GlossModel, JSON.parse(document.getElementById("gloss-data").textContent));
} else {
  module.exports = GlossView;
}
