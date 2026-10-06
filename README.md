# Genetic

**Describe your system in JSON — get a clean architecture diagram.** No dragging boxes, no fighting with arrows: you list the parts and how they talk, Genetic finds the layout.

![A starport cargo exchange drawn by Genetic](docs/examples/18-shop.svg)

## Why Genetic

- **You write what, not where.** Nodes, containers and relations — Genetic places the boxes, routes every line around them and puts labels where they fit.
- **Readable by default.** Main relations run left to right, lines avoid crossings, fans share one trunk, nested frames never collide.
- **Diagrams live in git.** A spec is a small JSON file: review it in a pull request, generate it from code, keep it next to the docs.
- **One file to share.** The output is a single SVG with fonts, icons, light and dark themes, links and hover highlighting built in.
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
genetic layout starport.json
```

A few seconds later you have `starport.svg`:

![Containers example](docs/examples/06-containers.svg)

and `starport-layout.json` — the found layout. After editing texts, redraw instantly without a new search:

```sh
genetic redraw starport.json --layout starport-layout.json
```

After changing the structure, search again but keep the familiar arrangement:

```sh
genetic layout starport.json --previous starport-layout.json
```

## What you can draw

- node types — frontend, service, storage, cloud, security, topic, external — and product logos;
- descriptions, labels and technologies that wrap onto several lines;
- containers, nested as deep as you need;
- solid, dashed and dotted lines for nodes, frames and relations;
- fans — many relations drawn as one trunk;
- flows — a fixed order of steps or stages: left to right, top to bottom, turning, row by row;
- scenario diagrams with steps, conditions and exceptions;
- links on nodes, frames and relations.

See every feature with pictures in **[docs/examples.md](docs/examples.md)**. Download [docs/examples.html](docs/examples.html) and open it in a browser to try hover animations and the dark theme.

## Hints

Genetic places blocks by what you tell it about the story. A few fields make the layout much easier to read.

- **Mark the main lines.** Give the relations of the main story `"role": "main"`. The search lays them out left to right and fits everything else around them. Without main lines every relation weighs the same, and the main path gets lost.
- **Number the main path.** Start the labels of the main relations with `1.`, `2.`, `3.` in story order, one number per relation or per fan. Keep numbers off the other relations: the reader then follows the main path at a glance.
- **Add a flow when order is the point.** Steps of a scenario, stages of a pipeline or the path of data through layers go into `flows`: the layout never breaks their order. Leave helpers out of the flow — conditions, exceptions, storages, external parties. A structure diagram without a main path needs no flow.
- **Group relations with one meaning into a fan.** A fan is drawn as one trunk: one idea instead of a bundle of lines.
- **Put the protocol in `technology`, not in the label.** `"label": "reads orders", "technology": "SQL"` draws the technology on a line of its own.

### Blocks

| `type` | Legend | What it is |
|---|---|---|
| `frontend` | Frontend | A user interface: a web app, a mobile app, a console. |
| `backend` | Service | A running process: a service, a worker, a pipeline. |
| `database` | Storage | Where data rests: a database, a cache, a file store. |
| `cloud` | Layer | A platform or a group of services shown as one block. |
| `security` | Security | A gate on the path: a gateway, an identity provider, a firewall. |
| `messagebus` | Topic | A topic or a queue between producers and consumers. |
| `external` | External | A person or a system outside the diagram's scope. |
| `step` | Step | One step of a scenario. |
| `condition` | Condition | A branch of a scenario: a question with several exits. |
| `subscenario` | Subscenario | Another scenario called as one step. |
| `exception` | Exception | A failure, a rollback or any way off the normal path. |

## Documentation

- [Examples](docs/examples.md) — every feature, from simple to complex; interactive version — [examples.html](docs/examples.html).
- [Reference](docs/spec.md) — spec fields, commands, output files, settings.
- [Algorithm](docs/algorithm.md) and [file map](docs/files.md) — for contributors.

## How it works

A genetic algorithm evolves many candidate layouts on a grid, routes every relation for each of them, and keeps the ones with the fewest crossings, bends and wasted space. The search is driven by defects: every penalty of the score names its culprits, and a move made for that kind of defect fixes it; a few random moves add variety. `genetic defects-table` prints which move answers which penalty.

## License

[MIT](LICENSE). The SVG styles, markup and hover behaviour are adapted from [Archify](https://github.com/tt-a1i/archify) (MIT); the font is JetBrains Mono (OFL). See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
