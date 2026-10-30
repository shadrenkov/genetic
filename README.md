# Genetic

**Describe your system in JSON — get a clean architecture diagram.** No dragging boxes, no fighting with arrows: you list the parts and how they talk, Genetic finds the layout.

![A starport cargo exchange drawn by Genetic](docs/examples/18-shop.svg)

To see it live, open `docs/examples.html` from a copy of the repository: signals drift along the lines, and a node or a line answers the pointer.

## Why Genetic

- **You write what, not where.** Nodes, containers and relations — Genetic places the boxes, routes every line around them and puts labels where they fit.
- **Readable by default.** Main relations run left to right, lines avoid crossings, fans share one trunk, nested frames never collide.
- **Diagrams live in git.** A spec is a small JSON file: review it in a pull request, generate it from code, keep it next to the docs.
- **One file to share.** The output is a single light SVG with the font, icons, light and dark themes, links and hover highlighting built in.
- **It shows what happens.** Switch the signals on, and dots drift along every line and carry the words you give them — a booking out, a receipt back; a line that needs explaining opens a hint under the pointer.
- **Stable between edits.** Pass the previous layout and nodes stay where readers expect them.

## Get started

You need [Rust](https://www.rust-lang.org/tools/install).

```sh
cargo build --release
```

The binary is `target/release/genetic`. Keep it inside this folder, or point it here with `--home`: it reads node types and icons from `node.types.toml` and `assets/`.

## Draw your first diagram

Save this as `starport.json`:

```json
{
  "title": "My starport",
  "nodes": [
    { "id": "web", "name": "Captain's console", "description": "cargo listings, booking and tracking for captains", "type": "frontend", "icon": "react" },
    { "id": "api", "name": "Dock control", "description": "validates bookings and hands long work to the loader droids", "type": "backend", "icon": "go" },
    { "id": "worker", "name": "Loader droids", "description": "move containers and print manifests", "type": "backend" },
    { "id": "db", "name": "Freight ledger", "description": "bookings, ships and manifests", "type": "database", "icon": "postgresql" },
    { "id": "cache", "name": "Fee cache", "description": "current docking fees", "type": "database", "icon": "redis" }
  ],
  "containers": [
    { "id": "app", "label": "Starport", "contains": ["api", "worker"] },
    { "id": "data", "label": "Archives", "contains": ["db", "cache"] }
  ],
  "relations": [
    { "from": "web", "to": "api", "label": "books a berth and tracks the cargo", "technology": "HTTPS", "role": "main" },
    { "from": "api", "to": "worker", "label": "queues loading jobs" },
    { "from": "api", "to": "cache", "label": "reads current docking fees" },
    { "from": "worker", "to": "db", "label": "writes manifests and loading status", "technology": "SQL" }
  ]
}
```

Run:

```sh
genetic draw starport.json
```

A few seconds later you have `starport.svg`:

![Containers example](docs/examples/06-containers.svg)

One file: the picture carries its spec and the layout the search found. After editing texts, redraw instantly without a new search — the layout comes from the picture:

```sh
genetic redraw starport.json
```

After changing the structure, search again: the same command keeps the familiar arrangement, since it starts from the layout of the picture already there (`--fresh` asks for a new one):

```sh
genetic draw starport.json
```

Lost the spec, got only the picture? Take it back out:

```sh
genetic spec starport.svg --out starport.json
```

## Draw a sequence

The same parts, one exchange in time. Add `"kind": "sequence"`: the nodes stand in a row in the order of `nodes`, and the relations become arrows, top to bottom in the order of `relations`. A container that lists relations by `id` frames them as a block of steps — here an `alt` with two branches:

```json
{
  "title": "A captain books a berth",
  "kind": "sequence",
  "style": { "animation": "on" },
  "nodes": [
    { "id": "captain", "name": "Captain", "type": "person" },
    { "id": "web", "name": "Captain's console", "type": "frontend", "icon": "react" },
    { "id": "api", "name": "Dock control", "type": "backend", "icon": "go" },
    { "id": "db", "name": "Freight ledger", "type": "database", "icon": "postgresql" }
  ],
  "containers": [
    { "id": "berth", "label": "alt: a berth is free", "type": "condition", "contains": ["free", "busy"] },
    { "id": "free", "label": "free", "type": "condition", "contains": ["hold", "booked"] },
    { "id": "busy", "label": "all berths taken", "type": "exception", "contains": ["refused"] }
  ],
  "relations": [
    { "from": "captain", "to": "web", "label": "picks a berth and a date", "signal": "date" },
    { "from": "web", "to": "api", "label": "books the berth", "technology": "HTTPS", "signal": "booking" },
    { "from": "api", "to": "api", "label": "checks the ship's papers" },
    { "from": "api", "to": "db", "label": "looks for a free berth", "technology": "SQL" },
    { "id": "hold", "from": "db", "to": "api", "label": "berth 7 is held", "line": "dashed", "signal": "berth 7" },
    { "id": "booked", "from": "api", "to": "web", "label": "booking confirmed", "line": "dashed", "signal": "ticket" },
    { "id": "refused", "from": "api", "to": "web", "label": "no berth on that date", "line": "dashed" },
    { "from": "web", "to": "captain", "label": "shows the result", "line": "dashed" }
  ]
}
```

`genetic draw berth.json` draws it at once — no search, no layout. The bars on the lines are activations: the engine reads from the order of the arrows when each node is busy. With the signals on, a dot rides each arrow in turn, as the exchange goes, carrying the words of its `signal`.

![A sequence example](docs/examples/24-sequence-berth.svg)

## Draw a data model

Give a node a `table` — a list of rows, each a list of cells — and it becomes an entity: a row per attribute with its type and key. A node grows as many cells of the grid as its rows need, and the lines go around it. `<b>…</b>` makes a cell bold; the type `table` draws an entity, `file` a document:

```json
{
  "title": "Freight ledger entities",
  "nodes": [
    { "id": "port", "name": "Port", "type": "table", "table": [["<b>id</b>", "uuid", "PK"], ["name", "text", "UQ"]] },
    { "id": "captain", "name": "Captain", "description": "a pilot with a licence who books freight", "type": "table",
      "table": [["<b>id</b>", "uuid", "PK"], ["name", "text"], ["licence", "text", "UQ"], ["home_port_id", "uuid", "FK"], ["joined_at", "timestamp"]] }
  ],
  "relations": [
    { "from": "port", "to": "captain", "label": "is home of" }
  ]
}
```

The whole model, seven entities and a document — [`22-entities.json`](docs/examples/22-entities.json):

![A data model example](docs/examples/22-entities.svg)

## What you can draw

- typed nodes with product logos, descriptions and technologies;
- containers, nested as deep as you need;
- relations with labels, a marked main story with step numbers on plates, and fans — many relations drawn as one trunk;
- signals — dots on the lines with the words of what travels there and back, where the spec switches them on;
- hints — a few explaining paragraphs on a relation, shown on hover;
- node pictures — a large drawing in a node, with a quiet animation of its own;
- node tables — rows of short texts in a node: the attributes of an entity, the services of a server;
- flows — a fixed order of steps or stages;
- scenario diagrams with steps, conditions and exceptions;
- sequence diagrams — the nodes in a row, a line down from each, the calls and the answers as arrows in the order of time, with `alt`, `opt` and `loop` blocks around them; drawn at once, without a search;
- Gantt charts — dated works as bars in the bands of their groups, milestones, dependencies, four statuses and a today line that follows the reader's calendar; drawn at once, without a search;
- links on nodes, frames and relations;
- the look of a node — a volume: a tile or a stack of cards — and of the whole picture: a lit face and a soft shadow under the nodes.

Three things make a diagram read well: give every node a `type`, label every relation, and mark the main story with `"role": "main"`.

## Documentation

- [Reference](docs/reference.md) — the full guide for a person and for an agent: the spec format, what every element is for, how to write names and labels, which command to run when, how to put a picture into a page, how to add your own brand icons, node types and node pictures.
- [Examples](docs/examples.md) — every feature with a picture. In a copy of the repository, open `docs/examples.html` in a browser for hover highlighting, hints and the dark theme.
- [Algorithm](docs/algorithm.md) and [file map](docs/files.md) — for those who develop the engine.

## How it works

A genetic algorithm evolves many candidate layouts on a grid, routes every relation for each of them, and keeps the ones with the fewest crossings, bends and wasted space. A sequence diagram and a Gantt chart need no search: the picture of one follows from the order of the spec, of the other from its days.

## License

[MIT](LICENSE). The SVG styles, markup and hover behaviour are adapted from [Archify](https://github.com/tt-a1i/archify) (MIT); the font is JetBrains Mono (OFL). See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
