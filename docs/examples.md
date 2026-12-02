# Examples

Two kinds of examples. The [minimal examples](#minimal-examples) introduce the features one at a time, each on a diagram of a few nodes that holds nothing of the sections after it. The [full examples](#full-examples) put the features together: one for every kind of diagram, each telling one story. Every feature with its fields and its example is listed in [`features.md`](features.md); the rules are in [`reference.md`](reference.md).

Each example is a spec in [`examples/`](examples/) and the SVG the engine drew from it; the SVG carries the spec and, for an architecture diagram, the layout the search found. Rebuild any of them with:

```sh
genetic draw docs/examples/07-containers.json
```

The pictures on this page are images: signals drift along the lines where an example switches them on, but nothing answers the pointer. For hover highlighting, hints, links and a theme toggle, open [`examples.html`](examples.html) from a copy of the repository in a browser and point at a node or a relation.

## Minimal examples

### 1. Two nodes and a relation

The smallest diagram. You name the nodes and the relations — Genetic finds where to put them and how to route the lines.

```json
{
  "nodes": [
    { "id": "web", "name": "Captain's console" },
    { "id": "api", "name": "Dock control" }
  ],
  "relations": [{ "from": "web", "to": "api", "label": "requests a berth" }]
}
```

![Two nodes and a relation](examples/01-hello.svg)

### 2. Node types

`type` gives a node its role: the colour, the small icon in the top-left corner and an item of the legend. Here every node is named as its type reads in the legend. The types and what each is for are listed in [`node.types.toml`](../node.types.toml).

```json
{ "id": "database", "name": "Storage", "type": "database" }
```

![Node types](examples/02-node-types.svg)

Spec: [`02-node-types.json`](examples/02-node-types.json).

#### Types as a library

A type is a set of values any element may name, like a class of CSS: here `postgres` is made of `database` and adds a brand and a technology, and the mixin `proposed` adds a dashed line to `backend`. A node's own values win: `Legacy ledger` drops the logo with `"unset"` and takes its own fill and legend label. A project keeps such types in its `genetic.toml`; the rules — [`reference.md`](reference.md#25-types).

```json
"types": {
  "postgres": { "type": "database", "brand": "PostgreSQL 16", "technology": "PostgreSQL" },
  "proposed": { "line": "dashed" }
},
"nodes": [
  { "id": "planner", "name": "Berth planner", "type": ["backend", "proposed"] },
  { "id": "ledger", "name": "Freight ledger", "type": "postgres" },
  { "id": "old", "name": "Legacy ledger", "type": "postgres", "brand": "unset", "light": { "fill": "#fef3c7" }, "legend": "Legacy storage" }
]
```

![Types as a library](examples/33-types.svg)

Spec: [`33-types.json`](examples/33-types.json).

Four more types draw a scenario — a process step by step: `step`, `subscenario` and `condition` are dark slate, `exception` is red. They mix freely with the types above.

![Scenario types](examples/03-scenario-types.svg)

Spec: [`03-scenario-types.json`](examples/03-scenario-types.json).

### 3. Texts and brand icons

A node shows its `name`, a `description` under it and a `technology` in brackets; `brand` adds a product logo in the top-right corner from [`assets/brands/`](../assets/brands/). A relation shows its `label` and its `technology` under it. Long texts wrap by words.

```json
{ "id": "catalog", "name": "Chart service", "type": "backend", "brand": "Python", "technology": "Python",
  "description": "stores chart versions and broadcasts a snapshot to every ship each night" }
```

![Texts and brand icons](examples/04-texts.svg)

Spec: [`04-texts.json`](examples/04-texts.json).

### 4. The main story

`"role": "main"` marks the relations of the main story: the search lays them out left to right, and the other relations fit around them. A label that starts with a number — `"1. requests landing"` — gets the number on a small plate, so the story is read by its numbers.

```json
{ "from": "web", "to": "api", "label": "2. books a berth", "role": "main" }
```

![The main story](examples/05-main-story.svg)

Spec: [`05-main-story.json`](examples/05-main-story.json).

### 5. Signals

A picture holds still unless its spec asks for motion. `"style": { "animation": "on" }` switches the signals on: dots drift along every relation in the colour of its source. `signal` is the word the dots carry; `reply` adds dots that drift back with the word of the answer.

```json
"style": { "animation": "on" },
"relations": [
  { "from": "web", "to": "api", "label": "1. asks for a berth", "signal": "request", "reply": "berth", "role": "main" },
  { "from": "api", "to": "db", "label": "2. stores the booking", "signal": "booking", "role": "main" },
  { "from": "api", "to": "relay", "label": "announces the landing" }
]
```

![Signals](examples/06-signals.svg)

Spec: [`06-signals.json`](examples/06-signals.json).

The signals need no script: they move in `<img>` too. A list of words — `"signal": ["charge", "refund"]` — sends now one thing, now another. The other minimal examples hold still; the full examples switch the signals on.

### 6. Containers

A container draws a frame around the nodes of its `contains`, with its `label` in the top-left corner.

```json
"containers": [
  { "id": "app", "label": "Starport", "contains": ["api", "worker"] },
  { "id": "data", "label": "Archives", "contains": ["db", "cache"] }
]
```

![Containers](examples/07-containers.svg)

Spec: [`07-containers.json`](examples/07-containers.json).

### 7. Nested and typed containers

A container may hold containers, as deep as you need; nested frames never share a border. `type` on a container names a node type: the frame takes its colour, its icon and a pale tint, and the tints of nested frames add up.

```json
{ "id": "plain", "label": "Plain frame", "contains": ["gate", "backend"] },
{ "id": "backend", "label": "Backend frame", "type": "backend", "contains": ["dock", "droids", "database"] },
{ "id": "database", "label": "Database frame", "type": "database", "contains": ["ledger", "cache"] }
```

![Nested and typed containers](examples/08-nested-containers.svg)

Spec: [`08-nested-containers.json`](examples/08-nested-containers.json).

### 8. Style

How the nodes and the lines look. None of it moves a node but a band, which needs room between the nodes: after a new band `genetic draw` searches; any other change here is drawn at once.

#### Lines

`line` sets the border of a node or a frame and the line of a relation: `solid`, `dashed` or `dotted`. Frames are dashed by default — solid in a sequence —, nodes and relations solid. The meaning is yours: planned, legacy, optional.

```json
{ "id": "dotted", "name": "Dotted", "type": "backend", "line": "dotted" },
{ "from": "solid", "to": "dashed", "label": "dashed", "line": "dashed" }
```

![Line styles](examples/09-lines.svg)

Spec: [`09-lines.json`](examples/09-lines.json).

#### Kinds of relations

The section `types` of a spec gives a kind of relation a look of its own — a colour, a width, a line, a head at each end from the catalogue — and an item of the legend with a sample of its line. A relation names its kind in `type`; one without a type takes the look of its source's type: here every line out of a storage.

```json
"types": {
  "call":     { "legend": "Call", "color": "#2563eb" },
  "reply":    { "legend": "Reply", "color": "#16a34a", "line": "dashed", "end": "open" },
  "holds":    { "legend": "Holds", "start": "er-one", "end": "er-zero-many" },
  "database": { "color": "#b45309", "end": "diamond-empty" }
},
"relations": [{ "from": "orders", "to": "web", "type": "reply", "label": "booking number" }]
```

![Kinds of relations](examples/10-relation-types.svg)

Spec: [`10-relation-types.json`](examples/10-relation-types.json). The heads and the rules — [`reference.md`](reference.md#25-types).

#### Legend groups

Marks of one caption make one item of the legend, whatever they mark: they stand side by side and the caption follows once. Here a kiosk and a tracker of two node types read as one sort, `Self-service`, and a solid and a dashed `Call` as two kinds of one thing — a call that waits for its answer and one that does not.

```json
"types": {
  "self-service": { "legend": "Self-service" },
  "call":         { "legend": "Call", "color": "#2563eb", "color_dark": "#60a5fa" },
  "async":        { "type": "call", "line": "dashed" }
},
"nodes": [
  { "id": "kiosk", "name": "Berth kiosk", "type": ["frontend", "self-service"] },
  { "id": "tracker", "name": "Crate tracker", "type": ["backend", "self-service"] }
]
```

![Legend groups](examples/37-legend-groups.svg)

Spec: [`37-legend-groups.json`](examples/37-legend-groups.json). The rules of the legend — [`reference.md`](reference.md#252-legend).

#### Corners and links

`corner` cuts the lower right corner of a node or a child: `auto` fills it with the colour of the border, `empty` with the colour of the canvas, `#rgb` or `#rrggbb` with that colour. `href` makes a node, a child, the title of a frame or a relation a link. The engine ties no meaning to a corner; a good convention is to mark where a link leads: a filled corner — to another diagram, an empty one — to a text page.

```json
{ "id": "auto", "name": "Auto corner", "type": "backend", "href": "https://example.com/diagrams/dock-control", "corner": "auto" }
```

![Corners](examples/11-corners.svg)

Spec: [`11-corners.json`](examples/11-corners.json). Links work where the picture runs its script — in [`examples.html`](examples.html), not in an image.

#### Volume, face and shadow

`style` on a node gives it a `volume`: `thin` and `thick` make it a tile, `stack` puts two cards behind it, `flat` is the default. Two keys of the diagram's `style` finish the look: `"face": "lit"` lights every face from above, `"shadow": "on"` casts a soft shadow under every node, in the light theme.

```json
"style": { "face": "lit", "shadow": "on" },
"nodes": [
  { "id": "thick", "name": "Thick", "type": "backend", "style": { "volume": "thick" } },
  { "id": "stack", "name": "Stack", "type": "database", "style": { "volume": "stack" } }
]
```

![Volume, a lit face and a shadow](examples/12-volume.svg)

Spec: [`12-volume.json`](examples/12-volume.json).

#### Own CSS

A type, or an element, may carry CSS declarations for a look the attributes do not give — here a glow. They are written into the picture once and apply to the elements of the type and to its legend item, in both themes; they never move or resize anything.

```json
"types": { "urgent": { "type": "backend", "legend": "Urgent service", "css": "filter: drop-shadow(0 0 4px #f59e0b)" } }
```

![Own CSS](examples/34-css.svg)

Spec: [`34-css.json`](examples/34-css.json).

#### Shapes

`shape` draws a node in the usual outline of its kind: a barrel for a database, a sheet with a folded corner for a document, a small diamond with its question beside it for a BPMN gateway. The node keeps its place; the lines end on the outline. The standard types of the notations carry their shapes — `document`, `gateway`, `task` and the others —, and a type of the project gives any type one.

```json
"types": { "ledger": { "type": "database", "shape": "cylinder" } },
"nodes": [
  { "id": "manifest", "name": "Cargo manifest", "type": "document" },
  { "id": "cleared", "name": "Cleared?", "type": "gateway" },
  { "id": "ledger", "name": "Freight ledger", "type": "ledger" }
]
```

![Shapes](examples/38-shapes.svg)

Spec: [`38-shapes.json`](examples/38-shapes.json). Every shape of the catalogue:

![The shapes of the catalogue](examples/39-shape-catalogue.svg)

Spec: [`39-shape-catalogue.json`](examples/39-shape-catalogue.json). An outline of one's own and the rules — [`reference.md`](reference.md#224-shapes).

#### Bands

A type with a `band` — its width in pixels — draws its relations as wide arrows with an outline and a block head: the main flow, louder than any line. The band takes the fill and the border of its type, `light` and `dark`; with `"shadow": "on"` it casts the shadow of a node. Two kinds of bands here: the main flow of the crates and the way to an inspection.

```json
"style": { "shadow": "on" },
"types": {
  "main-flow":  { "legend": "Main flow", "band": 14,
                  "light": { "fill": "#dbeafe", "stroke": "#2563eb" }, "dark": { "fill": "#1e3a5f", "stroke": "#60a5fa" } },
  "inspection": { "legend": "Inspection", "band": 12,
                  "light": { "fill": "#ccfbf1", "stroke": "#0d9488" }, "dark": { "fill": "#134e4a", "stroke": "#2dd4bf" } }
},
"relations": [{ "from": "scale", "to": "customs", "type": "main-flow", "label": "weighed", "role": "main" }]
```

![Bands](examples/13-bands.svg)

Spec: [`13-bands.json`](examples/13-bands.json).

### 9. draw.io

`--drawio` makes the picture a draw.io diagram as well. Here it is shown as an image, the same picture as ever; opened in draw.io, every node is a shape and every relation a connector attached at the ports Genetic chose, through its bends, with its label. Move a node: its connectors follow and keep their bends. *Arrange › Waypoints › Clear* hands a connector to draw.io's router. The spec stays inside the file, and a save in draw.io keeps it.

```sh
genetic draw docs/examples/32-drawio.json --drawio            # the picture, also a draw.io diagram
open -a draw.io docs/examples/32-drawio.svg                   # macOS; elsewhere File › Open in draw.io
genetic spec docs/examples/32-drawio.svg --out 32-drawio.json # the spec back, after a save in draw.io too
```

![A picture that is also a draw.io diagram](examples/32-drawio.svg)

Spec: [`32-drawio.json`](examples/32-drawio.json). What draw.io keeps, what it leaves out and the guard against overwriting an edited file — [`reference.md`](reference.md#45-drawio).

### 10. Pictures

`picture` puts a large drawing into the left part of a node, from the folder `pictures/` beside the spec — here [`examples/pictures/`](examples/pictures/). A picture takes its colours from the theme and may move a little: the captain's glasses glint, the engines of the freighter flare. Give pictures to the few nodes the story turns on. How to draw one — [`reference.md`](reference.md#54-pictures).

```json
{ "id": "ship", "name": "Star freighter", "type": "external", "picture": "freighter" }
```

![Pictures](examples/14-pictures.svg)

Spec: [`14-pictures.json`](examples/14-pictures.json).

### 11. Tables

`table` puts rows of short texts under the name of a node: a list of rows, each a list of cells. `<b>…</b>` makes a cell bold. A node of the type `table` with a table is an entity of a data model; the columns line up across the boxes, and a long table makes its node taller.

```json
{ "id": "ship", "name": "Ship", "type": "table", "description": "a freighter and its hold",
  "table": [["<b>id</b>", "uuid", "PK"], ["captain_id", "uuid", "FK"], ["call_sign", "text", "UQ"], ["hold_tonnes", "integer"]] }
```

![Tables](examples/15-tables.svg)

Spec: [`15-tables.json`](examples/15-tables.json). A whole data model — [21](#21-data-model-the-freight-ledger).

### 12. Children

`children` lists what a node consists of as small framed rows under its texts. A child has a `name` and may have a `description`, a `type`, an `icon`, an `href` and a `corner`. Berth control shows its parts by type, Cargo handling gives them descriptions and icons, and the tables of Port ledger take the hue of their node; Bookings links to a diagram of its own and marks it with a corner.

```json
{ "id": "cargo", "name": "Cargo handling", "type": "backend",
  "children": [{ "name": "Crane scheduler", "description": "plans lifts by mass", "brand": "Go" }] }
```

![Children](examples/16-children.svg)

Spec: [`16-children.json`](examples/16-children.json).

### 13. Tags

`tags` sorts the nodes by a criterion of yours: a layer, a reliability class, a role. The top-level `tags` defines each tag once — `label`, `description`, `color`, `picture` — and a node lists the ids of its tags; each is a coloured plate at the bottom of the node, explained in the legend. In [`examples.html`](examples.html), point at a plate and the nodes that carry it stay bright.

```json
"tags": [
  { "id": "critical", "label": "critical", "color": "#dc2626", "description": "the port stops without it" },
  { "id": "night", "picture": "night-watch", "description": "runs through the night watch" }
],
"nodes": [
  { "id": "events", "name": "Dock events", "type": "messagebus", "tags": ["critical", "night"] }
]
```

![Tags](examples/17-tags.svg)

Spec: [`17-tags.json`](examples/17-tags.json).

### 14. Hints

`hint` gives any element a few explaining paragraphs: a relation, a node, a child, a container, a tag. In [`examples.html`](examples.html), rest the pointer on the gate, on Dock control, or on a relation whose label has a dotted underline, and the hint opens by the pointer and follows it. A hint is plain text — an empty line separates paragraphs, `<b>…</b>` marks words — or HTML with any tags, classes and styles but scripts and the like: Dock control holds a heading, a key-value list, a rule and a list. Hints need the scripts of the picture: in an image only the underlines show.

```json
{ "id": "gate", "name": "Shield gate", "description": "checks the pilot licence", "type": "security",
  "hint": "The gate stands at the edge of the port: every ship that asks for a berth passes it, and it holds the list of <b>revoked licences</b>." },
{ "id": "api", "name": "Dock control", "description": "assigns berths and orders unloading", "type": "backend",
  "hint": "<h4>Dock control</h4><dl><dt>Owner</dt><dd>Harbour office</dd><dt>Berths</dt><dd>48 on four piers</dd><dt>Call</dt><dd><code>POST /berths</code></dd></dl><hr><ul><li>assigns a berth for the arrival window;</li><li>orders the unloading.</li></ul>" },
{ "from": "web", "to": "gate", "label": "1. sends a landing request", "role": "main",
  "hint": "The console sends the class of the ship and its arrival window.\n\nA request without a valid <b>pilot licence</b> stops at the gate and never reaches the dock." }
```

![Hints](examples/18-hints.svg)

Spec: [`18-hints.json`](examples/18-hints.json).

### 15. Fans

Relations with a shared end and the same `fan` are drawn as one trunk that branches to every end. The fan's `label` is written once, on the trunk.

```json
"relations": [
  { "from": "bus", "to": "mail", "fan": "consumers" },
  { "from": "bus", "to": "stock", "fan": "consumers" },
  { "from": "bus", "to": "bi", "fan": "consumers" }
],
"fans": [{ "id": "consumers", "label": "relays the signal" }]
```

![Fans](examples/19-fans.svg)

Spec: [`19-fans.json`](examples/19-fans.json).

### 16. Flows

A flow fixes the order of its `items` — nodes or containers. A layout that breaks the order is never taken.

#### Soft flows

`kind` says what "next" means: `left-to-right`, `top-to-bottom`, their backward twins `right-to-left` and `bottom-to-top`, `left-to-right-top-to-bottom` — to the right or below, so a long chain may turn — or `auto`, the default, where the search picks. The order holds; the exact places stay free. Here the steps go down:

```json
"flows": [{ "id": "steps", "kind": "top-to-bottom", "items": ["s1", "s2", "s3", "s4"] }]
```

![A soft flow](examples/20-flow.svg)

Spec: [`20-flow.json`](examples/20-flow.json).

#### Up and to the left

`bottom-to-top` and `right-to-left` read the other way: the next item stands above, or to the left. A flow per side puts each neighbour of a step where it belongs — the control above, the resource below, the arrival on the right — and each flow names its items in the direction of the relation:

```json
"flows": [
  { "id": "control", "kind": "top-to-bottom", "items": ["plan", "refuel"] },
  { "id": "resources", "kind": "bottom-to-top", "items": ["depot", "refuel"] },
  { "id": "arrival", "kind": "right-to-left", "items": ["ship", "refuel"] }
]
```

![Flows up and to the left](examples/20-flow-backward.svg)

Spec: [`20-flow-backward.json`](examples/20-flow-backward.json).

#### Strict rows and columns

`row` and `column` leave no choice: the items stand in neighbouring slots of one row or one column. Strict flows that share nodes make a tree: here the folders are a row, and every folder starts a column of its files.

```json
"flows": [
  { "id": "folders", "kind": "row", "items": ["charts", "logbook", "crew"] },
  { "id": "charts_files", "kind": "column", "items": ["charts", "coast", "depths"] }
]
```

![Strict rows and columns](examples/21-flow-strict.svg)

Spec: [`21-flow-strict.json`](examples/21-flow-strict.json).

### 17. Grid

`grid` divides the diagram into rows and columns you name and order, and every node names its cell. The search never changes the order of the bands.

#### Lanes

A grid of `rows` draws lanes — who does what: frames across the diagram, one under another. Every node names its `row`.

```json
"grid": { "rows": [{ "id": "crew", "label": "Crew" }, { "id": "port", "label": "Port authority" }, { "id": "ledger", "label": "Ledger" }] },
"nodes": [{ "id": "pilot", "name": "Pilot console", "type": "frontend", "row": "crew" }]
```

![Lanes](examples/22-grid-lanes.svg)

Spec: [`22-grid-lanes.json`](examples/22-grid-lanes.json).

#### A table

A grid of `columns` draws phases — what happens when; a grid of both draws a table, and every node names a `row` and a `column`. A title that starts with a number gets it on a plate. `border` sets the line between the bands: dashed by default.

```json
"grid": {
  "rows": [{ "id": "crew", "label": "Crew" }, { "id": "port", "label": "Port" }],
  "columns": [{ "id": "approach", "label": "1. Approach" }, { "id": "dock", "label": "2. Dock" }, { "id": "unload", "label": "3. Unload" }]
}
```

![A table](examples/23-grid-table.svg)

Spec: [`23-grid-table.json`](examples/23-grid-table.json).

#### The look of rows and columns

A row or a column takes a node's look: a `type` tints its cells and colours its title, a `line` draws the lines beside it. A `description` and a `picture` make a rich title, and the grid is drawn as a table with a column of titles. Each row here is named after its look.

```json
"rows": [
  { "id": "customs", "label": "Security", "type": "security" },
  { "id": "harbour", "label": "Rich title", "description": "a description and a picture make the grid a table", "picture": "tide-beacon" },
  { "id": "archive", "label": "Dotted", "line": "dotted" }
]
```

![The look of rows](examples/24-grid-look.svg)

Spec: [`24-grid-look.json`](examples/24-grid-look.json).

#### Areas

`area_map` merges cells: a word is the id of the area a cell belongs to, `.` is a plain cell. The area is drawn as one block with its title, and a node names it in `area`. Without an item in `areas` an area takes its id as its title.

```json
"area_map": [
  ".        .        .",
  "billing  billing  .",
  "Services Services Services"
],
"areas": [{ "id": "billing", "label": "Billing system", "type": "backend" }]
```

![Areas](examples/35-grid-areas.svg)

Spec: [`35-grid-areas.json`](examples/35-grid-areas.json).

#### A canvas

A grid of `area_map` alone is a canvas: no titles of rows and columns, only areas. A name of several words stands in brackets.

```json
"grid": {
  "area_map": [
    "Problem [Our recipe] Value Channels",
    "Costs   Costs        Costs Costs"
  ]
}
```

![A canvas](examples/36-grid-canvas.svg)

Spec: [`36-grid-canvas.json`](examples/36-grid-canvas.json).

### 18. Sequence

`"kind": "sequence"` draws one exchange in time, at once, without a search. The nodes stand in a row in the order of `nodes`; the relations are arrows between their lines, top to bottom in the order of `relations`. A relation of a node to itself is work inside it. A container that lists relations by their `id` frames them as a block of steps — here an `alt` with two branches; its `type` gives the colour. The bars on the lines are activations, read from the order of the arrows. With the signals on, a dot rides each arrow in turn.

```json
"kind": "sequence",
"containers": [
  { "id": "berth", "label": "alt: a berth is free", "type": "condition", "contains": ["free", "busy"] },
  { "id": "free", "label": "free", "type": "condition", "contains": ["hold", "booked"] },
  { "id": "busy", "label": "all berths taken", "type": "exception", "contains": ["refused"] }
]
```

![Sequence](examples/25-sequence.svg)

Spec: [`25-sequence.json`](examples/25-sequence.json).

### 19. Gantt chart

`"kind": "gantt"` draws works in time, at once. A node with `start` and `end` is a bar, one with `start` alone a milestone; its `type` is its status — `done`, `planned`, `on-track` or `off-track` — and `progress` deepens the part done. The `scale` here has two segments: months, then quarters. `today` fixes the red line; without it the line follows the reader's day. Containers are groups, and a `flow` keeps a milestone right after its work. A relation is a dependency: an arrow from the end of one work to the start of the next — the full [roadmap](#23-gantt-chart-the-refit-of-a-starport) has one.

```json
"kind": "gantt",
"scale": [
  { "start": "2034-01-01", "end": "2034-12-31", "unit": "months" },
  { "start": "2035-01-01", "end": "2035-06-30", "unit": "quarters" }
],
"today": "2034-07-15",
"nodes": [
  { "id": "drive", "name": "Overhaul of the jump drives", "start": "2034-03-20", "end": "2034-09-29", "type": "on-track", "progress": 70 },
  { "id": "ready", "name": "Fleet ready for the season", "start": "2035-03-01" }
]
```

![Gantt chart](examples/26-gantt.svg)

Spec: [`26-gantt.json`](examples/26-gantt.json).

## Full examples

One story of a starport for every kind of diagram, with as many features as the story uses.

### 20. Architecture: a starport cargo exchange

A captain books freight. The five numbered relations of the main story lead from the captain through the exchange and the customs gate to the freight orders, the ledger and the freight events; the rest — prices from the catalogue, credits from the bank, the confirmation by mail, the trade stats — fits around them.

- **Structure.** Nested containers — the orbital ring, its outer dock, port services and archives —, typed nodes with brand icons, descriptions and technologies.
- **Content.** Every node carries a picture; Freight orders shows its three parts as children, Freight ledger its four tables.
- **Tags.** `public`, `credits` and `24/7` sort the nodes by what matters to an operator, explained in the legend.
- **Kinds of relations.** The lines of the freight events are of the kind `event`: dashed, violet, with an open head.
- **Signals and hints.** The dots carry what travels — a booking, a list of charges and refunds and their receipts —, and four relations and the credit union explain themselves under the pointer.
- **Links.** Freight orders and Freight ledger have a filled corner: they link to the diagrams below — the booking sequence and the data model.
- **Style.** Services and the topic are thick tiles, storages stacks, the exchange, the gate and the bank thin tiles; every face is lit and every node casts a shadow.

![A starport cargo exchange](examples/27-architecture.svg)

Spec: [`27-architecture.json`](examples/27-architecture.json).

### 21. Data model: the freight ledger

The tables behind Freight ledger: seven entities in three domains — the port, the fleet, the freight — and the manifest a booking is exported to. Every entity is a node of the type `table`, a row per attribute with its type and key, the primary key in bold. The relations take the standard ER types of the engine: `er-1-0n`, «one to many», for most of them, and `er-1-01` for the payment, at most one per booking; the export to the manifest, a `file`, is a dashed line of a type of the spec. Rest the pointer on "is paid by" in [`examples.html`](examples.html) for a hint.

![The freight ledger](examples/28-data-model.svg)

Spec: [`28-data-model.json`](examples/28-data-model.json).

### 22. Sequence: a crate leaves the starport

The booking of the architecture diagram step by step. The captain picks a crate; the exchange sends the booking through the customs gate to the freight orders, which reserve hold space in the ledger. An `alt` holds two branches: when space is free, the dock weighs every crate in a `loop` and gives a launch window; when the hold is full, the booking is refused. An `opt` at the end clears the launch.

It shows the rest of a sequence: "Freight service" frames two neighbours of the row, steps go over several lines and leftwards, two loops are work inside a node, answers are dashed relations of their own, and the activation bars follow from the order of the arrows. The signals run one after another as the exchange goes; two steps and "Launch dock" carry hints, "Cargo exchange" a picture, "Customs gate" and one step a link.

![A crate leaves the starport](examples/29-booking-sequence.svg)

Spec: [`29-booking-sequence.json`](examples/29-booking-sequence.json).

### 23. Gantt chart: the refit of a starport

A year of works on a scale fine near today and coarse further on — months, quarters, a half-year. Today is fixed in the middle of the year: the works behind it are done or failed, those across it on or off track with the part done, those ahead planned. Groups are bands with a picture, a label and a description, and "Starport" holds two of them. A bar beyond the scale ends in a wave, a dotted bar is a work not yet sure, bars back to back interlock, and a milestone of a `flow` follows its work. The lanes that are off track and the fleet ready for the season explain themselves under the pointer; the overhaul of the drives carries a task card written in HTML — a heading, the status as a chip in the colours of its bar, a key-value list of fields, a rule and a paragraph.

![The refit of a starport](examples/30-roadmap.svg)

Spec: [`30-roadmap.json`](examples/30-roadmap.json).

### 24. Process: a freighter unloads

A process in a grid of four lanes — the freighter, the dock, the customs and the warehouse — and four numbered phases. The steps are of the scenario types: a step, a subscenario, a condition, an exception. The main story is numbered; the crates go their way as a band, with dots that carry them; a crate without papers goes to the exception, and its line explains why under the pointer. The lanes have rich titles — a picture and a description —, so the grid is drawn as a table, and the customs lane is tinted by its type.

![A freighter unloads](examples/31-process.svg)

Spec: [`31-process.json`](examples/31-process.json).
