//! The draw.io diagram a picture carries when it is drawn with `--drawio` — "the block". It is an `<mxfile>`,
//! uncompressed, in the `content` attribute of the root `<svg>`: browsers ignore the attribute and show the Genetic
//! drawing, draw.io opens the file as an editable diagram of its own cells.
//!
//! The block is one more reader of the geometry the SVG is drawn from — the same pixels — and knows nothing of the
//! search. Its root cell carries the spec and the layout in base64, their only copy in such a picture: a save in
//! draw.io rewrites the whole file, the Genetic drawing and its metadata among it, but keeps the attributes of the
//! cells. The readers take them back from the root cell when the picture has no metadata.
//!
//! The file reads in the order of the drawing: the page and its root cell; the nodes with their content and images;
//! the connectors; the frames and the table of a grid; the legend; the two kinds drawn at once, a sequence and a Gantt
//! chart, each by a writer of its own; then what every part shares — the colours of the style sheet made opaque, the
//! XML of a cell —, the readers of a saved block, and the note of what the block leaves out.

use crate::picture::{BandGeometry, BandTitleGeometry, BarGeometry, ChildGeometry, ChildrenGeometry, EdgeGeometry, FrameGeometry, GanttGeometry, GanttItem, GanttShape, GeometryFile, GridGeometry, GridLine, GridTint, LabelPlace, LegendGeometry, NodeGeometry, PeriodGeometry, PictureGeometry, PlateGeometry, TableGeometry, TrunkGeometry};
use crate::hashing::HashMap;
use crate::looks::{self, BAND_OUTLINE, BandShape, Head, LineLook, NodeTypes};
use crate::project::{IconFolder, Picture, base64_decode, base64_encode};
use crate::settings::{NodeTypeStyle, RenderSettings, SequenceSettings, Settings, StepColor};
use crate::spec::{Face, LineStyle, Switch, Volume};
use crate::drawing::svg::self;
use crate::text::number;
use crate::text::{self, TextLine};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

/// The author of the block, `host` of `<mxfile>`; draw.io writes its own on a save.
const HOST: &str = "genetic";
/// The id of the one page of the block.
const DIAGRAM_ID: &str = "genetic";
/// The engine that wrote the block: `agent` of `<mxfile>` and the root cell's `genetic_engine`.
const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");
/// The root cell: draw.io's cell "0", the parent of the layer, and the carrier of the Genetic data.
const ROOT_ID: &str = "0";
/// The one layer: every cell of the drawing is its child.
const LAYER_ID: &str = "1";
/// The attributes of the root cell: the spec file and the layout line in base64, the engine version.
pub(crate) const SPEC_MARK: &str = "genetic_spec";
pub(crate) const LAYOUT_MARK: &str = "genetic_layout";
const ENGINE_MARK: &str = "genetic_engine";
/// The attribute of the root `<svg>` that holds the block: the place draw.io reads and writes it.
pub(crate) const CONTENT_ATTRIBUTE: &str = "content";
/// The prefixes of the ids of the cells: a node and a relation, before the Genetic name of the element.
const NODE_PREFIX: &str = "node:";
const RELATION_PREFIX: &str = "relation:";
/// The marks of a cell: what it draws, the spec element it draws, and more by kind.
const KIND_MARK: &str = "genetic_kind";
const ID_MARK: &str = "genetic_id";
/// draw.io's own attributes of a cell: the text shown while the pointer is on it, and the address it opens.
const TOOLTIP: &str = "tooltip";
const LINK: &str = "link";
/// The font of every text of the block, a stack and no font source: JetBrains Mono where it is installed, else the
/// monospace font of the system closest to it — Menlo on macOS, Consolas on Windows. A stack must never go with a
/// `fontSource`: draw.io would register the source under the whole stack, which no text names.
const FONT_FAMILY: &str = "JetBrains Mono,Menlo,Consolas,monospace";
/// draw.io's bold font style.
const BOLD: u8 = 1;
/// draw.io's opacities are percents.
const PERCENT: f64 = 100.0;

/// The block of a picture: the page of the picture's size with the root cell — the spec, the layout, the engine —
/// and the layer. `icons` and `settings` give the cells of the drawing their pictures and looks.
pub fn block(geometry: &GeometryFile, icons: &IconFolder, settings: &Settings) -> String {
    let [width, height] = geometry.view_box;
    let mut root = Cell::new(ROOT_ID, "");
    if let Some(spec) = &geometry.spec_text {
        root = root.mark(SPEC_MARK, base64_encode(spec.as_bytes()));
    }
    if let Some(layout) = &geometry.layout_text {
        root = root.mark(LAYOUT_MARK, base64_encode(layout.as_bytes()));
    }
    root = root.mark(ENGINE_MARK, ENGINE_VERSION);
    // draw.io draws in the order of the document, so the order of the cells is the order of the layers of the
    // picture: the root and the layer; the table of a grid; the frames, outer first; the bands; the lines, each after
    // the lines it passes under; the nodes over them, each with its parts after it; the legend.
    let mut cells = root.text();
    cells.push_str(&format!(r#"<mxCell id="{LAYER_ID}" parent="{ROOT_ID}"/>"#));
    // A Gantt chart and a sequence have writers of their own, in the same order of layers.
    let drawing = gantt_cells(geometry, icons)
        .or_else(|| sequence_cells(geometry, icons, settings))
        .unwrap_or_else(|| diagram_cells(geometry, icons, settings));
    cells.push_str(&drawing);
    if let Some(legend) = &geometry.legend {
        for cell in legend_cells(legend, geometry, icons) {
            cells.push_str(&cell.text());
        }
    }
    one_page(geometry, [width, height], &cells)
}

/// The cells of a diagram of nodes in the order of the layers of its picture: the table of a grid; the frames, outer
/// first; the lines; the nodes over them, each with its parts after it.
fn diagram_cells(geometry: &GeometryFile, icons: &IconFolder, settings: &Settings) -> String {
    let frame_look = FrameLook::of(geometry, settings);
    let mut cells = String::new();
    if let Some(table) = &geometry.grid {
        cells.extend(grid_cells(table, geometry, icons, &frame_look).iter().map(Cell::text));
    }
    cells.extend(frame_cells(geometry, &frame_look).iter().map(Cell::text));
    let shapes: HashMap<&str, &NodeGeometry> = geometry.nodes.iter().map(|node| (node.id.as_str(), node)).collect();
    // The label of a relation inside a frame stands on the face of the frame, as the picture's plate does.
    let faces = faces(geometry, &frame_look);
    // On the table of a grid, outside every frame, it stands on the face of the cell under it.
    let ground = |edge: &EdgeGeometry| {
        let text_box = &edge.label.as_ref()?.text_box;
        let centre = [text_box.x + text_box.width / 2.0, text_box.y + text_box.height / 2.0];
        frame_face_at(&faces, centre).or_else(|| grid_face_at(geometry.grid.as_ref()?, &geometry.node_types, &frame_look, centre))
    };
    cells.push_str(&connectors(&geometry.edges, &shapes, &geometry.node_types, &ground));
    let ports = ports(&geometry.edges, &shapes);
    for node in &geometry.nodes {
        let points = ports.get(node.id.as_str()).map_or(&[][..], Vec::as_slice);
        for cell in node_cells(node, geometry, icons, points, &settings.render) {
            cells.push_str(&cell.text());
        }
    }
    cells
}

/// The `<mxfile>` of one page of the picture's size, named by its title, with the cells.
fn one_page(geometry: &GeometryFile, [width, height]: [f64; 2], cells: &str) -> String {
    format!(
        r#"<mxfile host="{HOST}" agent="Genetic {ENGINE_VERSION}"><diagram id="{DIAGRAM_ID}" name="{}"><mxGraphModel dx="0" dy="0" grid="0" page="0" pageWidth="{}" pageHeight="{}"><root>{cells}</root></mxGraphModel></diagram></mxfile>"#,
        xml_attr(&geometry.title),
        number(width),
        number(height),
    )
}

/// The font of every text cell and every label of a connector: the one place of the choice of the font.
fn font_style() -> Style {
    Style::new().set("fontFamily", FONT_FAMILY)
}

/// The dash of a line in draw.io's terms, the pattern of the picture in pixels whatever the width; nothing for a
/// solid line. A dot of the picture is a round cap on a dash of no length: draw.io draws it as a dash as long as the
/// line is wide.
fn dash_style(line: LineStyle, width: f64) -> Style {
    let [dash, gap] = match line {
        LineStyle::Solid => return Style::new(),
        LineStyle::Dashed => crate::looks::DASHED_RELATION,
        LineStyle::Dotted => [width, crate::looks::DOTTED_RELATION[0] + crate::looks::DOTTED_RELATION[1] - width],
    };
    Style::new().set("dashed", 1).set("dashPattern", format!("{} {}", number(dash), number(gap))).set("fixDash", 1)
}

// The cells of the nodes: the rectangle, the colours and the line of the picture, the texts as one label, the lit
// face and the shadow; and the parts of a node — its type icon or picture and its brand icon — as cells inside it.

/// The baseline of the first line of a label of draw.io below the top of its line, in sizes of its font: draw.io's
/// line height of 1.2 and the ascent of a monospace font.
const FIRST_BASELINE: f64 = 0.95;
/// How far below the top of its box and its `spacingTop` draw.io sets the first line of a label, pixels, whatever the
/// font and its size; measured against draw.io 29. A label that names no `spacingTop` stands a pixel lower still.
const LABEL_DROP: f64 = 4.0;
/// The height of a line of a label of draw.io, in sizes of its font: the line `FIRST_BASELINE` is measured in.
const LINE_HEIGHT: f64 = 1.2;
/// A colour of draw.io that paints nothing: the shadow of the dark theme.
const NO_COLOUR: &str = "transparent";
/// The colour of the wash at the top of a lit face: white, as in the picture.
const WASH: &str = "#ffffff";
/// The mark of a part of a node: the id of its node.
const NODE_MARK: &str = "genetic_node";

/// The cells of a node: the node, then its parts inside it — the picture or the type icon, the brand icon, and its
/// content: the table, the children, the plates of the tags.
fn node_cells(node: &NodeGeometry, geometry: &GeometryFile, icons: &IconFolder, ports: &[[f64; 2]], render: &RenderSettings) -> Vec<Cell> {
    let mut cells = vec![node_cell(node, geometry, ports)];
    cells.extend(parts(node, geometry, icons));
    cells.extend(content_cells(node, geometry, icons, render));
    cells
}

/// The parts of a node as image cells inside it, at the places of the picture: its picture — else the icon of its
/// type — and its brand icon. A part belongs to its node: a click on it takes the node, and no line connects to it.
fn parts(node: &NodeGeometry, geometry: &GeometryFile, icons: &IconFolder) -> Vec<Cell> {
    let mut parts = Vec::new();
    // The marks stand in the room the shape's padding leaves, as in the picture; a figure has none.
    let [content_x, content_y, content_width, _] = node.content_box();
    let (left, top) = (content_x - node.x, content_y - node.y);
    let picture = node.picture.as_ref().and_then(|picture| Some((picture, icons.picture(&picture.name).ok()?)));
    match picture {
        _ if node.is_figure() => {}
        Some((place, file)) => {
            let inset = text::NODE_PICTURE_INSET;
            let side = place.size - 2.0 * inset;
            let markup = picture_markup(&file, &geometry.node_types, &[]);
            parts.push(part(node, "picture", &markup, [place.x + inset - node.x, place.y + inset - node.y, side, side]));
        }
        // A shape shows its type's icon only when an author named it, as in the picture.
        None if geometry.node_types.get(&node.node_type).is_some_and(|style| !style.shows_type_mark(node.shape.as_ref().is_some_and(|shaped| shaped.shape.outline.is_some()))) => {}
        None => {
            let size = svg::TYPE_MARK_SIZE;
            let markup = type_icon(&node.node_type, &geometry.node_types, size);
            parts.push(part(node, "icon", &markup, [left + svg::NODE_MARK_INSET, top + svg::NODE_MARK_INSET, size, size]));
        }
    }
    if let Some(icon) = &node.icon {
        let size = svg::ICON_SIZE;
        let place = [left + content_width - size - svg::NODE_MARK_INSET, top + svg::NODE_MARK_INSET, size, size];
        parts.push(part(node, "brand", &brand_icon(icon, icons), place));
    }
    parts
}

/// A part of a node: an image cell `node:<id>/<kind>` of the SVG `markup`, its box relative to the node.
fn part(node: &NodeGeometry, kind: &str, markup: &str, place: [f64; 4]) -> Cell {
    image_part(&format!("{NODE_PREFIX}{}", node.id), kind, (NODE_MARK, &node.id), markup, place)
}

/// An image part of a cell: the cell `<parent>/<kind>` of the SVG `markup`, marked with its kind and with `owner` —
/// the mark and the id of what it belongs to —, its box relative to the parent.
fn image_part(parent: &str, kind: &str, owner: (&str, &str), markup: &str, place: [f64; 4]) -> Cell {
    let cell = Cell::new(&format!("{parent}/{kind}"), "").mark(KIND_MARK, kind).mark(owner.0, owner.1);
    part_of(cell.style(image_style(markup).with(part_style())), parent, place)
}

/// The lit face of a node in draw.io's terms: a gradient up the face from the shade at its foot to the wash at its
/// top, each laid over the face of its theme as the picture lays them — the shade the colour of the type in the light
/// theme and black in the dark one. `look` — the type of the node; none — a node of a type the picture does not
/// define, the mask its face and the muted text its tone.
fn lit_style(look: Option<&NodeTypeStyle>) -> Style {
    let mask = [variable(MASK, false), variable(MASK, true)];
    let (face, tone) = match look {
        Some(look) => (pair_over([&look.light.fill, &look.dark.fill], MASK), look.light.stroke.as_str()),
        None => (pair_over(mask, PAGE), variable(TEXT_MUTED, false)),
    };
    let tinted = |colour: &str, opacity: f64, under: &str| crate::drawing::styles::tinted(colour, opacity, under).unwrap_or_else(|| under.to_string());
    let shade = [tinted(tone, crate::drawing::styles::LIT_SHADE[0], &face[0]), tinted(crate::drawing::styles::LIT_DARK_TONE, crate::drawing::styles::LIT_SHADE[1], &face[1])];
    let wash = [tinted(WASH, crate::drawing::styles::LIT_WASH[0], &face[0]), tinted(WASH, crate::drawing::styles::LIT_WASH[1], &face[1])];
    Style::new()
        .set("fillColor", theme_colour(&shade[0], &shade[1]))
        .set("gradientColor", theme_colour(&wash[0], &wash[1]))
        .set("gradientDirection", "north")
}

/// The lit face and the shadow of the diagram on a shape of `node`, in draw.io's terms; nothing for a node of a dashed
/// or dotted border — one not there yet takes neither, as in the picture — or a diagram without them.
fn light_style(node: &NodeGeometry, geometry: &GeometryFile) -> Style {
    let mut style = Style::new();
    if node.line != LineStyle::Solid {
        return style;
    }
    if geometry.style.face == Face::Lit {
        style = style.with(lit_style(geometry.node_types.get(&node.node_type)));
    }
    if geometry.style.shadow == Switch::On {
        // draw.io casts a pale shadow in its dark appearance, where the picture casts none.
        style = style.set("shadow", 1).set("shadowColor", theme_colour(variable(NODE_SHADOW, false), NO_COLOUR));
    }
    style
}

/// The cell of a node: its rectangle with the corners, the colours and the line of the picture, its texts as one
/// label wrapped by draw.io, and the ports of its connectors as the points draw.io offers to connect to. It holds its
/// parts: they move with it, it takes no other cell dropped on it, and its parts keep their size when it is resized.
/// A node of a solid border takes the lit face and the shadow of the diagram; a dashed or dotted one is not there yet
/// and takes neither, as in the picture.
fn node_cell(node: &NodeGeometry, geometry: &GeometryFile, ports: &[[f64; 2]]) -> Cell {
    let look = geometry.node_types.get(&node.node_type);
    // The face of the picture lies on the mask; a node of an unknown type is the mask alone.
    let mask = [variable(MASK, false), variable(MASK, true)];
    let fill = look.map_or_else(|| themed_over(mask, PAGE), |look| themed_over([&look.light.fill, &look.dark.fill], MASK));
    let stroke = look.map_or_else(|| "none".to_string(), |look| themed_over([&look.light.stroke, &look.dark.stroke], MASK));
    let accent = look.map_or_else(|| themed(TEXT_MUTED), |look| themed_over([&look.light.stroke, &look.dark.stroke], MASK));
    // The first line of the name stands where the picture sets its baseline.
    let places = svg::text_places(node);
    let drop = node.shape.as_ref().filter(|shaped| shaped.shape.drawio.is_some()).map_or(0.0, |shaped| shaped.shape.drawio_label_drop * node.height);
    let top = places.name_y - FIRST_BASELINE * node.name.size - LABEL_DROP - node.y - drop;
    // Beside a picture the texts start one pad after it, as in the picture; else they are centred.
    let (align, left) = match &node.picture {
        Some(picture) => ("left", picture.x + picture.size + text::NODE_PICTURE_PAD - node.x),
        None => ("center", text::NODE_TEXT_PADDING),
    };
    let points: Vec<String> = ports.iter().map(|[x, y]| format!("[{x},{y},0]")).collect();
    // A shape draw.io has is its own shape there; any other, the rounded rectangle.
    let shaped = node.shape.as_ref().and_then(|shaped| shaped.shape.drawio.as_deref());
    let face = match shaped {
        Some(drawio) => drawio_shape(drawio),
        None => Style::new().set("rounded", 1).set("absoluteArcSize", 1).number("arcSize", 2.0 * crate::looks::NODE_CORNER_RADIUS),
    };
    let mut style = face
        .set("whiteSpace", "wrap")
        .set("html", 1)
        .set("verticalAlign", "top")
        .set("align", align)
        .set("spacing", 0)
        .number("spacingTop", top)
        .number("spacingLeft", left)
        .number("spacingRight", text::NODE_TEXT_PADDING)
        .set("fillColor", fill)
        .set("strokeColor", stroke)
        .number("strokeWidth", svg::NODE_BORDER_WIDTH)
        .with(dash_style(node.line, svg::NODE_BORDER_WIDTH))
        .with(font_style())
        .number("fontSize", node.name.size)
        .set("fontColor", themed(TEXT))
        .set("container", 1)
        .set("collapsible", 0)
        .set("recursiveResize", 0)
        .set("dropTarget", 0);
    style = style.with(light_style(node, geometry));
    // A figure is its small outline, its name at its upper right: the ports of its middles are the same shares of
    // the square as of the box.
    let figure = node.shape.as_ref().filter(|shaped| shaped.shape.text.is_figure());
    if let Some(shaped) = figure {
        // The name takes the room of the box right of the figure and its lines stand where the picture sets them, the
        // last above the middle line (`svg::figure_name_box`), counted from the top of the figure's square.
        let [left, square_top, size, _] = shaped.outline;
        let baseline = svg::figure_name_box(node).map_or(square_top, |area| area[1] + node.name.size);
        style = style
            .set("labelPosition", "right")
            .set("align", "left")
            .set("verticalAlign", "top")
            .number("spacingTop", baseline - FIRST_BASELINE * node.name.size - LABEL_DROP - square_top)
            .number("spacingLeft", crate::text::FIGURE_TEXT_GAP)
            .number("labelWidth", node.x + node.width - left - size - crate::text::FIGURE_TEXT_GAP)
            .set("noLabel", u8::from(node.shape.as_ref().is_some_and(|shaped| shaped.shape.text == crate::shapes::TextPlace::None)));
    }
    if !points.is_empty() {
        style = style.set("points", format!("[{}]", points.join(",")));
    }
    let tags: Vec<&str> = node.tags.iter().flat_map(|tags| &tags.plates).map(|plate| plate.tag.as_str()).collect();
    // The containers around the node, inner first: the frames come outer first.
    let frames: Vec<&str> = geometry
        .frames
        .iter()
        .rev()
        .filter(|frame| {
            frame.x <= node.x && frame.y <= node.y && node.x + node.width <= frame.x + frame.width && node.y + node.height <= frame.y + frame.height
        })
        .map(|frame| frame.id.as_str())
        .collect();
    let mut cell = Cell::new(&format!("{NODE_PREFIX}{}", node.id), &node_label(node, &accent)).hint(node.hint.as_ref());
    if let Some(href) = &node.href {
        cell = cell.mark(LINK, href);
    }
    cell = cell
        .mark(KIND_MARK, "node")
        .mark(ID_MARK, &node.id)
        .mark("genetic_type", &node.node_type);
    if !tags.is_empty() {
        cell = cell.mark("genetic_tags", tags.join(" "));
    }
    if !frames.is_empty() {
        cell = cell.mark("genetic_frames", frames.join(" "));
    }
    // A node inside a frame is a cell of the frame, its place relative to it.
    let own = figure.map_or([node.x, node.y, node.width, node.height], |shaped| shaped.outline);
    let (parent, bounds) = placed(geometry, own, None);
    cell.style(style).attribute("vertex", 1).attribute("parent", parent).bounds(bounds)
}

/// The style of a shape among draw.io's, as the catalogue writes it: `key=value` pairs, a bare word a named style.
fn drawio_shape(text: &str) -> Style {
    text.split(';').filter(|part| !part.is_empty()).fold(Style::new(), |style, part| match part.split_once('=') {
        Some((key, value)) => style.set(key, value),
        None => style.with(Style::named(part)),
    })
}

/// The label of a node, one HTML value: the name bold at the size and in the colour of the cell, the description and
/// the technology each a paragraph at its own size and colour. draw.io wraps them: the line breaks of the picture
/// are not kept.
fn node_label(node: &NodeGeometry, accent: &str) -> String {
    let flat = |line: &TextLine| html_text(&line.text.split_whitespace().collect::<Vec<_>>().join(" "));
    let paragraph = |line: &TextLine, colour: &str| format!(r#"<div style="font-size:{}px;color:{colour}">{}</div>"#, number(line.size), flat(line));
    let mut label = format!("<b>{}</b>", flat(&node.name));
    if let Some(description) = &node.description {
        label.push_str(&paragraph(description, &themed(TEXT_MUTED)));
    }
    if let Some(technology) = &node.technology {
        label.push_str(&paragraph(technology, accent));
    }
    label
}

// The content of a node under its texts, each a part inside the node: its table as one HTML table, its
// children as rounded boxes with their texts and marks, and the plates of its tags. A part belongs to its node: its
// place is relative to the node, a click on it takes the node, and no line connects to it.

/// The mark of a tag a plate shows.
const TAG_MARK: &str = "genetic_tag";
/// The width of the rule under the top block of a node with a table: the picture draws it at the default width of a
/// stroke.
const TABLE_RULE_WIDTH: f64 = 1.0;
/// How much lower than a line of a label draw.io sets the rows of an HTML table of the same step, pixels: the table
/// starts that much higher to keep the baselines of the picture. Measured against draw.io 29.
const TABLE_DROP: f64 = 1.0;

/// The content of a node as its parts, in the order of the picture: the table, the children, the plates of the tags.
fn content_cells(node: &NodeGeometry, geometry: &GeometryFile, icons: &IconFolder, render: &RenderSettings) -> Vec<Cell> {
    let mut cells = Vec::new();
    if let Some(table) = node.table.as_ref().filter(|table| !table.rows.is_empty()) {
        cells.push(table_cell(node, table, &geometry.node_types));
    }
    if let Some(children) = &node.children {
        for (index, child) in children.items.iter().enumerate() {
            cells.extend(child_cells(node, children, child, index + 1, geometry, icons, render));
        }
    }
    for plate in node.tags.iter().flat_map(|tags| &tags.plates) {
        let id = format!("{NODE_PREFIX}{}/tag:{}", node.id, plate.tag);
        let mut parts = plate_cells(plate, &id, geometry, icons, part_style()).into_iter();
        let Some((cell, [x, y, width, height])) = parts.next() else { continue };
        let cell = cell.hint(plate.hint.as_ref()).mark(KIND_MARK, "tag").mark(NODE_MARK, &node.id).mark(TAG_MARK, &plate.tag);
        cells.push(part_of(cell, &format!("{NODE_PREFIX}{}", node.id), [x - node.x, y - node.y, width, height]));
        // The picture lies in its plate.
        for (picture, [px, py, pw, ph]) in parts {
            let picture = picture.mark(KIND_MARK, "picture").mark(NODE_MARK, &node.id).mark(TAG_MARK, &plate.tag);
            cells.push(part_of(picture, &id, [px - x, py - y, pw, ph]));
        }
    }
    cells
}

/// A part with its parent and its box relative to the parent: it takes no line and is taken with its parent.
fn part_of(cell: Cell, parent: &str, bounds: [f64; 4]) -> Cell {
    cell.attribute("vertex", 1).attribute("parent", parent).bounds(bounds)
}

/// The style keys of a part: a click on it takes its node, and no line connects to it.
fn part_style() -> Style {
    Style::new().set("part", 1).set("connectable", 0)
}

/// The colour of the border of a node type in both themes, over the mask; the muted text for a type the picture does
/// not define.
fn border(types: &NodeTypes, node_type: &str) -> String {
    types.get(node_type).map_or_else(|| themed(TEXT_MUTED), |look| themed_over([&look.light.stroke, &look.dark.stroke], MASK))
}

/// The table of a node as one text across the node, from the rule under the top block down: its label an HTML table
/// with a row per row of the picture, each a step high, and a column per column, from the left edge of the column to
/// the next one, at the font of the table, `<b>` runs bold; the first column in the colour of the name, the others
/// muted. The rule is the top side of the text, in the colour of the node border at the opacity of the picture; the
/// table draws no other line.
fn table_cell(node: &NodeGeometry, table: &TableGeometry, types: &NodeTypes) -> Cell {
    let size = table.size;
    // Each row is a line of the label centred on the step of the rows, its baseline where the picture sets it.
    let line_top = |row: usize| table.y + row as f64 * table.step - FIRST_BASELINE * size - (table.step - LINE_HEIGHT * size) / 2.0 - node.y;
    // A shaped node's table stands in the room its padding leaves, as in the picture.
    let [room_x, room_y, room_width, _] = node.content_box();
    let rule = room_y - node.y + table.top_height;
    let left = table.columns.first().map_or(0.0, |x| x - room_x);
    // The width of a column: to the left edge of the next one, the last to the right side of the room.
    let ends = table.columns.iter().skip(1).copied().chain(std::iter::once(room_x + room_width));
    let widths: String = table.columns.iter().zip(ends).map(|(x, end)| format!(r#"<col style="width:{}px">"#, number(end - x))).collect();
    let name_colour = themed(TEXT);
    let rows: String = table
        .rows
        .iter()
        .map(|row| {
            let cells: String = row
                .iter()
                .enumerate()
                .map(|(column, text)| match column {
                    0 => format!(r#"<td style="color:{name_colour}">{}</td>"#, html(text)),
                    _ => format!("<td>{}</td>", html(text)),
                })
                .collect();
            format!("<tr>{cells}</tr>")
        })
        .collect();
    let label = format!(
        r#"<table cellpadding="0" cellspacing="0" style="table-layout:fixed;width:{}px;line-height:{}px">{widths}{rows}</table>"#,
        number(room_width - left),
        number(table.step)
    );
    let style = Style::new()
        .set("shape", "partialRectangle")
        .set("top", 1)
        .set("left", 0)
        .set("bottom", 0)
        .set("right", 0)
        .set("fillColor", "none")
        .set("strokeColor", border(types, &node.node_type))
        .number("strokeOpacity", svg::TABLE_RULE_OPACITY * PERCENT)
        .number("strokeWidth", TABLE_RULE_WIDTH)
        .set("pointerEvents", 1)
        .set("html", 1)
        .set("align", "left")
        .set("verticalAlign", "top")
        .set("spacing", 0)
        .number("spacingTop", line_top(0) - LABEL_DROP - TABLE_DROP - rule)
        .number("spacingLeft", left)
        .with(font_style())
        .number("fontSize", size)
        .set("fontColor", themed(TEXT_MUTED))
        .with(part_style());
    let id = format!("{NODE_PREFIX}{}/table", node.id);
    let cell = Cell::new(&id, &label).mark(KIND_MARK, "table").mark(NODE_MARK, &node.id).style(style);
    part_of(cell, &format!("{NODE_PREFIX}{}", node.id), [room_x - node.x, rule, room_width, line_top(table.rows.len()) - rule])
}

/// The fill of a child in both themes, as the picture computes it: the hue of the child's type — of its parent's for a
/// child without one — at the lightness of the parent's face moved by the shift of the theme.
fn child_fill(child: &ChildGeometry, parent_type: &str, types: &NodeTypes, render: &RenderSettings) -> String {
    let shifts = [render.child_fill_light_shift, render.child_fill_dark_shift];
    let fill = |dark: bool, node_type: &str| types.get(node_type).map(|style| if dark { style.dark.fill.as_str() } else { style.light.fill.as_str() });
    let [light, dark] = [false, true].map(|dark| {
        let mask = variable(MASK, dark);
        let parent = fill(dark, parent_type).unwrap_or(crate::drawing::styles::CLEAR_FILL);
        let own = child.node_type.as_deref().and_then(|kind| fill(dark, kind));
        crate::drawing::styles::child_face(parent, own, mask, shifts[usize::from(dark)]).unwrap_or_else(|| opaque(mask, mask))
    });
    theme_colour(&light, &dark)
}

/// A child of a node: a rounded box `node:<id>/child:<n>` across the children's column in its fill and the border of
/// its type — or of its parent's — at the opacity of the picture, its name and its muted description as one label at
/// their sizes and baselines, its type mark and its brand icon as images inside it, and its link. Its cut corner is
/// left out.
fn child_cells(
    node: &NodeGeometry,
    children: &ChildrenGeometry,
    child: &ChildGeometry,
    number_of: usize,
    geometry: &GeometryFile,
    icons: &IconFolder,
    render: &RenderSettings,
) -> Vec<Cell> {
    let types = &geometry.node_types;
    let id = format!("{NODE_PREFIX}{}/child:{number_of}", node.id);
    let name = &child.name;
    let mut label = format!(r#"<span style="font-weight:{}">{}</span>"#, svg::CHILD_NAME_WEIGHT, html_text(&name.text));
    if let Some(description) = &child.description {
        // From the baseline of the name to the baseline of the description, as in the picture.
        let gap = description.y - name.y - (LINE_HEIGHT - FIRST_BASELINE) * name.size - FIRST_BASELINE * description.size;
        label.push_str(&format!(
            r#"<div style="font-size:{}px;color:{};margin-top:{}px">{}</div>"#,
            number(description.size),
            themed(TEXT_MUTED),
            number(gap),
            html_text(&description.text)
        ));
    }
    let style = Style::new()
        .set("rounded", 1)
        .set("absoluteArcSize", 1)
        .number("arcSize", 2.0 * crate::looks::NODE_CORNER_RADIUS * svg::CHILD_CORNER_SHARE)
        .set("html", 1)
        .set("whiteSpace", "nowrap")
        .set("align", "left")
        .set("verticalAlign", "top")
        .set("spacing", 0)
        .number("spacingTop", name.y - FIRST_BASELINE * name.size - LABEL_DROP - child.y)
        .number("spacingLeft", child.text_x - children.x)
        .set("fillColor", child_fill(child, &node.node_type, types, render))
        .set("strokeColor", border(types, &child.stroke))
        .number("strokeWidth", svg::CHILD_BORDER_WIDTH)
        .number("strokeOpacity", svg::CHILD_BORDER_OPACITY * PERCENT)
        .with(dash_style(child.line.unwrap_or_default(), svg::CHILD_BORDER_WIDTH))
        .with(font_style())
        .number("fontSize", name.size)
        .set("fontColor", themed(TEXT))
        .set("collapsible", 0)
        .with(part_style());
    let mut cell = Cell::new(&id, &label).hint(child.hint.as_ref());
    if let Some(href) = &child.href {
        cell = cell.mark(LINK, href);
    }
    cell = cell.mark(KIND_MARK, "child").mark(NODE_MARK, &node.id);
    if let Some(kind) = &child.node_type {
        cell = cell.mark("genetic_type", kind);
    }
    let bounds = [children.x - node.x, child.y - node.y, children.width, child.height];
    let mut cells = vec![part_of(cell.style(style), &format!("{NODE_PREFIX}{}", node.id), bounds)];
    let size = children.mark;
    let image = |name: &str, markup: &str, x: f64| {
        image_part(&id, name, (NODE_MARK, &node.id), markup, [x - children.x, child.mark_y - child.y, size, size])
    };
    if let Some(kind) = &child.node_type {
        cells.push(image("icon", &type_icon(kind, types, size), children.mark_x));
    }
    if let Some(icon) = &child.icon {
        cells.push(image("brand", &brand_icon(icon, icons), children.icon_x));
    }
    cells
}

/// The plate of a tag, as a node or the legend shows it: a rounded box `id` in the fill of the tag with its label in
/// the text colour of the tag, bold, and its picture `<id>/picture` in the same colour; each cell with its box in the
/// picture, the plate first; `over` — keys set over the style of each. The caller marks them and places them.
fn plate_cells(plate: &PlateGeometry, id: &str, geometry: &GeometryFile, icons: &IconFolder, over: Style) -> Vec<(Cell, [f64; 4])> {
    let colours = geometry.tags.iter().find(|tag| tag.index == plate.index);
    let fill = colours.map_or_else(|| themed(PAGE), |tag| themed_over([&tag.fill[0], &tag.fill[1]], PAGE));
    let ink = colours.map_or_else(|| pair_over([variable(TEXT, false), variable(TEXT, true)], PAGE), |tag| pair_over([&tag.text[0], &tag.text[1]], PAGE));
    let mut style = Style::new()
        .set("rounded", 1)
        .set("absoluteArcSize", 1)
        .number("arcSize", 2.0 * plate.corner)
        .set("fillColor", fill)
        .set("strokeColor", "none")
        .set("html", 1)
        .set("whiteSpace", "nowrap")
        .set("align", "left")
        .set("verticalAlign", "top")
        .set("spacing", 0)
        .with(font_style())
        .set("fontStyle", BOLD)
        .set("fontColor", theme_colour(&ink[0], &ink[1]))
        .with(over.clone());
    let label = match &plate.label {
        Some(label) => {
            style = style
                .number("fontSize", label.size)
                .number("spacingLeft", plate.label_x - plate.x)
                .number("spacingTop", label.y - FIRST_BASELINE * label.size - LABEL_DROP - plate.y);
            html_text(&label.text)
        }
        None => String::new(),
    };
    let mut cells = vec![(Cell::new(id, &label).style(style), [plate.x, plate.y, plate.width, plate.height])];
    let picture = plate.picture.as_ref().and_then(|picture| Some((picture, icons.picture(&picture.name).ok()?)));
    if let Some((place, file)) = picture {
        let markup = picture_markup(&file, &geometry.node_types, &[(TEXT, ink)]);
        let cell = Cell::new(&format!("{id}/picture"), "").style(image_style(&markup).set("connectable", 0).with(over));
        cells.push((cell, [place.x, place.y, place.size, place.size]));
    }
    cells
}

// The images of the block: the type icon, the brand icon and the picture of a node, a tag's picture — each a
// standalone SVG in a data address of an image cell. The colours the picture takes from its style sheet are written
// into each image for both themes: an image sees no style sheet but its own.

/// The rules of the style sheet of the picture an image of each kind takes: they start with these selectors.
const SIGIL_RULES: &str = "svg .semantic-sigil";
const BRAND_RULES: &str = "svg .brand-mark";
/// The opening of the root of an image, its view box and size to follow.
const SVG_OPEN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg""#;
/// The opening of a variable in the markup of a picture.
const VARIABLE_OPEN: &str = "var(--";

/// The style of an image cell: the SVG `markup` as draw.io takes an image — base64 after `data:image/svg+xml,` with no
/// `;base64`, which would end the value of the style.
fn image_style(markup: &str) -> Style {
    Style::new().set("shape", "image").set("aspect", "fixed").set("image", format!("data:image/svg+xml,{}", base64_encode(markup.as_bytes())))
}

/// A declaration of the style sheet that an image cannot keep: a stroke that does not scale is drawn far too wide in
/// an image scaled to its cell.
const UNSCALED_STROKE: &str = "vector-effect: non-scaling-stroke;";
/// The width of a stroke in a rule of the style sheet.
const STROKE_WIDTH: &str = "stroke-width:";

/// The rules of the style sheet of the picture whose selectors start with `selector`, as written there, without the
/// strokes that do not scale.
fn sheet_rules(selector: &str) -> String {
    crate::drawing::styles::STYLE_CSS.lines().filter(|line| line.starts_with(selector)).map(|line| line.replace(UNSCALED_STROKE, "")).collect()
}

/// The stroke width of the first rule of the style sheet for exactly `selector`; none when it sets none.
fn sheet_stroke(selector: &str) -> Option<f64> {
    let rule = crate::drawing::styles::STYLE_CSS.lines().find(|line| line.starts_with(&format!("{selector} {{")))?;
    let after = &rule[rule.find(STROKE_WIDTH)? + STROKE_WIDTH.len()..];
    after[..after.find(';')?].trim().parse().ok()
}

/// A rule for both themes: the declarations of the light theme, and those of the dark one when the viewer prefers it.
fn themed_rule(selector: &str, [light, dark]: [&str; 2]) -> String {
    format!("{selector} {{ {light} }}\n@media (prefers-color-scheme: dark) {{ {selector} {{ {dark} }} }}\n")
}

/// The type icon of a node of `node_type`, `size` pixels wide: the icon of the type — a neutral sign for a type the
/// picture does not define — in the colour of its border in each theme, as the picture draws it.
fn type_icon(node_type: &str, types: &NodeTypes, size: f64) -> String {
    let (shape, [light, dark]) = match types.get(node_type) {
        Some(style) => (style.icon_svg.as_str(), pair_over([&style.light.stroke, &style.dark.stroke], MASK)),
        None => (svg::NEUTRAL_MARK_SHAPE, pair_over([variable(TEXT_MUTED, false), variable(TEXT_MUTED, true)], PAGE)),
    };
    // The picture keeps the stroke of the icon as wide on the screen at every size; the image scales it with the icon.
    let scale = size / svg::TYPE_MARK_SQUARE;
    let stroke = sheet_stroke(SIGIL_RULES).map(|width| format!("{SIGIL_RULES} {{ stroke-width: {}; }}", number(width / scale))).unwrap_or_default();
    let colour = [format!("color: {light};"), format!("color: {dark};")];
    format!(
        r#"{SVG_OPEN} viewBox="0 0 {side} {side}" width="{side}" height="{side}"><style>{}{stroke}{}</style><g class="semantic-sigil" transform="scale({})">{shape}</g></svg>"#,
        sheet_rules(SIGIL_RULES),
        themed_rule(SIGIL_RULES, [&colour[0], &colour[1]]),
        number(scale),
        side = number(size)
    )
}

/// The brand icon on its badge, as the picture draws it: the icon file of the first brand folder that has it, a
/// placeholder sign when none has.
fn brand_icon(icon: &str, icons: &IconFolder) -> String {
    format!(
        r#"{SVG_OPEN} viewBox="0 0 {side} {side}" width="{side}" height="{side}"><style>{}</style>{}</svg>"#,
        sheet_rules(BRAND_RULES),
        svg::render_icon_placed(icon, icons, "translate(0 0)"),
        side = number(svg::ICON_SIZE)
    )
}

/// A node or tag picture as a standalone SVG of its view box, with the values of every variable its markup takes in
/// each theme: from `overrides` first — a tag gives its picture the colour of its label as `--text` —, else from the
/// style sheet or the colours of a node type. A variable known nowhere keeps the fallback the markup gives it.
fn picture_markup(file: &Picture, types: &NodeTypes, overrides: &[(&str, [String; 2])]) -> String {
    let [left, top, width, height] = file.view_box;
    let mut values: BTreeMap<String, [String; 2]> = BTreeMap::new();
    let mut waiting = used_variables(&file.content);
    while let Some(name) = waiting.pop() {
        if values.contains_key(&name) {
            continue;
        }
        let value = overrides.iter().find(|(known, _)| *known == name).map(|(_, value)| value.clone()).or_else(|| theme_value(&name, types));
        if let Some(value) = value {
            // A value may name another variable: it is written too.
            waiting.extend(value.iter().flat_map(|one| used_variables(one)));
            values.insert(name, value);
        }
    }
    let declarations = |theme: usize| values.iter().map(|(name, value)| format!("{name}: {};", value[theme])).collect::<Vec<_>>().join(" ");
    let style = match values.is_empty() {
        true => String::new(),
        false => format!("<style>{}</style>", themed_rule("svg", [&declarations(0), &declarations(1)])),
    };
    format!(
        r#"{SVG_OPEN} viewBox="{} {} {} {}" width="{}" height="{}">{style}{}</svg>"#,
        number(left),
        number(top),
        number(width),
        number(height),
        number(width),
        number(height),
        file.content
    )
}

/// The names of the variables a text takes, `--name` each, in their order.
fn used_variables(text: &str) -> Vec<String> {
    text.match_indices(VARIABLE_OPEN)
        .map(|(at, _)| {
            let name = &text[at + VARIABLE_OPEN.len() - 2..];
            name[..name.find(|character: char| !(character.is_ascii_alphanumeric() || character == '-' || character == '_')).unwrap_or(name.len())].to_string()
        })
        .collect()
}

/// A variable of the picture in both themes, as declared: a variable of the style sheet, or the fill or the border of a
/// node type, `--<type>-fill` and `--<type>-stroke`.
fn theme_value(name: &str, types: &NodeTypes) -> Option<[String; 2]> {
    let [light, dark] = variables();
    if let (Some(light), Some(dark)) = (light.get(name), dark.get(name)) {
        return Some([light.clone(), dark.clone()]);
    }
    let kind = name.strip_prefix("--")?;
    types.iter().find_map(|(type_name, style)| match kind.strip_prefix(type_name.as_str())? {
        "-fill" => Some([style.light.fill.clone(), style.dark.fill.clone()]),
        "-stroke" => Some([style.light.stroke.clone(), style.dark.stroke.clone()]),
        _ => None,
    })
}

// The connectors of the relations: their ports and bends, their looks — lines with heads and dashes, bands —,
// the jumps of their crossings, their labels and tooltips.

/// A port is a share of the width and of the height of its shape, rounded to 4 places.
const PORT_SCALE: f64 = 10_000.0;
/// draw.io's `flexArrow` head is this many `endSize` long, its outline included; measured against draw.io 29.
const FLEX_HEAD_LENGTH: f64 = 3.0;
/// How far the outline of the barbs of a `flexArrow` head, 1.5 pixels wide, reaches past `width` + `endWidth` across
/// the band, pixels: half the stroke and the mitre of the barbs; measured against draw.io 29.
const FLEX_BARB_REACH: f64 = 5.5;
/// draw.io's own page colour behind a label, in either theme.
const PAGE_GROUND: &str = "default";

/// The connectors of the relations: the bands first, in the order of the geometry, then the lines in `line_order`.
/// The ids count the relations of a pair in the order of the geometry, as the layout names them.
/// `ground` — the colour under the label of a relation.
fn connectors(edges: &[EdgeGeometry], shapes: &HashMap<&str, &NodeGeometry>, types: &NodeTypes, ground: Ground) -> String {
    let keys = crate::picture::pair_keys(edges.iter().map(|edge| (edge.from.as_str(), edge.to.as_str())));
    let looks: Vec<Option<LineLook>> = edges.iter().map(|edge| crate::drawing::lines::line_look(edge, types)).collect();
    let bands: Vec<bool> = looks.iter().map(|look| look.as_ref().is_some_and(|look| look.band.is_some())).collect();
    let (order, cut) = line_order(edges, &bands);
    let bands = (0..edges.len()).filter(|&index| bands[index]);
    bands
        .chain(order)
        .filter_map(|index| {
            let edge = &edges[index];
            let style = edge.kind.as_ref().and_then(|kind| types.get(kind));
            connector(edge, &keys[index], shapes, looks[index].as_ref().zip(style), cut[index], ground)
        })
        .map(|cell| cell.text())
        .collect()
}

/// The order of the lines — every relation that is no band — and whether each relation is cut. draw.io cuts the
/// jump of a crossing in the connector that has a `jumpStyle` and comes later in the document, so a line the picture
/// cuts comes after every line it passes under, and has the jump. Otherwise the main lines come first and the others
/// keep the order of the geometry; where the crossings make a cycle, the next line in that order breaks it.
fn line_order(edges: &[EdgeGeometry], bands: &[bool]) -> (Vec<usize>, Vec<bool>) {
    let lines: Vec<usize> = (0..edges.len()).filter(|&index| !bands[index]).collect();
    let crossed: Vec<EdgeGeometry> = lines.iter().map(|&index| edges[index].clone()).collect();
    let mut under: Vec<Vec<usize>> = vec![Vec::new(); edges.len()];
    let mut cut = vec![false; edges.len()];
    for crossing in crate::drawing::lines::crossings(&crossed) {
        under[lines[crossing.cut]].push(lines[crossing.over]);
        cut[lines[crossing.cut]] = true;
    }
    let mut waiting: Vec<usize> = lines.iter().copied().filter(|&index| edges[index].primary).collect();
    waiting.extend(lines.iter().copied().filter(|&index| !edges[index].primary));
    let mut placed = vec![false; edges.len()];
    let mut order = Vec::with_capacity(waiting.len());
    while !waiting.is_empty() {
        let next = waiting.iter().position(|&index| under[index].iter().all(|&over| placed[over])).unwrap_or(0);
        let index = waiting.remove(next);
        placed[index] = true;
        order.push(index);
    }
    (order, cut)
}

/// A head of a connector at its `end` — `start` or `end` — in draw.io's terms: the arrow of the same name, filled or
/// not, as long as the head of the picture on a line this wide.
fn head_style(end: &str, head: &Head, width: f64) -> Style {
    Style::new()
        .set(&format!("{end}Arrow"), head.drawio())
        .set(&format!("{end}Fill"), u8::from(head.filled))
        .number(&format!("{end}Size"), head.drawio_size() * width)
}

/// A share of the width or the height of a shape, rounded as a port is.
fn share(value: f64, from: f64, length: f64) -> f64 {
    // Adding zero turns a negative zero into zero.
    ((value - from) / length * PORT_SCALE).round() / PORT_SCALE + 0.0
}

/// The point of a shape a line ends at, as shares of its width and height: `[(x − left) / width, (y − top) / height]`.
#[cfg(test)]
fn port(point: [f64; 2], shape: &NodeGeometry) -> [f64; 2] {
    port_in(point, [shape.x, shape.y, shape.width, shape.height])
}

/// The point a line ends at as shares of the box `[left, top, width, height]` of the cell it touches.
fn port_in(point: [f64; 2], [left, top, width, height]: [f64; 4]) -> [f64; 2] {
    [share(point[0], left, width), share(point[1], top, height)]
}

/// Where a line ends: for the element its end names and the point it ends at, the id of the cell it touches and the
/// box `[left, top, width, height]` of that cell; none — the end touches no cell.
type EndAt<'a> = dyn Fn(&str, [f64; 2]) -> Option<(String, [f64; 4])> + 'a;

/// The ends of the lines of a diagram of nodes: the cell of the node a line names, wherever the line ends on it.
fn node_end<'a>(shapes: &'a HashMap<&str, &NodeGeometry>) -> impl Fn(&str, [f64; 2]) -> Option<(String, [f64; 4])> + 'a {
    |id, _| shapes.get(id).map(|shape| (format!("{NODE_PREFIX}{id}"), [shape.x, shape.y, shape.width, shape.height]))
}

/// The ports of every shape the connectors end at: one per distinct point, by side — top, right, bottom, left —
/// then along it, left to right and top to bottom; a point off the sides last.
fn ports<'a>(edges: &[EdgeGeometry], shapes: &HashMap<&str, &'a NodeGeometry>) -> HashMap<&'a str, Vec<[f64; 2]>> {
    let mut found = ports_at(edges, &node_end(shapes));
    shapes.values().filter_map(|shape| Some((shape.id.as_str(), found.remove(&format!("{NODE_PREFIX}{}", shape.id))?))).collect()
}

/// The ports of every cell the connectors end at, by the id of the cell; `end_at` — the cell each end touches.
fn ports_at(edges: &[EdgeGeometry], end_at: &EndAt) -> HashMap<String, Vec<[f64; 2]>> {
    let scaled = |value: f64| (value * PORT_SCALE).round() as i64;
    let whole = scaled(1.0);
    let mut found: HashMap<String, BTreeSet<(u8, i64, i64, i64)>> = HashMap::default();
    for edge in edges.iter().filter(|edge| edge.points.len() >= 2) {
        let ends = [(&edge.from, edge.points[0]), (&edge.to, edge.points[edge.points.len() - 1])];
        for (id, point) in ends {
            let Some((cell, bounds)) = end_at(id, point) else { continue };
            let [x, y] = port_in(point, bounds).map(scaled);
            let key = match (x, y) {
                (_, 0) => (0, x, x, y),
                (x_, _) if x_ == whole => (1, y, x, y),
                (_, y_) if y_ == whole => (2, x, x, y),
                (0, _) => (3, y, x, y),
                _ => (4, x, x, y),
            };
            found.entry(cell).or_default().insert(key);
        }
    }
    found
        .into_iter()
        .map(|(id, keys)| (id, keys.into_iter().map(|(_, _, x, y)| [x as f64 / PORT_SCALE, y as f64 / PORT_SCALE]).collect()))
        .collect()
}

/// The cell of a relation: a connector from the shape of its source to the shape of its target, through the ports
/// and the bends of the line the picture draws, in the look of its type — `typed`, the look and the type —, and its
/// label; `cut` — the picture cuts a gap in it where it passes under another line. None for a relation without a
/// line. `ground` — the colour under its label.
fn connector(
    edge: &EdgeGeometry,
    key: &str,
    shapes: &HashMap<&str, &NodeGeometry>,
    typed: Option<(&LineLook, &NodeTypeStyle)>,
    cut: bool,
    ground: Ground,
) -> Option<Cell> {
    connector_at(edge, key, &node_end(shapes), typed, cut, Style::new(), ground)
}

/// The colour under the label of a relation in both themes, as draw.io takes it — the face of the frame the label
/// lies in —; none for a label on the page.
type Ground<'a> = &'a dyn Fn(&EdgeGeometry) -> Option<String>;

/// No colour under any label: every label lies on the page.
fn on_page(_: &EdgeGeometry) -> Option<String> {
    None
}

/// The cell of a relation as `connector` makes it, its ends on the cells `end_at` gives, and the keys of `over` set
/// over its style: the look of a kind of diagram that draws its lines otherwise.
fn connector_at(
    edge: &EdgeGeometry,
    key: &str,
    end_at: &EndAt,
    typed: Option<(&LineLook, &NodeTypeStyle)>,
    cut: bool,
    over: Style,
    ground: Ground,
) -> Option<Cell> {
    let points = drawn_line(&edge.points);
    if points.len() < 2 {
        return None;
    }
    let mut style = Style::new().set("edgeStyle", "orthogonalEdgeStyle");
    let ends = [("exit", &edge.from, points[0]), ("entry", &edge.to, points[points.len() - 1])];
    let mut terminals = Vec::new();
    let mut ports = Style::new();
    for (end, id, point) in ends {
        let Some((cell, bounds)) = end_at(id, point) else { continue };
        let [x, y] = port_in(point, bounds);
        ports = ports
            .set(&format!("{end}X"), x)
            .set(&format!("{end}Y"), y)
            .set(&format!("{end}Dx"), 0)
            .set(&format!("{end}Dy"), 0)
            .set(&format!("{end}Perimeter"), 0);
        terminals.push((if end == "exit" { "source" } else { "target" }, cell));
    }
    let band = typed.and_then(|(look, type_style)| look.band.as_ref().map(|band| (band, type_style)));
    style = match (band, typed) {
        (Some((band, type_style)), _) => style.with(band_style(band, type_style)).set("html", 1).with(ports),
        (None, Some((look, type_style))) => style.with(line_style(look.width, look.start.as_ref(), look.end.as_ref(), type_colour(type_style))).with(ports),
        (None, None) => {
            let head = looks::head(looks::DEFAULT_END);
            style.with(line_style(crate::looks::RELATION_WIDTH, None, head.as_ref(), themed(ARROW))).with(ports)
        }
    };
    let width = match band {
        Some(_) => crate::looks::BAND_OUTLINE,
        None => typed.map_or(crate::looks::RELATION_WIDTH, |(look, _)| look.width),
    };
    style = style.with(dash_style(edge.line, width));
    // A line the picture cuts gets the gap where it passes under a line before it, as wide as the gap of the picture.
    if cut {
        style = style.set("jumpStyle", "gap").number("jumpSize", 2.0 * crate::drawing::lines::CROSSING_GAP);
    }
    style = style.with(over);
    let (value, place) = match &edge.label {
        Some(label) => {
            let text_box = &label.text_box;
            style = style.with(font_style()).number("fontSize", text_box.size).set("fontColor", themed(TEXT_MUTED));
            // A label stands on the colour of what lies under it, as the picture's plate does: the face of the frame
            // it lies in, else draw.io's own page colour in either theme; inside a band it reads on the band's fill.
            let inside = band.is_some_and(|(band, _)| crate::drawing::lines::label_inside_band(edge, band));
            let plate = match inside {
                true => "none".to_string(),
                false => ground(edge).unwrap_or_else(|| PAGE_GROUND.to_string()),
            };
            style = style.set("labelBackgroundColor", plate);
            let centre = [text_box.x + text_box.width / 2.0, text_box.y + text_box.height / 2.0];
            (connector_label(&label.text, label.technology.as_deref()), Some(label_place(&points, centre)))
        }
        None => (String::new(), None),
    };
    let mut cell = Cell::new(&format!("{RELATION_PREFIX}{key}"), &value).hint(edge.hint.as_ref());
    if let Some(href) = &edge.href {
        cell = cell.mark(LINK, href);
    }
    cell = cell.mark(KIND_MARK, "relation").mark(ID_MARK, &edge.id).mark("genetic_from", &edge.from).mark("genetic_to", &edge.to);
    if let Some(kind) = &edge.kind {
        cell = cell.mark("genetic_type", kind);
    }
    if let Some(fan) = &edge.fan {
        cell = cell.mark("genetic_fan", fan);
    }
    if edge.primary {
        cell = cell.mark("genetic_role", "main");
    }
    cell = cell.style(style).attribute("edge", 1).attribute("parent", LAYER_ID);
    let attached = ["source", "target"].map(|name| terminals.iter().any(|(terminal, _)| *terminal == name));
    for (name, id) in terminals {
        cell = cell.attribute(name, id);
    }
    Some(cell.geometry(edge_geometry(&points, place, attached)))
}

/// The style of a line: its corners, colour and width, and its heads.
fn line_style(width: f64, start: Option<&Head>, end: Option<&Head>, colour: String) -> Style {
    Style::new()
        .set("rounded", 1)
        .number("arcSize", 2.0 * crate::drawing::lines::CORNER_RADIUS)
        .set("html", 1)
        .set("strokeColor", colour)
        .number("strokeWidth", width)
        .with(start.map_or_else(Style::new, |head| head_style("start", head, width)))
        // draw.io's own end is an arrow, its start none.
        .with(end.map_or_else(|| Style::new().set("endArrow", looks::NO_HEAD), |head| head_style("end", head, width)))
}

/// The style of a band: draw.io's `flexArrow` as wide as the band between the middles of its outline, its turns
/// rounded as the picture turns it, the block head of draw.io as long and as wide as the head of the picture — none
/// for a band that ends flush —, the fill of the nodes of its type and the colour of its lines.
fn band_style(band: &BandShape, type_style: &NodeTypeStyle) -> Style {
    let outline = crate::looks::BAND_OUTLINE;
    let width = band.width + outline;
    let mut style = Style::new()
        .set("shape", "flexArrow")
        .set("rounded", 1)
        .number("arcSize", 2.0 * band.turn_radius())
        .number("width", width)
        .set("startArrow", looks::NO_HEAD);
    style = match &band.head {
        Some(_) => style
            .set("endArrow", "block")
            .number("endWidth", 2.0 * band.head_half_extent() - width - FLEX_BARB_REACH)
            .number("endSize", band.head_length() / FLEX_HEAD_LENGTH),
        None => style.set("endArrow", looks::NO_HEAD),
    };
    style
        .set("fillColor", themed_over([&type_style.light.fill, &type_style.dark.fill], PAGE))
        .set("strokeColor", type_colour(type_style))
        .number("strokeWidth", outline)
}

/// The text of a hint as a tooltip of draw.io: its visible text, plain, escaped.
fn hint_text(hint: &str) -> String {
    html_text(&crate::hints::text(hint))
}

/// The polyline a connector draws: the points of the picture's line — its lanes at a shared port included — without
/// a point that repeats the one before it.
fn drawn_line(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(points.len());
    for &point in points {
        if out.last() != Some(&point) {
            out.push(point);
        }
    }
    out
}

/// The geometry of a connector: every point between its two ends as a bend draw.io keeps, the place of its label,
/// and the end points of the ends that touch no shape — `loose`, of the source and of the target.
fn edge_geometry(points: &[[f64; 2]], label: Option<(f64, [f64; 2])>, [source, target]: [bool; 2]) -> String {
    let point = |[x, y]: [f64; 2], name: &str| format!(r#"<mxPoint x="{}" y="{}"{name}/>"#, number(x), number(y));
    let along = label.map(|(along, _)| format!(r#" x="{}" y="0""#, four_places(along))).unwrap_or_default();
    let mut inside = String::new();
    if points.len() > 2 {
        let bends: String = points[1..points.len() - 1].iter().map(|&bend| point(bend, "")).collect();
        inside.push_str(&format!(r#"<Array as="points">{bends}</Array>"#));
    }
    if !source {
        inside.push_str(&point(points[0], r#" as="sourcePoint""#));
    }
    if !target {
        inside.push_str(&point(points[points.len() - 1], r#" as="targetPoint""#));
    }
    if let Some((_, offset)) = label {
        inside.push_str(&point(offset, r#" as="offset""#));
    }
    format!(r#"<mxGeometry{along} relative="1" as="geometry">{inside}</mxGeometry>"#)
}

/// A share along a connector, as precise as a port.
fn four_places(value: f64) -> String {
    format!("{}", (value * PORT_SCALE).round() / PORT_SCALE + 0.0)
}

/// The label of a connector, one HTML value: its lines as the picture breaks them, then the technology in brackets
/// at its own size and colour.
fn connector_label(text: &str, technology: Option<&str>) -> String {
    let mut label = text.lines().map(html_text).collect::<Vec<_>>().join("<br>");
    if let Some(technology) = technology {
        label.push_str(&format!(
            r#"<div style="font-size:{}px;color:{}">{}</div>"#,
            number(text::EDGE_TECHNOLOGY_FONT),
            themed(EDGE_TECHNOLOGY),
            html_text(technology)
        ));
    }
    label
}

/// Where a label centred at `centre` stands on a polyline in draw.io's terms (research of the format: the place is
/// linear along the length): the point Q of the line nearest the centre, as a share of the length from −1 at the
/// start to 1 at the end, and the offset of the centre from Q.
fn label_place(points: &[[f64; 2]], centre: [f64; 2]) -> (f64, [f64; 2]) {
    let mut walked = 0.0;
    let mut nearest: Option<(f64, f64, [f64; 2])> = None;
    for pair in points.windows(2) {
        let ([ax, ay], [bx, by]) = (pair[0], pair[1]);
        let length = (bx - ax).hypot(by - ay);
        let along = match length > 0.0 {
            true => (((centre[0] - ax) * (bx - ax) + (centre[1] - ay) * (by - ay)) / length).clamp(0.0, length),
            false => 0.0,
        };
        let foot = match length > 0.0 {
            true => [ax + (bx - ax) * along / length, ay + (by - ay) * along / length],
            false => [ax, ay],
        };
        let distance = (centre[0] - foot[0]).hypot(centre[1] - foot[1]);
        if nearest.is_none_or(|(least, _, _)| distance < least) {
            nearest = Some((distance, walked + along, foot));
        }
        walked += length;
    }
    let Some((_, at, foot)) = nearest.filter(|_| walked > 0.0) else {
        return (0.0, [0.0, 0.0]);
    };
    (2.0 * at / walked - 1.0, [centre[0] - foot[0], centre[1] - foot[1]])
}

// The frames of the block: the containers of nodes and the bands of a grid drawn as frames — lanes and phases — as
// container cells. A frame holds the nodes and the frames inside it, their places relative to it: a frame dragged
// takes them along, and a node dropped into it joins it. Its title is its own label, at the top-left as in the picture.

/// The prefix of the id of a frame, before the Genetic id of its container or band.
const FRAME_PREFIX: &str = "frame:";
/// The marks of a frame: its type; for a band of the grid, `row` or `column`; for a part of a frame, its frame.
const TYPE_MARK: &str = "genetic_type";
const BAND_MARK: &str = "genetic_band";
const FRAME_MARK: &str = "genetic_frame";

/// The look of the frames of one picture: the share of opacity of their faces and their outline, as the picture draws
/// them — a sequence by its model.
struct FrameLook<'a> {
    settings: &'a Settings,
    sequence: bool,
}

impl<'a> FrameLook<'a> {
    fn of(geometry: &GeometryFile, settings: &'a Settings) -> FrameLook<'a> {
        FrameLook { settings, sequence: !geometry.trunks.is_empty() }
    }

    /// The share of opacity of the face of a frame of `kind` over what lies under it.
    fn fill_opacity(&self, kind: Option<&str>) -> f64 {
        let own = kind.filter(|_| self.sequence).and_then(|kind| self.settings.sequence.frame_fill_opacity.get(kind));
        own.copied().unwrap_or(self.settings.render.container_fill_opacity)
    }

    /// The colours of a band of the grid and of its table: the type grid of the picture, else of the engine.
    fn grid<'b>(&'b self, types: &'b NodeTypes) -> Option<&'b NodeTypeStyle> {
        types.get(svg::GRID_TYPE).or_else(|| self.settings.render.node_types.get(svg::GRID_TYPE))
    }

    /// The width of the outline of a frame and its share of opacity.
    fn outline(&self) -> (f64, f64) {
        match self.sequence {
            true => (self.settings.sequence.frame_width_pixels, self.settings.sequence.frame_opacity),
            false => (svg::FRAME_BORDER_WIDTH, 1.0),
        }
    }
}

/// A frame the block draws as a cell of its own: not a cell of a table, which the table draws, nor a block of steps of
/// a sequence, which its steps draw.
fn frame_drawn(frame: &FrameGeometry) -> bool {
    !frame.cell && frame.steps.is_empty()
}

/// The innermost frame drawn as a cell that holds the box `[x, y, width, height]` whole, `own` — the frame of the box
/// itself — left out; none for a box on the page. A participant of a sequence keeps to the page: it is a group of its
/// own with its lifeline.
fn holder<'a>(geometry: &'a GeometryFile, [x, y, width, height]: [f64; 4], own: Option<&FrameGeometry>) -> Option<&'a FrameGeometry> {
    if !geometry.trunks.is_empty() {
        return None;
    }
    geometry
        .frames
        .iter()
        .filter(|frame| frame_drawn(frame) && !own.is_some_and(|own| std::ptr::eq(own, *frame)))
        .filter(|frame| frame.x <= x && frame.y <= y && x + width <= frame.x + frame.width && y + height <= frame.y + frame.height)
        .min_by(|a, b| (a.width * a.height).total_cmp(&(b.width * b.height)))
}

/// The parent of the cell of the box and the box relative to it: the frame that holds it, else the layer.
fn placed(geometry: &GeometryFile, bounds: [f64; 4], own: Option<&FrameGeometry>) -> (String, [f64; 4]) {
    let [x, y, width, height] = bounds;
    match holder(geometry, bounds, own) {
        Some(frame) => (format!("{FRAME_PREFIX}{}", frame.id), [x - frame.x, y - frame.y, width, height]),
        None => (LAYER_ID.to_string(), bounds),
    }
}

/// The type of a frame when the picture defines it.
fn typed<'a>(frame: &FrameGeometry, types: &'a NodeTypes) -> Option<(&'a str, &'a NodeTypeStyle)> {
    let kind = frame.frame_type.as_deref()?;
    types.get_key_value(kind).map(|(kind, style)| (kind.as_str(), style))
}

/// The cells of the frames, each before the frames inside it — the outer ones first — and each with its parts after it:
/// the type icon of its title and the borders it shares with the bands after it. The face of a frame inside another is
/// laid over the face of that one, as the picture lays them.
fn frame_cells(geometry: &GeometryFile, look: &FrameLook) -> Vec<Cell> {
    faces(geometry, look).into_iter().flat_map(|(frame, face)| frame_parts(frame, geometry, look, &face)).collect()
}

/// The frames drawn as cells, outer first, each with its face in both themes, opaque over what lies under it.
fn faces<'a>(geometry: &'a GeometryFile, look: &FrameLook) -> Vec<(&'a FrameGeometry, [String; 2])> {
    let mut frames: Vec<&FrameGeometry> = geometry.frames.iter().filter(|frame| frame_drawn(frame)).collect();
    // The nesting height: a frame holding frames is deeper, and comes before them.
    frames.sort_by_key(|frame| std::cmp::Reverse(frame.depth));
    let page = [variable(PAGE, false).to_string(), variable(PAGE, true).to_string()];
    let mut known: HashMap<&str, [String; 2]> = HashMap::default();
    let mut faces = Vec::new();
    for frame in frames {
        let under = holder(geometry, [frame.x, frame.y, frame.width, frame.height], Some(frame))
            .and_then(|outer| known.get(outer.id.as_str()))
            .unwrap_or(&page)
            .clone();
        let face = frame_face(frame, &geometry.node_types, look, &under);
        known.insert(&frame.id, face.clone());
        faces.push((frame, face));
    }
    faces
}

/// The face under a point, as draw.io takes a colour: the face of the innermost frame of `faces` that holds it; none
/// for a point on the page.
fn frame_face_at(faces: &[(&FrameGeometry, [String; 2])], [x, y]: [f64; 2]) -> Option<String> {
    faces
        .iter()
        .filter(|(frame, _)| frame.x <= x && x <= frame.x + frame.width && frame.y <= y && y <= frame.y + frame.height)
        .min_by(|(a, _), (b, _)| (a.width * a.height).total_cmp(&(b.width * b.height)))
        .map(|(_, [light, dark])| theme_colour(light, dark))
}

/// The face of a frame in both themes, opaque over `under`: a typed frame the fill of its type at the share of opacity
/// of a frame, a band of the grid the fill of the type grid, any other frame the face of a frame without a type.
fn frame_face(frame: &FrameGeometry, types: &NodeTypes, look: &FrameLook, under: &[String; 2]) -> [String; 2] {
    match (typed(frame, types), look.grid(types)) {
        (Some((kind, style)), _) => tinted_over([&style.light.fill, &style.dark.fill], look.fill_opacity(Some(kind)), under),
        (None, Some(grid)) if frame.band => tinted_over([&grid.light.fill, &grid.dark.fill], 1.0, under),
        _ => tinted_over([region_fill(), region_fill()], 1.0, under),
    }
}

/// The colour of the border and the title of a frame in both themes: the border of its type, of the type grid for a
/// band of the grid, else the border of a frame without a type.
fn frame_tone(frame: &FrameGeometry, types: &NodeTypes, look: &FrameLook) -> String {
    match (typed(frame, types), look.grid(types)) {
        (Some((_, style)), _) => themed_over([&style.light.stroke, &style.dark.stroke], PAGE),
        (None, Some(grid)) if frame.band => themed_over([&grid.light.stroke, &grid.dark.stroke], PAGE),
        _ => themed(REGION_STROKE),
    }
}

/// The cell of a frame and its parts: the type icon before its title, and the borders it shares with the bands before
/// it — the top and the left one —, each a line in the frame.
fn frame_parts(frame: &FrameGeometry, geometry: &GeometryFile, look: &FrameLook, face: &[String; 2]) -> Vec<Cell> {
    let types = &geometry.node_types;
    let id = format!("{FRAME_PREFIX}{}", frame.id);
    let tone = frame_tone(frame, types, look);
    let (width, opacity) = look.outline();
    let kind = typed(frame, types);
    // The title starts after the type icon of a typed frame; its number stays in the text, as written.
    let shift = kind.map_or(0.0, |_| text::FRAME_TITLE_MARK_ADVANCE);
    let title = &frame.title;
    let baseline = title.y + text::FRAME_TITLE_BASELINE;
    let mut style = Style::new()
        .set("html", 1)
        .set("verticalAlign", "top")
        .set("align", "left")
        .set("spacing", 0)
        .number("spacingTop", baseline - FIRST_BASELINE * title.size - LABEL_DROP - frame.y)
        .number("spacingLeft", title.x + text::FRAME_TITLE_INSET + shift - frame.x)
        .set("fillColor", theme_colour(&face[0], &face[1]))
        .set("strokeColor", &tone)
        .number("strokeWidth", width)
        .with(dash_style(frame.line, width))
        .with(font_style())
        .number("fontSize", title.size)
        .set("fontStyle", BOLD)
        .set("fontColor", &tone)
        .set("container", 1)
        .set("collapsible", 0)
        .set("recursiveResize", 0);
    if opacity != 1.0 {
        style = style.number("strokeOpacity", opacity * PERCENT);
    }
    // A band that shares a side with the band beside it leaves that side out: the shared border is drawn once, a line
    // of the earlier band. draw.io rounds all four corners or none: a frame with a square corner has none.
    let square = svg::square_corners(frame, &geometry.frames);
    let shared = svg::shared_sides(frame, &geometry.frames);
    if shared.iter().any(Option::is_some) {
        let [top, right, bottom, left] = shared.map(|side| u8::from(side.is_none()));
        style = Style::new().set("shape", "partialRectangle").with(style).set("top", top).set("right", right).set("bottom", bottom).set("left", left);
    } else if square.iter().all(|square| !square) {
        style = Style::new().set("rounded", 1).set("absoluteArcSize", 1).number("arcSize", 2.0 * svg::FRAME_CORNER_RADIUS).with(style);
    }
    let (parent, bounds) = placed(geometry, [frame.x, frame.y, frame.width, frame.height], Some(frame));
    let mut cell = Cell::new(&id, &html_text(&frame.label)).hint(frame.hint.as_ref());
    if let Some(href) = &frame.href {
        cell = cell.mark(LINK, href);
    }
    cell = cell.mark(KIND_MARK, "frame").mark(ID_MARK, &frame.id);
    if let Some(kind) = &frame.frame_type {
        cell = cell.mark(TYPE_MARK, kind);
    }
    if let Some(band) = frame.band.then(|| band_axis(geometry, &frame.id)).flatten() {
        cell = cell.mark(BAND_MARK, band);
    }
    let mut cells = vec![cell.style(style).attribute("vertex", 1).attribute("parent", parent).bounds(bounds)];
    if let Some((kind, _)) = kind {
        cells.push(title_icon(frame, &id, kind, types));
    }
    // The top and the left side: the band beside is the earlier one, and the border is a line of this frame, drawn
    // after the face of either band as the picture draws it after the frames — a line of the earlier band would lie
    // half under this one's face.
    for (side, earlier) in [(TOP, shared[TOP]), (LEFT, shared[LEFT])] {
        let Some(earlier) = earlier else { continue };
        let (line, owner) = svg::divider(&geometry.frames[earlier], frame, types);
        cells.push(divider_cell(frame, &id, side, line, &frame_tone(owner, types, look), width));
    }
    cells
}

/// The type icon before the title of a frame of `kind`, at its place in the picture: a part of the frame's cell `id`.
fn title_icon(frame: &FrameGeometry, id: &str, kind: &str, types: &NodeTypes) -> Cell {
    let title = &frame.title;
    let size = text::FRAME_TITLE_MARK_SIZE;
    let place = [title.x + text::FRAME_TITLE_INSET - frame.x, title.y + text::FRAME_TITLE_MARK_TOP - frame.y, size, size];
    let style = image_style(&type_icon(kind, types, size)).set("part", 1).set("connectable", 0);
    Cell::new(&format!("{id}/icon"), "")
        .mark(KIND_MARK, "icon")
        .mark(FRAME_MARK, &frame.id)
        .style(style)
        .attribute("vertex", 1)
        .attribute("parent", id)
        .bounds(place)
}

/// The sides of a frame as `square_corners` and `shared_sides` count them: top, right, bottom, left.
const TOP: usize = 0;
const LEFT: usize = 3;

/// The border a band shares with the band before it, as a line of the band: along its top or its left side, in its
/// line and colour, a part of the band that takes no connector.
fn divider_cell(frame: &FrameGeometry, id: &str, side: usize, line: LineStyle, tone: &str, width: f64) -> Cell {
    let (bounds, direction) = match side {
        LEFT => ([-width / 2.0, 0.0, width, frame.height], Some("south")),
        _ => ([0.0, -width / 2.0, frame.width, width], None),
    };
    let mut style = Style::new().set("shape", "line").set("strokeColor", tone).number("strokeWidth", width).with(dash_style(line, width));
    if let Some(direction) = direction {
        style = style.set("direction", direction);
    }
    let name = if side == LEFT { "left" } else { "top" };
    Cell::new(&format!("{id}/divider:{name}"), "")
        .mark(KIND_MARK, "divider")
        .mark(FRAME_MARK, &frame.id)
        .style(style.set("part", 1).set("connectable", 0))
        .attribute("vertex", 1)
        .attribute("parent", id)
        .bounds(bounds)
}

/// Whether the band `id` of the grid is a row or a column, by the spec the picture carries.
fn band_axis(geometry: &GeometryFile, id: &str) -> Option<&'static str> {
    let spec: serde_json::Value = serde_json::from_str(geometry.spec_text.as_ref()?).ok()?;
    let holds = |axis: &str| spec["grid"][axis].as_array().is_some_and(|bands| bands.iter().any(|band| band["id"] == id));
    [("rows", "row"), ("columns", "column")].into_iter().find(|(axis, _)| holds(axis)).map(|(_, name)| name)
}

// The table of a grid as draw.io's General Table: the table, a row per band of the picture — the strip of the column
// titles first —, a cell per column. The lines between the rows are the top sides of the rows, the lines between the
// columns the left sides of the cells, each in its own line; the tints of the typed bands are the faces of their rows
// and cells; the title cells hold their titles, descriptions, type icons and pictures. The cells of the table are
// not cells of the block: the nodes in them lie on the page over the table.

/// The id of the table; its rows and cells take it with a slash before their own names.
const GRID_ID: &str = "grid";
/// Two places closer than this are one line of the table, pixels: the rounding of the geometry.
const SAME_PLACE: f64 = 0.011;

/// A line across the table between two rows or two columns: its place and its line.
#[derive(Clone, Copy)]
struct Boundary {
    at: f64,
    line: LineStyle,
}

/// The cells of the table: the table, then each row with its cells after it, the parts of a title cell after the cell.
fn grid_cells(grid: &GridGeometry, geometry: &GeometryFile, icons: &IconFolder, look: &FrameLook) -> Vec<Cell> {
    let types = &geometry.node_types;
    let lines: Vec<&GridLine> = grid.separators.iter().chain(&grid.rules).collect();
    // The lines between the rows run across, those between the columns down.
    let rows = boundaries(grid.y, grid.y + grid.height, lines.iter().filter(|line| line.points[0][1] == line.points[1][1]).map(|line| (line.points[0][1], line.line)));
    let columns = boundaries(grid.x, grid.x + grid.width, lines.iter().filter(|line| line.points[0][0] == line.points[1][0]).map(|line| (line.points[0][0], line.line)));
    let grid_look = look.grid(types);
    let face = table_face(grid_look);
    let tone = grid_look.map_or_else(|| themed(TEXT_MUTED), |style| themed_over([&style.light.stroke, &style.dark.stroke], PAGE));
    let table = Style::new()
        .set("shape", "table")
        .set("startSize", 0)
        .set("container", 1)
        .set("collapsible", 0)
        .set("childLayout", "tableLayout")
        .set("rowLines", 0)
        .set("columnLines", 0)
        .set("html", 1)
        .set("fillColor", theme_colour(&face[0], &face[1]))
        .set("strokeColor", &tone)
        .number("strokeWidth", grid.stroke);
    let mut cells = vec![
        Cell::new(GRID_ID, "")
            .mark(KIND_MARK, "grid")
            .style(table)
            .attribute("vertex", 1)
            .attribute("parent", LAYER_ID)
            .bounds([grid.x, grid.y, grid.width, grid.height]),
    ];
    // The tints of the typed bands: a row's the face of its row, a column's the face of its cells, over the row's.
    let opacity = look.fill_opacity(None);
    let tint = |at: f64, across: bool| {
        grid.tints.iter().filter(|tint| !tint.area && types.contains_key(&tint.band_type)).find(|tint| match across {
            true => near(tint.y, at) && near(tint.width, grid.width),
            false => near(tint.x, at) && near(tint.height, grid.height),
        })
    };
    // A table whose lines run in pieces, around areas or in their lines: draw.io's table merges no cells, so the
    // lines move onto the cells and each side of a cell is drawn only where a piece of a line covers it, in that
    // piece's line; the inside of an area has none.
    let pieced = grid.separators.iter().any(|line| {
        let [[x0, y0], [x1, y1]] = line.points;
        !near((x1 - x0).abs() + (y1 - y0).abs(), if y0 == y1 { grid.width } else { grid.height })
    });
    // The titles of the areas, laid over the table after it.
    let mut labels = Vec::new();
    // The line along `axis` — 1 across, 0 down — at `at` that covers the place `middle` along it.
    let edge = |axis: usize, at: f64, middle: f64| {
        lines.iter().find(|line| {
            let [a, b] = line.points;
            a[axis] == b[axis] && near(a[axis], at) && a[1 - axis].min(b[1 - axis]) < middle && middle < a[1 - axis].max(b[1 - axis])
        })
    };
    for (row, [top, bottom]) in spans(&rows).enumerate() {
        let row_id = format!("{GRID_ID}/row:{row}");
        let row_face = tint(top.at, true).and_then(|tint| types.get(&tint.band_type)).map(|style| tinted_over([&style.light.fill, &style.dark.fill], opacity, &face));
        let mut style = Style::new()
            .set("shape", "tableRow")
            .set("horizontal", 0)
            .set("startSize", 0)
            .set("swimlaneHead", 0)
            .set("swimlaneBody", 0)
            .set("strokeColor", "inherit")
            .set("top", u8::from(row > 0 && !pieced))
            .set("left", 0)
            .set("bottom", 0)
            .set("right", 0)
            .set("collapsible", 0)
            .set("dropTarget", 0)
            .set("fillColor", row_face.as_ref().map_or_else(|| "none".to_string(), |face| theme_colour(&face[0], &face[1])))
            .set("html", 1);
        if row > 0 && !pieced {
            style = style.number("strokeWidth", grid.stroke).with(dash_style(top.line, grid.stroke));
        }
        cells.push(Cell::new(&row_id, "").mark(KIND_MARK, "grid-row").style(style).attribute("vertex", 1).attribute("parent", GRID_ID).bounds([0.0, top.at - grid.y, grid.width, bottom.at - top.at]));
        let under = row_face.clone().unwrap_or_else(|| face.clone());
        for (column, [left, right]) in spans(&columns).enumerate() {
            let cell_face = tint(left.at, false).and_then(|tint| types.get(&tint.band_type)).map(|style| tinted_over([&style.light.fill, &style.dark.fill], opacity, &under));
            // The tint of a typed area over the tints of its bands.
            let centre = [(left.at + right.at) / 2.0, (top.at + bottom.at) / 2.0];
            let cell_face = area_tints(grid, types, centre).fold(cell_face, |face, style| Some(tinted_over([&style.light.fill, &style.dark.fill], opacity, face.as_ref().unwrap_or(&under))));
            let mut style = Style::new()
                .set("shape", "partialRectangle")
                .set("html", 1)
                .set("connectable", 0)
                .set("strokeColor", "inherit")
                .set("overflow", "hidden")
                .set("fillColor", cell_face.as_ref().map_or_else(|| "none".to_string(), |face| theme_colour(&face[0], &face[1])))
                .set("top", 0)
                .set("left", u8::from(column > 0))
                .set("bottom", 0)
                .set("right", 0)
                .set("pointerEvents", 1);
            let mut divider = None;
            if pieced {
                let top_line = edge(1, top.at, centre[0]).filter(|_| row > 0);
                let left_line = edge(0, left.at, centre[1]).filter(|_| column > 0);
                // A cell has one stroke: a left side in another line than its top is a line of its own.
                divider = left_line.filter(|left| top_line.is_some_and(|top| top.line != left.line));
                style = style.set("top", u8::from(top_line.is_some())).set("left", u8::from(left_line.is_some() && divider.is_none()));
                if let Some(line) = top_line.or(left_line) {
                    style = style.number("strokeWidth", grid.stroke).with(dash_style(line.line, grid.stroke));
                }
            } else if column > 0 {
                style = style.number("strokeWidth", grid.stroke).with(dash_style(left.line, grid.stroke));
            }
            let bounds = [left.at, top.at, right.at - left.at, bottom.at - top.at];
            let title = grid.titles.iter().find(|title| near(title.x, bounds[0]) && near(title.y, bounds[1]));
            // The title of an area stands on the top-left cell of its block, the cell its corner lies in. The cells of a
            // row cover what runs out of the one before, so it lies over the table, to its right edge.
            let holds = |[x, y]: [f64; 2]| bounds[0] - SAME_PLACE < x && x < right.at - SAME_PLACE && bounds[1] - SAME_PLACE < y && y < bottom.at - SAME_PLACE;
            if let Some(area) = grid.areas.iter().find(|area| holds([area.x, area.y])) {
                let over = [bounds[0], bounds[1], grid.x + grid.width - bounds[0], bounds[3]];
                let style = Style::new().set("shape", "partialRectangle").set("html", 1).set("connectable", 0).set("fillColor", "none").set("strokeColor", "none").set("pointerEvents", 0);
                labels.extend(title_cells(area, "area", style, LAYER_ID, over, over, geometry, icons, grid_look));
            }
            let place = [left.at - grid.x, 0.0, bounds[2], bounds[3]];
            let id = match title {
                Some(title) => {
                    cells.extend(title_cells(title, if title.row { "row" } else { "column" }, style, &row_id, place, bounds, geometry, icons, grid_look));
                    format!("{GRID_ID}/title:{}", title.id)
                }
                None => {
                    let id = format!("{GRID_ID}/cell:{row},{column}");
                    cells.push(Cell::new(&id, "").mark(KIND_MARK, "grid-cell").style(style).attribute("vertex", 1).attribute("parent", &row_id).geometry(cell_geometry(place)));
                    id
                }
            };
            if let Some(line) = divider {
                let style = Style::new().set("shape", "line").set("direction", "south").set("strokeColor", &tone).number("strokeWidth", grid.stroke).with(dash_style(line.line, grid.stroke));
                cells.push(
                    Cell::new(&format!("{id}/divider:left"), "")
                        .mark(KIND_MARK, "divider")
                        .style(style.set("part", 1).set("connectable", 0))
                        .attribute("vertex", 1)
                        .attribute("parent", &id)
                        .bounds([-grid.stroke / 2.0, 0.0, grid.stroke, bounds[3]]),
                );
            }
        }
    }
    cells.extend(labels);
    cells
}

/// The face of the table in both themes, opaque over the page: the fill of the type grid, else the page.
fn table_face(grid_look: Option<&NodeTypeStyle>) -> [String; 2] {
    let page = [variable(PAGE, false).to_string(), variable(PAGE, true).to_string()];
    grid_look.map_or_else(|| page.clone(), |style| tinted_over([&style.light.fill, &style.dark.fill], 1.0, &page))
}

/// The face of the table under a point, as draw.io takes a colour: the face of the table, the tint of a typed row
/// over it and the tint of a typed column over that, as the faces of the rows and the cells lie; none for a point off
/// the table.
fn grid_face_at(grid: &GridGeometry, types: &NodeTypes, look: &FrameLook, [x, y]: [f64; 2]) -> Option<String> {
    let inside = |left: f64, top: f64, width: f64, height: f64| left <= x && x <= left + width && top <= y && y <= top + height;
    if !inside(grid.x, grid.y, grid.width, grid.height) {
        return None;
    }
    let typed = |tint: &&GridTint| !tint.area && types.contains_key(&tint.band_type) && inside(tint.x, tint.y, tint.width, tint.height);
    let row = grid.tints.iter().filter(typed).find(|tint| near(tint.width, grid.width));
    let column = grid.tints.iter().filter(typed).find(|tint| near(tint.height, grid.height));
    let opacity = look.fill_opacity(None);
    let face = row.into_iter().chain(column).filter_map(|tint| types.get(&tint.band_type)).chain(area_tints(grid, types, [x, y])).fold(table_face(look.grid(types)), |under, style| {
        tinted_over([&style.light.fill, &style.dark.fill], opacity, &under)
    });
    Some(theme_colour(&face[0], &face[1]))
}

/// The types of the typed areas over a point.
fn area_tints<'a>(grid: &'a GridGeometry, types: &'a NodeTypes, [x, y]: [f64; 2]) -> impl Iterator<Item = &'a NodeTypeStyle> + 'a {
    grid.tints
        .iter()
        .filter(move |tint| tint.area && tint.x <= x && x <= tint.x + tint.width && tint.y <= y && y <= tint.y + tint.height)
        .filter_map(|tint| types.get(&tint.band_type))
}

/// Two places of the geometry are one.
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < SAME_PLACE
}

/// The lines across the table in one direction, in their order, from its edge `start` to its edge `end`: the edges, and
/// every line between them once with its line.
fn boundaries(start: f64, end: f64, lines: impl Iterator<Item = (f64, LineStyle)>) -> Vec<Boundary> {
    let mut all = vec![Boundary { at: start, line: LineStyle::Solid }, Boundary { at: end, line: LineStyle::Solid }];
    for (at, line) in lines {
        if !all.iter().any(|boundary| near(boundary.at, at)) {
            all.push(Boundary { at, line });
        }
    }
    all.sort_by(|a, b| a.at.total_cmp(&b.at));
    all
}

/// The bands between neighbouring lines: each its first line and its last.
fn spans(boundaries: &[Boundary]) -> impl Iterator<Item = [Boundary; 2]> + '_ {
    boundaries.windows(2).map(|pair| [pair[0], pair[1]])
}

/// The geometry of a cell of a table: its place in its row, and the same box as the size draw.io gives it back when it
/// is collapsed, as the General Table writes it.
fn cell_geometry([x, y, width, height]: [f64; 4]) -> String {
    format!(
        r#"<mxGeometry x="{}" y="{}" width="{}" height="{}" as="geometry"><mxRectangle width="{}" height="{}" as="alternateBounds"/></mxGeometry>"#,
        number(x),
        number(y),
        number(width),
        number(height),
        number(width),
        number(height)
    )
}

/// A title cell and its parts: the cell with the title — the number before it as text —, its description under it,
/// at the places and in the colours of the picture; the type icon before the first line of a typed band without a
/// picture, and the picture of the band on its left. `band` — row, column or area; `place` — the cell in its row;
/// `bounds` — in the picture.
fn title_cells(
    title: &BandTitleGeometry,
    band: &str,
    style: Style,
    row_id: &str,
    place: [f64; 4],
    bounds: [f64; 4],
    geometry: &GeometryFile,
    icons: &IconFolder,
    grid_look: Option<&NodeTypeStyle>,
) -> Vec<Cell> {
    let types = &geometry.node_types;
    let block = &title.text;
    let kind = title.band_type.as_deref().filter(|kind| types.contains_key(*kind));
    let tone = match kind.and_then(|kind| types.get(kind)).or(grid_look) {
        Some(style) => themed_over([&style.light.stroke, &style.dark.stroke], PAGE),
        None => themed(TEXT_MUTED),
    };
    // The picture stands for the icon of the type.
    let marked = kind.filter(|_| title.picture.is_none());
    let indent = marked.map_or(0.0, |_| text::FRAME_TITLE_MARK_ADVANCE);
    let first_line = match &title.step {
        Some(step) => format!("{step}. {}", title.lines.first().map_or("", String::as_str)),
        None => title.lines.first().cloned().unwrap_or_default(),
    };
    let lines: Vec<String> = std::iter::once(first_line.clone()).chain(title.lines.iter().skip(1).cloned()).collect();
    // As the picture: a title over its description and without a picture is centred on its block; else it starts at
    // the left of its block.
    let centred = title.description.is_some() && title.picture.is_none();
    let baseline = block.y + block.size * (crate::sizes::TITLE_LINE_BOX / 2.0 + svg::BASELINE_DROP);
    let rise = |size: f64, step: f64| FIRST_BASELINE * size + (step - LINE_HEIGHT * size) / 2.0;
    let mut label = format!(
        r#"<div style="line-height:{}px"><b>{}{}</b></div>"#,
        number(title.line_step),
        if indent > 0.0 { format!(r#"<span style="padding-left:{}px"></span>"#, number(indent)) } else { String::new() },
        lines.iter().map(|line| html_text(line)).collect::<Vec<_>>().join("<br>")
    );
    if let Some(about) = &title.description {
        // From the last baseline of the title to the first of the description, as in the picture.
        let last = baseline + (lines.len() as f64 - 1.0) * title.line_step;
        let first = about.y + about.size * (crate::sizes::TITLE_LINE_BOX / 2.0 + svg::BASELINE_DROP);
        let step = if title.description_step > 0.0 { title.description_step } else { LINE_HEIGHT * about.size };
        let gap = first - last - (title.line_step - rise(block.size, title.line_step)) - rise(about.size, step);
        label.push_str(&format!(
            r#"<div style="font-size:{}px;line-height:{}px;margin-top:{}px;color:{};font-weight:normal">{}</div>"#,
            number(about.size),
            number(step),
            number(gap),
            themed(TEXT_MUTED),
            title.description_lines.iter().map(|line| html_text(line)).collect::<Vec<_>>().join("<br>")
        ));
    }
    let style = style
        .set("verticalAlign", "top")
        .set("align", if centred { "center" } else { "left" })
        .set("spacing", 0)
        .number("spacingTop", baseline - rise(block.size, title.line_step) - LABEL_DROP - bounds[1])
        .number("spacingLeft", block.x - bounds[0])
        .number("spacingRight", if centred { bounds[0] + bounds[2] - block.x - block.width } else { 0.0 })
        .with(font_style())
        .number("fontSize", block.size)
        .set("fontColor", &tone);
    let id = format!("{GRID_ID}/title:{}", title.id);
    let mut cell = Cell::new(&id, &label).hint(title.hint.as_ref());
    if let Some(href) = &title.href {
        cell = cell.mark(LINK, href);
    }
    cell = cell.mark(KIND_MARK, "title").mark(ID_MARK, &title.id).mark(BAND_MARK, band);
    if let Some(kind) = &title.band_type {
        cell = cell.mark(TYPE_MARK, kind);
    }
    let mut cells = vec![cell.style(style).attribute("vertex", 1).attribute("parent", row_id).geometry(cell_geometry(place))];
    let part = |name: &str, markup: &str, [x, y, width, height]: [f64; 4]| {
        image_part(&id, name, (ID_MARK, &title.id), markup, [x - bounds[0], y - bounds[1], width, height])
    };
    if let Some(kind) = marked {
        let size = text::FRAME_TITLE_MARK_SIZE;
        // The first line starts at the left of the block, or centred with the icon before it.
        let left = match centred {
            true => block.x + block.width / 2.0 - (text::text_width(&first_line, block.size) + indent) / 2.0,
            false => block.x,
        };
        let top = baseline - text::FRAME_TITLE_CENTRE_EM * block.size - size / 2.0;
        cells.push(part("icon", &type_icon(kind, types, size), [left, top, size, size]));
    }
    if let Some(picture) = &title.picture
        && let Ok(file) = icons.picture(&picture.name)
    {
        let inset = text::NODE_PICTURE_INSET;
        let side = picture.size - 2.0 * inset;
        cells.push(part("picture", &picture_markup(&file, types, &[]), [picture.x + inset, picture.y + inset, side, side]));
    }
    cells
}

// The legend of the block: one group at the legend's place holding its title, a swatch, a sample line and a label
// per type, and a plate and a meaning per tag — moved, copied or deleted as one, and opened to edit a part. Every
// part is marked with its kind, and with the type or the tag it stands for.

/// The id of the group of the legend; its parts take it with a slash before their own names.
const LEGEND_ID: &str = "legend";

/// A part of the legend before it is placed in the group: the cell, its box in the picture and, for a sample line,
/// its two ends.
struct Part {
    cell: Cell,
    bounds: [f64; 4],
    ends: Option<[[f64; 2]; 2]>,
}

/// The cells of the legend: the group first, sized to hold every part, then its parts, their places relative to it.
fn legend_cells(legend: &LegendGeometry, geometry: &GeometryFile, icons: &IconFolder) -> Vec<Cell> {
    let types = &geometry.node_types;
    // A sequence draws a band as a line, and so does its sample.
    let bands = geometry.trunks.is_empty();
    let id = |name: &str| format!("{LEGEND_ID}/{name}");
    let mut title = text_part(&id("title"), &legend.title, [legend.x, legend.title_y], text::LEGEND_TITLE_FONT, &themed(TEXT));
    title.cell = title.cell.mark(KIND_MARK, "legend-title");
    let mut parts = vec![title];
    for item in &legend.items {
        let swatch_top = item.baseline - text::LEGEND_SWATCH_RISE;
        if item.swatch {
            let fill = types.get(&item.node_type).map(|look| {
                [themed_over([&look.light.fill, &look.dark.fill], PAGE), themed_over([&look.light.stroke, &look.dark.stroke], PAGE)]
            });
            let [fill, stroke] = fill.unwrap_or_else(|| [themed(PAGE), themed(TEXT_MUTED)]);
            let style = Style::new()
                .set("rounded", 1)
                .set("absoluteArcSize", 1)
                .number("arcSize", 2.0 * svg::LEGEND_SWATCH_CORNER)
                .set("fillColor", fill)
                .set("strokeColor", stroke)
                .number("strokeWidth", svg::LEGEND_SWATCH_BORDER)
                .with(dash_style(types.get(&item.node_type).and_then(|look| look.look.line).unwrap_or_default(), svg::LEGEND_SWATCH_BORDER));
            let bounds = [item.x, swatch_top, text::LEGEND_SWATCH_WIDTH, text::LEGEND_SWATCH_HEIGHT];
            let cell = Cell::new(&id(&format!("{}/swatch", item.node_type)), "").mark(KIND_MARK, "legend-swatch").mark(TYPE_MARK, &item.node_type);
            parts.push(Part { cell: cell.style(style).attribute("vertex", 1), bounds, ends: None });
        }
        let mut text_x = item.x + if item.swatch { text::LEGEND_SWATCH_WIDTH + text::LEGEND_SWATCH_GAP } else { 0.0 };
        let typed = types.get(&item.node_type).and_then(|style| Some((LineLook::of(&item.node_type, style)?, style)));
        if let (Some(length), Some((look, type_style))) = (item.line, typed) {
            let y = swatch_top + text::LEGEND_SWATCH_HEIGHT / 2.0;
            let ends = [[text_x, y], [text_x + length, y]];
            let line = type_style.look.line.unwrap_or_default();
            let style = match look.band.as_ref().filter(|_| bands) {
                Some(_) => band_style(&crate::drawing::lines::legend_band(&look), type_style).with(dash_style(line, BAND_OUTLINE)),
                None => line_style(look.width, look.start.as_ref(), look.end.as_ref(), type_colour(type_style)).with(dash_style(line, look.width)),
            };
            let cell = Cell::new(&id(&format!("{}/line", item.node_type)), "").mark(KIND_MARK, "legend-line").mark(TYPE_MARK, &item.node_type);
            let cell = cell.style(style).attribute("edge", 1);
            parts.push(Part { cell, bounds: [ends[0][0], swatch_top, length, text::LEGEND_SWATCH_HEIGHT], ends: Some(ends) });
            text_x += length + text::LEGEND_SWATCH_GAP;
        }
        // A look that shares its label with the next one shows its mark alone: the label follows the last.
        if !item.label.is_empty() {
            let mut label = text_part(&id(&item.node_type), &item.label, [text_x, item.baseline], text::LEGEND_ITEM_FONT, &themed(TEXT_MUTED));
            label.cell = label.cell.mark(KIND_MARK, "legend-item").mark(TYPE_MARK, &item.node_type);
            parts.push(label);
        }
    }
    for item in &legend.tags {
        let tag_id = id(&format!("tag:{}", item.plate.tag));
        for (index, (cell, bounds)) in plate_cells(&item.plate, &tag_id, geometry, icons, Style::new()).into_iter().enumerate() {
            // The plate, then its picture.
            let cell = match index {
                0 => cell.mark(KIND_MARK, "legend-tag"),
                _ => cell.mark(KIND_MARK, "picture"),
            };
            let cell = cell.mark(TAG_MARK, &item.plate.tag);
            parts.push(Part { cell: cell.attribute("vertex", 1), bounds, ends: None });
        }
        if !item.description.is_empty() {
            let mut meaning = text_part(&format!("{tag_id}/meaning"), &item.description, [item.x, item.baseline], text::LEGEND_ITEM_FONT, &themed(TEXT_MUTED));
            meaning.cell = meaning.cell.mark(KIND_MARK, "legend-meaning").mark(TAG_MARK, &item.plate.tag);
            parts.push(meaning);
        }
    }
    let left = parts.iter().map(|part| part.bounds[0]).fold(f64::INFINITY, f64::min);
    let top = parts.iter().map(|part| part.bounds[1]).fold(f64::INFINITY, f64::min);
    let right = parts.iter().map(|part| part.bounds[0] + part.bounds[2]).fold(f64::NEG_INFINITY, f64::max);
    let bottom = parts.iter().map(|part| part.bounds[1] + part.bounds[3]).fold(f64::NEG_INFINITY, f64::max);
    let group = Cell::new(LEGEND_ID, "")
        .mark(KIND_MARK, "legend")
        .style(Style::named("group").set("connectable", 0))
        .attribute("vertex", 1)
        .attribute("parent", LAYER_ID)
        .bounds([left, top, right - left, bottom - top]);
    let mut cells = vec![group];
    for part in parts {
        let cell = part.cell.attribute("parent", LEGEND_ID);
        cells.push(match part.ends {
            // A sample line touches no shape: its ends are its source and target points, relative to the group.
            Some(ends) => cell.geometry(edge_geometry(&ends.map(|[x, y]| [x - left, y - top]), None, [false, false])),
            None => {
                let [x, y, width, height] = part.bounds;
                cell.bounds([x - left, y - top, width, height])
            }
        });
    }
    cells
}

/// A text of the legend: one line of `text` whose first baseline stands at `place`, bold at `size` in `colour`, as
/// wide as the picture measures it; draw.io does not wrap it.
fn text_part(id: &str, text: &str, [x, baseline]: [f64; 2], size: f64, colour: &str) -> Part {
    let style = Style::named("text")
        .set("html", 1)
        .set("whiteSpace", "nowrap")
        .set("align", "left")
        .set("verticalAlign", "top")
        .set("spacing", 0)
        .number("spacingTop", -LABEL_DROP)
        .set("fillColor", "none")
        .set("strokeColor", "none")
        .with(font_style())
        .number("fontSize", size)
        .set("fontStyle", BOLD)
        .set("fontColor", colour);
    let bounds = [x, baseline - FIRST_BASELINE * size, text::text_width(text, size).ceil(), LINE_HEIGHT * size];
    Part { cell: Cell::new(id, &html_text(text)).style(style).attribute("vertex", 1), bounds, ends: None }
}

// The cells of a sequence: each participant a group of its box, its lifeline and its activation bars; each step a
// connector attached to the bar or the lifeline it leaves and enters, at the height the picture draws it; each block
// of steps a plain frame behind them.

/// The ids of the cells of a sequence beyond the nodes and the steps: the group of a participant, a frame, and the
/// parts of a participant after the id of its box.
const PARTICIPANT_PREFIX: &str = "participant:";
const TRUNK_PART: &str = "/trunk";
const BAR_PART: &str = "/bar:";
/// The mark of a step: the innermost block of steps it lies in.
const BLOCK_MARK: &str = "genetic_block";
/// The rule of the style sheet of the fill of a frame without a type; `REGION_STROKE` is its border and title.
const REGION_RULE: &str = ".c-region";
/// A step ends on a bar when its end lies this close to the box of the bar, pixels: edges after rounding.
const ON_BAR: f64 = 0.01;
/// draw.io's head of a step: a filled triangle as long as its size and the width of its line, and as wide.
const STEP_HEAD: &str = "block";
/// The room draw.io keeps above a label set at the top of its box besides `spacingTop`, pixels; measured against
/// draw.io 29.
const LABEL_TOP_ROOM: f64 = 5.0;

/// The cells of a sequence in the order of the layers of its picture: the frames, outer first; the participants with
/// their lifelines and bars; the steps over them. None for a picture that is no sequence.
fn sequence_cells(geometry: &GeometryFile, icons: &IconFolder, settings: &Settings) -> Option<String> {
    if geometry.trunks.is_empty() {
        return None;
    }
    let look = &settings.sequence;
    let end = |id: &str, point: [f64; 2]| end_at(geometry, look, id, point);
    let ports = ports_at(&geometry.edges, &end);
    let mut frames: Vec<&FrameGeometry> = geometry.frames.iter().filter(|frame| !frame.cell).collect();
    // The depth of a frame is the height of its nesting: the outer frame, deeper, comes first.
    frames.sort_by_key(|frame| std::cmp::Reverse(frame.depth));
    let mut cells: String = frames.into_iter().flat_map(|frame| step_frame_cells(frame, geometry, settings)).map(|cell| cell.text()).collect();
    for node in &geometry.nodes {
        for cell in participant(node, geometry, icons, settings, &ports) {
            cells.push_str(&cell.text());
        }
    }
    cells.push_str(&steps(geometry, settings, &end));
    Some(cells)
}

/// The cell a step ends at: the bar of the node under its end — the one nested deepest —, else the lifeline of the
/// node; with the box of that cell.
fn end_at(geometry: &GeometryFile, look: &SequenceSettings, id: &str, [x, y]: [f64; 2]) -> Option<(String, [f64; 4])> {
    let under = |bar: &&BarGeometry| {
        bar.x - ON_BAR <= x && x <= bar.x + bar.width + ON_BAR && bar.y - ON_BAR <= y && y <= bar.y + bar.height + ON_BAR
    };
    let bar = bars_of(geometry, id).filter(|(_, bar)| under(bar)).max_by_key(|(_, bar)| bar.depth);
    if let Some((number, bar)) = bar {
        return Some((bar_id(id, number), [bar.x, bar.y, bar.width, bar.height]));
    }
    let trunk = geometry.trunks.iter().find(|trunk| trunk.node == id)?;
    Some((format!("{NODE_PREFIX}{id}{TRUNK_PART}"), trunk_bounds(trunk, look)))
}

/// The bars of a node, each with its number among them, from 1, in the order of the geometry.
fn bars_of<'a>(geometry: &'a GeometryFile, id: &'a str) -> impl Iterator<Item = (usize, &'a BarGeometry)> + 'a {
    geometry.activations.iter().filter(move |bar| bar.node == id).enumerate().map(|(index, bar)| (index + 1, bar))
}

fn bar_id(node: &str, number: usize) -> String {
    format!("{NODE_PREFIX}{node}{BAR_PART}{number}")
}

/// The box of a lifeline: its line down the middle, as wide as a bar, so draw.io offers it to the pointer as a bar.
fn trunk_bounds(trunk: &TrunkGeometry, look: &SequenceSettings) -> [f64; 4] {
    let width = look.activation_width_pixels;
    [trunk.from[0] - width / 2.0, trunk.from[1], width, trunk.to[1] - trunk.from[1]]
}

/// The points draw.io offers to connect to: the ports of the connectors, as shares of the box.
fn points_style(ports: &[[f64; 2]]) -> Style {
    match ports.is_empty() {
        true => Style::new(),
        false => {
            let points: Vec<String> = ports.iter().map(|[x, y]| format!("[{x},{y},0]")).collect();
            Style::new().set("points", format!("[{}]", points.join(",")))
        }
    }
}

/// The line colour of the type of a node in both themes, on the page; the muted text for a type the picture does not
/// define.
fn tone(geometry: &GeometryFile, node_type: &str) -> String {
    geometry
        .node_types
        .get(node_type)
        .map_or_else(|| themed(TEXT_MUTED), |look| themed_over([&look.light.stroke, &look.dark.stroke], PAGE))
}

/// The fill and the border of a shape in the colours of its node type, over the mask the picture lays under it;
/// the mask alone for a type the picture does not define.
fn face(geometry: &GeometryFile, node_type: &str) -> (String, String) {
    match geometry.node_types.get(node_type) {
        Some(look) => (themed_over([&look.light.fill, &look.dark.fill], MASK), themed_over([&look.light.stroke, &look.dark.stroke], MASK)),
        None => (themed_over([variable(MASK, false), variable(MASK, true)], PAGE), "none".to_string()),
    }
}

/// A participant: a group of its lifeline, its bars and its box — the box over the line, as the picture draws them —,
/// so they move together. Their boxes are relative to the group; the parts of the box — its icons, its tags — are
/// inside the box.
fn participant(node: &NodeGeometry, geometry: &GeometryFile, icons: &IconFolder, settings: &Settings, ports: &HashMap<String, Vec<[f64; 2]>>) -> Vec<Cell> {
    let look = &settings.sequence;
    let trunk = geometry.trunks.iter().find(|trunk| trunk.node == node.id);
    let bars: Vec<(usize, &BarGeometry)> = bars_of(geometry, &node.id).collect();
    let mut boxes = vec![[node.x, node.y, node.width, node.height]];
    boxes.extend(trunk.map(|trunk| trunk_bounds(trunk, look)));
    boxes.extend(bars.iter().map(|(_, bar)| [bar.x, bar.y, bar.width, bar.height]));
    let left = boxes.iter().map(|[x, ..]| *x).fold(f64::INFINITY, f64::min);
    let top = boxes.iter().map(|[_, y, ..]| *y).fold(f64::INFINITY, f64::min);
    let right = boxes.iter().map(|[x, _, width, _]| x + width).fold(f64::NEG_INFINITY, f64::max);
    let bottom = boxes.iter().map(|[_, y, _, height]| y + height).fold(f64::NEG_INFINITY, f64::max);
    let group_id = format!("{PARTICIPANT_PREFIX}{}", node.id);
    let inside = |[x, y, width, height]: [f64; 4]| [x - left, y - top, width, height];
    let ports_of = |id: &str| ports.get(id).map_or(&[][..], Vec::as_slice);
    // draw.io's group: no face, no border; a click inside it takes what it holds.
    let group = Cell::new(&group_id, "")
        .mark(KIND_MARK, "participant")
        .mark(ID_MARK, &node.id)
        .style(Style::new().set("fillColor", "none").set("strokeColor", "none").set("pointerEvents", 0))
        .attribute("vertex", 1)
        .attribute("connectable", 0)
        .attribute("parent", LAYER_ID)
        .bounds([left, top, right - left, bottom - top]);
    let mut cells = vec![group];
    if let Some(trunk) = trunk {
        let id = format!("{NODE_PREFIX}{}{TRUNK_PART}", node.id);
        // Solid and faint, as in the picture.
        let (line, opacity) = (LineStyle::Solid, look.trunk_opacity);
        let style = Style::new()
            .set("shape", "line")
            .set("direction", "south")
            .set("html", 1)
            .set("strokeColor", tone(geometry, &node.node_type))
            .number("strokeWidth", look.trunk_width_pixels)
            .number("strokeOpacity", opacity * PERCENT)
            .with(dash_style(line, look.trunk_width_pixels))
            .with(points_style(ports_of(&id)));
        cells.push(participant_part(&id, "lifeline", node, &group_id).style(style).bounds(inside(trunk_bounds(trunk, look))));
    }
    // The bars over the line, a nested one over the bar it is nested on.
    for (number, bar) in bars {
        let id = bar_id(&node.id, number);
        let (fill, stroke) = face(geometry, &node.node_type);
        let style = Style::new()
            .set("rounded", 1)
            .set("absoluteArcSize", 1)
            .number("arcSize", 2.0 * svg::BAR_CORNER_RADIUS)
            .set("html", 1)
            .set("fillColor", fill)
            .set("strokeColor", stroke)
            .number("strokeWidth", svg::BAR_BORDER_WIDTH)
            .with(points_style(ports_of(&id)));
        cells.push(participant_part(&id, "activation", node, &group_id).style(style).bounds(inside([bar.x, bar.y, bar.width, bar.height])));
    }
    let mut own = node_cells(node, geometry, icons, &[], &settings.render);
    own[0] = own[0].clone().attribute("parent", &group_id).bounds(inside([node.x, node.y, node.width, node.height]));
    cells.extend(own);
    cells
}

/// A part of a participant: a cell of the group with the id of its node.
fn participant_part(id: &str, kind: &str, node: &NodeGeometry, group: &str) -> Cell {
    Cell::new(id, "").mark(KIND_MARK, kind).mark(ID_MARK, &node.id).attribute("vertex", 1).attribute("parent", group)
}

/// The steps: connectors in the look of the steps of the model — or of their types —, each line after the lines it
/// passes under, the line it passes under cut.
fn steps(geometry: &GeometryFile, settings: &Settings, end: &EndAt) -> String {
    let edges = &geometry.edges;
    let keys = crate::picture::pair_keys(edges.iter().map(|edge| (edge.from.as_str(), edge.to.as_str())));
    let (order, cut) = line_order(edges, &vec![false; edges.len()]);
    let ground = |edge: &EdgeGeometry| block_ground(edge, geometry, settings);
    order
        .into_iter()
        .filter_map(|index| step(&edges[index], &keys[index], geometry, &settings.sequence, end, cut[index], &ground))
        .map(|cell| cell.text())
        .collect()
}

/// The colour under the label of a step in both themes, as the picture's plate takes it: the faces of the blocks of
/// steps it lies in laid over the page, outer first — each the fill of its type at the share the model gives it, or
/// the neutral region; none for a step in no block.
fn block_ground(edge: &EdgeGeometry, geometry: &GeometryFile, settings: &Settings) -> Option<String> {
    let mut blocks: Vec<&FrameGeometry> = geometry.frames.iter().filter(|frame| frame.steps.contains(&edge.id)).collect();
    if blocks.is_empty() {
        return None;
    }
    blocks.sort_by_key(|frame| std::cmp::Reverse(frame.depth));
    let mut under = [variable(PAGE, false).to_string(), variable(PAGE, true).to_string()];
    for block in blocks {
        under = match frame_fill(block, geometry, settings) {
            (fill, Some(share)) => tinted_over([&fill[0], &fill[1]], share, &under),
            (fill, None) => fill,
        };
    }
    Some(theme_colour(&under[0], &under[1]))
}

/// The fill of a frame of a sequence in both themes, opaque over the page, and the share of opacity it is drawn at:
/// the fill of its type at the share the model gives it, or the neutral region, whole.
fn frame_fill(frame: &FrameGeometry, geometry: &GeometryFile, settings: &Settings) -> ([String; 2], Option<f64>) {
    match frame.frame_type.as_deref().and_then(|kind| Some((kind, geometry.node_types.get(kind)?))) {
        Some((name, style)) => {
            let share = settings.sequence.frame_fill_opacity.get(name).copied().unwrap_or(settings.render.container_fill_opacity);
            (pair_over([&style.light.fill, &style.dark.fill], PAGE), Some(share))
        }
        None => {
            let region = crate::drawing::styles::declared(false, REGION_RULE, "fill").unwrap_or_default();
            (pair_over([&region, &region], PAGE), None)
        }
    }
}

/// A step: the connector of a relation with the width, the colour, the head and the dash the picture gives a step —
/// a typed step keeps its type's colour and heads, and its width when the type names one —, marked with the
/// innermost block it lies in.
fn step(edge: &EdgeGeometry, key: &str, geometry: &GeometryFile, look: &SequenceSettings, end: &EndAt, cut: bool, ground: Ground) -> Option<Cell> {
    let type_style = edge.kind.as_ref().and_then(|kind| geometry.node_types.get(kind));
    // A sequence draws a band as a line.
    let typed = crate::drawing::lines::line_look(edge, &geometry.node_types).map(|mut typed| {
        if type_style.is_none_or(|style| style.look.width.is_none()) {
            typed.width = look.step_width_pixels;
        }
        typed.band = None;
        typed
    });
    let mut over = Style::new();
    if typed.is_none() {
        let [length, _] = crate::looks::arrow_head(look);
        over = over
            .set("strokeColor", step_colour(geometry, look, &edge.from))
            .number("strokeWidth", look.step_width_pixels)
            .set("endArrow", STEP_HEAD)
            .set("endFill", 1)
            .number("endSize", length - look.step_width_pixels);
    }
    if edge.line == LineStyle::Dashed {
        let [dash, gap] = look.step_dash_pixels;
        over = over.set("dashPattern", format!("{} {}", number(dash), number(gap)));
    }
    let cell = connector_at(edge, key, end, typed.as_ref().zip(type_style), cut, over, ground)?;
    let block = geometry.frames.iter().filter(|frame| frame.steps.contains(&edge.id)).min_by_key(|frame| frame.depth);
    Some(match block {
        Some(block) => cell.mark(BLOCK_MARK, &block.id),
        None => cell,
    })
}

/// The colour of a step without a type, by the model: the colour of every relation, the line colour of the type of
/// the node it leaves, or the colour of the text.
fn step_colour(geometry: &GeometryFile, look: &SequenceSettings, from: &str) -> String {
    match look.step_color {
        StepColor::Neutral => themed(ARROW),
        StepColor::Source => tone(geometry, geometry.nodes.iter().find(|node| node.id == from).map_or("", |node| node.node_type.as_str())),
        StepColor::Text => themed(TEXT),
    }
}

/// A frame of a sequence — a block of steps, or a frame around nodes — as a plain rounded rectangle behind them: the
/// fill of its type at the share the model gives it, the border at the width and the opacity of the frames of a
/// sequence, its title at its place in the colour of the border, the type icon before a typed title. A frame without a
/// type is the neutral region.
fn step_frame_cells(frame: &FrameGeometry, geometry: &GeometryFile, settings: &Settings) -> Vec<Cell> {
    let look = &settings.sequence;
    let kind = frame.frame_type.as_deref().and_then(|kind| Some((kind, geometry.node_types.get(kind)?)));
    let (face, share) = frame_fill(frame, geometry, settings);
    let mut fill = Style::new().set("fillColor", theme_colour(&face[0], &face[1]));
    if let Some(share) = share {
        fill = fill.number("fillOpacity", share * PERCENT);
    }
    let stroke = kind.map_or_else(|| themed(REGION_STROKE), |(_, style)| themed_over([&style.light.stroke, &style.dark.stroke], PAGE));
    let title = &frame.title;
    // A typed title starts after the icon of its type.
    let shift = if kind.is_some() { text::FRAME_TITLE_MARK_ADVANCE } else { 0.0 };
    let baseline = title.y + text::FRAME_TITLE_BASELINE;
    let style = Style::new()
        .set("rounded", 1)
        .set("absoluteArcSize", 1)
        .number("arcSize", 2.0 * svg::FRAME_CORNER_RADIUS)
        .set("html", 1)
        .set("whiteSpace", "nowrap")
        .set("align", "left")
        .set("verticalAlign", "top")
        .set("spacing", 0)
        .number("spacingLeft", title.x + text::FRAME_TITLE_INSET + shift - frame.x)
        .number("spacingTop", baseline - FIRST_BASELINE * title.size - LABEL_TOP_ROOM - frame.y)
        .with(fill)
        .set("strokeColor", stroke.clone())
        .number("strokeWidth", look.frame_width_pixels)
        .number("strokeOpacity", look.frame_opacity * PERCENT)
        .with(dash_style(frame.line, look.frame_width_pixels))
        .with(font_style())
        .number("fontSize", title.size)
        .set("fontStyle", 1)
        .set("fontColor", stroke);
    let id = format!("{FRAME_PREFIX}{}", frame.id);
    let mut cell = Cell::new(&id, &html_text(&frame.label)).hint(frame.hint.as_ref());
    if let Some(href) = &frame.href {
        cell = cell.mark(LINK, href);
    }
    cell = cell.mark(KIND_MARK, "frame").mark(ID_MARK, &frame.id);
    if let Some(kind) = &frame.frame_type {
        cell = cell.mark("genetic_type", kind);
    }
    let mut cells = vec![cell.style(style).attribute("vertex", 1).attribute("parent", LAYER_ID).bounds([frame.x, frame.y, frame.width, frame.height])];
    cells.extend(kind.map(|(kind, _)| title_icon(frame, &id, kind, &geometry.node_types)));
    cells
}

// The cells of a Gantt chart: the bands of the groups as frames with their labels, the periods of the scale as
// the lines between them with their labels in the header, the today line, the dependencies as connectors, and the
// works and milestones as bars and rhombuses with their labels at their places and their progress inside them.

/// The ids of the cells of a Gantt chart beyond its items: a band outside every group, a period, the today line,
/// the done part of a bar after the id of its bar.
const BAND_PREFIX: &str = "band:";
const PERIOD_PREFIX: &str = "period:";
const TODAY_ID: &str = "today";
const PROGRESS_PART: &str = "/progress";
/// The id of the picture of a band or a bar after the id of its cell.
const PICTURE_PART: &str = "/picture";
/// The variables of the style sheet of a Gantt chart: the tints of the bands — the number of the tint follows —, the
/// lines of the periods and the today line.
const BAND_TINT: &str = "--band-";
const GRID_MINOR: &str = "--grid-minor";
const GRID_MAJOR: &str = "--grid-major";
const TODAY: &str = "--today";
/// The rules of the style sheet of a Gantt chart that give the dash of the today line and the share of the fill of
/// the done part of a bar.
const TODAY_RULE: &str = ".g-today";
const PROGRESS_RULE: &str = ".g-progress";

/// The cells of a Gantt chart in the order of the layers of its picture: the bands, the periods, the today line,
/// the dependencies, the bars and over them the milestones, each shape with its picture after it. None for a picture
/// that is no Gantt chart.
fn gantt_cells(geometry: &GeometryFile, icons: &IconFolder) -> Option<String> {
    let gantt = geometry.gantt.as_ref()?;
    let bottom = gantt.bands.iter().map(|band| band.y + band.height).fold(gantt.header_y + gantt.header_height, f64::max);
    let mut cells = String::new();
    for (index, band) in gantt.bands.iter().enumerate() {
        let cell = band_cell(band, index, gantt);
        let picture = band.picture.as_ref().and_then(|picture| band_picture(picture, band, &cell_id(band, index), &geometry.node_types, icons));
        cells.extend(std::iter::once(cell).chain(picture).map(|cell| cell.text()));
    }
    let last = gantt.periods.len().saturating_sub(1);
    for (index, period) in gantt.periods.iter().enumerate() {
        cells.push_str(&period_cell(period, index, index == last, gantt, bottom).text());
    }
    if let Some(today) = &gantt.today {
        cells.push_str(&today_cell(today.x, [today.top, today.bottom], gantt).text());
    }
    let shapes: HashMap<&str, &NodeGeometry> = geometry.nodes.iter().map(|node| (node.id.as_str(), node)).collect();
    cells.push_str(&connectors(&geometry.edges, &shapes, &geometry.node_types, &on_page));
    let ports = ports(&geometry.edges, &shapes);
    // The milestones over the bars, as the picture draws them.
    let mut order: Vec<usize> = (0..geometry.nodes.len()).collect();
    order.sort_by_key(|&index| gantt.items[index].shape == GanttShape::Diamond);
    for index in order {
        let node = &geometry.nodes[index];
        let points = ports.get(node.id.as_str()).map_or(&[][..], Vec::as_slice);
        for cell in item_cells(node, &gantt.items[index], gantt, geometry, icons, points) {
            cells.push_str(&cell.text());
        }
    }
    Some(cells)
}

/// A variable of the style sheet of a Gantt chart in both themes, over the page.
fn gantt_colour(name: &str) -> String {
    let value = |dark: bool| crate::drawing::styles::gantt_variables(dark).get(name).cloned().unwrap_or_default();
    theme_colour(&opaque(&value(false), variable(PAGE, false)), &opaque(&value(true), variable(PAGE, true)))
}

/// The top of a label of draw.io set at `top` of its box, `baseline` the baseline of its first line in the picture.
/// `step` — the height of a line of the label: draw.io sets the first baseline half the room the line has over its
/// own height lower.
fn spacing_top(baseline: f64, size: f64, step: f64, top: f64) -> f64 {
    baseline - (step - LINE_HEIGHT * size) / 2.0 - FIRST_BASELINE * size - LABEL_TOP_ROOM - top
}

/// The baseline of the first line of a label of a Gantt chart, its lines centred in its box from top to bottom.
fn first_baseline(label: &crate::picture::TextBoxGeometry, lines: usize, step: f64) -> f64 {
    label.y + (label.height - (lines as f64 - 1.0) * step) / 2.0 + label.size * svg::BASELINE_DROP
}

/// The lines of a label as draw.io shows them: as the picture breaks them.
fn lines_label(lines: &[String], step: f64) -> String {
    let lines = lines.iter().map(|line| html_text(line)).collect::<Vec<_>>().join("<br>");
    format!(r#"<div style="line-height:{}px">{lines}</div>"#, number(step))
}

/// The band of a group across the chart — or of the works outside every group —: a frame in its tint, no border,
/// with the label of the group, bold, and its description at their places. The band of an outer group is its narrow
/// column, its label turned to run upwards.
fn band_cell(band: &BandGeometry, index: usize, gantt: &GanttGeometry) -> Cell {
    let id = cell_id(band, index);
    let mut style = Style::new()
        .set("html", 1)
        .set("whiteSpace", "nowrap")
        .set("fillColor", gantt_colour(&format!("{BAND_TINT}{}", band.tint)))
        .set("strokeColor", "none")
        .with(font_style())
        .set("fontColor", themed(TEXT))
        .set("spacing", 0);
    let mut value = String::new();
    if let Some(label) = &band.label {
        style = style.number("fontSize", label.size);
        let step = gantt.group_line_step;
        value = format!("<b>{}</b>", lines_label(&band.lines, step));
        let top = spacing_top(first_baseline(label, band.lines.len(), step), label.size, step, band.y);
        style = match band.turned {
            true => style.set("horizontal", 0).set("align", "center").set("verticalAlign", "middle"),
            false => style.set("align", "left").set("verticalAlign", "top").number("spacingLeft", label.x - band.x).number("spacingTop", top),
        };
        // The description follows the lines of the label, from where the picture starts it.
        if let Some(description) = band.description.as_ref().filter(|_| !band.turned) {
            let after = band.y + top + band.lines.len() as f64 * step;
            let start = spacing_top(first_baseline(description, band.description_lines.len(), gantt.line_step), description.size, gantt.line_step, after);
            value.push_str(&format!(
                r#"<div style="font-size:{}px;color:{};margin-top:{}px">{}</div>"#,
                number(description.size),
                themed(TEXT_MUTED),
                number(start),
                lines_label(&band.description_lines, gantt.line_step)
            ));
        }
    }
    let mut cell = Cell::new(&id, &value).hint(band.hint.as_ref());
    if let Some(href) = &band.href {
        cell = cell.mark(LINK, href);
    }
    cell = cell.mark(KIND_MARK, "frame");
    if let Some(container) = &band.container {
        cell = cell.mark(ID_MARK, container);
    }
    cell.style(style).attribute("vertex", 1).attribute("parent", LAYER_ID).bounds([band.x, band.y, band.width, band.height])
}

/// The id of the cell of the band `index`: the frame of its group, or a band outside every group.
fn cell_id(band: &BandGeometry, index: usize) -> String {
    match &band.container {
        Some(container) => format!("{FRAME_PREFIX}{container}"),
        None => format!("{BAND_PREFIX}{}", index + 1),
    }
}

/// The square of a picture inside its `inset`, relative to the box `[left, top]` it belongs to: the picture as the
/// chart draws it, fitted and centred.
fn picture_square(picture: &PictureGeometry, inset: f64, [left, top]: [f64; 2]) -> [f64; 4] {
    let side = picture.size - 2.0 * inset;
    [picture.x + inset - left, picture.y + inset - top, side, side]
}

/// The picture left of the label of a band, as in a node: a part of the band's cell, an image the band carries when
/// it is dragged. None when no picture folder has its file.
fn band_picture(picture: &PictureGeometry, band: &BandGeometry, id: &str, types: &NodeTypes, icons: &IconFolder) -> Option<Cell> {
    let markup = picture_markup(&icons.picture(&picture.name).ok()?, types, &[]);
    let style = image_style(&markup).set("part", 1).set("connectable", 0);
    let mut cell = Cell::new(&format!("{id}{PICTURE_PART}"), "").mark(KIND_MARK, "picture");
    if let Some(container) = &band.container {
        cell = cell.mark(ID_MARK, container);
    }
    Some(cell.style(style).attribute("vertex", 1).attribute("parent", id).bounds(picture_square(picture, text::NODE_PICTURE_INSET, [band.x, band.y])))
}

/// A period of the scale: the line at its left edge from the top of the header to the foot of the chart — darker
/// where a period of the next order starts —, the last period its right edge too, and its label in the middle of the
/// header. A click inside it falls through to what lies under it.
fn period_cell(period: &PeriodGeometry, index: usize, last: bool, gantt: &GanttGeometry, bottom: f64) -> Cell {
    let top = gantt.header_y;
    let baseline = top + gantt.header_height / 2.0 + gantt.font * svg::BASELINE_DROP;
    let style = Style::new()
        .set("shape", "partialRectangle")
        .set("top", 0)
        .set("bottom", 0)
        .set("left", 1)
        .set("right", u8::from(last))
        .set("html", 1)
        .set("whiteSpace", "nowrap")
        .set("fillColor", "none")
        .set("strokeColor", gantt_colour(if period.major { GRID_MAJOR } else { GRID_MINOR }))
        .number("strokeWidth", svg::BAR_LINE)
        .set("pointerEvents", 0)
        .set("align", "center")
        .set("verticalAlign", "top")
        .set("spacing", 0)
        .number("spacingTop", spacing_top(baseline, gantt.font, LINE_HEIGHT * gantt.font, top))
        .with(font_style())
        .number("fontSize", gantt.font)
        .set("fontColor", themed(TEXT_MUTED));
    Cell::new(&format!("{PERIOD_PREFIX}{}", index + 1), &html_text(&period.label))
        .mark(KIND_MARK, "period")
        .style(style)
        .attribute("vertex", 1)
        .attribute("parent", LAYER_ID)
        .bounds([period.x, top, period.width, bottom - top])
}

/// The today line at its day, dashed as the picture dashes it, in a box as wide as its marks; its marks and its move
/// to the reader's day are left out.
fn today_cell(x: f64, [top, bottom]: [f64; 2], gantt: &GanttGeometry) -> Cell {
    let width = gantt.today_mark;
    let dash = crate::drawing::styles::declared(true, TODAY_RULE, "stroke-dasharray").unwrap_or_default().replace(',', " ").split_whitespace().collect::<Vec<_>>().join(" ");
    let mut style = Style::new()
        .set("shape", "line")
        .set("direction", "south")
        .set("html", 1)
        .set("strokeColor", gantt_colour(TODAY))
        .number("strokeWidth", gantt.today_width);
    if !dash.is_empty() {
        style = style.set("dashed", 1).set("dashPattern", dash).set("fixDash", 1);
    }
    Cell::new(TODAY_ID, "")
        .mark(KIND_MARK, "today")
        .style(style)
        .attribute("vertex", 1)
        .attribute("parent", LAYER_ID)
        .bounds([x - width / 2.0, top, width, bottom - top])
}

/// A work as a bar, a milestone as a rhombus, in the colours of its status and the line of the picture, its label at
/// its place — inside the bar, or beside, under or over the shape, as draw.io places a label outside its cell —,
/// the done part of a bar as a part of it in the line colour of its status, and the picture before the label as a
/// part drawn to its edges. The lit face and the shadow of the chart lie on a shape of a solid border, as on a node.
/// Pointed and notched ends and the wave of a cut end are left out.
fn item_cells(node: &NodeGeometry, item: &GanttItem, gantt: &GanttGeometry, geometry: &GeometryFile, icons: &IconFolder, ports: &[[f64; 2]]) -> Vec<Cell> {
    let (fill, stroke) = face(geometry, &node.node_type);
    let (kind, line) = match item.shape {
        GanttShape::Diamond => ("milestone", svg::MILESTONE_LINE),
        GanttShape::Bar { .. } => ("bar", svg::BAR_LINE),
    };
    let label = &item.label;
    let baseline = first_baseline(label, item.lines.len(), gantt.line_step);
    let (left, right, bottom) = (node.x, node.x + node.width, node.y + node.height);
    // The box draw.io sets the label in: the cell's own, or one of its size beside, under or over it.
    let (position, top) = match item.place {
        LabelPlace::Inside => (Style::new(), node.y),
        LabelPlace::After => (Style::new().set("labelPosition", "right"), node.y),
        LabelPlace::Before => (Style::new().set("labelPosition", "left"), node.y),
        LabelPlace::Below => (Style::new().set("verticalLabelPosition", "bottom"), bottom),
        LabelPlace::Above => (Style::new().set("verticalLabelPosition", "top"), node.y - node.height),
    };
    let across = match item.place {
        LabelPlace::After => Style::new().set("align", "left").number("spacingLeft", label.x - right),
        LabelPlace::Before => Style::new().set("align", "right").number("spacingRight", left - (label.x + label.width)),
        _ => Style::new().set("align", "left").number("spacingLeft", label.x - left),
    };
    let mut style = Style::new();
    if item.shape == GanttShape::Diamond {
        style = style.set("shape", "rhombus").set("perimeter", "rhombusPerimeter");
    }
    style = style
        .set("html", 1)
        .set("whiteSpace", "nowrap")
        .set("fillColor", fill)
        .set("strokeColor", stroke)
        .number("strokeWidth", line)
        .with(dash_style(node.line, line))
        .with(position)
        .with(across)
        .set("verticalAlign", "top")
        .set("spacing", 0)
        .number("spacingTop", spacing_top(baseline, label.size, gantt.line_step, top))
        .with(font_style())
        .number("fontSize", label.size)
        .set("fontColor", themed(TEXT))
        .with(points_style(ports))
        .with(light_style(node, geometry));
    if item.shape == GanttShape::Diamond {
        style = style.set("fontStyle", BOLD);
    }
    let id = format!("{NODE_PREFIX}{}", node.id);
    let mut cell = Cell::new(&id, &lines_label(&item.lines, gantt.line_step)).hint(node.hint.as_ref());
    if let Some(href) = &node.href {
        cell = cell.mark(LINK, href);
    }
    cell = cell.mark(KIND_MARK, kind).mark(ID_MARK, &node.id).mark("genetic_type", &node.node_type);
    if let Some(done) = item.progress {
        cell = cell.mark("genetic_progress", number(done));
    }
    let mut cells = vec![cell.style(style).attribute("vertex", 1).attribute("parent", LAYER_ID).bounds([node.x, node.y, node.width, node.height])];
    if let Some(done) = item.progress.filter(|done| *done > 0.0 && matches!(item.shape, GanttShape::Bar { .. })) {
        let share = crate::drawing::styles::declared(true, PROGRESS_RULE, "fill-opacity").and_then(|value| value.parse::<f64>().ok()).unwrap_or(1.0);
        // A part of the bar: a click on it takes the bar, and no line connects to it.
        let style = Style::new()
            .set("html", 1)
            .set("fillColor", tone(geometry, &node.node_type))
            .number("fillOpacity", share * PERCENT)
            .set("strokeColor", "none")
            .set("part", 1)
            .set("connectable", 0);
        cells.push(
            Cell::new(&format!("{id}{PROGRESS_PART}"), "")
                .mark(KIND_MARK, "progress")
                .mark(ID_MARK, &node.id)
                .style(style)
                .attribute("vertex", 1)
                .attribute("parent", &id)
                .bounds([0.0, 0.0, node.width * done, node.height]),
        );
    }
    if let Some((picture, file)) = item.picture.as_ref().and_then(|picture| Some((picture, icons.picture(&picture.name).ok()?))) {
        let markup = picture_markup(&file, &geometry.node_types, &[]);
        cells.push(part(node, "picture", &markup, picture_square(picture, 0.0, [node.x, node.y])));
    }
    cells
}

// The colours of the block: the variables of the style sheet in both themes, made opaque over their canvas.

/// The variables of the style sheet the block takes its colours from: the page, the mask under the face of a node,
/// the texts, the line of every relation and the technology of its label (the classes `a-default`, `t-muted` and
/// `t-edge-technology` of the style sheet).
const PAGE: &str = "--bg";
const MASK: &str = "--mask";
const TEXT: &str = "--text";
const TEXT_MUTED: &str = "--text-muted";
const ARROW: &str = "--arrow";
const EDGE_TECHNOLOGY: &str = "--edge-technology";
/// The colour of the shadow of a node: the style sheet declares it for the light theme only, as the dark theme casts
/// no shadow.
const NODE_SHADOW: &str = "--node-shadow";

/// The variables of the style sheet of the picture in the light and the dark theme, read once from the sheet the
/// picture embeds.
fn variables() -> &'static [HashMap<String, String>; 2] {
    static VARIABLES: OnceLock<[HashMap<String, String>; 2]> = OnceLock::new();
    VARIABLES.get_or_init(|| [false, true].map(crate::drawing::styles::style_variables))
}

/// A variable of the style sheet in one theme as declared; empty when the sheet lacks it.
fn variable(name: &str, dark: bool) -> &'static str {
    variables()[usize::from(dark)].get(name).map_or("", String::as_str)
}

/// A colour of both themes as draw.io takes it: `light-dark(light,dark)`, even when both are the same — draw.io
/// adapts a single colour to its dark theme by itself, and the picture keeps it.
fn theme_colour(light: &str, dark: &str) -> String {
    format!("light-dark({light},{dark})")
}

/// A colour as one opaque `#rrggbb`, which draw.io takes: a colour with an alpha laid over `canvas`, the opaque colour
/// under it. A value that is no colour shows the canvas.
fn opaque(colour: &str, canvas: &str) -> String {
    crate::drawing::styles::opaque(colour, canvas).or_else(|| crate::drawing::styles::opaque(canvas, canvas)).unwrap_or_default()
}

/// Colours of the light and the dark theme, each laid over the variable `canvas` of its theme.
fn pair_over([light, dark]: [&str; 2], canvas: &str) -> [String; 2] {
    [opaque(light, variable(canvas, false)), opaque(dark, variable(canvas, true))]
}

/// Colours of the light and the dark theme, each laid over the variable `canvas` of its theme, as draw.io takes them.
fn themed_over(colours: [&str; 2], canvas: &str) -> String {
    let [light, dark] = pair_over(colours, canvas);
    theme_colour(&light, &dark)
}

/// A variable of the style sheet in both themes, over the page.
fn themed(name: &str) -> String {
    themed_over([variable(name, false), variable(name, true)], PAGE)
}

/// The colour of the lines of a type in both themes: its own — `color_dark` in the dark theme —, else the border of
/// its nodes for a band, else the colour of every relation. A colour the styles do not parse, a name, is kept.
fn type_colour(type_style: &NodeTypeStyle) -> String {
    let look = &type_style.look;
    match (&look.color, look.band) {
        (Some(light), _) => {
            let dark = look.color_dark.as_ref().unwrap_or(light);
            let solid = |colour: &str, dark: bool| crate::drawing::styles::opaque(colour, variable(PAGE, dark)).unwrap_or_else(|| colour.to_string());
            theme_colour(&solid(light, false), &solid(dark, true))
        }
        (None, Some(_)) => themed_over([&type_style.light.stroke, &type_style.dark.stroke], PAGE),
        (None, None) => themed(ARROW),
    }
}

/// The variable of the style sheet for the border and the title of a frame without a type (the classes `c-region` and
/// `t-frame`).
const REGION_STROKE: &str = "--region-stroke";
/// The class of the style sheet that gives a frame without a type its face.
const REGION_CLASS: &str = ".c-region";

/// The fill a class of the style sheet declares, as written; empty when the sheet lacks it.
fn class_fill(class: &str) -> &'static str {
    let opening = format!("{class} {{");
    let Some(start) = crate::drawing::styles::STYLE_CSS.find(&opening) else {
        return "";
    };
    let body = &crate::drawing::styles::STYLE_CSS[start + opening.len()..];
    body[..body.find('}').unwrap_or(body.len())]
        .split(';')
        .filter_map(|declaration| declaration.split_once(':'))
        .find(|(name, _)| name.trim() == "fill")
        .map_or("", |(_, value)| value.trim())
}

/// The face of a frame without a type, as the style sheet declares it — the same in both themes.
fn region_fill() -> &'static str {
    class_fill(REGION_CLASS)
}

/// A colour of each theme at a further `opacity`, laid over the opaque colour of that theme under it: the pale face of
/// a frame over what lies around it. A colour the styles do not parse shows what lies under it.
fn tinted_over([light, dark]: [&str; 2], opacity: f64, under: &[String; 2]) -> [String; 2] {
    let tint = |colour: &str, under: &str| crate::drawing::styles::tinted(colour, opacity, under).unwrap_or_else(|| under.to_string());
    [tint(light, &under[0]), tint(dark, &under[1])]
}

// The XML of the block: escaped attributes and HTML labels, the style of a cell and the cell itself.

/// The text as the value of an XML attribute: `&` first, then `<`, `>`, `"`; a line break as a character reference,
/// which an attribute keeps.
pub(crate) fn xml_attr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            _ => out.push(character),
        }
    }
    out
}

/// The text of an HTML label: escaped, a `<b>…</b>` of a table cell kept as bold; a cell whose tags do not pair is
/// text as written.
fn html(text: &str) -> String {
    let Ok(runs) = crate::text::cell_runs(text) else {
        return html_text(text);
    };
    runs.iter()
        .map(|run| match run.bold {
            true => format!("<b>{}</b>", html_text(&run.text)),
            false => html_text(&run.text),
        })
        .collect()
}

/// Text inside HTML: `&`, `<`, `>` escaped.
fn html_text(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The style of a cell: `key=value;` pairs in the order they were set; a key set again keeps its place.
#[derive(Debug, Clone, Default, PartialEq)]
struct Style(Vec<(String, String)>);

impl Style {
    fn new() -> Style {
        Style::default()
    }

    /// The style with the key set to the value.
    fn set(mut self, key: &str, value: impl ToString) -> Style {
        let value = value.to_string();
        match self.0.iter_mut().find(|(set, _)| set == key) {
            Some(pair) => pair.1 = value,
            None => self.0.push((key.to_string(), value)),
        }
        self
    }

    /// The style with the key set to a number rounded as in the picture.
    fn number(self, key: &str, value: f64) -> Style {
        self.set(key, number(value))
    }

    /// The style with every key of `other` set, in its order.
    fn with(self, other: Style) -> Style {
        other.0.into_iter().fold(self, |style, (key, value)| style.set(&key, value))
    }

    /// The style of draw.io's named style `name` — `text`, `group` —, the keys set after it.
    fn named(name: &str) -> Style {
        Style(vec![(name.to_string(), String::new())])
    }

    /// The style as draw.io reads it: a key without a value is the name of a style.
    fn text(&self) -> String {
        self.0
            .iter()
            .map(|(key, value)| match value.is_empty() {
                true => format!("{key};"),
                false => format!("{key}={value};"),
            })
            .collect()
    }
}

/// A cell of the block: an `object` with its id, its label and the Genetic marks, around an `mxCell` with a style,
/// the attributes of the cell and a geometry.
#[derive(Debug, Clone)]
struct Cell {
    id: String,
    label: String,
    marks: Vec<(String, String)>,
    style: Option<Style>,
    attributes: Vec<(String, String)>,
    geometry: Option<String>,
}

impl Cell {
    fn new(id: &str, label: &str) -> Cell {
        Cell { id: id.to_string(), label: label.to_string(), marks: Vec::new(), style: None, attributes: Vec::new(), geometry: None }
    }

    /// The cell with an attribute of its `object`, which a save in draw.io keeps: a Genetic mark, or draw.io's own
    /// tooltip or link.
    fn mark(mut self, name: &str, value: impl ToString) -> Cell {
        self.marks.push((name.to_string(), value.to_string()));
        self
    }

    /// The cell with the hint of its element as its tooltip, when the element has one.
    fn hint(self, hint: Option<&String>) -> Cell {
        match hint {
            Some(hint) => self.mark(TOOLTIP, hint_text(hint)),
            None => self,
        }
    }

    fn style(mut self, style: Style) -> Cell {
        self.style = Some(style);
        self
    }

    /// The cell with an attribute of its `mxCell`: `vertex`, `edge`, `parent`, `source`, `target`; an attribute set
    /// again keeps its place.
    fn attribute(mut self, name: &str, value: impl ToString) -> Cell {
        let value = value.to_string();
        match self.attributes.iter_mut().find(|(set, _)| set == name) {
            Some(pair) => pair.1 = value,
            None => self.attributes.push((name.to_string(), value)),
        }
        self
    }

    /// The cell with a box: its place and size, rounded as in the picture.
    fn bounds(mut self, [x, y, width, height]: [f64; 4]) -> Cell {
        self.geometry = Some(format!(
            r#"<mxGeometry x="{}" y="{}" width="{}" height="{}" as="geometry"/>"#,
            number(x),
            number(y),
            number(width),
            number(height)
        ));
        self
    }

    /// The cell with a geometry written in full: a connector's, relative, with its bends.
    fn geometry(mut self, geometry: String) -> Cell {
        self.geometry = Some(geometry);
        self
    }

    /// The cell as the XML of the block. A cell of a Genetic kind and no tooltip of its own gets an empty one: without
    /// it draw.io shows the attributes of the cell as the tooltip on hover.
    fn text(&self) -> String {
        let pair = |(name, value): &(String, String)| format!(r#" {name}="{}""#, xml_attr(value));
        let marked = self.marks.iter().any(|(name, _)| name == KIND_MARK);
        let silent = match marked && !self.marks.iter().any(|(name, _)| name == TOOLTIP) {
            true => format!(r#" {TOOLTIP}="""#),
            false => String::new(),
        };
        let marks: String = silent + &self.marks.iter().map(pair).collect::<String>();
        let style = self.style.as_ref().map(|style| format!(r#" style="{}""#, xml_attr(&style.text()))).unwrap_or_default();
        let attributes: String = self.attributes.iter().map(pair).collect();
        let cell = match &self.geometry {
            Some(geometry) => format!("<mxCell{style}{attributes}>{geometry}</mxCell>"),
            None => format!("<mxCell{style}{attributes}/>"),
        };
        format!(r#"<object id="{}" label="{}"{marks}>{cell}</object>"#, xml_attr(&self.id), xml_attr(&self.label))
    }
}

// The readers of a block: the Genetic data its root cell carries, whether draw.io saved or compressed it, and the
// small XML reader they share.

/// The element of the block that holds the page: plain, its text is the model; compressed, its text is not.
const DIAGRAM_OPEN: &str = "<diagram";
const MODEL_OPEN: &str = "<mxGraphModel";
const MXFILE_OPEN: &str = "<mxfile";
/// The elements draw.io writes a cell with data as: Genetic writes `object`, draw.io may write either.
const CELL_ELEMENTS: [&str; 2] = ["<object", "<UserObject"];

/// The Genetic data the block of a picture carries: the attribute `mark` of its root cell, base64-decoded. None — the
/// picture carries no block, its page is compressed, or the root cell lacks the attribute.
pub(crate) fn carried(svg: &str, mark: &str) -> Option<String> {
    let mxfile = mxfile(svg)?;
    let model = page(&mxfile).filter(|page| page.starts_with(MODEL_OPEN))?;
    let root = CELL_ELEMENTS
        .iter()
        .flat_map(|open| start_tags(model, open))
        .find(|(_, tag)| attribute(tag, "id").as_deref() == Some(ROOT_ID))?;
    String::from_utf8(base64_decode(&attribute(root.1, mark)?)?).ok()
}

/// The block of the picture is compressed: draw.io saved it so, and its data cannot be read without inflating it.
pub(crate) fn compressed(svg: &str) -> bool {
    mxfile(svg).is_some_and(|mxfile| page(&mxfile).is_some_and(|page| !page.starts_with(MODEL_OPEN)))
}

/// The picture was last saved by draw.io: it carries a block and its root lacks `data-spec-hash`, which every
/// picture of Genetic has on its root.
pub(crate) fn saved_by_drawio(svg: &str) -> bool {
    let root = start_tags(svg, "<svg").next().map(|(_, tag)| tag);
    mxfile(svg).is_some() && root.is_some_and(|root| attribute(root, "data-spec-hash").is_none())
}

/// The `<mxfile>` the root of a picture holds in its `content` attribute, unescaped.
fn mxfile(svg: &str) -> Option<String> {
    let (_, root) = start_tags(svg, "<svg").next()?;
    attribute(root, CONTENT_ATTRIBUTE).filter(|text| text.contains(MXFILE_OPEN))
}

/// The text of the first page of a block, trimmed: plain — the model; compressed — draw.io's encoding of it.
fn page(mxfile: &str) -> Option<&str> {
    const DIAGRAM_CLOSE: &str = "</diagram>";
    let (end, _) = start_tags(mxfile, DIAGRAM_OPEN).next()?;
    let rest = &mxfile[end..];
    Some(rest[..rest.find(DIAGRAM_CLOSE)?].trim())
}

/// The start tags of an element in a text, each with the place right after it. A tag that closes itself counts; a
/// `>` inside a quoted value does not end a tag.
fn start_tags<'a>(text: &'a str, open: &'a str) -> impl Iterator<Item = (usize, &'a str)> + 'a {
    let mut from = 0;
    std::iter::from_fn(move || {
        loop {
            let start = from + text[from..].find(open)?;
            let after = start + open.len();
            from = after;
            // The name ends here: `<svg` is not `<svgx`.
            if !text[after..].starts_with(|next: char| next.is_ascii_whitespace() || next == '>' || next == '/') {
                continue;
            }
            let mut quote = None;
            for (offset, character) in text[after..].char_indices() {
                match (quote, character) {
                    (None, '"' | '\'') => quote = Some(character),
                    (Some(open), _) if character == open => quote = None,
                    (None, '>') => {
                        let end = after + offset + 1;
                        from = end;
                        return Some((end, &text[start..end]));
                    }
                    _ => {}
                }
            }
            return None;
        }
    })
}

/// The value of an attribute of a start tag, unescaped; attributes in any order, in double or single quotes.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag.trim_start_matches('<');
    rest = &rest[rest.find(|character: char| character.is_ascii_whitespace())?..];
    loop {
        rest = rest.trim_start();
        let equals = rest.find('=')?;
        let key = rest[..equals].trim();
        rest = rest[equals + 1..].trim_start();
        let quote = rest.chars().next().filter(|first| *first == '"' || *first == '\'')?;
        let length = rest[1..].find(quote)?;
        if key == name {
            return Some(unescape(&rest[1..1 + length]));
        }
        rest = &rest[1 + length + 1..];
    }
}

/// XML text with its entities replaced: the five named ones and character references. An `&` that starts none is
/// kept.
fn unescape(text: &str) -> String {
    /// The longest entity this reader replaces, `&#x10FFFF;`, between `&` and `;`.
    const LONGEST_ENTITY: usize = 8;
    const HEX: u32 = 16;
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let entity = rest[1..].find(';').filter(|&end| end <= LONGEST_ENTITY).map(|end| &rest[1..1 + end]);
        let character = entity.and_then(|entity| match entity {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "amp" => Some('&'),
            _ => match entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
                Some(hex) => u32::from_str_radix(hex, HEX).ok().and_then(char::from_u32),
                None => entity.strip_prefix('#').and_then(|decimal| decimal.parse().ok()).and_then(char::from_u32),
            },
        });
        match (character, entity) {
            (Some(character), Some(entity)) => {
                out.push(character);
                rest = &rest[entity.len() + 2..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

// What the picture draws and the block leaves out, named for the note `draw` says under the result of a picture
// drawn with the block. Only what the author wrote and the picture shows: hover is in every picture and is never
// named.

/// The parts of the picture the block leaves out, in a fixed order, in the words of the reference: the signals and
/// the animation of a picture that moves, the number plates of numbered
/// labels and titles, the volume and the cut corner of nodes, the joined outline of a fan of bands, the rounded outer
/// corners of lanes and phases, the rounded corners of the table of a grid, the pointed, notched and cut ends of the
/// bars of a Gantt chart, the triangles at the ends of its today line, the today line a picture moves to the reader's
/// day. Empty when the block draws everything.
pub(crate) fn left_out(geometry: &GeometryFile) -> Vec<String> {
    let edges = &geometry.edges;
    let moving = geometry.style.animation == Switch::On;
    let mut parts = Vec::new();
    if moving && edges.iter().any(|edge| edge.signal.is_some() || edge.reply.is_some()) {
        parts.push("signals".to_string());
    }
    if moving {
        parts.push("animation".to_string());
    }
    let numbered_label = edges.iter().any(|edge| edge.label.as_ref().is_some_and(|label| label.step_badge));
    let numbered_title = geometry.frames.iter().any(|frame| frame.step_badge && !frame.cell)
        || geometry.grid.as_ref().is_some_and(|grid| grid.titles.iter().any(|title| title.step.is_some()));
    if numbered_label || numbered_title {
        parts.push("number plates".to_string());
    }
    let solid = geometry.nodes.iter().filter(|node| node.volume != Volume::Flat).count();
    if solid > 0 {
        parts.push(format!("the volume of {}", counted(solid, "node", "nodes")));
    }
    // An outline draw.io has no shape for: a window, an outline of one's own, a shaped frame.
    let unshaped = geometry.nodes.iter().filter(|node| node.shape.as_ref().is_some_and(|shaped| shaped.shape.outline.is_some() && shaped.shape.drawio.is_none())).count()
        + geometry.frames.iter().filter(|frame| frame.shape.as_ref().is_some_and(|shape| shape.outline.is_some())).count();
    if unshaped > 0 {
        parts.push(format!("the shape of {}", counted(unshaped, "element", "elements")));
    }
    let cut_nodes = geometry.nodes.iter().filter(|node| node.corner.is_some()).count();
    let children = geometry.nodes.iter().filter_map(|node| node.children.as_ref()).flat_map(|children| &children.items);
    let cut_children = children.filter(|child| child.corner.is_some()).count();
    let cut = match (cut_nodes, cut_children) {
        (0, 0) => None,
        (nodes, 0) => Some(counted(nodes, "node", "nodes")),
        (0, children) => Some(counted(children, "child", "children")),
        (nodes, children) => Some(format!("{} and {}", counted(nodes, "node", "nodes"), counted(children, "child", "children"))),
    };
    if let Some(cut) = cut {
        parts.push(format!("the corner of {cut}"));
    }
    if fan_of_bands(geometry) {
        parts.push("the joined outline of a fan of bands".to_string());
    }
    if square_lanes(geometry) {
        parts.push("the rounded corners of the lanes".to_string());
    }
    if geometry.grid.is_some() {
        parts.push("the rounded corners of the grid table".to_string());
    }
    if let Some(gantt) = &geometry.gantt {
        let shaped = gantt.items.iter().filter(|item| matches!(item.shape, GanttShape::Bar { point, notch, cut_left, cut_right } if point > 0.0 || notch || cut_left || cut_right)).count();
        if shaped > 0 {
            parts.push(format!("the shaped ends of {}", counted(shaped, "bar", "bars")));
        }
        if gantt.today.is_some() {
            parts.push("the marks of the today line".to_string());
        }
    }
    if geometry.gantt.as_ref().is_some_and(|gantt| !gantt.today_fixed) {
        parts.push("the moving today line".to_string());
    }
    parts
}

/// The note of the parts left out: one line, none when nothing is left out.
pub(crate) fn left_out_note(parts: &[String]) -> Option<String> {
    (!parts.is_empty()).then(|| format!("note: draw.io: left out — {}", parts.join(", ")))
}

/// A number with the word of its thing, singular for one.
fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// Some band of a grid drawn as lanes or phases shares a side with the band beside it, or has a square corner, and
/// the picture rounds another of its corners: draw.io rounds all four corners of a shape or none, and such a band has
/// none.
fn square_lanes(geometry: &GeometryFile) -> bool {
    let frames = &geometry.frames;
    frames.iter().filter(|frame| frame.band && !frame.cell).any(|frame| {
        let square = svg::square_corners(frame, frames);
        let shared = svg::shared_sides(frame, frames).iter().any(Option::is_some);
        (shared || square.iter().any(|corner| *corner)) && square.iter().any(|corner| !corner)
    })
}

/// The picture draws a fan of bands as one shape with one outline: some group of its bands has more than one member.
/// A sequence draws a band as a line.
fn fan_of_bands(geometry: &GeometryFile) -> bool {
    if !geometry.trunks.is_empty() {
        return false;
    }
    let looks: Vec<_> = geometry.edges.iter().map(|edge| crate::drawing::lines::line_look(edge, &geometry.node_types)).collect();
    let bands: Vec<_> = looks.iter().map(|look| look.as_ref().and_then(|look| look.band.as_ref())).collect();
    crate::drawing::lines::band_groups(&geometry.edges, &bands).iter().any(|group| group.len() > 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::files::{layout_in, spec_in};
    use crate::picture::EdgeGeometry;
    use crate::looks;
    use crate::project::IconFolder;
    use crate::drawing::svg::{render_svg, render_svg_with_block};
    use std::collections::BTreeSet;

    /// A spec with quotes, the end of a CDATA section, ampersands, markup and non-Latin letters.
    const SEQUENCE: &str = concat!(
        r#"{"kind":"sequence","title":"Dock \"north\" & ]]>","nodes":[{"id":"a","name":"Причал"},"#,
        r#"{"id":"b","name":"埠頭 <b>"}],"relations":[{"from":"a","to":"b","label":"x & y ]]> \"z\""}]}"#,
        "\n"
    );
    const ARCHITECTURE: &str = r#"{"title":"Yard & <dock>","nodes":[{"id":"gate","name":"Gate"},{"id":"crane","name":"Кран"}],"relations":[{"from":"gate","to":"crane","label":"lifts \"boxes\""}]}"#;
    /// A layout line with what the escaping must keep: quotes, `]]>`, `&`, `<`.
    const LAYOUT_LINE: &str = r#"{"format_version":3,"ids":{"nodes":["a]]>b","c&d"],"edges":["a]]>b>c&d#0"]},"note":"<\"x\">"}"#;

    fn sequence(settings: &Settings) -> GeometryFile {
        let loaded = crate::spec::spec_of_bytes(SEQUENCE.as_bytes().to_vec(), &[]).unwrap();
        let sizes = crate::kinds::sequence::sequence_sizes(&loaded.spec, settings);
        let mut geometry = crate::kinds::sequence::build_sequence(&loaded.spec, &loaded.spec_hash, &sizes, settings).unwrap();
        geometry.spec_text = Some(loaded.text);
        geometry
    }

    /// An architecture diagram of the spec in its first placement.
    fn architecture(settings: &Settings) -> GeometryFile {
        architecture_of(ARCHITECTURE, settings)
    }

    /// An architecture diagram of a spec in its first placement, with that spec and the layout line.
    fn architecture_of(spec: &str, settings: &Settings) -> GeometryFile {
        let loaded = crate::spec::spec_of_bytes(spec.as_bytes().to_vec(), &[]).unwrap();
        let mut settings = settings.clone();
        settings.render.node_types = loaded.with_made_types(&settings.render.node_types);
        let settings = &settings;
        let graph = crate::graph::DiagramGraph::from_spec(&loaded.spec).unwrap();
        let sizes = crate::sizes::RailSizes::new(&loaded.spec, &settings.sizes, &settings.tags, &settings.grid);
        let genes = crate::genes::Laying::from(crate::placement::seeding::initial_placement(&graph, 1, &settings.placement));
        let (mut geometry, _) = crate::commands::pipeline::geometry_of(&loaded, &graph, &sizes, settings, &genes, None).unwrap();
        geometry.spec_text = Some(loaded.text);
        geometry.layout_text = Some(LAYOUT_LINE.to_string());
        geometry
    }

    #[test]
    fn a_node_a_child_a_tag_and_a_container_carry_their_hints_in_the_picture_and_in_draw_io() {
        let settings = Settings::for_tests();
        let spec = concat!(
            r#"{"nodes":[{"id":"gate","name":"Gate","hint":"The gate.","tags":["sea"],"#,
            r#""children":[{"name":"plain"},{"name":"inner","hint":"The <b>child</b>."}]},{"id":"crane","name":"Crane","tags":["sea"]}],"#,
            r#""containers":[{"id":"yard","label":"Yard","contains":["crane"],"hint":"The yard."}],"#,
            r#""tags":[{"id":"sea","label":"Sea","hint":"The tag."}],"relations":[{"from":"gate","to":"crane"}]}"#
        );
        let geometry = architecture_of(spec, &settings);
        let (with, svg) = pictures(&geometry, &settings);
        // The node's group carries its hint, a plain hint as a paragraph; the hinted child is a group of its own inside it, the plain one is not;
        // the tag's hint is on each of its plates and not in the legend; the frame's on its face. Nothing is
        // underlined: no relation has a hint.
        let node = svg.find(r#"<g id="node-gate""#).unwrap();
        let end = svg[node..].find(r#"<g id="node-crane""#).unwrap() + node;
        assert!(svg[node..].split('>').next().unwrap().ends_with(r#"data-hint="&lt;p&gt;The gate.&lt;/p&gt;" tabindex="0""#));
        assert!(svg[node..end].contains(r#"<g data-hint="&lt;p&gt;The &lt;b&gt;child&lt;/b&gt;.&lt;/p&gt;">"#));
        assert_eq!(svg.matches(r#"data-tag-id="sea" data-hint="&lt;p&gt;The tag.&lt;/p&gt;""#).count(), 2);
        assert!(svg.contains(r#"data-frame-id="yard" data-hint="&lt;p&gt;The yard.&lt;/p&gt;""#));
        assert_eq!(svg.matches(" data-hint=").count(), 5);
        assert!(svg.contains("genetic-hint-holder") && !svg.contains(r#"class="genetic-hint-underline""#));
        // draw.io shows each as the tooltip of its cell, its visible text.
        for tip in ["The gate.", "The child.", "The tag.", "The yard."] {
            assert!(block(&geometry, &IconFolder::new(None), &settings).contains(&format!(r#"tooltip="{tip}""#)), "{tip}");
        }
        assert!(with.len() > svg.len());
    }

    /// The picture of a geometry with its block, and without it.
    fn pictures(geometry: &GeometryFile, settings: &Settings) -> (String, String) {
        let icons = IconFolder::new(None);
        let block = block(geometry, &icons, settings);
        let with = render_svg_with_block(geometry, &icons, &settings.render, &settings.sequence, Some(&block));
        (with, render_svg(geometry, &icons, &settings.render, &settings.sequence))
    }

    /// The picture with the block differs from the one without in two places only: the `content` attribute at the
    /// end of the root, and no metadata of the spec and the layout. The fonts are chosen from the drawing alone.
    fn assert_two_places(with: &str, without: &str) {
        let start = with.find(r#" content=""#).unwrap();
        let end = start + with[start + r#" content=""#.len()..].find('"').unwrap() + r#" content="""#.len();
        assert_eq!(&with[end..end + 2], ">\n", "content is the last attribute of the root");
        let stripped = format!("{}{}", &with[..start], &with[end..]);
        let mut bare = without.to_string();
        while let Some(open) = bare.find("  <metadata id=\"genetic-") {
            let close = open + bare[open..].find("</metadata>\n").unwrap() + "</metadata>\n".len();
            bare.replace_range(open..close, "");
        }
        assert_eq!(stripped, bare);
    }

    #[test]
    fn a_sequence_picture_with_the_block_gives_back_its_spec_byte_for_byte() {
        let settings = Settings::for_tests();
        let geometry = sequence(&settings);
        let (with, without) = pictures(&geometry, &settings);
        assert!(!with.contains("<metadata"), "the block carries the spec alone");
        assert_eq!(with.matches(" content=\"").count(), 1);
        assert_eq!(spec_in(&with).as_deref(), Some(SEQUENCE));
        assert_eq!(spec_in(&without).as_deref(), Some(SEQUENCE));
        // A sequence has no layout: the root cell carries none.
        assert!(!block(&geometry, &IconFolder::new(None), &settings).contains(LAYOUT_MARK));
        assert_eq!(layout_in(&with), None);
        assert!(!saved_by_drawio(&with) && !compressed(&with) && !saved_by_drawio(&without));
        assert_two_places(&with, &without);
    }

    #[test]
    fn an_architecture_picture_with_the_block_gives_back_its_layout_byte_for_byte() {
        let settings = Settings::for_tests();
        let geometry = architecture(&settings);
        let (with, without) = pictures(&geometry, &settings);
        assert_eq!(layout_in(&with).as_deref(), Some(LAYOUT_LINE));
        assert_eq!(spec_in(&with).as_deref(), Some(ARCHITECTURE));
        assert_eq!(layout_in(&without).as_deref(), Some(LAYOUT_LINE));
        assert_two_places(&with, &without);
    }

    #[test]
    fn the_block_is_a_page_of_the_picture_size_with_the_root_cell_and_the_layer() {
        let settings = Settings::for_tests();
        let geometry = architecture(&settings);
        let block = block(&geometry, &IconFolder::new(None), &settings);
        let [width, height] = geometry.view_box.map(number);
        let head = format!(
            r#"<mxfile host="genetic" agent="Genetic {ENGINE_VERSION}"><diagram id="genetic" name="Yard &amp; &lt;dock&gt;"><mxGraphModel dx="0" dy="0" grid="0" page="0" pageWidth="{width}" pageHeight="{height}"><root><object id="0" label="" genetic_spec=""#
        );
        assert!(block.starts_with(&head), "{block}");
        let root = format!(
            r#"genetic_spec="{}" genetic_layout="{}" genetic_engine="{ENGINE_VERSION}"><mxCell/></object><mxCell id="1" parent="0"/>"#,
            base64_encode(ARCHITECTURE.as_bytes()),
            base64_encode(LAYOUT_LINE.as_bytes())
        );
        assert!(block.contains(&root), "{block}");
        assert!(block.ends_with("</root></mxGraphModel></diagram></mxfile>"), "{block}");
    }

    /// A file draw.io saved: its own root without `data-spec-hash`, the attributes of the root cell in another order,
    /// line breaks as character references, a cell before the root cell that carries a mark of the same name.
    fn saved(page: &str) -> String {
        let mxfile = format!(
            "<mxfile host=\"Electron\" agent=\"Mozilla/5.0\" version=\"29.0.3\">\n  <diagram name=\"Yard\" id=\"genetic\">{page}</diagram>\n</mxfile>\n"
        );
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- Do not edit this file with editors other than draw.io -->\n<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\">\n<svg xmlns=\"http://www.w3.org/2000/svg\" style=\"background: transparent; color-scheme: light dark;\" version=\"1.1\" width=\"120px\" height=\"80px\" viewBox=\"0 0 120 80\" content=\"{}\"><defs/><g><rect x=\"0\" y=\"0\" width=\"120\" height=\"80\"/></g></svg>\n",
            xml_attr(&mxfile)
        )
    }

    #[test]
    fn a_file_saved_by_drawio_gives_back_its_spec_and_layout() {
        let model = format!(
            concat!(
                "\n    <mxGraphModel dx=\"1\" dy=\"1\" grid=\"0\" gridSize=\"10\" guides=\"1\">\n      <root>\n",
                "        <object label=\"Gate\" id=\"node:gate\" genetic_spec=\"{decoy}\">\n          <mxCell style=\"rounded=1;\" vertex=\"1\" parent=\"1\" />\n        </object>\n",
                "        <object genetic_engine=\"0.1.0\" genetic_layout='{layout}' label=\"\" genetic_spec=\"{spec}\" id=\"0\">\n          <mxCell />\n        </object>\n",
                "        <mxCell id=\"1\" parent=\"0\" />\n      </root>\n    </mxGraphModel>\n  "
            ),
            decoy = base64_encode(b"{}"),
            layout = base64_encode(LAYOUT_LINE.as_bytes()),
            spec = base64_encode(SEQUENCE.as_bytes()),
        );
        let file = saved(&model);
        assert_eq!(spec_in(&file).as_deref(), Some(SEQUENCE));
        assert_eq!(layout_in(&file).as_deref(), Some(LAYOUT_LINE));
        assert!(saved_by_drawio(&file) && !compressed(&file));
        // draw.io may write the root cell as a `UserObject`.
        let user = saved(&model.replace("<object", "<UserObject").replace("</object>", "</UserObject>"));
        assert_eq!(spec_in(&user).as_deref(), Some(SEQUENCE));
        // A compressed page carries nothing this engine reads, and says so.
        let packed = saved("7VZNb5tAEP01HFsBC8Y+xk7SHtKqkiu1Pa5hAqssLFrWsZ1f39mPgQ==");
        assert_eq!((spec_in(&packed), layout_in(&packed)), (None, None));
        assert!(compressed(&packed) && saved_by_drawio(&packed));
        // A picture without a block is neither.
        assert!(!saved_by_drawio("<svg viewBox=\"0 0 8 8\"></svg>") && !compressed("<svg></svg>"));
    }

    #[test]
    fn xml_attr_escapes_the_ampersand_before_the_rest() {
        assert_eq!(xml_attr("&lt;"), "&amp;lt;");
        assert_eq!(xml_attr(r#"<b a="1">&</b>"#), "&lt;b a=&quot;1&quot;&gt;&amp;&lt;/b&gt;");
        assert_eq!(xml_attr("one\ntwo"), "one&#10;two");
        // Read back in one pass: an escaped entity stays an entity.
        for text in ["&lt;", "a & b", "<\"&amp;\">", "Причал\n埠頭"] {
            assert_eq!(unescape(&xml_attr(text)), text);
        }
        assert_eq!(unescape("&#x41;&#66;&apos;&unknown; & ;"), "AB'&unknown; & ;");
    }

    #[test]
    fn attributes_are_read_by_name_in_any_order() {
        let tag = r#"<object label="a &amp; b" id='0' data-id="9" id2="x">"#;
        assert_eq!(attribute(tag, "id").as_deref(), Some("0"));
        assert_eq!(attribute(tag, "label").as_deref(), Some("a & b"));
        assert_eq!(attribute(tag, "data-id").as_deref(), Some("9"));
        assert_eq!(attribute(tag, "missing"), None);
        // A `>` in a quoted value does not end a tag; `<svg` is not `<svgx`.
        let tags: Vec<&str> = start_tags(r#"<svgx a="1"><svg title="a>b" id="r"/>"#, "<svg").map(|(_, tag)| tag).collect();
        assert_eq!(tags, [r#"<svg title="a>b" id="r"/>"#]);
    }

    #[test]
    fn a_style_keeps_its_order_and_a_cell_writes_its_marks() {
        let style = Style::new().set("rounded", 1).number("arcSize", 12.345).set("html", 1).set("rounded", 0);
        assert_eq!(style.text(), "rounded=0;arcSize=12.35;html=1;");
        let cell = Cell::new("node:a&b", "<b>A</b>").mark("genetic_kind", "node").style(style).attribute("vertex", 1).attribute("parent", LAYER_ID).bounds([1.0, 2.5, 120.0, 60.004]);
        assert_eq!(
            cell.text(),
            r#"<object id="node:a&amp;b" label="&lt;b&gt;A&lt;/b&gt;" tooltip="" genetic_kind="node"><mxCell style="rounded=0;arcSize=12.35;html=1;" vertex="1" parent="1"><mxGeometry x="1" y="2.5" width="120" height="60" as="geometry"/></mxCell></object>"#
        );
        assert_eq!(Cell::new("0", "").text(), r#"<object id="0" label=""><mxCell/></object>"#);
        assert_eq!(html("<b>id</b> uuid & <i>"), "<b>id</b> uuid &amp; &lt;i&gt;");
        assert_eq!(html("<b>open"), "&lt;b&gt;open");
    }

    #[test]
    fn a_colour_is_a_hex_or_a_pair_of_hexes_of_both_themes() {
        assert_eq!(theme_colour("#0891b2", "#22d3ee"), "light-dark(#0891b2,#22d3ee)");
        assert_eq!(theme_colour("#ffffff", "#ffffff"), "light-dark(#ffffff,#ffffff)");
        // A colour with an alpha is laid over the canvas of its theme.
        assert_eq!(opaque("rgba(0, 0, 0, 0.5)", "#ffffff"), "#808080");
        assert_eq!(opaque("rgba(255, 255, 255, 0.5)", "#000000"), "#808080");
        assert_eq!(opaque("#00000080", "#ffffff"), "#7f7f7f");
        assert_eq!(opaque("#ABCDEF", "#000000"), "#abcdef");
        // A value that is no colour shows the canvas.
        assert_eq!(opaque("none", "#020617"), "#020617");
        assert_eq!(themed_over(["rgba(52, 211, 153, 0.18)", "rgba(6, 78, 59, 0.4)"], MASK), "light-dark(#daf7ed,#0b2d31)");
    }

    #[test]
    fn every_variable_the_block_takes_is_in_both_themes() {
        for name in [PAGE, MASK, TEXT, TEXT_MUTED, ARROW, EDGE_TECHNOLOGY] {
            for dark in [false, true] {
                assert!(crate::drawing::styles::opaque(variable(name, dark), "#000000").is_some(), "{name} dark {dark}");
            }
            assert!(themed(name).starts_with('#') || themed(name).starts_with("light-dark(#"), "{name}");
        }
    }

    #[test]
    fn a_label_stands_by_the_nearest_point_of_its_line() {
        // Two segments of 100 each: the middle is the corner.
        let line = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]];
        assert_eq!(label_place(&line, [100.0, 0.0]), (0.0, [0.0, 0.0]));
        // A box beside the first segment, a quarter along: the offset goes across that segment.
        assert_eq!(label_place(&line, [50.0, -12.0]), (-0.5, [0.0, -12.0]));
        // Beside the second segment, three quarters along.
        assert_eq!(label_place(&line, [110.0, 50.0]), (0.5, [10.0, 0.0]));
    }

    #[test]
    fn a_connector_keeps_the_bends_of_its_line_and_its_nodes_their_ports() {
        let settings = Settings::for_tests();
        let geometry = architecture(&settings);
        let block = block(&geometry, &IconFolder::new(None), &settings);
        let edge = &geometry.edges[0];
        assert!(block.contains(r#"<object id="relation:gate&gt;crane#1" label="lifts &quot;boxes&quot;" tooltip="" genetic_kind="relation""#), "{block}");
        assert!(block.contains(r#"source="node:gate" target="node:crane""#), "{block}");
        // The connectors lie under the nodes.
        assert!(block.find("relation:").unwrap() < block.find(r#"id="node:"#).unwrap());
        let [x, y] = port(edge.points[0], &geometry.nodes[0]);
        assert!(block.contains(&format!("exitX={x};exitY={y};")), "{block}");
        assert!(block.contains(&format!("points=[[{x},{y},0]]")), "{block}");
        assert_eq!(drawn_line(&[[0.0, 0.0], [0.0, 0.0], [5.0, 0.0], [5.0, 0.0]]), [[0.0, 0.0], [5.0, 0.0]]);
        let geometry_xml = edge_geometry(&[[0.0, 0.0], [5.0, 0.0], [5.0, 8.0]], Some((0.25, [1.0, -2.0])), [true, true]);
        assert_eq!(
            geometry_xml,
            r#"<mxGeometry x="0.25" y="0" relative="1" as="geometry"><Array as="points"><mxPoint x="5" y="0"/></Array><mxPoint x="1" y="-2" as="offset"/></mxGeometry>"#
        );
    }

    /// Three nodes — two of a type, one without — and three relations: a main one with a label, one with a hint, one
    /// with a label; the first node has a link.
    const THREE: &str = concat!(
        r#"{"title":"Quay","nodes":[{"id":"gate","name":"Gate","type":"frontend","href":"https://example.com/gate"},"#,
        r#"{"id":"desk","name":"Desk","description":"checks it","type":"backend"},{"id":"store","name":"Store"}],"#,
        r#""relations":[{"from":"gate","to":"desk","label":"books","role":"main"},"#,
        r#"{"from":"desk","to":"store","hint":"Keeps <b>every</b> booking & more.\n\nAnswers slowly."},"#,
        r#"{"from":"gate","to":"store","label":"reads","technology":"SQL"}]}"#
    );

    /// A cell of a block as draw.io reads it: the start tag of its `object` (its own `mxCell` when it has none), the
    /// start tag of its `mxCell`, and what lies inside the `mxCell`.
    struct ReadCell {
        object: String,
        cell: String,
        inside: String,
    }

    impl ReadCell {
        /// An attribute of the object or of the cell.
        fn get(&self, name: &str) -> Option<String> {
            attribute(&self.object, name).or_else(|| attribute(&self.cell, name))
        }

        /// The style as pairs of keys and values.
        fn style(&self) -> HashMap<String, String> {
            let style = attribute(&self.cell, "style").unwrap_or_default();
            style.split(';').filter_map(|pair| pair.split_once('=')).map(|(key, value)| (key.to_string(), value.to_string())).collect()
        }

        /// A number of the style, or of the box of the cell.
        fn number(&self, name: &str) -> f64 {
            self.style().get(name).map(|value| value.parse().unwrap()).unwrap_or_else(|| {
                let (_, geometry) = start_tags(&self.inside, "<mxGeometry").next().unwrap();
                attribute(geometry, name).unwrap().parse().unwrap()
            })
        }
    }

    /// The cells of a block in the order of the document.
    fn read_cells(block: &str) -> Vec<ReadCell> {
        let mut found: Vec<(usize, ReadCell)> = Vec::new();
        let inside = |end: usize, tag: &str| match tag.ends_with("/>") {
            true => String::new(),
            false => block[end..end + block[end..].find("</mxCell>").unwrap()].to_string(),
        };
        for (end, object) in start_tags(block, "<object") {
            let (cell_end, cell) = start_tags(&block[end..], "<mxCell").next().unwrap();
            let read = ReadCell { object: object.to_string(), cell: cell.to_string(), inside: inside(end + cell_end, cell) };
            found.push((end, read));
        }
        for (end, cell) in start_tags(block, "<mxCell").filter(|(_, tag)| attribute(tag, "id").is_some()) {
            found.push((end, ReadCell { object: cell.to_string(), cell: cell.to_string(), inside: inside(end, cell) }));
        }
        found.sort_by_key(|(end, _)| *end);
        found.into_iter().map(|(_, cell)| cell).collect()
    }

    /// A colour draw.io takes in both themes: a hex, a pair of hexes of the two themes, none, or the page's own.
    fn is_colour(value: &str) -> bool {
        let hex = |text: &str| text.len() == 7 && text.starts_with('#') && text[1..].chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c));
        let pair = value.strip_prefix("light-dark(").and_then(|rest| rest.strip_suffix(')')).and_then(|rest| rest.split_once(','));
        value == "none" || value == "default" || hex(value) || pair.is_some_and(|(light, dark)| hex(light) && hex(dark))
    }

    #[test]
    fn every_node_and_relation_is_one_cell_attached_at_its_ports() {
        let settings = Settings::for_tests();
        let geometry = architecture_of(THREE, &settings);
        let cells = read_cells(&block(&geometry, &IconFolder::new(None), &settings));
        let kind = |name: &str| cells.iter().filter(|cell| cell.get(KIND_MARK).as_deref() == Some(name)).count();
        assert_eq!((kind("node"), kind("relation")), (3, 3));
        let by_id: HashMap<String, &ReadCell> = cells.iter().map(|cell| (cell.get("id").unwrap(), cell)).collect();
        assert_eq!(by_id.len(), cells.len(), "ids are unique");
        // A parent precedes its children.
        let mut seen = BTreeSet::new();
        for cell in &cells {
            if let Some(parent) = cell.get("parent") {
                assert!(seen.contains(&parent), "{} before its parent {parent}", cell.get("id").unwrap());
            }
            seen.insert(cell.get("id").unwrap());
        }
        for connector in cells.iter().filter(|cell| cell.get("edge").is_some()) {
            let style = connector.style();
            let ends = [("source", "exit"), ("target", "entry")].map(|(terminal, end)| {
                let shape = by_id[&connector.get(terminal).unwrap()];
                let share = [style[&format!("{end}X")].parse::<f64>().unwrap(), style[&format!("{end}Y")].parse::<f64>().unwrap()];
                // Every end is one of the points its shape offers.
                let points = shape.style()["points"].clone();
                assert!(points.contains(&format!("[{},{},0]", share[0], share[1])), "{end} {share:?} not in {points}");
                let [x, y, width, height] = ["x", "y", "width", "height"].map(|name| shape.number(name));
                [x + share[0] * width, y + share[1] * height]
            });
            // The first bend — the entry when there is none — is aligned with the exit.
            let first = start_tags(&connector.inside, "<mxPoint")
                .map(|(_, point)| point)
                .find(|point| attribute(point, "as").is_none())
                .map_or(ends[1], |point| ["x", "y"].map(|name| attribute(point, name).unwrap().parse::<f64>().unwrap()));
            let tolerance = 0.05;
            assert!((first[0] - ends[0][0]).abs() < tolerance || (first[1] - ends[0][1]).abs() < tolerance, "{first:?} {:?}", ends[0]);
        }
        // Every colour of a style or a label is a hex, a pair of them, or none.
        for cell in &cells {
            for (key, value) in cell.style().iter().filter(|(key, _)| key.ends_with("Color")) {
                assert!(is_colour(value), "{key}={value}");
            }
            let label = cell.get("label").unwrap_or_default();
            for colour in label.split("color:").skip(1).map(|rest| &rest[..rest.find(['"', ';']).unwrap()]) {
                assert!(is_colour(colour), "label colour {colour}");
            }
        }
    }

    #[test]
    fn main_relations_lie_under_the_others_and_hints_and_links_are_kept() {
        let settings = Settings::for_tests();
        let geometry = architecture_of(THREE, &settings);
        let cells = read_cells(&block(&geometry, &IconFolder::new(None), &settings));
        let connectors: Vec<&ReadCell> = cells.iter().filter(|cell| cell.get("edge").is_some()).collect();
        assert_eq!(connectors[0].get("id").as_deref(), Some("relation:gate>desk#1"));
        assert_eq!(connectors[0].get("genetic_role").as_deref(), Some("main"));
        for secondary in &connectors[1..] {
            assert_eq!(secondary.get("genetic_role"), None);
        }
        // A label stands on draw.io's own page colour.
        assert!(connectors.iter().filter(|cell| !cell.get("label").unwrap_or_default().is_empty()).all(|cell| cell.style()["labelBackgroundColor"] == "default"));
        // The nodes lie over every connector.
        let first_node = cells.iter().position(|cell| cell.get(KIND_MARK).as_deref() == Some("node")).unwrap();
        assert!(cells[first_node..].iter().all(|cell| cell.get("edge").is_none()));
        let hinted = connectors.iter().find(|cell| cell.get("id").as_deref() == Some("relation:desk>store#1")).unwrap();
        assert_eq!(hinted.get(TOOLTIP).as_deref(), Some("Keeps every booking &amp; more.\nAnswers slowly."));
        let gate = cells.iter().find(|cell| cell.get("id").as_deref() == Some("node:gate")).unwrap();
        assert_eq!(gate.get(LINK).as_deref(), Some("https://example.com/gate"));
        // Only the hinted relation has a tooltip to show: the others have an empty one.
        assert!(cells.iter().filter(|cell| cell.get(TOOLTIP).is_some_and(|tip| !tip.is_empty())).count() == 1);
    }

    /// A line of the picture along `points`; `primary` — a main relation.
    fn edge_along(id: &str, primary: bool, points: serde_json::Value) -> EdgeGeometry {
        serde_json::from_value(serde_json::json!({"id": id, "from": "a", "to": "b", "variant": "default", "points": points, "primary": primary}))
            .unwrap()
    }

    #[test]
    fn a_line_the_picture_cuts_comes_after_the_line_over_it_and_has_the_jump() {
        let edges = [
            // Two main lines: the picture cuts the horizontal one.
            edge_along("across", true, serde_json::json!([[0, 50], [100, 50]])),
            edge_along("down", true, serde_json::json!([[50, 0], [50, 100]])),
            // A secondary line under the main horizontal one.
            edge_along("side", false, serde_json::json!([[20, 0], [20, 100]])),
            // A secondary line that crosses nothing.
            edge_along("far", false, serde_json::json!([[200, 0], [200, 100]])),
        ];
        let (order, cut) = line_order(&edges, &[false; 4]);
        assert_eq!(order, [1, 0, 2, 3]);
        assert_eq!(cut, [true, false, true, false]);
        // A band is no line: it is neither ordered nor cut, and cuts nothing.
        let (order, cut) = line_order(&edges, &[false, true, false, false]);
        assert_eq!(order, [0, 2, 3]);
        assert_eq!(cut, [false, false, true, false]);
        // Lines that cut one another in a cycle keep the main-first order there.
        let ring = [
            edge_along("a", true, serde_json::json!([[0, 50], [100, 50], [100, 150]])),
            edge_along("b", true, serde_json::json!([[50, 0], [50, 100], [150, 100]])),
        ];
        let (order, cut) = line_order(&ring, &[false; 2]);
        assert_eq!((order, cut), (vec![0, 1], vec![true, true]));
    }

    /// Relations of every look: a band, an ER type, a dashed line, a type with a width and colours, and a fan of two
    /// relations without labels under a shared one.
    const LOOKS: &str = concat!(
        r##"{"title":"Looks","types":{"haul":{"legend":"Haul","band":12},"wide":{"legend":"Wide","width":3,"color":"#2563eb","color_dark":"#60a5fa"}},"##,
        r#""nodes":[{"id":"gate","name":"Gate"},{"id":"desk","name":"Desk"},{"id":"vault","name":"Vault","type":"database"},"#,
        r#"{"id":"relay","name":"Relay"},{"id":"store","name":"Store"}],"fans":[{"id":"out","label":"hands over"}],"#,
        r#""relations":[{"from":"gate","to":"desk","type":"haul"},{"from":"vault","to":"desk","type":"er-1-0n"},"#,
        r#"{"from":"gate","to":"relay","line":"dashed"},{"from":"desk","to":"relay","type":"wide"},"#,
        r#"{"from":"relay","to":"store","fan":"out"},{"from":"relay","to":"vault","fan":"out"}]}"#
    );

    #[test]
    fn a_connector_takes_the_look_of_its_type() {
        let mut settings = Settings::for_tests();
        let spec = crate::spec::spec_of_bytes(LOOKS.as_bytes().to_vec(), &[]).unwrap().spec;
        settings.render.node_types = crate::looks::merged_types(&settings.render.node_types, &spec, std::path::Path::new(".")).unwrap();
        let geometry = architecture_of(LOOKS, &settings);
        let cells = read_cells(&block(&geometry, &IconFolder::new(None), &settings));
        let connector = |id: &str| cells.iter().find(|cell| cell.get("id").as_deref() == Some(id)).unwrap().style();
        let size = |name: &str, width: f64| number(looks::head(name).unwrap().drawio_size() * width);
        let er = connector("relation:vault>desk#1");
        assert_eq!((er["startArrow"].as_str(), er["endArrow"].as_str()), ("ERmandOne", "ERzeroToMany"));
        let width = crate::looks::RELATION_WIDTH;
        assert_eq!((er["startSize"].clone(), er["endSize"].clone()), (size("er-mandatory-one", width), size("er-zero-many", width)));
        let band = connector("relation:gate>desk#1");
        assert_eq!(band["shape"], "flexArrow");
        assert_eq!(band["width"], number(12.0 + crate::looks::BAND_OUTLINE));
        assert_eq!((band["startArrow"].as_str(), band["endArrow"].as_str()), ("none", "block"));
        assert!(!band.contains_key("jumpStyle"));
        assert_eq!(connector("relation:gate>relay#1")["dashed"], "1");
        let wide = connector("relation:desk>relay#1");
        assert_eq!((wide["strokeWidth"].as_str(), wide["strokeColor"].as_str()), ("3", "light-dark(#2563eb,#60a5fa)"));
        assert_eq!((wide["endArrow"].as_str(), wide["endSize"].clone()), ("classic", size("classic", 3.0)));
        // Every relation of the picture is drawn: the bands come first, before the lines.
        let relations = cells.iter().filter(|cell| cell.get("edge").is_some() && cell.get("parent").as_deref() == Some(LAYER_ID));
        let kinds: Vec<bool> = relations.map(|cell| cell.style().contains_key("shape")).collect();
        assert_eq!(kinds, [true, false, false, false, false, false]);
        // The shared label of the fan stands on one of its relations.
        let fan: Vec<String> = cells.iter().filter(|cell| cell.get("genetic_fan").is_some()).map(|cell| cell.get("label").unwrap()).collect();
        assert_eq!(fan.len(), 2);
        assert_eq!(fan.iter().filter(|label| !label.is_empty()).collect::<Vec<_>>(), ["hands over"]);
    }

    #[test]
    fn a_hint_is_its_plain_text() {
        assert_eq!(hint_text("one <b>two</b>\nthree\n\n&four"), "one two three\n&amp;four");
        let card = "<h4>Repair</h4><dl><dt>Task</dt><dd><code>ABC-1</code></dd></dl><ul><li>a &lt; b</li></ul><table><tr><td>1</td><td>2</td></tr></table>";
        assert_eq!(hint_text(card), "Repair\nTask: ABC-1\n• a &lt; b\n1 | 2");
    }

    /// A lit diagram with shadows: a node with a brand icon and a tag, a dashed node, a node of no type, a relation of a
    /// type with a look; its legend has the types, the relation type and the tag.
    const LIT: &str = concat!(
        r##"{"title":"Lit","style":{"face":"lit","shadow":"on"},"types":{"wide":{"legend":"Wide","width":3,"color":"#2563eb"}},"##,
        r#""tags":[{"id":"pub","label":"public","description":"open to all"}],"#,
        r#""nodes":[{"id":"gate","name":"Gate","type":"frontend","icon":"react","tags":["pub"]},"#,
        r#"{"id":"desk","name":"Desk","type":"backend","line":"dashed"},{"id":"store","name":"Store"}],"#,
        r#""relations":[{"from":"gate","to":"desk","type":"wide"},{"from":"desk","to":"store"}]}"#
    );

    /// The cells of the block of a spec whose types are merged into the settings, as the engine merges them.
    fn cells_of(spec: &str) -> Vec<ReadCell> {
        let mut settings = Settings::for_tests();
        let loaded = crate::spec::spec_of_bytes(spec.as_bytes().to_vec(), &[]).unwrap().spec;
        settings.render.node_types = crate::looks::merged_types(&settings.render.node_types, &loaded, std::path::Path::new(".")).unwrap();
        let geometry = architecture_of(spec, &settings);
        read_cells(&block(&geometry, &IconFolder::new(None), &settings))
    }

    #[test]
    fn every_text_names_the_font_stack_and_no_source() {
        let cells = cells_of(LIT);
        let texts: Vec<&ReadCell> = cells.iter().filter(|cell| cell.style().contains_key("fontSize")).collect();
        assert!(texts.len() > 3);
        for cell in texts {
            assert_eq!(cell.style()["fontFamily"], "JetBrains Mono,Menlo,Consolas,monospace");
            assert!(!cell.style().contains_key("fontSource"));
        }
    }

    #[test]
    fn a_lit_node_has_a_gradient_and_a_shadow_and_a_dashed_one_neither() {
        let cells = cells_of(LIT);
        let node = |id: &str| cells.iter().find(|cell| cell.get("id").as_deref() == Some(id)).unwrap().style();
        for id in ["node:gate", "node:store"] {
            let style = node(id);
            assert_eq!((style["gradientDirection"].as_str(), style["shadow"].as_str()), ("north", "1"), "{id}");
            // The wash at the top is lighter than the shade at the foot, in the light theme.
            let light = |key: &str| style[key].trim_start_matches("light-dark(").split(',').next().unwrap().to_string();
            assert!(light("gradientColor") > light("fillColor"), "{id}");
            // The shadow is cast in the light theme only, as in the picture.
            assert!(style["shadowColor"].starts_with("light-dark(#") && style["shadowColor"].ends_with(",transparent)"), "{id}");
        }
        let dashed = node("node:desk");
        assert!(!dashed.contains_key("gradientColor") && !dashed.contains_key("shadow"));
    }

    #[test]
    fn the_parts_of_a_node_are_images_inside_it_and_the_lines_end_on_the_node() {
        let cells = cells_of(LIT);
        let part = |id: &str| cells.iter().find(|cell| cell.get("id").as_deref() == Some(id));
        for (id, node) in [("node:gate/icon", "node:gate"), ("node:gate/brand", "node:gate"), ("node:store/icon", "node:store")] {
            let cell = part(id).unwrap_or_else(|| panic!("{id}"));
            assert_eq!(cell.get("parent").as_deref(), Some(node));
            let style = cell.style();
            assert_eq!((style["shape"].as_str(), style["part"].as_str(), style["connectable"].as_str()), ("image", "1", "0"));
            // draw.io draws an image whose address says `;base64` as a broken one.
            let image = &style["image"];
            assert!(image.starts_with("data:image/svg+xml,") && !image.contains(";base64"), "{image}");
            let markup = String::from_utf8(crate::project::base64_decode(&image["data:image/svg+xml,".len()..]).unwrap()).unwrap();
            assert!(markup.starts_with("<svg xmlns=") && markup.ends_with("</svg>"), "{markup}");
        }
        // The type icon is drawn in the colour of its type in each theme.
        let icon = part("node:gate/icon").unwrap().style()["image"].clone();
        let markup = String::from_utf8(crate::project::base64_decode(&icon["data:image/svg+xml,".len()..]).unwrap()).unwrap();
        assert!(markup.contains("prefers-color-scheme: dark") && !markup.contains("var(--"), "{markup}");
        assert!(part("node:desk/brand").is_none());
        let node = part("node:gate").unwrap().style();
        assert_eq!((node["container"].as_str(), node["collapsible"].as_str()), ("1", "0"));
        for connector in cells.iter().filter(|cell| cell.get("edge").is_some() && cell.get("parent").as_deref() == Some(LAYER_ID)) {
            for end in ["source", "target"] {
                assert!(!connector.get(end).unwrap().contains('/'), "a line ends on a node, not on a part");
            }
        }
    }

    #[test]
    fn the_legend_is_one_group_written_last() {
        let cells = cells_of(LIT);
        let groups: Vec<&ReadCell> = cells.iter().filter(|cell| attribute(&cell.cell, "style").is_some_and(|style| style.starts_with("group;"))).collect();
        assert_eq!(groups.len(), 1);
        let at = cells.iter().position(|cell| cell.get("id").as_deref() == Some("legend")).unwrap();
        assert!(cells[at + 1..].iter().all(|cell| cell.get("parent").as_deref() == Some("legend")));
        let id = |id: &str| cells.iter().find(|cell| cell.get("id").as_deref() == Some(id));
        for part in ["legend/title", "legend/frontend", "legend/frontend/swatch", "legend/wide", "legend/wide/line", "legend/tag:pub", "legend/tag:pub/meaning"] {
            assert!(id(part).is_some(), "{part} in {:?}", cells.iter().map(|cell| cell.get("id")).collect::<Vec<_>>());
        }
        // The sample line touches no shape: its ends are points of its own, and it has the heads of its type.
        let line = id("legend/wide/line").unwrap();
        assert!(line.get("source").is_none() && line.inside.contains(r#"as="sourcePoint""#) && line.inside.contains(r#"as="targetPoint""#));
        assert_eq!(line.style()["strokeWidth"], "3");
    }

    /// A frame inside a frame, a node in each and one outside.
    const NESTED: &str = concat!(
        r#"{"title":"Nested","nodes":[{"id":"gate","name":"Gate","type":"frontend"},{"id":"desk","name":"Desk","type":"backend"},"#,
        r#"{"id":"store","name":"Store","type":"database"}],"containers":[{"id":"yard","label":"Yard","href":"https://example.com/yard","contains":["desk","vault"]},"#,
        r#"{"id":"vault","label":"Vault","type":"database","line":"dotted","contains":["store"]}],"#,
        r#""relations":[{"from":"gate","to":"desk","label":"books"},{"from":"desk","to":"store"}]}"#
    );

    /// The cell of an id among the cells of a block.
    fn cell<'a>(cells: &'a [ReadCell], id: &str) -> &'a ReadCell {
        cells.iter().find(|cell| cell.get("id").as_deref() == Some(id)).unwrap_or_else(|| panic!("{id}"))
    }

    #[test]
    fn a_nested_container_gives_two_frames_the_outer_first_each_holding_its_own() {
        let settings = Settings::for_tests();
        let geometry = architecture_of(NESTED, &settings);
        let cells = read_cells(&block(&geometry, &IconFolder::new(None), &settings));
        let frames: Vec<String> = cells.iter().filter(|cell| cell.get(KIND_MARK).as_deref() == Some("frame")).map(|cell| cell.get("id").unwrap()).collect();
        assert_eq!(frames, ["frame:yard", "frame:vault"]);
        let [yard, vault] = ["yard", "vault"].map(|id| geometry.frames.iter().find(|frame| frame.id == id).unwrap());
        let outer = cell(&cells, "frame:yard");
        assert_eq!((outer.get("parent").as_deref(), outer.get(LINK).as_deref()), (Some(LAYER_ID), Some("https://example.com/yard")));
        assert_eq!((outer.style()["container"].as_str(), outer.style()["collapsible"].as_str()), ("1", "0"));
        // A frame takes what is dropped on it: it keeps draw.io's default.
        assert!(!outer.style().contains_key("dropTarget"));
        let inner = cell(&cells, "frame:vault");
        assert_eq!(inner.get("parent").as_deref(), Some("frame:yard"));
        assert_eq!((inner.get("genetic_type").as_deref(), inner.style()["dashed"].as_str()), (Some("database"), "1"));
        assert_eq!([inner.number("x"), inner.number("y")], [vault.x - yard.x, vault.y - yard.y].map(|value| number(value).parse::<f64>().unwrap()));
        assert_eq!(cell(&cells, "frame:vault/icon").get("parent").as_deref(), Some("frame:vault"));
        // Each node is a cell of its innermost frame, its place relative to it; a node outside every frame is on the layer.
        let place = |id: &str| geometry.nodes.iter().find(|node| node.id == id).unwrap();
        for (id, parent, origin) in [("desk", "frame:yard", [yard.x, yard.y]), ("store", "frame:vault", [vault.x, vault.y]), ("gate", LAYER_ID, [0.0, 0.0])] {
            let node = cell(&cells, &format!("node:{id}"));
            assert_eq!(node.get("parent").as_deref(), Some(parent), "{id}");
            let expected = [place(id).x - origin[0], place(id).y - origin[1]].map(|value| number(value).parse::<f64>().unwrap());
            assert_eq!([node.number("x"), node.number("y")], expected, "{id}");
        }
        // The connectors stay on the layer with their bends where the picture has them; no cell is a group but the legend.
        assert!(cells.iter().filter(|cell| cell.get("edge").is_some()).all(|cell| cell.get("parent").as_deref() == Some(LAYER_ID)));
        let groups = cells.iter().filter(|cell| attribute(&cell.cell, "style").is_some_and(|style| style.starts_with("group;"))).count();
        assert!(groups <= 1 && cells.iter().all(|cell| !attribute(&cell.cell, "style").is_some_and(|style| style.starts_with("group;")) || cell.get("id").as_deref() == Some("legend")));
        // A parent precedes its children.
        let mut seen = BTreeSet::new();
        for cell in &cells {
            if let Some(parent) = cell.get("parent") {
                assert!(seen.contains(&parent), "{} before its parent {parent}", cell.get("id").unwrap());
            }
            seen.insert(cell.get("id").unwrap());
        }
    }

    /// Three rows of the grid drawn as frames, a node in each.
    const LANES: &str = concat!(
        r#"{"title":"Lanes","grid":{"rows":[{"id":"crew","label":"Crew"},{"id":"port","label":"2. Port","type":"security"},{"id":"ledger","label":"Ledger","line":"dotted"}]},"#,
        r#""nodes":[{"id":"pilot","name":"Pilot","row":"crew"},{"id":"berth","name":"Berth","row":"port"},{"id":"books","name":"Books","row":"ledger"}],"#,
        r#""relations":[{"from":"pilot","to":"berth"},{"from":"berth","to":"books"}]}"#
    );

    #[test]
    fn the_lanes_of_a_grid_are_frames_of_rows_that_share_their_borders_once() {
        let settings = Settings::for_tests();
        let geometry = architecture_of(LANES, &settings);
        let cells = read_cells(&block(&geometry, &IconFolder::new(None), &settings));
        let lanes: Vec<&ReadCell> = cells.iter().filter(|cell| cell.get(KIND_MARK).as_deref() == Some("frame")).collect();
        assert_eq!(lanes.len(), 3);
        assert!(lanes.iter().all(|lane| lane.get("genetic_band").as_deref() == Some("row")));
        // The number of a numbered title stays in its text.
        assert_eq!(cell(&cells, "frame:port").get("label").as_deref(), Some("2. Port"));
        // A lane leaves out the side it shares; the later lane draws the shared border as its line, over both faces.
        let middle = cell(&cells, "frame:port").style();
        assert_eq!((middle["shape"].as_str(), middle["top"].as_str(), middle["bottom"].as_str(), middle["left"].as_str()), ("partialRectangle", "0", "0", "1"));
        let crew = cell(&cells, "frame:port/divider:top");
        assert_eq!((crew.get("parent").as_deref(), crew.style()["shape"].as_str(), crew.style()["dashed"].as_str()), (Some("frame:port"), "line", "1"));
        // The line is as wide as the picture's and straddles the border: half of it on either face.
        assert_eq!((crew.number("y"), crew.number("height")), (-crate::drawing::svg::FRAME_BORDER_WIDTH / 2.0, crate::drawing::svg::FRAME_BORDER_WIDTH));
        // The border of a band with a line of its own takes its line: dotted, a dash as long as the line is wide.
        let port = cell(&cells, "frame:ledger/divider:top").style();
        assert_eq!(port["dashPattern"].split(' ').next(), Some(port["strokeWidth"].as_str()));
        assert_eq!(cell(&cells, "node:berth").get("parent").as_deref(), Some("frame:port"));
        assert!(cells.iter().all(|cell| cell.get(KIND_MARK).as_deref() != Some("grid")));
    }

    /// A grid drawn as a table: two rows, two columns, a typed column.
    const TABLE: &str = concat!(
        r#"{"title":"Table","grid":{"rows":[{"id":"crew","label":"Crew"},{"id":"port","label":"Port","description":"the berths"}],"#,
        r#""columns":[{"id":"arrive","label":"1. Arrive"},{"id":"check","label":"Check","type":"security"}],"border":"dashed"},"#,
        r#""nodes":[{"id":"pilot","name":"Pilot","row":"crew","column":"arrive"},{"id":"berth","name":"Berth","row":"port","column":"check"}],"#,
        r#""relations":[{"from":"pilot","to":"berth"}]}"#
    );

    #[test]
    fn a_grid_drawn_as_a_table_is_a_general_table_with_its_titles_and_tints() {
        let settings = Settings::for_tests();
        let geometry = architecture_of(TABLE, &settings);
        let cells = read_cells(&block(&geometry, &IconFolder::new(None), &settings));
        let table = cell(&cells, "grid");
        let style = table.style();
        assert_eq!((style["shape"].as_str(), style["rowLines"].as_str(), style["columnLines"].as_str()), ("table", "0", "0"));
        // The table comes before every frame and node; its cells are not frames, and the nodes lie on the layer.
        // After the root cell and the layer.
        assert_eq!(cells.iter().position(|cell| cell.get("id").as_deref() == Some("grid")), Some(2));
        assert!(cells.iter().all(|cell| cell.get(KIND_MARK).as_deref() != Some("frame")));
        assert!(["node:pilot", "node:berth"].iter().all(|id| cell(&cells, id).get("parent").as_deref() == Some(LAYER_ID)));
        // A row of titles and two rows of cells; each title in its cell, with its band and its number as text.
        let rows: Vec<&ReadCell> = cells.iter().filter(|cell| cell.get("parent").as_deref() == Some("grid")).collect();
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|row| row.style()["shape"] == "tableRow"));
        // The line between the rows of cells is dashed, the border of the strip of the titles solid.
        assert_eq!((rows[1].style()["top"].as_str(), rows[1].style().get("dashed")), ("1", None));
        assert_eq!((rows[2].style()["top"].as_str(), rows[2].style()["dashed"].as_str()), ("1", "1"));
        let arrive = cell(&cells, "grid/title:arrive");
        assert_eq!((arrive.get("genetic_band").as_deref(), arrive.get("parent").as_deref()), (Some("column"), Some("grid/row:0")));
        assert!(arrive.get("label").unwrap().contains("1. Arrive"));
        let port = cell(&cells, "grid/title:port");
        assert_eq!(port.get("genetic_band").as_deref(), Some("row"));
        assert!(port.get("label").unwrap().contains("the berths"));
        assert_eq!(cell(&cells, "grid/title:check/icon").get("parent").as_deref(), Some("grid/title:check"));
        // The typed column is tinted in every row: its cells have a fill, the others none.
        let check_column = |row: usize| cells.iter().filter(|cell| cell.get("parent").as_deref() == Some(&format!("grid/row:{row}"))).nth(2).unwrap().style()["fillColor"].clone();
        assert!((0..3).all(|row| check_column(row) != "none"));
        assert_eq!(cell(&cells, "grid/cell:1,1").style()["fillColor"], "none");
    }

    /// A table of two rows and two columns, the line between the columns dotted, with an area across the row of the
    /// port, dashed and typed.
    const AREAS: &str = concat!(
        r#"{"title":"Areas","grid":{"rows":[{"id":"crew","label":"Crew"},{"id":"port","label":"Port"}],"#,
        r#""columns":[{"id":"arrive","label":"Arrive"},{"id":"check","label":"Check","line":"dotted"}],"#,
        r#""area_map":[". .","dock dock"],"areas":[{"id":"dock","label":"Dock","type":"security","line":"dashed"}]},"#,
        r#""nodes":[{"id":"pilot","name":"Pilot","row":"crew","column":"arrive"},{"id":"guard","name":"Guard","row":"crew","column":"check"},{"id":"berth","name":"Berth","area":"dock"}],"#,
        r#""relations":[{"from":"pilot","to":"berth"}]}"#
    );

    #[test]
    fn an_area_of_a_grid_table_is_its_cells_without_the_lines_inside_with_its_title_on_the_first() {
        let settings = Settings::for_tests();
        let geometry = architecture_of(AREAS, &settings);
        let cells = read_cells(&block(&geometry, &IconFolder::new(None), &settings));
        // The lines between the rows move from the rows onto their cells.
        assert!(cells.iter().filter(|cell| cell.get(KIND_MARK).as_deref() == Some("grid-row")).all(|row| row.style()["top"] == "0"));
        assert_eq!(cell(&cells, "grid/cell:1,2").style()["top"], "1");
        // The first cell of the area: the border above it in the area's line, its tint; no line inside the area.
        let first = cell(&cells, "grid/cell:2,1").style();
        assert_eq!((first["top"].as_str(), first["dashed"].as_str()), ("1", "1"));
        assert_ne!(first["fillColor"], "none");
        // Its title lies over the table after it, from its first cell to the right edge of the table.
        let dock = cell(&cells, "grid/title:dock");
        assert_eq!((dock.get("genetic_band").as_deref(), dock.get("parent").as_deref()), (Some("area"), Some(LAYER_ID)));
        let grid = geometry.grid.as_ref().unwrap();
        assert_eq!(dock.number("x") + dock.number("width"), grid.x + grid.width);
        assert!(cells.iter().position(|cell| cell.get("id").as_deref() == Some("grid/title:dock")) > cells.iter().position(|cell| cell.get("id").as_deref() == Some("grid/cell:2,2")));
        assert_eq!(cell(&cells, "grid/cell:2,2").style()["left"], "0");
        // A side in another line than the top of its cell is a line of its own.
        assert_eq!(cell(&cells, "grid/cell:1,2").style()["left"], "0");
        assert_eq!(cell(&cells, "grid/cell:1,2/divider:left").style()["dashed"], "1");
    }

    #[test]
    fn a_label_on_a_grid_table_stands_on_the_face_of_the_cell_under_it() {
        let settings = Settings::for_tests();
        let labelled = TABLE.replace(r#"{"from":"pilot","to":"berth"}"#, r#"{"from":"pilot","to":"berth","label":"moors"}"#);
        let geometry = architecture_of(&labelled, &settings);
        let cells = read_cells(&block(&geometry, &IconFolder::new(None), &settings));
        let ground = cells.iter().find(|cell| cell.get("genetic_from").as_deref() == Some("pilot")).unwrap().style()["labelBackgroundColor"].clone();
        // Not draw.io's page: the face of the table, or of a tinted cell of it.
        let faces: Vec<String> = cells.iter().filter(|cell| cell.get("id").is_some_and(|id| id.starts_with("grid"))).filter_map(|cell| cell.style().remove("fillColor")).collect();
        assert!(ground != "default" && faces.contains(&ground), "{ground} not in {faces:?}");
    }

    #[test]
    fn a_cell_with_marks_has_an_empty_tooltip_unless_it_has_its_own() {
        let cells = cells_of(LIT);
        for cell in cells.iter().filter(|cell| attribute(&cell.object, KIND_MARK).is_some()) {
            assert!(cell.get(TOOLTIP).is_some(), "{}", cell.get("id").unwrap());
        }
        let cells = cells_of(THREE);
        let hinted = cells.iter().find(|cell| cell.get("genetic_to").as_deref() == Some("store") && cell.get("genetic_from").as_deref() == Some("desk")).unwrap();
        assert!(hinted.get(TOOLTIP).unwrap().contains("Answers slowly."));
    }

    /// A node with a table and a tag, a node with children — one typed with a brand icon, one linked —, a frame around
    /// both with a labelled relation inside it, and a node outside with a labelled relation to it.
    const CONTENT: &str = concat!(
        r#"{"title":"Content","tags":[{"id":"pub","label":"public"}],"#,
        r#""nodes":[{"id":"ships","name":"Ships","type":"table","table":[["<b>id</b>","uuid"],["name","text"]],"tags":["pub"]},"#,
        r#"{"id":"cargo","name":"Cargo","type":"backend","children":[{"name":"Cranes","description":"lift","type":"api","icon":"go"},"#,
        r#"{"name":"Trim","href":"https://example.com/trim"}]},{"id":"gate","name":"Gate"}],"#,
        r#""containers":[{"id":"yard","label":"Yard","type":"database","contains":["ships","cargo"]}],"#,
        r#""relations":[{"from":"cargo","to":"ships","label":"files"},{"from":"gate","to":"cargo","label":"opens"}]}"#
    );

    #[test]
    fn a_table_children_and_tags_are_parts_of_their_node() {
        let cells = cells_of(CONTENT);
        let parent = |id: &str| cell(&cells, id).get("parent").unwrap_or_default();
        // Every part is a cell of its node, marked with it, taken with it and connected to by no line.
        for (id, kind) in [("node:ships/table", "table"), ("node:cargo/child:1", "child"), ("node:cargo/child:2", "child"), ("node:ships/tag:pub", "tag")] {
            let part = cell(&cells, id);
            let node = id.split('/').next().unwrap();
            assert_eq!((parent(id).as_str(), part.get(KIND_MARK).as_deref()), (node, Some(kind)), "{id}");
            assert_eq!(part.get("genetic_node").as_deref(), Some(&node["node:".len()..]), "{id}");
            assert_eq!((part.style()["part"].as_str(), part.style()["connectable"].as_str()), ("1", "0"), "{id}");
        }
        // The table: one text, its label an HTML table — a row per row, a cell per column, `<b>` kept bold, a column per
        // column of the picture —, no cell inside it.
        let table = cell(&cells, "node:ships/table");
        let label = table.get("label").unwrap();
        assert_eq!((label.matches("<tr>").count(), label.matches("<td").count(), label.matches("<col ").count()), (2, 4, 2));
        assert!(label.contains("<b>id</b>") && label.contains("<td>text</td>"));
        assert!(cells.iter().all(|cell| cell.get("parent").as_deref() != Some("node:ships/table")));
        // The rule under the top block is the top side of the text, at the opacity of the picture.
        let style = table.style();
        assert_eq!((style["shape"].as_str(), style["top"].as_str(), style["bottom"].as_str()), ("partialRectangle", "1", "0"));
        assert_eq!((style["strokeOpacity"].as_str(), style["fillColor"].as_str()), ("45", "none"));
        // The first column in the colour of the name, the others muted.
        assert!(label.contains(&format!(r#"<td style="color:{}"><b>id</b>"#, themed(TEXT))));
        assert_eq!(style["fontColor"], themed(TEXT_MUTED));
        // A child: its fill and border, its texts as one label, its link, its marks as images inside it.
        let cranes = cell(&cells, "node:cargo/child:1");
        assert!(cranes.get("label").unwrap().contains("Cranes") && cranes.get("label").unwrap().contains("lift"));
        assert_eq!(cranes.get("genetic_type").as_deref(), Some("api"));
        assert!(is_colour(&cranes.style()["fillColor"]) && cranes.style()["fillColor"].starts_with("light-dark("));
        for image in ["node:cargo/child:1/icon", "node:cargo/child:1/brand"] {
            assert_eq!((parent(image).as_str(), cell(&cells, image).style()["shape"].as_str()), ("node:cargo/child:1", "image"));
        }
        assert!(cells.iter().all(|cell| !cell.get("id").unwrap_or_default().starts_with("node:cargo/child:2/")));
        assert_eq!(cell(&cells, "node:cargo/child:2").get(LINK).as_deref(), Some("https://example.com/trim"));
        // A tag: its plate in the tag's colours per theme, its label.
        let tag = cell(&cells, "node:ships/tag:pub");
        assert_eq!((tag.get("genetic_tag").as_deref(), tag.get("label").as_deref()), (Some("pub"), Some("public")));
        assert!(tag.style()["fillColor"].starts_with("light-dark(") && tag.style()["fontColor"].starts_with("light-dark("));
    }

    #[test]
    fn a_label_inside_a_frame_stands_on_its_face_and_one_outside_on_the_page() {
        let cells = cells_of(CONTENT);
        let label_ground = |from: &str| cells.iter().find(|cell| cell.get("genetic_from").as_deref() == Some(from)).unwrap().style()["labelBackgroundColor"].clone();
        let face = cell(&cells, "frame:yard").style()["fillColor"].clone();
        assert_eq!(label_ground("cargo"), face);
        assert_eq!(label_ground("gate"), "default");
    }

    #[test]
    fn every_text_of_a_node_with_content_names_the_font_stack() {
        let cells = cells_of(CONTENT);
        let texts: Vec<&ReadCell> = cells.iter().filter(|cell| cell.style().contains_key("fontSize")).collect();
        assert!(texts.len() > 8);
        assert!(texts.iter().all(|cell| cell.style()["fontFamily"] == FONT_FAMILY), "{:?}", texts.iter().map(|cell| cell.get("id")).collect::<Vec<_>>());
    }

    /// A sequence of typed participants, one with a brand icon and a tag, and a block of steps around a labelled step.
    const TYPED_SEQUENCE: &str = concat!(
        r#"{"kind":"sequence","title":"Typed","tags":[{"id":"pub","label":"public"}],"#,
        r#""nodes":[{"id":"gate","name":"Gate","type":"frontend","icon":"react","tags":["pub"]},{"id":"desk","name":"Desk","type":"backend"}],"#,
        r#""containers":[{"id":"busy","label":"loop: while busy","type":"condition","contains":["ask"]}],"#,
        r#""relations":[{"id":"ask","from":"gate","to":"desk","label":"asks"},{"from":"desk","to":"gate","label":"tells"}]}"#
    );

    /// The cells of the block of a sequence spec.
    fn sequence_cells_of(spec: &str) -> Vec<ReadCell> {
        let settings = Settings::for_tests();
        let loaded = crate::spec::spec_of_bytes(spec.as_bytes().to_vec(), &[]).unwrap();
        let sizes = crate::kinds::sequence::sequence_sizes(&loaded.spec, &settings);
        let geometry = crate::kinds::sequence::build_sequence(&loaded.spec, &loaded.spec_hash, &sizes, &settings).unwrap();
        read_cells(&block(&geometry, &IconFolder::new(None), &settings))
    }

    #[test]
    fn a_sequence_has_its_legend_its_participants_their_parts_and_every_text_the_font() {
        let cells = sequence_cells_of(TYPED_SEQUENCE);
        let legend = cells.iter().position(|cell| cell.get("id").as_deref() == Some("legend")).expect("the legend of a sequence");
        assert!(cells[legend + 1..].iter().all(|cell| cell.get("parent").as_deref() == Some("legend")));
        // The box of a participant keeps its group; its parts are inside the box.
        assert_eq!(cell(&cells, "node:gate").get("parent").as_deref(), Some("participant:gate"));
        for part in ["node:gate/icon", "node:gate/brand", "node:gate/tag:pub"] {
            assert_eq!(cell(&cells, part).get("parent").as_deref(), Some("node:gate"), "{part}");
        }
        // The label of a step in a block stands on the face of the block; one outside on the page.
        let ground = |id: &str| cells.iter().find(|cell| cell.get(ID_MARK).as_deref() == Some(id)).unwrap().style()["labelBackgroundColor"].clone();
        assert!(ground("ask").starts_with("light-dark("), "{}", ground("ask"));
        let other = cells.iter().find(|cell| cell.get("genetic_from").as_deref() == Some("desk")).unwrap();
        assert_eq!(other.style()["labelBackgroundColor"], "default");
        let texts: Vec<&ReadCell> = cells.iter().filter(|cell| cell.style().contains_key("fontSize")).collect();
        assert!(texts.len() > 4 && texts.iter().all(|cell| cell.style()["fontFamily"] == FONT_FAMILY));
    }

    /// A Gantt chart of two typed works, a milestone and a dependency.
    const TYPED_GANTT: &str = concat!(
        r#"{"kind":"gantt","title":"Works","scale":[{"start":"2034-01-01","end":"2034-04-30","unit":"months"}],"today":"2034-02-15","#,
        r#""nodes":[{"id":"dredge","name":"Dredge","start":"2034-01-09","end":"2034-02-20","type":"on-track"},"#,
        r#"{"id":"crane","name":"Crane","start":"2034-02-21","end":"2034-03-30","type":"off-track"},{"id":"open","name":"Open","start":"2034-04-10"}],"#,
        r#""relations":[{"from":"crane","to":"open"}]}"#
    );

    #[test]
    fn a_gantt_chart_has_its_legend_and_every_text_the_font() {
        let settings = Settings::for_tests();
        let loaded = crate::spec::spec_of_bytes(TYPED_GANTT.as_bytes().to_vec(), &[]).unwrap();
        let geometry = crate::kinds::gantt::build_gantt(&loaded.spec, &loaded.spec_hash, &settings, crate::kinds::gantt::today_utc()).unwrap().0;
        assert!(geometry.legend.is_some());
        let cells = read_cells(&block(&geometry, &IconFolder::new(None), &settings));
        assert!(cells.iter().any(|cell| cell.get("id").as_deref() == Some("legend")));
        let texts: Vec<&ReadCell> = cells.iter().filter(|cell| cell.style().contains_key("fontSize")).collect();
        assert!(texts.len() > 4 && texts.iter().all(|cell| cell.style()["fontFamily"] == FONT_FAMILY));
    }

    /// A spec with all the block leaves out of an architecture: signals on a moving picture, a numbered label, the
    /// volume of a node, the corners of a node and a child, a fan of bands; and a hint, which it keeps.
    const LEFT_OUT: &str = concat!(
        r#"{"title":"Left out","style":{"animation":"on"},"types":{"haul":{"legend":"Haul","band":12}},"#,
        r#""nodes":[{"id":"gate","name":"Gate","style":{"volume":"stack"},"corner":"auto"},"#,
        r#"{"id":"desk","name":"Desk","children":[{"name":"Till","corner":"empty"}]},{"id":"store","name":"Store"}],"#,
        r#""relations":[{"from":"gate","to":"desk","label":"1. books","signal":"booking","hint":"Why."},"#,
        r#"{"from":"store","to":"gate","type":"haul"},{"from":"store","to":"desk","type":"haul"}]}"#
    );

    #[test]
    fn the_note_names_what_the_block_leaves_out_in_a_fixed_order() {
        let settings = Settings::for_tests();
        assert_eq!(left_out(&architecture(&settings)), Vec::<String>::new());
        assert_eq!(left_out_note(&[]), None);
        let mut typed = Settings::for_tests();
        let loaded = crate::spec::spec_of_bytes(LEFT_OUT.as_bytes().to_vec(), &[]).unwrap().spec;
        typed.render.node_types = crate::looks::merged_types(&typed.render.node_types, &loaded, std::path::Path::new(".")).unwrap();
        let mut geometry = architecture_of(LEFT_OUT, &typed);
        // The two bands leave one point of their node: the picture draws them as one shape.
        let start = geometry.edges[1].points[0];
        geometry.edges[2].points[0] = start;
        let parts = left_out(&geometry);
        assert_eq!(
            left_out_note(&parts).as_deref(),
            Some(
                "note: draw.io: left out — signals, animation, number plates, the volume of 1 node, \
                 the corner of 1 node and 1 child, the joined outline of a fan of bands"
            )
        );
        // A Gantt chart that fixes no today moves its line to the reader's day; one that fixes it does not.
        let gantt = |spec: &str| {
            let loaded = crate::spec::spec_of_bytes(spec.as_bytes().to_vec(), &[]).unwrap();
            crate::kinds::gantt::build_gantt(&loaded.spec, &loaded.spec_hash, &settings, crate::kinds::gantt::today_utc()).unwrap().0
        };
        // Its bars are plain rectangles and its today line has no triangles at its ends.
        let fixed = ["the shaped ends of 2 bars", "the marks of the today line"];
        assert_eq!(left_out(&gantt(TYPED_GANTT)), fixed);
        let moving = TYPED_GANTT.replace(r#""today":"2034-02-15","#, "");
        // Today lies out of the scale: the line is not drawn, and the picture moves it to the reader's day.
        assert_eq!(left_out(&gantt(&moving)), [fixed[0], "the moving today line"]);
        // The bands of a grid drawn as lanes share their sides: their outer corners are square.
        assert_eq!(left_out(&architecture_of(LANES, &settings)), ["number plates", "the rounded corners of the lanes"]);
    }

    #[test]
    fn every_cell_of_the_block_has_a_kind_and_every_line_is_a_relation_or_a_legend_sample() {
        let settings = Settings::for_tests();
        let gantt = {
            let loaded = crate::spec::spec_of_bytes(TYPED_GANTT.as_bytes().to_vec(), &[]).unwrap();
            let geometry = crate::kinds::gantt::build_gantt(&loaded.spec, &loaded.spec_hash, &settings, crate::kinds::gantt::today_utc()).unwrap().0;
            read_cells(&block(&geometry, &IconFolder::new(None), &settings))
        };
        let blocks = [ARCHITECTURE, THREE, LOOKS, LIT, NESTED, LANES, TABLE, CONTENT, LEFT_OUT]
            .into_iter()
            .map(cells_of)
            .chain([SEQUENCE, TYPED_SEQUENCE].into_iter().map(sequence_cells_of))
            .chain([gantt]);
        let mut kinds = BTreeSet::new();
        let mut loose = Vec::new();
        for cells in blocks {
            let parents: HashMap<String, String> =
                cells.iter().filter_map(|cell| Some((cell.get("id")?, cell.get("parent")?))).collect();
            let in_legend = |id: &str| {
                let mut at = id.to_string();
                while let Some(parent) = parents.get(&at) {
                    if parent == "legend" {
                        return true;
                    }
                    at = parent.clone();
                }
                false
            };
            for cell in &cells {
                let id = cell.get("id").unwrap();
                if id == ROOT_ID || id == LAYER_ID {
                    continue;
                }
                let Some(kind) = cell.get(KIND_MARK).filter(|kind| !kind.is_empty()) else {
                    loose.push(id);
                    continue;
                };
                kinds.insert(kind.clone());
                if cell.get("edge").as_deref() == Some("1") && !in_legend(&id) {
                    assert_eq!(kind, "relation", "{id}: a line that draws no relation");
                    assert!(cell.get("source").is_some() && cell.get("target").is_some(), "{id}: a relation not attached at both ends");
                }
            }
        }
        assert!(loose.is_empty(), "cells without {KIND_MARK}: {loose:?}");
        for kind in ["node", "relation", "frame", "legend"] {
            assert!(kinds.contains(kind), "{kind} among {kinds:?}");
        }
    }

    /// Three participants, a self-step, a block of two steps and a reply.
    const DOCK_SEQUENCE: &str = concat!(
        r#"{"kind":"sequence","title":"Dock","nodes":[{"id":"crane","name":"Crane","type":"backend"},"#,
        r#"{"id":"gate","name":"Gate","type":"frontend"},{"id":"ledger","name":"Ledger","type":"database"}],"#,
        r#""containers":[{"id":"busy","label":"loop: while busy","type":"condition","contains":["ask","told"]}],"#,
        r#""relations":[{"from":"gate","to":"crane","label":"lift"},{"from":"crane","to":"crane","label":"checks the load"},"#,
        r#"{"id":"ask","from":"crane","to":"ledger","label":"asks"},{"id":"told","from":"ledger","to":"crane","label":"tells","line":"dashed"},"#,
        r#"{"from":"crane","to":"gate","label":"lifted","line":"dashed"}]}"#
    );

    fn block_of(spec: &str) -> String {
        let settings = Settings::for_tests();
        let loaded = crate::spec::spec_of_bytes(spec.as_bytes().to_vec(), &[]).unwrap();
        let sizes = crate::kinds::sequence::sequence_sizes(&loaded.spec, &settings);
        let geometry = crate::kinds::sequence::build_sequence(&loaded.spec, &loaded.spec_hash, &sizes, &settings).unwrap();
        block(&geometry, &IconFolder::new(None), &settings)
    }

    /// The `object` start tags of the cells of a block with their `mxCell` start tags.
    fn cells(block: &str) -> Vec<(String, String)> {
        start_tags(block, "<object")
            .map(|(end, object)| (object.to_string(), start_tags(&block[end..], "<mxCell").next().unwrap().1.to_string()))
            .collect()
    }

    fn kind(cell: &(String, String)) -> String {
        attribute(&cell.0, KIND_MARK).unwrap_or_default()
    }

    #[test]
    fn every_step_is_attached_at_both_ends_to_a_bar_or_a_lifeline() {
        let block = block_of(DOCK_SEQUENCE);
        let cells = cells(&block);
        let parts: Vec<String> = cells
            .iter()
            .filter(|cell| ["lifeline", "activation"].contains(&kind(cell).as_str()))
            .map(|cell| attribute(&cell.0, "id").unwrap())
            .collect();
        let steps: Vec<&(String, String)> = cells.iter().filter(|cell| kind(cell) == "relation").collect();
        assert_eq!(steps.len(), 5);
        for step in &steps {
            for end in ["source", "target"] {
                let id = attribute(&step.1, end).unwrap_or_default();
                assert!(parts.contains(&id), "{end} {id} of {}", step.0);
            }
        }
        // A participant is one group of its lifeline, its bars and its box.
        assert_eq!(cells.iter().filter(|cell| kind(cell) == "participant").count(), 3);
        let crane: Vec<String> = cells
            .iter()
            .filter(|cell| attribute(&cell.1, "parent").as_deref() == Some("participant:crane"))
            .map(|cell| attribute(&cell.0, "id").unwrap())
            .collect();
        assert!(crane.contains(&"node:crane".to_string()) && crane.contains(&"node:crane/trunk".to_string()), "{crane:?}");
        assert!(crane.iter().any(|id| id.starts_with("node:crane/bar:")), "{crane:?}");
    }

    #[test]
    fn a_self_step_leaves_and_returns_to_the_same_cell_and_a_block_is_one_frame() {
        let block = block_of(DOCK_SEQUENCE);
        let cells = cells(&block);
        let own = cells.iter().find(|cell| attribute(&cell.0, "genetic_from").as_deref() == Some("crane") && attribute(&cell.0, "genetic_to").as_deref() == Some("crane")).unwrap();
        assert_eq!(attribute(&own.1, "source"), attribute(&own.1, "target"));
        assert!(attribute(&own.1, "source").unwrap().starts_with("node:crane/"));
        let frames: Vec<&(String, String)> = cells.iter().filter(|cell| kind(cell) == "frame").collect();
        assert_eq!(frames.len(), 1);
        assert_eq!(attribute(&frames[0].0, "id").as_deref(), Some("frame:busy"));
        // The frame lies behind the steps, and the steps of the block name it.
        let first_step = cells.iter().position(|cell| kind(cell) == "relation").unwrap();
        assert!(cells.iter().position(|cell| kind(cell) == "frame").unwrap() < first_step);
        let marked: Vec<String> = cells.iter().filter(|cell| attribute(&cell.0, "genetic_block").as_deref() == Some("busy")).map(|cell| attribute(&cell.0, ID_MARK).unwrap()).collect();
        assert_eq!(marked, ["ask", "told"]);
        // The typed block starts its title with the icon of its type, a part of the frame.
        let icon = cells.iter().find(|cell| attribute(&cell.0, "id").as_deref() == Some("frame:busy/icon")).unwrap();
        assert_eq!(attribute(&icon.1, "parent").as_deref(), Some("frame:busy"));
        assert!(attribute(&icon.1, "style").unwrap().starts_with("shape=image;"));
    }

    #[test]
    fn a_reply_is_dashed_in_the_dash_of_a_step() {
        let block = block_of(DOCK_SEQUENCE);
        let cells = cells(&block);
        let told = cells.iter().find(|cell| attribute(&cell.0, ID_MARK).as_deref() == Some("told")).unwrap();
        let style = attribute(&told.1, "style").unwrap();
        let [dash, gap] = Settings::for_tests().sequence.step_dash_pixels;
        assert!(style.contains("dashed=1;") && style.contains(&format!("dashPattern={} {};", number(dash), number(gap))), "{style}");
    }

    /// Two works, the first half done, a milestone and a dependency from the second work to the milestone.
    const GANTT: &str = concat!(
        r#"{"kind":"gantt","title":"Dock works","scale":[{"start":"2034-01-01","end":"2034-06-30","unit":"months"}],"today":"2034-03-15","#,
        r#""nodes":[{"id":"dredge","name":"Dredge the berth","start":"2034-01-09","end":"2034-02-20","type":"on-track","progress":50},"#,
        r#"{"id":"crane","name":"Raise the crane","start":"2034-02-21","end":"2034-04-30"},"#,
        r#"{"id":"open","name":"Berth open","start":"2034-05-10"}],"#,
        r#""relations":[{"from":"crane","to":"open"}]}"#
    );

    fn geometry_of(spec: &str) -> GeometryFile {
        let settings = Settings::for_tests();
        let loaded = crate::spec::spec_of_bytes(spec.as_bytes().to_vec(), &[]).unwrap();
        crate::kinds::gantt::build_gantt(&loaded.spec, &loaded.spec_hash, &settings, crate::kinds::gantt::today_utc()).unwrap().0
    }

    #[test]
    fn works_are_bars_a_milestone_a_rhombus_and_a_dependency_one_attached_connector() {
        let settings = Settings::for_tests();
        let geometry = geometry_of(GANTT);
        let block = block(&geometry, &IconFolder::new(None), &settings);
        let cells: Vec<(String, String)> = start_tags(&block, "<object")
            .map(|(end, object)| (object.to_string(), start_tags(&block[end..], "<mxCell").next().unwrap().1.to_string()))
            .collect();
        let of_kind = |kind: &str| cells.iter().filter(|cell| attribute(&cell.0, KIND_MARK).as_deref() == Some(kind)).collect::<Vec<_>>();
        assert_eq!(of_kind("bar").len(), 2);
        let milestones = of_kind("milestone");
        assert_eq!(milestones.len(), 1);
        assert!(attribute(&milestones[0].1, "style").unwrap().starts_with("shape=rhombus;"));
        let connectors = of_kind("relation");
        assert_eq!(connectors.len(), 1);
        assert_eq!(attribute(&connectors[0].1, "source").as_deref(), Some("node:crane"));
        assert_eq!(attribute(&connectors[0].1, "target").as_deref(), Some("node:open"));
        // The done part is a part of its bar, as wide as the share done.
        let progress = of_kind("progress");
        assert_eq!(progress.len(), 1);
        assert_eq!(attribute(&progress[0].1, "parent").as_deref(), Some("node:dredge"));
        let dredge = geometry.nodes.iter().find(|node| node.id == "dredge").unwrap();
        let start = block.find(r#"id="node:dredge/progress""#).unwrap();
        let (_, box_) = start_tags(&block[start..], "<mxGeometry").next().unwrap();
        assert_eq!(attribute(box_, "width"), Some(number(dredge.width * 0.5)));
        assert_eq!(attribute(box_, "x").as_deref(), Some("0"));
    }

    /// A lit, shadowed chart of a group with a picture, a work with a picture and a dashed work.
    const PICTURED: &str = concat!(
        r#"{"kind":"gantt","title":"Dock works","scale":[{"start":"2034-01-01","end":"2034-06-30","unit":"months"}],"today":"2034-03-15","#,
        r#""style":{"face":"lit","shadow":"on"},"#,
        r#""nodes":[{"id":"dredge","name":"Dredge the berth","start":"2034-01-09","end":"2034-04-20","type":"on-track","picture":"buoy"},"#,
        r#"{"id":"crane","name":"Raise the crane","start":"2034-02-21","end":"2034-04-30","line":"dashed"}],"#,
        r#""containers":[{"id":"berth","label":"Berth","picture":"buoy","contains":["dredge","crane"]}]}"#
    );

    #[test]
    fn pictures_of_groups_and_bars_are_parts_and_a_solid_bar_is_lit_and_shadowed() {
        let settings = Settings::for_tests();
        let folder = std::env::temp_dir().join(format!("genetic-drawio-gantt-pictures-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("buoy.svg"), r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/></svg>"#).unwrap();
        let icons = IconFolder::new(None).with_pictures(&folder);
        let geometry = geometry_of(PICTURED);
        let block = block(&geometry, &icons, &settings);
        std::fs::remove_dir_all(&folder).ok();
        let cell = |id: &str| {
            let start = block.find(&format!(r#"id="{id}""#)).unwrap_or_else(|| panic!("no cell {id}"));
            start_tags(&block[start..], "<mxCell").next().unwrap().1.to_string()
        };
        // The picture of the group lies in its band, that of the work in its bar: images, parts of their cells.
        for (picture, parent) in [("frame:berth/picture", "frame:berth"), ("node:dredge/picture", "node:dredge")] {
            let picture = cell(picture);
            assert_eq!(attribute(&picture, "parent").as_deref(), Some(parent));
            let style = attribute(&picture, "style").unwrap();
            assert!(style.starts_with("shape=image;") && style.contains("part=1;"), "{style}");
        }
        // The solid work takes the gradient and the shadow, the dashed one neither.
        let solid = attribute(&cell("node:dredge"), "style").unwrap();
        assert!(solid.contains("gradientColor=") && solid.contains("shadow=1"), "{solid}");
        let dashed = attribute(&cell("node:crane"), "style").unwrap();
        assert!(!dashed.contains("gradientColor=") && !dashed.contains("shadow=1"), "{dashed}");
    }
}
