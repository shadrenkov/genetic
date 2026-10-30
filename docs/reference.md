# Reference

The full guide to drawing a diagram with Genetic, for a person and for an agent. Pictures of every feature are in [`examples.md`](examples.md).

1. [Start](#1-start) — the steps and the checklist
2. [Spec](#2-spec) — the JSON format: what every element means and how to write it
3. [Commands](#3-commands) — `draw` and `redraw`: when to run which
4. [Embedding](#4-embedding) — the picture in a page: hover, links, themes, what moves
5. [Extending](#5-extending) — your own brand icons, node types and node pictures

## 1. Start

You work with Genetic through a spec and a command. You never set a coordinate, a size or a route: to change the picture you change the spec and run the command again.

| Thing   | What it is                                                                                        | What for                                             |
| ------- | ------------------------------------------------------------------------------------------------- | ---------------------------------------------------- |
| Spec    | `<name>.json`, a JSON file you write: nodes, containers, relations — [Spec](#2-spec).               | Says *what* is on the diagram.                       |
| Command | `genetic draw <spec>` — [Commands](#3-commands).                                                    | Finds *where* everything goes and draws it.          |
| Picture | `<name>.svg`, written by the command. One file with everything inside: both themes, the font, the icons, the hover script, the spec and, for an architecture diagram, the layout — where the nodes stand. | Is what the reader sees — [Embedding](#4-embedding). Its layout lets the next run keep the nodes in place. |

### Steps

1. **Choose the question.** One diagram answers one question: "how does a booking pass through the system" and "what runs where" are two diagrams.
2. **Choose the [kind](#kind).**
3. **See what is available.** Open `node.types.toml` for the node types, `assets/brands/brands.json` for the brand icons, and the folder `pictures/` beside your spec for the node pictures.
4. **Write the nodes** — [Nodes](#nodes). In a sequence their order is the order of the row.
5. **Write the relations** — [Relations](#relations). In an architecture diagram the main path first; in a sequence in the order of time.
6. **Group:** nodes into containers — [Containers](#containers); in a sequence also steps into [blocks](#blocks-of-steps); in an architecture diagram relations of one meaning into [fans](#fans).
7. **Fix the order** of nodes only if order is the point — [Flows](#flows). Architecture only.
8. **Go through the [checklist](#checklist)** and **draw:** `genetic draw <spec>`.
9. **Look at the picture** in a browser and **improve the spec:** mark the main path, shorten the labels, add a container, loosen a flow.
10. **Draw again** after every edit — [Commands](#3-commands).

**Rules**

- If the spec is wrong, the command prints `ERROR: …`, names the element and writes nothing.
- The node types and the brand icons are read from the engine folder on every run, and both lists change. The rest of the engine folder, `assets/model.toml` included, tunes the engine: it is not a setting of a diagram.

**Advice**

- **Read the lists of types and brands**, do not rely on memory.
- **Keep the spec and the picture together and in git.** The picture holds the layout: draw it in place, in the same folder under the same name, and do not edit it by hand.
- **If a diagram gets crowded, split it** into an overview and a diagram per part.

### Checklist

Before drawing:

- every node has a `name` and a `type`, and the type is in `node.types.toml`;
- every `icon` has a file in `assets/brands/` and every `picture` a file in `pictures/` beside the spec;
- every `table` is short: a dozen rows at most, cells of a word or two;
- every relation has a `label` or belongs to a fan with one;
- `signal` and `reply` are nouns of one or two words, and a `hint` stands only where a reader would ask a question;
- every id in `contains`, `from`, `to`, `fan` and `items` exists, and no element is listed in two containers.

An architecture diagram: the main path is marked `"role": "main"` and numbered.

A sequence:

- the nodes are written in the order of the row and the relations in the order of time;
- every answer the story needs is a relation of its own, back to the caller;
- the nodes of a container stand side by side in `nodes`, and the steps of a block follow one another in `relations`;
- every relation named in a block has an `id`;
- the spec has no `fans` and no `flows`.

## 2. Spec

A spec is one JSON file. Only `nodes` is required. Unknown fields are ignored, so a caller may keep its own data in the spec; in [`style`](#style) an unknown key is an error.

| Element                     | What it is                                         | What for                                                 |
| --------------------------- | -------------------------------------------------- | -------------------------------------------------------- |
| `title`                     | The title of the diagram, stored in the picture.   | Always: one short line that says what the diagram shows. |
| [`kind`](#kind)             | `architecture` (default), `sequence` or `gantt`.   | Leave it out for an architecture diagram.                |
| [`nodes`](#nodes)           | The boxes.                                         | Every part the reader has to see.                        |
| [`containers`](#containers) | Frames around nodes; in a sequence also around steps. | What belongs together; in a sequence also a condition, a branch, a repeat. |
| [`relations`](#relations)   | Arrows between nodes.                              | Who calls, reads, writes or sends to whom.               |
| [`fans`](#fans)             | Relations with a shared end, drawn as one trunk. Architecture only. | One idea that goes to many nodes or comes from many. |
| [`flows`](#flows)           | A fixed order of nodes or containers. Architecture only. | Scenarios and pipelines: where order is the point.  |
| [`style`](#style)           | What moves on the picture, how the nodes look; the activation bars of a sequence. | Signals on the lines, a lit face, a shadow under the nodes. |

```json
{
  "title": "Starport cargo exchange",
  "nodes": [
    { "id": "web", "name": "Captain's console", "description": "cargo listings and booking", "technology": "React", "type": "frontend", "icon": "react" },
    { "id": "api", "name": "Dock control", "description": "validates bookings", "technology": "Go", "type": "backend", "icon": "go" },
    { "id": "db", "name": "Freight ledger", "description": "bookings and manifests", "technology": "PostgreSQL", "type": "database", "icon": "postgresql" }
  ],
  "containers": [
    { "id": "port", "label": "Starport", "contains": ["api", "db"] }
  ],
  "relations": [
    { "from": "web", "to": "api", "label": "1. books a berth", "technology": "HTTPS", "role": "main" },
    { "from": "api", "to": "db", "label": "2. stores the booking", "technology": "SQL", "role": "main" }
  ]
}
```

### Kind

`kind` says what the diagram is. Every kind is written with the same nodes, containers and relations.

| `kind`                     | It shows                                                                                 | How it is drawn                                                                                                  |
| -------------------------- | ---------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| `architecture`, the default | What a system consists of and how its parts talk: services, storages, zones, layers, data models. | The command searches for the places of the nodes and the routes of the lines, and keeps them in the layout the picture carries. |
| `sequence`                 | One exchange in time: who calls whom, what comes back, in which order, under which condition. | The nodes stand in a row in the order of `nodes`, a line goes down from each, and the relations are arrows between those lines, top to bottom in the order of `relations`. Drawn at once, without a search and without a layout. |
| `gantt`                    | A roadmap: works on a time scale, their status, what waits for what. | Every work is a bar at its days, packed into the rows of its group; see [Gantt chart](#gantt-chart). Drawn at once, without a search and without a layout. |

Choose by what the reader must see. The structure — parts, groups, what is deployed where — and a story of a few steps across it: an architecture diagram with the main path numbered. One exchange step by step — its order, the answers, who waits for whom, the branches — or a story of more than seven or eight steps: a sequence. Works in time: a Gantt chart.

### Gantt chart

```json
{
  "title": "Starport refit roadmap",
  "kind": "gantt",
  "scale": [{ "start": "2026-01-01", "end": "2026-12-31", "unit": "months" }],
  "nodes": [
    { "id": "survey", "name": "Hull survey of the outer docks", "start": "2026-01-12", "end": "2026-03-20", "type": "done" },
    { "id": "drive", "name": "Overhaul of the jump drives", "start": "2026-03-23", "end": "2026-07-31", "type": "on-track" },
    { "id": "ready", "name": "Fleet ready for the season", "start": "2026-08-03" }
  ],
  "containers": [{ "id": "ships", "label": "Freighters", "contains": ["survey", "drive", "ready"] }]
}
```

| Field | Rule |
|---|---|
| `scale` | A list of segments back to back, each with `start`, `end` and `unit` — `years`, `halves`, `quarters`, `months`, `weeks`, `days` or `hours`. A segment starts at the start of a period of its unit and ends at the end of one; the next segment starts right after it. Every period has one width, so a coarser segment compresses time. Without `scale` the engine takes the days of the nodes, from the earliest to the latest, in the unit that gives about ten periods. |
| `today` | A day `YYYY-MM-DD` or a time `YYYY-MM-DDTHH:MM` for the red today line: the line stays there. Without it the line stands on the day of drawing, and a picture that runs its scripts moves it to the reader's day. The line runs from the top of the header, with a triangle at each end pointing at it. |
| node `start`, `end` | The first and the last day of a work, `YYYY-MM-DD`, or its first and its last moment, `YYYY-MM-DDTHH:MM`. Without `end` the node is a milestone, a diamond on `start`: on the middle of a day, on the moment of a time. |
| node `type` | The status: `done` (green), `planned` (grey, the default), `on-track` (blue), `off-track` (red). |
| node `progress` | How much of a work is done, a percent from 0 to 100: its bar is deeper from the left over that part. |
| node `description`, `href`, `line`, `picture` | As in other kinds; a picture stands before the label, two lines high. Other fields of a node are not drawn, with a warning. |
| `containers` | Groups: bands across the chart with their labels on the left; a group may hold groups, two levels deep. A group that holds no groups may have a `description`, a paragraph under its label, and a `picture` left of the label, as in a node. The edges of a group that holds groups are darker lines across the chart. |
| `relations` | Dependencies: an arrow from the end of one node to the start of the next. |
| `style` | `face` and `shadow`, as in other kinds; see [`style`](#style). |
| `flows` | Of the kind `auto` alone, of works and milestones: each goes after the one before it, in its row, else in the row right under it. |

A scale that is fine near today and coarse further on — the months of this year, the next half-year by quarters, then a half-year:

```json
"scale": [
  { "start": "2026-01-01", "end": "2026-12-31", "unit": "months" },
  { "start": "2027-01-01", "end": "2027-06-30", "unit": "quarters" },
  { "start": "2027-07-01", "end": "2027-12-31", "unit": "halves" }
]
```

The periods are named `2027`, `H2.27`, `Q1.27`, `01.26`, `W14.26` (an ISO week), `30.03`, `09:00`. The edges of the scale and the starts of the periods of the next order — a year for weeks, months, quarters and half-years, a week for days, a day for hours — are darker lines.

**Rules**

- A label stands inside its bar on as few lines as fit, up to three. A bar too narrow for it has the label after it, else before it — beside the bar the label takes no room of the row —, else under or over it, else the bars go to rows of their own. When the next bar needs the room after it, the label moves under its bar; the labels of short bars one after another stand one under another, each under its bar, as a stair. A label under or over a bar moves left to end inside the chart. The room of a label is kept: nothing but the today line crosses it. A label that fits nowhere is cut with `…`, with a warning to shorten it. Every bar is as high as the tallest label inside a bar; a chart taller than an A4 landscape page has bars of fewer lines, down to one.
- A milestone is one line high whatever the bars, drawn over them: its diamond may cover the end of the bar before or after it by half its width. Its label is bold and stands after it — in a new row if need be —, before it when the chart has no room after it, under or over it only when it fits beside it nowhere; it may stand out of its row over free space.
- A pointer on a node lights it alone; the rest of the chart keeps its look.
- The works of a group are packed into rows by their days, each into the topmost row where it fits. A bar starts straight; one back to back with the bar before it takes its point into a notch.
- A bar beyond the scale stands a little out of it and ends in a wave, as a cut; a node wholly outside it is not drawn, with a warning. A dependency whose second node starts before the first ends is drawn with a warning.
- The picture is 1280 pixels wide, for a full screen and an A4 landscape page. A scale whose periods are too narrow for their labels is an error.
- A planned node whose days are over by today gets a hint: its status may need an update.
- No `fans`, `animation`, `activations` or blocks of steps.


### Nodes

A node is one box: a service, a storage, an interface, a person, an entity. In a sequence it is a participant of the exchange.

| Field         | Required | Meaning                                                                                                             |
| ------------- | -------- | ------------------------------------------------------------------------------------------------------------------- |
| `id`          | yes      | Any string, unique among nodes. Relations, containers and flows refer to it.                                        |
| `name`        | yes      | What the thing is called: two or three words — "Dock control", "Freight ledger".                                     |
| `description` | no       | What it does: one phrase without a full stop — "validates bookings and hands long work to the loader droids".       |
| `technology`  | no       | What it is built with: "Go", "React, Next.js", "PostgreSQL". Drawn as the bottom line, in square brackets.          |
| `type`        | no       | What role it plays: a node type from `node.types.toml`. Gives the colour, the small icon and the legend item. `backend` by default. |
| `icon`        | no       | Which known product it is: a brand icon from `assets/brands/`, by the file name without extension.                 |
| `picture`     | no       | A large drawing beside the text, for a node the story turns on: a file of `pictures/` beside the spec — [Pictures](#pictures). |
| `table`       | no       | What the box consists of: rows of short texts under the name — [Tables](#tables).                                  |
| `href`        | no       | Makes the node a link to its documentation. The address is inserted as is.                                          |
| `line`        | no       | The border: `solid` (default), `dashed` or `dotted`. It has no built-in meaning.                                    |
| `corner`      | no       | A cut lower right corner: `auto` — filled with the colour of the border, `empty` — with the colour of the canvas, or a colour `#rgb` / `#rrggbb`. None by default. |
| `style`       | no       | The look of this node: `{"volume": "thin"}`. `volume` — `flat` (default): the box alone; `thin` or `thick`: a tile, the box 4 or 7 px thick, its sides shaded in the colours of the type; `stack`: two more cards of the box behind it, down and to the right. |

**Rules**

- An unknown key or value of a node's `style` is an error.
- The volume changes the picture only: the layout and the search do not see it, and a change of it needs only [`redraw`](#command-redraw). A line that ends on the bottom of a node with a volume, or on the right side of a stack, ends on the edge of the volume.
- An unknown `type` is an error. An `icon` without a file is not: the node gets a placeholder sign, so check the name yourself. A `picture` without a usable file is an error.
- All nodes of a diagram have one width, the smallest that fits every name and description: one long text widens every node.
- A long name is drawn smaller, and a still longer one takes two lines. A description has up to three lines, about 150 characters. What does not fit is cut with `…`, and the command prints a warning that names the node.

**Advice**

- **No sentences, technologies or versions in the name;** the technology goes into `technology`, not into the name or the description.
- **Give every node a `type`.** The reader tells a storage from a service by colour before reading a word. Choose by the role in this diagram, not by the product: a queue is a queue even when it runs on a database. On a data model an entity is a `table`, an export or a document — a manifest, a report — is a `file`, a message of a data stream — an event or a command — is a `message`. If no type fits, [add one](#types) rather than bend another.
- **Give a brand icon to a known product.** Find it in `assets/brands/brands.json` by the keywords. A wrong icon is worse than none.
- **Give a picture to the few nodes the story turns on** — the ship, the gate, the ledger. A picture on every node is wallpaper.
- **Mark with `corner` where a link leads.** The engine gives the corner no meaning and does not tie it to `href`; the convention is the author's. A good one: `auto` — the link opens another diagram, the reader can step down into it; `empty` — the link opens a text page. Keep one convention across the diagrams of a project.
- **Keep ids short and stable:** the layout is carried onto an edited spec by ids.
- **Write all nodes in one manner:** all with descriptions or none, one language, one case. Descriptions suit an overview; a scenario or a sequence of many steps often reads better with names alone.

#### Tables

A table is rows of short texts under the name of a node. It shows what the box consists of: the attributes of an entity on a data model, the services of a server on a deployment diagram.

```json
{ "id": "ship", "name": "Ship", "description": "a freighter and the room of its hold", "type": "table",
  "table": [
    ["<b>id</b>", "uuid", "PK"],
    ["captain_id", "uuid", "FK"],
    ["call_sign", "text", "UQ"],
    ["hold_tonnes", "integer"]
  ] }
```

**Rules**

- `table` is a list of rows, a row is a list of cells, a cell is a string of one line. There is no header row, and no column has a meaning: what is written is drawn. A shorter row is padded with empty cells on the right.
- An empty row and a cell with a line break are errors that name the node and the row.
- **Bold:** `<b>` and `</b>` around a cell or a part of it — `"<b>id</b>"`. A tag without its pair is an error; any other text in angle brackets is drawn as written. The tag works in tables only.
- **Columns line up** across the boxes of a diagram by their number from the left: the second column of every table starts at one place, and so on. A table with much longer texts than the others keeps columns of its own.
- **Height.** A node with a table takes as many cells of the layout as its rows need: about ten rows per cell, a row less for every further line of the description. No other node stands in those cells, and lines go around them. Every row is drawn; for a table of more than 12 rows the command advises to shorten it.
- **Width.** In a diagram with a table the nodes may grow wider, to about 66 characters in a row. The cells of a wider table are cut with `…`, and the command prints a warning that names the node.
- Relations end at the node as a whole, never at a row. A node has one port per side: relations that come to one side meet in one point.

**Advice**

- **A table earns its place where the content of the box is the subject:** a data model, a deployment. On an overview a table in every node hides the lines: give the tables a diagram of their own. In a sequence a table pushes every step down.
- **A data model:** a node per entity, `"type": "table"`, a row per attribute — name, type, key mark — and a relation per reference, from the entity referred to towards the one that refers, with a verb for a label: "has", "places", "is paid by". A document exported from it is a `file`, a message of a stream a `message`.
- **A deployment:** a node per host or pod, a row per service — name, port, protocol. Containers for the zones.
- **Keep a table short:** the keys, the references and the two or three fields that explain the entity. Leave the rest to the schema.
- **Make the key bold, not half the table;** put a key mark — `PK`, `FK`, `UQ` — into a short third column.
- **Write all tables of a diagram in one manner:** the same columns in the same order, short type names — `timestamp`, not `timestamp with time zone`. One wide cell widens every node.
- **Mind the single port.** A tall node with many relations on one side gathers them in one point: spread the neighbours around it, or split the entity.

### Containers

A container is a frame with a title. Around nodes it shows what belongs together: one system, one team, one network zone, one layer. In a sequence a container of nodes frames neighbours in the row, and a container of steps is a [block of steps](#blocks-of-steps).

| Field      | Required | Meaning                                                                                                    |
| ---------- | -------- | ---------------------------------------------------------------------------------------------------------- |
| `id`       | yes      | Any string, unique among containers.                                                                       |
| `contains` | yes      | What lies directly inside: ids of nodes and containers; in a sequence, instead, ids of relations and blocks. |
| `label`    | no       | The title of the frame: the name of the group.                                                             |
| `description` | no    | A Gantt chart only: a paragraph under the label of a group in the column on the left. |
| `type`     | no       | A node type from `node.types.toml`: the group *is* a thing of that type, and the frame takes its colour and icon. Without it the frame is neutral: a plain group. |
| `href`     | no       | Makes the title of the frame a link.                                                                       |
| `line`     | no       | The line of the frame: `dashed` (default), `solid` or `dotted`.                                            |

**Rules**

- A container is not empty. An element lies in one container at most, and containers do not contain each other in a circle.
- `contains` lists direct members only: a node of a nested container is listed in the inner one.
- A relation connects nodes, never containers.
- In a sequence the nodes of a container stand side by side in `nodes`, and a container holds either nodes or steps, never both.

**Advice**

- **Give every container a `label`.**
- **One criterion per level:** systems, then teams inside them — not a mix.
- **To show that a whole group talks to something**, connect its entry node.
- **Do not frame a single node** without a reason, **or the whole diagram**: the title already names it.
- **In a sequence, frame the nodes of one system** when the story crosses its border: the reader sees which calls stay inside.

#### Blocks of steps

A block is a frame around a run of steps of a sequence: what happens only under a condition, one of several branches, what repeats. It is a container whose `contains` lists relations by their `id`, and other blocks.

```json
"containers": [
  { "id": "space", "label": "alt: hold space", "type": "condition", "contains": ["free", "full"] },
  { "id": "free", "label": "space is free", "type": "condition", "contains": ["number", "confirmed"] },
  { "id": "full", "label": "the hold is full", "type": "exception", "contains": ["refused"] }
],
"relations": [
  { "from": "orders", "to": "ledger", "label": "reserves hold space" },
  { "id": "number", "from": "ledger", "to": "orders", "label": "booking number", "line": "dashed" },
  { "id": "confirmed", "from": "orders", "to": "exchange", "label": "booking confirmed", "line": "dashed" },
  { "id": "refused", "from": "orders", "to": "exchange", "label": "booking refused", "line": "dashed" }
]
```

The title is your text: the engine reads no word of it. The `type` gives the colour. Without a `type` a block is the neutral frame. The types for the usual words of sequence diagrams:

| Title starts with | `type`        | What the block means                                                     |
| ----------------- | ------------- | ------------------------------------------------------------------------ |
| `opt`             | `condition`   | Steps that happen only when the condition of the title holds.            |
| `alt`             | `condition`   | One question with several answers: an outer block, and a block inside it for every branch. |
| `break`           | `exception`   | The failing path: a refusal, a failure, a rollback.                      |
| `loop`            | `loop`        | Steps that repeat: for every item, until a condition.                    |
| `par`             | `par`         | Branches that run at the same time.                                      |
| `critical`        | `critical`    | Steps that happen together or not at all: a transaction.                 |
| `ref`             | `subscenario` | Another diagram, referred to as one block.                               |

**Rules**

- A block names its relations by the `id` written in the spec. An unknown name, a name two relations share, or the id of a node or a container is not a step.
- The steps of a block follow one another in `relations`, the steps of the blocks inside it counted, with no foreign step between them. The error names the step that stands between.
- Blocks exist in a sequence only.

**Advice**

- **Title the block with the word and the condition:** `"opt: the pad is clear"`, `"loop: every crate"`. A branch of an `alt` is titled with its answer: `"space is free"`.
- **A block where the reader would misread the picture without it:** two answers to one question drawn one after the other look like two things that both happen. Do not frame steps only to name them.
- **Two levels are enough.** An `alt` with its branches is already two.
- **Type the blocks that matter** and leave the rest neutral; give `exception` to the failing path only — red draws the eye.
- **A step in two branches is two relations.** If both branches end with the same answer, put that step after the block.

### Relations

A relation is an arrow from one node to another. In a sequence it is one step of the exchange.

| Field        | Required | Meaning                                                                                                    |
| ------------ | -------- | ---------------------------------------------------------------------------------------------------------- |
| `from`, `to` | yes      | Node ids. The arrow points at `to`. In a sequence the same node twice is a loop: work inside the node — a check, a calculation. |
| `id`         | no       | Any string, unique among relations. Needed when a block of steps names the relation.                       |
| `label`      | no       | What happens: a verb phrase read from `from` — "books a berth". An answer in a sequence is named by what comes back: "booking number". |
| `technology` | no       | How: the protocol or the transport — "HTTPS", "SQL", "Kafka". Drawn under the label, in square brackets.   |
| `role`       | no       | `"main"` — the relation is on the main path of the story: main relations set the reading direction, left to right. A sequence ignores it: the order of the steps is the story. |
| `fan`        | no       | The [fan](#fans) the relation belongs to. Architecture only.                                                |
| `href`       | no       | Makes the line and its label a link.                                                                       |
| `line`       | no       | `solid` (default), `dashed` or `dotted`. No built-in meaning; in a sequence dashed is, by custom, an answer. |
| `signal`     | no       | The thing that travels along the relation — "booking", "price list" — shown on the moving dots. For the relations where the reader should see what moves and the thing has a short clear name. A list — `["charge", "refund"]` — for a line that carries several things. |
| `reply`      | no       | The thing that comes back along the same line — "receipt", "prices" — on dots that drift back. For an answer worth seeing but not worth an arrow of its own. `""` gives the dots without a word. |
| `hint`       | no       | A few explaining paragraphs shown under the pointer — [Hints](#hints).                                     |
| `activate`, `deactivate` | no | In a sequence: `true` or `false`, a correction of the activation bars — [Activations](#activations). |

**Rules**

- Both ends are existing nodes. A relation from a node to itself is drawn in a sequence only.
- In a sequence the order of `relations` is time, top to bottom, and an answer is a relation of its own, from the callee back to the caller: nothing is answered for you.
- A label that starts with a number and a dot — `1.`, `12.` — gets the number on a small plate.
- The words of `signal` and `reply` are shown only with `"animation": "on"` in [`style`](#style). A word is one line of at most 24 characters; a list holds up to six of them.
- A label wraps by words. In a sequence a single word wider than its arrow is not broken, and the command prints a warning that names the relation.

**Advice**

- **Mark the main path** of an architecture diagram with `"role": "main"`, and **number it** in story order: `"1. books a berth"`. The main path is a path, not every relation; secondary relations get no numbers. A sequence needs no numbers: the order is on the picture.
- **Label every relation.** A line without a label says only "these two are connected".
- **Keep labels short:** three to six words. Long labels push the nodes apart and the steps of a sequence down.
- **Point the arrow the way the thing travels.** A call points from the caller to the callee. Data — a write, a read, a message, a file — points the way the data moves: `api → db` for "stores the booking", `db → report` for "loads the bookings". A read is the case to watch: the reader makes the call, yet the arrow points at the reader.
- **Two nodes that talk both ways** get two relations only if both matter. Otherwise the answer is a `reply`.
- **The action is the label, the thing is the `signal`.** Name the things that tell the story and leave the other relations with plain dots: a word on every line is noise.
- **In a sequence draw the answers that matter** and leave out an "ok" after every call; an answer the story goes on from is a relation of its own, an acknowledgement is a `reply`.

#### Hints

A hint is a callout shown while the pointer is on a relation. It holds what does not fit a label: why the call is made, what happens on failure, a limit worth knowing.

```json
{ "from": "web", "to": "api", "label": "requests a berth",
  "hint": "The console sends the booking and waits for the answer.\n\nA refused booking comes back with the <b>reason</b>." }
```

**Rules**

- An empty line — `\n\n` — separates paragraphs. `<b>…</b>` marks words; no other tag is allowed. At most 600 characters.
- A relation with a hint carries a small mark on its line, inviting the pointer. The hint itself needs the script of the picture: it is not shown in [Image](#image).
- When the picture has no room for a hint, the command prints a note that names the relation.

**Advice**

- **A hint explains, a label names.** The hint says what a reader would ask next.
- **Two or three short paragraphs,** and two or three marked terms — the ones a reader should carry away.
- **Give hints to the relations that need them.** A mark on every relation invites nothing.
- **In a sequence a hint is the note beside a step:** a reason, a refusal, a limit.

#### Activations

In a sequence a narrow bar on the line of a node — an activation — says that the node is busy: it has been called and has not answered yet, or it waits for the answer to its own call. A bar on a bar is a call that came while the node was waiting.

The bars are read from the order of the arrows: a call opens a bar on the callee, and its answer — the arrow back to the caller — ends it. So most specs need no mark: write every answer as its own relation, draw, and look at the bars. Where the picture is wrong, a mark on the relation corrects it:

| Mark                  | Says                                                                                     | For                                                          |
| --------------------- | ---------------------------------------------------------------------------------------- | ------------------------------------------------------------ |
| `"activate": true`    | This arrow is a call: it opens a bar on `to`, even where it looks like an answer.        | A callback: the callee calls back its caller before it answers. |
| `"activate": false`   | This arrow opens no bar on `to`.                                                          | A notification: a message nobody answers or works on.        |
| `"deactivate": true`  | The bar of `from` ends at this arrow.                                                     | A node that has answered, and later sends something new.     |
| `"deactivate": false` | This answer does not end the bar of the caller: it goes on waiting.                       | An answer in parts: progress first, the result later.        |

The marks are those of Mermaid's `+` and `-` and PlantUML's `++` and `--`, written on the arrow. `style.activations` sets how the bars are drawn:

| `style.activations` | What is drawn                                                    |
| ------------------- | ---------------------------------------------------------------- |
| `auto`, the default | The bars read from the arrows, corrected by the marks.           |
| `marked`            | Only the bars that `"activate": true` opens and `"deactivate": true` ends. |
| `off`               | No bars.                                                         |

**Advice**

- **Write no mark first.** A request with its answer, a chain of calls and an `alt` with an answer in each branch come out right.
- **Do not use a mark to make the picture prettier.** A bar says that a node is busy; a reader takes it for a fact.
- **Take `off`** for an exchange of messages where nobody waits for anybody: a protocol, a stream of events.

### Fans

Architecture only. A fan draws several relations with a shared end as one trunk that branches. It shows one idea that goes from one node to many or from many to one: a topic and its consumers, a gateway and the services behind it.

```json
"relations": [
  { "from": "bus", "to": "mail", "fan": "consumers" },
  { "from": "bus", "to": "stock", "fan": "consumers" },
  { "from": "bus", "to": "bi", "fan": "consumers" }
],
"fans": [{ "id": "consumers", "label": "relays the signal", "technology": "Kafka" }]
```

| Field        | Required | Meaning                                                                |
| ------------ | -------- | ---------------------------------------------------------------------- |
| `id`         | yes      | Any string, unique among fans. Relations name it in their `fan` field. |
| `label`      | no       | The shared label, written once on the trunk.                           |
| `technology` | no       | A line under the shared label, in square brackets.                     |

**Rules**

- The relations of a fan share one end: the same `from`, or the same `to`.
- The shared label is drawn only if at least one relation of the fan has no label of its own; otherwise the command warns.

**Advice**

- **Label the fan, not its relations.**
- **One fan — one meaning.** Relations that only happen to share an end read better as separate lines.
- **A fan on the main path:** `"role": "main"` on its relations, one number in the fan's label.

### Flows

Architecture only. A flow fixes the order of its items: steps of a scenario, stages of a pipeline, the path of data through layers, a tree.

```json
"flows": [{ "id": "steps", "kind": "left-to-right", "items": ["s1", "s2", "s3", "s4"] }]
```

| Field       | Required | Meaning                                                                                         |
| ----------- | -------- | ----------------------------------------------------------------------------------------------- |
| `id`        | yes      | Any string, unique among flows.                                                                 |
| `kind`      | no       | What "next" means — the table below; `auto` by default.                                                            |
| `items`     | yes      | Ids of nodes or containers, in order.                                                           |
| `same_size` | no       | `true` — the containers of the flow get exactly one size. By default they only try to.          |

| `kind`                        | The next item is              | Use it for                                                      |
| ----------------------------- | ----------------------------- | --------------------------------------------------------------- |
| `auto`                        | chosen by the search          | You know the order but not the best shape. A good first choice. |
| `left-to-right`               | to the right                  | A short chain read as a line.                                   |
| `top-to-bottom`               | below                         | Layers, a vertical list of stages.                              |
| `left-to-right-top-to-bottom` | to the right or below         | A long chain that may turn and stay compact.                    |
| `row`                         | in the next cell to the right | A fixed line: a row of folders, the heads of a table.           |
| `column`                      | in the next cell below        | A fixed list: the files of a folder, the items of a menu.       |

**Rules**

- A flow has at least two items, none repeated, and none inside another item of the same flow.
- The first four kinds are soft: the order holds, the exact places are free. `row` and `column` are strict: the items stand in neighbouring cells, in order. The items of a strict flow are nodes that lie directly in one container or all outside containers.
- Strict flows that share nodes must agree: no circles, one cell per node.
- **A tree** is strict flows nested under one another: a column starts from a node of a row, rows start from the nodes of that column, and so on — an organisation chart, a tree of folders. A node then takes the room of everything that hangs on it, and the next node of its flow stands after that room. Two rows, or two columns, cannot start from one node.
  ```json
  "flows": [
    { "id": "departments", "kind": "row", "items": ["fleet", "supply"] },
    { "id": "fleet_under", "kind": "column", "items": ["fleet", "wing"] },
    { "id": "fleet_sections", "kind": "row", "items": ["wing", "gunnery", "navigation"] },
    { "id": "supply_under", "kind": "column", "items": ["supply", "depot"] }
  ]
  ```

**Advice**

- **A structure diagram needs no flow.** Main relations already set the reading direction; a flow only takes freedom from the search.
- **Only the steps are items.** Conditions off the path, storages and external parties find their places around the flow.
- **Start with `auto`.** If the picture got worse, loosen the flow: a softer kind, fewer items, or none.
- **Strict kinds are for one obvious arrangement:** a list, a table, a tree.

### Style

`style` says what moves on the picture, how the nodes look and how the bars of a sequence are drawn. It changes the picture only: a change of `style` needs only [`redraw`](#command-redraw).

```json
"style": { "animation": "on", "face": "lit", "shadow": "on" }
```

| Key           | Values                            | What it does                                                                                     |
| ------------- | --------------------------------- | ------------------------------------------------------------------------------------------------ |
| `animation`   | `on`, `off` (default)             | `on`: dots drift along the relations with the words of `signal` and `reply`; in a sequence they walk the steps in order. |
| `face`        | `plain` (default), `lit`          | `lit`: the face of every node is lit from above — a light wash over its upper half, a shade at its foot and a thin light line along its top edge. |
| `shadow`      | `on`, `off` (default)             | `on`: a soft shadow of two layers under every node — a tight one at its foot and a wide one down and to the right — under its [volume](#nodes) too. In the light theme only: a dark canvas gets none. |

A node with a dashed or dotted `line` is one not there yet: it gets neither the lit face nor the shadow.
| `activations` | `auto` (default), `marked`, `off` | The activation bars of a sequence — [Activations](#activations).                                 |

**Rules**

- An unknown key or value is an error: a misspelt key would change nothing and say nothing.
- A hint always grows out of its mark, and the mark holds still.
- A reader whose system asks for reduced motion gets a still picture whatever `style` says.

**Advice**

- **Switch the signals on where the picture tells what happens:** who sends what to whom, a request and its answer, the steps of a sequence.
- **Leave them off where the picture shows structure** — containers, a hierarchy, a data model — and where motion is unwelcome: a slide someone talks over, a page with many diagrams.

## 3. Commands

| Command                             | What it does                                                     | When                                                                                           |
| ----------------------------------- | ---------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| [`genetic draw`](#command-draw)     | Searches for a layout, draws the picture and saves the layout.   | A new diagram. A node, a relation, a container, a fan or a flow was added, removed or rewired. A table changed the height of its node. |
| [`genetic redraw`](#command-redraw) | Draws the picture again from the saved layout, without a search. | A text, a cell of a table, a link, a line, a corner, a type, an icon, a `signal`, a `hint` or the `style` changed. |
| [`genetic spec`](#command-spec)     | Takes the spec back out of a picture.                            | The spec of a picture is lost or is not at hand.                                               |

Both commands write `<name>.svg` alone and take the layout from the picture of that name already there. A sequence or a Gantt chart has nothing to search for: either command draws it at once from the spec alone and ignores the options of the search. One command for every edit: `genetic draw <spec>`.

### Command `draw`

Searches for a layout and writes `<name>.svg`, which carries it. Small diagrams take seconds.

```sh
genetic draw <spec> [--fresh] [--seed <N>] [--timeout <seconds>] [--evaluations <N>]
                    [--threads <N>] [--trace <dir>] [--quiet]
                    [--out <dir>] [--name <name>] [--node-types <toml>] [--home <dir>] [--source-version <label>]
```

| Option                     | Meaning                                                                                                    | Example                                 |
| -------------------------- | ---------------------------------------------------------------------------------------------------------- | --------------------------------------- |
| `--fresh`                  | A new arrangement: the layout of the picture already there is left out.                                    | `--fresh`                               |
| `--seed <N>`               | The start of the search, 1 by default. Another seed gives another layout of the same spec.                 | `--seed 2`                              |
| `--timeout <seconds>`      | The time limit of the search: CPU time of all threads together, 300 by default.                            | `--timeout 60`                          |
| `--evaluations <N>`        | The limit by the number of evaluated layouts instead of time.                                              | `--evaluations 20000`                   |
| `--threads <N>`            | Threads; half of the cores by default.                                                                     | `--threads 2`                           |
| `--trace <dir>`            | Writes a report of the search: `index.html` with a score chart and a snapshot of every improvement.        | `--trace starport-trace`                |
| `--quiet`                  | No progress lines; the result is still printed.                                                            | `--quiet`                               |
| `--out <dir>`              | The output folder; the folder of the spec by default.                                                      | `--out docs/diagrams`                   |
| `--name <name>`            | The name in the output file names. By default the spec file name without `.json` and a trailing `-spec`.   | `--name starport-overview`              |
| `--node-types <toml>`      | Your node types on top of `node.types.toml` — [Types](#types).                                             | `--node-types docs/diagrams/types.toml` |
| `--home <dir>`             | The engine folder, with `node.types.toml` and `assets/`. By default it is found next to the binary or up the directory tree. | `--home ~/dev/genetic` |
| `--source-version <label>` | Any label of yours, stored in the layout of the picture and in its `data-source-version` attribute.        | `--source-version 3f2a91c`              |

**Rules**

- The command prints what it wrote, the score and how the search ended:
  ```
  starport.json → starport.svg
    score 131 = rows 60 + length 44 + bends 20 + area 6 + labels 1
    evaluations 17108, generations 15, threads 4, 0.9 s, cpu 3.1 s, seed 1; stopped: best score unchanged for 15 generations
  ```
- The search loads the processor for seconds on a small diagram and up to the time limit on a big one. It stops by itself when the layout stops improving: `stopped: best score unchanged…`. Without these words it was cut short by `--timeout` or `--evaluations`.
- The score is a penalty: lower is better. It compares layouts of one spec only, and a lower score is not always a better picture: look at it.
- The picture already there, `<out>/<name>.svg`, is the previous layout: `previous layout: starport.svg`. It is carried by ids — kept nodes keep their places, new ones are fitted in, a renamed id is a new node — and becomes one of the lineages of the search, so the result is never worse than it by the score.
- A picture drawn before the layout was put into pictures carries none; an old `<name>-layout.json` beside it is then read once, with a note, and the new picture carries the layout from then on. The old file can be deleted after that.
- With `--evaluations` and one seed the result is the same on any machine.

**Advice**

- **Draw in place:** the same `--out` and `--name` as the last time, so the old picture is found. Elsewhere a small edit may move every node, and readers who know the diagram lose their way. `--fresh` only when you want a new arrangement.
- **Let the search finish;** leave the other search options at their defaults. A busy processor is the search at work, not a hang.
- **The result must repeat** — a build script, a test: set `--evaluations`, taken from an unlimited run and rounded up.
- **A big diagram:** lower `--timeout` for a draft, raise it when the search was cut short. **Scripts and agents:** `--quiet`.

### Command `redraw`

Draws the picture again from the layout it carries, without a search, in a fraction of a second.

```sh
genetic redraw <spec> [--json <file>]
                      [--out <dir>] [--name <name>] [--node-types <toml>] [--home <dir>] [--source-version <label>]
```

| Option                                                          | Meaning                                          | Example                         |
| --------------------------------------------------------------- | ------------------------------------------------ | ------------------------------- |
| `--json <file>`                                                 | Writes the exact score: the total and its terms. | `--json starport-score.json`    |
| `--out`, `--name`, `--node-types`, `--home`, `--source-version` | As in [`draw`](#command-draw).                   |                                 |

**Rules**

- The layout is the one of the picture already there, `<out>/<name>.svg`, or of an old `<name>-layout.json` beside a picture that carries none. With neither: `redraw: no layout`.
- Nodes and lines stay where they were. A picture redrawn from an unchanged spec comes out byte for byte the same.
- A spec changed since its layout was found gets a warning, `spec changed after layout`: the old places may no longer be the best, and a [`draw`](#command-draw) may find better ones. A change of `style` alone, of the diagram or of a node, gives no warning: it never touches the layout.
- A layout of another set of nodes is refused: `layout belongs to another spec`. A layout a changed table no longer fits — a taller node would cover a neighbour — is refused too: `the layout does not fit the spec`.

**Advice**

- **Use it after any change that moves nothing:** texts, cells of a table, links, lines, corners, types, icons, `signal`, `reply`, hints, `style`.
- **The structure changed, the nodes came out wider or the layout is refused:** `genetic draw <spec>` — it starts from the same picture.
- **Node types or brand icons changed:** redraw every diagram that uses them.
- **Give the same `--out`, `--name` and `--node-types` as to `draw`**, so the picture is found and overwritten in place.

### Command `spec`

Every picture carries its spec: the text of the spec file, word for word, in `<metadata id="genetic-spec">` at its end. The command takes it out.

```sh
genetic spec <picture> [--out <file>]
```

| Option         | Meaning                                                                 | Example                 |
| -------------- | ----------------------------------------------------------------------- | ----------------------- |
| `--out <file>` | Writes the spec into this file; without it the spec goes to the output. | `--out starport.json`   |

**Rules**

- The spec comes back byte for byte: its hash is the `data-spec-hash` of the picture.
- The layout is in the picture too, in `<metadata id="genetic-layout">`, after the spec: a picture taken out and drawn back in place keeps its arrangement.
- A picture drawn before the spec was put into pictures carries none: `the picture carries no spec`.
- The spec and the layout are not drawn and take no glyphs of the font. They add the size of the spec file to the picture, and the layout about 1–4 KB.

**Advice**

- **A picture is shared and its spec is not:** `genetic spec picture.svg --out picture.json`, edit it, draw it again.
- **Keep secrets out of a spec:** anyone who opens the picture reads it.

## 4. Embedding

A picture is put into a page in one of three ways. They differ in what works: hover, links, the theme and what [moves](#motion).

| Way               | What it is                                                                                | Hover and links        | Theme                                                |
| ----------------- | ----------------------------------------------------------------------------------------- | ---------------------- | ---------------------------------------------------- |
| [Object](#object) | The picture stays a file, shown in `<object>` or opened in a browser tab. The simple way. | work                   | the system one, or `#dark` / `#light` in the address |
| [Inline](#inline) | The `<svg>` markup is put into the HTML of the page. For pages built from a template.     | work under conditions  | the system one, or the `data-theme` attribute        |
| [Image](#image)   | `<img>` or a Markdown image. For places that allow nothing else, GitHub among them.       | none                   | the system one                                       |

**Advice**

- **Do not put a `title` attribute on the picture or around it:** the browser shows it as a tooltip on top of the hover highlighting and the hints.
- **Name the picture with `aria-label`** on `<object>` or with `alt` on `<img>`.

### Object

The picture stays a file; the page needs nothing else.

```html
<object type="image/svg+xml" data="starport.svg"></object>
<object type="image/svg+xml" data="starport.svg#dark"></object>
```

**Rules**

- The file is served as `image/svg+xml`. A relative `href` of the spec is resolved from the address of the SVG file; links open in the whole window.
- The theme is the system one unless the address ends with `#dark` or `#light`.

**Advice**

- **Prefer this way,** and always for several pictures on one page.
- **A page with its own theme switch** replaces the `<object>` with a copy whose `data` ends with the other theme: changing `data` of a loaded `<object>` leaves it blank.

### Inline

The content of the file is put into the HTML as it is, from `<svg` to `</svg>`, with its `<style>` and `<script>`.

```html
<svg data-theme="dark" …>…</svg>
```

**Rules**

- Hover needs the scripts of the picture to run: the markup must be in the HTML the browser loads — written by the server or at build time. A picture added later through `innerHTML` is drawn, but its scripts do not run.
- Markdown renderers and HTML sanitizers strip `<script>` and `<style>`.
- The content security policy of the page must allow inline scripts, inline styles and `data:` addresses.
- A relative `href` of the spec is resolved from the address of the page. The theme is the system one unless the root element has `data-theme="dark"` or `"light"`.
- The styles of the picture also reach other `<svg>` elements of the page.

**Advice**

- **A page with its own theme switch** sets `data-theme` on every picture: `document.querySelectorAll('svg[data-spec-hash]')`.
- **To add a picture from a script,** insert the markup and replace each of its `<script>` elements with a newly created one with the same text, in their order.
- **If something strips the scripts or the styles disturb the page,** use [Object](#object).

### Image

The picture is shown by `<img>` or as a Markdown image.

```html
<img src="starport.svg" alt="Starport cargo exchange">
```

**Rules**

- No script runs and no link inside the picture works: no hover, no hints, no links. Signals still move — [Motion](#motion).
- The theme is always the system one.

**Advice**

- **Use it where nothing else is allowed:** a README, a wiki that sanitizes HTML.

### Motion

| What moves                                                                   | [Object](#object), [Inline](#inline) | [Image](#image) |
| ---------------------------------------------------------------------------- | ------------------------------------ | --------------- |
| Signals, when the spec switches them on                                      | yes                                  | yes             |
| The animation of a node picture                                              | yes                                  | yes             |
| Hover: a node with its neighbours or a relation with its ends stays bright, the rest is dimmed | yes                | no              |
| Hints                                                                        | yes                                  | no              |

**Rules**

- While the pointer is on a node, dots run along its relations; in a sequence the pointer on the line of a node or on its bars is the pointer on the node.
- A reader whose system asks for reduced motion gets a still picture. A printed picture carries no signals and no hint marks.

**Advice**

- **A page with many pictures:** switch the signals off in all but the one the page is about.
- **A site that serves pictures through its own image proxy** may strip styles or freeze animation: look at the picture there before you rely on the signals.

## 5. Extending

None of them needs a change of code or a rebuild: the binary reads them from disk on every run.

| What                  | What it is                                                           | What for                                                               |
| --------------------- | -------------------------------------------------------------------- | ---------------------------------------------------------------------- |
| [Brands](#brands)     | Product logos in `assets/brands/` with the dictionary `brands.json`. | The `icon` field of a node: the product is recognized at a glance.     |
| [Types](#types)       | Node types in `node.types.toml` with icons in `assets/icons/`.       | The `type` field of a node or a container: colour, icon, legend label. |
| [Pictures](#pictures) | Drawings in the folder `pictures/` beside your specs.                | The `picture` field of a node: a large drawing beside the text.        |

### Brands

A brand is a logo file `assets/brands/<name>.svg` or `<name>.png` and an entry in the dictionary `assets/brands/brands.json`:

```json
{ "icon": "apache-kafka", "file": "apache-kafka.svg", "keywords": ["Kafka"] }
```

| Field      | Meaning                                                                                   |
| ---------- | ----------------------------------------------------------------------------------------- |
| `icon`     | The name of the brand: the value of `icon` in a spec and the file name without extension. |
| `file`     | The file in `assets/brands/`.                                                             |
| `keywords` | The words in a product name or a `technology` that point to the brand.                    |

**Rules**

- The engine takes the file by the name in `icon`; the dictionary is for people and agents who choose icons.
- `genetic redraw` is enough to see a new brand.

**Advice**

- **Take an SVG** — [Simple Icons](https://simpleicons.org) has most products — or a small square PNG, 64 × 64: the whole file goes into every picture that uses it.
- **Name the brand as the product is written,** in lower case with hyphens: `apache-kafka`, `postgresql`. **Add every new file to the dictionary.**
- Logos are trademarks of their owners: see `THIRD_PARTY_NOTICES.md`.

### Types

A node type is a section of `node.types.toml`. The name of the section is the value of `type` in a spec; the comment above it says what the type is for.

```toml
# A running process: a service, a worker, a pipeline.
[backend]
order = 2
legend = "Service"
icon = "assets/icons/backend.svg"
light = { fill = "rgba(52, 211, 153, 0.18)", stroke = "#059669" }
dark = { fill = "rgba(6, 78, 59, 0.4)", stroke = "#34d399" }
```

| Field           | Meaning                                                                        |
| --------------- | ------------------------------------------------------------------------------ |
| `order`         | The place in the legend: smaller is further left.                              |
| `legend`        | The label in the legend.                                                       |
| `icon`          | The icon file: an SVG in a 16 × 16 square.                                     |
| `light`, `dark` | The colours of the theme: `fill` of the box, `stroke` of its border and icon.  |

**Rules**

- A new type needs all the fields. A relative `icon` path starts at the folder of the file that sets it.
- In the icon, lines take the stroke colour of the type, and elements with the class `sigil-fill` are filled with it.
- A file given with `--node-types` is laid over `node.types.toml` and names only what it changes — a whole new type, or single fields of an existing one:
  ```toml
  [backend]
  legend = "Serveur"

  [queue]
  order = 20
  legend = "Queue"
  icon = "icons/queue.svg"
  light = { fill = "rgba(20, 184, 166, 0.15)", stroke = "#0f766e" }
  dark = { fill = "rgba(19, 78, 74, 0.45)", stroke = "#5eead4" }
  ```
- `genetic redraw` is enough to see a changed type.

**Advice**

- **A type of one project, a translated legend, another icon** go into a file of your own, given with `--node-types` to every run: the engine folder stays untouched.
- **Start the icon from a copy** of one in `assets/icons/`, and **take a hue no other type uses.**
- **A type meant for frames takes a low `fill`:** nested frames add their tints up.
- **Write the comment:** it is the documentation of the type.

### Pictures

A picture is a file `pictures/<name>.svg` in the folder of the spec that names it; `<name>` is the value of `picture` in the spec. The examples keep theirs in [`examples/pictures/`](examples/pictures/). The markup of the file goes into the diagram as it is, scaled into a square in the left part of the node, so the file must be written to live inside a diagram — and inside a page that holds several diagrams.

```xml
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48">
  <style>
    .pic-ledger-main { fill: none; stroke: var(--text, #0f172a); stroke-width: 1.5; }
    .pic-ledger-move { fill: var(--region-stroke, #d97706); animation: pic-ledger-blink 4s ease-in-out infinite; }
    @keyframes pic-ledger-blink { 0%, 55%, 100% { opacity: 1; } 75% { opacity: 0.15; } }
    @media (prefers-reduced-motion: reduce) { .pic-ledger-move { animation: none; } }
  </style>
  <rect class="pic-ledger-main" x="9" y="6" width="30" height="36" rx="2.5"/>
  <circle class="pic-ledger-move" cx="33.5" cy="12" r="1.7"/>
</svg>
```

**Rules**

- **The root** is `<svg>` with a `viewBox`. The drawing is fitted into the square by its view box and centred.
- **Colours come through styles.** A style variable of the diagram follows the theme; a fixed colour stays the same in both. A variable works in a `<style>` rule or a `style` attribute, not in an attribute such as `stroke="…"`.

  | Variable                              | What it is                                      |
  | ------------------------------------- | ----------------------------------------------- |
  | `--text`                              | The main text: the strongest line.              |
  | `--text-muted`, `--text-dim`          | Secondary text: quieter lines.                  |
  | `--bg`                                | The canvas.                                     |
  | `--arrow`                             | A relation line.                                |
  | `--region-stroke`                     | The amber of frames: an accent.                 |
  | `--arrow-emphasis`, `--security-line` | Green and red accents.                          |
  | `--<type>-stroke`, `--<type>-fill`    | The colours of a node type the diagram uses.    |

  Give every variable a fallback, `var(--text, #0f172a)`.
- **Every name starts with the name of the file.** A `<style>` inside the file applies to the whole page, so each class and each `@keyframes` is named `pic-<name>-…`, and no rule uses a bare element selector such as `path { … }`. **No `id`**, or one with the same prefix.
- **Animation** is one quiet style animation, switched off under `@media (prefers-reduced-motion: reduce)`. A shape that turns or scales needs `transform-box: fill-box` with a `transform-origin` in percent.
- **Not allowed:** `<script>`, `<foreignObject>`, a nested `<svg>`, references to other files or addresses.
- **Size:** a few kilobytes: the file is repeated for every node that shows it.
- `genetic redraw` is enough to see a changed picture. A picture never makes a node taller; the nodes get wider only when the text no longer fits beside it.

**Advice**

- **Let Claude Code draw it.** A picture is a small file with strict rules — the kind of work an agent does well. Give it this section as the brief and say what to draw:

  ```text
  Draw pictures/tug.svg beside my spec: a small space tug seen from the side, pulling a
  container — retro sci-fi, plain lines. Follow the Pictures requirements of
  docs/reference.md to the letter: view box 48 × 48, colours through the style
  variables with fallbacks, every class and @keyframes named pic-tug-…, no ids,
  one quiet animation (the engine glow fades in and out, about 4 s), switched
  off under prefers-reduced-motion. Then put it on a node of a small spec, draw
  it and show me the node in the light and in the dark theme.
  ```

- **Draw for a small size:** the picture is shown about 44 px high, next to small text. Draw to the edges of the view box, in lines about 1.5 units wide, with two line colours and one accent: `--text` for the outline, `--text-muted` for the details, the accent for what moves. Look at it in both themes.
- **Start from a copy** of a file in [`examples/pictures/`](examples/pictures/): they follow these rules.
