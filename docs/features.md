# Features

Everything an author of a diagram can use, by groups. Each row names the fields of the spec, the section of [`reference.md`](reference.md) with the rules, and the example of [`examples.md`](examples.md) that shows it — a minimal one where there is one, else a full one.

1. [Kinds of diagrams](#1-kinds-of-diagrams)
2. [Nodes](#2-nodes)
3. [Relations](#3-relations)
4. [Containers](#4-containers)
5. [Layout: fans, flows and the grid](#5-layout-fans-flows-and-the-grid)
6. [Types of the diagram](#6-types-of-the-diagram)
7. [Style](#7-style)
8. [Signals, hints and links](#8-signals-hints-and-links)
9. [Sequence](#9-sequence)
10. [Gantt chart](#10-gantt-chart)
11. [Commands and files](#11-commands-and-files)
12. [Embedding and hover](#12-embedding-and-hover)
13. [Project settings](#13-project-settings)

## 1. Kinds of diagrams

| № | Feature | Spec | Reference | Example |
|---|---|---|---|---|
| 1.1 | Architecture diagram: the layout is searched for | `kind` left out or `"architecture"` | [2.1.1](reference.md#211-architecture) | [1](examples.md#1-two-nodes-and-a-relation), [20](examples.md#20-architecture-a-starport-cargo-exchange) |
| 1.2 | Data model: entities with their attributes | nodes of the type `table` with a `table` | [Tables](reference.md#221-tables) | [11](examples.md#11-tables), [21](examples.md#21-data-model-the-freight-ledger) |
| 1.3 | Sequence diagram: one exchange in time, drawn at once | `"kind": "sequence"` | [2.1.2](reference.md#212-sequence) | [18](examples.md#18-sequence), [22](examples.md#22-sequence-a-crate-leaves-the-starport) |
| 1.4 | Gantt chart: works on a time scale, drawn at once | `"kind": "gantt"` | [2.1.3](reference.md#213-gantt-chart) | [19](examples.md#19-gantt-chart), [23](examples.md#23-gantt-chart-the-refit-of-a-starport) |
| 1.5 | Process: steps in lanes and phases | a `grid`, scenario node types | [2.7](reference.md#27-grid) | [17](examples.md#17-grid), [24](examples.md#24-process-a-freighter-unloads) |

## 2. Nodes

| № | Feature | Spec | Reference | Example |
|---|---|---|---|---|
| 2.1 | A box with a name | `nodes`: `id`, `name` | [2.2](reference.md#22-nodes) | [1](examples.md#1-two-nodes-and-a-relation) |
| 2.2 | Node types: colour, icon, legend | `type` | [2.2](reference.md#22-nodes) | [2](examples.md#2-node-types) |
| 2.3 | Scenario types: steps, conditions, subscenarios, exceptions | `type`: `step`, `condition`, `subscenario`, `exception` | [2.2](reference.md#22-nodes) | [2](examples.md#2-node-types) |
| 2.4 | A description under the name | `description` | [2.2](reference.md#22-nodes) | [3](examples.md#3-texts-and-brand-icons) |
| 2.5 | A technology in brackets | `technology` | [2.2](reference.md#22-nodes) | [3](examples.md#3-texts-and-brand-icons) |
| 2.6 | A brand icon of a product | `icon` | [5.2](reference.md#52-brands) | [3](examples.md#3-texts-and-brand-icons) |
| 2.7 | A large picture beside the text, with a quiet animation | `picture` | [5.4](reference.md#54-pictures) | [10](examples.md#10-pictures) |
| 2.8 | A table: rows of short texts, bold cells | `table` | [Tables](reference.md#221-tables) | [11](examples.md#11-tables) |
| 2.9 | Children: the parts of a node as framed rows | `children` | [Children](reference.md#222-children) | [12](examples.md#12-children) |
| 2.10 | Tags: coloured plates explained in the legend | `tags` of the spec and of a node | [Tags](reference.md#29-tags) | [13](examples.md#13-tags) |
| 2.11 | A brand icon found by the product name | `brand` of a node or a child | [5.2](reference.md#52-brands) | — |
| 2.12 | A shape: the usual outline of a kind of thing — a barrel, a document, a gateway —, or an outline of one's own | `shape`, `padding`, `text` | [Shapes](reference.md#224-shapes) | [8](examples.md#shapes) |

## 3. Relations

| № | Feature | Spec | Reference | Example |
|---|---|---|---|---|
| 3.1 | An arrow with a label | `relations`: `from`, `to`, `label` | [2.3](reference.md#23-relations) | [1](examples.md#1-two-nodes-and-a-relation) |
| 3.2 | A technology under the label | `technology` | [2.3](reference.md#23-relations) | [3](examples.md#3-texts-and-brand-icons) |
| 3.3 | The main story sets the reading direction | `"role": "main"` | [2.3](reference.md#23-relations) | [4](examples.md#4-the-main-story) |
| 3.4 | Step numbers on plates | a label that starts with `1.` | [2.3](reference.md#23-relations) | [4](examples.md#4-the-main-story) |
| 3.5 | A kind of relation with a look of its own | `type` | [2.5](reference.md#25-types) | [8](examples.md#kinds-of-relations) |

## 4. Containers

| № | Feature | Spec | Reference | Example |
|---|---|---|---|---|
| 4.1 | A frame with a title around nodes | `containers`: `id`, `label`, `contains` | [2.4](reference.md#24-containers) | [6](examples.md#6-containers) |
| 4.2 | Frames inside frames | a container in `contains` | [2.4](reference.md#24-containers) | [7](examples.md#7-nested-and-typed-containers) |
| 4.3 | A frame of a type: its colour, icon and tint | `type` | [2.4](reference.md#24-containers) | [7](examples.md#7-nested-and-typed-containers) |
| 4.4 | A frame of a shape: a folder, a cube, a cloud | `shape`, `padding` | [2.4](reference.md#24-containers) | — |

## 5. Layout: fans, flows and the grid

| № | Feature | Spec | Reference | Example |
|---|---|---|---|---|
| 5.1 | A fan: relations with a shared end as one trunk | `fans`, relation `fan` | [2.8](reference.md#28-fans) | [15](examples.md#15-fans) |
| 5.2 | A soft flow: an order of nodes or frames, either way along an axis | `flows`: `kind` `auto`, `left-to-right`, `right-to-left`, `top-to-bottom`, `bottom-to-top`, `left-to-right-top-to-bottom` | [2.6](reference.md#26-flows) | [16](examples.md#soft-flows), [16](examples.md#up-and-to-the-left) |
| 5.3 | A strict flow: a fixed row or column | `flows`: `kind` `row`, `column` | [2.6](reference.md#26-flows) | [16](examples.md#strict-rows-and-columns) |
| 5.4 | A tree of strict flows | strict flows that share nodes | [2.6](reference.md#26-flows) | [16](examples.md#strict-rows-and-columns) |
| 5.5 | Lanes: who does what | `grid.rows`, node `row` | [2.7](reference.md#27-grid) | [17](examples.md#lanes) |
| 5.6 | Phases: what happens when | `grid.columns`, node `column` | [2.7](reference.md#27-grid) | [17](examples.md#a-table) |
| 5.7 | A table of rows and columns | `grid.rows` and `grid.columns`, `border`, `drawing` | [2.7](reference.md#27-grid) | [17](examples.md#a-table) |
| 5.8 | The look of a row or a column: a type, a line, a rich title | band `type`, `line`, `description`, `picture`, `href` | [2.7.1](reference.md#271-rows) | [17](examples.md#the-look-of-rows-and-columns) |
| 5.9 | A container in a cell of the grid | container `row`, `column` | [2.7](reference.md#27-grid) | — |
| 5.10 | Ports: two lines between neighbours side by side | chosen by the routing | [2.3](reference.md#23-relations) | — |
| 5.11 | Ports: the lines of a side spread evenly in the order of where they go, no two ends touching | chosen by the routing | [2.3](reference.md#23-relations) | — |

## 6. Types of the diagram

| № | Feature | Spec | Reference | Example |
|---|---|---|---|---|
| 6.1 | Types of a spec: new ones, or fields of the configured ones | `types` | [2.5](reference.md#25-types) | [8](examples.md#kinds-of-relations) |
| 6.1a | A type of types, a list of types, any attribute in a type, the reset | `type`, `"unset"` | [2.5](reference.md#25-types) | [2](examples.md#types-as-a-library) |
| 6.1b | A library of types in a project | `[types.<name>]` of `genetic.toml` | [5.3](reference.md#53-types) | [2](examples.md#types-as-a-library) |
| 6.2 | The look of the lines of a type: colour, width, line | `color`, `color_dark`, `width`, `line` | [2.5](reference.md#25-types) | [8](examples.md#kinds-of-relations) |
| 6.3 | Heads from a catalogue: arrows, shapes, strokes | `start`, `end` | [2.5](reference.md#25-types) | [8](examples.md#kinds-of-relations) |
| 6.4 | ER crow's feet | `start`, `end`: `er-one`, `er-zero-many` … | [2.5](reference.md#25-types) | [21](examples.md#21-data-model-the-freight-ledger) |
| 6.5 | A relation takes the look of its source's type | a type of nodes with a line look | [2.5](reference.md#25-types) | [8](examples.md#kinds-of-relations) |
| 6.6 | Bands: wide arrows for the main flow | `band` | [2.5](reference.md#25-types) | [8](examples.md#bands) |
| 6.7 | The legend: one item per label and look, looks of one label side by side; tags | `legend`, `legend: false` | [2.5.2](reference.md#252-legend) | [2](examples.md#2-node-types), [8](examples.md#legend-groups) |
| 6.8 | Own CSS of a type or an element | `css` | [2.5](reference.md#25-types) | [8](examples.md#own-css) |

## 7. Style

| № | Feature | Spec | Reference | Example |
|---|---|---|---|---|
| 7.1 | Solid, dashed and dotted lines of nodes, frames and relations | `line` | [2.2](reference.md#22-nodes) | [8](examples.md#lines) |
| 7.2 | A cut corner of a node or a child | `corner` | [2.2](reference.md#22-nodes) | [8](examples.md#corners-and-links) |
| 7.3 | The volume of a node: a tile or a stack of cards | node `style.volume` | [2.2](reference.md#22-nodes) | [8](examples.md#volume-face-and-shadow) |
| 7.4 | A lit face of every node | `style.face` | [2.10](reference.md#210-style) | [8](examples.md#volume-face-and-shadow) |
| 7.5 | A soft shadow under the nodes | `style.shadow` | [2.10](reference.md#210-style) | [8](examples.md#volume-face-and-shadow) |

## 8. Signals, hints and links

| № | Feature | Spec | Reference | Example |
|---|---|---|---|---|
| 8.1 | Signals: dots drift along the lines | `style.animation` | [2.10](reference.md#210-style) | [5](examples.md#5-signals) |
| 8.2 | The word a line carries, or a list of them | `signal` | [2.3](reference.md#23-relations) | [5](examples.md#5-signals) |
| 8.3 | The answer that drifts back | `reply` | [2.3](reference.md#23-relations) | [5](examples.md#5-signals) |
| 8.4 | Hints: paragraphs on any element under the resting pointer | `hint` of a relation, a node, a child, a container, a tag, a band of the grid | [2.2](reference.md#22-nodes) | [14](examples.md#14-hints) |
| 8.5 | Links on nodes, children, frames, relations and grid titles | `href` | [2.2](reference.md#22-nodes) | [8](examples.md#corners-and-links) |

## 9. Sequence

| № | Feature | Spec | Reference | Example |
|---|---|---|---|---|
| 9.1 | Participants in a row, steps top to bottom | the order of `nodes` and `relations` | [2.1.2](reference.md#212-sequence) | [18](examples.md#18-sequence) |
| 9.2 | Work inside a node: a loop | a relation with `from` = `to` | [2.3](reference.md#23-relations) | [18](examples.md#18-sequence) |
| 9.3 | Blocks of steps: `alt`, `opt`, `loop`, `par` … | a container of relation `id`s, its `type` | [6.3](reference.md#63-exchange-step-by-step) | [18](examples.md#18-sequence) |
| 9.4 | A frame around participants of one system | a container of nodes | [2.4](reference.md#24-containers) | [22](examples.md#22-sequence-a-crate-leaves-the-starport) |
| 9.5 | Activation bars read from the arrows | `activate`, `deactivate`, `style.activations` | [2.1.2](reference.md#212-sequence) | [18](examples.md#18-sequence) |
| 9.6 | Signals walk the steps in order | `style.animation`, `signal`, `reply` | [2.10](reference.md#210-style) | [18](examples.md#18-sequence) |

## 10. Gantt chart

| № | Feature | Spec | Reference | Example |
|---|---|---|---|---|
| 10.1 | A scale of segments, fine near today and coarse further on | `scale` | [2.1.3](reference.md#213-gantt-chart) | [19](examples.md#19-gantt-chart) |
| 10.2 | The today line, fixed or the reader's day | `today` | [2.1.3](reference.md#213-gantt-chart) | [19](examples.md#19-gantt-chart) |
| 10.3 | Works as bars, milestones as diamonds | node `start`, `end` | [2.1.3](reference.md#213-gantt-chart) | [19](examples.md#19-gantt-chart) |
| 10.4 | Statuses | node `type`: `done`, `planned`, `on-track`, `off-track` | [2.1.3](reference.md#213-gantt-chart) | [19](examples.md#19-gantt-chart) |
| 10.5 | The part done | `progress` | [2.1.3](reference.md#213-gantt-chart) | [19](examples.md#19-gantt-chart) |
| 10.6 | Groups as bands, two levels deep, with descriptions and pictures | `containers`, `description`, `picture` | [2.1.3](reference.md#213-gantt-chart) | [23](examples.md#23-gantt-chart-the-refit-of-a-starport) |
| 10.7 | Dependencies | `relations` | [2.1.3](reference.md#213-gantt-chart) | [23](examples.md#23-gantt-chart-the-refit-of-a-starport) |
| 10.8 | A milestone right after its work | `flows` | [2.1.3](reference.md#213-gantt-chart) | [19](examples.md#19-gantt-chart) |

## 11. Commands and files

| № | Feature | Spec | Reference | Example |
|---|---|---|---|---|
| 11.1 | Check the spec, advise and draw: one command after every edit | `genetic draw` | [3.1](reference.md#31-command-draw) | — |
| 11.2 | No search while the layout fits the spec; a search from the old layout when the structure changes, or anew | `draw`, `--relayout` | [3.1](reference.md#31-command-draw) | — |
| 11.3 | The time limit of a search | `--timeout` | [3.1](reference.md#31-command-draw) | — |
| 11.4 | Several specs by a mask: a file that is not a spec is skipped, an error does not stop the run | `genetic draw diagrams/*.json` | [3.1](reference.md#31-command-draw) | — |
| 11.5 | Three levels of message: errors, warnings, advice | `ERROR:`, `warning:`, `advice:` | [Messages](reference.md#313-output-and-messages) | — |
| 11.6 | One file: the picture carries its spec and layout | `genetic spec` | [3.2](reference.md#32-command-spec), [internals](internals.md) | — |
| 11.7 | Where to write and under which name | `--out`, `--name` | [3.1](reference.md#31-command-draw) | — |
| 11.8 | A picture saved by draw.io is not overwritten without a word | `--force` | [3.1](reference.md#31-command-draw), [4.5](reference.md#45-drawio) | — |
| 11.9 | Drawing at once with no search, an arrangement built by rules, for diagrams made on the fly | `--quick` | [3.1.4](reference.md#314-quick-drawing) | — |

## 12. Embedding and hover

| № | Feature | Spec | Reference | Example |
|---|---|---|---|---|
| 12.1 | The picture as a file: hover, links and the theme from the address | `<object>`, `#dark`, `#light` | [4.1](reference.md#41-object) | — |
| 12.2 | The picture inline in a page | `<svg>`, `data-theme` | [4.2](reference.md#42-inline) | — |
| 12.3 | The picture as an image: signals move, nothing answers the pointer | `<img>`, Markdown | [4.3](reference.md#43-image) | — |
| 12.4 | Hover: a node with its neighbours, a relation with its ends, a tag, a type of the legend | — | [4.4](reference.md#44-motion) | [13](examples.md#13-tags) |
| 12.5 | Light and dark themes in one file | — | [4.1](reference.md#41-object) | — |
| 12.6 | The picture is also a draw.io diagram: nodes, connectors at their ports and bends, frames, the legend, both themes; the spec inside | `--drawio` | [4.5](reference.md#45-drawio), [internals](internals.md#8-the-drawio-diagram) | [9](examples.md#9-drawio) |

## 13. Project settings

| № | Feature | Spec | Reference | Example |
|---|---|---|---|---|
| 13.1 | Settings of a project beside its diagrams | `genetic.toml` | [5.1](reference.md#51-the-project-folder) | — |
| 13.2 | The title of the legend | `[legend] title` | [5.1](reference.md#51-the-project-folder) | — |
| 13.3 | A default style of every diagram | `[style]` | [5.1](reference.md#51-the-project-folder) | — |
| 13.4 | Your own brand icons, found by `icon` or by a product name | `brands/`, `brands.json` | [5.2](reference.md#52-brands) | — |
| 13.5 | Your own node types | `[types.<name>]` of `genetic.toml`, `node.types.toml` | [5.3](reference.md#53-types) | — |
| 13.6 | Your own node pictures | `pictures/<name>.svg` | [5.4](reference.md#54-pictures) | [10](examples.md#10-pictures) |
| 13.7 | Tags shared by every diagram of a project: one colour in all | `[tags.<id>]` of `genetic.toml` | [5.1](reference.md#51-the-project-folder), [Tags](reference.md#29-tags) | — |
| 13.8 | Every picture of a project a draw.io diagram | `[picture] drawio` of `genetic.toml` | [5.1](reference.md#51-the-project-folder) | — |
| 13.9 | Pictures of a project without the credit in the corner | `[picture] credit` of `genetic.toml` | [5.1](reference.md#51-the-project-folder), [Legend](reference.md#252-legend) | — |
