# Examples

Every feature of Genetic, from the simplest diagram to a full system. Each example is a spec in [`examples/`](examples/) and the SVG the engine drew from it. Rebuild any of them with:

```sh
genetic layout docs/examples/06-containers.json
```

The spec format is described in [`spec.md`](spec.md).

For hover animations and a theme toggle, open [`examples.html`](examples.html) in a browser and point at a node or a relation. It is built from this page with `genetic preview --markdown docs/examples.md --output docs/examples.html`.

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

`type` picks the colour and the small icon in the top-left corner. The types of an architecture diagram are `frontend`, `backend`, `database`, `cloud`, `security`, `messagebus` and `external`. `icon` adds a product logo in the top-right corner from [`assets/brands/`](../assets/brands/). The legend lists the types in use.

```json
{ "id": "db", "name": "Freight ledger", "description": "bookings and cargo items",
  "technology": "PostgreSQL", "type": "database", "icon": "postgresql" }
```

![Node types and brand icons](examples/02-node-types.svg)

Spec: [`02-node-types.json`](examples/02-node-types.json).

Four more types are for scenario diagrams — a process drawn step by step: `step`, `subscenario` and `condition` are black and white, `exception` is red. Here the steps stand in a flow, the condition branches, and the failure path ends in an exception. Scenario types mix freely with the regular ones.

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

`"role": "main"` marks the relations of the main story. The search lays them out left to right; the other relations fit around them.

![Main relations](examples/05-main-flow.svg)

Spec: [`05-main-flow.json`](examples/05-main-flow.json).

## 5. Containers

A container draws a frame around the nodes in `contains`. Its label sits in the top-left corner.

```json
"containers": [
  { "id": "app", "label": "Starport", "contains": ["api", "worker"] },
  { "id": "data", "label": "Archives", "contains": ["db", "cache"] }
]
```

![Containers](examples/06-containers.svg)

Spec: [`06-containers.json`](examples/06-containers.json).

## 6. Nested containers

A container may contain other containers: list their ids in `contains`. Nesting goes as deep as you need; nested frames never share a border.

```json
{ "id": "cloud", "label": "Orbital ring", "contains": ["cluster", "vm"] },
{ "id": "cluster", "label": "Hangar deck", "contains": ["pod"] },
{ "id": "pod", "label": "Control pod", "contains": ["api", "sidecar"] }
```

![Nested containers](examples/07-nested.svg)

Spec: [`07-nested.json`](examples/07-nested.json).

## 7. Typed containers

`type` on a container names a node type: the frame and its title take the type's colour, the title starts with the type's icon, and the frame is filled with a pale tint of it. A container that stands for a service looks like a service. Node colours stay the same inside any frame.

```json
{ "id": "svc", "label": "Dock services", "type": "backend",
  "href": "https://example.com/docs/dock-services",
  "contains": ["dock", "droids", "tugs", "data"] }
```

One diagram shows it all:

- **Every type.** Each type of `node.types.toml` frames something: `frontend`, `backend`, `database`, `cloud`, `security`, `messagebus` and `external`, and the scenario types `step`, `condition`, `subscenario` and `exception` — black and white frames, a red one for the exception.
- **Nesting.** "Orbital ring" holds "Dock services", which holds "Archives": three levels, each of its own type. The tints add up, so an inner frame stands out from the outer one. "Launch procedure" holds three frames of other types.
- **Plain containers.** "Watch post" has no type and sits inside a typed frame; "Outer moons" has none and stands on its own.
- **Lines.** `line` does not depend on the type: "Archives" and "Launch procedure" are `solid`, "Signal bus", "Weather check" and "Outer moons" are `dotted`, the rest keep the default `dashed`.
- **Nodes.** Nodes of several types sit inside the frames; a node keeps its colour in a frame of another type — the "Signal relay" service in the topic frame.
- **Legend.** A type that only a container uses gets its legend item like any node type — here `cloud`, "Layer", and `subscenario`.
- **Links.** "Bridge deck" and "Dock services" have an `href`: the title — the icon and the label — is the link, the frame itself is not. See [Links](#links).
- **Relations.** A fan with a shared label inside "Dock services", and relations that cross the borders of nested frames: "books a berth" enters "Archives", "checked request" leaves one frame and enters another.

![Typed containers](examples/08-typed-containers.svg)

Spec: [`08-typed-containers.json`](examples/08-typed-containers.json).

## 8. Line styles

`line` sets the border of a node or a frame and the line of a relation: `solid`, `dashed` or `dotted`. Frames are dashed by default, nodes and relations are solid. Use it for planned, legacy or optional parts — the meaning is yours.

```json
{ "from": "api", "to": "new", "label": "dashed", "line": "dashed" }
```

![Line styles](examples/09-lines.svg)

Spec: [`09-lines.json`](examples/09-lines.json).

## 9. Fans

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

## 10. Flows: fixed order of blocks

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

### `row-by-row`

Like text: to the right within the same rows, or anywhere in a lower row.

![Flow row-by-row](examples/14-flow-row-by-row.svg)

### `auto`

The search picks the kind that gives the best layout.

![Flow auto](examples/15-flow-auto.svg)

Specs: [`11`](examples/11-flow-left-to-right.json), [`12`](examples/12-flow-top-to-bottom.json), [`13`](examples/13-flow-sector.json), [`14`](examples/14-flow-row-by-row.json), [`15`](examples/15-flow-auto.json).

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

## 11. A flow of containers with one size

Flow items can be containers — stages of a pipeline. `"same_size": true` makes their frames equal: in a left-to-right flow they share the same height.

```json
"flows": [{ "id": "stages", "kind": "left-to-right",
            "items": ["ingest", "process", "serve"], "same_size": true }]
```

![Flow of containers](examples/17-flow-same-size.svg)

Spec: [`17-flow-same-size.json`](examples/17-flow-same-size.json).

## 12. Everything together

A system with nested containers, main relations, brand icons, multi-line descriptions and labels, and a technology on every node and relation.

![Starport cargo exchange](examples/18-shop.svg)

Spec: [`18-shop.json`](examples/18-shop.json).

## Links

`href` on a node, a container or a relation turns it into a link: the node, the title of the frame — its type icon and label, not the frame line or its fill — or the line with its label. The cursor turns into a pointer over a link, and links glow on hover; nodes and relations without a link get a quieter outline. Links work when the SVG is embedded inline or opened directly, not inside `<img>`.

```json
{ "id": "api", "name": "Dock control", "href": "https://example.com/docs/dock-control" }
```
