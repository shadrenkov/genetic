/*
The hint under the pointer. The renderer writes this script only into a picture with a hint. The text of a hint lies
on its element, in data-hint: HTML, which the engine has checked when it read the spec. A
relation holds it on its hover rail, and its label shows it too; a frame on its face, a block of steps of a sequence
on a line along its border, and the title of either shows it too; a node, a child, a tag plate, a title of a grid and
a group of a Gantt chart on their groups, a participant of a sequence on its head. Elements nest: the
innermost one with a hint under the pointer wins — a child over its node, a plate over its node. One block in a
foreignObject over the picture shows it.
    * The pointer rests on an element with a hint for DELAY milliseconds: the block opens by the pointer, right of
      it and below, and follows it. A pointer that only passes over opens nothing.
    * The block closes at once when the pointer leaves, and on a press. A pointer that comes to another element
      with a hint while a block is open, or within the delay after it closed, opens that block at once.
    * The block keeps one size on the screen whatever the scale of the picture, and stays inside the visible part of
      the picture, and off the pointer while it has the room: below the pointer and to its right, else below and to
      its left, else above; held inside from side to side when neither side has the room. A block taller than the
      room above and below stands beside the pointer, on the side with more room, held inside from top to bottom;
      where even that side is too narrow, at the edge.
    * The script shows the HTML as it is: a picture is as safe as its file, and whoever edits the one edits this
      script too.
Styles are in hint.css.
*/
(function () {
  var script = document.currentScript;
  var svg = script && script.closest ? script.closest('svg') : document.documentElement;
  var holder = svg && svg.querySelector('.genetic-hint-holder');
  var block = holder && holder.firstElementChild;
  if (!block || !svg.getScreenCTM || !svg.createSVGPoint) return;
  var DELAY = __HINT_DELAY__;
  // From the pointer to the block, in pixels of the screen: right of it and below it, past the cursor; or left of
  // it and above it.
  var AFTER = [12, 20];
  var BEFORE = [8, 8];
  // The room round the block for its shadow: the margin of the block in hint.css.
  var ROOM = 12;
  // The width of the holder while the block is measured: wider than any block.
  var MEASURE = 4096;
  var current = null, open = false, timer = 0, closed = -Infinity, pointer = [0, 0];

  // The innermost element under the pointer that holds a hint. A label of a relation shows the hint of its rail, a
  // title of a frame the hint of its face.
  function hinted(el) {
    var at = el && el.closest ? el.closest('[data-hint], g[data-edge-id], [data-frame-title]') : null;
    if (at && !at.hasAttribute('data-hint')) {
      var edge = at.getAttribute('data-edge-id');
      at = svg.querySelector(edge !== null ? '.relationship-hit-rail[data-hit-edge="' + CSS.escape(edge) + '"]' : '[data-hint][data-frame-id="' + CSS.escape(at.getAttribute('data-frame-title')) + '"], [data-frame-border="' + CSS.escape(at.getAttribute('data-frame-title')) + '"]');
    }
    return at && at.hasAttribute('data-hint') ? at : null;
  }

  function fill(text) {
    // Parsed as HTML: the picture is an XML document, where innerHTML would take only well-formed XML.
    block.replaceChildren.apply(block, new DOMParser().parseFromString(text, 'text/html').body.childNodes);
    holder.setAttribute('width', MEASURE);
    holder.setAttribute('height', MEASURE);
    holder.setAttribute('width', block.offsetWidth + 2 * ROOM);
    holder.setAttribute('height', block.offsetHeight + 2 * ROOM);
  }

  // The holder is drawn at the scale that cancels the scale of the picture, so the block keeps its size on the screen.
  function place() {
    var ctm = svg.getScreenCTM();
    if (!ctm) return;
    var box = svg.getBoundingClientRect();
    var low = [Math.max(box.left, 0), Math.max(box.top, 0)];
    var high = [Math.min(box.right, window.innerWidth), Math.min(box.bottom, window.innerHeight)];
    var w = block.offsetWidth, h = block.offsetHeight, x = pointer[0], y = pointer[1];
    var right = x + AFTER[0], left = x - BEFORE[0] - w, below = y + AFTER[1], above = y - BEFORE[1] - h;
    function fits(start, size, axis) { return start >= low[axis] && start + size <= high[axis]; }
    var top = fits(below, h, 1) ? below : fits(above, h, 1) ? above : null;
    var spot = top === null ? [high[0] - x > x - low[0] ? right : left, y - h / 2] : [fits(right, w, 0) ? right : left, top];
    var at = svg.createSVGPoint();
    at.x = Math.max(low[0], Math.min(spot[0], high[0] - w)) - ROOM;
    at.y = Math.max(low[1], Math.min(spot[1], high[1] - h)) - ROOM;
    at = at.matrixTransform(ctm.inverse());
    holder.setAttribute('transform', 'translate(' + at.x + ' ' + at.y + ') scale(' + 1 / Math.sqrt(Math.abs(ctm.a * ctm.d - ctm.b * ctm.c)) + ')');
  }

  // The colour of the bold words: the colour of the lines of the node a hint belongs to — the source of a relation,
  // the node itself, the node of a child or a plate; none for a frame, a band or a group.
  function accent(at) {
    var edge = at.getAttribute('data-hit-edge');
    var line = edge !== null ? svg.querySelector('g[data-edge-id="' + CSS.escape(edge) + '"]') : null;
    var node = line ? svg.querySelector('[data-node-id="' + CSS.escape(line.getAttribute('data-edge-from') || '') + '"]') : at.closest('[data-node-kind]');
    var kind = node && node.getAttribute('data-node-kind');
    return kind ? 'var(--' + CSS.escape(kind) + '-stroke)' : '';
  }

  function show() {
    open = true;
    // The lit relations of the hover script are drawn over the picture, last: the block goes after them.
    holder.parentNode.appendChild(holder);
    block.style.setProperty('--hint-accent', accent(current));
    fill(current.getAttribute('data-hint'));
    place();
    holder.setAttribute('data-hint-open', '');
  }
  function close() {
    clearTimeout(timer);
    if (!open) return;
    open = false;
    closed = Date.now();
    holder.removeAttribute('data-hint-open');
  }

  svg.addEventListener('pointerover', function (e) {
    pointer = [e.clientX, e.clientY];
    var at = hinted(e.target);
    if (at === current) return;
    var soon = open || Date.now() - closed < DELAY;
    close();
    current = at;
    if (at) {
      if (soon) show();
      else timer = setTimeout(show, DELAY);
    }
  });
  svg.addEventListener('pointermove', function (e) {
    pointer = [e.clientX, e.clientY];
    if (open) place();
  });
  svg.addEventListener('pointerleave', function () {
    close();
    current = null;
  });
  // A press closes the block, and it stays closed until the pointer comes to another element.
  svg.addEventListener('pointerdown', function () {
    close();
    closed = -Infinity;
  });
})();
