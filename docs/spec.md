# Reference

Spec format, commands, output files and settings. For a guided tour see [`examples.md`](examples.md).

## Spec

A spec is a JSON file. Only `nodes` is required; unknown fields are ignored.

```jsonc
{
  "title": "Starport cargo exchange",
  "nodes": [{ "id": "api", "name": "Dock control", "description": "berths", "technology": "Go",
              "type": "backend", "icon": "go", "href": "docs/api.html", "line": "solid" }],
  "containers": [{ "id": "svc", "label": "Port services", "contains": ["api", "db"], "type": "backend", "href": "…", "line": "dashed" }],
  "relations": [{ "id": "web-api", "from": "web", "to": "api", "label": "1. landing request", "technology": "HTTPS",
                  "role": "main", "fan": null, "line": "solid", "href": "…" }],
  "fans": [{ "id": "consumers", "label": "shared label", "technology": "Kafka" }],
  "flows": [{ "id": "steps", "kind": "left-to-right", "items": ["s1", "s2", "stage"], "same_size": false }]
}
```

### Nodes

| Field | Meaning |
|---|---|
| `id` | Unique id. Required. |
| `name` | Title. Required. The font shrinks down to 8 if the name is long. |
| `description` | Text under the name. Wraps by words onto up to three lines; the font shrinks down to 8 if needed. If it still does not fit, the build fails and names the node. |
| `technology` | Bottom line in square brackets. |
| `type` | Node type from `node.types.toml`: `frontend`, `backend` (default), `database`, `cloud`, `security`, `messagebus`, `external`, scenario types `step`, `condition`, `subscenario`, `exception`, and product types `stage`, `epic`, `story`. An unknown type fails the build. |
| `icon` | Brand icon: a file name without extension in `assets/brands/` (`<name>.svg` or `<name>.png`). |
| `href` | Link target, inserted as is. |
| `line` | Border: `solid` (default), `dashed`, `dotted`. |

All nodes of a diagram share one width: the smallest that fits every label.

### Containers

| Field | Meaning |
|---|---|
| `id` | Unique id. |
| `label` | Frame title, always in the top-left corner. |
| `contains` | Ids of nodes and nested containers directly inside. An item belongs to one container at most. Empty containers and cycles are errors. |
| `type` | Optional type from `node.types.toml`, the same table as for nodes. The frame and its title take the type's stroke colour, and the title starts with the type's icon: the icon, then the label, the icon centred on the centre line of the label text; the frame is filled with a pale tint of the type's node fill. Without `type` the frame is neutral. A type used only by a container still appears in the legend. An unknown type fails the build. |
| `href` | Link target of the container. The link is the frame title — the label and, on a typed container, the type icon: the cursor turns into a pointer over them and the title glows on hover. The frame line and its fill are not a link. |
| `line` | Frame line: `dashed` (default), `solid`, `dotted`. |

### Relations

| Field | Meaning |
|---|---|
| `id` | Optional; defaults to `r<index>`. |
| `from`, `to` | Node ids. Self-loops are not supported. |
| `label` | Text on the line. Wraps by words onto up to three lines. |
| `technology` | Line under the label, in square brackets. |
| `role` | `main` — part of the main story: main relations run left to right. Anything else is secondary. |
| `fan` | Fan id. Relations of one fan must share an end. |
| `line` | `solid` (default), `dashed`, `dotted`. |
| `href` | Link target: the line and the label become a link. |

### Fans

A fan groups relations with a shared end into one trunk with branches. `label` and `technology` are written once on the trunk; they are used only if at least one relation of the fan has no label of its own. If the routes of a fan share no segment — the fan has no trunk — the shared label is repeated on every branch. The shared label is placed on the root of the fan — the piece all its relations share, from the shared node to the first branch: the corridor of a fan block keeps room for it, so the root is made longer rather than the label moved to a branch. A shared label off the root costs `score.costs.fan_label_leaf` (30 by default) when the fan has a root — not when its relations leave the shared node on several sides, and not for a split fan; with 0 the label takes the piece of the fan's lines with the lowest label penalty. A fan whose relations all have labels of their own draws no shared label and pays nothing; the engine warns about such a fan once per run, naming the fan and its relations.

### Flows

A flow fixes the order of `items` (nodes or containers, at least two). A layout that breaks the order is invalid.

| `kind` | Next item is |
|---|---|
| `left-to-right` | strictly to the right |
| `top-to-bottom` | strictly below |
| `left-to-right-top-to-bottom` | to the right or below, never left or above |
| `row-by-row` | to the right within the same rows, or in any row below |
| `auto` | chosen by the search |
| `column` | in the next cell below, in the same column — strict |
| `row` | in the next cell to the right, in the same row — strict |

Items try to stand edge to edge on one line. Containers of a flow try to have one size; `same_size: true` makes the size strictly equal by stretching the frames. An item may not lie inside another item of the same flow.

#### Strict flows: `column` and `row`

The soft kinds leave a choice: in `top-to-bottom` the next item is below, yet it may stand to the left or to the right. The strict kinds leave none. The items of a `column` stand one under another in one column, the items of a `row` one after another in one row — in neighbouring cells, in order, with no gap. A layout that breaks this is invalid, not merely penalized. Use them for diagrams with one obvious arrangement: a list, a table, a tree of folders.

A node may stand in several strict flows. Strict flows that share items form a **rigid group**: the cells of all its nodes relative to each other follow from the spec, and the search moves the group only as a whole. The group is unfolded from the parent flow to its children: first the flow whose first item belongs to no other strict flow and from whose items the most other flows start, then the flows that start at an item already placed.

```json
"flows": [
  { "id": "folders", "kind": "row", "items": ["charts", "logbook", "crew"] },
  { "id": "charts_files", "kind": "column", "items": ["charts", "coast", "depths", "tides"] },
  { "id": "logbook_files", "kind": "column", "items": ["logbook", "spring", "autumn"] }
]
```

Here the row of folders is the parent, and every column hangs under its folder. A row and a column may cross in a shared item, and rows and columns may close into a grid.

Limits and errors of strict flows, all reported when the spec is read:

| Error | Cause |
|---|---|
| `strict flows form a cycle: flow F, item X` | following the rows to the right, or the columns down, comes back to X |
| `strict flows F and G: item X gets two cells …` | F and G put X into different cells |
| `strict flows F and G: items X and Y take one cell` | two different items land in one cell |
| `flow F: container X as an item of a column flow is not supported yet` | the items of a strict flow are nodes; containers are not supported yet |
| `flow F: items X and Y lie in different containers …` | the nodes of a strict flow lie directly in one container, or all outside containers |

A fan with a target in a rigid group is never drawn as a block: the flow outranks the fan.

## Commands

The binary finds its home folder — the one with `node.types.toml` — next to itself or up the directory tree. A binary moved elsewhere gets it with `--home`.

| Command | What it does |
|---|---|
| `genetic layout <spec> [--out <dir>] [--name <name>] [--seed N] [--budget <s>] [--evaluations N] [--threads N] [--previous <layout>] [--trace <dir>] [--quiet]` | Searches for a layout, writes `<name>-layout.json` and `<name>.svg`. |
| `genetic redraw <spec> --layout <file> [--json <file>]` | Draws the SVG from a saved layout in a fraction of a second. Use after editing texts or render settings. `--json` writes the exact score: total and terms. |
| `genetic preview <svg…> --output <html>` | One page with several diagrams and a theme toggle. |
| `genetic preview --markdown <md> --output <html>` | A Markdown page as HTML with its SVG images inlined: hover animations and a theme toggle work. Builds `docs/examples.html` from `docs/examples.md`. |
| `genetic bench <specs…> [--seeds 1,2,3] [--evaluations N \| --budget <s>] [--threads N] [--settings <toml>] [--json <file>]` | Score, evaluations and time per spec and seed. |
| `genetic check <specs…> [--placements N] [--placements-only] [--layout <file>] [--search] [--json] [--settings <toml>] [--home <dir>]` | Self-check of the engine on the specs: initial placements of seeds 1…N (39 by default) keep the flows and the rigid groups, routes are orthogonal and end on node sides, defects add up to the score, every move keeps the placement valid. `--placements-only` stops after the placements. `--layout` adds a saved layout of the single spec to the score check. `--search` runs short searches: the winner does not depend on the cut-off or on the thread count, and its geometry is sound. `--json` prints the report: valid placements, rigid groups, broken invariants. The exit code is non-zero when an invariant is broken — that is a bug of the engine, not of the spec. |
| `genetic defects-table [--json]` | The defect table: score terms, the defect each yields, its main move and fallback moves; `--json` adds the culprits, the reason of every move and `fallback_chance` of every row. |
| `genetic try <spec> [--layout <file>] [--split <fan>…] (--op <move> [--target <id>…] \| --put <node>=<row>,<column>… [--fresh] \| --defects) [--variant <name>]` | One move on a layout without a search: prints every variant with its score, writes the best one. Without `--layout` the move starts from the initial placement of seed 1 with no split fan; `--split <fan>` splits a fan before the move. Moves of `--op`: `move-unit`, `reroute`, `place-fan`, `compact`, `swap-containers`, `flow-kind`. `--op move-unit` takes the unit kind and its id as targets — `node <node>`, `fan <fan>`, `container <container>`, `group <node>` (the rigid group of strict flows the node stands in) — and for a node an optional third target, the goals: `cells` (near, line, flow, centre) or `trade`; without it — every goal. `--op reroute` without targets routes every relation anew; with targets the first is the restriction and the second its object: `edges <relation>`, `near <relation>`, `sides <relation>`, `fan-side <fan>`, `rails+ <node>`, `rails-`. `--op place-fan --target <fan>` gives every place of the fan. `--op compact` without targets gives every scope from every side and every unit; with targets the first is the scope — `empty`, `outer <side>`, `all <side>`, `unit <node> <side>` — and the side is `right`, `down`, `left` or `up`: the side the units move towards. `--op swap-containers` and `--op flow-kind` are the random moves of the search. `--put` puts nodes into cells; with `--fresh` every relation is routed anew, not only those of the moved nodes. `--defects` is the search's own choice: it prints the layout's defects in the search's order with their table rows, every move that fits them with its chance, and the best child of each move; `--defects --variant "<row>\|<move>"` keeps the best child of that move for the heaviest defect of the row. `--variant` with `--op` keeps only the variants whose operation name is the given text or starts with it and a space. |

Options shared by `layout` and `redraw`: `--settings <toml>`, `--node-types <toml>`, `--home <dir>`, `--out <dir>`, `--name <name>`, `--source-version <label>`.

- `--name` defaults to the spec file name without `.json` and a trailing `-spec`.
- `--budget` is CPU time of all threads in seconds, 300 by default. The search stops earlier when the best score has not changed for 15 generations; small diagrams take seconds.
- `--evaluations` limits the number of evaluated layouts instead of time. With the same seed the result is identical on any machine and with any thread count.
- `--previous` carries an earlier layout onto an edited spec: nodes keep their places when possible. The carried layout competes with fresh ones and wins only if it is not worse.
- `--trace` writes a search report: `index.html` with a score chart, lineages, mutations and a snapshot of every improvement.
- `--source-version` is an opaque label; it is stored in the layout and in the SVG attribute `data-source-version`.

## Output

### `<name>.svg`

A self-contained picture: styles for light and dark themes, the JetBrains Mono font, icons and the hover script are embedded. The theme follows the system; set `data-theme="dark"` or `"light"` on the `<svg>` element to force it. Hover highlighting and links need the SVG inline in a page or opened directly; inside `<img>` it is a static picture. The attribute `data-spec-hash` holds the hash of the spec, so a caller can detect a stale picture. Static renderers without CSS variable support (librsvg, for example) get the light theme: every `prop: var(--name)` declaration is preceded by a literal light value.

### `<name>-layout.json`

The layout genes: node cells, extra corridor rails, routing order and seed, forbidden port sides, split fans. `routing` stores the grid, routes and hub paths of the winner, so `redraw` repeats the picture exactly. `ids` maps gene indexes to node, relation (`from>to#n`) and fan names, which lets `--previous` carry the layout onto a changed spec. A layout without `routing` still loads: routes are recomputed. A layout without `ids` cannot be carried over.

## Settings

`settings.toml` holds every number of the engine with comments: search, initial placement, score, router, labels, sizes, compaction, rendering. It is embedded at build time. `--settings <file>` overrides only the keys it names; an unknown key stops the run.

Costs live in two tables. `[score.costs]` prices the picture and compares layouts. The router prices a route with the same `[score.costs]`: length, bends with their growth, crossings, arrows, shared ports; it has no costs of its own. `[labels.costs]` prices label places. Every behaviour is tuned by costs alone: for example, `score.costs.shared_port = 60`, `score.costs.shared_length = 1` and `placement.temporary_fan_chance = 0` give back separate lines with a penalty at a shared port; `search.chain_depth = 0` and `placement.main_path_chance = 0` turn off chains and the main path seeding. `score.costs.upward = 40` makes a main relation to a block above in the same column cost as much as one to a block below. `rising`, `falling`, `frame_align`, `frame_size` and `score.secondary_against_flow` set to 0 turn off the flow and frame refinements. Sibling frames of one size matter more than tight frames: `score.costs.frame_size` (40 per cell of width or height difference) outweighs `score.costs.container_empty` (16 per empty cell inside a frame), and `placement.uniform_frames_chance` (0.7) is the share of initial layouts where sibling frames start with one common shape; 0 turns that seeding off.

```toml
[render]
legend_title = "Key"
```

### Render settings

`render.label_background` sets the background plate under frame titles and relation labels. A plate has the canvas colour and hides what lies under the text.

| Value | Plates |
|---|---|
| `"auto"` | Default. A relation label gets a plate only where it lies over something: a relation line (its own included), a frame border, a node, another relation label or a frame title. Frame titles get none. |
| `"always"` | Every frame title and relation label. |
| `"never"` | None. |

`render.label_overlap_margin_pixels` is the room around a relation label that still counts as lying over in `"auto"`. A label without a plate keeps an invisible rectangle of the same size, so hover highlighting and links work over the same area in every mode. The setting changes the picture only: the score and the layout do not depend on it.

`render.container_fill_opacity` (default `0.3`) is the share of opacity a typed container keeps of its type's node fill: `1` fills the frame like a node, `0` leaves it empty. Each theme uses its own colours of the type. Nested typed frames add up, so every level stays visible. Node colours do not depend on the frames around them: every node has an opaque plate under its fill.

### Search settings

The search is driven by defects; the mechanism is described in [`algorithm.md`](algorithm.md), §3.

| Setting | Meaning |
|---|---|
| `search.defects_considered`, `search.defects_per_parent` | How many of the parent's heaviest defects are considered and how many one child answers. |
| `[search.defect_weights]` | Weight of a defect kind in the choice of a defect, as `kind = weight`; a missing kind weighs 1, 0 leaves the kind out. Kind names — `genetic defects-table`. |
| `search.unified.fallback_chance`, `fallback_chances` | A defect is answered with the main move of its table row; with this chance — with one of the row's fallbacks. `fallback_chances` sets the chance of single rows: `{ "fan loose" = 0.5, crossing = 0.3 }`. |
| `score.complete_defects` | Every score term yields a defect. `false` leaves only the rows without the `[complete_defects]` mark in `genetic defects-table`. |
| `search.random_move_chance`, `search.random_compact_chance` | Chances of the random moves `random_move` and `random_compact`; 0 — off. |
| `search.random_swap_containers`, `search.random_flow_kind` with `…_chance` | How the random move is called: `"off"` or `"chance"`. |
| `search.leaders` | Leading lineages; the best member of each tries every unit one cell left and up each generation. |
| `search.chain_depth`, `chain_beam`, `chain_leaders` | Chains of defect moves for the leaders; `chain_depth = 0` — off. |
| `search.compact_chain_depth`, `compact_reroute_near` | The `compact` move: how deep an occupied cell is freed by a chain; whether relations next to the moved nodes are routed anew. |
| `search.twins_lose_members`, `twin_grace_generations` | Twin rule: a lineage whose best member repeats the composition of a better lineage loses only those members during the first generations instead of dying whole. |
| `search.distinct_seed_compositions` | Initial lineages are the best layouts of distinct compositions. |

Experimental settings, off by default — the default value gives the scores without the feature: `search.unified.compact_outer`.

## Node types

`node.types.toml` has a section per type:

```toml
[backend]
order = 2                                  # legend position, smaller is further left
legend = "Service"                         # legend label
icon = "assets/icons/backend.svg"          # icon file
light = { fill = "rgba(52, 211, 153, 0.18)", stroke = "#059669" }
dark = { fill = "rgba(6, 78, 59, 0.4)", stroke = "#34d399" }
```

The icon is an SVG in a 16 × 16 square: lines use the stroke colour, elements with class `sigil-fill` use the fill colour. A relative `icon` path starts at the folder of the file that sets it. Add a type with a section and an icon file — no code changes. A container takes its frame colours from the same table: see `type` in [Containers](#containers).

`--node-types <file>` overrides only the fields it names, for example translated legend labels or your own icon next to that file:

```toml
[backend]
legend = "Serveur"
icon = "icons/gear.svg"
```

## Brands

`assets/brands/` holds product logos as `<name>.svg` or `<name>.png`. `brands.json` maps keywords in product names to icon names; the engine does not read it — it is there for callers that pick icons automatically.
