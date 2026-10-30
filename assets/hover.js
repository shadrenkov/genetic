/*
Hover highlighting of the diagram. The renderer embeds the script into the SVG; the script works within its own diagram.
    * Cursor on a node: the node is selected, its neighbours and relations are bright, the rest is dimmed; dots run along the relations.
    * Cursor on a relation or its label: the relation and both its nodes are bright, the rest is dimmed; nothing runs along it.
    * A frame with no bright node inside is dimmed with the rest.
    * A relation with a hint shows its hint block while the cursor is on it.
Attributes and classes follow the Archify viewer (Archify.focus), styles are in style.css. Source map — docs/archify-map.md.
*/
(function () {
  var script = document.currentScript;
  var svg = script && script.closest ? script.closest('svg') : document.documentElement;
  if (!svg) return;

  // A picture opened as a document of its own takes its theme from the address: picture.svg#dark or picture.svg#light.
  // A page that shows the picture in <object> switches the theme this way.
  function themeFromAddress() {
    var theme = location.hash.slice(1);
    if (theme === 'dark' || theme === 'light') svg.setAttribute('data-theme', theme);
  }
  if (svg === document.documentElement) {
    themeFromAddress();
    window.addEventListener('hashchange', themeFromAddress);
  }
  var NS = 'http://www.w3.org/2000/svg';
  var current = null;

  function all(selector) { return Array.prototype.slice.call(svg.querySelectorAll(selector)); }
  function nodeEl(id) { return svg.querySelector('[data-node-id="' + id + '"]'); }
  function edgePath(id) { return svg.querySelector('path[data-edge-id="' + id + '"]'); }
  function mark(el, name) { if (el) el.setAttribute(name, ''); }
  // Glow of a line. The filters in <defs> are sized by the bounding box of the element, and a straight line has a
  // zero-height one, so a line gets a copy of the filter with a region of its own: the line's box in user units with
  // a margin for the blur. WebKit stops drawing an element whose filter region is above about 16 million device
  // pixels, so a region that large — a long line on a diagram that fills a large window — gets no glow.
  var GLOW_MARGIN = 16;
  var GLOW_PIXELS = 12e6;
  var still = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  var glows = 0;
  function glow(el, name) {
    var base = svg.querySelector('#' + name);
    if (!base || !el || !el.getBBox) return;
    var box = el.getBBox();
    var ctm = el.getScreenCTM && el.getScreenCTM();
    var scale = (ctm ? Math.sqrt(Math.abs(ctm.a * ctm.d - ctm.b * ctm.c)) : 1) * (window.devicePixelRatio || 1);
    var width = box.width + 2 * GLOW_MARGIN;
    var height = box.height + 2 * GLOW_MARGIN;
    if (width * scale * height * scale > GLOW_PIXELS) return;
    var filter = base.cloneNode(true);
    filter.setAttribute('id', name + '-line-' + (++glows));
    filter.setAttribute('data-hover-glow', '');
    filter.setAttribute('filterUnits', 'userSpaceOnUse');
    filter.setAttribute('x', box.x - GLOW_MARGIN);
    filter.setAttribute('y', box.y - GLOW_MARGIN);
    filter.setAttribute('width', width);
    filter.setAttribute('height', height);
    base.parentNode.appendChild(filter);
    el.style.filter = 'url(#' + filter.getAttribute('id') + ')';
  }

  // A copy of the relation line over the diagram with a running dot: path length 1, animation via styles.
  function flow(layer, cls, edgeId, direction, glowName) {
    var path = edgePath(edgeId);
    if (!path) return;
    var copy = document.createElementNS(NS, 'path');
    // A line with crossing gaps keeps its whole path in data-flow-d: the dot runs along one line.
    copy.setAttribute('d', path.getAttribute('data-flow-d') || path.getAttribute('d'));
    copy.setAttribute('pathLength', '1');
    copy.setAttribute('class', cls);
    if (direction) copy.setAttribute('data-direction', direction);
    if (path.hasAttribute('data-has-link')) copy.setAttribute('data-has-link', '');
    layer.appendChild(copy);
    // No glow without motion: the line stands still as a whole and is drawn pale.
    if (glowName && !still) glow(copy, glowName);
  }
  function overlay(cls) {
    var g = document.createElementNS(NS, 'g');
    g.setAttribute('class', cls);
    g.setAttribute('data-hover-overlay', '');
    svg.appendChild(g);
    return g;
  }

  // Frames follow their nodes: a frame with a bright node inside, at any depth, stays bright, the others are
  // dimmed. A node names its frames by their numbers in data-node-frames; the frame lines and the frame titles
  // are drawn in that order.
  function lightFrames(nodes) {
    var lines = all('path[data-frame-id]');
    var titles = all('[data-frame-title]');
    nodes.forEach(function (node) {
      if (!node) return;
      (node.getAttribute('data-node-frames') || '').split(' ').forEach(function (index) {
        if (index === '') return;
        mark(lines[index], 'data-frame-bright');
        mark(titles[index], 'data-frame-bright');
      });
    });
  }

  function clear() {
    current = null;
    ['data-focus-active', 'data-relationship-direct-active', 'data-relationship-preview-active'].forEach(function (a) { svg.removeAttribute(a); });
    all('path[data-relationship-preview]').forEach(function (el) { el.style.removeProperty('filter'); });
    ['data-focus-match', 'data-focus-selected', 'data-frame-bright', 'data-hint-shown', 'data-relationship-preview', 'data-relationship-preview-node',
      'data-relationship-preview-source', 'data-relationship-preview-target'].forEach(function (a) {
      all('[' + a + ']').forEach(function (el) { el.removeAttribute(a); });
    });
    // An overlay leaves with its animations: a running Web Animation keeps its removed element alive and ticking.
    all('[data-hover-overlay], [data-hover-glow]').forEach(function (el) {
      if (el.getAnimations) el.getAnimations({ subtree: true }).forEach(function (run) { run.cancel(); });
      el.remove();
    });
  }

  function focusNode(id) {
    mark(svg, 'data-focus-active');
    var node = nodeEl(id);
    mark(node, 'data-focus-selected');
    mark(node, 'data-focus-match');
    var layer = overlay('semantic-lens-overlay');
    var seen = {};
    all('[data-edge-from][data-edge-to]').forEach(function (el) {
      var from = el.getAttribute('data-edge-from');
      var to = el.getAttribute('data-edge-to');
      if (from !== id && to !== id) return;
      mark(el, 'data-focus-match');
      mark(nodeEl(from === id ? to : from), 'data-focus-match');
      var edgeId = el.getAttribute('data-edge-id');
      if (seen[edgeId]) return;
      seen[edgeId] = true;
      var out = from === id;
      flow(layer, 'semantic-lens-flow', edgeId, out ? 'out' : 'in', out ? 'glow-frontend-3' : 'glow-database-3');
    });
    lightFrames(all('[data-node-id][data-focus-match]'));
  }

  function focusEdge(id) {
    mark(svg, 'data-relationship-direct-active');
    mark(svg, 'data-relationship-preview-active');
    var path = edgePath(id);
    if (!path) return;
    var linked = path.hasAttribute('data-has-link');
    all('[data-edge-id="' + id + '"]').forEach(function (el) {
      mark(el, 'data-relationship-preview');
      if (linked && el.nodeName === 'path') glow(el, 'glow-emphasis-5');
    });
    var from = nodeEl(path.getAttribute('data-edge-from'));
    var to = nodeEl(path.getAttribute('data-edge-to'));
    mark(from, 'data-relationship-preview-node');
    mark(from, 'data-relationship-preview-source');
    mark(to, 'data-relationship-preview-node');
    mark(to, 'data-relationship-preview-target');
    lightFrames([from, to]);
    mark(svg.querySelector('[data-hint-edge="' + id + '"]'), 'data-hint-shown');
  }

  // Target under the cursor: a node, a relation rail or a relation label. A change of target rebuilds the highlight.
  function target(el) {
    var node = el.closest && el.closest('[data-node-id]');
    if (node) return 'node:' + node.getAttribute('data-node-id');
    var rail = el.closest && el.closest('.relationship-hit-rail');
    if (rail) return 'edge:' + rail.getAttribute('data-hit-edge');
    var label = el.closest && el.closest('g[data-edge-id]');
    if (label) return 'edge:' + label.getAttribute('data-edge-id');
    return null;
  }
  function show(key) {
    if (key === current) return;
    clear();
    if (!key) return;
    current = key;
    var id = key.slice(5);
    if (key.indexOf('node:') === 0) focusNode(id);
    else focusEdge(id);
  }

  svg.addEventListener('pointerover', function (e) { show(target(e.target)); });
  svg.addEventListener('pointerleave', function () { show(null); });
  svg.addEventListener('focusin', function (e) { show(target(e.target)); });
  svg.addEventListener('focusout', function () { show(null); });
})();
