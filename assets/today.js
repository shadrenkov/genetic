// The today line of a Gantt chart with its triangles, drawn at `data-today-x`: moved to the reader's moment when
// the picture runs its scripts, or hidden when that moment lies outside the scale. The periods of the scale stand on the line: the first moment of each in
// minutes from 1970-01-01 00:00 of the reader's clock, its length in minutes, its left edge and its width.
(function () {
  var script = document.currentScript;
  var svg = script && script.closest ? script.closest('svg') : document.documentElement;
  if (!svg) return;
  var line = svg.querySelector('[data-today-periods]');
  if (!line) return;
  var MINUTE = 60000; // milliseconds
  var now = new Date();
  var moment = Math.floor(Date.UTC(now.getFullYear(), now.getMonth(), now.getDate(), now.getHours(), now.getMinutes()) / MINUTE);
  var x = null;
  line.getAttribute('data-today-periods').split(' ').forEach(function (period) {
    var p = period.split(',').map(Number);
    if (moment >= p[0] && moment < p[0] + p[1]) x = p[2] + p[3] * (moment - p[0]) / p[1];
  });
  if (x === null) { line.setAttribute('display', 'none'); return; }
  line.setAttribute('transform', 'translate(' + (x - Number(line.getAttribute('data-today-x'))).toFixed(2) + ' 0)');
  line.removeAttribute('display');
})();
