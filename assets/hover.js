/*
Hover highlighting of the diagram. The renderer embeds the script into the SVG; the script works within its own diagram.
    * Cursor on a node: the node is selected, its neighbours and relations are bright, the rest is dimmed; dots run along the relations.
    * Cursor on a relation or its label: the relation glows, keeping its width, and both its nodes are bright; the rest is
      dimmed; nothing runs along it. A line on a trunk — the stretch lines of one look share, drawn once — lights whole,
      its trunk and its head with it; the cursor on a trunk lights every line that runs on it there, each whole, and the
      cursor on a label that stands for several relations — a fan's shared label — lights every one of them, each whole.
    * Cursor on a tag, on a node or in the legend: the nodes that carry it and the relations between them are bright, the rest is dimmed; nothing runs.
      Every plate of the tag is marked, the other plates and legend items fade.
    * Cursor on a type in the legend: the nodes of the type, the nodes holding a child of it, the frames of it and the relations between
      bright nodes are bright, the rest is dimmed; the item is marked, the other items fade. The label of a group of looks lights
      every look of it. The styles of a Gantt chart show none of it.
    * A frame with no bright node inside is dimmed with the rest.
    * The bright bands of a fan whose other bands are dimmed are drawn again over the fan, whole, with their own outline.
Attributes and classes follow the Archify viewer (Archify.focus), styles are in style.css. Notice — THIRD_PARTY_NOTICES.md.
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

  function all(selector) { return [].slice.call(svg.querySelectorAll(selector)); }
  function nodeEl(id) { return svg.querySelector('[data-node-id="' + id + '"]'); }
  function edgePath(id) { return svg.querySelector('path[data-edge-id="' + id + '"]'); }
  function get(el, name) { return el.getAttribute(name); }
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
    el.style.filter = 'url(#' + get(filter, 'id') + ')';
  }

  // A copy of the relation line over the diagram with a running dot: path length 1, animation via styles.
  function flow(layer, cls, edgeId, direction, glowName) {
    var path = edgePath(edgeId);
    if (!path) return;
    var copy = document.createElementNS(NS, 'path');
    // A line with crossing gaps keeps its whole path in data-flow-d: the dot runs along one line.
    copy.setAttribute('d', get(path, 'data-flow-d') || get(path, 'd'));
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

  // A fan of bands is one shape: the outline of every member lies under the fill of every other. A lit member among
  // dimmed ones would read as a stub under their fills, so the lit members of such a group are drawn once more right
  // over it, as a group of their own: their parts in the order the group draws them — the outlines of the lines, the
  // outlines of the heads, then each band over the canvas —, no shadow, and no pointer on them. A part in the colour
  // of the canvas carries no attribute of its relation: it stands just before the fill of the same piece.
  var copied = [];
  function lightBands() {
    all('g.band').forEach(function (group) {
      var parts = [], lit = {}, count = 0, bright = 0;
      Array.prototype.forEach.call(group.children, function (el) {
        var kind = get(el, 'class');
        var fill = kind === 'bu' || kind === 'buh' ? el.nextElementSibling : el;
        var edge = fill && get(fill, 'data-edge-id');
        if (!edge) return;
        parts.push([el, edge]);
        if (lit[edge] === undefined) { lit[edge] = false; count++; }
        if (!lit[edge] && (fill.hasAttribute('data-focus-match') || fill.hasAttribute('data-relationship-preview'))) { lit[edge] = true; bright++; }
      });
      if (bright === 0 || bright === count) return;
      var layer = overlay('band');
      layer.style.pointerEvents = 'none';
      group.parentNode.insertBefore(layer, group.nextSibling);
      // An outline cut where a band before it runs keeps its whole line in data-flow-d: lit alone, it is whole.
      parts.forEach(function (part) {
        if (!lit[part[1]]) return;
        var copy = part[0].cloneNode(true);
        if (copy.hasAttribute('data-flow-d')) copy.setAttribute('d', get(copy, 'data-flow-d'));
        layer.appendChild(copy);
        copied.push(part[0]);
      });
    });
  }

  // A line of one look with a line drawn before it is cut where that line runs — the stretch they share, a trunk, is
  // drawn once — and at a shared end draws no head: the first line's head stands for both. Its whole line, as its hit
  // rail runs, stays in data-flow-d, as does the whole line of a line cut by crossing gaps. A lit line with
  // data-flow-d is drawn whole once more right over its own path: its trunk with it, and at each end the head it
  // shows there — its own, or the one it shares —, the path ending where the line that draws that head ends. A
  // crossing gap of a lit line is drawn over. Bands are lightBands'. SAME: pixels, two points or two lines as one.
  var SAME = 0.5;
  function same(a, b) { return Math.abs(a - b) <= SAME; }
  function numbers(d) { return (d.match(/-?\d*\.?\d+/g) || []).map(Number); }
  function endOf(d, end) { var n = numbers(d); return end ? n.slice(-2) : n.slice(0, 2); }
  function inBand(el) { return el.parentNode.classList.contains('band'); }
  function routeOf(el) { var rail = svg.querySelector('[data-hit-edge="' + get(el, 'data-edge-id') + '"]'); return rail ? get(rail, 'd') : ''; }
  function lightWhole(lit) {
    return all('path[data-flow-d][' + lit + ']').filter(function (p) { return !inBand(p); }).map(function (p) {
      var copy = p.cloneNode(false), d = get(p, 'data-flow-d');
      [].slice.call(copy.attributes).forEach(function (a) { if (/^data-(?!has-link)/.test(a.name)) copy.removeAttribute(a.name); });
      ['marker-start', 'marker-end'].forEach(function (name, end) {
        var at = endOf(routeOf(p), end);
        var owner = p.hasAttribute(name) ? p : all('path[' + name + ']').filter(function (o) {
          var there = endOf(routeOf(o), end);
          return get(o, 'class') === get(p, 'class') && !inBand(o) && same(there[0], at[0]) && same(there[1], at[1]);
        })[0];
        if (!owner) return;
        copy.setAttribute(name, get(owner, name));
        var point = endOf(get(owner, 'd'), end).join(' ');
        d = end ? d.replace(/[-\d.]+[ ,]+[-\d.]+\s*$/, point) : d.replace(/[-\d.]+[ ,]+[-\d.]+/, point);
      });
      copy.setAttribute('d', d);
      copy.setAttribute('data-hover-overlay', '');
      copy.style.pointerEvents = 'none';
      p.parentNode.insertBefore(copy, p.nextSibling);
      copied.push(p);
      return copy;
    });
  }

  // The relations that run where the pointer stands on a hit rail: the rail's own, and every other whose route runs
  // there on the line of the rail's piece nearest the pointer — a trunk lights every line on it. A route's pieces are
  // the steps between the points of its path, the corners' control points among them; a corner the routes share is
  // the same steps.
  function steps(rail) {
    if (!rail.$steps) {
      var n = numbers(get(rail, 'd'));
      rail.$steps = [];
      for (var i = 2; i + 1 < n.length; i += 2) rail.$steps.push(n.slice(i - 2, i + 2));
    }
    return rail.$steps;
  }
  function off(s, p) {
    var dx = s[2] - s[0], dy = s[3] - s[1], t = Math.max(0, Math.min(1, ((p[0] - s[0]) * dx + (p[1] - s[1]) * dy) / (dx * dx + dy * dy || 1)));
    return Math.abs(p[0] - s[0] - t * dx) + Math.abs(p[1] - s[1] - t * dy);
  }
  function sharers(rail, e) {
    var m = e && e.clientX !== undefined && rail.getScreenCTM();
    if (!m) return get(rail, 'data-hit-edge');
    m = m.inverse();
    var p = [m.a * e.clientX + m.c * e.clientY + m.e, m.b * e.clientX + m.d * e.clientY + m.f];
    var own = steps(rail).slice().sort(function (s, t) { return off(s, p) - off(t, p); })[0] || [], k = same(own[1], own[3]) ? 0 : 1;
    return all('.relationship-hit-rail').filter(function (o) {
      return o === rail || steps(o).some(function (s) {
        return s.every(function (v, i) { return same(v, own[i]); }) || same(s[1 - k], own[1 - k]) && same(s[3 - k], own[1 - k])
          && Math.min(s[k], s[2 + k]) - SAME <= p[k] && p[k] <= Math.max(s[k], s[2 + k]) + SAME;
      });
    }).map(function (o) { return get(o, 'data-hit-edge'); }).sort().join(' ');
  }

  // Frames follow their nodes: a frame with a bright node inside, at any depth, stays bright, the others are
  // dimmed. A node names its frames by their numbers in data-node-frames; the frame lines and the frame titles
  // are drawn in that order.
  function lightFrames(nodes) {
    var lines = all('path[data-frame-id]');
    var titles = all('[data-frame-title]');
    nodes.forEach(function (node) {
      if (!node) return;
      (get(node, 'data-node-frames') || '').split(' ').forEach(function (index) {
        if (index === '') return;
        mark(lines[index], 'data-frame-bright');
        mark(titles[index], 'data-frame-bright');
      });
    });
    lightOutlines();
  }
  // What repeats a frame is lit with it: the outline of a band of a grid that leaves a shared border to its
  // neighbour, and the layers of its fill on the plates of labels and titles.
  function lightOutlines() {
    var bright = {};
    all('path[data-frame-id][data-frame-bright]').forEach(function (frame) { bright[get(frame, 'data-frame-id')] = true; });
    // A border two bands of a grid share names both and is lit with either.
    all('[data-frame-outline], rect[data-frame-id]').forEach(function (el) {
      var ids = (get(el, 'data-frame-outline') || get(el, 'data-frame-id')).split(' ');
      if (ids.some(function (id) { return bright[id] === true; })) mark(el, 'data-frame-bright');
    });
  }

  function clear() {
    current = null;
    copied = [];
    ['data-focus-active', 'data-tag-focus', 'data-kind-focus', 'data-relationship-direct-active', 'data-relationship-preview-active'].forEach(function (a) { svg.removeAttribute(a); });
    all('path[data-relationship-preview]').forEach(function (el) { el.style.removeProperty('filter'); });
    ['data-focus-match', 'data-focus-selected', 'data-tag-match', 'data-kind-match', 'data-frame-bright', 'data-relationship-preview', 'data-relationship-preview-node',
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
      var from = get(el, 'data-edge-from');
      var to = get(el, 'data-edge-to');
      if (from !== id && to !== id) return;
      mark(el, 'data-focus-match');
      mark(nodeEl(from === id ? to : from), 'data-focus-match');
      var edgeId = get(el, 'data-edge-id');
      if (seen[edgeId]) return;
      seen[edgeId] = true;
      var out = from === id;
      flow(layer, 'semantic-lens-flow', edgeId, out ? 'out' : 'in', out ? 'glow-frontend-3' : 'glow-database-3');
    });
    lightFrames(all('[data-node-id][data-focus-match]'));
    lightBands();
    lightWhole('data-focus-match');
  }

  function focusEdge(ids) {
    mark(svg, 'data-relationship-direct-active');
    mark(svg, 'data-relationship-preview-active');
    var nodes = [];
    ids.forEach(function (id) {
      var path = edgePath(id);
      if (!path) return;
      all('[data-edge-id="' + id + '"]').forEach(function (el) { mark(el, 'data-relationship-preview'); });
      [['from', 'source'], ['to', 'target']].forEach(function (end) {
        var node = nodeEl(get(path, 'data-edge-' + end[0]));
        mark(node, 'data-relationship-preview-node');
        mark(node, 'data-relationship-preview-' + end[1]);
        nodes.push(node);
      });
    });
    lightBands();
    var whole = lightWhole('data-relationship-preview');
    all('[data-relationship-preview]').forEach(function (el) {
      // Every line glows and keeps its width; a line drawn whole again glows there. A band glows by its outline and
      // the outline of its head; a band drawn again over its group glows there.
      if (copied.indexOf(el) >= 0) return;
      if (inBand(el) ? /(^| )(l|bh)-/.test(get(el, 'class') || '') : el.nodeName === 'path') glow(el, 'glow-emphasis-5');
    });
    whole.forEach(function (copy) { glow(copy, 'glow-emphasis-5'); });
    lightFrames(nodes);
  }

  function words(el, name) { return (get(el, name) || '').split(' '); }
  // A set of nodes, the nodes `holds` picks, and the relations whose two ends it picks; `frames` are lit besides those of the nodes.
  function focusSet(holds, frames) {
    mark(svg, 'data-focus-active');
    var lit = {};
    all('[data-node-kind]').forEach(function (node) {
      if (!holds(node)) return;
      mark(node, 'data-focus-match');
      lit[get(node, 'data-node-id')] = true;
    });
    all('[data-edge-from][data-edge-to]').forEach(function (el) {
      if (lit[get(el, 'data-edge-from')] && lit[get(el, 'data-edge-to')]) mark(el, 'data-focus-match');
    });
    lightFrames(all('[data-node-id][data-focus-match]'));
    var titles = all('[data-frame-title]');
    all('path[data-frame-id]').forEach(function (frame, index) {
      if (!frames || !frames(frame)) return;
      mark(frame, 'data-frame-bright');
      mark(titles[index], 'data-frame-bright');
    });
    lightOutlines();
    lightBands();
    lightWhole('data-focus-match');
  }
  // The nodes that carry a tag of `tags`, listed in data-node-tags, or are of a type of `kinds` or hold a child of
  // one; the frames of those types; the relations whose two ends are lit. `tags` and `kinds` are ids separated by
  // spaces, either may be empty: a plate gives its tag, a swatch its type, the caption of a legend group every member.
  function focusLegend(tags, kinds) {
    var tagList = tags ? tags.split(' ') : [], kindList = kinds ? kinds.split(' ') : [];
    function tagged(id) { return tagList.indexOf(id) >= 0; }
    function of(kind) { return kindList.indexOf(kind) >= 0; }
    focusSet(function (node) {
      return words(node, 'data-node-tags').some(tagged) || of(get(node, 'data-node-kind')) || words(node, 'data-node-child-kinds').some(of);
    }, function (frame) { return kindList.some(function (kind) { return frame.classList.contains('c-' + kind); }); });
    if (tagList.length) {
      mark(svg, 'data-tag-focus');
      all('[data-tag-id]').forEach(function (el) { if (tagged(get(el, 'data-tag-id'))) mark(el, 'data-tag-match'); });
    }
    if (kindList.length) {
      mark(svg, 'data-kind-focus');
      all('[data-legend-semantic-kind]').forEach(function (el) { if (of(get(el, 'data-legend-semantic-kind'))) mark(el, 'data-kind-match'); });
    }
  }

  // Target under the cursor: the caption of a legend group, a tag, a type of the legend, a node, a relation rail or a relation label. A change of target rebuilds the highlight.
  function target(el, e) {
    // The caption of a group of tags, or of tags and types, stands for every member of it.
    var caption = el.closest && el.closest('[data-legend-tags]');
    if (caption) return 'legend:' + get(caption, 'data-legend-tags') + '|' + (get(caption, 'data-legend-kinds') || '');
    var tag = el.closest && el.closest('[data-tag-id]');
    if (tag) return 'legend:' + get(tag, 'data-tag-id') + '|';
    // The label of a legend group stands for every look of it; a swatch, for its own.
    var group = el.closest && el.closest('[data-legend-kinds]');
    if (group) return 'legend:|' + get(group, 'data-legend-kinds');
    var kind = el.closest && el.closest('[data-legend-semantic-kind]');
    if (kind) return 'legend:|' + get(kind, 'data-legend-semantic-kind');
    var node = el.closest && el.closest('[data-node-id]');
    if (node) return 'node:' + get(node, 'data-node-id');
    var rail = el.closest && el.closest('.relationship-hit-rail');
    if (rail) return 'edge:' + sharers(rail, e);
    // A label that stands for several relations — a fan's shared label, the one label of lines that run on as one —
    // names the others in data-label-for: it lights them all, as a trunk does.
    var label = el.closest && el.closest('g[data-edge-id]');
    if (label) return 'edge:' + [get(label, 'data-edge-id')].concat(words(label, 'data-label-for')).filter(Boolean).sort().join(' ');
    return null;
  }
  function show(key) {
    if (key === current) return;
    clear();
    if (!key) return;
    current = key;
    var kind = key.slice(0, key.indexOf(':'));
    var id = key.slice(kind.length + 1);
    if (kind === 'node') focusNode(id);
    else if (kind === 'legend') focusLegend(id.slice(0, id.lastIndexOf('|')), id.slice(id.lastIndexOf('|') + 1));
    else focusEdge(id.split(' '));
  }

  svg.addEventListener('pointerover', function (e) { show(target(e.target, e)); });
  // Along a hit rail the lines under the pointer change where a trunk begins or ends.
  svg.addEventListener('pointermove', function (e) { if (e.target.closest && e.target.closest('.relationship-hit-rail')) show(target(e.target, e)); });
  svg.addEventListener('pointerleave', function () { show(null); });
  svg.addEventListener('focusin', function (e) { show(target(e.target)); });
  svg.addEventListener('focusout', function () { show(null); });
})();
