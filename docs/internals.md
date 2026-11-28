# Internals

The SVG file Genetic writes: what is inside it, for those who debug a picture or write a tool around it. How to draw and embed a picture is in [`reference.md`](reference.md); how the engine finds a layout is in [`algorithm.md`](algorithm.md).

## 1. The file

One file, `<name>.svg`, holds everything: the drawing, its styles and scripts, the font, the icons, and — after the drawing — the spec it was drawn from and, for an architecture diagram, the layout. A sequence and a Gantt chart carry no layout: they are drawn from the spec alone. A picture drawn with `--drawio` carries the spec and the layout inside its draw.io diagram instead, and so does a file draw.io saved from it — §8.

```text
<svg …>                                  the root
  <style>                                fonts and styles of both themes
  <defs>                                 arrow heads, glow, shadow and gradient filters
  <rect class="c-canvas">                the canvas
  <!-- Frames -->       <g>…</g>         containers, blocks of steps, the grid
  <!-- Relations -->    <g>…</g>         the lines with their hit rails and signal dots
  <!-- Nodes -->        <g>…</g>         one group per node
  <!-- Relation labels --> <g>…</g>
  <!-- Frame titles -->  <g>…</g>
  <g class="signal-layer">               the words the signals carry
  <g data-legend="">                     the legend
  <a class="genetic-credit">             the credit in the bottom-right corner: a mark and the signature, a link
  <foreignObject class="genetic-hint-holder">  the block of the hints, in a picture with a hint
  <script>                               the hover script and the scripts a picture needs
  <metadata id="genetic-spec">           the spec, word for word
  <metadata id="genetic-layout">         the layout, one line of JSON
</svg>
```

A Gantt chart has a layer of its own, `<!-- Gantt chart -->`, under the frames: its bands, header, periods and today line. A sequence draws its nodes with their trunks and activation bars before the relations.

| The picture | The spec and the layout |
|---|---|
| Drawn by Genetic | `<metadata id="genetic-spec">` and `<metadata id="genetic-layout">` — §6, §7 |
| Drawn by Genetic with `--drawio` | No metadata: the root cell of the draw.io diagram in the `content` attribute of the root — §8 |
| Saved by draw.io from a picture with the diagram | The same root cell: draw.io keeps it; the rest of the file is draw.io's own |

## 2. The root

```html
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 720" width="1280" height="720"
     role="img" aria-label="…" data-spec-hash="3f1c9a2b7d40"
     data-generator="https://github.com/shadrenkov/genetic">
  <!-- Drawn by Genetic: https://github.com/shadrenkov/genetic -->
```

| Attribute | Meaning |
|---|---|
| `viewBox`, `width`, `height` | The canvas in pixels. |
| `role="img"`, `aria-label` | The picture for a screen reader: the `title` of the spec, else the name of the file. |
| `data-spec-hash` | The hash of the spec file the picture was drawn from: a tool compares it with the spec to find a stale picture. A file with a draw.io diagram and without it was saved by draw.io — §8. |
| `data-generator` and the comment after the root | Where Genetic lives: its repository, in every picture. |
| `content` | With `--drawio` only, the last attribute: the draw.io diagram — §8. |
| `data-theme` | Not written. A page sets it to `light` or `dark`; a picture opened on its own takes it from the end of its address, `#dark` or `#light`. Without it the system theme applies. |

## 3. Styles and theme

The `<style>` element holds the subsets of the JetBrains Mono font the text of the picture needs, as base64 WOFF2, after its notice, and the styles of the diagram. The colours are CSS variables declared three times: for `svg` and `svg[data-theme="light"]`, for `svg[data-theme="dark"]`, and for `svg:not([data-theme])` under `prefers-color-scheme: dark`. The colours of the types — `--<type>-fill`, `--<type>-stroke` — are written the same way from the types of the three layers; a look an element sets itself is a type of the engine's making, `<type>__<n>`, written as any other. The CSS of a type is one rule, `.css-<type>, [data-edge-kind="<type>"], [data-legend-semantic-kind="<type>"] { … }` — a node holds its body in a group `css-<type>` inside its own, so the glow and the dimming of the hover do not replace the author's filter and opacity —, and its stroke declarations a second, `.css-<type>, .outline-<type>, path[data-edge-kind="<type>"] { … }`: the border of a node and the swatch and sample of its legend item carry `outline-<type>`; a typed frame and a child carry the class `css-<type>`. Rules a picture does not use — the look of a sequence, of a volume, of a grid table, of a Gantt chart — are not written.

## 4. Elements

The hover script finds what to light by these attributes; a tool may read them too. `data-node-kind` and the other `-kind` attributes name the type an element is drawn as, which may be one of the engine's making; a page styles the elements by their classes `type-<id>`, one per type each is made of — [Types](reference.md#25-types).

| Element | Attributes |
|---|---|
| Node: `<g id="node-<id>">` | `data-node-id`, `data-node-label`, `data-node-kind` (its type), `data-node-tags`, `data-node-child-kinds` (the types of its children), `data-node-frames` (the containers around it), `aria-label` (its texts), `tabindex`. |
| Relation: `<path>` | `data-edge-id`, `data-edge-from`, `data-edge-to`, `data-edge-kind` (its type, when the type has a look), `data-edge-label`; `data-flow-d`, the whole line of a path drawn in parts — cut by crossing gaps, or cut where a line of its look drawn before it runs: a trunk the lines share is drawn once, by the first, which also draws the head at an end they share. An invisible wide `relationship-hit-rail` with `data-hit-edge` takes the pointer; it runs the relation's whole route. The hover draws a lit line whole by `data-flow-d`, its trunk and its shared head with it, and the pointer on a trunk lights every line whose rail runs there. |
| Frame | `data-frame-id` on its outline, `data-frame-title` on its title; a block of steps adds `data-frame-steps`. |
| Grid table | `data-grid-cells` on the tints and the title cells, `data-grid-title` on a title cell; its cells are frames that are not seen. |
| Tag plate | `data-tag-id`, on a node and in the legend. |
| Legend | `data-legend` on its group; an item carries the type it explains in `data-legend-semantic-kind`, or the tag in `data-tag-id`. The caption of a group of marks names the types of every mark of the group in `data-legend-kinds` and their tags in `data-legend-tags`. |
| Credit | `class="genetic-credit"` on its link — a group when it has no address —, its `<title>` the text of the credit. The layout and the geometry do not see it, and the draw.io diagram leaves it out. |
| Hint | `data-hint` on the element that shows it, the HTML of the hint — a plain hint as paragraphs —: the hit rail of a relation, the group of a node — of a participant of a sequence, a group around its head —, a group of a child, a tag plate, the face of a frame, `data-frame-border` along the border of a block of steps, a title cell of a grid table, the label of a Gantt group. The label of a relation with a hint has a `genetic-hint-underline` path. The HTML is escaped in the attribute. The block is `<foreignObject class="genetic-hint-holder">` holding `<div class="genetic-hint">`, which holds the elements of the hint while it is open; `data-hint-open` on the holder while it shows. |
| Sequence | `data-trunk-of` on the line under a node, `data-bar-of` on an activation bar. |
| Gantt chart | `data-today-x` and `data-today-periods` on the today line, which its script moves to the reader's day. |

The table of a grid is the geometry `GridGeometry` of the geometry file. A grid with `area_map` adds `areas`: the title cells of its named areas, laid out as the title cells of the bands and written like them; the list is left out when the grid names none, so a grid without areas has the same geometry as before. Its `separators` may be pieces of a line: a separator along a line between bands is cut where an area spans the line, one piece per run of bands left. A reader draws every piece as a path of its own and does not join them.

Signal dots are `<g class="signal-word">` groups that ride their lines by SMIL animation: they need no script.

## 5. Scripts

Every picture carries the hover script: a node lights its neighbours and relations, a relation its ends, a tag or a type of the legend its nodes. Further scripts are written only into the pictures that need them: the hints of a picture with a hint, the today line of a Gantt chart, the blocks of steps and the step-by-step hover of a sequence, the title cells of a grid table, and the kinds of relations of the legend. The scripts run where the picture runs scripts — opened on its own, in `<object>` or inline — and not in `<img>`.

## 6. The spec

```html
<metadata id="genetic-spec"><![CDATA[ …the spec file, byte for byte… ]]></metadata>
```

The text of the spec file as it was read; its fields are described in [`reference.md`](reference.md#2-spec). `genetic spec <picture>` takes it out. A `]]>` inside the text is split as `]]]]><![CDATA[>`.

A picture drawn with `--drawio` has no such element: the spec is `genetic_spec` of the root cell of its draw.io diagram, in base64 — §8 —, and so is it in a file draw.io saved. `genetic spec` reads the metadata when it is there, else that cell. A tool that reads the metadata itself reads that cell too, or calls `genetic spec`.

## 7. The layout

```html
<metadata id="genetic-layout"><![CDATA[ {"format_version":1, …} ]]></metadata>
```

One line of JSON — with `--drawio`, `genetic_layout` of the root cell of the draw.io diagram in base64 instead (§8) —, written by `genetic draw` after a search and read by the next `draw`: while it fits the spec the picture is drawn from it without a search; otherwise it is the previous layout, carried onto the edited spec. A picture drawn without a search carries the placement of its layout, written anew: the routes and routing genes an older layout carried are dropped, and the score is that of this drawing, so a layout written by another engine or by hand does not pass on a score its picture no longer has. The commands for tools that read it are in [`algorithm.md`](algorithm.md#10-developer-commands).

| Field | Meaning |
|---|---|
| `format_version` | 1. |
| `engine_version` | The version of the engine that wrote it. |
| `spec_hash` | The hash of the spec without its `style`. |
| `structure_hash` | The hash of the structure the search worked on: nodes with the slots they span, containers, relations and their ends, fans, flows, the grid, the room of heads and bands. While the spec gives the same hash the layout fits and `draw` makes no search — [`algorithm.md`](algorithm.md#5-after-the-search-pipeliners). A layout without it never fits: `draw` searches anew; optional. |
| `random_seed` | The seed of the search, 1 by default. |
| `score` | `total` and `parts`: the score and its terms; lower is better. |
| `stats` | The search: `evaluations`, `generations`, `milliseconds`, `cpu_milliseconds`, `threads`, `stopped_because`; optional. |
| `genes` | What the search found — below. |
| `routing` | The routes an older engine drew the picture with — below; read and not used: a picture's routes are its placement laid afresh ([`algorithm.md`](algorithm.md#5-after-the-search-pipeliners), §5). |
| `ids` | Names of what the genes count by index — below; optional. |

`genes` — every list is by the index of a node, a relation, a fan or a flow in the spec:

| Field | Meaning |
|---|---|
| `row`, `column` | The slot of every node: the top slot of a tall one. Frames have no genes: a frame is drawn around the slots of its nodes. |
| `extra_column_rails`, `extra_row_rails` | Extra rails of the corridor before a column or a row. |
| `routing_order`, `routing_seed` | The order the relations are routed in: `primary-first`, `fans-first`, `long-first`, `degree-first` or `random`, and its seed. Written at their defaults and not read: every routing takes one fixed order, main relations first, with no seed — [`algorithm.md`](algorithm.md#3-search-evolutionrs), step 9. |
| `avoided_sides` | By relation: the sides it may not leave by (`outgoing`) or enter by (`incoming`), 0 right, 1 bottom, 2 left, 3 top. |
| `split_fans` | The fans routed line by line instead of as a block. |
| `loose_fans` | The fans that could be blocks and are not: routed as one tree, without the price of a split; optional. |
| `flow_kinds` | The kind of every flow, the one the search chose for `auto`; optional. |
| `split_at_source` | The relations whose first turn takes the rail nearer to their source; optional. |
| `fan_hub_sides` | By fan: the side of the shared node a fan routed as one tree leaves by — 0 to 3 as above, or a code for each line by its own side or line by line; optional. |
| `avoided_ports` | By relation: the port offsets it may not take at its `source` and at its `target`, with more ports a side, or the one port it must take there, by side and offset (`source_pin`, `target_pin`); optional. |
| `routed_before` | Pairs of relations: the first is routed just before the second where the routing order puts it after; optional. |
| `trunk_offsets` | By fan routed as one tree: how many rails the members' turn onto its trunk stands at least from their side of its corridor, the trunk moved over so the pieces before it hold their labels; optional. |

The routing fields of `genes` — `extra_column_rails`, `extra_row_rails`, `routing_order`, `routing_seed`, `avoided_sides`, `split_at_source`, `fan_hub_sides`, `avoided_ports` but its pins, `routed_before`, `trunk_offsets` — are written at their empty defaults and not read: an older layout's are ignored. The pins of `avoided_ports` stay: a given end held at its port.

`routing` — written by older engines: the slot layout and the routes in rails. It is read and not used.

`ids` — `nodes`, the node ids in the order of `row` and `column`; `edges`, every relation as `from>to#n`, n counting the relations of one pair; `split_fans` and `loose_fans`, the fans of the genes by the names of their relations (`hub_fans`, of older layouts, is read and not used). By these names `draw` carries an old layout onto an edited spec: kept nodes keep their slots, new ones are fitted in, a renamed id is a new node.

An optional field that is missing reads as empty, so a layout written by an older engine is drawn as before. A layout of another set of nodes does not fit: `draw` searches, carrying the kept nodes by their ids.

## 8. The draw.io diagram

A picture drawn with `--drawio` also carries a draw.io diagram — [`reference.md`](reference.md#45-drawio). How the engine builds it — [`algorithm.md`](algorithm.md#13-drawio-drawiors).

```html
<svg xmlns="http://www.w3.org/2000/svg" viewBox="…" … data-generator="…" content="&lt;mxfile host=&quot;genetic&quot; …&gt;…&lt;/mxfile&gt;">
  …the drawing as without the option, without the two metadata elements…
</svg>
```

- `content` is the last attribute of the root. Its value is an `<mxfile>`, uncompressed, escaped as an XML attribute: `&` first, then `<`, `>`, `"`. Browsers ignore it; draw.io opens the file as the diagram it holds.
- The file differs from the picture drawn without the option in two places only: the `content` attribute, and the absence of `<metadata id="genetic-spec">` and `<metadata id="genetic-layout">`. The spec and the layout are carried once, in the diagram, where a save in draw.io keeps them.

```xml
<mxfile host="genetic" agent="Genetic <engine version>">
  <diagram id="genetic" name="<title>">
    <mxGraphModel dx="0" dy="0" grid="0" page="0" pageWidth="<width>" pageHeight="<height>">
      <root>
        <object id="0" label="" genetic_spec="<base64>" genetic_layout="<base64>" genetic_engine="<version>">
          <mxCell/>
        </object>
        <mxCell id="1" parent="0"/>
        <object id="node:api" label="…" tooltip="" genetic_kind="node" genetic_id="api" genetic_type="backend" …>
          <mxCell style="rounded=1;…;points=[[1,0.5,0],[0.5,1,0]];" vertex="1" parent="1">
            <mxGeometry x="…" y="…" width="…" height="…" as="geometry"/>
          </mxCell>
        </object>
        <object id="relation:web&gt;api#1" label="…" tooltip="" genetic_kind="relation" genetic_id="…" genetic_from="web" genetic_to="api">
          <mxCell style="edgeStyle=orthogonalEdgeStyle;…;exitX=…;exitY=…;entryX=…;entryY=…;…" edge="1" parent="1" source="node:web" target="node:api">
            <mxGeometry x="…" y="0" relative="1" as="geometry">
              <Array as="points"><mxPoint x="…" y="…"/>…</Array>
              <mxPoint x="…" y="…" as="offset"/>
            </mxGeometry>
          </mxCell>
        </object>
        …
      </root>
    </mxGraphModel>
  </diagram>
</mxfile>
```

One page, the size of the canvas, named by the `title`. The cells follow in the order of the layers of the picture; a cell inside a frame, a node, a participant, the legend or the table of a grid names it as `parent`, its box relative to it. Connectors stay on the layer `1` with their bends absolute.

**The Genetic data** — attributes of the root cell, `id="0"`:

| Attribute | Contents |
|---|---|
| `genetic_spec` | The spec file, byte for byte, in base64. |
| `genetic_layout` | The layout line of §7, in base64; absent for a sequence and a Gantt chart. |
| `genetic_engine` | The version of the engine that wrote the diagram. |

**Ids:**

| Element | `id` |
|---|---|
| Node | `node:<id>` |
| Relation | `relation:<from>><to>#<n>`, n counting the relations of one pair from 1 — the name the layout gives it in `ids.edges` |
| Part of a node | `node:<id>/icon`, `/brand`, `/picture`, `/table`, `/child:<n>` with its own `/icon` and `/brand`, `/tag:<tag id>` with its `/picture` |
| Container, band of a grid drawn as lanes or phases, group of a Gantt chart | `frame:<id>`; its type icon `frame:<id>/icon`; a border shared with the band before it `frame:<id>/divider:left` or `/divider:top` |
| Table of a grid | `grid`, its rows `grid/row:<n>`, its cells `grid/cell:<row>,<column>`, its title cells `grid/title:<band id>` with `/icon` and `/picture` |
| Legend | `legend`, its title `legend/title`; a type `legend/<type>` with `/swatch` and `/line`; a tag `legend/tag:<tag id>` with `/meaning` and `/picture` |
| Sequence | `participant:<id>` — the group —, `node:<id>`, `node:<id>/trunk`, `node:<id>/bar:<n>`; steps as relations, blocks of steps as frames |
| Gantt chart | `node:<id>` for a work or a milestone, its part done `node:<id>/progress`, `period:<n>`, `band:<n>` for the works outside every group, `today` |

**Marks.** Every cell but draw.io's root and layer carries `genetic_kind` — `node`, `relation`, `frame`, `divider`, `grid`, `grid-row`, `grid-cell`, `title`, `legend` and its parts `legend-title`, `legend-swatch`, `legend-line`, `legend-item`, `legend-tag`, `legend-meaning`, `child`, `tag`, `table`, `icon`, `brand`, `picture`, `participant`, `lifeline`, `activation`, `period`, `bar`, `milestone`, `progress`, `today` — and `genetic_id`, the id of the spec element; a part names its node's. Further marks by kind:

| Kind | Marks |
|---|---|
| node | `genetic_type`, `genetic_tags` (ids, space-separated), `genetic_frames` (the containers around it, inner first) |
| relation | `genetic_from`, `genetic_to`, `genetic_type` (when its type has a look), `genetic_fan`, `genetic_role` (`main`); a step of a sequence also `genetic_block` (the innermost block of steps) |
| frame | `genetic_type`; a band of a grid `genetic_band`, `row` or `column` |
| title cell of a grid table | `genetic_band`, `genetic_type` |
| part of a frame | `genetic_frame` |
| child, tag, part of a node | `genetic_node`; a tag also `genetic_tag` |
| bar of a Gantt chart | `genetic_type` (the status), `genetic_progress` |
| part of the legend | `genetic_type` or `genetic_tag`, the type or the tag it stands for |

A cell with no tooltip of its own has `tooltip=""`: without it draw.io shows the attributes of the cell on hover. A hint is the `tooltip` of the cell of its element — a connector, a node, a child, a tag plate, a frame, a band, a title cell, a Gantt bar or group —, its visible text as plain lines; an `href` the `link` of its cell.

**Saved by draw.io.** A save in draw.io rewrites the whole file: its own drawing, a new root, the diagram in `content` — the cells with their attributes, the root cell among them. The root of the saved file has no `data-spec-hash`: by that `draw` knows a file draw.io saved from a picture of Genetic, which always has it, and does not overwrite it without `--force`. A diagram saved compressed — `<diagram>` holding draw.io's encoding instead of `<mxGraphModel>` — is read as carrying no spec and no layout.

**Stability.** The diagram of one spec and one layout is the same byte for byte on every draw: the cells in a fixed order, the numbers rounded as in the SVG. A tool may rely on the ids, the `genetic_*` marks and the root cell's data; the styles may change with the engine.
