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
genetic draw starport.json
```

A few seconds later you have `starport.svg`:

![Containers example](docs/examples/06-containers.svg)

and `starport-layout.json` — the found layout. After editing texts, redraw instantly without a new search:

```sh
genetic redraw starport.json --layout starport-layout.json
```

After changing the structure, search again but keep the familiar arrangement:

```sh
genetic draw starport.json --previous starport-layout.json
```

## What you can draw

- typed nodes with product logos, descriptions and technologies;
- containers, nested as deep as you need;
- relations with labels, a marked and numbered main story, and fans — many relations drawn as one trunk;
- flows — a fixed order of steps or stages;
- scenario diagrams with steps, conditions and exceptions;
- links on nodes, frames and relations.

Three things make a diagram read well: give every node a `type`, label every relation, and mark the main story with `"role": "main"`.

## Documentation

- [Reference](docs/reference.md) — the full guide for a person and for an agent: the spec format, what every element is for, how to write names and labels, which command to run when, how to put a picture into a page, how to add your own brand icons and node types.
- [Examples](docs/examples.md) — every feature with a picture. In a copy of the repository, open `docs/examples.html` in a browser for hover animations and the dark theme.
- [Algorithm](docs/algorithm.md) and [file map](docs/files.md) — for those who develop the engine.

## How it works

A genetic algorithm evolves many candidate layouts on a grid, routes every relation for each of them, and keeps the ones with the fewest crossings, bends and wasted space.

## License

[MIT](LICENSE). The SVG styles, markup and hover behaviour are adapted from [Archify](https://github.com/tt-a1i/archify) (MIT); the font is JetBrains Mono (OFL). See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
