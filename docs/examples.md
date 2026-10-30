# Examples

Every feature of Genetic, from the simplest diagram to a full system. Each example is a spec in [`examples/`](examples/) and the SVG the engine drew from it; the SVG carries the spec and the layout the search found — all but the [sequence](#18-sequence) and the [Gantt chart](#19-gantt-chart), which have none. Rebuild any of them with:

```sh
genetic draw docs/examples/06-containers.json
```

The spec format, the commands and the advice on writing a spec are in [`reference.md`](reference.md).

The pictures on this page are images: where an example switches the signals on they drift along its relations, but nothing answers the pointer. For hover highlighting, hints and a theme toggle, open [`examples.html`](examples.html) from a copy of the repository in a browser and point at a node or a relation. The page shows the pictures of [`examples/`](examples/) from their files.

## 1. Two nodes and a relation

The smallest diagram. You name the nodes and the relations — Genetic finds where to put them and how to route the lines.

```json
{
  "title": "Hello, Genetic",
  "nodes": [
    { "id": "web", "name": "Captain's console", "type": "frontend" },
    { "id": "api", "name": "Dock control", "type": "backend" }
  ],
  "relations": [{ "from": "web", "to": "api", "label": "requests a berth" }]
}
```

![Two nodes and a relation](examples/01-hello.svg)

## 2. Node types and brand icons

`type` picks the colour and the small icon in the top-left corner. The types and what each is for are listed in [`node.types.toml`](../node.types.toml); here are the types of an architecture diagram. `icon` adds a product logo in the top-right corner from [`assets/brands/`](../assets/brands/). The legend lists the types in use.

```json
{ "id": "db", "name": "Freight ledger", "type": "database", "icon": "postgresql" }
```

![Node types and brand icons](examples/02-node-types.svg)

Spec: [`02-node-types.json`](examples/02-node-types.json).

Four more types are for scenario diagrams — a process drawn step by step: `step`, `subscenario` and `condition` are dark slate, `exception` is red. Here the steps stand in a flow, the condition branches, and the failure path ends in an exception. Scenario types mix freely with the regular ones.

![Scenario](examples/03-scenario.svg)

Spec: [`03-scenario.json`](examples/03-scenario.json).

## 3. Descriptions, labels and technologies

A node shows its `name`, a `description` and a `technology` in brackets. A long description wraps by words onto up to three lines; a long relation label wraps onto two or three lines. A relation `technology` goes under its label.

```json
{ "from": "editor", "to": "catalog",
  "label": "saves a chart draft with beacons and hazards", "technology": "REST" }
```

![Descriptions, labels and technologies](examples/04-text.svg)

Spec: [`04-text.json`](examples/04-text.json).

## 4. Main relations set the reading direction

`"role": "main"` marks the relations of the main story. The search lays them out left to right; the other relations fit around them. A label that starts with a step number — `"1. books a berth"` — gets the number on a small plate, so the story is read by its numbers.

![Main relations](examples/05-main-flow.svg)

Spec: [`05-main-flow.json`](examples/05-main-flow.json).

## 5. Signals

A picture holds still unless its spec asks for motion. `animation` in the `style` block switches the signals on: dots drift along every relation from its source to its target, in the colour of the source, so the direction of a line is seen without looking for its arrowhead.

```json
"style": { "animation": "on" }
```

A relation may say what its dots carry. `signal` is the word that travels with the dots, from the source to the target. `reply` adds dots that drift back, in the colour of the target, with the word of the answer. The three relations of the example show the three cases: the relay is only told, so its line has plain dots; the ledger receives a booking; the console sends a request and gets a berth back.

```json
{ "from": "api", "to": "relay", "label": "announces the landing" },
{ "from": "api", "to": "db", "label": "2. stores the booking", "signal": "booking" },
{ "from": "web", "to": "api", "label": "1. asks for a berth", "signal": "request", "reply": "berth" }
```

![Signals](examples/20-signals.svg)

Spec: [`20-signals.json`](examples/20-signals.json).

A list of words — `"signal": ["charge", "refund", "hold"]` — gives variants: the node sends now one thing, now another; [the last example](#20-everything-together) has two such relations. The signals need no script: they move in `<img>` too. Without the `style` line the picture holds still and the words are not shown.

The examples below are drawn with the signals on, except the ones about structure — containers, flows, a data model — the one about hints and the ones about the look of a node, its corner and its volume: there nothing should draw the eye from the frames, the order of the blocks, the marks of the hints and the boxes.

## 6. Containers

A container draws a frame around the nodes in `contains`. Its label sits in the top-left corner.

```json
"containers": [
  { "id": "app", "label": "Starport", "contains": ["api", "worker"] },
  { "id": "data", "label": "Archives", "contains": ["db", "cache"] }
]
```

![Containers](examples/06-containers.svg)

Spec: [`06-containers.json`](examples/06-containers.json).

## 7. Nested containers

A container may contain other containers: list their ids in `contains`. Nesting goes as deep as you need; nested frames never share a border.

```json
{ "id": "cloud", "label": "Orbital ring", "contains": ["cluster", "vm"] },
{ "id": "cluster", "label": "Hangar deck", "contains": ["pod"] },
{ "id": "pod", "label": "Control pod", "contains": ["api", "sidecar"] }
```

![Nested containers](examples/07-nested.svg)

Spec: [`07-nested.json`](examples/07-nested.json).

## 8. Typed containers

`type` on a container names a node type: the frame and its title take the type's colour, the title starts with the type's icon, and the frame is filled with a pale tint of it. A container that stands for a service looks like a service.

```json
{ "id": "svc", "label": "Dock services", "type": "backend",
  "contains": ["dock", "droids", "data"] },
{ "id": "data", "label": "Archives", "type": "database", "contains": ["ledger", "cache"] }
```

"Dock services" is a frame of the type `backend` and holds "Archives", a frame of the type `database`: the tints add up, so the inner frame stands out from the outer one. The nodes keep their own colours inside any frame. The title of "Dock services" is also a link — see [Links](#links).

![Typed containers](examples/08-typed-containers.svg)

Spec: [`08-typed-containers.json`](examples/08-typed-containers.json).

## 9. Line styles

`line` sets the border of a node or a frame and the line of a relation: `solid`, `dashed` or `dotted`. Frames are dashed by default, nodes and relations are solid. Use it for planned, legacy or optional parts — the meaning is yours.

```json
{ "from": "api", "to": "new", "label": "dashed", "line": "dashed" }
```

![Line styles](examples/09-lines.svg)

Spec: [`09-lines.json`](examples/09-lines.json).

## 10. Fans

Relations with a shared end and the same `fan` are drawn as one trunk that branches to every target. The fan's own `label` is written once, on the trunk.

```json
"relations": [
  { "from": "bus", "to": "mail", "fan": "consumers" },
  { "from": "bus", "to": "stock", "fan": "consumers" },
  { "from": "bus", "to": "bi", "fan": "consumers" }
],
"fans": [{ "id": "consumers", "label": "relays the signal" }]
```

![Fans](examples/10-fans.svg)

Spec: [`10-fans.json`](examples/10-fans.json).

## 11. Flows: fixed order of blocks

A flow fixes the order of its `items` — nodes or containers. A layout that breaks the order is never accepted. `kind` sets what "next" means. Items also try to stand edge to edge on one line.

```json
"flows": [{ "id": "steps", "kind": "left-to-right", "items": ["s1", "s2", "s3", "s4"] }]
```

### `left-to-right`

Each next item is strictly to the right of the previous one.

![Flow left-to-right](examples/11-flow-left-to-right.svg)

### `top-to-bottom`

Each next item is strictly below the previous one.

![Flow top-to-bottom](examples/12-flow-top-to-bottom.svg)

### `left-to-right-top-to-bottom`

Each next item is to the right or below — never to the left or above. The chain may turn, which keeps long flows compact.

![Flow left-to-right-top-to-bottom](examples/13-flow-sector.svg)

### `auto`

The search picks the kind that gives the best layout.

Specs: [`11`](examples/11-flow-left-to-right.json), [`12`](examples/12-flow-top-to-bottom.json), [`13`](examples/13-flow-sector.json).

### `row` and `column`: strict lines

The kinds above leave a choice: in `top-to-bottom` the next item is below, yet it may stand to the left or to the right. `row` and `column` leave none: the items stand in neighbouring cells of one row or one column, in order, with no gap. Use them when a diagram has one obvious arrangement.

A node may stand in several strict flows. Here the folders are a `row`, and every folder starts a `column` with its files. Genetic lays the row of folders first and hangs each column under its folder. The whole group keeps its shape; the search only finds places for the free nodes around it.

```json
"flows": [
  { "id": "folders", "kind": "row", "items": ["charts", "logbook", "crew"] },
  { "id": "charts_files", "kind": "column", "items": ["charts", "coast", "depths", "tides"] },
  { "id": "logbook_files", "kind": "column", "items": ["logbook", "spring", "autumn"] },
  { "id": "crew_files", "kind": "column", "items": ["crew", "watch", "pay", "oaths", "leave"] }
]
```

![Strict rows and columns](examples/16-flow-strict.svg)

Spec: [`16-flow-strict.json`](examples/16-flow-strict.json).

Strict flows may also be nested into a tree: a row under a node, a column or one more row under each node of that row. That is how a hierarchy is drawn — an organisation chart, a tree of folders, a breakdown of a product into parts. The rules are in the [reference](reference.md#flows).

## 12. A flow of containers with one size

Flow items can be containers — stages of a pipeline. `"same_size": true` makes their frames equal: in a left-to-right flow they share the same height.

```json
"flows": [{ "id": "stages", "kind": "left-to-right",
            "items": ["ingest", "process", "serve"], "same_size": true }]
```

![Flow of containers](examples/17-flow-same-size.svg)

Spec: [`17-flow-same-size.json`](examples/17-flow-same-size.json).

## 13. Pictures

`picture` puts a large drawing into the left part of a node, from the folder `pictures/` beside the spec — here [`examples/pictures/`](examples/pictures/). The text of such a node is aligned left and the small type icon is not drawn; the brand icon stays. A picture takes its colours from the theme and may carry a quiet animation of its own. How to draw one — [`reference.md`](reference.md#pictures).

```json
{ "id": "ship", "name": "Star freighter", "type": "external", "picture": "freighter" }
```

Every node carries a picture, and each picture moves a little: the captain's glasses glint, the engines of the freighter flare, the relay sends a wave, the radar of the control tower turns, two lamps of the berth board take turns, the load of the crane sways, the droid lifts a crate, the ledger ticks off its lines.

![A freighter docks at the starport](examples/19-pictures.svg)

Spec: [`19-pictures.json`](examples/19-pictures.json).

A picture is easy to get from Claude Code: give it the [requirements](reference.md#pictures) as the brief, say what to draw and in what style, and look at the result in both themes. A ready request to start from is in the reference.

## 14. Hints

`hint` gives a relation a few explaining paragraphs. Such a relation carries a small mark on its line. Point at the relation in [`examples.html`](examples.html): a callout grows out of the mark, tied to the line by a thin leader — text under a rule or beside a bar, never a box, so it is not taken for a node. `<b>…</b>` marks words in the colour of the source; an empty line separates paragraphs.

```json
{ "from": "web", "to": "gate", "label": "1. sends a landing request",
  "hint": "The console sends the class of the ship and its arrival window.\n\nA request without a valid <b>pilot licence</b> stops at the gate and never reaches the dock." }
```

![Hints on relations](examples/21-hints.svg)

Spec: [`21-hints.json`](examples/21-hints.json).

Hints need the script of the picture: they show when the SVG is embedded inline or opened directly, not inside `<img>` — there only the marks show.

## 15. Corners

`corner` cuts the lower right corner of a node: a small triangle inside the border, its hypotenuse in the colour of the border. `auto` fills it with the colour of the border, `empty` with the colour of the canvas, a colour `#rgb` or `#rrggbb` with that colour. The corner moves nothing: the layout is the same with it and without it.

```json
{ "id": "dock", "name": "Dock control", "type": "backend",
  "href": "https://example.com/diagrams/dock-control", "corner": "auto" }
```

The engine gives the corner no meaning; the author of the diagrams gives it one. Here it says where the link of a node leads: a filled corner — to another diagram, the reader can step down into Dock control or Freight ledger; an empty one — to a text page, as the Customs gate; the Berth board picks a colour of its own. The Captain's console has no link and no corner.

![Corners mark where a link leads](examples/25-corners.svg)

Spec: [`25-corners.json`](examples/25-corners.json).

## 16. Volume, face and shadow

A node may stand out of the page. `style` on a node gives it a `volume`: `thin` and `thick` make it a tile, its box 4 or 7 px thick, the sides shaded in the colours of the type as if lit from the top left; `stack` puts two more cards of the box behind it, down and to the right; `flat`, the default, leaves the box alone. Two keys of the diagram's `style` finish the look: `"face": "lit"` lays a light wash over the upper half of every face, a shade at its foot and a thin light line along its top; `"shadow": "on"` casts a soft shadow of two layers under every node, its volume included — in the light theme only, a dark canvas gets none.

```json
"style": { "face": "lit", "shadow": "on" },
"nodes": [
  { "id": "dock", "name": "Dock control", "type": "backend", "icon": "go", "style": { "volume": "thick" } },
  { "id": "ledger", "name": "Freight ledger", "type": "database", "icon": "postgresql", "style": { "volume": "stack" } }
]
```

Here the volume tells the kind of a part: the services are thick tiles, the storages are stacks, the console, the gate and the bank are thin, and the captain, a person, stays flat. The volume changes the picture only: the layout is the same with it and without it, and a line that ends on the bottom of a tile or on the right of a stack ends on the edge of the volume.

![Volume, a lit face and a shadow](examples/26-volume.svg)

Spec: [`26-volume.json`](examples/26-volume.json).

## 17. Tables

`table` puts rows of short texts under the name and the description of a node: a list of rows, each a list of cells. A node with a table takes as many cells of the grid as its rows need — one, two or three — and its box ends under its last row; the nodes beside it keep their own height: Port, Captain and Ship stand in one column, and Booking, three cells high, beside the last two. No line runs under a tall node; every relation ends at the node as a whole, in the one port of its side.

```json
{ "id": "ship", "name": "Ship", "description": "a freighter and the room of its hold", "type": "table",
  "table": [
    ["<b>id</b>", "uuid", "PK"],
    ["captain_id", "uuid", "FK"],
    ["call_sign", "text", "UQ"],
    ["hold_tonnes", "integer"]
  ] }
```

Here the diagram is a data model: a node per entity, of the type `table`, a row per attribute with its type and a key mark, a relation per reference. The primary key of every entity is bold: `<b>` and `</b>` around the text of a cell, or of a part of it. Manifest is not an entity but a document exported from a booking — a node of the type `file`. The same field draws a deployment — a node per server, a row per service with its port. Rows may differ in length, and the first column takes the colour of the name. Every table spans its box, and the columns stand on the same verticals in every box. The table of Booking has 14 rows: it is drawn whole, and the command advises to shorten a table of more than 12. The rules — [`reference.md`](reference.md#tables).

![Freight ledger entities](examples/22-entities.svg)

Spec: [`22-entities.json`](examples/22-entities.json).

## 18. Sequence

`"kind": "sequence"` draws one exchange in time. The nodes stand in a row in the order of `nodes`, a dashed trunk goes down from each, and the relations are arrows between the trunks, top to bottom in the order of `relations`, each in the colour of the node it leaves. Nothing is searched for: the picture is drawn at once and has no layout file.

Fourteen steps of a booking: steps over several trunks and leftwards, two loops where a node works on its own, and answers as dashed relations of their own. The nodes are narrower than in the other examples, and the arrows stand close: each a notch below the one before, lower only where its label needs the room. A label lies within its arrow, on one line or on four; the label of a step over several trunks stands in a gap between two of them. "Freight service" is a container of two neighbours in the row. The frames among the steps are blocks of steps: containers that list relations by their `id` and other blocks.

The narrow bars on the trunks are activations: a node is busy from the top of its bar to the bottom. The spec marks none of them — the engine reads them from the order of the arrows. The captain's bar runs from the first step to the answer he gets; "booking confirmed" and "booking refused", the two branches of the `alt`, end on the one bar of the exchange; "clears the launch", a call nobody answers, has a short bar at each end.

```json
"containers": [
  { "id": "freight", "label": "Freight service", "contains": ["orders", "ledger"] },
  { "id": "space", "label": "alt: hold space", "type": "condition", "contains": ["free", "full"] },
  { "id": "free", "label": "space is free", "type": "condition", "contains": ["number", "pad", "crates", "window", "confirmed"] },
  { "id": "crates", "label": "loop: every crate", "type": "loop", "contains": ["weigh"] },
  { "id": "full", "label": "the hold is full", "type": "exception", "contains": ["no-space", "refused"] },
  { "id": "launch", "label": "opt: the pad is clear", "contains": ["go"] }
],
"relations": [
  { "id": "number", "from": "ledger", "to": "orders", "label": "booking number", "line": "dashed", "signal": "number" },
  { "id": "pad", "from": "orders", "to": "dock", "label": "asks for a pad and a loading crew", "href": "https://example.com/docs/launch-pads" },
  { "id": "weigh", "from": "dock", "to": "dock", "label": "weighs the crate and seals the hold" }
]
```

The `alt` holds a block for each of its two branches, and the first branch a `loop` of one step: three levels, each frame inside the one around it and as wide as its own arrows. The words `alt`, `loop` and `opt` are text of the titles — the engine reads none of them. The colour and the icon of a block come from its `type`: `condition` for the `alt` and its first branch, `exception` for the branch that refuses, `loop` for the repeat; the `opt` has no type and is the standard frame.

The signals run one after another, as the exchange goes: a dot rides the first arrow, the next one leaves when it arrives, and a new dot starts from the first step every few seconds, so several are on their way at once, each on an arrow of its own. The `reply` on "passes the booking" sends its dot back before the next step goes.

The rest works as in the other examples: the words of the signals, two hints — one on a loop — a picture in "Cargo exchange", links on "Customs gate" and on "asks for a pad and a loading crew". In [`examples.html`](examples.html), point at a node, at its trunk or at one of its bars: its steps stay bright with the blocks around them, and a dot runs along them one after another, top to bottom; point at a step: the blocks around it stay bright with it. The rules — [`reference.md`](reference.md#kind).

![Sequence: a crate leaves the star port](examples/23-sequence.svg)

Spec: [`23-sequence.json`](examples/23-sequence.json). A short sequence of eight steps, the one of the README: [`24-sequence-berth.json`](examples/24-sequence-berth.json), [picture](examples/24-sequence-berth.svg).

## 19. Gantt chart

`"kind": "gantt"` draws a roadmap at once, without a search. A node with `start` and `end` is a bar at its days, one with `start` alone a milestone; its `type` is its status. The `scale` here has three segments: months, quarters, a half-year. Today is fixed in the middle of 2034: the works behind it are done (green) or failed (red), those across it are on track (blue) or off track (red) with the part done, those ahead are planned (grey). The pictures are quiet versions of the others, so that they do not outshine the grey labels. Bars beyond it are cut with a wave; the dotted bar is a work not yet sure; the labels of short bars stand one under another; bars back to back interlock; `progress` deepens the part done; a milestone of a `flow` follows its work. Groups are bands with a picture, a label and a `description`; "Starport" holds two of them. The rules — [`reference.md`](reference.md#gantt-chart).

```json
"scale": [
  { "start": "2026-01-01", "end": "2026-12-31", "unit": "months" },
  { "start": "2027-01-01", "end": "2027-06-30", "unit": "quarters" },
  { "start": "2027-07-01", "end": "2027-12-31", "unit": "halves" }
],
"nodes": [
  { "id": "drive", "name": "Overhaul of the jump drives and their cooling loops", "start": "2026-03-23", "end": "2026-07-31", "type": "on-track", "picture": "loader-droid" },
  { "id": "ready", "name": "Fleet ready for the trade season", "start": "2026-12-01" }
]
```

![Gantt chart: the refit of a starport](examples/27-gantt.svg)

Spec: [`27-gantt.json`](examples/27-gantt.json).

## 20. Everything together

A whole system on one diagram, with most of what the examples above show one by one:

- **Structure.** Nested containers, typed nodes with brand icons, multi-line descriptions and labels, a technology on every node and relation.
- **The main story.** Five main relations, numbered: the numbers stand on plates and lead the eye from the captain to the freight events.
- **Signals.** The dots on the relations carry a word — `signal`, what travels along the line — and some relations have a `reply`: dots that drift back with what is returned. Two relations carry a list of words and send now one thing, now another. See [Signals](#5-signals).
- **Hints.** Four relations have a `hint`: a small mark on the line, and a callout with the explanation while the pointer is on the relation. See [Hints](#14-hints).
- **Pictures.** Four nodes carry a `picture`: "Captain", "Freight orders", "Freight ledger" and "Freight events". Their texts are short, so the pictures cost no width: the nodes are as wide as without them. See [Pictures](#13-pictures).
- **Volume.** The services and the topic are thick tiles, the storages are stacks of cards, the exchange, the gate and the bank are thin tiles, and the captain stays flat; every face is lit and every node casts a shadow. See [Volume, face and shadow](#16-volume-face-and-shadow).
- **Hover.** Point at a node or a relation: its neighbours stay bright and the rest is dimmed, the frames with nothing bright inside among it.

```json
{ "from": "orders", "to": "pay", "label": "charges credits and handles refunds",
  "signal": ["charge", "refund", "hold"], "reply": ["receipt", "declined"],
  "hint": "Credits are <b>held</b> when the booking is made and <b>charged</b> when the freight launches. …" }
```

The style of the diagram, `"style": { "animation": "on", "face": "lit", "shadow": "on" }`, switches the signals on, lights the faces and casts the shadows; without `animation` the picture would hold still — see [Signals](#5-signals).

![Starport cargo exchange](examples/18-shop.svg)

Spec: [`18-shop.json`](examples/18-shop.json).

## Links

`href` on a node, a container or a relation turns it into a link: the node, the title of the frame — its type icon and label, not the frame line or its fill — or the line with its label. The cursor turns into a pointer over a link, and a relation with a link glows on hover, while one without a link only gets slightly thicker. A node glows on hover with or without a link. Links work when the SVG is embedded inline or opened directly, not inside `<img>`.

```json
{ "id": "api", "name": "Dock control", "href": "https://example.com/docs/dock-control" }
```
