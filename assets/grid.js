/*
Hover of the table of a grid, written only into a picture that has one. The hover script lights the frames that hold
a bright node; the cells of a table are such frames, not seen. This one runs after it and lights the title cell of
every row and column one of whose cells is bright: a title cell names the places of the frames of its cells in
data-grid-cells. A row or a column that holds no node stays dimmed.
*/
(function () {
  var script = document.currentScript;
  var svg = script && script.closest ? script.closest('svg') : document.documentElement;
  if (!svg) return;
  function all(selector) { return Array.prototype.slice.call(svg.querySelectorAll(selector)); }
  function light() {
    var frames = all('path[data-frame-id]');
    all('[data-grid-cells]').forEach(function (title) {
      var bright = title.getAttribute('data-grid-cells').split(' ').some(function (index) {
        return index !== '' && frames[index] && frames[index].hasAttribute('data-frame-bright');
      });
      if (bright) title.setAttribute('data-frame-bright', '');
    });
  }
  svg.addEventListener('pointerover', light);
  svg.addEventListener('focusin', light);
})();
