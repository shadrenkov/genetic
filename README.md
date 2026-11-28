# <img src="assets/logo.svg" width="32" height="32" alt=""> Genetic

**Describe your system in JSON — get a clean diagram.** No dragging boxes, no fighting with arrows: you list the parts and how they talk, Genetic finds the layout. One format draws four kinds of diagrams: an architecture, a data model, a sequence and a Gantt chart.

To see the pictures below live, open `docs/examples.html` from a copy of the repository: signals drift along the lines, and a node, a line or a tag answers the pointer.

## Architecture

What a system is made of and how its parts work together: services, stores, people and outside systems, the boundaries they live in, and the story that runs across them — for an overview, a scenario, a data flow, a deployment, a process across lanes and phases.

![A starport cargo exchange drawn by Genetic](docs/examples/27-architecture.svg)

## Data model

What a system keeps: the entities, their key attributes and how they refer to each other, with the cardinality of every reference. An architecture diagram of tables.

![The freight ledger, a data model drawn by Genetic](docs/examples/28-data-model.svg)

## Sequence

How one interaction unfolds in time: who calls whom, what comes back, in what order, and what changes under a condition, in a loop or on a failure. Drawn at once, without a search.

![A crate leaves the starport, a sequence drawn by Genetic](docs/examples/29-booking-sequence.svg)

## Gantt chart

How work is planned in time: what is done when and what is late, read against today. Drawn at once, without a search.

![The refit of a starport, a Gantt chart drawn by Genetic](docs/examples/30-roadmap.svg)

## Why Genetic

- **You write what, not where.** Nodes, containers and relations — Genetic places the boxes, routes every line around them and puts labels where they fit.
- **Readable by default.** Main relations run left to right, lines avoid crossings, fans share one trunk, nested frames never collide.
- **Diagrams live in git.** A spec is a small JSON file: review it in a pull request, generate it from code, keep it next to the docs.
- **One file to share.** The output is a single light SVG with the font, icons, light and dark themes, links and hover highlighting built in — and the spec it was drawn from.
- **Opens in draw.io.** With `--drawio` the same SVG is also a draw.io diagram: boxes, connectors at their ports and bends, frames and the legend, ready to move and annotate.
- **It shows what happens.** Switch the signals on, and dots drift along every line and carry the words you give them; a line that needs explaining opens a hint under the pointer.
- **Stable between edits.** The picture keeps its layout: an edit that keeps the structure is drawn at once from it, and a new node is fitted in while the others stay where readers expect them.
- **It checks and advises.** One command checks the spec, names what is wrong, and advises where the diagram would read better.

## Get started

You need [Rust](https://www.rust-lang.org/tools/install).

```sh
cargo build --release
```

The binary is `target/release/genetic`. Keep it inside this folder: it reads node types and icons from `node.types.toml` and `assets/` on every run.

Save this as `starport.json`:

```json
{
  "nodes": [
    { "id": "web", "name": "Captain's console", "description": "cargo listings, booking and tracking for captains", "type": "frontend", "brand": "React" },
    { "id": "api", "name": "Dock control", "description": "validates bookings and hands long work to the loader droids", "type": "backend", "brand": "Go" },
    { "id": "worker", "name": "Loader droids", "description": "move containers and print manifests", "type": "backend" },
    { "id": "db", "name": "Freight ledger", "description": "bookings, ships and manifests", "type": "database", "brand": "PostgreSQL" },
    { "id": "cache", "name": "Fee cache", "description": "current docking fees", "type": "database", "brand": "Redis" }
  ],
  "containers": [
    { "id": "app", "label": "Starport", "contains": ["api", "worker"] },
    { "id": "data", "label": "Archives", "contains": ["db", "cache"] }
  ],
  "relations": [
    { "from": "web", "to": "api", "label": "books a berth and tracks the cargo", "technology": "HTTPS", "role": "main" },
    { "from": "api", "to": "worker", "label": "queues loading jobs" },
    { "from": "cache", "to": "api", "label": "serves the current docking fees" },
    { "from": "worker", "to": "db", "label": "writes manifests and loading status", "technology": "SQL" }
  ]
}
```

Run:

```sh
genetic draw starport.json
```

A few seconds later you have `starport.svg` — [this picture](docs/examples/07-containers.svg), ready to show in a page and, drawn with `--drawio`, to open and edit in draw.io — and the command has checked the spec: an error, a warning or an advice would stand under the result line. The picture carries its spec and the layout the search found.

Run the same command after every edit. While the structure stays — texts, links, icons, signals, the style — the picture is drawn at once from its layout; when you add a node or rewire a relation, the search starts from that layout, so the arrangement stays familiar (`--relayout` asks for a new one). Draw a whole folder at once, and take the spec back out of a picture when only the picture is at hand:

```sh
genetic draw diagrams/*.json
genetic spec starport.svg --out starport.json
genetic draw starport.json --drawio
```

The last line makes the picture a draw.io diagram too: a browser shows it as before, draw.io opens it to edit, and `genetic spec` still takes the spec back out.

A diagram a program builds on the fly, for one look, takes `genetic draw view.json --quick`: no search, an arrangement built by rules in a fraction of a second — [Quick drawing](docs/reference.md#314-quick-drawing).

Settings the diagrams of a project share — the legend title, a default style, a library of types of your own, tags, brand icons, node pictures — lie beside them: `genetic.toml`, `brands/`, `pictures/`. A type is a set of values any element names, like a class of CSS: `[types.postgres] type = "database"`, `brand = "PostgreSQL 16"` gives every node of `"type": "postgres"` the colours of a store and the logo, and one edit restyles them all.

A sequence is the same spec with `"kind": "sequence"`, a Gantt chart with `"kind": "gantt"`: both are drawn at once.

## Documentation

- [Reference](docs/reference.md) — the full guide for a person and for an agent: how to prepare a project and draw a diagram step by step, the spec format element by element, what `draw` prints, how to put a picture into a page or open it in draw.io, the settings of a project, and recipes of common diagrams.
- [Features](docs/features.md) — every feature in a numbered table, with its fields, its section of the reference and its example.
- [Examples](docs/examples.md) — a minimal example of every feature and a full example of every kind of diagram. In a copy of the repository, open `docs/examples.html` in a browser for hover highlighting, hints and the dark theme.
- [Internals](docs/internals.md) — the SVG file Genetic writes: its structure, the spec and the layout it carries, the draw.io diagram; for those who write tools around it.
- [Algorithm](docs/algorithm.md) and [file map](docs/files.md) — for those who develop the engine.

## How it works

A genetic algorithm evolves many candidate placements of the nodes in slots, routes every relation of each by fixed rules, and keeps the ones with the fewest crossings, bends and wasted space; the routing of the winner is then mended by targeted corrections. A sequence diagram and a Gantt chart need no search: the picture of one follows from the order of the spec, of the other from its days.

## License

[MIT](LICENSE). The SVG styles, markup and hover behaviour are adapted from [Archify](https://github.com/tt-a1i/archify) (MIT); the font is JetBrains Mono (OFL), and the signature in the corner is drawn from Clicker Script (OFL). See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
