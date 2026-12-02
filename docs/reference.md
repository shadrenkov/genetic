# Reference

The guide to drawing diagrams with Genetic, for a person and for an agent. Pictures of every feature are in [`examples.md`](examples.md); every feature in a numbered table in [`features.md`](features.md); the inside of the SVG file in [`internals.md`](internals.md).

1. [Start](#1-start) — how to prepare a project and how to draw a diagram, step by step
2. [Spec](#2-spec) — the JSON format, element by element
3. [Commands](#3-commands) — `draw` and `spec`, and what `draw` prints
4. [Embedding](#4-embedding) — the picture in a page; the picture as a draw.io diagram
5. [Project settings](#5-project-settings) — `genetic.toml`, logos, types, pictures
6. [Recipes](#6-recipes) — common diagrams: the question each answers and what goes on it

Every element of section 2 has one form: what it is and what it is for, an example, a table of its fields, **Rules** — what the engine does and refuses — and **Advice** — how to use it well. Sections 3–5 keep **Rules** and **Advice**; a recipe of 6 has its question, **Composition** — what goes on the diagram —, a whole spec and **Advice**. A part with nothing to say is left out.

A JSON example that starts with `{` and holds `nodes` is a whole spec: it draws as it is. Any other example is a fragment or a file of its own, and the line in italics before it says where it goes.

## 1. Start

Genetic draws a diagram from a description. You write *what* is on it — the boxes, called nodes, the arrows between them, called relations, and the frames around them, called containers; the engine finds *where* everything goes, routes the arrows and draws the picture.

```json
{
  "nodes": [
    { "id": "console", "name": "Captain's console", "type": "frontend" },
    { "id": "dock", "name": "Dock control", "type": "backend" }
  ],
  "relations": [
    { "from": "console", "to": "dock", "label": "books a berth" }
  ]
}
```

Saved as `starport.json`, it is drawn by `genetic draw starport.json` into `starport.svg` beside it.

| Part    | What it is | What for |
| ------- | ---------- | -------- |
| Spec    | `<name>.json`, a JSON file you write — [Spec](#2-spec). | Says what is on the diagram. It is the source: you change it, never the picture. |
| Command | `genetic draw <spec>` — [Commands](#3-commands). | Checks the spec, finds where everything goes and draws it. |
| Picture | `<name>.svg`, written by the command beside the spec: one file with both themes, the font and the icons, which carries the spec and the layout — where the nodes stand. | What the reader sees in a browser or a page — [Embedding](#4-embedding). Drawn with `--drawio`, draw.io also opens it to move, restyle and annotate — [draw.io](#45-drawio). |

You never set a coordinate, a size or a route. The next `draw` reads the layout from the picture already there: an edit that keeps the structure is drawn at once, in the same places; a new node or a rewired relation starts a search from that layout, which keeps the old places where it can — [When the layout fits](#311-when-the-layout-fits). A sequence and a Gantt chart have no layout: they are drawn at once.

### 1.1 Prepare the project

Once per project. In a project that already has its conventions — its types and tags in `genetic.toml`, its own notes — read them, decide only what is missing, and go to [1.2](#12-draw-a-diagram). The first diagram needs only step 1 — the spec above draws as it is, with the standard types; the rest pays as soon as a project has several diagrams. The aim: every node stands for one thing of the domain, every sort of thing looks the same on every diagram, and every node links to the page that describes its thing. A reader who has read one diagram of the project reads them all.

1. **Build the engine:** with Rust installed, `cargo build --release` in the folder of the repository — `README.md`. Do not copy the binary `target/release/genetic` out of it: it reads its standard types and icons from that folder. Call it by its path, or through a link on your `PATH`.
2. **Look at what there is:** the [standard types](#251-standard-types) and the product logos the engine knows, `assets/brands/brands.json`.
3. **Decide the conventions** — with the team, where there is one: answer the questions below. Most answers are [types](#25-types): a type is a named set of values — a colour, an icon, a line, a logo — that an element takes by naming the type in its `type` field. One edit of a type restyles every element of it.
4. **Write the answers down** beside the specs, in the folder `draw` writes the pictures into: the types, the tags, the default style and the legend title into `genetic.toml`; logos the engine lacks into `brands/`; drawings for nodes into `pictures/` — [The project folder](#51-the-project-folder). `draw` finds them there by itself. A diagram then only names what was decided; how things are named and where they link, keep in the project's own notes. Keep the specs and the pictures together, in git.

| Question | The answer | See |
| -------- | ---------- | --- |
| What sorts of things does the domain have: services, stores, queues, people, screens, entities? | A node type per sort: a standard one where it fits, with a legend label in the project's words; a new one where none fits. | [2.5](#25-types) |
| Which products are they built on? | A type per product, made of its sort, with the product's logo and technology: `postgres` of `database`. | [2.5](#25-types), [5.2](#52-brands) |
| Which sorts of relations must a reader tell apart: a call, an event, a flow of data, a reference? | A relation type per sort: its colour, line, heads and legend label. Three or four read best. | [2.3](#23-relations) |
| What else may an element be: planned, legacy, outside the scope? | A type that sets one thing, laid over the sort: `"type": ["backend", "proposed"]`, the last winning. | [2.5](#25-types) |
| What does a frame mean? | A frame that depicts a thing takes the type of that thing; a frame that only groups stays without one. | [2.4](#24-containers) |
| Which categories are nodes marked with: a layer, a criticality, an owner? | One set of tags, each with its meaning. | [2.9](#29-tags) |
| How are things named? | By the name they have in the source, whole; one language and one case across the diagrams. | [2.2](#22-nodes), [2.3](#23-relations) |
| Where does a node lead? | Every element with a page of its own links to it in `href`; by the project's convention, a cut corner — `corner` — marks a node that opens another diagram. | [2.2](#22-nodes) |
| Which things get a picture? | The few the stories turn on: one thing, one picture, on every diagram. | [5.4](#54-pictures) |
| How do the diagrams look? | A default style — moving dots on the lines, a lit face, a shadow — and the legend title. | [2.10](#210-style), [5.1](#51-the-project-folder) |

### 1.2 Draw a diagram

Each step names the section with the details.

**Start**

1. **Name the question** the diagram answers, and write out from the source the participants and the facts that answer it: who writes and who reads, which entity holds the key, which work waits for which. One question, one diagram: "how does a booking pass through the port" and "what runs where" are two diagrams.
2. **Take the recipe** whose question is yours — [Recipes](#6-recipes). It names the kind — `architecture`, `sequence` or `gantt` — and what goes on the diagram; a data model, a process, a hierarchy are recipes of the kind `architecture`. No recipe fits? Choose the kind by the question — [Kind](#21-kind).

**Write the spec by its kind**

| Step | `architecture` | `sequence` | `gantt` |
| ---- | -------------- | ---------- | ------- |
| 3. The boxes | [Nodes](#22-nodes): the things the answer needs, each of its agreed type. A dozen read at a glance; past twenty, split into an overview and a diagram per part. | Participants: two to six [nodes](#22-nodes), in the order of the row, the one who starts on the left. | Works and milestones: [nodes](#22-nodes) with their days and status — [Gantt chart](#213-gantt-chart). |
| 4. What links them | [Relations](#23-relations). Where the recipe has a main path, `"role": "main"` on its relations and a number at the start of each label: `"1. books a berth"`. | Steps: [relations](#23-relations) in the order of time; every answer that matters is a relation of its own, back to the caller. | None, as a rule: what a work waits for goes into its [hint](#223-hints). |
| 5. The shape | As the recipe says: a [flow](#26-flows) — a fixed order of nodes — for steps whose order must stand in space; a [grid](#27-grid) — rows and columns — for actors or stages; a tree of flows for a [hierarchy](#611-hierarchy). Without them the engine places the nodes itself. | [Blocks of steps](#241-blocks-of-steps) for a condition, a branch, a repeat, a failure. | Groups: [containers](#24-containers) of works; the [scale](#213-gantt-chart). |
| 6. What else | [Means of expression](#13-means-of-expression): one means per need, each one more thing to read. | The same, but what [2.1.2](#212-sequence) lists as not supported. | A [hint](#223-hints) on a work that needs one. |

**Finish**

7. **Draw:** `genetic draw <spec>`, and read what it prints — [Output and messages](#313-output-and-messages). An `ERROR:` writes no picture: fix it. Act on every `warning:` and `advice:`, or leave it where you know it does not apply. An agent takes the messages as the check and does not open the picture to polish it.
8. **Check the meaning** against the [checklist](#14-checklist): what the engine cannot check.
9. **Repeat 7 and 8** after every edit, in place — the same folder, the same name, so the layout is kept. Done when:
   - the exit code is 0;
   - every spec you meant has its result line `<spec> → <picture>` — a file without `nodes` is skipped and still gives 0, and after an `ERROR:` the old picture may still lie on disk;
   - every `warning:` and `advice:` is acted on or knowingly left;
   - the checklist holds.

### 1.3 Means of expression

What else the reader must see, and the means that shows it. The shape of the story — the main path, the flows, the grid — is steps 4 and 5 of [1.2](#12-draw-a-diagram).

| To show | Use | See |
| ------- | --- | --- |
| What belongs together | a container | [2.4](#24-containers) |
| One idea that goes to many or comes from many | a fan: one trunk that branches | [2.8](#28-fans) |
| What sort of thing a node is | its type: colour, icon, legend item | [2.5](#25-types) |
| What sort of link a line is: a call, an event, a reference, how many | a relation type: colour, line, heads | [2.3.1](#231-heads), [2.3.2](#232-er-relation-types) |
| Which product a thing is | `brand` — a logo; `technology` — a line of text | [2.2](#22-nodes) |
| What is not there yet | a dashed border and lines, through a type | [2.5](#25-types) |
| Many alike things; the weight of a part | the volume of a node, `style.volume`: `stack`; `thin`, `thick` | [2.2](#22-nodes) |
| What a node consists of | a table; children | [2.2.1](#221-tables), [2.2.2](#222-children) |
| A category the nodes fall into | tags: coloured plates | [2.9](#29-tags) |
| The thing the story turns on | a picture | [5.4](#54-pictures) |
| What travels along the lines | signals: words on moving dots | [2.3.4](#234-signals) |
| A fact that does not fit the picture | a hint: text under the pointer | [2.2.3](#223-hints) |
| Where to read on | `href`; a cut corner, `corner`, on a node that opens another diagram | [2.2](#22-nodes) |

Close choices:

| You want | Take | Not |
| -------- | ---- | --- |
| The reader to follow a story first | `"role": "main"` on its relations: they set the reading direction, left to right | a flow: it fixes places and takes freedom from the search |
| One flow to outweigh every other line | a [band](#233-bands): a wide arrow | `role`: it sets the direction, not the weight |
| The steps counted | a number at the start of each label, `"1. …"`; on a fan, one number in the fan's label | `role` alone: it numbers nothing |
| The order of steps to stand in space | a [flow](#26-flows) | numbers: they do not move the nodes |
| What a box consists of, as rows of text | a [table](#221-tables) | children: they are boxes with a look |
| Its parts, each with a type, a logo or a link | [children](#222-children) | separate nodes: they take room and lines |
| Parts with relations of their own | separate nodes in a [container](#24-containers) | children: a relation cannot end at a child |

### 1.4 Checklist

`draw` checks the form of a spec. The meaning is the author's — read the spec against these.

Every diagram:

- It answers its question: a reader who sees only the picture finds the answer — who takes part and what passes between them; for a hierarchy, who is under whom; for a roadmap, what is done when and what is late.
- Every node is one thing of the domain, of its agreed type, under its whole name.
- Signals, hints, tags and pictures stand where they tell something, not everywhere.
- Every element with a page of its own links to it.

By kind:

- **Architecture:** the direction of every arrow can be justified from the source, as the recipe reads it — the way the thing travels, from the entity referred to, from the parent; every relation whose meaning is not plain is labelled, or its [fan](#28-fans) is; where the recipe has a main path, it is one path, marked and numbered; every frame groups what belongs together, and a frame with a type depicts a thing of that type.
- **Sequence:** the participants stand in the order of their first call; every answer the story goes on from is a step of its own; a block stands only where the picture would be misread without it.
- **Gantt chart:** the days and the statuses are those of the source; a milestone marks a date that matters.

## 2. Spec

A spec is one JSON file. Only `nodes` is required.

- **Unknown fields** are ignored, so a caller may keep its own data in the spec. An unknown key is an error in three places: the top-level [`style`](#210-style), the `style` of a node and a [type](#25-types).
- **A field a kind does not take** is named in the section of the kind — [Kind](#21-kind).
- **Ids.** Nodes and containers share one set of ids; flows, fans and tags each have their own; rows, columns and areas of the grid share one. A relation needs an id only where a [block of steps](#241-blocks-of-steps) names it.

| Element                             | What it is                                         | What for                                                 |
| ----------------------------------- | -------------------------------------------------- | -------------------------------------------------------- |
| [`kind`](#21-kind)                  | `architecture` (default), `sequence` or `gantt`.   | Which diagram the elements make.                         |
| [`nodes`](#22-nodes)                | The boxes.                                         | Every thing the reader has to see.                       |
| [`relations`](#23-relations)        | Arrows between nodes.                              | Who calls, reads, writes or sends to whom.               |
| [`containers`](#24-containers)      | Frames around nodes; in a sequence also around steps. | What belongs together; in a sequence also a condition, a branch, a repeat. |
| [`types`](#25-types)                | Named sets of values the elements take: colours, icons, lines, logos, legend labels. | Every thing of one sort looks the same; one edit restyles them all. |
| [`flows`](#26-flows)                | A fixed order of nodes or containers.              | Scenarios and pipelines: where order is the point.       |
| [`grid`](#27-grid)                  | Rows and columns the nodes lie in.                 | A process across actors or through stages; a fixed template of parts. |
| [`fans`](#28-fans)                  | Relations with a shared end, drawn as one trunk.   | One idea that goes to many nodes or comes from many.     |
| [`tags`](#29-tags)                  | Categories the nodes are marked with, drawn as coloured plates. | One criterion across the nodes: a layer, a reliability class, a role. |
| [`style`](#210-style)               | What moves on the picture and how the nodes look.  | Signals on the lines, a lit face, a shadow.              |
| [`scale`, `today`](#213-gantt-chart) | The time scale and the today line.                | A Gantt chart only.                                      |

```json
{
  "nodes": [
    { "id": "web", "name": "Captain's console", "description": "cargo listings and booking", "technology": "React", "type": "frontend", "brand": "React" },
    { "id": "api", "name": "Dock control", "description": "validates bookings", "technology": "Go", "type": "backend", "brand": "Go" },
    { "id": "db", "name": "Freight ledger", "description": "bookings and manifests", "technology": "PostgreSQL", "type": "database", "brand": "PostgreSQL" }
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

### 2.1 Kind

`kind` says which diagram the elements make. Every kind is written with the same nodes, relations and containers; each draws them its own way.

| `kind`                      | The question it answers | How it is drawn |
| --------------------------- | ----------------------- | --------------- |
| [`architecture`](#211-architecture), the default | What does the system consist of, and how do its parts work together? | The search places the nodes and routes the lines; the picture keeps the layout. |
| [`sequence`](#212-sequence) | How does one exchange unfold in time? | Participants in a row, steps top to bottom. Drawn at once, without a search. |
| [`gantt`](#213-gantt-chart) | When is each work done, and what is late? | Bars on a time scale. Drawn at once, without a search. |

**Advice**

- **Choose by what the reader must see.** The structure — parts, groups, what is deployed where — and a story of a few steps across it: an architecture diagram with the main path numbered. One exchange step by step — its order, the answers, who waits for whom, the branches — or a story of more than seven or eight steps: a sequence. Works in time: a Gantt chart.
- **A story that jumps between its steps is not a sequence:** draw it as an architecture diagram with the main path numbered.

#### 2.1.1 Architecture

The default kind: what a system consists of and how its parts work together — services, stores, people, zones, a data model, a deployment — with a story of a few steps across it. The [example](#2-spec) of the spec is one.

| Element | In an architecture diagram |
| ------- | -------------------------- |
| [Nodes](#22-nodes) | Boxes the search places. |
| [Relations](#23-relations) | Lines routed around the boxes. The main ones set the reading direction, left to right. |
| [Containers](#24-containers) | Frames around nodes, one inside another. |
| [Flows](#26-flows), [grid](#27-grid), [fans](#28-fans) | An order of nodes, cells of a table, shared trunks of lines. A grid and fans exist in an architecture diagram alone. |

**Rules**

- The first `draw` searches for a layout, and the picture keeps it. The next `draw` starts from that layout: an edit that keeps the structure is drawn at once — [Command `draw`](#31-command-draw).
- Not supported: `start`, `end`, `progress` of a node; `activate`, `deactivate`; blocks of steps; `activations` of `style`; `scale`, `today`.

**Advice**

- **Mark the main story and number it;** leave a structure without flows: the search places it best.

#### 2.1.2 Sequence

One exchange in time: who calls whom, what comes back, in which order, under which condition.

```json
{
  "kind": "sequence",
  "nodes": [
    { "id": "console", "name": "Captain's console", "type": "frontend" },
    { "id": "dock", "name": "Dock control", "type": "backend" },
    { "id": "ledger", "name": "Freight ledger", "type": "database" }
  ],
  "relations": [
    { "from": "console", "to": "dock", "label": "books a berth" },
    { "from": "dock", "to": "ledger", "label": "reserves hold space" },
    { "from": "ledger", "to": "dock", "label": "booking number", "line": "dashed" },
    { "from": "dock", "to": "console", "label": "booking confirmed", "line": "dashed" }
  ]
}
```

| Element | In a sequence |
| ------- | ------------- |
| [Nodes](#22-nodes) | Participants: a row in the order of `nodes`, a lifeline down from each. |
| [Relations](#23-relations) | Steps: arrows between the lifelines, top to bottom in the order of `relations`. A relation from a node to itself is work inside it: a check, a calculation. |
| [Containers](#24-containers) | A frame around neighbours of the row, or a block of steps around a run of steps: a condition, a branch, a repeat. |
| Answers | An arrow back to a node whose call still waits is its answer. By custom the author draws it dashed: `"line": "dashed"`. |
| Activation bars | A narrow bar on a lifeline: the node is busy — it has been called and has not answered yet. A bar on a bar is a call that came while the node waited. |

**Rules**

- Drawn at once, without a search and without a layout.
- The order of `relations` is time. An answer is a relation of its own, from the callee back to the caller: nothing is answered for you.
- The activation bars are read from the order of the arrows: a call opens a bar on the callee, and its answer ends it. The fields `activate` and `deactivate` of a relation correct them — [Relations](#23-relations); `activations` of [`style`](#210-style) sets how they are drawn.
- Not supported: `children`, `start`, `end`, `progress`, `row`, `column`, `area` of a node; `role` and `band` of a relation — a band is drawn as a line; `fans`, `flows`, `grid`; `scale`, `today`.
- A container around nodes frames neighbours of the row; a container around steps is a [block of steps](#241-blocks-of-steps).

**Advice**

- **An answer as a step, or as a `reply`.** A relation back to the caller is a step: an arrow on the picture, and the end of the callee's bar.

  *The field `relations` of the spec:*
  ```json
  "relations": [
    { "from": "orders", "to": "ledger", "label": "reserves hold space" },
    { "from": "ledger", "to": "orders", "label": "booking number", "line": "dashed" }
  ]
  ```
  A `reply` on the call is a word on dots that drift back while the animation is on: no arrow, no step, and the bar of the callee ends with its last arrow.

  *The field `relations` of the spec:*
  ```json
  "relations": [
    { "from": "orders", "to": "ledger", "label": "reserves hold space", "reply": "booking number" }
  ]
  ```
  A step for an answer the story goes on from; a `reply` for an answer worth seeing but not worth a step.
- **Write it by the recipe** [Exchange step by step](#63-exchange-step-by-step): the participants, the steps, the answers, the blocks, the marks.

#### 2.1.3 Gantt chart

Works on a time scale: what is done when, and its status.

```json
{
  "kind": "gantt",
  "scale": [{ "start": "2026-01-01", "end": "2026-12-31", "unit": "months" }],
  "nodes": [
    { "id": "survey", "name": "Hull survey of the outer docks", "start": "2026-01-12", "end": "2026-02-27", "type": "done" },
    { "id": "drive", "name": "Overhaul of the jump drives", "start": "2026-03-02", "end": "2026-04-30", "type": "on-track", "progress": 40 },
    { "id": "ready", "name": "Fleet ready for the season", "start": "2026-08-03" }
  ],
  "containers": [{ "id": "ships", "label": "Freighters", "contains": ["survey", "drive", "ready"] }]
}
```

| Field   | Required | Meaning |
| ------- | -------- | ------- |
| `scale` | no       | A list of segments back to back, each with `start`, `end` and `unit` — `years`, `halves`, `quarters`, `months`, `weeks`, `days` or `hours`. A segment starts at the start of a period of its unit and ends at the end of one; the next segment starts right after it. Every period has one width, so a coarser segment compresses time. Without `scale` the engine takes the days of the nodes, from the earliest to the latest, in the unit that gives about ten periods. |
| `today` | no       | A day `YYYY-MM-DD` or a time `YYYY-MM-DDTHH:MM` for the red today line: the line stays there. Without it the line stands on the day of drawing, and a picture that runs its scripts moves it to the reader's day. Wherever it stands, the line never shows through a text: it runs under the bars and milestones, and a label of a period, or one beside a bar or a milestone, stands on a plate over it. |

| Element | In a Gantt chart |
| ------- | ---------------- |
| [Nodes](#22-nodes) | Works: a bar from `start` to `end`. A node without `end` is a milestone, a diamond on `start`. Its type is its status: `done` (green), `planned` (grey, the default), `on-track` (blue), `off-track` (red), or a type of the project made of one of them; any other type is an error. `progress` deepens the part done. A picture stands before the label. |
| [Containers](#24-containers) | Groups: strips across the chart with their labels on the left; a group may hold groups, two levels deep. A group that holds no groups may have a `description` and a `picture`, as a node. |
| [Relations](#23-relations) | Dependencies: an arrow from the end of one work to the start of the next. |
| [Flows](#26-flows) | Of the kind `auto` alone: each work goes after the one before it, in its row, else in the row right under it. |
| [Style](#210-style) | `face` and `shadow`. |

A scale that is fine near today and coarse further on — the months of this year, the next half-year by quarters, then a half-year:

*The field `scale` of the spec:*

```json
"scale": [
  { "start": "2026-01-01", "end": "2026-12-31", "unit": "months" },
  { "start": "2027-01-01", "end": "2027-06-30", "unit": "quarters" },
  { "start": "2027-07-01", "end": "2027-12-31", "unit": "halves" }
]
```

The periods are named by their unit: a year `2027`, a half `H2.27`, a quarter `Q1.27`, a month `01.26`, an ISO week `W14.26`, a day `30.03`, an hour `09:00`.

**Rules**

- A label stands inside its bar, up to three lines, or beside the bar when it does not fit; a label that fits nowhere is cut with `…`, with a warning to shorten it.
- Every bar is as high as the tallest label inside a bar: one long name makes every bar taller. A chart taller than an A4 landscape page gets bars of fewer lines, down to one.
- The works of a group share rows: each goes into the first row where its days and its label find room. You do not choose rows; a flow keeps a work right after the one before it.
- A work that runs past the scale is drawn cut at its edge; a node wholly outside the scale is not drawn, with a warning. A dependency whose second work starts before the first ends is drawn with a warning.
- The chart has a fixed width, made for a full screen and an A4 landscape page. A scale whose periods are too narrow for their labels is an error: take a coarser unit or a shorter scale.
- `draw` prints `hint: …` for a planned work whose days are over by today: its status may need an update.

- Not supported: `technology`, `brand`, `table`, `children`, `tags`, `corner`, `style` of a node; `label`, `technology`, `role`, `href`, `signal`, `reply`, `activate`, `deactivate`, heads and bands of a relation; blocks of steps; `fans`, `grid`, flows of a kind other than `auto`; `tags`; `animation`, `activations` of `style`.

**Advice**

- **Name a work by what is done,** up to about 45 characters — "Overhaul of the jump drives" — not by a period or a goal: "Q2 works", "Better drives".
- **A work longer than two periods of the scale is too coarse to follow:** split it into works, or take a coarser unit for that part of the scale.
- **Better without relations.** Arrows between bars cross the chart and promise waits the plan seldom keeps; what a work waits for goes into its hint.

### 2.2 Nodes

A node is one box: a service, a store, an interface, a person, an entity. In a sequence it is a participant of the exchange, in a Gantt chart a work or a milestone.

*An item of `nodes`:*

```json
{ "id": "api", "name": "Dock control", "description": "validates bookings and hands long work to the loader droids",
  "type": "backend", "brand": "Go", "technology": "Go", "href": "dock-control.svg", "corner": "auto",
  "hint": "Holds the list of <b>revoked licences</b>.\n\nA refused booking comes back with the reason." }
```

| Field         | Required | Meaning |
| ------------- | -------- | ------- |
| `id`          | yes      | Any string, unique among nodes and containers. Relations, containers and flows refer to it. |
| `name`        | yes, own or from a type | A string: what the thing is called, two or three words — "Dock control", "Freight ledger". |
| `description` | no       | What it does on this diagram: one phrase without a full stop — "validates bookings and hands long work to the loader droids". |
| `type`        | no       | What kind of thing it is: a [type](#25-types), or a list of types. Gives the colour, the small icon, the legend item and any other value the type sets. `backend` by default; in a Gantt chart the status, `planned` by default. |
| `technology`  | no       | What it is built with: "Go", "React, Next.js", "PostgreSQL". Drawn as the bottom line, in square brackets. Usually from a type. |
| `brand`       | no       | Which known product it is — "PostgreSQL 16", "Kafka", or the name of a logo file: the engine finds its logo — [Brands](#52-brands). Usually from a type. |
| `picture`     | no       | A large drawing beside the text, for a node the story turns on: the name of a file `pictures/<name>.svg` — [Pictures](#54-pictures). It shows instead of the icon of the type. |
| `table`       | no       | What the box consists of: rows of short texts under the name — [Tables](#221-tables). |
| `children`    | no       | What the box consists of: framed parts one under another under the name — [Children](#222-children). A node has a table or children, not both. |
| `tags`        | no       | Ids of [tags](#29-tags): coloured plates at the bottom of the node. |
| `href`        | no       | Makes the node a link to the page that describes its thing. The address is inserted as is. |
| `corner`      | no       | A cut lower right corner of the box: `auto` — filled with the colour of the border, `empty` — with the colour of the canvas, or a colour `#rgb` / `#rrggbb`. None by default. The engine gives it no meaning. |
| `hint`        | no       | A few explaining paragraphs shown when the pointer rests on the node — [Hints](#223-hints). |
| `line`        | no       | The border: `solid` (default), `dashed` or `dotted`. By custom a dashed node is planned; the engine draws a dashed or dotted node without the lit face and the shadow. Usually from a type. |
| `shape`       | no       | The outline of the box: a shape of the catalogue — `cylinder`, `document`, `diamond` … — or an outline of one's own — [Shapes](#224-shapes). `box`, the rounded rectangle, by default. Usually from a type. |
| `padding`     | no       | The room the shape keeps between the box and the content, pixels: one number, or four — top, right, bottom, left. The shape's own by default — [Shapes](#224-shapes). |
| `text`        | no       | Where the texts stand: `inside` (default), `beside` — a small figure with its name at its upper right —, or `none` — [Shapes](#224-shapes). |
| `style`       | no       | The volume of the node — not the top-level [`style`](#210-style): `{"volume": "thin"}`. `flat` (default): the box alone; `thin` or `thick`: a tile with shaded sides; `stack`: two more cards of the box behind it, down and to the right. |
| `row`, `column`, `area` | no | The cell or the area of the [grid](#27-grid) the node lies in: the ids of a row and a column, or of an area. |
| `start`       | in a Gantt chart | The first day of a work, `YYYY-MM-DD`, or its first moment, `YYYY-MM-DDTHH:MM`; the day of a milestone — [Gantt chart](#213-gantt-chart). |
| `end`         | no       | A Gantt chart only: the last day or moment of a work. Without it the node is a milestone. |
| `progress`    | no       | A Gantt chart only: the part of a work done, a percent from 0 to 100. |
| `light`, `dark`, `icon`, `legend`, `order`, `css` | no | The look a [type](#25-types) gives, set on this node alone. |

**Rules**

- An unknown `type` is an error. A `brand` without a logo is not: the node is drawn without one, with an advice. A `picture` without a usable file is an error. An unknown key or value of `style` is an error.
- All nodes of a diagram have one width, the smallest that fits every name and description: one long text widens every node.
- A long name is drawn smaller, and a still longer one takes two lines. A description has up to three lines, about 150 characters. What does not fit is cut with `…`, and the command prints a warning that names the node.
- A table, children and tags are drawn under the name and the description, the tags at the bottom. They make a node taller: a tall node takes the room of several plain ones, and lines go around it.

**Advice**

- **The whole name, never cut.** "Freight ledger", not "Frt ldgr": the engine shrinks a long name and wraps it. No sentences, technologies or versions in the name.
- **A node in a frame does not repeat the frame's title:** "Berth planner" inside "Dock control", not "Dock control berth planner".
- **The description says what the node does on this diagram** — "validates bookings", not "a backend service" or "Go microservice": its kind is the type, its product the brand and the technology. `draw` advises on a description that only repeats the name or the technology.
- **Write all nodes in one manner:** all with descriptions or none, one language, one case. Descriptions suit an overview; a scenario or a sequence of many steps often reads better with names alone.
- **Give every node a `type`:** the reader tells a store from a service by its colour before reading a word — [Standard types](#251-standard-types).
- **A product of many diagrams through a type:** `postgres` made of `database`, with its brand and technology — [Types](#25-types). A wrong logo is worse than none.
- **A planned element is dashed through a type,** `["backend", "proposed"]`, and so are its relations. Keep the dashes on nodes for that one meaning; another meaning — legacy, optional — takes `dotted`, named in the legend by its type. Elsewhere dashes mean other things by custom: an answer in a sequence; a frame, dashed by default.
- **Many alike things under one plural name** — "Loader droids", "Port beacons" — get `"style": {"volume": "stack"}`.
- **Give a picture to the few nodes the story turns on** — the ship, the gate, the ledger.
- **Link every node that has a page of its own,** and keep one meaning of the cut corner across a project. A good one: `auto` — the link opens another diagram, the reader steps down into it; `empty` — the link opens a text page.
- **Keep ids short and stable:** the layout is carried onto an edited spec by ids.

#### 2.2.1 Tables

A table is rows of short texts under the name of a node. It shows what the box consists of: the attributes of an entity on a data model, the services of a server on a deployment diagram.

*An item of `nodes`:*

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
- **Bold:** `<b>` and `</b>` around a cell or a part of it — `"<b>id</b>"`. A tag without its pair is an error; any other text in angle brackets is drawn as written.
- **Height.** Every row is drawn: a long table makes a tall node.
- **Width.** In a diagram with a table the nodes may grow wider, to about 66 characters in a row. The cells of a wider table are cut with `…`, and the command prints a warning that names the node.
- Relations end at the node as a whole, never at a row.

**Advice**

- **A table earns its place where the content of the box is the subject:** a [data model](#66-data-model), a [deployment](#67-deployment). On an overview a table in every node hides the lines; in a sequence a table pushes every step down.
- **Keep a table short:** the keys, the references and the two or three fields that explain the entity. Leave the rest to the schema.
- **Make the key bold, not half the table;** put a key mark — `PK`, `FK`, `UQ` — into a short third column.
- **Write all tables of a diagram in one manner:** the same columns in the same order, short type names — `timestamp`, not `timestamp with time zone`. One wide cell widens every node.

#### 2.2.2 Children

Children are the parts of a node, each a small framed box across the node: its key entities, services, components or layers. They say what the box consists of; the detail belongs to another diagram the node or a child links to.

*An item of `nodes`:*

```json
{ "id": "dock", "name": "Dock control", "description": "validates bookings", "type": "backend",
  "href": "dock-control.svg", "corner": "auto",
  "children": [
    { "name": "Berth planner", "description": "slots by hull class", "type": "backend" },
    { "name": "Customs gate", "href": "customs.svg", "corner": "auto" },
    { "name": "Ledger client", "brand": "PostgreSQL" }
  ] }
```

| Field         | Required | Meaning |
| ------------- | -------- | ------- |
| `name`        | yes      | What the part is called: one line. |
| `description` | no       | A second, quieter line: one short phrase. |
| `type`        | no       | A [type](#25-types): the border, the small icon and the hue of the fill; the type joins the legend. Without it the child takes the border and the hue of its node. |
| `brand`       | no       | A logo, one text line high, at the right of the frame, found as for a node. |
| `line`, `href`, `corner`, `hint` | no | As of a node — [Nodes](#22-nodes), [Hints](#223-hints). A click on a linked child opens the child's address; elsewhere, the node's. A child without a hint shows the hint of its node. |
| `light`, `dark`, `icon`, `legend`, `order`, `css` | no | The look a [type](#25-types) gives, set on this child alone. |

**Rules**

- The children stand one under another in the order of the spec, under the name and the description of the node.
- A name and a description never wrap and never shrink: one that does not fit the widest node is an error that names the node and the child. A child with an empty name is an error, and so is a node with both `table` and `children`.
- A child has no `technology`, `picture`, `table`, `children`, `tags` or `style`: written on the child, they are not drawn, with a warning; from a type, they are left without a word.
- A child is not a node of the layout: a relation, a container, a fan or a flow that names it is an error.
- Children are drawn in an architecture diagram only. A sequence and a Gantt chart leave them out, with a warning.

**Advice**

- **List what the node consists of** — the entities of a store, the services of a system, its components or layers: three to six, the ones the story names.
- **A name and at most a short description:** leave the rest to the diagram of the node.
- **Link a child to its own diagram** and mark it with the corner, as a node.
- **Give a child a type only where it tells something** — a store inside a service, a gate of the security type. Children without a type read as parts of their node.

#### 2.2.3 Hints

A hint is a few explaining paragraphs shown when the pointer rests on an element: the fact that does not fit the picture — why a call is made, what happens on failure, what a node keeps, why a work is late. Every element takes one in its `hint` field: a node, a child, a relation, a container, a row, a column or an area of the grid, a tag.

*An item of `relations`:*

```json
{ "from": "web", "to": "gate", "label": "requests a berth",
  "hint": "<code>POST /berths</code> — the console waits for the answer.\n\nA refused booking comes back with the <b>reason</b>." }
```

**Rules**

- **Plain text** is paragraphs: an empty line — `\n\n` — starts the next.
- **HTML** may use `p`, `div`, `span`, `br`, `h1`–`h6`, `ul`, `ol`, `li`, `dl`, `dt`, `dd` (a list of keys and values), `table`, `tr`, `th`, `td`, `b`, `strong`, `i`, `em`, `code`, `pre`, `small`, `mark`, `blockquote`, `hr`, `img`, `a`, with `class` and `style`; `var(--<type>-fill)` and `var(--<type>-stroke)` give the colours of a type in both themes. A bare `<` before a letter starts a tag: write it `&lt;`.
- **Forbidden** is what runs code or reaches out of the hint, an error that names the element: `script`, `style`, `link`, `meta`, `base`, `iframe`, `frame`, `frameset`, `object`, `embed`, `applet`, `portal`, `fencedframe`, `set`, `animate`, an attribute `on…` or `srcdoc`, an address `javascript:` or `vbscript:`. So is an empty hint.
- **Where it opens.** On the element under a resting pointer, until the pointer leaves; the innermost element with a hint wins. A link in a hint shows but cannot be clicked. The label of a relation with a hint is underlined by a dotted line; nothing else carries a sign.
- A hint needs the scripts of the picture: it opens in [Object](#41-object) and [Inline](#42-inline), not in [Image](#43-image); in draw.io it is the tooltip of the shape. A page may restyle it — [The look of the hints](#46-the-look-of-the-hints).
- A hint takes no room: a changed hint is drawn at once.

**Advice**

- **A hint holds the fact a reader would ask for next,** never a retelling of the name or the label: of a call the method, what goes and what comes back; of an event the topic and its fields; of a store the tables; of a node its owner, its limit, its rule; of a work why it is late.
- **Mark exact names** with `<code>` and the word that matters with `<b>`.
- **Two or three short paragraphs,** 150 to 350 characters: a short hint fits a picture shown small too.
- **Give hints only to the elements that need them.**

#### 2.2.4 Shapes

A shape marks the kind of a thing by its usual outline: a database as a barrel, a queue as a lying cylinder, a document with its corner folded, a person in the manner of C4, a BPMN gateway as a small diamond. The shape lives inside the box: the node keeps its place among the slots, and the lines are drawn on until they meet the outline.

*An item of `nodes`, and a type of `genetic.toml` or of the spec's `types`:*

```json
{ "id": "registry", "name": "Parcel registry", "type": "database", "shape": "cylinder" }
```

```toml
[types.ledger]
type = "database"
shape = "cylinder"
```

| Shape | Outline | Ports | Text |
| ----- | ------- | ----- | ---- |
| `box` | The rounded rectangle of every node. The default. | all | inside |
| `cylinder` | A standing barrel with a cap: a database. | all | inside |
| `tube` | A lying cylinder, its caps left and right: a queue. | all | inside |
| `document` | A sheet with its top right corner folded. | all | inside |
| `folder` | A folder with a tab at its top left; also a UML package. | all | inside |
| `window` | An application window: a title bar with three dots. | all | inside |
| `cube` | A 3D box, its top and right faces showing the depth: an ArchiMate node or device. | all | inside |
| `component` | A UML component: two small tabs on its left side. | all | inside |
| `pill` | A rectangle with round ends: a process step, a BPMN task. | all | inside |
| `hexagon` | A hexagon. | all | inside |
| `cloud` | A cloud. | middle | inside |
| `person` | A head over a body with round shoulders: a C4 person. | all | inside |
| `diamond` | A small diamond: a BPMN gateway. | middle | beside |
| `circle` | A small circle: a BPMN event. | middle | beside |

**What the reader sees**

- The outline is filled and stroked in the colours of the type and dashed by its `line`; the rim of a cap, the bar of a window and the fold of a sheet are drawn in its border colour.
- The content — the name, the description, a picture, a brand, a table, children, tags — stands in the box less the padding: under the cap of a barrel, under the tab of a folder, under the bar of a window. No text stands in the tab or in the bar.
- A shape other than `box` shows no icon of its type: the outline already tells what the thing is. An icon an author names — `icon` in a type of `genetic.toml` or of the spec's `types`, or on the node itself — shows at the top left of the content, as on a box. The legend keeps the icons of the types either way.
- Every line ends where it meets the outline: the head of an arrow into a barrel touches its cap.
- A shape with **middle** ports takes its lines at the middle of each side alone: they meet the vertices of a diamond, the top, the bottom and the sides of a circle and a cloud.
- A **figure** — `text` `beside`, the default of `diamond` and `circle` — is a small outline in the middle of its slot, its name at its upper right in up to two short lines, above the line through its middle: no line into its sides runs through the name. With `none` it shows no text; its name shows under the pointer. A figure shows its name alone.
- The shadow, the lit face, the glow under the pointer and the cards of a `stack` follow the outline. The `thin` and `thick` volumes and the cut corner follow the rounded rectangle alone: on another shape they are left out, with a warning.
- The legend shows the outline of a shaped type in small.
- A container takes a shape too — [Containers](#24-containers).

**An outline of one's own**

`shape` may hold an outline as an SVG fragment, with its padding, its ports and its text:

```toml
[types.manual]
legend = "Manual step"
shape = { outline = '<path d="M0 0 H{w} L{w-14} {h} H14 Z"/>', padding = [0, 14, 0, 14] }
```

- The outline is drawn in a box whose top left corner is `0 0`. A number may be an expression in braces of the box's width `w` and height `h`: numbers, `w`, `h`, `+`, `-`, `*`, `/` and parentheses — `{w}`, `{h/2}`, `{w-14}`. A plain number is a fixed detail and keeps its size on every box.
- The elements are `path`, `rect`, `circle`, `ellipse`, `polygon`, `polyline` and `line`, with their geometric attributes. A part without a class is the body: filled, stroked and what the lines are drawn on to. `class="line"` is stroked only; `class="mark"` is filled with the border colour.
- `ports`: `all` (default) or `middle`; `text`: as on a node.
- Each body part is stroked whole: two body parts that overlap show the edge of one through the other. Draw a silhouette — a head on a body, tabs on a side — as one path around them all, and a detail inside it as a `line`.

**Rules**

- An unknown shape, a field of the table that is not `outline`, `padding`, `ports` or `text`, an element or an attribute beyond the list, an expression beyond its grammar and an outline without a body are errors that name the type or the node. So is an outline that reaches out of its box, and a padding that leaves the texts no room in the common width.
- A padding that makes the content taller than a slot gives the node more rows, as a table does; the catalogue's paddings keep a node of a name and a line of description in one slot.
- A change of shape that keeps every node's slots is drawn at once, without a search, as a change of colour is.
- A shape on a child, a tag, a relation, a fan, a flow, a band of the grid, a block of a sequence or a work of a Gantt chart is left out: written on the element, with a warning; from a type, without a word.

**Advice**

- **Give the shape through a type,** as the colour: `[types.ledger]` with `type = "database"` and `shape = "cylinder"`. The standard types of the notations carry their shapes — [Standard types](#251-standard-types).
- **Keep one shape for one kind of thing** across the diagrams of a project, a sequence among them.
- **A figure takes a question or a short name:** "Fragile?", "Parcel handed in".

### 2.3 Relations

A relation is an arrow from one node to another. In a sequence it is one step of the exchange, in a Gantt chart a dependency.

*An item of `relations`:*

```json
{ "from": "web", "to": "api", "label": "1. books a berth", "technology": "HTTPS", "role": "main",
  "signal": "booking", "reply": "receipt", "hint": "<code>POST /bookings</code>; a refused booking comes back with the reason." }
```

| Field        | Required | Meaning |
| ------------ | -------- | ------- |
| `from`, `to` | yes      | Node ids. The arrow points at `to`. |
| `id`         | no       | Any string, unique among relations. Needed when a block of steps names the relation — [Containers](#24-containers). |
| `label`      | no       | What happens: for a call a verb phrase read from `from` — "books a berth"; for a flow of data the data — "bookings". A label that starts with a number and a dot — `1.` — gets the number on a small plate. |
| `technology` | no       | How: the protocol or the transport — "HTTPS", "SQL", "Kafka". Drawn under the label, in square brackets. |
| `role`       | no       | `"main"` — the relation is on the main path of the story: main relations set the reading direction, left to right. |
| `type`       | no       | The type, or a list of types, whose look the line takes — [Types](#25-types). By default the look of the line of the types of the `from` node. |
| `line`       | no       | `solid`, `dashed` or `dotted`; by default the line of its type, else `solid`. By custom dashed is planned; in a sequence, an answer. |
| `fan`        | no       | The [fan](#28-fans) the relation belongs to. |
| `href`, `hint` | no     | The line and its label become a link; a [hint](#223-hints) shows on the line and its label. |
| `signal`     | no       | The thing that travels along the relation, shown on the moving dots: a word, or a list of up to six — [Signals](#234-signals). |
| `reply`      | no       | The thing that comes back along the same line, on dots that drift back; `""` gives the dots without a word — [Signals](#234-signals). |
| `activate`   | no       | A sequence only. `true`: this arrow is a call — it opens a bar on `to`, even where it would read as an answer, an arrow back to a node whose call still waits. `false`: it opens no bar on `to`. |
| `deactivate` | no       | A sequence only. `true`: the bar of `from` ends at this arrow. `false`: this arrow — an answer back to `to`, which called — does not answer: `to` goes on waiting, its bar open. |
| `color`, `color_dark` | no | The colour of the line and its heads: a name, `#rgb`, `#rrggbb` or `rgb(…)`; `color_dark` for the dark theme, `color` by default. Usually from a type. |
| `width`      | no       | The width of the line in pixels, 1.5 by default. Usually from a type. |
| `start`, `end` | no     | The heads at `from` and at `to` — [Heads](#231-heads), not the days of a Gantt work. Usually from a type. |
| `band`       | no       | A wide arrow instead of a line, this many pixels wide — [Bands](#233-bands). Usually from a type. |
| `legend`, `order`, `css` | no | The look a [type](#25-types) gives, set on this relation alone. |

**Rules**

- Both ends are existing nodes. A relation from a node to itself is drawn in a sequence only; elsewhere it is an error.
- A label wraps by words. In a sequence a single word wider than its arrow is not broken, and the command prints a warning that names the relation.
- On a crowded architecture diagram a label may find no clear place. It is still drawn beside its own line, with lines of other relations beside it or under it, and the command prints `no clear room for label`; the search avoids such places when it can. A label is not drawn, with `no room for label`, only when no piece of its line has room for it at all: give the diagram room, or fewer relations at those nodes.
- Every corner of every line in a picture has one radius; a band's corners have the radius of its width. A short jog turns as an S of two such curves.
- Where two lines cross, one passes under the other: a secondary line under a main one, else the horizontal one. The line under stays whole almost up to the line over it and fades sharply to a faint trace within a pixel or two of it, then comes back the same way, so it reads as passing under; it never fades within a few pixels of its head — the other line passes under instead. A line always passes over a band.
- On an architecture diagram the lines at one side of a node stand evenly along it, in the order of where they go, so none crosses another as they leave; the ends of two relations never touch, and a line that bends more than the plain way between its nodes takes that way where it is free.
- A label stands beside its own line, in the middle of the free stretch it lies along — between two nodes, two frame borders, or a node and a border —, on whichever side of the line is clear. Wherever its line has such a place, it reads as its own: no other relation's line runs nearer it or along more of it, and beside a stretch its line shares with another relation it stands mostly by the part its own line runs alone.
- Two labels never cover each other, and a label keeps off the borders of frames. A labelled line that would leave or enter a node on one track with another relation's line, with no stretch of its own long enough for its label, takes a port of its own where one is free: beside the shared track its label would read as the other relation's.
- An activation mark that changes no bar gets an advice.

**Advice**

- **The main path is one path,** not every relation: how to mark and number it — [Close choices](#13-means-of-expression).
- **Label every relation whose meaning is not plain:** a line without a label says only "these two are connected". A hierarchy, where every line means "consists of", goes without; so do the dependencies of a Gantt chart, which draw none.
- **A call is named by its action, a flow of data by the data.** A call: "books a berth", "stores the booking". A message, a file, a feed: "bookings", "price list", "nightly manifest". A noun on a call arrow reads as data going that way.
- **Keep labels short:** two to six words. Long labels push the nodes apart and the steps of a sequence down. The protocol and the port go to `technology` — "HTTPS :443" —, not into the label.
- **Point the arrow the way the thing travels.** A call points from the caller to the callee; data points the way the data moves. A read can be told either way — choose by what the story is about:
  - the call: `report → db`, "requests the bookings";
  - the data: `db → report`, "bookings".
  A label names an action only on a call; on data it names the data.
- **Two nodes that talk both ways,** in an architecture diagram, get two relations only if both matter. Otherwise the answer is a `reply` on the call.

#### 2.3.1 Heads

The heads are the ends of a relation's line: `start` at `from`, `end` at `to`, set on the relation or, better, on its type. They come from the catalogue of the engine.

*The field `types` of the spec:*

```json
"types": {
  "event": { "legend": "Event", "line": "dashed", "end": "half" },
  "owns":  { "legend": "Owns", "start": "diamond", "end": "none" }
}
```

| Family | Heads | Empty variant |
| ------ | ----- | ------------- |
| none   | `none` | |
| arrows | `classic` (the arrow of every relation), `classic-thin`, `open`, `open-thin`, `block`, `block-thin`, `half` (an asynchronous message), `open-half`, `double-block` | `classic`, `classic-thin`, `block`, `block-thin`, `half`, `double-block` |
| shapes | `oval`, `circle`, `diamond`, `diamond-thin`, `box`, `half-circle` (a socket), `circle-plus` | `oval`, `circle`, `diamond`, `diamond-thin`, `box` |
| strokes | `dash`, `cross`, `base-dash` | |
| ER, crow's foot | `er-one`, `er-mandatory-one`, `er-many`, `er-one-many`, `er-zero-one`, `er-zero-many` | |

**Rules**

- A head with an inside — a filled arrow or a shape — also has an empty variant, `<name>-empty`: its outline, nothing inside. The default heads are `none` at `from` and `classic` at `to`.
- A spec does not draw a head of its own: a head missing from the catalogue is an error.

**Advice**

- **A head says what the line is,** and the legend names it once: an open half arrow for an event, a diamond for ownership.

#### 2.3.2 ER relation types

`node.types.toml` has a relation type for every pair of cardinalities of crow's foot notation, for a data model. The name reads `er-<from>-<to>`: the cardinality at the `from` entity, then at the `to` entity. `1` — exactly one, `01` — zero or one, `1n` — one or more, `0n` — zero or more, "many" in the legend. The types run from the "one" side: a relation many to one swaps its `from` and its `to`. "A captain commands many ships, a ship has one captain" is `captain → ship`, `er-1-0n` — never `ship → captain` with an `er-0n-1`, which does not exist.

*The field `relations` of the spec:*

```json
"relations": [
  { "from": "booking", "to": "cargo", "label": "holds", "type": "er-1-0n" },
  { "from": "booking", "to": "payment", "label": "is paid by", "type": "er-1-01" }
]
```

| Type | Legend | `start` | `end` |
| ---- | ------ | ------- | ----- |
| `er-1-1`   | One to one                  | `er-mandatory-one` | `er-mandatory-one` |
| `er-1-01`  | One to zero or one          | `er-mandatory-one` | `er-zero-one` |
| `er-1-1n`  | One to one or more          | `er-mandatory-one` | `er-one-many` |
| `er-1-0n`  | One to many                 | `er-mandatory-one` | `er-zero-many` |
| `er-01-01` | Zero or one to zero or one  | `er-zero-one` | `er-zero-one` |
| `er-01-1n` | Zero or one to one or more  | `er-zero-one` | `er-one-many` |
| `er-01-0n` | Zero or one to many         | `er-zero-one` | `er-zero-many` |
| `er-1n-1n` | One or more to one or more  | `er-one-many` | `er-one-many` |
| `er-1n-0n` | One or more to many         | `er-one-many` | `er-zero-many` |
| `er-0n-0n` | Many to many                | `er-zero-many` | `er-zero-many` |

**Rules**

- Their lines keep the colour, the width and the line of every relation; a spec changes a field of one in `types`, as of any type.
- Exactly one is two bars, `er-mandatory-one`. The single bar, `er-one`, and the bare crow's foot, `er-many`, say one and many without saying whether the relation is optional; no standard type takes them.
- They join the legend after the types of the nodes, in the order of the table, each with a sample of its line.

**Advice**

- **Cardinality goes into the type, not into `technology`.** `"technology": "1:N"` is one more line of text on every label; the `er-*` type draws it as heads at the ends and names it once in the legend.

#### 2.3.3 Bands

A band is a wide arrow instead of a line, set by `band` on a relation or its type. It says "this is the main flow" louder than any line: the stages of a process, the way of the goods.

*The field `types` of the spec:*

```json
"types": {
  "cargo-way": { "legend": "Way of the cargo", "band": 14 },
  "detour": { "legend": "Detour", "band": 12, "light": { "fill": "#dbeafe", "stroke": "#2563eb" }, "dark": { "fill": "#1e3a5f", "stroke": "#60a5fa" } }
}
```

**Rules**

- `band` is the width of the band in pixels, its outline aside.
- The fill and the outline are the fill and the border of the nodes of the type, `light` and `dark`, in each theme: a band out of a node of the type is coloured as the node. A `color` of the type wins over the border.
- `end` is the head at the target: `block` by default, `none` — the band ends flush. A band has no head at its start.
- A band needs room: the search moves the nodes apart for it, so a wide band spreads a crowded diagram.
- A band at least as wide as its text is high carries its label inside; a narrower one has it beside. The label stands in the middle of its free room along the band, as a label of a line does.
- Nothing is drawn on a band: a line that shares a port with a band runs beside it, and a label stays off its outline. Should the engine fail at it, the command prints a note that names the line or label and the band.
- Bands of one type that leave one point of a node, or enter one, join into one shape — in a fan or not; the pointer on a band of it, or on a node of it, lights that band whole.
- Bands of one type that go on through a node — one in, the next out of the opposite side — read as one axis: the engine keeps them straight and on one level where it can, moving their ports along the sides of the nodes they pass; the other lines of those sides stand about them. Where no level is free on every side the chain passes, it steps there.
- A sequence draws a band as a line, with a warning.

**Advice**

- **Keep bands for the main flow:** a few relations as bands and the rest as lines read at once; a picture of bands only reads as none.

#### 2.3.4 Signals

With `"animation": "on"` in [`style`](#210-style) dots drift along every line; `signal` and `reply` put words on them. The action is the label, the thing that travels is the signal.

*The field `relations` of the spec:*

```json
"relations": [
  { "from": "api", "to": "bus", "label": "announces the booking", "signal": "booking" },
  { "from": "tower", "to": "ship", "label": "clears the launch", "signal": "launch!", "reply": "manifest" }
]
```

**Rules**

- The words are shown only with `"animation": "on"`; without it `draw` advises.
- A word is one line of at most 24 characters; a list holds up to six of them, for a line that carries different things at different times.
- In a sequence the dots walk the steps in order.

**Advice**

- **A word for a thing, not an action:** "booking", "receipt", "price list" — not "sends the booking".
- **A command or an event as a short spoken line** — "launch!", "cargo in!" —, not its technical name `LaunchClearanceGranted`, which goes to the hint.
- **`reply` only for an answer with content:** "receipt", "prices". An acknowledgement gets no word; a write to a store or a topic carries only `signal`.
- **No generic words** — "request", "data", "ok", "response": they tell nothing the dot does not.
- **Name the things that tell the story** and leave the other relations with plain dots: a word on every line is noise. `draw` advises on one word repeated on every relation of a fan.

### 2.4 Containers

A container is a frame with a title. Around nodes it shows what belongs together: one system, one team, one network zone, one layer. In a sequence a container around steps is a [block of steps](#241-blocks-of-steps); in a Gantt chart a container is a group of works.

*The field `containers` of the spec:*

```json
"containers": [
  { "id": "port", "label": "Starport", "contains": ["dock", "archives"] },
  { "id": "archives", "label": "Archives", "type": "database", "contains": ["ledger", "cache"] }
]
```

| Field      | Required | Meaning |
| ---------- | -------- | ------- |
| `id`       | yes      | Any string, unique among containers and nodes: `contains` and flows name either by its id. |
| `contains` | yes      | What lies directly inside: ids of nodes and containers; in a [block of steps](#241-blocks-of-steps), ids of relations and blocks. |
| `label`    | no       | The title of the frame: the name of the group. |
| `type`     | no       | A [type](#25-types): the group *is* a thing of that type, and the frame takes its colour, icon and line. Without it the frame is neutral: a plain group. |
| `line`     | no       | The line of the frame: `dashed` (default; `solid` in a sequence), `solid` or `dotted`. A dashed frame means nothing more. |
| `shape`, `padding` | no | The outline of the frame and the room it keeps inside the frame: a `folder` for a package, a `cube` for a device holding its parts, a `cloud` for a network — [Shapes](#224-shapes). The outline covers the whole frame, its title stands in the room inside the padding. Not in a sequence. |
| `href`, `hint` | no   | The title becomes a link; a [hint](#223-hints) shows on the title and the frame's own empty area, of a block of steps on its title and its border. |
| `description`, `picture` | no | A Gantt chart only: a paragraph under the label of a group that holds no groups, and a picture left of the label. |
| `row`, `column`, `area` | no | A top-level container only: the cell or the area of the [grid](#27-grid) it lies in with all its nodes. |
| `light`, `dark`, `icon`, `legend`, `order`, `css` | no | The look a [type](#25-types) gives, set on this frame alone. |

**Rules**

- A container is not empty. An element lies in one container at most, and containers do not contain each other in a circle.
- **Nodes and containers share their ids:** an id names one node or one container. A container id listed twice, or the id of a node too, is an error that names it.
- `contains` lists direct members only: a node of a nested container is listed in the inner one.
- A relation connects nodes, never containers.
- **In a sequence** the nodes of a container stand side by side in `nodes`, and a container holds either nodes or steps, never both.
- `tags` on a container are not drawn, with a warning.

**Advice**

- **Give every container a `label`.**
- **One criterion per level:** systems, then teams inside them — not a mix.
- **To show that a whole group talks to something**, connect its entry node.
- **Do not frame a single node** without a reason, **or the whole diagram**: a frame around everything groups nothing. `draw` advises on both.
- **A type only for a frame that depicts a thing:** a service around its parts, a store around its tables takes the type of that service or store. A grouping — a team, a zone, a layer — stays neutral; a type taken for its colour tells the reader of a thing that is not there.
- **One thing keeps one type** across the diagrams, as a node on an overview and as a frame on its own diagram.
- **Two typed levels at most:** the tints of nested typed frames add up and fade. `draw` advises at three.
- **In a sequence, frame the participants of one system** when the exchange crosses its border: the reader sees which calls stay inside.

#### 2.4.1 Blocks of steps

A block of steps is a container around a run of steps of a sequence: what happens only under a condition, one of several branches, what repeats. Its `contains` lists relations by their `id`, and other blocks.

```json
{
  "kind": "sequence",
  "nodes": [
    { "id": "exchange", "name": "Cargo exchange", "type": "frontend" },
    { "id": "orders", "name": "Freight orders", "type": "backend" },
    { "id": "ledger", "name": "Freight ledger", "type": "database" }
  ],
  "containers": [
    { "id": "space", "label": "alt: hold space", "type": "condition", "contains": ["free", "full"] },
    { "id": "free", "label": "space is free", "type": "condition", "contains": ["number", "confirmed"] },
    { "id": "full", "label": "the hold is full", "type": "exception", "contains": ["none", "refused"] }
  ],
  "relations": [
    { "from": "exchange", "to": "orders", "label": "books freight" },
    { "from": "orders", "to": "ledger", "label": "reserves hold space" },
    { "id": "number", "from": "ledger", "to": "orders", "label": "booking number", "line": "dashed" },
    { "id": "confirmed", "from": "orders", "to": "exchange", "label": "booking confirmed", "line": "dashed" },
    { "id": "none", "from": "ledger", "to": "orders", "label": "no space", "line": "dashed" },
    { "id": "refused", "from": "orders", "to": "exchange", "label": "booking refused", "line": "dashed" }
  ]
}
```

The title is your text: the engine reads no word of it. The `type` gives the colour; without one the block is a neutral frame. The words and types of the usual blocks:

| Title starts with | `type`        | What the block means |
| ----------------- | ------------- | -------------------- |
| `opt`             | `condition`   | Steps that happen only when the condition of the title holds. |
| `alt`             | `condition`   | One question with several answers: an outer block, and a block inside it for every branch. |
| `break`           | `exception`   | The failing path: a refusal, a failure, a rollback. |
| `loop`            | `loop`        | Steps that repeat: for every item, until a condition. |
| `par`             | `par`         | Branches that run at the same time. |
| `critical`        | `critical`    | Steps that happen together or not at all: a transaction. |
| `ref`             | `subscenario` | Another diagram, referred to as one block. |

**Rules**

- A block names its steps by the `id` of the relations; an unknown id, an id two relations share, or the id of a node or a container is not a step. A block and a relation take different ids.
- The steps of a block follow one another in `relations`, the steps of the blocks inside it counted, with no foreign step between them: the error names the step that stands between.
- Blocks exist in a sequence only.

**Advice**

- **Title a block with its word and its condition:** `"opt: the pad is clear"`, `"loop: every crate"`. A branch of an `alt` is titled with its answer: `"space is free"`.
- **A block only where the reader would misread the picture without it:** two answers to one question drawn one after the other look like two things that both happen. Do not frame steps only to name them.
- **Two levels are enough.** An `alt` with its branches is already two.
- **Type the blocks that matter** and leave the rest neutral; `exception` for the failing path only — red draws the eye.
- **A step in two branches is two relations.** If both branches end with the same answer, put that step after the block.

### 2.5 Types

A type is a named set of field values, like a class of CSS: a node, a child, a relation, a container, a row, a column or an area of the grid, a tag, a fan or a flow names a type in its `type` field and takes its values. One edit of the type restyles every element of it, in every diagram that uses it. The engine has [standard types](#251-standard-types) for the common sorts of things; a project adds its own in `genetic.toml` — [Types](#53-types); a spec adds its own in `types`.

```json
{
  "types": {
    "postgres":   { "type": "database", "brand": "PostgreSQL 16", "technology": "PostgreSQL" },
    "pg-replica": { "type": "postgres", "description": "read replica", "style": { "volume": "stack" } },
    "proposed":   { "line": "dashed" },
    "async":      { "legend": "Async call", "color": "#2563eb", "line": "dashed", "end": "open" }
  },
  "nodes": [
    { "id": "db", "name": "Freight ledger", "type": "postgres" },
    { "id": "copy", "name": "Ledger copy", "type": "pg-replica" },
    { "id": "next", "name": "Berth planner", "type": ["backend", "proposed"] },
    { "id": "old", "name": "Legacy ledger", "type": "postgres", "brand": "unset", "light": { "fill": "#fef3c7" } }
  ],
  "relations": [
    { "from": "next", "to": "db", "label": "books", "type": "async", "end": "classic" }
  ]
}
```

Two results are worth a look: `next` lays `proposed` over `backend` — the last type wins — and gets a dashed border; `old` drops the logo of `postgres` with `"unset"`.

A type may set any field an element has; the field is described with its element. Worth setting in a type is the look and the product of a sort of thing — the texts, the links and the places belong to one element:

| Field | What it gives | Described in |
| ----- | ------------- | ------------ |
| `type` | The types this type is made of: one id or a list. | here |
| `legend`, `order` | The label in the legend, `false` for none, and the place there. | [Legend](#252-legend) |
| `icon` | The small mark of the type: an `.svg` file in a 16 × 16 square. | [Types](#53-types) |
| `light`, `dark` | The colours of a box in each theme: `{ "fill": …, "stroke": … }`. | here |
| `line` | The border of a box, the line of a relation. | [Nodes](#22-nodes), [Relations](#23-relations) |
| `brand`, `technology` | The product: its logo and its line of text. | [Nodes](#22-nodes) |
| `style` | The volume of a node. | [Nodes](#22-nodes) |
| `color`, `color_dark`, `width`, `start`, `end`, `band` | The colour, the width and the heads of a relation's line; a wide arrow instead of a line. | [Relations](#23-relations) |
| `css` | Declarations of CSS. | [CSS and classes](#253-css-and-classes) |

**Rules**

Two steps give an element its values: the layers make each type; the cascade then looks up each field of the element.

- **The layers.** The engine's `node.types.toml` → `[types.<name>]` of [`genetic.toml`](#51-the-project-folder) → `types` of the spec. A later layer's type of a known id changes only the fields it names. A relative `icon` path starts at the folder of the file that sets it.
- **Defaults.** A node without a type is `backend`, a work of a Gantt chart `planned`, a row or a column of the grid `grid` — without its icon and legend item. A child without a type takes the colours of its node.
- **The cascade.** A field of an element takes the first value found: the element's own; then its types, the last of a list first, each with its own types behind it; then the default type of its element; then the engine's default.
- **Types of types.** A type names its own types in `type`, as an element does. It takes every value of them it does not set itself, through the whole chain. A chain is read after the three layers are merged: a project's change of `database` reaches every type made of it.
- **Lists.** `"type": ["backend", "proposed"]` lays `proposed` over `backend`: the last type wins.
- **Merging.** `light`, `dark` and a node's `style` merge key by key: a type may change only the stroke. `css` adds up, a later declaration of a property winning. Any other value — a text, a number, a list such as `tags` — is replaced whole.
- **The reset.** `"unset"` — or `null` in a spec — clears the field: what the sources below it laid, its types and the defaults, is dropped. Node `old` of the example:
  - `postgres` lays `brand` "PostgreSQL 16" and, through `database`, the colours of a store;
  - the node's own `"brand": "unset"` drops the logo, its own `light.fill` replaces the fill alone;
  - drawn: no logo, the fill of the node, the stroke and the icon of `database`.
- **The lines of a relation.** A relation takes its own `type`, else the types of its `from` node — of those, only the fields of the look of a line: colour, width, line, heads, band, legend. A type without them draws the neutral line.
- An element takes from its types the fields its kind has and leaves the rest without a word: one type serves a node, its frame and its relations.
- Every check of a spec runs on the values the elements take: two nodes that take one id from a type are two nodes of one id; a node that takes its name from a type needs none of its own.
- A change of a type acts as the same change on its elements: drawn at once, or searched from the old layout — [When the layout fits](#311-when-the-layout-fits).
- `__` in an id is reserved: the engine names a look of its own `<type>__<n>`.
- **Errors**, each naming the type or the element, with the chain of types it took values from: a type no layer defines; a chain that comes back to itself; a field no element has; `__` in an id; a value its field refuses — a head, a width, a colour, CSS. A type of the spec no element uses is a warning.

**Advice**

- **Keep a library of the project's types in `genetic.toml`:** "a PostgreSQL store", "a Kafka topic" — each made of a standard type, with its brand and technology. The nodes of every diagram name only the type.
- **A mixin sets one thing:** `proposed` with a dashed line alone, used in a list — `["backend", "proposed"]`. Without a legend label the node keeps the label of the type before it, its dashed look beside the solid one; with a label — "Planned" — the legend names the dashes — [Legend](#252-legend).
- **Give a type to a sort of relation, not to one relation.** Three or four kinds — calls and answers, data and money — are what a legend can hold.
- **Let the source give the look** where the relations of a node are of its sort: a `database` type with a look colours every line out of every store, without a word on the relations.
- **Keep the texts and the places on the element:** a name, a label, a hint, a link, a cell of the grid belong to one element, not to a sort.

#### 2.5.1 Standard types

The engine's types, in `node.types.toml`: one for each common sort of thing, with its colours, icon and legend label. Every diagram may name them; a project may rename their legend or change their look — [Types](#53-types).

*An item of `nodes`:*

```json
{ "id": "ledger", "name": "Freight ledger", "type": "database" }
```

| Type | Legend | What it is |
| ---- | ------ | ---------- |
| `frontend` | Frontend | A user interface: a web app, a mobile app, a console. |
| `backend` | Service | A running process: a service, a worker, a pipeline. The default type of a node. |
| `api` | API | The interface a service offers to its callers: a REST API, a gRPC API, a public endpoint. |
| `database` | Storage | Where data rests: a database, a cache, a file store. |
| `cloud` | Layer | A platform or a group of services shown as one block. |
| `security` | Security | A gate on the path: a gateway, an identity provider, a firewall. |
| `messagebus` | Topic | A topic or a queue between producers and consumers. |
| `external` | External | A system outside the diagram's scope: a partner, a provider, a third-party service. |
| `person` | Person | A person who works with the system: a user, an operator, a customer. |
| `step` | Step | One step of a scenario. |
| `condition` | Condition | A branch of a scenario: a question with several exits. |
| `subscenario` | Subscenario | Another scenario called as one step. |
| `exception` | Exception | A failure, a rollback or any way off the normal path. |
| `stage` | Stage | A step of the user journey. |
| `epic` | Epic | A group of user stories toward one goal. |
| `story` | Story | One user goal. |
| `table` | Table | An entity of a data model: a table of a database. |
| `file` | File | A file or a document: an export, a manifest, a dump. |
| `message` | Message | A message of a data stream: an event or a command that goes through a topic or a queue. |
| `loop`, `par`, `critical` | Loop, Parallel, Critical | Blocks of steps of a sequence — [Blocks of steps](#241-blocks-of-steps). |
| `done`, `planned`, `on-track`, `off-track` | Done, Planned, On track, Off track | The statuses of a work of a Gantt chart — [Gantt chart](#213-gantt-chart). |
| `grid` | Grid | The rows and columns of a grid without a type of their own — [Grid](#27-grid). |
| `task` | Task | A step of work in a process: a BPMN task, a `pill`. |
| `gateway` | Gateway | A decision of a process: a BPMN gateway, a `diamond` with its question beside it. |
| `process-event` | Event | What starts or ends a process, or happens in it: a BPMN event, a `circle` with its name beside it. |
| `actor` | Actor | Who acts in a process or uses a system: a C4 `person`. |
| `application` | Application | An application a person works in: a `window`. |
| `component` | Component | A part of an application built and deployed as a whole: a UML `component`. |
| `device` | Device | A machine software runs on: an ArchiMate node or device, a `cube`. |
| `network` | Network | A network or the outside world reached through it: a `cloud`. |
| `queue` | Queue | A queue of messages or of work: a `tube`. |
| `document` | Document | A document a process makes or reads: a `document`. |
| `folder` | Folder | A collection of documents or a package of a model: a `folder`. |
| `er-1-1` … `er-0n-0n` | One to one … Many to many | Relations of a data model by their cardinality — [ER relation types](#232-er-relation-types). |

**Advice**

- **Choose by the role on this diagram, not by the product:** a queue is a queue even when it runs on a database.
- **`messagebus` is the topic or the queue itself, `message` what travels in it.**
- **If no type fits, [add one](#53-types)** rather than bend another.

#### 2.5.2 Legend

The legend explains the looks of the picture: one item for each label and look among its elements, and the tags that have a meaning — [Tags](#29-tags). A type gives the label in `legend` and the place in `order`.

*The field `types` of the spec:*

```json
"types": {
  "proposed": { "line": "dashed" },
  "call":     { "legend": "Call", "order": 1 },
  "event":    { "legend": "Event", "order": 2, "line": "dashed", "end": "half" }
}
```

**Rules**

- An item is a label with a look: for a box its colours, its icon, its border line and its CSS; for a line its colours, width, line, heads, band and CSS. Where a value came from — a type or the element — does not matter: nodes of `postgres`, `mysql` and `database` alike in the box and the label are one item.
- Items stand by `order`. A type without `order` stands after the types before it: the engine's, then the project's in the order of `genetic.toml`, then the spec's. The [ER relation types](#232-er-relation-types) follow the node types; the [tags](#29-tags) come last.
- Marks of one caption make one item, of any kind — swatches, samples of lines, plates of tags: they stand side by side at the place of the first, in their own order and closer than two items, and the caption follows once. A solid and a dashed "Story" read as two kinds of one thing; five products of one meaning, `[Dock] [Ledger] [Gate] Self-service`, as one sort.
- An item moves to the next row whole when it does not fit the rest of the row; only an item wider than the whole legend breaks between its marks, its caption staying with the last one.
- The pointer on a caption picks out every member of its item: the nodes of all its types and of all its tags.
- An element without a legend label adds none; `"legend": false` keeps its elements out. A relation joins with a sample of its line when a type of its chain sets the look of a line, or when it sets `legend` itself.
- The title of the legend is the project's — [The project folder](#51-the-project-folder); `Legend` by default.
- The bottom-right corner of every picture, of every kind, holds a small credit: a mark and the handwritten signature `shadrenkov/genetic`, in a pale cornflower quieter than the legend's labels, a link to the engine's repository. It stands on the last row of the legend when that row leaves it room; otherwise on a line of its own under the picture, which grows by that line. It never covers an element and never moves one: the layout and the score do not see it. `[picture] credit = false` of `genetic.toml` leaves it out — [The project folder](#51-the-project-folder).

**Advice**

- **One label for kinds of one thing.** Looks of one label stand side by side before it; when the look tells something the reader must know — planned, outside, deprecated — give it a type with a label of its own.
- **Keep a meaning out of the dashes alone.** A dashed line of a type is named in the legend; a plain `line` on one relation is not.

#### 2.5.3 CSS and classes

`css` gives an element a rare look the other fields do not: a glow, a heavier title. Every element also carries classes of its types, so a page may restyle it.

*The field `types` of the spec:*

```json
"types": {
  "hot": { "css": "filter: drop-shadow(0 0 4px #f59e0b)" }
}
```

**Rules**

- `css` is a string of declarations, `"property: value; …"`, applied to the element as a whole and to its legend item, in both themes. The stroke declarations — `stroke`, `stroke-width`, `stroke-dasharray` — go to the border of a box and to the line of a relation. It changes the look, never the places and sizes.
- CSS with braces, `@`, `<`, `>`, `\`, an address other than `data:`, `expression(` or `javascript:` is an error.
- A relation takes the CSS of a type it names itself, not of its source node's.
- **Classes for a page.** Every element carries a class `type-<id>` for each type it is made of — the types it names and the types they are made of, the engine's too: a node of `pg-replica` (of `postgres`, of `database`) carries `type-pg-replica type-postgres type-database`, whatever look its own fields give it. The classes stand on the group of a node, the shape of a child, the outline of a frame, the line and the label of a relation, the title of a row or a column of a grid, and on a legend item. A relation that names no type of its own carries none.
- A page that holds the picture inline styles it by them, `.type-database { opacity: 0.5 }`; a page that shows it as an image cannot reach inside it — [Embedding](#4-embedding).

**Advice**

- **CSS for a rare look,** not for a colour `light`, `dark` or `color` already give. A filter on a straight line hides it: give CSS to nodes and frames.

### 2.6 Flows

Architecture and, of the kind `auto` alone, Gantt chart. A flow fixes the order of its items: steps of a scenario, stages of a pipeline, the path of data through layers, a tree.

*The field `flows` of the spec:*

```json
"flows": [{ "id": "steps", "kind": "left-to-right", "items": ["s1", "s2", "s3", "s4"] }]
```

| Field       | Required | Meaning |
| ----------- | -------- | ------- |
| `id`        | yes      | Any string, unique among flows. |
| `kind`      | no       | What "next" means — the table below; `auto` by default. |
| `items`     | yes      | Ids of nodes or containers, in order. |
| `type` | no | A [type](#25-types), or a list of types: the flow takes from them every field it does not set itself. |

| `kind`                        | The next item is              | Use it for |
| ----------------------------- | ----------------------------- | ---------- |
| `auto`                        | chosen by the search          | You know the order but not the best shape. A good first choice. |
| `left-to-right`               | to the right                  | A short chain read as a line. |
| `top-to-bottom`               | below                         | Layers, a vertical list of stages. |
| `right-to-left`               | to the left                   | A source that stands to the right: a ship coming back, a reply. |
| `bottom-to-top`               | above                         | A source that stands below: resources, storage, a foundation. |
| `left-to-right-top-to-bottom` | to the right or below         | A long chain that may turn and stay compact. |
| `row`                         | in the next place to the right | A fixed line: a row of folders, the heads of a table. |
| `column`                      | in the next place below       | A fixed list: the files of a folder, the items of a menu. |

**Rules**

- A flow has at least two items, none repeated, and none inside another item of the same flow.
- Every kind but `row` and `column` is soft: the order holds, the exact places are free. `row` and `column` are strict: the items stand side by side or one under another, in order. The items of a strict flow are nodes that lie directly in one container or all outside containers.
- A relation between two items of a `left-to-right`, `top-to-bottom`, `right-to-left` or `bottom-to-top` flow reads in the direction of the flow: going down a `top-to-bottom` flow or left along a `right-to-left` one is the right way for it, not a turn against the reading. Other relations read left to right.
- **One item over a row.** Flows from one item to each item of a row ask for the item above the row as a whole — anywhere within its span —, not straight above each item. The same holds for an item under, before or after a row or a column.

  *The field `flows` of the spec:*
  ```json
  "flows": [
    { "id": "row", "kind": "left-to-right", "items": ["d2", "d3", "d4"] },
    { "id": "a", "kind": "top-to-bottom", "items": ["d1", "d2"] },
    { "id": "b", "kind": "top-to-bottom", "items": ["d1", "d3"] },
    { "id": "c", "kind": "top-to-bottom", "items": ["d1", "d4"] }
  ]
  ```
- Strict flows that share nodes must agree: no circles, one place per node.
- In a [grid](#27-grid) a soft flow keeps to the order of the rows and the columns, and the items of a strict flow stay in one cell.
- **A tree** is strict flows nested under one another: a column starts from a node of a row, rows start from the nodes of that column, and so on. A node then takes the room of everything that hangs on it, and the next node of its flow stands after that room. Two rows, or two columns, cannot start from one node — [Hierarchy](#611-hierarchy).
- A sequence has no flows.

**Advice**

- **A structure diagram needs no flow.** Main relations already set the reading direction; a flow only takes freedom from the search. A strict flow on an overview takes it all.
- **Only the steps are items.** Conditions off the path, stores and outside parties find their places around the flow.
- **Give each side of a node its own flow.** What controls a step stands above it — `top-to-bottom` from the control to the step; what it uses stands below — `bottom-to-top` from the resource to the step. Each flow names first the node the relation comes from, so the items read along the relation.
- **Start with `auto`.** If the picture got worse, loosen the flow: a softer kind, fewer items, or none.
- **Strict kinds are for one obvious arrangement:** a list, a table, a tree.

### 2.7 Grid

Architecture only. A grid divides the diagram into rows and columns the author names and orders, and every node names the cell it lies in. It is for a process seen against something fixed:

- **lanes** — a grid of [rows](#271-rows): a process across actors or systems, who does what; drawn as frames across the diagram, one under another;
- **phases** — a grid of [columns](#272-columns): a process through its stages, what happens when; drawn as frames side by side;
- **a table** — both: who does what in which phase; drawn with the column titles above and the row titles on the left;
- **areas** — merged cells of a table, or a canvas of areas alone: a fixed template of parts — [Areas](#273-areas).

```json
{
  "grid": {
    "rows": [
      { "id": "shop", "label": "Shop floor" },
      { "id": "kitchen", "label": "Kitchen", "type": "backend" }
    ],
    "columns": [
      { "id": "order", "label": "1. Order" },
      { "id": "bake", "label": "2. Bake" }
    ],
    "border": "dotted"
  },
  "nodes": [
    { "id": "counter", "name": "Order counter", "type": "frontend", "row": "shop", "column": "order" },
    { "id": "oven", "name": "Oven line", "type": "backend" },
    { "id": "proofer", "name": "Proofing cabinet", "type": "backend" }
  ],
  "containers": [
    { "id": "ovens", "label": "Baking line", "row": "kitchen", "column": "bake", "contains": ["oven", "proofer"] }
  ]
}
```

| Field      | Required | Meaning |
| ---------- | -------- | ------- |
| `rows`     | no       | The rows, top to bottom — [Rows](#271-rows). |
| `columns`  | no       | The columns, left to right — [Columns](#272-columns). |
| `area_map` | no       | The areas: one string per row, a word per column — [Areas](#273-areas). |
| `areas`    | no       | The look and the title of the areas of the map — [Areas](#273-areas). |
| `drawing`  | no       | `auto` (default): frames for a grid of rows or of columns whose titles are plain, a table otherwise. `table`: a table always. |
| `border`   | no       | The lines between the rows and the columns: `dashed` (default), `solid` or `dotted` — between the lanes or the phases too. The outer border stays solid. |

**Rules**

- A grid has at least one of `rows`, `columns` and `area_map`; `areas` needs `area_map`.
- **Every node in a cell.** In a grid with rows every node names its `row`, in a grid with columns its `column`, in a table both; in a grid with `area_map` it names its `area` instead, or a plain cell by `row` and `column`. A node inside a container takes the cell of its top-level container and may repeat it, never name another.
- **Containers in one cell.** A top-level container may name a cell for all its nodes; the nodes of any top-level container must lie in one cell. A nested container names no cell. A frame never crosses the border of a cell.
- **The order is fixed:** the rows stand in the order of `rows`, the columns in the order of `columns`, whatever the relations pull. A row is one height and a column one width across the whole grid: one crowded cell widens its whole column.
- **Flows agree with the grid.** A soft flow whose next item stands in an earlier row or column than its kind allows is an error that names both items and their rows or columns. The items of a strict flow stay in one cell.
- **The drawing.** In `auto`, a grid of rows or of columns whose titles have no `description` and no `picture` is drawn as frames — lanes or phases; any other grid as a table. A grid with `area_map` is a table always.
- An empty row or column is drawn as a thin strip of its title alone, with a warning. A grid of one row and one column adds nothing, with a warning too.
- Relations cross the borders of cells freely.
- A change of the grid — its rows and columns, their order, the cell of a node — changes the structure: the next [`draw`](#31-command-draw) searches from the old layout.
- A sequence and a Gantt chart have no grid: a `grid` there, or a node that names a row, is an error.

**Advice**

- **Lanes for actors, phases for stages, a table for both.** Choose the grid by what the reader must find: who does a step, or when it happens.
- **Few rows and columns:** three to five of each. A table of many rows and columns with a node or two in each reads worse than lanes.
- **Do not repeat the grid with containers.** A container inside a cell groups a part of it — one system of a lane —; a container around a whole lane adds a frame and nothing else.

#### 2.7.1 Rows

A row is a strip across the grid: a lane of one actor, one system, one side. Nodes and containers name it in `row`.

*The field `rows` of `grid`:*

```json
"rows": [
  { "id": "shop", "label": "Shop floor" },
  { "id": "kitchen", "label": "Kitchen", "type": "backend", "description": "bakes to order", "picture": "oven" }
]
```

| Field         | Required | Meaning |
| ------------- | -------- | ------- |
| `id`          | yes      | Any string, unique among the rows and the columns. |
| `label`       | no       | The title. A title that starts with a number and a dot — `1.` — gets the number on a small plate of its colour. |
| `type`        | no       | A [type](#25-types): the row's cells take its pale fill, its title the colour and the icon, and the type joins the legend. Without it the row takes the colours of the type `grid` — a pale grey fill, grey lines and titles — with no icon and no legend item. |
| `line`        | no       | `solid`, `dashed` or `dotted`: the lines on both sides of the row, the grid's `border` by default; of a lane its whole frame, whose outer side is `solid` by default. |
| `description` | no       | A line under the title: what the row is. A rich title: the grid is drawn as a table. |
| `picture`     | no       | A drawing beside the title, as in the head of a node — [Pictures](#54-pictures). A rich title, as `description`; it shows instead of the icon of the type. |
| `href`, `hint` | no      | The title becomes a link; a [hint](#223-hints) shows on the title, of a lane also on its empty area. |
| `light`, `dark`, `icon`, `legend`, `order`, `css` | no | The look a [type](#25-types) gives, set on this row alone. |

**Rules**

- **Row and column ids are their own:** only `row` and `column` name them, never `contains` or a flow, so a row may take the id of a node or a container. Rows and columns still take different ids.
- A row that names the type `grid` gets its icon and its legend item; the table of a grid takes the colours of `grid` too.

**Advice**

- **Rich titles only when they say something:** a `description` or a `picture` makes the grid a table with a column of titles; a plain title is often enough.

#### 2.7.2 Columns

A column is a strip down the grid: a phase, a stage, a step of time. Nodes and containers name it in `column`.

*The field `columns` of `grid`:*

```json
"columns": [
  { "id": "order", "label": "1. Order" },
  { "id": "bake", "label": "2. Bake" }
]
```

A column has the fields and the rules of a [row](#271-rows), read down instead of across; the frame of a phase is its whole column.

**Advice**

- **Number the phases** — `1. Order`, `2. Bake` — so the order reads at a glance.

#### 2.7.3 Areas

`area_map` merges cells. It is a list of strings, one per row, top to bottom; each string holds one word per column, separated by spaces. A word is the id of the area the cell belongs to; cells with one word are one area, drawn as one block with its title in the top-left corner.

```json
{
  "grid": {
    "rows":    [ { "id": "front", "label": "Front office" }, { "id": "back", "label": "Back office" }, { "id": "base", "label": "Platform" } ],
    "columns": [ { "id": "order", "label": "1. Order" }, { "id": "pay", "label": "2. Pay" }, { "id": "ship", "label": "3. Ship" } ],
    "area_map": [
      ".       .       .",
      "billing billing .",
      "core    core    core"
    ],
    "areas": [ { "id": "billing", "label": "Billing system", "type": "backend" } ]
  },
  "nodes": [
    { "id": "cart",    "name": "Cart",    "row": "front", "column": "order" },
    { "id": "invoice", "name": "Invoice", "area": "billing" },
    { "id": "queue",   "name": "Queue",   "area": "core" }
  ]
}
```

`core` has no item in `areas`, so its title is `core`. Without `rows` or `columns` a side takes its rows or columns from the map, with no ids and no titles; a grid of `area_map` alone is a *canvas*:

```json
{
  "grid": {
    "area_map": [
      "Problem [Our solution] Value Channels",
      "Costs   Costs          Costs Costs"
    ]
  },
  "nodes": [
    { "id": "pain", "name": "Slow refunds", "area": "Problem" },
    { "id": "fix", "name": "Instant credit", "area": "Our solution" },
    { "id": "trust", "name": "Captains come back", "area": "Value" },
    { "id": "board", "name": "Port notice board", "area": "Channels" },
    { "id": "float", "name": "Credit float", "area": "Costs" }
  ]
}
```

| Word | Meaning |
| ---- | ------- |
| a bare id | The area of that id: no spaces, no brackets. |
| `[Our solution]` | An area whose id is the text inside, trimmed: a name of several words. |
| `.` | A cell in no area. In a table of `rows` and `columns` it is a plain cell, named by its row and column; where the grid has no `rows` or no `columns` it stays empty, with a warning. |

An item of `areas` has the fields of a [row](#271-rows): `id`, `label`, `type`, `line`, `description`, `picture`, `href`, `hint`. `label` is the title of the area, `type` tints its block and joins the legend, `line` is its border. An area without an item takes its id as its title.

**Rules**

- **Every area is one rectangle** of cells. An L-shape, or two blocks with one id, is an error that names the area and its rows and columns.
- **One place per node.** A node or a top-level container names `area`, or a plain cell by `row` and `column`, never both. A node inside an area is never named by its row and column.
- Inside an area there is no separator: the area is drawn like a container over its cells. Rows are still one height and columns one width across the table, so one crowded area widens its columns.
- The strip of titles stands only on a side that `rows` or `columns` describe.
- **Strict flows** keep their items in one area; a soft flow agrees with the order of the areas as with the order of the rows and columns.
- **Errors** stop the command: a line with a count of words other than the columns, a blank line, a count of lines other than the rows, a bracket that is unclosed, empty, or inside a word, an area that is not a rectangle, an item of `areas` that the map does not name or that is listed twice, an id equal to the id of a row or a column, an id with outer spaces, `areas` without `area_map`, a node in an unknown area.
- **Warnings:** an area that holds no node; a `.` in a grid without rows or columns; one area that covers the whole grid, which a container does as well.

**Advice**

- **Merge only what one system or one step really spans.** A merged block says that the thing crosses its rows or columns; a block that crosses them by habit hides the grid.
- **Keep ids short;** a title of several words goes in brackets, `[Our solution]`, or into `label`.
- **`areas` only for a look or a long label:** the id is already the title.
- **A canvas for a fixed template of parts** — a canvas of a business model, a plan of a floor: the parts stand where the template puts them — [Template of parts](#612-template-of-parts). For a process use lanes or phases.

### 2.8 Fans

Architecture only. A fan draws several relations with a shared end as one trunk that branches. It shows one idea that goes from one node to many or from many to one: a topic and its consumers, a gateway and the services behind it.

*The fields `relations` and `fans` of the spec:*

```json
"relations": [
  { "from": "bus", "to": "mail", "fan": "consumers" },
  { "from": "bus", "to": "stock", "fan": "consumers" },
  { "from": "bus", "to": "bi", "fan": "consumers" }
],
"fans": [{ "id": "consumers", "label": "relays the signal", "technology": "Kafka" }]
```

| Field        | Required | Meaning |
| ------------ | -------- | ------- |
| `id`         | yes      | Any string, unique among fans. Relations name it in their `fan` field. |
| `label`      | no       | The shared label, written once on the trunk. |
| `technology` | no       | A line under the shared label, in square brackets. |
| `type` | no | A [type](#25-types), or a list of types: the fan takes from them every field it does not set itself. |

**Rules**

- The relations of a fan share one end: the same `from`, or the same `to`. Otherwise: `fan <id>: relations have no shared end`.
- The shared label is drawn only if at least one relation of the fan has neither a `label` nor a `technology` of its own: a technology alone counts as a label. Otherwise the command advises. It is drawn once, beside the trunk where it has room, up to the fork; when the relations reach the shared node on several sides, beside the stretch most of them share. A relation's own label stays its own, placed as any label — [Relations](#23-relations).
- A fan never falls apart: its relations meet the shared node as one trunk, at one point of one side. The one reason a fan parts is direction: where its other ends lie beyond different sides of the shared node, each side gets a trunk of its own; an end beyond two sides, at a corner, joins the side more of the others lie straight beyond.
- **The cross.** Where one other end lies straight beyond the shared node and the others stand beside the way to it, or the trunk runs between them, the trunk runs straight on and each end beside it is entered by its side that faces the trunk: three ends in a row — the middle one beyond the other two — make a cross, two ends, one on each side, a T. The layout must allow it: each facing side free for a straight arm, and fewer bends than entering every end by the same side; otherwise the trunk branches to every end by one side.
- **Facing ends.** Where two or more other ends lie beyond one side of the shared node, each of their lines leaves its own node, or enters it, by the side that faces back toward that side — ends to the left of a node they point into leave by their right sides — and they join one trunk. A line of its own direction keeps its own way. The layout must allow it: a line that runs straight to its other node is never bent to join, and another joins only where the trunk costs it few bends more than its own best way — the engine's model sets how many —, crosses no more lines and makes no detour; otherwise it keeps its own way, on the sides that suit it best. A band always joins the band fan of its look. A corridor full of other lines never blocks a band — the picture widens it.
- **A trunk is never a bus.** Lines share a stretch only where they share an end: lines out of one node, or into one node. Two lines that share no end never run on one piece, so every trunk leads back to its node.
- When a relation's own label finds no room on its piece before the trunk, the engine may move the fan's trunk over toward the shared node, so that the pieces before it grow long enough for their labels.
- The relations of a fan run as one line only when they are drawn alike: the same colour, width and line, and the same heads at both ends — a classic and an open arrow are two looks. Lines that are not drawn alike keep the fan and its one trunk, but run side by side along it and never leave or enter the node at one point.
- Lines or bands of one look that meet at one point of a node and carry the same label, word for word, show that label once, beside the stretch they share — in a fan or not —, where that stretch has room for it; where it has none, each keeps its label beside its own branch. A step number is part of the label: «5. raw events» and «raw events» are two labels.

**Advice**

- **Label the fan, not its relations.**
- **One fan — one meaning.** Relations that only happen to share an end read better as separate lines.
- **Put the other ends of a fan into one container** when they belong together: the search may then stand them in a row or a column facing the shared node.
- **Relations of one node that go one way gather into a trunk by themselves,** without a `fan`, when they are drawn alike — lines and bands the same — and leave the node, or enter it, by the same side: the side their other node lies beyond, and for an end at a corner, beyond two sides, the side more of the node's lines take. They leave or enter at one point of that side and share one trunk until their ways part, and each meets its other node by the side that faces back. A line alone on its side takes the side that gives it the fewest bends; a line that would bend or cross more to join keeps its own way, as in a fan. Give them a `fan` where they must read as one thing, with one label.

### 2.9 Tags

A tag is a category the nodes are marked with: backend or frontend, a business scenario, a reliability or load class, a role that may use the node — as the author decides. The tags are defined once, in the top-level `tags`; a node lists the ids of its tags, and each is drawn as a coloured plate at the bottom of the node. The tags a whole project shares are defined in its `genetic.toml` — [The project folder](#51-the-project-folder).

*The fields `tags` and `nodes` of the spec; the tag `night` needs a file `pictures/moon.svg`:*

```json
"tags": [
  { "id": "day", "label": "day shift", "description": "works while the port is open" },
  { "id": "night", "picture": "moon", "description": "works through the night shift" },
  { "id": "always", "label": "24/7", "color": "#dc2626", "description": "never stops" }
],
"nodes": [
  { "id": "api", "name": "Dock control", "type": "backend", "tags": ["always"] },
  { "id": "db", "name": "Freight ledger", "type": "database", "tags": ["night"] }
]
```

| Field          | Required | Meaning |
| -------------- | -------- | ------- |
| `id`           | yes      | Unique among tags, without spaces. Nodes refer to it. |
| `label`        | no       | The text of the plate: one short line. |
| `description`  | no       | What the tag means: shown in the legend. |
| `color`        | no       | The fill of the plate in both themes, `#rgb` or `#rrggbb`. Without it, a colour of the palette. |
| `picture`      | no       | A small drawing before the label: the name of a file `pictures/<name>.svg` — [Pictures](#54-pictures). With a picture the label may be left out. |
| `hint`         | no       | A [hint](#223-hints) shown on every plate of the tag, not in the legend. |
| `type` | no | A [type](#25-types), or a list of types: the tag takes from them every field it does not set itself. |

**Rules**

- A tag has a label, a picture or both. Errors that name the tag: two tags with one id, an id with a space, a tag with neither label nor picture, a colour that is not `#rgb` or `#rrggbb`, a picture without a usable file. A node that names a tag missing from `tags` is an error that names the node. A tag no node carries and a tag listed twice on one node give warnings.
- **The plates** stand in the order the node lists them, left to right, and wrap onto further lines; more plates make the node taller. A plate wider than the widest node is an error that names the tag.
- **The colour.** A tag without `color` takes a colour by its place among the tags of the diagram — the project's first, then the spec's — from a palette of 32: reordering the tags changes the colours, adding a tag at the end does not.
- **Tags of the project.** The tags of a diagram are those of `genetic.toml` in the order of the file, then the spec's own tags the project does not define. A node may name a project tag the spec does not define. A spec tag with the id of a project tag changes only the fields it names: `{ "id": "day", "label": "day watch" }` renames the plate and keeps the colour, the picture and the meaning of the project. A project tag no node carries gives no warning.
- **The picture** is a file `pictures/<picture>.svg`, written by the rules of [Pictures](#54-pictures) — never a brand icon. Draw it in `var(--text)` or `currentColor`: on a plate both take the colour of the label, so the picture reads on any fill in both themes.
- **The legend.** When at least one tag of the diagram has a `description`, the legend lists the tags after the types: every tag a node carries, in the order of `tags`, its plate and its meaning. Tags of one meaning stand together, their plates side by side and the meaning once after them — [Legend](#252-legend). Without any description it lists none.
- **The hover.** The pointer on a plate — on a node or in the legend — picks out the nodes that carry the tag; on a meaning that several tags share, the nodes of all of them.
- A sequence draws tags too. A Gantt chart does not draw them, with a warning.

**Advice**

- **One criterion per set of tags:** layers, or reliability classes, or roles — not a mix of them. Two or three tags on a node at most.
- **A meaning for every tag:** the legend explains each plate, and the reader points at it there to see its nodes.
- **Short labels,** one or two words: a plate is as wide as its label.
- **A picture of your own** for a tag the reader should spot at a glance; keep the label unless the picture says it all.
- **Tags of a whole project go to `genetic.toml`:** one definition, one colour in every diagram; a spec defines only the tags of its own.

### 2.10 Style

The top-level `style` says what moves on the picture, how the nodes look and how the bars of a sequence are drawn. A project sets a default `style` for all its diagrams in [`genetic.toml`](#51-the-project-folder); the spec's own keys win.

*The field `style` of the spec:*

```json
"style": { "animation": "on", "face": "lit", "shadow": "on" }
```

| Key           | Values                            | What it does |
| ------------- | --------------------------------- | ------------ |
| `animation`   | `on`, `off` (default)             | `on`: dots drift along the relations with the words of `signal` and `reply` — [Signals](#234-signals); in a sequence they walk the steps in order. |
| `face`        | `plain` (default), `lit`          | `lit`: the face of every node is lit from above. |
| `shadow`      | `on`, `off` (default)             | `on`: a soft shadow under every node, its volume too. In the light theme only: a dark canvas gets none. |
| `activations` | `auto` (default), `marked`, `off` | The activation bars of a [sequence](#212-sequence). `auto`: the bars read from the arrows, corrected by `activate` and `deactivate` of the relations. `marked`: only the bars that `"activate": true` opens and `"deactivate": true` ends. `off`: no bars. |

**Rules**

- An unknown key or value is an error: a misspelt key would change nothing and say nothing.
- A change of `style` is drawn at once, without a search.
- A reader whose system asks for reduced motion gets a still picture whatever `style` says.

**Advice**

- **Switch the signals on where the picture tells what happens:** who sends what to whom, a request and its answer, the steps of a sequence.
- **Leave them off where the picture shows structure** — containers, a hierarchy, a data model — and where motion is unwelcome: a slide someone talks over, a page with many diagrams.
- **Take `"activations": "off"`** for an exchange of messages where nobody waits for anybody: a protocol, a stream of events.

## 3. Commands

| Command                             | What it does                                                     | When                                     |
| ----------------------------------- | ---------------------------------------------------------------- | ---------------------------------------- |
| [`genetic draw`](#31-command-draw)  | Checks the spec, prints errors, warnings and advice, and draws the picture — at once while its layout fits, else with a search. | After every edit of a spec.              |
| [`genetic spec`](#32-command-spec)  | Takes the spec back out of a picture.                            | The spec of a picture is lost or is not at hand. |

### 3.1 Command `draw`

```sh
genetic draw <spec>... [--drawio] [--force] [--relayout] [--quick] [--timeout <seconds>] [--out <dir>] [--name <name>]
```

| Option                | Meaning                                                                                                  | Example                    |
| --------------------- | -------------------------------------------------------------------------------------------------------- | -------------------------- |
| `--relayout`          | Search for a new arrangement: the layout of the picture already there is left out.                       | `--relayout`               |
| `--quick`             | Draw at once, with no search: one arrangement built by rules and improved by a few steps — [Quick drawing](#314-quick-drawing). | `--quick`                  |
| `--timeout <seconds>` | The time limit of a search: CPU time of all threads together. The picture then depends on the machine.   | `--timeout 60`             |
| `--out <dir>`         | The output folder; the folder of the spec by default.                                                    | `--out docs/diagrams`      |
| `--name <name>`       | The name of the picture, for one spec. By default the spec file name without `.json` and a trailing `-spec`. | `--name starport-overview` |
| `--drawio`            | The picture is also a draw.io diagram: opened in draw.io, it is edited as one — [draw.io](#45-drawio). `[picture] drawio` of [`genetic.toml`](#51-the-project-folder) makes it the default of a project. | `--drawio`                 |
| `--force`             | Overwrite a picture in place that was last saved by draw.io. Without it such a spec fails and the file stays — [draw.io](#45-drawio). | `--force`                  |

For each spec the command:

1. reads and checks it; an error stops this spec and names what is wrong;
2. for an architecture diagram, takes the layout of the picture already there, `<out>/<name>.svg`: while it fits the spec, the picture is drawn from it at once; otherwise the layout is searched for, starting from that one. The old layout is carried by ids: kept nodes keep their places, new ones are fitted in, a renamed id is a new node. A sequence and a Gantt chart have no layout: they are drawn at once;
3. writes `<name>.svg` and prints the result lines, with the warnings and the advice under them.

**Rules**

- The score is a penalty: lower is better. It compares layouts of one spec only, and a lower score is not always a better picture: a person looks at it; an agent goes by the messages.
- A search loads the processor for seconds on a small diagram and for minutes on a big one. It stops when the layout stops improving or after a fixed number of evaluated layouts: `stopped: …` says which. Either way the same spec gives the same picture on any machine, busy or idle.
- `--timeout` stops the search on time as well: the picture then depends on the machine's speed and load, and two runs may differ. So does a search that runs far beyond a normal one: `warning: the search stopped on the time limit …` says so.
- A search from the old layout keeps it among its candidates, and by the search's own reckoning never ends worse. The picture is the cheapest of the search's best layouts with its lines laid afresh, so its score may now and then come out above the old one's.
- A picture in place that draw.io saved last is not overwritten: `ERROR: starport.svg: edited in draw.io; --force overwrites it with the drawing of the spec`. The file stays as it is, the spec counts as failed and the other specs go on. `--force` overwrites it from the layout Genetic drew, which the draw.io diagram carries; what was moved in draw.io is not read back — [draw.io](#45-drawio).
- With `--drawio`, one line under the result names what the draw.io diagram leaves out, when the picture has any of it: `note: draw.io: left out — signals, animation, the volume of 2 nodes`.

**Advice**

- **Draw in place:** the same `--out` and `--name` as the last time, so the old picture is found. Elsewhere the spec is searched anew and readers who know the diagram lose their way.
- **`--relayout` only when you want a new arrangement.** Let the search finish; a busy processor is the search at work, not a hang.
- **A big diagram:** `--timeout` for a quick draft. For the picture you keep, draw again with `--relayout` and without `--timeout`: a plain `draw` would keep the draft's layout, found under a limit that depends on the machine.
- **A diagram made on the fly** — a view a program builds for navigation, shown once: `--quick` — [Quick drawing](#314-quick-drawing).

#### 3.1.1 When the layout fits

The layout fits while the structure the search works on is the same; the picture is then drawn at once, in a fraction of a second.

| Drawn at once — the layout fits | Searched — from the old layout |
| ------------------------------- | ------------------------------ |
| Names, descriptions, technologies; the words of a label, a fan label, a frame title | A node, a container, a relation, a fan or a flow added, removed or given another id |
| Cells of a table, children and tags that keep the height of their node | A table, children or tags that make a node take more or less room |
| Links, icons, brands, pictures, corners, volumes, `line` | The ends of a relation, its `role`, its `fan`; the members of a container |
| `signal`, `reply`, hints | A label added where there was none, or taken away: a label takes room |
| `style`, colours, legend labels; the type of a node, where it changes nothing on the right | The items or the kind of a flow; the grid, its bands, the cell of a node |
| | A type that gives lines other heads, a band, or makes the lines of a fan look different; a type put on a frame or taken off it |

A longer name may widen every node: the nodes keep their places. A new version of Genetic does not search an unchanged structure either: the nodes the readers know move only with a reason. The lines are laid afresh on every draw, so a new version may draw them otherwise.

#### 3.1.2 Several specs

```sh
genetic draw diagrams/*.json
```

- The shell expands the mask; the engine takes the files in the order given.
- A file that is not JSON or has no `nodes` is skipped with a note: `notes.json: skipped: not a spec`.
- A spec with an error is named — `ERROR: broken.json: …` — and the next one goes on.
- A summary line closes the output: `3 drawn (2 without a search), 1 failed, 1 skipped`.
- The exit code is 1 when any spec failed, 0 otherwise. A skipped file is not a failure: a spec you meant that shows up as skipped — no `nodes`, not JSON — gives exit code 0 and no picture. Check the summary line.
- `--name` names one picture: with several specs it is an error, before anything is drawn.

#### 3.1.3 Output and messages

The result lines go to the standard output, the messages and the errors to the error output:

```
starport.json → starport.svg
  layout fits, no search
  score 131 = rows 60 + length 44 + bends 20 + area 6 + labels 1
  advice: fan consumers: every relation carries the signal "booking" — …
```

After a search a line under the score tells how the search went — `evaluations 17108, generations 15, threads 4, 0.9 s, cpu 3.1 s, seed 1; stopped: every lineage unchanged for 15 generations`. Progress lines run while it goes, to a terminal only: a script or an agent sees the result lines and the messages, without the progress.

| Level      | Means                                                                                    | The picture         |
| ---------- | ---------------------------------------------------------------------------------------- | ------------------- |
| `ERROR:`   | The spec is wrong: the message names the element.                                        | not written         |
| `warning:` | Something is drawn otherwise than written, or cut: a long text, a field a kind does not draw. | written         |
| `advice:`  | The diagram would read better otherwise: a logo not found, a fan label hidden, a frame that groups nothing. | written             |
| `note:`    | What the engine could not avoid, such as a line that runs over a band; with `--drawio`, what the draw.io diagram leaves out of the picture. | written |
| `hint:`    | A Gantt chart only: a planned work or milestone whose days are over by today; its status may need an update. It is not a [hint](#223-hints) of the picture. | written |

An advice never stops the command; a Gantt chart gets none. The advice given now:

| Advice on                                       | When                                                                                       |
| ----------------------------------------------- | ------------------------------------------------------------------------------------------ |
| `signal`, `reply`                               | Words on relations while `style.animation` is off: they are not seen.                      |
| A fan's shared label                            | Every relation of the fan has its own label or technology: the shared one is not drawn.    |
| One signal on a whole fan                       | Every relation of a fan carries the same `signal` word.                                    |
| An activation mark                              | `activate` or `deactivate` in a sequence that changes no bar.                               |
| Typed frames                                    | Three nested containers each with a type: the tints add up and fade.                       |
| A description                                   | It equals the name or the technology, or only repeats them.                                |
| Numbers of the main path                        | Some main relations are numbered and some not, or one number stands on relations outside one fan. |
| A frame                                         | It holds a single node, or every node of the diagram.                                      |
| `brand`                                         | No logo is found for the product, or a logo is named by `icon` too and wins.               |
| `icon`                                          | It names a logo, not a mark of a type: write it as `brand`.                                |

#### 3.1.4 Quick drawing

`--quick` draws an architecture diagram at once, with no search: about a tenth of a second for fifteen nodes, a third of a second for twenty-odd nodes with frames and bands. It is for diagrams a program makes on the fly — a view of a system to navigate, drawn for one look and drawn anew for the next.

```sh
genetic draw view.json --quick
```

**Rules**

- The arrangement is built by rules: the nodes stand in columns by the direction of their relations, frames and flows keep their rules, the columns of a wide diagram fold, the later ones under the first. The same spec gives the same picture on any machine.
- A cycle of relations runs left to right in the order of its story — the step numbers of its labels, then the order of the spec —, and a simple cycle of three nodes or more closes in a loop of two rows. A chain keeps its row.
- On three diagrams in four the score is within a tenth of a search's. A diagram with many frames, bands or cycles of relations may score up to half as much again: lines run longer, frames stand in one column where a search would set them side by side.
- A picture already there is drawn from its layout while it fits, as by a plain `draw`. When it does not fit, or with `--relayout`, the arrangement is built anew: the old places are not kept as a search keeps them.
- A sequence and a Gantt chart are drawn as always: they have no search.
- The result line says `stopped: quick`.

**Advice**

- **A picture you keep:** draw it without `--quick` and with `--relayout`. A plain `draw` keeps the quick layout while it fits the spec.
- **Navigation between generated views:** the same `--out` and `--name` for one view, so an unchanged view is drawn from its picture at once.

### 3.2 Command `spec`

Every picture carries its spec: the text of the spec file, word for word. The command takes it out. What else the file holds — [`internals.md`](internals.md).

```sh
genetic spec <picture> [--out <file>]
```

| Option         | Meaning                                                                 | Example                 |
| -------------- | ----------------------------------------------------------------------- | ----------------------- |
| `--out <file>` | Writes the spec into this file; without it the spec goes to the output. | `--out starport.json`   |

**Rules**

- The spec comes back byte for byte. To look the same when drawn again it needs the settings of its project as well: `genetic.toml`, `brands/`, `pictures/` — [The project folder](#51-the-project-folder).
- A picture of an architecture diagram carries its layout too: a spec taken out and drawn back in place keeps its arrangement. A sequence and a Gantt chart have no layout.
- A picture drawn with `--drawio` carries the spec and the layout once, inside its draw.io diagram, and not beside it. A file draw.io saved from it keeps them there. `spec` reads either, and `draw` takes the layout from either.
- A picture without a spec gives `the picture carries no spec — draw it again`. A file draw.io saved compressed carries its spec unread, and the message adds `saved compressed by draw.io: turn off File › Properties › Compressed and save again`.
- The spec and the layout are not drawn. They make the picture larger by the size of the spec file and a few kilobytes.

**Advice**

- **A picture is shared and its spec is not:** `genetic spec picture.svg --out picture.json`, edit it, draw it again.
- **Keep secrets out of a spec:** anyone who opens the picture reads it.

## 4. Embedding

A picture is put into a page in one of three ways. Choose by what the page needs: a picture that works on its own — Object; a picture the page's CSS and scripts reach — Inline; a plain image where nothing else is allowed — Image.

| Way | What it is | Hover, links, hints | Signals, moving pictures | Theme |
| --- | ---------- | ------------------- | ------------------------ | ----- |
| [Object](#41-object) | The picture stays a file, shown in `<object>` or opened in a browser tab. | work | move | the system one, or `#dark` / `#light` in the address |
| [Inline](#42-inline) | The `<svg>` markup is put into the HTML of the page. | work when its scripts run: in the HTML the browser loads, not added through `innerHTML` | move | the system one, or the `data-theme` attribute |
| [Image](#43-image) | `<img>` or a Markdown image: a README, a wiki that sanitizes HTML. | none | move | the system one |

Hover: the pointer on a node, a relation, a tag or a type of the legend picks out what belongs to it and dims the rest. A relation lights whole, with the trunk it shares with relations of its look; the pointer on a trunk lights every relation that runs on it. The pointer on a label that stands for several relations — a fan's shared label, or one label shown once for lines that run on as one — lights every one of them, whole. A relative `href` of the spec starts at the address of the SVG in Object, at the address of the page in Inline; an Image opens no link.

**Advice**

- **Do not put a `title` attribute on the picture or around it:** the browser shows it as a tooltip of its own, over the hover highlighting and over the hints.
- **Name the picture with `aria-label`** on `<object>` or with `alt` on `<img>`.

A picture drawn with `--drawio` is shown the same way in all three, and draw.io opens it as a diagram to edit — [draw.io](#45-drawio).

### 4.1 Object

The picture stays a file; the page needs nothing else.

```html
<object type="image/svg+xml" data="starport.svg" aria-label="Starport cargo exchange"></object>
<object type="image/svg+xml" data="starport.svg#dark" aria-label="Starport cargo exchange"></object>
```

**Rules**

- The file is served as `image/svg+xml`. A relative `href` of the spec is resolved from the address of the SVG file; links open in the whole window.
- The theme is the system one unless the address ends with `#dark` or `#light`.

**Advice**

- **Prefer this way,** and always for several pictures on one page.
- **A page with its own theme switch** replaces the `<object>` with a copy whose `data` ends with the other theme: changing `data` of a loaded `<object>` leaves it blank.
- **To give the hints the look of the page,** put a style with the [variables of the hint](#46-the-look-of-the-hints) into the picture once it has loaded. The CSS of the page does not reach into an `<object>`, and a script reaches it only when the page and the picture come from one origin.

### 4.2 Inline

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
- **To give the hints the look of the page,** set the [variables of the hint](#46-the-look-of-the-hints) in the CSS of the page, on the picture or on any element around it: `article { --genetic-hint-font-family: Georgia, serif; --genetic-hint-max-width: 360px; }`.
- **If something strips the scripts or the styles disturb the page,** use [Object](#41-object).

### 4.3 Image

The picture is shown by `<img>` or as a Markdown image.

```html
<img src="starport.svg" alt="Starport cargo exchange">
```

**Rules**

- No script runs and no link inside the picture works: no hover, no hints, no links. Signals still move — [Motion](#44-motion).
- The theme is always the system one.

**Advice**

- **Use it where nothing else is allowed:** a README, a wiki that sanitizes HTML.

### 4.4 Motion

What moves — signals, the animation of a node picture — moves in every way of the table above; hover and hints need the scripts of the picture.

**Rules**

- A reader whose system asks for reduced motion gets a still picture: a hint opens without its fade. A printed picture carries no signals, no hint and no underline under the label of a relation with a hint.

**Advice**

- **A page with many pictures:** switch the signals off in all but the one the page is about.
- **A site that serves pictures through its own image proxy** may strip styles or freeze animation: look at the picture there before you rely on the signals.

### 4.5 draw.io

The cycle: `genetic draw --drawio` writes an SVG that draw.io opens and edits; what is moved or written in draw.io never reaches the spec; a later `draw` does not overwrite a file draw.io saved, and `--force` replaces it with the drawing of the spec — [Command `draw`](#31-command-draw); `genetic spec` takes the spec back out of either file.

With `--drawio` the picture is also a draw.io diagram. A browser, a page and every way above show the Genetic picture as before; draw.io — the desktop app or the web app — opens the same file as a diagram of its own shapes, to move, restyle and annotate. The file keeps its name, `<name>.svg`.

```sh
genetic draw starport.json --drawio
```

| In the picture | In draw.io |
| -------------- | ---------- |
| The canvas | One page of the same size. |
| A node | A rounded rectangle at its place and size, in the colours and the line of its type. Its texts are one label: the name bold, the description, the technology. Its icon, brand icon, picture, table, children and tags lie inside it and move with it. |
| A relation | A connector attached to its two nodes at the ports Genetic chose, through every bend of the picture, with the heads, the width, the dash and the colour of its kind. Its label and technology are the connector's label, its hint the tooltip, its `href` the link. A secondary line that passes under a main one has a gap there. |
| A band | A wide arrow through the same ports and bends. |
| A container, a lane, a phase | A container shape with its title: it holds its nodes, and they go with it when it is dragged. |
| The table of a grid | draw.io's table: titles, descriptions, pictures, tints and lines. |
| The legend | One group of its swatches, sample lines, labels and tag plates. |
| A sequence | Each participant a group of its box, its lifeline and its bars. A step is a connector attached to the bar or the lifeline at its height; a block of steps is a frame behind them. |
| A Gantt chart | The bands of the groups with their pictures, the periods, the today line, the bars with the part done and their pictures, the milestones and the dependencies as connectors; the lit face and the shadow as on a node. |
| A hint | The tooltip of the shape or the connector of its element — a node, a child, a tag plate, a container, a lane, a phase, a title of the grid table, a bar, a milestone, a group of a Gantt chart, a relation —: its visible text, plain: each paragraph, heading, list item and table row on its line, a key-value pair as `key: value`, a list item after a bullet, the cells of a row joined by `\|`. |
| Both themes | Every colour has its light and its dark value: draw.io's dark appearance shows the dark theme. |

**Rules**

- The spec and the layout live once, inside the draw.io diagram: the picture carries no copy beside it — [internals](internals.md#1-the-file). `genetic spec` takes the spec back out of the picture and out of a file draw.io saved — [Command `spec`](#32-command-spec).
- An edit made in draw.io never reaches the spec. The spec stays the source: `draw` draws from it alone.
- **The guard.** A file draw.io saved lacks the mark every picture of Genetic carries: `draw` does not overwrite it — [Command `draw`](#31-command-draw).
- **`--force`** overwrites it with the drawing of the spec — [Command `draw`](#31-command-draw): the edits made in draw.io are lost. Without `--drawio` — or the project's `[picture] drawio` — the new picture is not a draw.io diagram.
- **A compressed save** (*File › Properties › Compressed*) hides the spec: `spec` and `draw` say `saved compressed by draw.io: turn off File › Properties › Compressed and save again`.
- **A backup file.** The desktop app leaves `.$<name>.svg.bkp` beside a file it saves. Genetic ignores it. Do not commit it.
- **The font.** The diagram names JetBrains Mono and embeds no font: JetBrains Mono where it is installed, else Menlo on macOS, Consolas on Windows, else the monospace font of the system. The Genetic picture embeds its own font, as always.
- The picture with the diagram is larger: by about a third on average, up to about three quarters for a big diagram.
- Made and checked with draw.io desktop 29.

**Advice**

- **Keep the spec as the source.** Use draw.io to annotate or restyle a copy — for a slide, a review, a one-off page — and draw the living diagram from its spec.
- **Save an edited diagram under another name:** a `--force` draw in place overwrites what was edited.
- **A project whose readers edit in draw.io:** `[picture] drawio = true` in `genetic.toml`, so every picture is a diagram — [5.1](#51-the-project-folder).
- **Install JetBrains Mono** for the closest look in draw.io.
- **Ignore the backups in git:** a line `.$*.bkp` in `.gitignore`.
- **A Gantt chart for draw.io:** fix its `today`, so the line stands on one day in the picture and in draw.io.

#### 4.5.1 What is left out

draw.io has no shape for some parts of the picture. When the picture has any of them, `draw` names them in one line under the result, in this order:

```
starport.json → starport.svg
  layout fits, no search
  score 131 = rows 60 + length 44 + bends 20 + area 6 + labels 1
  note: draw.io: left out — signals, animation, the volume of 2 nodes
```

| Left out | What stays in draw.io |
| -------- | --------------------- |
| `signals`, `animation` — of a picture that moves | The still picture. |
| `number plates` of numbered labels and titles | The number, as the first word of the text. |
| `the volume of N nodes` | The face; the line ends on it. |
| `the corner of N nodes and M children` | The square corner. |
| `the joined outline of a fan of bands` | Each band an arrow of its own; they overlap. |
| `the rounded corners of the lanes` — of lanes and phases | Square outer corners. |
| `the rounded corners of the grid table` | Square corners. |
| `the shaped ends of N bars` — of a Gantt chart | Plain rectangles: no pointed or notched end, no wave where a bar runs off the scale. |
| `the marks of the today line` | The line without the triangles at its ends. |
| `the moving today line` — a Gantt chart without a fixed `today` | The line at the day of drawing. |

Hover is never named: draw.io has its own. Nor is the dotted underline of a relation label with a hint: draw.io shows the hint as a tooltip, nor the credit in the corner of the picture. The lines a node's text was broken into are not kept either: draw.io wraps the text in its own way.

#### 4.5.2 In draw.io

- **Move a node:** its connectors stay attached and keep their bends.
- **Re-route a connector:** *Arrange › Waypoints › Clear* drops its bends and hands it to draw.io's router.
- **Connect a new line:** the connection points of a node are the ports Genetic used.
- **Edit a text:** double-click a shape or a connector.
- **What a shape stands for:** *Edit › Edit Data* shows `genetic_kind` and `genetic_id` — the kind and the id of the spec element.
- **Save:** *File › Save* writes draw.io's own picture of the diagram into the file. The spec and the layout stay in it.

### 4.6 The look of the hints

A page may give the [hints](#223-hints) of a picture its own look by CSS variables. The picture never sets them: a variable the page does not set keeps the look of the picture's theme. Lengths are pixels of the screen, whatever the scale of the picture.

| Variable | What it sets |
| -------- | ------------ |
| `--genetic-hint-background` | The background of the hint. |
| `--genetic-hint-color` | The colour of its text. |
| `--genetic-hint-border` | Its border, as CSS `border` gives it: `2px solid #f59e0b`. |
| `--genetic-hint-radius` | The radius of its corners. |
| `--genetic-hint-shadow` | Its shadow, as CSS `box-shadow` gives it; `none` takes it away. |
| `--genetic-hint-font-family` | The font of its text. |
| `--genetic-hint-font-size` | The size of its text. |
| `--genetic-hint-max-width` | Its greatest width: a longer text wraps. |
| `--genetic-hint-padding` | The room between its border and its text. |
| `--genetic-hint-accent` | The colour of bold words, instead of the colour of the hint's node. |
| `--genetic-hint-muted` | The colour of the keys of a key-value list, of `small` and of a quote. |
| `--genetic-hint-rule` | The colour of `hr`, of the rules of a table and of the rule of a quote. |
| `--genetic-hint-tint` | The background of `code` and `pre`. |
| `--genetic-hint-mark` | The background of `mark`. |
| `--genetic-hint-code-font-family` | The font of `code` and `pre`. |

An inline picture takes them from the CSS of the page — [Inline](#42-inline). A picture in `<object>` takes them from a style the page puts into it once it has loaded:

```html
<object id="starport" type="image/svg+xml" data="starport.svg"></object>
<script>
  function restyleHints(object) {
    var doc = object.contentDocument;
    if (!doc || !doc.querySelector('svg') || doc.getElementById('page-hints')) return;
    var style = doc.createElementNS('http://www.w3.org/2000/svg', 'style');
    style.id = 'page-hints';
    style.textContent = 'svg { --genetic-hint-background: #1e1b4b; --genetic-hint-color: #fef3c7; }';
    doc.documentElement.appendChild(style);
  }
  var object = document.getElementById('starport');
  object.addEventListener('load', function () { restyleHints(object); });
  restyleHints(object);
</script>
```

The last call serves a picture that loaded before the script ran; the id keeps the style from going in twice. A copy put in by a theme switch needs the same call.


Beyond the variables, a page restyles the tags of a hint by its own CSS on `.genetic-hint` and the tags inside it — an inline picture from the page's style sheet, a picture in `<object>` from the style the page puts into it:

```css
.genetic-hint h4 { text-transform: uppercase; letter-spacing: 0.04em; }
.genetic-hint dl { grid-template-columns: 7em auto; }
.genetic-hint dt { font-style: italic; }
```

The picture styles every tag under `.genetic-hint`; a key-value list is a CSS grid of two columns. The page's own rules for bare tags — `h2 { … }`, `table { … }` — reach the hints of an inline picture too, where they are more specific or come later; a page that styles bare tags restyles them under `.genetic-hint` as it wants them there.

## 5. Project settings

What the diagrams of one project share lies beside them: a legend title, a default style, node types, tags, brand icons, node pictures. None of it needs a change of code or a rebuild: the binary reads it from disk on every run.

| What                                   | What it is                                                         | What for                                                               |
| -------------------------------------- | ------------------------------------------------------------------ | ---------------------------------------------------------------------- |
| [`genetic.toml`](#51-the-project-folder) | The settings of the project: `font_optimization`, `[legend]`, `[style]`, `[types.<name>]`, `[tags.<id>]`, `[picture]`. | The font of a picture, the legend title, the default `style` of every diagram, node types and tags of the project; every picture a draw.io diagram; pictures without the credit. |
| [Brands](#52-brands)                   | Product logos in `brands/`, with an optional dictionary `brands.json`. | The `brand` field of a node or a type: the product is recognized at a glance. |
| [Types](#53-types)                     | Types in `node.types.toml` of the engine and in `genetic.toml`. | The `type` field of any element: colour, icon, legend label and any other value. |
| [Pictures](#54-pictures)               | Drawings in `pictures/`.                                           | The `picture` field of a node: a large drawing beside the text.        |

### 5.1 The project folder

```text
diagrams/
  genetic.toml        the font, the legend title, the default style, node types, tags, draw.io, the credit
  brands/             brand icons of the project, with brands.json
  pictures/           node pictures
  starport.json
  starport.svg
```

```toml
[legend]
title = "Starport systems"

[style]
animation = "on"
face = "lit"

[types.backend]
legend = "Port service"

[types.ledger]
legend = "Ledger"
light = { fill = "#fef3c7", stroke = "#b45309" }
dark = { fill = "rgba(120, 53, 15, 0.4)", stroke = "#fbbf24" }

[tags.public]
label = "public"
description = "reachable from ships on approach"

[tags.night]
picture = "night-watch"
description = "runs through the night watch"
hint = "The night watch is two operators.\n\nA call after <b>22:00</b> waits for the morning unless the port is on alert."

[picture]
drawio = true
```

**Rules**

- **Where.** Each of `genetic.toml`, `brands/` and `pictures/` is looked for beside the picture the command writes — the `--out` folder, the folder of the spec by default —, then beside the spec. The first place that has it gives it; each of the three is looked for on its own. With `genetic draw diagrams/starport.json --out site/`, a `site/genetic.toml` wins over `diagrams/genetic.toml`, while `pictures/` may still come from `diagrams/`. So a spec drawn into another folder may look different, and a spec taken out of a picture needs the settings of its project to draw the same.
- **`font_optimization = false`** — a line at the top of the file, before the sections: every picture carries the whole Latin and Cyrillic font instead of the characters it draws, a few dozen KB more. For a project that edits the text of its pictures by hand. Only the picture changes.
- **`[legend] title`** — the title of the legend, `Legend` by default.
- **`[style]`** — the default [`style`](#210-style) of every diagram, under the spec's own: a key the spec sets wins. A key a kind does not take is left out for it: `activations` outside a sequence, `animation` in a Gantt chart.
- **`[types.<name>]`** — types by the rules of a spec's [`types`](#25-types): over the engine's types and under the spec's. A known type takes the fields named and keeps the rest; a new type needs nothing. A section is `[types.<name>]` here, `[<name>]` in the engine's `node.types.toml`. An `icon` path starts at the folder of `genetic.toml`.
- **`[tags.<id>]`** — a tag of every diagram of the project, the key of the section its id, with the fields of a [tag](#29-tags) of a spec: `label`, `description`, `color`, `picture` (a file of `pictures/`), `hint` (a TOML string: `"\n\n"` between paragraphs) — [Hints](#223-hints). How they join the tags of a spec — [Tags](#29-tags).
- **`[picture] drawio`** — `true`: every picture of the project is also a draw.io diagram, as with `--drawio` — [draw.io](#45-drawio); `false`, the default: none is. No option turns it off for one run: draw a picture without the diagram from a copy of the spec outside the project.
- **`[picture] credit`** — `false`: no picture of the project carries the credit in its bottom-right corner — [Legend](#252-legend), and a picture where the credit took a line of its own is that line shorter; `true`, the default: every picture does.
- Every section is optional. An unknown section or key is an error, as in `style`.
- A change of `genetic.toml` acts as the same change in the spec: drawn at once, or searched from the old layout — [When the layout fits](#311-when-the-layout-fits).

**Advice**

- **Translate the legend here,** and **name a type the way your project does:** `[types.backend] legend = "Port service"`, in one place for every diagram.
- **Put a default `style` here** — signals on, a lit face — and leave `style` out of the specs but where one diagram differs.

### 5.2 Brands

A brand is a logo file `<name>.svg` or `<name>.png` with an entry in a dictionary `brands.json`. The engine has its own in `assets/brands/`; a project adds its own in `brands/` beside its diagrams, and they come first.

*The file `brands/brands.json`:*

```json
{ "brands": [
  { "icon": "apache-kafka", "file": "apache-kafka.svg", "keywords": ["Kafka"] }
] }
```

| Field      | Meaning                                                                                   |
| ---------- | ----------------------------------------------------------------------------------------- |
| `icon`     | The name of the brand: the file name without extension, which `brand` in a spec may name too. |
| `file`     | The file beside the dictionary.                                                           |
| `keywords` | The words in a product name that point to the brand.                                     |

A node, a child or a type names the logo in `brand`, by the product or by the file:

*The field `nodes` of the spec:*

```json
"nodes": [
  { "id": "db", "name": "Freight ledger", "type": "database", "brand": "PostgreSQL 16" },
  { "id": "bus", "name": "Port beacon", "type": "messagebus", "brand": "apache-kafka" }
]
```

**Rules**

- **`brand`** is a product name or a file name. Its logo is the one of the longest keyword found in it as a whole word, case ignored — the project's dictionary first, then the engine's; else a file named as the brand in lower case, its spaces turned to hyphens — the project's `brands/` first, then the engine's. Not found: the node is drawn without a logo, with an advice.
- **`icon`** is the small mark of a type, an `.svg` file. An `icon` of a node or a child that is not an `.svg` file names a logo by its file name, as older specs do: it is drawn, with an advice to write it as `brand`; with `brand` given too, it wins, with an advice.
- A `brands/` folder without `brands.json` gives its files to `brand` by the file name.

**Advice**

- **Prefer `brand`** — "PostgreSQL 16", "Apache Kafka 3.7": the spec says the product, and the engine finds the logo.
- **Take an SVG** — [Simple Icons](https://simpleicons.org) has most products — or a small square PNG, 64 × 64: the whole file goes into every picture that uses it.
- **Name the brand as the product is written,** in lower case with hyphens: `apache-kafka`, `postgresql`. **Give every file its keywords** in `brands.json`.
- Logos are trademarks of their owners: see `THIRD_PARTY_NOTICES.md`.

### 5.3 Types

The standard types are sections of `node.types.toml` in the engine folder; a project adds and changes types in `[types.<name>]` of its [`genetic.toml`](#51-the-project-folder). Both follow the rules of [Types](#25-types): a type names its types in `type`, sets any attribute, and a later layer changes only the fields it names. The comment above a section says what the type is for.


A library of a project in its `genetic.toml`:

```toml
[types.postgres]
type = "database"
brand = "PostgreSQL 16"
technology = "PostgreSQL"

[types.proposed]
line = "dashed"

[types.database]
light = { stroke = "#0e7490" }
```

A standard type in the engine's `node.types.toml` — a section `[<name>]`, not `[types.<name>]`:

```toml
# A running process: a service, a worker, a pipeline.
[backend]
order = 2
legend = "Service"
icon = "assets/icons/backend.svg"
light = { fill = "rgba(52, 211, 153, 0.18)", stroke = "#059669" }
dark = { fill = "rgba(6, 78, 59, 0.4)", stroke = "#34d399" }
```

**Rules**

- A type of `node.types.toml` needs `order`, `legend`, `icon`, `light` and `dark`. A type of `genetic.toml` or of a spec needs nothing: one that gets no colours, neither its own nor from its types, is drawn in the colours of `backend`; without `legend` it adds no legend item — [Legend](#252-legend).
- In the icon, lines take the stroke colour of the type, and elements with the class `sigil-fill` are filled with it.

**Advice**

- **A type of one project, a translated legend, another icon, a product and its logo** go into the project's `genetic.toml`: the engine folder stays untouched.
- **Name a project's type apart from the engine's:** a type of an engine id — `critical`, `planned`, `table` — changes the engine's type, not a new one.
- **Start the icon from a copy** of one in `assets/icons/`, and **take a hue no other type uses.**
- **A type meant for frames takes a low `fill`:** nested frames add their tints up.
- **Write the comment:** it is the documentation of the type.

### 5.4 Pictures

A picture is a drawing, a file `pictures/<name>.svg` of the [project folder](#51-the-project-folder) — beside the SVG the command writes, else beside the spec; `<name>` is the value of `picture` in the spec. The examples keep theirs in [`examples/pictures/`](examples/pictures/). The markup of the file goes into the diagram as it is, scaled into a square in the left part of the node — or beside a title or a tag label —, so the file must be written to live inside a diagram — and inside a page that holds several diagrams. A picture stands for the icon of the type: a node or a title with a picture shows no type icon, and keeps the colours of its type.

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
- A changed file of `pictures/` reaches the diagrams at their next `draw`, without a search. A picture never makes a node taller; the nodes get wider only when the text no longer fits beside it.

**Advice**

- **Let an agent draw it:** give it this section as the brief and say what to draw; then look at the picture in both themes.
- **Draw for a small size:** the picture is shown about 44 px high, next to small text. Draw to the edges of the view box, in lines about 1.5 units wide, with two line colours and one accent: `--text` for the outline, `--text-muted` for the details, the accent for what moves.
- **Start from a copy** of a file in [`examples/pictures/`](examples/pictures/): they follow these rules.

## 6. Recipes

A recipe is a common diagram: the question it answers, the kind of diagram and the means it takes, an example, and what goes on it. Take the one whose question is yours; write its elements by section 2. Its Composition names only what is particular to it.

| Recipe | The question | Kind | Means it may take | Picture |
| ------ | ------------ | ---- | ----- | ------- |
| [6.1 System overview](#61-system-overview) | What does the system consist of, and what does it work with? | architecture | containers, main path | [20](examples.md#20-architecture-a-starport-cargo-exchange) |
| [6.2 Scenario](#62-scenario) | What takes part in one case, and what passes between the parts? | architecture | main path | [4](examples.md#4-the-main-story) |
| [6.3 Exchange step by step](#63-exchange-step-by-step) | In which order do the parts talk, what comes back, what if not? | sequence | blocks of steps | [22](examples.md#22-sequence-a-crate-leaves-the-starport) |
| [6.4 Lifecycle](#64-lifecycle) | Which states does one thing pass through? | architecture | main path, flow | — |
| [6.5 Data flow](#65-data-flow) | Who writes the data, where does it rest, who reads it? | architecture | fans | — |
| [6.6 Data model](#66-data-model) | Which entities are kept, and how do they refer to each other? | architecture | tables, ER relation types | [21](examples.md#21-data-model-the-freight-ledger) |
| [6.7 Deployment](#67-deployment) | What runs where? | architecture | tables, containers | — |
| [6.8 Process](#68-process) | Who does which step, and when? | architecture | grid | [24](examples.md#24-process-a-freighter-unloads) |
| [6.9 Decision flow](#69-decision-flow) | Which way does a case go at each question? | architecture | main path | — |
| [6.10 Story map](#610-story-map) | What does a user do, stage by stage, and what does the product give at each? | architecture | grid | — |
| [6.11 Hierarchy](#611-hierarchy) | What is part of what? | architecture | strict flows, fans | [16](examples.md#strict-rows-and-columns) |
| [6.12 Template of parts](#612-template-of-parts) | How does a known template fill in? | architecture | areas of a grid | [17](examples.md#a-canvas) |
| [6.13 Map of scenarios](#613-map-of-scenarios) | Which scenarios does a system run, and what starts each? | architecture | containers, main path | — |
| [6.14 Planned change](#614-planned-change) | What changes, and what stays? | architecture | types | — |
| [6.15 Roadmap](#615-roadmap) | What is done when, and what is late? | gantt | groups, milestones | [23](examples.md#23-gantt-chart-the-refit-of-a-starport) |

### 6.1 System overview

*What does the system consist of, and what does it work with?* The first diagram of a system, the one a reader opens before any other. For only the parts one case touches take [6.2](#62-scenario); for what runs on which host, [6.7](#67-deployment); for the scenarios it runs, [6.13](#613-map-of-scenarios).

**Composition**

- The parts of the system — interfaces, services, stores, queues — in a frame of the system; around it, the people who use it and the outside systems it works with.
- A store is one node for the whole store, not a node per table.
- The main story is the one case the system exists for.
- A part with an inside of its own links to its own diagram, with a cut corner.

```json
{
  "nodes": [
    { "id": "captain", "name": "Captain", "description": "books freight for a ship", "type": "person" },
    { "id": "console", "name": "Captain's console", "description": "booking and tracking", "type": "frontend", "href": "console.svg", "corner": "auto" },
    { "id": "dock", "name": "Dock control", "description": "validates bookings", "type": "backend", "href": "dock.svg", "corner": "auto" },
    { "id": "ledger", "name": "Freight ledger", "description": "bookings and manifests", "type": "database", "brand": "PostgreSQL" },
    { "id": "customs", "name": "Customs office", "description": "clears the cargo", "type": "external" }
  ],
  "containers": [{ "id": "port", "label": "Starport", "contains": ["console", "dock", "ledger"] }],
  "relations": [
    { "from": "captain", "to": "console", "label": "1. books a berth", "role": "main" },
    { "from": "console", "to": "dock", "label": "2. sends the booking", "role": "main" },
    { "from": "dock", "to": "ledger", "label": "3. stores the booking", "role": "main" },
    { "from": "dock", "to": "customs", "label": "declares the cargo" }
  ]
}
```

### 6.2 Scenario

*What takes part in one case, and what passes between the parts?* The path of the data of one case, from its input to its result. For the order of calls and answers take [6.3](#63-exchange-step-by-step); for data with no single case, [6.5](#65-data-flow).

**Composition**

- Only the parts the case itself reads, writes, calls or checks. Who prepared its input earlier and who uses its result later stay off.
- The path starts at the nearest input — a topic, a table, a route of an API — and ends at the nearest output.
- A piece of data by its real name — the table, the topic, the file —, never "the result" or "the values".
- A processing step — a `step` node — only where an arrow cannot show the logic: it takes data from several parts, does one clear operation and hands the result on. Zero to three of them.
- A `condition` or an `exception` only where the path is unclear without it.

```json
{
  "nodes": [
    { "id": "booked", "name": "freight.booked", "type": "messagebus" },
    { "id": "planner", "name": "Berth planner", "type": "backend" },
    { "id": "berths", "name": "berths", "type": "table" },
    { "id": "assigned", "name": "freight.assigned", "type": "messagebus" }
  ],
  "relations": [
    { "from": "booked", "to": "planner", "label": "1. new bookings", "role": "main" },
    { "from": "berths", "to": "planner", "label": "free berths" },
    { "from": "planner", "to": "assigned", "label": "2. assigned berths", "role": "main" }
  ]
}
```

**Advice**

- **Test each node:** remove it in thought; if the story loses nothing, drop it. Past about sixteen nodes, or five relations more than nodes, split the scenario.
- **Alike outputs into one node:** three operations that write to one topic of errors are three relations into one node; they gather into one trunk by themselves.

### 6.3 Exchange step by step

*In which order do the parts talk, what comes back, what if not?* One exchange in time, as a [sequence](#212-sequence); its branches and repeats are [blocks of steps](#241-blocks-of-steps). For a story that jumps between its steps take [6.2](#62-scenario).

**Composition**

- **Participants:** two to six, ordered by their first call, the one who starts on the left; those who talk most stand side by side. Parts the story does not tell apart are one participant.
- **Steps:** in the order of time; a call named by its action, up to about 25 characters — "reserves hold space" —, so that it fits its arrow. A long method name goes to the hint.
- **Answers:** dashed, named by what comes back — "booking confirmed". An answer worth seeing but not worth a step is a `reply` on the call — "booking number"; an "ok" after every call is left out.
- **Work inside a participant** — a check, a choice — is a relation from it to itself.
- **A topic or a queue the system has** is a participant of its own — `messagebus` —: an event goes to it, and from it to every reader.
- **A store is a participant only if its answer matters:** a write nobody waits for is a note in the hint of the step.
- **Branches, conditions, repeats and failures** are [blocks of steps](#241-blocks-of-steps).
- A dozen steps; two dozen at most. A longer exchange is two diagrams: the main path and the failures, or the request and the work behind it.
- Signals on: the dots walk the steps in order.

```json
{
  "kind": "sequence",
  "nodes": [
    { "id": "console", "name": "Captain's console", "type": "frontend" },
    { "id": "orders", "name": "Freight orders", "type": "backend" },
    { "id": "ledger", "name": "Freight ledger", "type": "database" },
    { "id": "bus", "name": "freight.booked", "type": "messagebus" }
  ],
  "relations": [
    { "from": "console", "to": "orders", "label": "books freight", "signal": "booking" },
    { "from": "orders", "to": "orders", "label": "checks the hull class" },
    { "from": "orders", "to": "ledger", "label": "reserves hold space", "reply": "booking number",
      "hint": "<code>INSERT INTO bookings</code>; the number comes back at once." },
    { "from": "orders", "to": "bus", "label": "announces the booking", "signal": "booking" },
    { "from": "orders", "to": "console", "label": "booking confirmed", "line": "dashed", "signal": "receipt" }
  ],
  "style": { "animation": "on" }
}
```

**Advice**

- **Write no `activate` or `deactivate` at first.** A request with its answer, a chain of calls and an `alt` with an answer in each branch come out right. Correct only a bar that is wrong: a callback — the callee calls its caller before it answers; a notification nobody answers; a node that has answered and later sends something new; an answer in parts — [Relations](#23-relations).

### 6.4 Lifecycle

*Which states does one thing pass through?* An order, a booking, a ticket, and what moves it from state to state. For the questions a case meets on its way take [6.9](#69-decision-flow).

**Composition**

- A state is a node of a project type made of `step` — `state` here —, named as in the source, its description what the state means; a state of failure is an `exception`.
- A transition is a relation labelled with the event that makes it. A way back to an earlier state is a relation too.
- The path a thing normally takes is the main path, with a `left-to-right` flow along it: a lifecycle is a chain, and the flow keeps its order from left to right.
- The thing is a frame around its states, without a type: no standard type is a state machine. What acts on it — a service, a person — stands outside, with a relation to the state it acts on.

```json
{
  "types": { "state": { "type": "step", "legend": "State" } },
  "nodes": [
    { "id": "booked", "name": "Booked", "description": "a berth is held", "type": "state" },
    { "id": "loaded", "name": "Loaded", "description": "the crate is aboard", "type": "state" },
    { "id": "launched", "name": "Launched", "description": "the ship has left", "type": "state" },
    { "id": "refused", "name": "Refused", "description": "customs stopped it", "type": "exception" },
    { "id": "gate", "name": "Customs gate", "description": "scans every crate", "type": "security" }
  ],
  "containers": [{ "id": "crate", "label": "Crate", "contains": ["booked", "loaded", "launched", "refused"] }],
  "relations": [
    { "from": "booked", "to": "loaded", "label": "1. loaded aboard", "role": "main" },
    { "from": "loaded", "to": "launched", "label": "2. ship departs", "role": "main" },
    { "from": "booked", "to": "refused", "label": "fails the scan" },
    { "from": "gate", "to": "booked", "label": "scans the crate" }
  ],
  "flows": [{ "id": "path", "kind": "left-to-right", "items": ["booked", "loaded", "launched"] }]
}
```

### 6.5 Data flow

*Who writes the data, where does it rest, who reads it?* A pipeline, an export, the topics of an event-driven system. For the data of one case take [6.2](#62-scenario); for what the data consists of, [6.6](#66-data-model).

**Composition**

- The writers, the stores and topics, the readers. Every label names the data — "bookings", "nightly manifest" —, never a call; `technology` names the transport or the format.
- A topic read by many is a [fan](#28-fans) from the topic, labelled once.
- No main path unless the source names one: the arrows of data already read from the writers to the readers.

```json
{
  "nodes": [
    { "id": "dock", "name": "Dock control", "type": "backend" },
    { "id": "events", "name": "Freight events", "type": "messagebus" },
    { "id": "ledger", "name": "Freight ledger", "type": "database" },
    { "id": "mail", "name": "Captain's mail", "type": "backend" },
    { "id": "report", "name": "Nightly manifest", "type": "file" }
  ],
  "relations": [
    { "from": "dock", "to": "events", "label": "bookings", "technology": "Kafka" },
    { "from": "events", "to": "ledger", "fan": "readers" },
    { "from": "events", "to": "mail", "fan": "readers" },
    { "from": "ledger", "to": "report", "label": "the day's cargo", "technology": "CSV" }
  ],
  "fans": [{ "id": "readers", "label": "bookings" }]
}
```

### 6.6 Data model

*Which entities are kept, and how do they refer to each other?* For where the data goes take [6.5](#65-data-flow).

**Composition**

- A node per entity, of the type by what the entity is: a table or a collection — `table`; an event or a command of a stream — `message`; a topic or a queue — `messagebus`; a file, an export, a document — `file`. Its name as in the code.
- Every entity has a [table](#221-tables) of its keys, its references and the fields that explain it: name, type, key mark; a dozen rows at most.
- A relation per reference, from the entity referred to towards the one that refers, with a verb for a label — "has", "places", "is paid by" — and an [ER relation type](#232-er-relation-types) for the cardinality.
- Several stores on one diagram: one frame per store, of the type `database`, named by the store.

```json
{
  "nodes": [
    { "id": "captain", "name": "captain", "type": "table", "table": [["<b>id</b>", "uuid", "PK"], ["name", "text"]] },
    { "id": "ship", "name": "ship", "type": "table", "table": [["<b>id</b>", "uuid", "PK"], ["captain_id", "uuid", "FK"], ["call_sign", "text", "UQ"]] }
  ],
  "relations": [
    { "from": "captain", "to": "ship", "label": "commands", "type": "er-1-0n" }
  ]
}
```

### 6.7 Deployment

*What runs where?* Hosts, clusters and networks, and the services on them. For what the parts do together take [6.1](#61-system-overview).

**Composition**

- A node per host, pod or managed service, of a project type made of `cloud` — `host` here; a table row per service on it — name, port, protocol. A table, not children: the services are cells of one list, not parts with a type and a link of their own.
- Frames for the networks, the zones and the clusters.
- A relation for the traffic between the hosts, the protocol and the port in `technology`.

```json
{
  "types": { "host": { "type": "cloud", "legend": "Host" } },
  "nodes": [
    { "id": "edge", "name": "Edge host", "type": "host", "table": [["gateway", ":443", "HTTPS"]] },
    { "id": "app", "name": "App host", "type": "host", "table": [["dock control", ":8080", "HTTP"], ["loader droids", "—", "AMQP"]] },
    { "id": "db", "name": "Ledger host", "type": "host", "table": [["postgres", ":5432", "SQL"]] }
  ],
  "containers": [{ "id": "inner", "label": "Inner network", "contains": ["app", "db"] }],
  "relations": [
    { "from": "edge", "to": "app", "label": "forwards the calls", "technology": "HTTP :8080" },
    { "from": "app", "to": "db", "label": "stores the bookings", "technology": "SQL :5432" }
  ]
}
```

### 6.8 Process

*Who does which step, and when?* A process across actors, through stages, or both — a [grid](#27-grid). For the questions of a case without actors take [6.9](#69-decision-flow); for what a product gives its user, [6.10](#610-story-map).

**Composition**

- Rows for the actors — people, teams, systems —, columns for the stages.
- A step is a `step` node named by its action; a question a `condition`; a way off the path an `exception`; another process called as one step a `subscenario`.

```json
{
  "grid": {
    "rows": [ { "id": "crew", "label": "Ship's crew", "type": "person" }, { "id": "port", "label": "Port systems", "type": "backend" } ],
    "columns": [ { "id": "dock", "label": "1. Dock" }, { "id": "unload", "label": "2. Unload" } ]
  },
  "nodes": [
    { "id": "request", "name": "Requests a berth", "type": "step", "row": "crew", "column": "dock" },
    { "id": "assign", "name": "Assigns a berth", "type": "step", "row": "port", "column": "dock" },
    { "id": "crane", "name": "Cranes the crates", "type": "step", "row": "port", "column": "unload" }
  ],
  "relations": [
    { "from": "request", "to": "assign", "label": "1. berth request", "role": "main" },
    { "from": "assign", "to": "crane", "label": "2. berth number", "role": "main" }
  ]
}
```

### 6.9 Decision flow

*Which way does a case go at each question?* A flowchart without actors. With actors or stages take [6.8](#68-process).

**Composition**

- A question is a `condition` named as a question; an end off the normal way an `exception`; the rest are steps, as in [6.8](#68-process).
- Every exit of a question is a relation labelled with its answer: "yes", "no", "over the limit".
- The normal way is the main path; the other exits stay without numbers.

```json
{
  "nodes": [
    { "id": "arrive", "name": "Ship arrives", "type": "step" },
    { "id": "cleared", "name": "Cleared by customs?", "type": "condition" },
    { "id": "dock", "name": "Docks at a berth", "type": "step" },
    { "id": "hold", "name": "Held at the gate", "type": "exception" }
  ],
  "relations": [
    { "from": "arrive", "to": "cleared", "label": "1. asks for clearance", "role": "main" },
    { "from": "cleared", "to": "dock", "label": "2. yes", "role": "main" },
    { "from": "cleared", "to": "hold", "label": "no" }
  ]
}
```

### 6.10 Story map

*What does a user do, stage by stage, and what does the product give at each?* A map of the product for its owner. For who does which step take [6.8](#68-process).

**Composition**

- Columns for the stages of the user's way, in their order, numbered, of the type `stage`.
- A node for what the product gives at a stage: a goal of the user — a `story`; a group of goals — an `epic`; each in the column of its stage.
- Rows when the map plans: a row per release, the released one first.
- A relation only where one goal prepares another, labelled with the result it hands on: "a berth is held".

```json
{
  "grid": {
    "columns": [ { "id": "find", "label": "1. Find a berth", "type": "stage" }, { "id": "book", "label": "2. Book", "type": "stage" }, { "id": "track", "label": "3. Track", "type": "stage" } ],
    "rows": [ { "id": "now", "label": "Released" }, { "id": "next", "label": "Next release" } ]
  },
  "nodes": [
    { "id": "search", "name": "Search by hull class", "type": "story", "row": "now", "column": "find" },
    { "id": "pay", "name": "Pay in credits", "type": "story", "row": "now", "column": "book" },
    { "id": "alerts", "name": "Arrival alerts", "type": "story", "row": "next", "column": "track" }
  ]
}
```

### 6.11 Hierarchy

*What is part of what?* An organisation, a tree of folders, a catalogue — a tree of [strict flows](#26-flows). For parts that only group, without levels, take containers.

**Composition**

- The root over the first level: a `column` flow from the root to the first part below it.
- The first level in a `row` flow; under each of its parts, a `column` flow of that part's own parts. A part takes the room of all that hangs on it.
- A fan from each part with several parts to them; a single part takes a plain relation. Every relation means "consists of", so the relations go without labels.

```json
{
  "types": { "unit": { "legend": "Unit" } },
  "nodes": [
    { "id": "port", "name": "Starport", "type": "unit" },
    { "id": "fleet", "name": "Fleet", "type": "unit" },
    { "id": "supply", "name": "Supply", "type": "unit" },
    { "id": "wing", "name": "Escort wing", "type": "unit" },
    { "id": "gunnery", "name": "Gunnery", "type": "unit" },
    { "id": "depot", "name": "Fuel depot", "type": "unit" }
  ],
  "relations": [
    { "from": "port", "to": "fleet", "fan": "port_parts" },
    { "from": "port", "to": "supply", "fan": "port_parts" },
    { "from": "fleet", "to": "wing", "fan": "fleet_parts" },
    { "from": "fleet", "to": "gunnery", "fan": "fleet_parts" },
    { "from": "supply", "to": "depot" }
  ],
  "fans": [{ "id": "port_parts" }, { "id": "fleet_parts" }],
  "flows": [
    { "id": "root", "kind": "column", "items": ["port", "fleet"] },
    { "id": "level", "kind": "row", "items": ["fleet", "supply"] },
    { "id": "fleet_under", "kind": "column", "items": ["fleet", "wing", "gunnery"] },
    { "id": "supply_under", "kind": "column", "items": ["supply", "depot"] }
  ]
}
```

### 6.12 Template of parts

*How does a known template fill in?* A canvas of a business model, a plan of a floor, the blocks of a standard architecture — [areas](#273-areas) of a grid. For a process take [6.8](#68-process).

**Composition**

- The template as an `area_map`: one area per part, the parts where the template puts them.
- The nodes in the areas of their parts; every part holds at least one.
- Relations only where one part feeds another.

```json
{
  "types": { "item": { "legend": false } },
  "grid": {
    "area_map": [
      "Partners [Value offered] Customers",
      "Costs    Costs           Revenue"
    ]
  },
  "nodes": [
    { "id": "yards", "name": "Orbital yards", "type": "item", "area": "Partners" },
    { "id": "berth", "name": "A berth in a day", "type": "item", "area": "Value offered" },
    { "id": "captains", "name": "Free captains", "type": "item", "area": "Customers" },
    { "id": "fuel", "name": "Fuel", "type": "item", "area": "Costs" },
    { "id": "fees", "name": "Berth fees", "type": "item", "area": "Revenue" }
  ]
}
```

### 6.13 Map of scenarios

*Which scenarios does a system run, and what starts each?* A timer, a person, an event, another scenario. For the parts of the system take [6.1](#61-system-overview); for one scenario inside, [6.2](#62-scenario).

**Composition**

- A scenario is a `subscenario` node inside the frame of its system, linked to its own diagram with a cut corner.
- What starts a scenario stands outside the frame: a person — `person`; a timer, an event, a neighbour system — `external`.
- A relation says that one scenario starts another or hands it its result, labelled with what passes.
- The main path is the chain the system exists for; a fan where one scenario starts several alike.

```json
{
  "nodes": [
    { "id": "timer", "name": "Night timer", "type": "external" },
    { "id": "plan", "name": "Plans the berths", "type": "subscenario", "href": "plan-berths.svg", "corner": "auto" },
    { "id": "notify", "name": "Notifies the captains", "type": "subscenario", "href": "notify.svg", "corner": "auto" }
  ],
  "containers": [{ "id": "dock", "label": "Dock control", "type": "backend", "contains": ["plan", "notify"] }],
  "relations": [
    { "from": "timer", "to": "plan", "label": "1. starts at midnight", "role": "main" },
    { "from": "plan", "to": "notify", "label": "2. the berth plan", "role": "main" }
  ]
}
```

### 6.14 Planned change

*What changes, and what stays?* A system on its way: what is added, what goes, and what stays around them.

**Composition**

- What is planned takes a type that sets a dashed line, laid over its own type; what goes, a type that sets a dotted line. Both have a legend label, so the reader learns the dashes from the legend.
- A relation of a planned node is planned too: one that leaves it takes its line by itself — [Types](#25-types); one that comes to it names the type.
- A project with many such diagrams keeps `proposed` and `retired` in `genetic.toml`.

```json
{
  "types": {
    "proposed": { "line": "dashed", "legend": "Planned" },
    "retired":  { "line": "dotted", "legend": "Retired" }
  },
  "nodes": [
    { "id": "dock", "name": "Dock control", "type": "backend" },
    { "id": "planner", "name": "Berth planner", "type": ["backend", "proposed"] },
    { "id": "sheets", "name": "Berth sheets", "type": ["file", "retired"] }
  ],
  "relations": [
    { "from": "dock", "to": "planner", "label": "asks for a berth", "type": "proposed" },
    { "from": "sheets", "to": "dock", "label": "berth list" }
  ]
}
```

### 6.15 Roadmap

*What is done when, and what is late?* A [Gantt chart](#213-gantt-chart) of a plan of work across teams.

**Composition**

- A group per team or per stream of work, two to five of them.
- Works with their days and status; a milestone for each release or date that matters.
- A hint on a work that needs one: why it is late, what it waits for, its key in a tracker.

```json
{
  "kind": "gantt",
  "scale": [
    { "start": "2026-01-01", "end": "2026-12-31", "unit": "months" },
    { "start": "2027-01-01", "end": "2027-12-31", "unit": "halves" }
  ],
  "nodes": [
    { "id": "survey", "name": "Hull survey of the outer docks", "start": "2026-03-02", "end": "2026-04-30", "type": "done" },
    { "id": "drive", "name": "Overhaul of the jump drives", "start": "2026-05-04", "end": "2026-06-30", "type": "off-track", "progress": 40,
      "hint": "Late by three weeks: the coils come from the outer yards.\n\n<code>REFIT-112</code>" },
    { "id": "berths", "name": "New berths of the north pier", "start": "2026-04-06", "end": "2026-05-29", "type": "on-track" },
    { "id": "season", "name": "Fleet ready for the season", "start": "2027-03-01" }
  ],
  "containers": [
    { "id": "ships", "label": "Ship crews", "contains": ["survey", "drive"] },
    { "id": "piers", "label": "Pier works", "contains": ["berths", "season"] }
  ]
}
```

**Advice**

- **The unit follows the precision of the dates:** months for dates known to the month, weeks or days only for dates known so well.
- **`progress` only with a stated basis** — the works done of the works planned — never a guess.
- **No relations:** what a work waits for goes into its hint — [Gantt chart](#213-gantt-chart).
