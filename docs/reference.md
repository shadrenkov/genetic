# Reference

The full guide to drawing a diagram with Genetic, for a person and for an agent. Pictures of every feature are in [`examples.md`](examples.md).

1. [Start](#1-start) — how it works, the steps, the checklist
2. [Spec](#2-spec) — the JSON format: what every element is for and how to write it
3. [Commands](#3-commands) — `draw` and `redraw`: when to run which, every option with an example
4. [Embedding](#4-embedding) — the picture in a page: hover, links, themes
5. [Extending](#5-extending) — your own brand icons and node types

## 1. Start

You work with Genetic through a spec and a command. You never set a coordinate, a size or a route: to change the picture you change the spec and run a command again.


| Thing   | What it is                                                                                                                                                              | What for                                             |
| ------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------- |
| Spec    | `<name>.json`, JSON file you write: nodes, containers, relations — [Spec](#2-spec).                                                                                        | Says *what* is on the diagram.                       |
| Command | `genetic draw <spec>` — [Commands](#3-commands).                                                                                                                        | Finds *where* everything goes and draws it.          |
| Picture | `<name>.svg`, written by the command. Styles for the light and dark themes, the font, the icons and the hover script are inside: it needs no network and no other file. | Is what the reader sees — [Embedding](#4-embedding). |
| Layout  | `<name>-layout.json`, written by the command: where the nodes stand and how the relations run.                                                                          | Lets the next run keep the nodes in place.           |


### Steps

1. **Choose the question.** One diagram answers one question: "how does a booking pass through the system" and "what runs where" are two diagrams.
2. **See what is available.** Open `node.types.toml` for the node types and `assets/brands/brands.json` for the brand icons.
3. **Write the nodes** — [Nodes](#nodes).
4. **Write the relations**, the main path first — [Relations](#relations).
5. **Group:** nodes into containers — [Containers](#containers), relations with one meaning into fans — [Fans](#fans).
6. **Fix the order** only if order is the point — [Flows](#flows).
7. **Go through the [checklist](#checklist).**
8. **Draw:** `genetic draw <spec>` — [Command `draw`](#command-draw).
9. **Look at the picture:** open the SVG in a browser.
10. **Improve the spec:** mark the main path, shorten the labels, add a container, loosen a flow.
11. **Draw again** after every edit: `genetic redraw` when nothing moves, `genetic draw --previous` when the structure changed — [Commands](#3-commands).

**Rules**

- If the spec is wrong, the command prints `ERROR: …`, names the element and writes nothing.
- The node types and the brand icons are read from the engine folder on every run. Both lists change.
- The rest of the engine folder, `assets/model.toml` included, is the tuning of the algorithm, not a configuration of diagrams.

**Advice**

- **Read the lists of types and brands**, do not rely on memory.
- **Keep the spec, the layout and the picture together and in git.** Do not edit the layout by hand.
- **If a diagram gets crowded, split it** into an overview and a diagram per part.
- **Change only the spec, the node types and the brand icons.** A poor picture is improved in the spec.

### Checklist

Before drawing:

- every node has a `name` and a `type`, and the type is in `node.types.toml`;
- every `icon` has a file in `assets/brands/`;
- every relation has a `label` or belongs to a fan with one;
- the main path is marked `"role": "main"` and numbered;
- every id in `contains`, `from`, `to`, `fan` and `items` exists;
- no element is listed in two containers.

## 2. Spec

A spec is one JSON file. Only `nodes` is required. Unknown fields are ignored, so a caller may keep its own data in the spec.


| Element                     | What it is                                       | What for                                                 |
| --------------------------- | ------------------------------------------------ | -------------------------------------------------------- |
| `title`                     | The title of the diagram, stored in the picture. | Always: one short line that says what the diagram shows. |
| [`nodes`](#nodes)           | The boxes.                                       | Every part the reader has to see.                        |
| [`containers`](#containers) | Frames around nodes and other containers.        | What belongs together: a system, a team, a layer.        |
| [`relations`](#relations)   | Arrows between nodes.                            | Who calls, reads, writes or sends to whom.               |
| [`fans`](#fans)             | Relations with a shared end, drawn as one trunk. | One idea that goes to many nodes or comes from many.     |
| [`flows`](#flows)           | A fixed order of nodes or containers.            | Scenarios and pipelines: where order is the point.       |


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

Every element is described the same way: what it is for, its fields, the rules the engine enforces, and advice.

### Nodes

A node is one box: a service, a storage, an interface, a person, a step.


| Field         | Required | Meaning                                                                                                                          |
| ------------- | -------- | -------------------------------------------------------------------------------------------------------------------------------- |
| `id`          | yes      | Any string, unique among nodes. Relations, containers and flows refer to it.                                                     |
| `name`        | yes      | The title of the box.                                                                                                            |
| `description` | no       | Text under the name: what the node does. Wraps by words onto up to three lines.                                                  |
| `technology`  | no       | The bottom line, drawn in square brackets.                                                                                       |
| `type`        | no       | A node type from `node.types.toml`: the colour, the small icon in the top-left corner and the legend item. `backend` by default. |
| `icon`        | no       | A brand icon in the top-right corner: a file name without extension from `assets/brands/`.                                       |
| `href`        | no       | Makes the whole node a link. The address is inserted as is.                                                                      |
| `line`        | no       | The border: `solid` (default), `dashed` or `dotted`.                                                                             |


**Rules**

- An unknown `type` is an error. An `icon` without a file is not: the node gets a placeholder sign, so check the name yourself.
- All nodes of a diagram have one width, the smallest that fits every name and description: one long text widens every node.
- A name longer than about 24 characters with a brand icon, or 38 without one, is drawn in a smaller font.
- A description longer than about 150 characters does not fit its three lines: an error.

**Advice**

- **`name` is what the thing is called:** two or three words — "Dock control", "Freight ledger". No sentences, no technology, no version.
- **`description` is what it does:** one phrase without a full stop — "validates bookings and hands long work to the loader droids".
- **`technology` is what it is built with:** "Go", "React, Next.js", "PostgreSQL". It does not go into the name or the description.
- **Give every node a `type`.** The reader tells a storage from a service by colour before reading a word, and an untyped node is drawn as a service. `node.types.toml` says what each type is for. Choose by the role in this diagram, not by the product: a queue is a queue even when it runs on a database. If no type fits, [add one](#types) rather than bend another.
- **Give a brand icon to a known product.** Find its name in `assets/brands/brands.json` by the keywords. No such brand? Leave the field out or [add the brand](#brands). A wrong icon is worse than none.
- **Keep ids short and never rename them without need:** the layout is carried onto an edited spec by ids.
- **Write all nodes in one manner:** all with descriptions or none, one language, one case. Descriptions suit an overview, where the reader meets the parts for the first time; a scenario of many steps often reads better with names alone.

### Containers

A container is a frame around nodes and other containers. It shows what belongs together: one system, one team, one network zone, one layer.


| Field      | Required | Meaning                                                                                                                                                                                           |
| ---------- | -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `id`       | yes      | Any string, unique among containers.                                                                                                                                                              |
| `contains` | yes      | Ids of the nodes and containers directly inside.                                                                                                                                                  |
| `label`    | no       | The title of the frame, in its top-left corner.                                                                                                                                                   |
| `type`     | no       | A node type from `node.types.toml`: the frame and its title take the type's colour, the title starts with the type's icon, the frame is filled with a pale tint. Without it the frame is neutral. |
| `href`     | no       | Makes the title of the frame a link — not its line or fill. The address is inserted as is.                                                                                                        |
| `line`     | no       | The line of the frame: `dashed` (default), `solid` or `dotted`.                                                                                                                                   |


**Rules**

- A container is not empty. An element lies in one container at most, and containers do not contain each other in a circle.
- `contains` lists direct members only: a node of a nested container is listed in the inner one.
- A relation connects nodes, never containers.
- A type used only by a container still appears in the legend. Nodes keep their own colours inside any frame.

**Advice**

- **Give every container a `label`.**
- **Plain or typed?** A plain container is a group: "everything in this zone". A typed one says the group *is* a thing of that type: a service drawn with its parts inside.
- **One criterion per level:** systems, then teams inside them — not a mix.
- **To show that a whole group talks to something**, connect its entry node.
- **Do not frame a single node** without a reason, **or the whole diagram**: the title already names it.

### Relations

A relation is an arrow from one node to another.


| Field        | Required | Meaning                                                                    |
| ------------ | -------- | -------------------------------------------------------------------------- |
| `from`, `to` | yes      | Node ids. The arrow points at `to`.                                        |
| `id`         | no       | Any string, unique among relations. `r<index>` by default, counted from 0. |
| `label`      | no       | Text on the line. Wraps by words onto up to three lines.                   |
| `technology` | no       | A line under the label, in square brackets.                                |
| `role`       | no       | `"main"` — a main relation. Anything else, or nothing — a secondary one.   |
| `fan`        | no       | The id of the fan the relation belongs to — [Fans](#fans).                 |
| `href`       | no       | Makes the line and its label a link. The address is inserted as is.        |
| `line`       | no       | `solid` (default), `dashed` or `dotted`.                                   |


**Rules**

- Both ends are existing nodes, and they differ: a relation from a node to itself is not supported.
- Main relations are laid out left to right; everything else is fitted around them.
- A label that starts with a number and a dot — `1.`, `2.` — gets the number in a circle.

**Advice**

- **Mark the main path.** Decide what the story of the diagram is and give its relations `"role": "main"`. Without it every relation weighs the same and the story gets lost. The main path is a path, not every relation.
- **Number the main path** in story order: `"1. books a berth"`. One number per relation or per fan, and no numbers on secondary relations.
- **Label every relation.** A line without a label says only "these two are connected". The exception is a fan: its relations share one label.
- **A label is an action:** a verb phrase in lower case, read from the `from` node — "books a berth", "reads current fees".
- **Keep labels short:** three to six words. A label needs room next to its line, and long labels push the nodes apart.
- **The protocol goes into `technology`:** `"label": "reads orders", "technology": "SQL"`.
- **Point the arrow the way the thing travels.** The diagram then shows where requests go and where data ends up:
  - a call — RPC, REST, a query for an answer — points from the caller to the callee: `web → api`, "requests a berth";
  - data — a write to a storage, a read from it, a message to a topic or from it, a file, a replication — points the way the data moves: `api → db` for "stores the booking", `db → report` for "loads the bookings", `api → topic → mailer` for an event.

  A read is the case to watch: the reader makes the call, yet the data moves to the reader, so the arrow points at the reader.
- **Two nodes that talk both ways** get two relations only if both matter.
- **`line` has no built-in meaning:** use it for planned, optional or legacy parts and say what it means next to the diagram.

### Fans

A fan draws several relations with a shared end as one trunk that branches. It shows one idea that goes from one node to many or from many to one: a topic and its consumers, a gateway and the services behind it.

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
- The shared label is drawn only if at least one relation of the fan has no label or technology of its own. Otherwise it is dropped and the command prints a warning.
- The shared label stands on the piece all the relations share. If their routes share none, it is repeated on every branch.

**Advice**

- **Label the fan, not its relations.**
- **One fan — one meaning.** Relations that only happen to share an end read better as separate lines with their own labels.
- **A fan on the main path:** `"role": "main"` on its relations, one number in the fan's label.

### Flows

A flow fixes the order of its items: a layout that breaks it is never accepted. It is for diagrams where order is the point: steps of a scenario, stages of a pipeline, the path of data through layers.

```json
"flows": [{ "id": "steps", "kind": "left-to-right", "items": ["s1", "s2", "s3", "s4"] }]
```


| Field       | Required | Meaning                                                                                         |
| ----------- | -------- | ----------------------------------------------------------------------------------------------- |
| `id`        | yes      | Any string, unique among flows.                                                                 |
| `kind`      | yes      | What "next" means — the table below.                                                            |
| `items`     | yes      | Ids of nodes or containers, in order.                                                           |
| `same_size` | no       | `true` — the containers of the flow get exactly one size. `false` by default: they only try to. |





| `kind`                        | The next item is                                   | Use it for                                                      |
| ----------------------------- | -------------------------------------------------- | --------------------------------------------------------------- |
| `auto`                        | chosen by the search                               | You know the order but not the best shape. A good first choice. |
| `left-to-right`               | strictly to the right                              | A short chain read as a line.                                   |
| `top-to-bottom`               | strictly below                                     | Layers, a vertical list of stages.                              |
| `left-to-right-top-to-bottom` | to the right or below                              | A long chain that may turn and stay compact.                    |
| `row`                         | in the next cell to the right                      | A fixed line: a table header, a row of folders.                 |
| `column`                      | in the next cell below                             | A fixed list: the files of a folder, the items of a menu.       |


**Rules**

- A flow has at least two items, none repeated, and none inside another item of the same flow.
- The kinds from `auto` to `left-to-right-top-to-bottom` are soft: the order holds, the exact places are free. Items try to stand edge to edge on one line.
- `row` and `column` are strict: the items stand in neighbouring cells of one row or one column, in order, with no gap. The only gap is the room a flow leaves for the flows nested under its nodes — see below.
- The items of a strict flow are nodes, not containers, and lie directly in one container or all outside containers.
- A node may stand in several strict flows. Together they form a rigid group that the search moves only as a whole, so they must not contradict each other: no circles, one cell per node.
  ```json
  "flows": [
    { "id": "folders", "kind": "row", "items": ["charts", "logbook", "crew"] },
    { "id": "charts_files", "kind": "column", "items": ["charts", "coast", "depths", "tides"] },
    { "id": "logbook_files", "kind": "column", "items": ["logbook", "spring", "autumn"] }
  ]
  ```

  The row of folders comes first, and every column hangs under its folder. Rows and columns may cross in a shared node and close into a grid.
- Strict flows may be nested into a tree with several levels: a flow starts from a node of another one, and under its nodes more flows start. This is the way to draw a hierarchy: an organisation chart, a tree of folders, a breakdown into parts. An upper flow then gives way to the lower ones: a node takes the rectangle of everything that hangs on it, and the next node of its flow stands right after that rectangle, not in the next cell.
  ```json
  "flows": [
    { "id": "departments", "kind": "row", "items": ["fleet", "supply"] },
    { "id": "fleet_under", "kind": "column", "items": ["fleet", "wing"] },
    { "id": "fleet_sections", "kind": "row", "items": ["wing", "gunnery", "navigation"] },
    { "id": "wing_people", "kind": "column", "items": ["wing", "tarn", "dosk"] },
    { "id": "supply_under", "kind": "column", "items": ["supply", "depot"] },
    { "id": "supply_sections", "kind": "row", "items": ["depot", "parts"] }
  ]
  ```

  The sections of `fleet` take three columns, so `supply` stands in the fourth one. The people of `wing` hang under it in the cells that are left free.
  - Where a row and a column start from one node, one of them is the level of the node and gives way, the other hangs on the node in the next cell. The one that hangs continues the line the node came by: a node that came down a column keeps the column under it, and its row is the level. At the first node of the tree the level is the flow written first.
  - A tree turned on its side works the same way: a column of the upper level, rows to the right of its nodes.
  - Only a tree gives way. Flows that cross in the middle or close into a grid keep every node in the next cell, and nodes that land on one cell are an error.
  - Two rows, or two columns, cannot start from one node, and a row cannot start from the middle of another row; the same holds for columns. A flow may continue a flow of its kind from its last node.
- A fan with a target in a rigid group gives way to it: the flow outranks the fan.
- The relations that leave one node for two or more nodes of one strict flow, or enter it from two or more, are drawn as one trunk with branches, and the sides are fixed. A relation in and a relation out — a chain through the node — are plain arrows. The trunk runs along the line: to the left of a column, above a row.

  | The node stands                         | It leaves by | The nodes of the line are entered from |
  | --------------------------------------- | ------------ | -------------------------------------- |
  | in the column itself, above or below    | the left     | the left                               |
  | to the left of the column               | the right    | the left                               |
  | to the right of the column              | the left     | the right                              |
  | above the row                           | the bottom   | the top                                |
  | in the row itself, to the left or right | the top      | the top                                |
  | below the row                           | the top      | the bottom                             |

  The direction of a relation does not matter: a relation from the line to the node takes the same sides. A single relation with a line is free, like any other relation. A relation that cannot keep its sides is not drawn by other sides: it stays unrouted, and the search moves the free nodes until it fits.

**Advice**

- **A structure diagram needs no flow.** Main relations already set the reading direction; a flow on top of them only takes freedom from the search.
- **Only the steps are items.** Conditions off the path, exceptions, storages and external parties stay outside and find their places around the flow.
- **Start with `auto`.** A flow is a hard rule: if the picture got worse, loosen it — a softer kind, fewer items, or no flow.
- **Strict kinds are for one obvious arrangement:** a list, a table, a tree of folders.

## 3. Commands


| Command                             | What it does                                                     | When                                                                                           |
| ----------------------------------- | ---------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| [`genetic draw`](#command-draw)     | Searches for a layout, draws the picture and saves the layout.   | A new diagram. A node, a relation, a container, a fan or a flow was added, removed or rewired. |
| [`genetic redraw`](#command-redraw) | Draws the picture again from the saved layout, without a search. | A text, a link, a line, a type or an icon changed.                                             |


### Command `draw`

Searches for a layout and writes `<name>.svg` and `<name>-layout.json`. Small diagrams take seconds.

```sh
genetic draw <spec> [--previous <layout>] [--seed <N>] [--timeout <seconds>] [--evaluations <N>]
                    [--threads <N>] [--trace <dir>] [--quiet]
                    [--out <dir>] [--name <name>] [--node-types <toml>] [--home <dir>] [--source-version <label>]
```


| Option                     | Meaning                                                                                                                                             | Example                                 |
| -------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------- |
| `--previous <layout>`      | An earlier layout of this diagram to start from: nodes keep their places.                                                                           | `--previous starport-layout.json`       |
| `--seed <N>`               | The start of the search, 1 by default. Another seed gives another layout of the same spec.                                                          | `--seed 2`                              |
| `--timeout <seconds>`      | The time limit of the search: CPU time of all threads together, 300 by default.                                                                     | `--timeout 60`                          |
| `--evaluations <N>`        | The limit by the number of evaluated layouts instead of time.                                                                                       | `--evaluations 20000`                   |
| `--threads <N>`            | Threads; half of the cores by default.                                                                                                              | `--threads 2`                           |
| `--trace <dir>`            | Writes a report of the search: `index.html` with a score chart and a snapshot of every improvement.                                                 | `--trace starport-trace`                |
| `--quiet`                  | No progress lines; the result is still printed.                                                                                                     | `--quiet`                               |
| `--out <dir>`              | The output folder; the folder of the spec by default. Created if missing.                                                                           | `--out docs/diagrams`                   |
| `--name <name>`            | The name in the output file names. By default the spec file name without `.json` and a trailing `-spec`: `starport-spec.json` gives `starport.svg`. | `--name starport-overview`              |
| `--node-types <toml>`      | Your node types on top of `node.types.toml` — [Types](#types).                                                                                      | `--node-types docs/diagrams/types.toml` |
| `--home <dir>`             | The engine folder: the one with `node.types.toml` and `assets/`. By default the binary finds it next to itself or up the directory tree.            | `--home ~/dev/genetic`                  |
| `--source-version <label>` | Any label of yours, stored in the layout and in the `data-source-version` attribute of the picture.                                                 | `--source-version 3f2a91c`              |


**Rules**

- The command prints what it wrote, the score and how the search ended:
  ```
  starport.json → starport-layout.json, starport.svg
    score 131 = rows 60 + length 44 + bends 20 + area 6 + labels 1
    evaluations 17108, generations 15, threads 4, 0.9 s, cpu 3.1 s, seed 1; stopped: best score unchanged for 15 generations
  ```
- The search is a genetic algorithm: it builds and compares thousands of layouts. It loads the processor fully — half of the cores by default — for seconds on a small diagram and up to the time limit on a big one. This is normal.
- The search stops by itself when the layout stops improving, usually long before the time limit: `stopped: best score unchanged…`. Without these words it was cut short by `--timeout` or `--evaluations`.
- The score is a penalty: lower is better. It compares layouts of one spec and says nothing across specs. A lower score is not always a better picture: look at it.
- `--previous` carries the earlier layout onto the spec by ids: the nodes that are still there keep their places, new ones are fitted in, a renamed id is a new node. The carried layout competes with fresh ones and wins unless a fresh one is better.
- The file given to `--previous` may be the one the command is about to overwrite: it is read first.
- With `--evaluations` and one seed the result is the same on any machine and with any number of threads.
- The picture holds the hash of the spec file in its `data-spec-hash` attribute: a script can tell that a picture is older than its spec.

**Advice**

- **Give `--previous` every time the diagram already has a layout.** Without it the search starts from nothing, and a small edit of the spec may move every node: readers who know the diagram lose their way. It never makes the picture worse. Leave it out on purpose only: the old arrangement is poor and you want a fresh one.
- **Leave the other search options at their defaults** for a normal run.
- **Let the search finish.** A busy processor is the search at work, not a hang: with `--quiet` the command prints nothing until the end.
- **The result must repeat** — a build script, a test: set `--evaluations`. Take the number from an unlimited run, which prints `evaluations …`, and round it up.
- **A big diagram:** lower `--timeout` for a quick draft, raise it — `--timeout 900` — when the search was cut short.
- **A shared machine:** lower `--threads`.
- **Scripts and agents:** `--quiet`.
- **Pictures live apart from specs:** `--out`, the same folder in every run. **Two pictures from one spec:** `--name`.
- **The binary was copied out of the engine folder:** `--home`.

### Command `redraw`

Draws the picture from a saved layout without a search, in a fraction of a second.

```sh
genetic redraw <spec> --layout <layout> [--json <file>]
                      [--out <dir>] [--name <name>] [--node-types <toml>] [--home <dir>] [--source-version <label>]
```


| Option                                                          | Meaning                                          | Example                         |
| --------------------------------------------------------------- | ------------------------------------------------ | ------------------------------- |
| `--layout <layout>`                                             | The saved layout of this spec. Required.         | `--layout starport-layout.json` |
| `--json <file>`                                                 | Writes the exact score: the total and its terms. | `--json starport-score.json`    |
| `--out`, `--name`, `--node-types`, `--home`, `--source-version` | As in [`draw`](#command-draw).                   |                                 |


**Rules**

- Nodes and lines stay exactly where they were.
- A layout that belongs to another set of nodes is refused: `layout belongs to another spec`.

**Advice**

- **Use it after any change that moves nothing:** names, descriptions, labels, technologies, links, lines, types, icons.
- **The structure changed or the layout is refused:** `genetic draw <spec> --previous <layout>`.
- **Node types or brand icons changed:** redraw every diagram that uses them.
- **Give the same `--out`, `--name` and `--node-types` as to `draw`**, so the picture is overwritten in place and looks the same.
- **`--json` is for scripts** that compare layouts.

## 4. Embedding


| Way               | What it is                                                                                | Hover and links        | Theme                                                |
| ----------------- | ----------------------------------------------------------------------------------------- | ---------------------- | ---------------------------------------------------- |
| [Object](#object) | The picture stays a file, shown in `<object>` or opened in a browser tab. The simple way. | work                   | the system one, or `#dark` / `#light` in the address |
| [Inline](#inline) | The `<svg>` markup is put into the HTML of the page. For pages built from a template.     | work under conditions  | the system one, or the `data-theme` attribute        |
| [Image](#image)   | `<img>` or a Markdown image. For places that allow nothing else, GitHub among them.       | none: a static picture | the system one                                       |


### Object

The picture stays a file; the page needs nothing else.

```html
<object type="image/svg+xml" data="starport.svg"></object>
<object type="image/svg+xml" data="starport.svg#dark"></object>
```

**Rules**

- The file is served as `image/svg+xml`.
- A relative `href` of the spec is resolved from the address of the SVG file. Links open in the whole window, not inside the picture.
- The theme is the system one unless the address ends with `#dark` or `#light`. This holds for a page opened from disk too.
- Each picture is isolated from the page and from other pictures.

**Advice**

- **Prefer this way,** and always for several pictures on one page.
- **A page with its own theme switch** changes the address: `picture.setAttribute('data', 'starport.svg#light')`.
- **To look at the other theme,** open `starport.svg#dark` in a browser.

### Inline

The content of the file is put into the HTML as it is, from `<svg` to `</svg>`, with its `<style>` and `<script>`.

```html
<svg data-theme="dark" …>…</svg>
```

**Rules**

- Hover needs the script of the picture to run. It runs when the markup is in the HTML the browser loads — written by the server or at build time. A picture added later through `innerHTML` is drawn, but its script does not run.
- Hover and the look need `<script>` and `<style>` to survive. Markdown renderers and HTML sanitizers strip them.
- The content security policy of the page must allow inline scripts, inline styles and `data:` addresses for fonts and images: the font and the brand icons are embedded that way.
- A relative `href` of the spec is resolved from the address of the page.
- The theme is the system one unless the root element has `data-theme="dark"` or `"light"`.
- The styles of the picture also reach other `<svg>` elements of the page — a small icon, for example.

**Advice**

- **A page with its own theme switch** sets the attribute on every picture: `document.querySelectorAll('svg[data-spec-hash]').forEach(function (svg) { svg.setAttribute('data-theme', 'light'); })`.
- **To add a picture from a script,** insert the markup and then replace its `<script>` element with a newly created one with the same text, inside the same `<svg>`.
- **If something strips the script or the styles of the picture disturb the page,** use [Object](#object).

### Image

The picture is shown by `<img>` or as a Markdown image.

```html
<img src="starport.svg" alt="Starport cargo exchange">
```

**Rules**

- The browser runs no script and follows no link inside the picture: it is static.
- The theme is always the system one. A converter to PNG without CSS variables gets the light theme.

**Advice**

- **Use it where nothing else is allowed:** a README, a wiki that sanitizes HTML.
- **If the theme of the page may differ from the system one,** use [Object](#object) or [Inline](#inline).

## 5. Extending

Neither needs a change of code or a rebuild: the binary reads both from disk on every run.


| What              | What it is                                                           | What for                                                               |
| ----------------- | -------------------------------------------------------------------- | ---------------------------------------------------------------------- |
| [Brands](#brands) | Product logos in `assets/brands/` with the dictionary `brands.json`. | The `icon` field of a node: the product is recognized at a glance.     |
| [Types](#types)   | Node types in `node.types.toml` with icons in `assets/icons/`.       | The `type` field of a node or a container: colour, icon, legend label. |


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

- The engine takes the file by the name in `icon` and does not read the dictionary: people and agents choose icons by it.
- `genetic redraw` is enough to see a new brand.

**Advice**

- **Take an SVG** — [Simple Icons](https://simpleicons.org) has most products — or a square PNG from the product's site.
- **Name the brand as the product is written,** in lower case with hyphens: `apache-kafka`, `postgresql`.
- **Add every new file to the dictionary:** a brand that is not there will not be found.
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


| Field           | Meaning                                                                                |
| --------------- | -------------------------------------------------------------------------------------- |
| `order`         | The place in the legend: smaller is further left.                                      |
| `legend`        | The label in the legend.                                                               |
| `icon`          | The icon file: an SVG in a 16 × 16 square.                                             |
| `light`, `dark` | The colours of the theme: `fill` of the box, `stroke` of its border and icon.        |


**Rules**

- A new type needs all the fields.
- In the icon, lines take the stroke colour of the type, and elements with the class `sigil-fill` are filled with it.
- A relative `icon` path starts at the folder of the file that sets it.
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

- **A type useful to everyone** goes into `node.types.toml`, its icon into `assets/icons/`.
- **A type of one project, a translated legend, another icon** go into a file of your own, given with `--node-types` to every run: the engine folder stays untouched.
- **Start the icon from a copy** of one in `assets/icons/`.
- **Take a hue no other type uses:** a translucent `fill` and a solid `stroke` for each theme.
- **Write the comment:** it is the documentation of the type.

