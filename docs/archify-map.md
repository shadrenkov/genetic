# Archify provenance map

Genetic reuses Archify's SVG markup, styles, text metrics and hover highlighting. It never calls Archify code: the borrowed parts are rewritten in Rust, and the styles and script are copied into `assets/`. This map shows where each part comes from, so a newer Archify version can be compared with our copy without re-reading Archify. License terms: [`THIRD_PARTY_NOTICES.md`](../THIRD_PARTY_NOTICES.md).

- Base version: **Archify 2.17.0-dev.1**, repository [github.com/tt-a1i/archify](https://github.com/tt-a1i/archify).
- Paths below are relative to the Archify repository root. Line numbers are for the base version; in a newer version search by function name or selector.
- `A` — `renderers/architecture/render-architecture.mjs`, `G` — `renderers/shared/geometry.mjs`, `T` — `assets/template.html`.

## Pulling changes from Archify

1. Take the new Archify version.
2. For each row below, find the function or selector in the new version, compare with our copy, port what is needed. The "Changed" column lists deliberate differences — do not port them back.
3. The font `assets/fonts.css` holds the JetBrains Mono subsets Google Fonts serves — the ones the `<style id="archify-fonts">` block of `T` embeds — reduced to Latin and Cyrillic; a picture carries the subsets its text needs. Brand icons in `assets/brands/` come from Simple Icons.
4. After switching the base version, update the "Base version" line and the line numbers.

## Markup: `src/svg.rs`

| Our function | Archify source | Changed |
|---|---|---|
| `render_svg`, `layer` | `A: renderSvg` (1037) — layer order | No grid: `.c-canvas` instead of `url(#grid)`. No `<desc>`, presets or quality attributes. Hover rails `relationship-hit-rail` are drawn statically between relations and nodes; Archify clones them in the viewer. Script and styles are inlined. |
| `arrow_markers` | `renderers/shared/utils.mjs: renderDefinitions` (11) | No `grid` pattern. |
| `render_node`, `wrap_in_link` | `A: renderComponent` (981), attributes — `renderers/shared/cli.mjs: focusNodeAttrs` (181), `focusNodeTitle` (205) | Line fonts come from geometry. Node attributes kept: `id`, `data-node-id`, `data-node-label`, `data-node-kind`, `tabindex`; ours: `data-node-frames`, the frames the node lies in. No `data-detail`, passport, `data-animate`. Ours: `aria-label` with the node's texts instead of a `<title>` element, which a browser shows as a tooltip. A node or frame with `href` is wrapped in `<a class="diagram-link">`. |
| `render_type_mark`, icons `assets/icons/`, types `node.types.toml` | `renderers/shared/utils.mjs: renderSemanticSigil`, `SIGIL_SHAPE`, `SIGIL_TONE` (35–87) | Type icons are files named by `icon` in `node.types.toml`, colours are there too. Own scenario types: `step`, `condition`, `subscenario`, `exception`; own product types: `stage`, `epic`, `story`; own types for blocks of a sequence: `loop`, `par`, `critical`. An undefined type renders as `neutral`. |
| `render_icon`, `icons.rs: IconFolder::data_uri` | `renderers/shared/brand-marks.mjs: renderBrandMark` (544) | The icon is a `<name>.svg` or `.png` file from `assets/brands/`, embedded as a data URI. No brand catalogue or status attributes. |
| `render_frame` | `A: renderBoundaryFrame` (950) | Only `c-region`; `data-composition-*` replaced by `data-frame-id`. Line style is the `line-dashed` or `line-dotted` class from the `line` field; frames default to dashed. |
| `render_frame_title` | `A: renderBoundaryLabel` (956) | Position and size come from geometry; baseline `y + size + 4`, as `baselineOffset` in `A: measureBoundaryTitle` (198). |
| `render_edge`, `edge_attributes` | `A: renderConnectionPath` (964), `renderers/shared/cli.mjs: focusEdgeAttrs` (211) | No `data-edge-key`, `data-composition-points`, `data-animate`. The polyline comes from geometry, not `A: pathFor` (925). |
| `render_edge_label` | `A: renderConnectionLabel` (971) | The plate comes from geometry, not `G: labelPoint`. |
| `render_legend` | `renderers/shared/legend.mjs: renderLegend` (194) | Placement comes from geometry. Label font 10, as Archify's for measuring font 8. |
| `rounded_path`, `number` | `G: roundedPath` (1303), `G: polylinePath` (1292) | Coordinates rounded to hundredths. |
| `fill_class`, `accent_class`, `arrow_classes` | `G: componentFill` (1346), `componentText` (1356), `arrowClassMap` (1366), `variantAccent` (1375) | No `dashed` variant: a dashed relation is the `line` field, the line colour stays. |
| `escape` | `renderers/shared/i18n.mjs: escapeHtml` (6) | None. |

## Text metrics: `src/text.rs`

| Our function or constant | Archify source | Changed |
|---|---|---|
| `text_width_units`, `is_fullwidth` | `renderers/shared/utils.mjs: textUnits` (220), `FULLWIDTH_RE` (201) | None. |
| `WIDTH_PER_UNIT`, `NODE_TEXT_PADDING`, `fitted_font_size` | `renderers/shared/text-fit.mjs: nodeTextFit`, `fittedNodeFontSize` (32) | None. |
| `NODE_NAME_FONT`, `NODE_DESCRIPTION_FONT`, `NODE_TECHNOLOGY_FONT`, `NODE_BRAND_RESERVE` | `A: componentTextFit` (46), name font `11 → 8` in `A: renderComponent`; `brandReserve` — `renderers/shared/brand-marks.mjs: brandLabelFitWidth` (521) | None. |
| `node_lines`, `node_fits_width` | `A: renderComponent` (font fitting), width check per `A: validateArchitecture` | Technology is the bottom line `[technology]`. |
| `edge_label_width`, `EDGE_LABEL_*` | `A: renderConnectionLabel` (971): width `max(30, units × 4.8 + 10)`, height 14, baseline +10 | None. |
| `frame_title_width`, `FRAME_TITLE_*` | `A: layout.boundaryLabel*` (64), `A: measureBoundaryTitle` (198) | Frame title font is always 9: the layout fits the frame width. |
| `LEGEND_*`, `legend_item_width` | `renderers/shared/legend.mjs`: `DEFAULT_*` (6–11), `measuredEntryWidth` (55), `renderLegend` (194) | No count badges: the legend is static. Label width is measured at font 10 (as drawn) with gap 16; Archify measures at 8 with gap 22, so long labels overlap. |

## Geometry: `src/geometry.rs`, `src/sizes.rs`

Archify has no separate geometry stage: it computes geometry while rendering. Rules we reproduce:

| Our rule | Archify source | Changed |
|---|---|---|
| Frame paddings around nodes, title in the top-left corner (`sizes.rs: RailSizes::frame_offsets`) | `A: boundaryRect` (111), `A: layoutBoundaryTitles` (230) | Paddings and title position come from the layout. Titles of nested frames never stack; the frame bottom grows with nesting. |
| Legend below the diagram, rows left to right (`build_legend`) | `renderers/shared/legend.mjs: legendFootprint` (68), `measureLegend` (104) | The legend sits below the content, not at the bottom of a fixed viewBox. |
| viewBox from content (`build_geometry`) | `A: autoViewBoxFor` (151) | Margin 24 on the right and bottom. |

## Styles: `assets/style.css`

Source of all rules: the CSS Archify inlines into an exported SVG — the `<style>` block of the viewer `T` (lines 168–4975) after the export menu.

| Our block | Archify source | Changed |
|---|---|---|
| Font `svg { font-family }` | `T`: `svg { font-family … }` | None. |
| Themes | `T`: `:root, [data-theme="dark"]` and `[data-theme="light"]` (about 200–260) | Light is the default, dark via `data-theme="dark"` or the system theme. Light `--bg` and `--mask` are white. No viewer panel variables, no `signal-flow`, `blueprint`, `editorial` presets. |
| `.c-*`, `.t-*`, `.c-mask` | `T` (about 4060–4090) | No `.c-grid`. New `.c-canvas`. Node type classes and variables are built by `node_type_css` in `svg.rs`. Frames, dashes, glow and relation labels use their own variables `--region-stroke`, `--dashed-line`, `--glow-out`, `--glow-in` with the same values. |
| `.c-region`, `.c-security-group` | `T` (4785–4786) | None. |
| `.semantic-sigil`, `.s-*` | `T`: `svg .semantic-sigil` | None. |
| `.brand-mark*` | `T`: `svg .brand-mark` | No `blueprint` preset rules. |
| `.a-*`, `.m-*` | `T`: arrowheads | None. |
| Glow `.glow-*`, filters `glow-<colour>-<radius>` | `T`: `drop-shadow` in hover rules | SVG filters from `<defs>` (`glow_filters` in `svg.rs`) with the same colours and radii: Safari does not draw `drop-shadow` on elements inside SVG. The filters are sized by the element's bounding box and serve nodes, frame titles and relation labels; a line gets a copy with a region of its own from `hover.js`, and no glow when that region is too large for WebKit. |
| Node hover `[data-focus-*]` | `T`: `svg[data-focus-active] …` (4349–4352), `svg [data-node-id]:hover` | A frame with no bright node inside is dimmed too: `[data-frame-bright]`, set by `lightFrames` in `hover.js`, on node and relation hover. |
| Running dots `.semantic-lens-flow` | `T`: `.semantic-lens-flow` (4302), `@keyframes archify-semantic-lens-flow` (4888) | The animation repeats (`infinite`); Archify runs it once. No `forward`, `reverse`, `within` directions. Keyframes are `genetic-semantic-lens-flow`. |
| Relation hover `.relationship-hit-rail`, `[data-relationship-*]` | `T`: `.relationship-hit-rail` (4386), `svg[data-relationship-direct-active]`, `svg[data-relationship-preview-active]` (4416–4450) | Rail width 12 instead of 24: neighbouring lines are 12 px apart. No `.relationship-focus-rail`, no pinning. |
| Pulse `.relationship-flow-pulse` | `T`: `.relationship-flow-pulse` (4453), `@keyframes archify-relationship-pulse` (4893) | Not carried over: while the pointer is on a relation nothing runs along the lines. |
| Step plate `.step-plate`, `.step-number` | None: ours. | The leading step number of a relation label in reverse on a small plate (`render_edge_label` in `svg.rs`). |
| Node picture `.node-picture` | None: ours. | The markup of a picture file from the folder `pictures/` beside the spec, put into the node as it is (`render_picture` in `svg.rs`). |
| Signals `.signal-layer`, `.signal`, `.signal-back`, `.signal-word`, `@keyframes genetic-signal` | None: ours. | Dots that drift along every relation all the time, with the words of `signal` and `reply`, drawn by the renderer (`render_signal`, `signal_dots` in `svg.rs`), not the script. |
| Hints `.hint-layer`, `.hint`, `.hint-leader`, `.hint-rule`, `.hint-back`, `.hint-mark`, `.hint-sign`, `.hint-wave`, `.hint-core`, `@keyframes genetic-hint-wave*` | None: ours. | A callout per relation with a `hint`, drawn by the renderer (`render_hint` in `svg.rs`) and shown by `focusEdge` in `hover.js` through `data-hint-shown`; it grows out of its mark by style transitions. The mark is a short bar on the line of the relation (`hint_sign`): a wave of its own shape leaves it now and then; open, it is an outline with a core where the leader starts. |
| `prefers-reduced-motion` | `T`: `@media (prefers-reduced-motion: reduce)` (about 4940) | Our classes only. |

## Hover: `assets/hover.js`

Source: the viewer module `Archify.focus` in `T` (7543). Attributes and classes are the same, so Archify styles apply unchanged.

| Our function | Archify source | Changed |
|---|---|---|
| `focusNode` | `Archify.focus: setMany` (8703): `data-focus-active`, `data-focus-match`, `data-focus-selected` | Triggers on hover, not click. No passport chip, reachability or URL state. |
| `flow` for a node | `Archify.semanticLens: flowGeometry` (14218): a line copy with `pathLength="1"` and class `semantic-lens-flow` | Directions `out` and `in` only. |
| `focusEdge` | `Archify.focus: previewRelationship` (8253): `data-relationship-preview-active`, `data-relationship-direct-active`, `data-relationship-preview*` | No relation list, no pinning. |
| hover rails | `Archify.focus: relationshipHitGeometry` (8032) | Drawn by the renderer, not the script. |

## Not taken

- Archify validator checks: `A: validateArchitecture`, `G: clean*Problems`, quality profiles. The layout score plays their role.
- Relation routing: `A: pathFor`, `routeVia`, `alignFacingPorts`, `G: automaticPort*`. Polylines come from the layout search.
- Grid layout `renderers/architecture/grid.mjs`.
- The viewer `T` except hover: panels, search, lenses, scenarios, radar, export, video recording, presets, localisation.
