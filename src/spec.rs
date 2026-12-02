//! Diagram spec: what to draw. Reads JSON and checks references between elements.
//! The spec knows nothing about layout or rendering; unknown fields are ignored.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use crate::hashing::{HashMap, HashSet};
use std::path::Path;
use crate::cascade::Book;

#[derive(Debug, Clone, Deserialize)]
pub struct DiagramSpec {
    #[serde(default)]
    pub title: String,
    /// Diagram kind: `architecture` — a layout found by the search; `sequence` — nodes in a row with a trunk under
    /// each and the relations between the trunks in their order, drawn at once; `gantt` — dated works on a time
    /// scale, drawn at once. An empty field means architecture.
    #[serde(default)]
    pub kind: Option<String>,
    /// The time scale of a Gantt chart: its segments back to back, each with its first and last day and its unit.
    #[serde(default, deserialize_with = "scale_segments")]
    pub scale: Option<Vec<SpecScale>>,
    /// The today line of a Gantt chart shown without scripts, `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`; without it, the
    /// day of drawing.
    #[serde(default)]
    pub today: Option<String>,
    pub nodes: Vec<SpecNode>,
    #[serde(default)]
    pub containers: Vec<SpecContainer>,
    #[serde(default)]
    pub relations: Vec<SpecRelation>,
    #[serde(default)]
    pub fans: Vec<SpecFan>,
    /// Flows: ordered chains of nodes and containers.
    #[serde(default)]
    pub flows: Vec<SpecFlow>,
    /// The author's grid: ordered rows and columns; every node names its cell.
    #[serde(default)]
    pub grid: Option<SpecGrid>,
    /// Look of the picture: what moves and how the nodes look. Changes neither the layout nor the score.
    #[serde(default)]
    pub style: Style,
    /// The tags nodes may carry: each defined once, a plate on every node that lists it.
    #[serde(default)]
    pub tags: Vec<SpecTag>,
    /// Types of this diagram, merged over the types of the engine: a new id adds a type, a known one gets the fields
    /// named here; any element may name them in `type`. The cascade (`cascade.rs`) lays them over the book of types and
    /// resolves every element before the spec is read; kept here in the order of the spec.
    #[serde(default)]
    pub types: serde_json::Map<String, serde_json::Value>,
}

/// A category of nodes, defined once for the diagram: nodes refer to it by `id` and carry it as a plate. It has a
/// label, a picture, or both.
#[derive(Debug, Clone, Deserialize)]
pub struct SpecTag {
    pub id: String,
    /// The text of the plate: one line.
    #[serde(default)]
    pub label: Option<String>,
    /// What the tag means: its line in the legend.
    #[serde(default)]
    pub description: Option<String>,
    /// The fill of the plate in both themes, `#rgb` or `#rrggbb`; without it, the palette colour of its place.
    #[serde(default)]
    pub color: Option<String>,
    /// A picture of the picture folder, before the label: never a brand icon.
    #[serde(default)]
    pub picture: Option<String>,
    /// Hint of the tag, shown under the pointer on each of its plates; the rules of a relation's hint.
    #[serde(default)]
    pub hint: Option<String>,
    /// Given by the project and not named in the spec's `tags`: a tag no node of this diagram carries is silent.
    #[serde(skip)]
    pub of_project: bool,
}

impl SpecTag {
    /// The fields this tag names over those of `under`: the tag of the project under the spec's tag of its id.
    fn over(&self, under: &SpecTag) -> SpecTag {
        let field = |own: &Option<String>, other: &Option<String>| own.clone().or_else(|| other.clone());
        SpecTag {
            id: self.id.clone(),
            label: field(&self.label, &under.label),
            description: field(&self.description, &under.description),
            color: field(&self.color, &under.color),
            picture: field(&self.picture, &under.picture),
            hint: field(&self.hint, &under.hint),
            of_project: false,
        }
    }
}

/// The `style` block of a spec. An unknown key is an error: a misspelt key would silently change nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Style {
    /// The signals of the relations: dots, their words and replies; in a sequence, their rounds. Off unless the
    /// spec asks for them: a picture at rest holds still.
    #[serde(skip_serializing_if = "is_switched_off")]
    pub animation: Switch,
    /// The face of a node: `plain` — its fill alone; `lit` — a light wash over it.
    #[serde(skip_serializing_if = "is_plain")]
    pub face: Face,
    /// A soft shadow under every node, in the light theme. Off unless the spec asks for it.
    #[serde(skip_serializing_if = "is_switched_off")]
    pub shadow: Switch,
    /// The activations of a sequence: the bars on the trunks. Found by the engine unless the spec says otherwise.
    #[serde(skip_serializing_if = "is_auto", deserialize_with = "activations_of")]
    pub activations: Activations,
}

impl Default for Style {
    fn default() -> Style {
        Style {
            animation: Switch::Off,
            face: Face::Plain,
            shadow: Switch::Off,
            activations: Activations::Auto,
        }
    }
}

fn is_auto(value: &Activations) -> bool {
    *value == Activations::Auto
}

/// The activations of a sequence: `auto` — the engine reads calls and replies and the marks of the relations
/// correct it; `marked` — the marks of the relations alone; `off` — no bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Activations {
    Auto,
    Marked,
    Off,
}

/// Reads the value by hand: the error names the key and the values it takes.
fn activations_of<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Activations, D::Error> {
    let value = String::deserialize(deserializer)?;
    match value.as_str() {
        "auto" => Ok(Activations::Auto),
        "marked" => Ok(Activations::Marked),
        "off" => Ok(Activations::Off),
        _ => Err(serde::de::Error::custom(format!(
            "style.activations \"{value}\": it is \"auto\", \"marked\" or \"off\""
        ))),
    }
}

fn is_switched_off(value: &Switch) -> bool {
    *value == Switch::Off
}

/// A part of the look that is there or not: `on` or `off`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Switch {
    On,
    Off,
}

fn is_plain(value: &Face) -> bool {
    *value == Face::Plain
}

/// The face of a node: `plain` — its fill alone; `lit` — a light wash over it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Face {
    Plain,
    Lit,
}

/// A segment of the time scale of a Gantt chart: days `YYYY-MM-DD` or times `YYYY-MM-DDTHH:MM` and a unit —
/// `years`, `halves`, `quarters`, `months`, `weeks`, `days` or `hours`.
#[derive(Debug, Clone, Deserialize)]
pub struct SpecScale {
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub end: Option<String>,
    #[serde(default)]
    pub unit: Option<String>,
}

/// The scale is a list of segments; anything else is an error that says so.
fn scale_segments<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Vec<SpecScale>>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    match value {
        serde_json::Value::Array(_) => serde_json::from_value(value).map(Some).map_err(serde::de::Error::custom),
        _ => Err(serde::de::Error::custom("scale is a list of segments back to back, each {\"start\", \"end\", \"unit\"}")),
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpecFlow {
    pub id: String,
    /// left-to-right, right-to-left, top-to-bottom, bottom-to-top, left-to-right-top-to-bottom, auto — the default —,
    /// and the strict column and row.
    #[serde(default = "default_flow_kind")]
    pub kind: String,
    /// Nodes and containers in order.
    pub items: Vec<String>,
}

/// The author's grid: rows top to bottom and columns left to right, in this order; either list may be empty, not
/// both.
#[derive(Debug, Clone, Deserialize)]
pub struct SpecGrid {
    #[serde(default)]
    pub rows: Vec<SpecBand>,
    #[serde(default)]
    pub columns: Vec<SpecBand>,
    /// The map of the grid: a line per row, top to bottom, of words, one per column. A word is the id of an area,
    /// written bare or in brackets when it holds spaces; `.` is a cell in no area.
    #[serde(default)]
    pub area_map: Vec<String>,
    /// The look of the areas of the map: an item per area that has a title, a type or a line of its own.
    #[serde(default)]
    pub areas: Vec<SpecBand>,
    /// `auto` — frames for a grid of one dimension with plain titles, a table otherwise; `table` — a table always.
    #[serde(default)]
    pub drawing: GridDrawing,
    /// The line of the separators of a table; dashed by default, so the lines between the cells read lighter than
    /// the solid outer border and the borders of the title strips.
    #[serde(default = "default_grid_border")]
    pub border: LineStyle,
}

fn default_grid_border() -> LineStyle {
    LineStyle::Dashed
}

/// How the author asks the grid to be drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GridDrawing {
    #[default]
    Auto,
    Table,
}

/// A row or a column of the grid: its id, which nodes name, and the look of its title.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SpecBand {
    pub id: String,
    /// The types it is made of, the nearest first: its classes `type-<id>`. Set by the cascade, never by a spec.
    #[serde(default, rename = "_types")]
    pub lineage: Vec<String>,
    /// The title; a leading `N.` is drawn on a number plate.
    #[serde(default)]
    pub label: Option<String>,
    /// A node type: colours, mark and legend.
    #[serde(default, rename = "type")]
    pub band_type: Option<String>,
    /// The frame line of a lane or a phase; solid by default.
    #[serde(default)]
    pub line: Option<LineStyle>,
    /// A line under the title: a rich title, drawn in a table.
    #[serde(default)]
    pub description: Option<String>,
    /// A picture of the picture folder beside the title: a rich title, drawn in a table.
    #[serde(default)]
    pub picture: Option<String>,
    /// Target address of the title.
    #[serde(default)]
    pub href: Option<String>,
    /// Hint of the band, shown under the pointer on its title; the rules of a relation's hint.
    #[serde(default)]
    pub hint: Option<String>,
}

fn default_flow_kind() -> String {
    "auto".to_string()
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpecNode {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub technology: Option<String>,
    /// Node type from node.types.toml, for example frontend, backend, api, database, cloud, security, messagebus, external, person.
    #[serde(default = "default_node_type", rename = "type")]
    pub node_type: String,
    /// The logo drawn at the right of the node: the file of a brand folder, without extension. Found by
    /// `Project::apply` for `brand`; set by the cascade for a logo an older spec names by `icon`, never by a spec.
    #[serde(default, rename = "_logo")]
    pub logo: Option<String>,
    /// The types it is made of, the nearest first: its classes `type-<id>`. Set by the cascade, never by a spec.
    #[serde(default, rename = "_types")]
    pub lineage: Vec<String>,
    /// A product name, such as `PostgreSQL 16`, or the name of a logo file: the logo of its brand, found by
    /// `Project::apply`.
    #[serde(default)]
    pub brand: Option<String>,
    /// Picture name in the picture folder, without extension: a large drawing in the left part of the node.
    #[serde(default)]
    pub picture: Option<String>,
    /// Target address of the node.
    #[serde(default)]
    pub href: Option<String>,
    /// Hint of the node, shown under the pointer on it; the rules of a relation's hint.
    #[serde(default)]
    pub hint: Option<String>,
    /// Node border line; solid by default.
    #[serde(default)]
    pub line: Option<LineStyle>,
    /// Cut lower right corner: `auto` — filled with the stroke colour of the type, `empty` — with the canvas
    /// colour, or a hex colour `#rgb` / `#rrggbb`. No corner by default.
    #[serde(default)]
    pub corner: Option<String>,
    /// Table under the name and the description: rows of cell texts, no header. A short row is padded with empty
    /// cells. A node with a table may be taller than one slot.
    #[serde(default)]
    pub table: Vec<Vec<String>>,
    /// The parts the node consists of: framed rows across the node under its name and description, one under
    /// another. A node has a table or children, not both.
    #[serde(default)]
    pub children: Vec<SpecChild>,
    /// Ids of the tags of `tags` the node carries: plates at its bottom, in this order.
    #[serde(default)]
    pub tags: Vec<String>,
    /// The look of the node alone: its volume. Changes neither the layout nor the score.
    #[serde(default)]
    pub style: NodeStyle,
    /// In a Gantt chart: the first day of a work, or the day of a milestone, `YYYY-MM-DD`.
    #[serde(default)]
    pub start: Option<String>,
    /// In a Gantt chart: the last day of a work, `YYYY-MM-DD`; a node without it is a milestone.
    #[serde(default)]
    pub end: Option<String>,
    /// In a Gantt chart: how much of a work is done, percent from 0 to 100.
    #[serde(default)]
    pub progress: Option<f64>,
    /// The row of the grid the node lies in.
    #[serde(default)]
    pub row: Option<String>,
    /// The column of the grid the node lies in.
    #[serde(default)]
    pub column: Option<String>,
    /// The area of the grid the node lies in, instead of a row and a column.
    #[serde(default, rename = "area")]
    pub area_name: Option<String>,
    /// In a Gantt chart: the status the node's types are made of, when its type is not a status itself — set by the
    /// cascade, never by the spec.
    #[serde(default, rename = "_status")]
    pub status: Option<String>,
    /// The shape of the node, from its type: set after the cascade (`DiagramSpec::attach_shapes`), never by the spec.
    #[serde(skip)]
    pub shape: Option<crate::shapes::Shape>,
}

impl SpecNode {
    /// The status of a work of a Gantt chart: its type, or the status its type is made of.
    pub fn status(&self) -> &str {
        self.status.as_deref().unwrap_or(&self.node_type)
    }
}

/// A part of a node, drawn inside it: a name, an optional description, type, brand icon and link. It has no place
/// of its own in the layout, no relations and no hover.
#[derive(Debug, Clone, Deserialize)]
pub struct SpecChild {
    #[serde(default)]
    pub name: String,
    /// The second line, muted.
    #[serde(default)]
    pub description: Option<String>,
    /// A node type: the border, the type mark and the hue of the fill. Without it the child takes its parent's.
    #[serde(default, rename = "type")]
    pub node_type: Option<String>,
    /// The logo of the child, as the logo of a node.
    #[serde(default, rename = "_logo")]
    pub logo: Option<String>,
    /// The types it is made of, the nearest first: its classes `type-<id>`. Set by the cascade, never by a spec.
    #[serde(default, rename = "_types")]
    pub lineage: Vec<String>,
    /// A product name or a logo file name, as the brand of a node.
    #[serde(default)]
    pub brand: Option<String>,
    /// Target address of the child: a link of its own.
    #[serde(default)]
    pub href: Option<String>,
    /// Hint of the child, shown under the pointer on it instead of its node's; the rules of a relation's hint.
    #[serde(default)]
    pub hint: Option<String>,
    /// Cut lower right corner of the child's frame, as `corner` of a node: drawn only when the author names it.
    #[serde(default)]
    pub corner: Option<String>,
    /// The border line of the child's frame; solid by default.
    #[serde(default)]
    pub line: Option<LineStyle>,
    /// The fields a child does not have, kept to warn about them.
    #[serde(flatten)]
    pub rest: serde_json::Map<String, serde_json::Value>,
}

/// The fields of a node a child does not draw: given on a child, they are ignored with a warning.
const NODE_FIELDS_OF_NO_CHILD: [&str; 9] = ["technology", "picture", "table", "children", "tags", "style", "shape", "padding", "text"];

/// What the spec asks for and is not drawn, or draws once, as warnings: the node fields given on a child, a tag
/// listed twice on a node, a tag no node carries, tags on a container, a grid that adds nothing or has an empty
/// band.
pub fn field_warnings(spec: &DiagramSpec) -> Vec<String> {
    let mut warnings = Vec::new();
    for node in &spec.nodes {
        warnings.extend(shape_warnings(node));
        let fields = NODE_FIELDS_OF_NO_CHILD
            .into_iter()
            .filter(|field| node.children.iter().any(|child| child.rest.contains_key(*field)));
        warnings.extend(fields.map(|field| format!("node {}: a child does not draw {field}", node.id)));
        for (index, tag) in node.tags.iter().enumerate() {
            // Once for a tag, however many times it repeats: at its second place.
            if node.tags[..index].iter().filter(|other| *other == tag).count() == 1 {
                warnings.push(format!("node {}: tag \"{tag}\" is listed twice", node.id));
            }
        }
    }
    for tag in spec.tags.iter().filter(|tag| !tag.of_project) {
        if !spec.nodes.iter().any(|node| node.tags.contains(&tag.id)) {
            warnings.push(format!("tag {}: no node carries it", tag.id));
        }
    }
    for container in spec.containers.iter().filter(|container| container.tags.is_some()) {
        warnings.push(format!("container {}: a container does not draw tags", container.id));
    }
    warnings.extend(crate::grid::warnings(spec));
    warnings
}

/// What the shape of a node leaves out: a figure shows its name alone; an outline draws no tile and no cut corner,
/// which follow the box alone.
fn shape_warnings(node: &SpecNode) -> Vec<String> {
    let Some(shape) = &node.shape else { return Vec::new() };
    let mut warnings = Vec::new();
    if shape.text.is_figure() {
        let left_out: Vec<&str> = [
            ("description", node.description.is_some()),
            ("technology", node.technology.is_some()),
            ("brand", node.brand.is_some() || node.logo.is_some()),
            ("picture", node.picture.is_some()),
            ("table", !node.table.is_empty()),
            ("children", !node.children.is_empty()),
            ("tags", !node.tags.is_empty()),
        ]
        .into_iter()
        .filter_map(|(field, set)| set.then_some(field))
        .collect();
        if !left_out.is_empty() {
            warnings.push(format!("node {}: a figure shows its name alone; left out: {}", node.id, left_out.join(", ")));
        }
    }
    if shape.outline.is_some() {
        match node.style.volume {
            Volume::Thin | Volume::Thick => warnings.push(format!("node {}: a shape draws no {} volume; left out", node.id, if node.style.volume == Volume::Thin { "thin" } else { "thick" })),
            _ => {}
        }
        if node.corner.is_some() {
            warnings.push(format!("node {}: a shape draws no cut corner; left out", node.id));
        }
    }
    warnings
}

/// The `style` block of a node. An unknown key is an error, as in the `style` of the diagram.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NodeStyle {
    #[serde(deserialize_with = "volume_of")]
    pub volume: Volume,
}

/// The volume of a node under its face: `flat` — none; `thin` and `thick` — a tile, the outline of the face swept
/// down; `stack` — two more cards of the node behind the face, down and to the right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Volume {
    #[default]
    Flat,
    Thin,
    Thick,
    Stack,
}

/// Reads the value by hand: the error names the key and the values it takes.
fn volume_of<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Volume, D::Error> {
    let value = String::deserialize(deserializer)?;
    match value.as_str() {
        "flat" => Ok(Volume::Flat),
        "thin" => Ok(Volume::Thin),
        "thick" => Ok(Volume::Thick),
        "stack" => Ok(Volume::Stack),
        _ => Err(serde::de::Error::custom(format!(
            "style.volume \"{value}\": it is \"flat\", \"thin\", \"thick\" or \"stack\""
        ))),
    }
}

/// Line style of a node border, container frame or relation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LineStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

impl LineStyle {
    /// Line style class in SVG with a leading space; a solid line has no class.
    pub fn class(self) -> &'static str {
        match self {
            LineStyle::Solid => "",
            LineStyle::Dashed => " line-dashed",
            LineStyle::Dotted => " line-dotted",
        }
    }
}

pub(crate) fn default_node_type() -> String {
    "backend".to_string()
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpecContainer {
    pub id: String,
    /// The types it is made of, the nearest first: its classes `type-<id>`. Set by the cascade, never by a spec.
    #[serde(default, rename = "_types")]
    pub lineage: Vec<String>,
    #[serde(default)]
    pub label: Option<String>,
    /// A paragraph under the label of a group of a Gantt chart, in the column on the left.
    #[serde(default)]
    pub description: Option<String>,
    /// A picture left of the label of a group of a Gantt chart: a file of the picture folder, as of a node.
    #[serde(default)]
    pub picture: Option<String>,
    /// Nodes and nested containers directly inside this container. In a sequence a container may hold relations,
    /// named by their `id`, and containers of relations instead: a block of steps.
    #[serde(default)]
    pub contains: Vec<String>,
    #[serde(default)]
    pub href: Option<String>,
    /// Hint of the container, shown under the pointer on its title and its own empty area — a block of steps on its
    /// title and its border —; the rules of a relation's hint.
    #[serde(default)]
    pub hint: Option<String>,
    /// Container type from node.types.toml: the frame takes the type's stroke colour and a pale tint of its fill.
    /// A container without a type is drawn in the neutral frame colours.
    #[serde(default, rename = "type")]
    pub container_type: Option<String>,
    /// Container frame line; dashed by default.
    #[serde(default)]
    pub line: Option<LineStyle>,
    /// The shape of a container of no type as written on it; a typed container takes it from its type.
    #[serde(default, rename = "shape", skip_serializing)]
    pub own_shape: Option<serde_json::Value>,
    #[serde(default, rename = "padding", skip_serializing)]
    pub own_padding: Option<serde_json::Value>,
    /// The shape of the frame: set after the cascade (`DiagramSpec::attach_shapes`), never by the spec.
    #[serde(skip)]
    pub shape: Option<crate::shapes::Shape>,
    /// Tags are carried by nodes only: given on a container, they are kept to warn about them.
    #[serde(default)]
    pub tags: Option<serde_json::Value>,
    /// The row of the grid a top-level container lies in, with all its nodes.
    #[serde(default)]
    pub row: Option<String>,
    /// The column of the grid a top-level container lies in, with all its nodes.
    #[serde(default)]
    pub column: Option<String>,
    /// The area of the grid a top-level container lies in, with all its nodes.
    #[serde(default, rename = "area")]
    pub area_name: Option<String>,
    /// The area of the grid this container is: set by the expansion of the grid, never by the spec.
    #[serde(skip)]
    pub area: Option<crate::grid::GridArea>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpecRelation {
    #[serde(default)]
    pub id: Option<String>,
    /// The types it is made of, the nearest first: its classes `type-<id>`. Set by the cascade, never by a spec.
    #[serde(default, rename = "_types")]
    pub lineage: Vec<String>,
    pub from: String,
    pub to: String,
    /// Relation label; a long one wraps by words onto two or three lines.
    #[serde(default)]
    pub label: Option<String>,
    /// Relation technology: the bottom label line in square brackets.
    #[serde(default)]
    pub technology: Option<String>,
    /// `main` — a main relation: it sets the left-to-right flow. The rest are secondary.
    #[serde(default)]
    pub role: Option<String>,
    /// Fan the relation belongs to: relations with a shared end are drawn with one trunk.
    #[serde(default)]
    pub fan: Option<String>,
    /// Relation line; the line of its type, else solid, by default.
    #[serde(default)]
    pub line: Option<LineStyle>,
    /// The type whose relation look the line takes; none — the type of its source node.
    #[serde(default, rename = "type")]
    pub relation_type: Option<String>,
    /// Target address of the relation: its line and label become a link.
    #[serde(default)]
    pub href: Option<String>,
    /// Word carried by the signal dots of the relation: what travels from `from` to `to`. A list gives variants:
    /// every dot carries one of them.
    #[serde(default)]
    pub signal: Option<SignalWords>,
    /// Word carried by dots that travel back, from `to` to `from`, or a list of variants. Its presence turns the
    /// backward dots on; an empty string gives backward dots without a word.
    #[serde(default)]
    pub reply: Option<SignalWords>,
    /// Hint of the relation: two or three explaining paragraphs shown while the pointer is on the relation.
    /// HTML of a small set of tags; an empty line at the top separates paragraphs.
    #[serde(default)]
    pub hint: Option<String>,
    /// In a sequence: `true` — the arrow opens an activation on `to`; `false` — it opens none even where the
    /// engine would. Absent — the engine decides.
    #[serde(default)]
    pub activate: Option<bool>,
    /// In a sequence: `true` — the arrow closes the top activation of `from`; `false` — it does not answer the
    /// call that opened it. Absent — the engine decides.
    #[serde(default)]
    pub deactivate: Option<bool>,
}

/// The hint of any element, `owner` naming it in the error: HTML without what `hints::check` forbids.
pub fn check_hint(hint: Option<&str>, owner: &str) -> Result<(), String> {
    hint.map_or(Ok(()), |hint| crate::hints::check(hint).map_err(|error| format!("{owner}: {error}")))
}

/// Longest word of the signal dots, in characters.
pub const SIGNAL_WORD_MAX_CHARS: usize = 24;
/// Most variants of the word of one direction.
pub const SIGNAL_WORDS_MAX: usize = 6;

/// Word of the signal dots of one direction: one word, or variants dealt to the dots in turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SignalWords {
    One(String),
    Several(Vec<String>),
}

impl SignalWords {
    pub fn words(&self) -> &[String] {
        match self {
            SignalWords::One(word) => std::slice::from_ref(word),
            SignalWords::Several(words) => words,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpecFan {
    pub id: String,
    #[serde(default)]
    pub label: Option<String>,
    /// Fan technology: the bottom line of the shared label in square brackets.
    #[serde(default)]
    pub technology: Option<String>,
}

impl SpecRelation {
    pub fn is_primary(&self) -> bool {
        self.role.as_deref() == Some("main")
    }
}

/// Spec and its hashes, each the first 12 characters of a sha256.
pub struct LoadedSpec {
    pub spec: DiagramSpec,
    /// Of the whole file: the picture carries it.
    pub spec_hash: String,
    /// The whole file as it was read: the picture carries it too.
    pub text: String,
    /// Of the spec without the `style` of the diagram and of its nodes: the layout carries it, since a style
    /// changes the picture and never the layout.
    pub layout_hash: String,
    /// What the cascade made of the spec.
    pub cascade: crate::cascade::Cascade,
}

impl LoadedSpec {
    /// `types` with the types the cascade made for the looks of this spec, over the engine's types: for tests that
    /// draw without loading settings.
    #[cfg(test)]
    pub fn with_made_types(&self, types: &crate::project::NodeTypes) -> crate::project::NodeTypes {
        let mut types = types.clone();
        let spec: serde_json::Value = serde_json::from_str(&self.text).unwrap();
        let book = crate::cascade::engine_book().with_spec(&spec, None).unwrap();
        let all = book.node_types(&self.cascade.made).unwrap();
        types.extend(self.cascade.made.iter().map(|made| (made.id.clone(), all[&made.id].clone())));
        types
    }
}

/// The spec of a file resolved over the book of types, with the project's tags laid under its own, checked; its
/// hashes are of the file alone.
pub fn load_spec(file: &Path, book: &Book, project_tags: &[SpecTag]) -> Result<LoadedSpec, String> {
    let bytes = std::fs::read(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let folder = file.parent().unwrap_or(Path::new("."));
    resolved_spec_of(bytes, book, Some(folder), project_tags).map_err(|error| format!("{}: {error}", file.display()))
}

/// The spec of a text over the engine's types alone, with the project's tags laid under its own: for tests.
#[cfg(test)]
pub fn spec_of_bytes(bytes: Vec<u8>, project_tags: &[SpecTag]) -> Result<LoadedSpec, String> {
    resolved_spec_of(bytes, &crate::cascade::engine_book(), None, project_tags)
}

/// The spec of a text — a file read, or the spec a picture carries — resolved over the book of types, the icons of
/// its types read from `folder`, with the project's tags laid under its own.
pub fn resolved_spec_of(bytes: Vec<u8>, book: &Book, folder: Option<&Path>, project_tags: &[SpecTag]) -> Result<LoadedSpec, String> {
    let (spec, cascade) = spec_with_tags(&bytes, book, folder, project_tags)?;
    let mut value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    if let Some(object) = value.as_object_mut() {
        object.shift_remove("style");
        if let Some(nodes) = object.get_mut("nodes").and_then(|nodes| nodes.as_array_mut()) {
            for node in nodes.iter_mut().filter_map(|node| node.as_object_mut()) {
                node.shift_remove("style");
            }
        }
    }
    Ok(LoadedSpec {
        spec,
        spec_hash: short_hash(&bytes),
        layout_hash: short_hash(value.to_string().as_bytes()),
        text: String::from_utf8(bytes).map_err(|error| error.to_string())?,
        cascade,
    })
}

/// The spec of a JSON text without project tags, checked.
#[cfg(test)]
pub fn spec_of(bytes: &[u8]) -> Result<DiagramSpec, String> {
    spec_with_tags(bytes, &crate::cascade::engine_book(), None, &[]).map(|(spec, _)| spec)
}

/// The spec of a JSON text resolved over the book of types, with the project's tags laid under its own, checked.
fn spec_with_tags(bytes: &[u8], book: &Book, folder: Option<&Path>, project_tags: &[SpecTag]) -> Result<(DiagramSpec, crate::cascade::Cascade), String> {
    let mut value: serde_json::Value = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    // A text that is no spec is left to the reading below, which says why.
    let (book, cascade) = if value.get("nodes").is_some_and(serde_json::Value::is_array) {
        crate::cascade::resolve_spec(&mut value, book, folder)?
    } else {
        (book.clone(), Default::default())
    };
    let mut spec: DiagramSpec = serde_json::from_value(value).map_err(|error| error.to_string())?;
    spec.take_project_tags(project_tags);
    validate_spec(&spec).map_err(|error| cascade.noted(error, &book))?;
    crate::grid::expand(&mut spec);
    Ok((spec, cascade))
}

pub fn short_hash(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl DiagramSpec {
    /// Every node and container takes the shape of the type it is drawn as, a container of no type its own: once,
    /// after the cascade, so the sizes and the drawing read it from the element. A shape checked when it was read.
    pub fn attach_shapes(&mut self, types: &crate::project::NodeTypes) {
        let of_type = |id: &str| types.get(id).and_then(|style| style.shape());
        for node in &mut self.nodes {
            node.shape = of_type(&node.node_type);
        }
        for container in &mut self.containers {
            container.shape = match &container.container_type {
                Some(id) => of_type(id),
                None => crate::shapes::resolve(container.own_shape.as_ref(), container.own_padding.as_ref(), None).ok().flatten().filter(|shape| !shape.is_plain()),
            };
        }
    }

    /// The tags of the project, in their order, then the spec's own tags the project does not define: one tag keeps
    /// its place, and so its palette colour, in every diagram of the project. A spec's tag of a project id names the
    /// fields it changes. A Gantt chart draws no tags and takes none.
    pub fn take_project_tags(&mut self, project_tags: &[SpecTag]) {
        if project_tags.is_empty() || self.is_gantt() {
            return;
        }
        let mut own = std::mem::take(&mut self.tags);
        for tag in project_tags {
            let named = own.iter().position(|given| given.id == tag.id).map(|place| own.remove(place));
            self.tags.push(match named {
                Some(given) => given.over(tag),
                None => SpecTag { of_project: true, ..tag.clone() },
            });
        }
        self.tags.extend(own);
    }

    /// Relation id: the id field or `r<index>`.
    pub fn relation_id(&self, index: usize) -> String {
        self.relations[index]
            .id
            .clone()
            .unwrap_or_else(|| format!("r{index}"))
    }

    /// A sequence: drawn without a search, see `sequence.rs`.
    pub fn is_sequence(&self) -> bool {
        self.kind.as_deref() == Some("sequence")
    }

    /// A Gantt chart: drawn without a search, see `gantt.rs`.
    pub fn is_gantt(&self) -> bool {
        self.kind.as_deref() == Some("gantt")
    }

    /// A kind drawn at once, without a search and without a layout file.
    pub fn is_direct(&self) -> bool {
        self.is_sequence() || self.is_gantt()
    }

    /// The commands that work on the search refuse a kind drawn at once with this message.
    pub fn refuse_direct(&self, file: &Path) -> Result<(), String> {
        match self.is_direct() {
            true => Err(format!(
                "{}: a {} is drawn at once, without a search and without a layout: use draw or redraw",
                file.display(),
                self.kind_name()
            )),
            false => Ok(()),
        }
    }

    /// The name of a kind drawn at once, as the messages say it.
    fn kind_name(&self) -> &'static str {
        if self.is_gantt() { "gantt chart" } else { "sequence" }
    }

    /// Direct container of each node and container: id → container id.
    pub fn parent_container_of(&self) -> HashMap<String, String> {
        let mut parent_of = HashMap::default();
        for container in &self.containers {
            for member in &container.contains {
                parent_of.insert(member.clone(), container.id.clone());
            }
        }
        parent_of
    }
}

/// Reference check: nodes are unique, container members exist and belong to one container,
/// relation ends exist and differ — a sequence alone takes a relation of a node to itself — relation fans are
/// declared. A sequence has no fans and no flows, and the nodes of each of its containers stand side by side.
/// A container of a sequence that holds relations is a block of steps: it holds no nodes, no empty block, and its
/// steps follow one another in the list of relations. No container of a sequence is empty.
/// A node corner value: `auto`, `empty` or a hex colour of three or six digits.
fn is_corner(value: &str) -> bool {
    match value.strip_prefix('#') {
        Some(digits) => matches!(digits.len(), 3 | 6) && digits.chars().all(|digit| digit.is_ascii_hexdigit()),
        None => value == "auto" || value == "empty",
    }
}

/// A colour of the spec: `#rgb` or `#rrggbb`.
fn is_hex_color(value: &str) -> bool {
    value.strip_prefix('#').is_some_and(|digits| matches!(digits.len(), 3 | 6) && digits.chars().all(|digit| digit.is_ascii_hexdigit()))
}

/// The ids of the containers. Nodes and containers share one namespace — `contains` and the items of a flow name
/// either by its id —, so a container id listed twice, or the id of a node too, is an error naming what it names.
/// The rows and the columns of a grid are a namespace of their own: `row` and `column` name them.
fn container_ids<'a>(spec: &'a DiagramSpec, node_ids: &HashSet<&str>) -> Result<HashSet<&'a str>, String> {
    let mut ids = HashSet::default();
    for container in &spec.containers {
        let id = container.id.as_str();
        if node_ids.contains(id) {
            return Err(format!("id {id} names node {id} and container {id}; a node and a container take different ids"));
        }
        if !ids.insert(id) {
            return Err(format!("container {id} is duplicated"));
        }
    }
    Ok(ids)
}

/// The tags: unique ids, each tag whole by `validate_tag`; every tag a node lists is defined.
fn validate_tags(spec: &DiagramSpec) -> Result<(), String> {
    let mut ids = HashSet::default();
    for tag in &spec.tags {
        if !ids.insert(tag.id.as_str()) {
            return Err(format!("tag {}: the id is used twice", tag.id));
        }
        validate_tag(tag)?;
    }
    for node in &spec.nodes {
        if let Some(tag) = node.tags.iter().find(|tag| !ids.contains(tag.as_str())) {
            return Err(format!("node {}: no tag \"{tag}\" in tags", node.id));
        }
    }
    Ok(())
}

/// One tag: an id without spaces, a label or a picture, a colour of the spec, a label of one line.
pub fn validate_tag(tag: &SpecTag) -> Result<(), String> {
    // The hover reads the tags of a node from one attribute, split at whitespace.
    if tag.id.chars().any(char::is_whitespace) {
        return Err(format!("tag {}: an id has no spaces", tag.id));
    }
    if tag.label.is_none() && tag.picture.is_none() {
        return Err(format!("tag {}: needs a label or a picture", tag.id));
    }
    if let Some(color) = tag.color.as_ref().filter(|color| !is_hex_color(color)) {
        return Err(format!("tag {}: color \"{color}\" is not #rgb or #rrggbb", tag.id));
    }
    if tag.label.as_ref().is_some_and(|label| label.contains('\n')) {
        return Err(format!("tag {}: the label is not one line", tag.id));
    }
    check_hint(tag.hint.as_deref(), &format!("tag {}", tag.id))
}

pub fn validate_spec(spec: &DiagramSpec) -> Result<(), String> {
    if let Some(kind) = &spec.kind
        && kind != "architecture"
        && kind != "sequence"
        && kind != "gantt"
    {
        return Err(format!(
            "diagram kind {kind}: the engine draws architecture, sequence and gantt"
        ));
    }
    if spec.is_gantt() {
        crate::kinds::gantt::validate(spec)?;
    }
    let sequence = spec.is_sequence();
    if sequence && !spec.fans.is_empty() {
        return Err("fans: a sequence has no fans".into());
    }
    if sequence && !spec.flows.is_empty() {
        return Err("flows: a sequence has no flows; its nodes stand in the order of the spec".into());
    }
    if sequence {
        crate::grid::refuse(spec, "a sequence has no grid; its nodes stand in the order of the spec")?;
    }
    if !sequence && spec.style.activations != Activations::Auto {
        return Err("style.activations: activations are drawn in a sequence".into());
    }
    if spec.nodes.is_empty() {
        return Err("the spec has no nodes".into());
    }
    let mut node_ids = HashSet::default();
    for node in &spec.nodes {
        if !node_ids.insert(node.id.as_str()) {
            return Err(format!("node {} is duplicated", node.id));
        }
        if let Some(corner) = &node.corner
            && !is_corner(corner)
        {
            return Err(format!("node {}: corner {corner}: auto, empty or a hex colour #rgb or #rrggbb", node.id));
        }
        if !node.table.is_empty() && !node.children.is_empty() {
            return Err(format!("node {}: a node has a table or children, not both", node.id));
        }
        check_hint(node.hint.as_deref(), &format!("node {}", node.id))?;
        for (index, child) in node.children.iter().enumerate() {
            if child.name.trim().is_empty() {
                return Err(format!("node {}: child {} has no name", node.id, index + 1));
            }
            if child.name.contains('\n') || child.description.as_ref().is_some_and(|text| text.contains('\n')) {
                return Err(format!("node {}: child {} is not one line", node.id, index + 1));
            }
            if let Some(corner) = &child.corner
                && !is_corner(corner)
            {
                return Err(format!("node {}: child {}: corner {corner}: auto, empty or a hex colour #rgb or #rrggbb", node.id, index + 1));
            }
            check_hint(child.hint.as_deref(), &format!("node {}: child {}", node.id, index + 1))?;
        }
        for (index, row) in node.table.iter().enumerate() {
            if row.is_empty() {
                return Err(format!("node {}: row {} of the table has no cells", node.id, index + 1));
            }
            if row.iter().any(|cell| cell.contains('\n')) {
                return Err(format!("node {}: a cell of row {} of the table is not one line", node.id, index + 1));
            }
            for cell in row {
                crate::text::cell_runs(cell)
                    .map_err(|problem| format!("node {}: row {} of the table: {problem}", node.id, index + 1))?;
            }
        }
    }
    // A Gantt chart draws no tags: they are left out with a warning, unchecked.
    if !spec.is_gantt() {
        validate_tags(spec)?;
    }
    let container_ids = container_ids(spec, &node_ids)?;
    for container in &spec.containers {
        check_hint(container.hint.as_deref(), &format!("container {}", container.id))?;
    }
    let mut owner_of: HashMap<&str, &str> = HashMap::default();
    for container in &spec.containers {
        for member in &container.contains {
            // A member is a node or a container first; what is neither may be a relation named by its `id`: a
            // step of a block of a sequence.
            if !node_ids.contains(member.as_str()) && !container_ids.contains(member.as_str()) {
                let relations = spec.relations.iter().filter(|relation| relation.id.as_ref() == Some(member)).count();
                match (relations, sequence) {
                    (1, true) => {}
                    (0, true) => {
                        return Err(format!(
                            "container {}: unknown member {member}; a member is a node, a container or the id of a relation",
                            container.id
                        ));
                    }
                    (0, false) => return Err(format!("container {}: unknown member {member}", container.id)),
                    (1, false) => {
                        return Err(format!(
                            "container {}: relation {member} — blocks of relations are drawn in a sequence",
                            container.id
                        ));
                    }
                    _ => return Err(format!("container {}: {relations} relations have the id {member}", container.id)),
                }
            }
            if let Some(previous) = owner_of.insert(member, &container.id) {
                return Err(format!(
                    "{member} is listed in two containers: {previous} and {}",
                    container.id
                ));
            }
        }
    }
    let fan_ids: HashSet<&str> = spec.fans.iter().map(|fan| fan.id.as_str()).collect();
    for (index, relation) in spec.relations.iter().enumerate() {
        let relation_id = spec.relation_id(index);
        if !node_ids.contains(relation.from.as_str()) || !node_ids.contains(relation.to.as_str()) {
            return Err(format!("relation {relation_id}: unknown end"));
        }
        if relation.from == relation.to && !sequence {
            return Err(format!("relation {relation_id}: self-loops are not supported"));
        }
        if spec.is_gantt() && relation.fan.is_some() {
            return Err(format!("relation {relation_id}: fan — a Gantt chart has no fans"));
        }
        if sequence && relation.fan.is_some() {
            return Err(format!("relation {relation_id}: fan — a sequence has no fans"));
        }
        for (field, mark) in [("activate", relation.activate), ("deactivate", relation.deactivate)] {
            if mark.is_some() && !sequence {
                return Err(format!("relation {relation_id}: {field} — activations are drawn in a sequence"));
            }
        }
        if let Some(fan) = &relation.fan
            && !fan_ids.contains(fan.as_str())
        {
            return Err(format!("relation {relation_id}: unknown fan {fan}"));
        }
        for (field, words) in [("signal", &relation.signal), ("reply", &relation.reply)] {
            let Some(words) = words else { continue };
            if let SignalWords::Several(variants) = words {
                if variants.is_empty() || variants.len() > SIGNAL_WORDS_MAX {
                    return Err(format!(
                        "relation {relation_id}: {field} lists {} variants; it is one word or 1 to {SIGNAL_WORDS_MAX} variants",
                        variants.len()
                    ));
                }
                // Dots without a word are the empty string alone, not a variant among words.
                if variants.iter().any(String::is_empty) {
                    return Err(format!("relation {relation_id}: {field} lists an empty variant"));
                }
            }
            for word in words.words() {
                if word.contains('\n') {
                    return Err(format!("relation {relation_id}: {field} is one line"));
                }
                if word.chars().count() > SIGNAL_WORD_MAX_CHARS {
                    return Err(format!(
                        "relation {relation_id}: {field} \"{word}\" is longer than {SIGNAL_WORD_MAX_CHARS} characters; it is one or two words"
                    ));
                }
            }
        }
        check_hint(relation.hint.as_deref(), &format!("relation {relation_id}"))?;
    }
    let parent_of = spec.parent_container_of();
    let mut flow_ids = HashSet::default();
    for flow in &spec.flows {
        if !flow_ids.insert(flow.id.as_str()) {
            return Err(format!("flow {} is duplicated", flow.id));
        }
        if crate::flows::FlowKind::parse(&flow.kind).is_none() {
            return Err(format!(
                "flow {}: unknown kind {}; kinds: {}",
                flow.id,
                flow.kind,
                crate::flows::KIND_NAMES
            ));
        }
        if flow.items.len() < 2 {
            return Err(format!("flow {}: fewer than two items", flow.id));
        }
        let items: HashSet<&str> = flow.items.iter().map(String::as_str).collect();
        if items.len() != flow.items.len() {
            return Err(format!("flow {}: duplicate item", flow.id));
        }
        for item in &flow.items {
            if !node_ids.contains(item.as_str()) && !container_ids.contains(item.as_str()) {
                return Err(format!("flow {}: unknown item {item}", flow.id));
            }
            // An item inside another item of the same flow: order between them is undefined.
            let mut current = parent_of.get(item);
            while let Some(parent) = current {
                if items.contains(parent.as_str()) {
                    return Err(format!("flow {}: {item} lies inside {parent}", flow.id));
                }
                current = parent_of.get(parent);
            }
        }
        // Strict kinds take nodes of one container: a frame has no single slot, and a group that crosses frames
        // has no fixed relative slots.
        if crate::flows::FlowKind::parse(&flow.kind).is_some_and(|kind| kind.is_strict()) {
            for item in &flow.items {
                if container_ids.contains(item.as_str()) {
                    return Err(format!(
                        "flow {}: container {item} as an item of a {} flow is not supported yet; strict flows take nodes",
                        flow.id, flow.kind
                    ));
                }
                if parent_of.get(item) != parent_of.get(&flow.items[0]) {
                    return Err(format!(
                        "flow {}: items {} and {item} lie in different containers; a {} flow across containers is not supported yet",
                        flow.id, flow.items[0], flow.kind
                    ));
                }
            }
        }
    }
    crate::flows::unfold_strict(&spec.flows)?;
    if !sequence {
        crate::grid::validate(spec)?;
    }
    if sequence {
        let count = spec.containers.len();
        for container in &spec.containers {
            let mut steps = 0;
            let mut above = parent_of.get(&container.id);
            while let Some(parent) = above {
                steps += 1;
                if steps > count {
                    return Err("containers are nested in a cycle".into());
                }
                above = parent_of.get(parent);
            }
        }
        // A block of steps: a container that holds relations, directly or in the blocks inside it. A fault of a
        // block is a fault of every block around it too: the deepest one is named, the one the fault is written in.
        let depth_of = |id: &String| std::iter::successors(parent_of.get(id), |parent| parent_of.get(*parent)).count();
        let mut inner_first: Vec<&SpecContainer> = spec.containers.iter().collect();
        inner_first.sort_by_key(|container| std::cmp::Reverse(depth_of(&container.id)));
        for container in &spec.containers {
            if block_steps(spec, &container.id, count).is_empty() {
                continue;
            }
            for member in &container.contains {
                // A container of nodes inside a block is a mix, named below.
                let holds_nothing = |id: &str| block_steps(spec, id, count).is_empty() && container_places(spec, id, count).is_empty();
                if container_ids.contains(member.as_str()) && holds_nothing(member) {
                    return Err(format!("container {}: block {member} is empty — a block holds relations or blocks", container.id));
                }
            }
        }
        for container in inner_first {
            let steps = block_steps(spec, &container.id, count);
            let (Some(first), Some(last)) = (steps.iter().min(), steps.iter().max()) else {
                // Neither a step nor a node: nothing to draw a frame around, as in other diagrams.
                if container_places(spec, &container.id, count).is_empty() {
                    return Err(format!("container {} is empty", container.id));
                }
                continue;
            };
            if let Some(place) = container_places(spec, &container.id, count).first() {
                return Err(format!(
                    "container {}: it holds node {} and relation {} — a container holds either nodes or relations and blocks",
                    container.id,
                    spec.nodes[*place].id,
                    spec.relation_id(steps[0])
                ));
            }
            if let Some(foreign) = (*first..*last).find(|step| !steps.contains(step)) {
                return Err(format!(
                    "container {}: its steps do not follow one another in the list of relations — {} stands between them",
                    container.id,
                    spec.relation_id(foreign)
                ));
            }
        }
        for container in &spec.containers {
            let places = container_places(spec, &container.id, spec.containers.len());
            let (first, last) = (places.iter().min(), places.iter().max());
            if let (Some(first), Some(last)) = (first, last)
                && last - first + 1 != places.len()
            {
                let between = (*first..*last).find(|place| !places.contains(place)).unwrap_or(*first);
                return Err(format!(
                    "container {}: its nodes do not stand side by side in the row — {} stands between them",
                    container.id, spec.nodes[between].id
                ));
            }
        }
    }
    Ok(())
}

/// Places in the row of the nodes of a container, nested containers included. `depth` bounds the descent: a
/// container that holds itself through its members ends it.
pub(crate) fn container_places(spec: &DiagramSpec, id: &str, depth: usize) -> Vec<usize> {
    let Some(container) = spec.containers.iter().find(|container| container.id == id) else {
        return Vec::new();
    };
    let mut places = Vec::new();
    for member in &container.contains {
        match spec.nodes.iter().position(|node| &node.id == member) {
            Some(place) => places.push(place),
            None if depth > 0 => places.extend(container_places(spec, member, depth - 1)),
            None => {}
        }
    }
    places
}

/// Places in the list of relations of the steps of a container of a sequence, nested blocks included; none for
/// a container of nodes. A member is a relation only when it names neither a node nor a container. `depth`
/// bounds the descent as in `container_places`.
pub(crate) fn block_steps(spec: &DiagramSpec, id: &str, depth: usize) -> Vec<usize> {
    let Some(container) = spec.containers.iter().find(|container| container.id == id) else {
        return Vec::new();
    };
    let mut steps = Vec::new();
    for member in &container.contains {
        if spec.nodes.iter().any(|node| &node.id == member) {
            continue;
        }
        if spec.containers.iter().any(|container| &container.id == member) {
            if depth > 0 {
                steps.extend(block_steps(spec, member, depth - 1));
            }
        } else {
            steps.extend(spec.relations.iter().position(|relation| relation.id.as_ref() == Some(member)));
        }
    }
    steps
}

/// The node types a Gantt node takes: its status.
pub(crate) const STATUSES: [&str; 4] = ["done", "planned", "on-track", "off-track"];

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn spec_from_json(text: &str) -> DiagramSpec {
        let mut spec: DiagramSpec = serde_json::from_str(text).unwrap();
        validate_spec(&spec).unwrap();
        crate::grid::expand(&mut spec);
        spec
    }

    #[test]
    fn a_hint_of_any_element_is_checked_and_names_it() {
        let check = |nodes: &str, rest: &str| validate_spec(&serde_json::from_str::<DiagramSpec>(&format!(r#"{{"nodes":[{nodes}]{rest}}}"#)).unwrap());
        assert!(check(r#"{"id":"a","name":"A","hint":"One <b>word</b>.\n\nTwo."}"#, "").is_ok());
        assert_eq!(check(r#"{"id":"a","name":"A","hint":"a <script>x</script>"}"#, "").unwrap_err().split(':').next(), Some("node a"));
        assert!(check(r#"{"id":"a","name":"A","children":[{"name":"x"},{"name":"y","hint":"<b onclick=1>open"}]}"#, "").unwrap_err().starts_with("node a: child 2: hint"));
        assert!(check(r#"{"id":"a","name":"A"}"#, r#","containers":[{"id":"box","contains":["a"],"hint":" "}]"#).unwrap_err().starts_with("container box: hint"));
        assert!(check(r#"{"id":"a","name":"A","tags":["t"]}"#, r#","tags":[{"id":"t","label":"T","hint":"<style>"}]"#).unwrap_err().starts_with("tag t: hint"));
        assert!(check(r#"{"id":"a","name":"A","row":"r"}"#, r#","grid":{"rows":[{"id":"r","hint":"<a href=javascript:x>"}]}"#).unwrap_err().starts_with("grid: row r: hint"));
    }

    #[test]
    fn rejects_unknown_relation_end() {
        let spec: DiagramSpec = serde_json::from_str(
            r#"{"nodes":[{"id":"a","name":"A"}],"relations":[{"from":"a","to":"b"}]}"#,
        )
        .unwrap();
        assert!(
            validate_spec(&spec)
                .unwrap_err()
                .contains("unknown end")
        );
    }

    #[test]
    fn rejects_member_in_two_containers() {
        let spec: DiagramSpec = serde_json::from_str(
            r#"{"nodes":[{"id":"a","name":"A"}],"containers":[{"id":"x","contains":["a"]},{"id":"y","contains":["a"]}]}"#,
        )
        .unwrap();
        assert!(
            validate_spec(&spec)
                .unwrap_err()
                .contains("two containers")
        );
    }

    #[test]
    fn reads_a_table_and_rejects_an_empty_row() {
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A","table":[["id","uuid","PK"],["name"]]},{"id":"b","name":"B","table":[]}]}"#,
        );
        assert_eq!(spec.nodes[0].table[1], ["name"]);
        assert!(spec.nodes[1].table.is_empty());
        let spec: DiagramSpec =
            serde_json::from_str(r#"{"nodes":[{"id":"a","name":"A","table":[["id"],[]]}]}"#).unwrap();
        assert!(validate_spec(&spec).unwrap_err().contains("node a: row 2"));
    }

    #[test]
    fn a_broken_bold_tag_of_a_cell_names_the_node_and_the_row() {
        let error = |cell: &str| {
            let spec: DiagramSpec = serde_json::from_value(serde_json::json!({
                "nodes": [{"id": "ship", "name": "Ship", "table": [["id"], [cell, "uuid"]]}]
            }))
            .unwrap();
            validate_spec(&spec)
        };
        assert_eq!(
            error("<b>id").unwrap_err(),
            "node ship: row 2 of the table: the cell \"<b>id\" has a <b> without a </b> after it"
        );
        assert_eq!(
            error("id</b>").unwrap_err(),
            "node ship: row 2 of the table: the cell \"id</b>\" has a </b> without a <b> before it"
        );
        assert_eq!(
            error("<b>a <b>b</b></b>").unwrap_err(),
            "node ship: row 2 of the table: the cell \"<b>a <b>b</b></b>\" has a <b> inside a <b>"
        );
        assert!(error("<b>id</b> <i>x</i> a < b").is_ok());
    }

    #[test]
    fn children_are_checked_by_their_node() {
        let node = |children: &str, rest: &str| format!(r#"{{"nodes":[{{"id":"hub","name":"Hub","children":[{children}]{rest}}}]}}"#);
        spec_from_json(&node(r#"{"name":"Berth planner","description":"slots by hull","type":"backend","icon":"go","href":"b.svg"}"#, ""));
        assert_eq!(error_of(&node(r#"{"name":"Crane"}"#, r#","table":[["id"]]"#)), "node hub: a node has a table or children, not both");
        assert_eq!(error_of(&node(r#"{"name":"Crane"},{"name":"  "}"#, "")), "node hub: child 2 has no name");
        assert_eq!(error_of(&node(r#"{"description":"no name"}"#, "")), "node hub: child 1 has no name");
        assert_eq!(error_of(&node(r#"{"name":"Crane\nyard"}"#, "")), "node hub: child 1 is not one line");
        assert_eq!(error_of(&node(r#"{"name":"Crane","description":"lifts\ncargo"}"#, "")), "node hub: child 1 is not one line");
        // An empty list is no children: a table beside it is fine.
        spec_from_json(&node("", r#","table":[["id"]]"#));
    }

    #[test]
    fn a_child_warns_about_the_node_fields_it_does_not_draw() {
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"hub","name":"Hub","children":[{"name":"A","technology":"Go","line":"dashed"},{"name":"B","technology":"Rust","colour":"red"}]},{"id":"b","name":"B"}]}"#,
        );
        // A child draws its border line.
        assert_eq!(field_warnings(&spec), ["node hub: a child does not draw technology"]);
        for field in NODE_FIELDS_OF_NO_CHILD {
            let spec = spec_from_json(&format!(r#"{{"nodes":[{{"id":"n","name":"N","children":[{{"name":"A","{field}":1}}]}}]}}"#));
            assert_eq!(field_warnings(&spec), [format!("node n: a child does not draw {field}")]);
        }
    }

    /// A spec of two nodes with these tags and these node fields of the first node.
    fn tagged(tags: &str, first: &str) -> String {
        format!(r#"{{"tags":[{tags}],"nodes":[{{"id":"dock","name":"Dock"{first}}},{{"id":"tug","name":"Tug","tags":["night"]}}],"containers":[]}}"#)
    }

    #[test]
    fn tags_are_checked_where_they_are_defined_and_carried() {
        let night = r#"{"id":"night","picture":"moon"}"#;
        let spec = spec_from_json(&tagged(&format!(r##"{night},{{"id":"pub","label":"public","color":"#0af","description":"open to captains"}}"##), r#","tags":["pub","night"]"#));
        assert_eq!(spec.tags.len(), 2);
        assert_eq!(spec.nodes[0].tags, ["pub", "night"]);
        assert_eq!(error_of(&tagged(&format!(r#"{night},{night}"#), "")), "tag night: the id is used twice");
        assert_eq!(error_of(&tagged(&format!(r#"{night},{{"id":"late night","label":"late"}}"#), "")), "tag late night: an id has no spaces");
        assert_eq!(error_of(&tagged(&format!(r#"{night},{{"id":"tab\tbed","label":"tab"}}"#), "")), "tag tab\tbed: an id has no spaces");
        assert_eq!(error_of(&tagged(&format!(r#"{night},{{"id":"bare","description":"no plate"}}"#), "")), "tag bare: needs a label or a picture");
        for color in ["teal", "#12", "#12345g", "0af"] {
            let tags = format!(r#"{night},{{"id":"hue","label":"hue","color":"{color}"}}"#);
            assert_eq!(error_of(&tagged(&tags, "")), format!("tag hue: color \"{color}\" is not #rgb or #rrggbb"));
        }
        assert_eq!(error_of(&tagged(&format!(r#"{night},{{"id":"two","label":"two\nlines"}}"#), "")), "tag two: the label is not one line");
        assert_eq!(error_of(&tagged(night, r#","tags":["night","day"]"#)), "node dock: no tag \"day\" in tags");
        // A Gantt chart draws no tags: they are not checked.
        let gantt = r#"{"kind":"gantt","scale":[{"start":"2026-01-01","end":"2026-12-31","unit":"months"}],"tags":[{"id":"x"}],"nodes":[{"id":"a","name":"A","start":"2026-02-01","tags":["y"]}]}"#;
        spec_of(gantt.as_bytes()).unwrap();
    }

    #[test]
    fn tags_warn_where_they_are_not_drawn_or_drawn_once() {
        let tags = r#"{"id":"night","picture":"moon"},{"id":"pub","label":"public"},{"id":"spare","label":"spare"}"#;
        let spec = spec_from_json(&tagged(tags, r#","tags":["pub","night","pub","pub"]"#));
        assert_eq!(field_warnings(&spec), ["node dock: tag \"pub\" is listed twice", "tag spare: no node carries it"]);
        let framed = tagged(r#"{"id":"night","picture":"moon"}"#, "").replace(r#""containers":[]"#, r#""containers":[{"id":"quay","contains":["dock"],"tags":["night"]}]"#);
        assert_eq!(field_warnings(&spec_from_json(&framed)), ["container quay: a container does not draw tags"]);
    }

    fn error_of(text: &str) -> String {
        let spec: DiagramSpec = serde_json::from_str(text).unwrap();
        validate_spec(&spec).unwrap_err()
    }

    #[test]
    fn kind_is_architecture_sequence_or_gantt() {
        spec_from_json(r#"{"kind":"architecture","nodes":[{"id":"a","name":"A"}]}"#);
        assert!(spec_from_json(r#"{"kind":"sequence","nodes":[{"id":"a","name":"A"}]}"#).is_sequence());
        let gantt = r#"{"kind":"gantt","scale":[{"start":"2026-01-01","end":"2026-12-31","unit":"months"}],"nodes":[{"id":"a","name":"A","start":"2026-02-01"}]}"#;
        let gantt = spec_of(gantt.as_bytes()).unwrap();
        assert!(gantt.is_gantt() && gantt.is_direct());
        assert_eq!(gantt.nodes[0].node_type, "planned");
        assert!(error_of(r#"{"kind":"state","nodes":[{"id":"a","name":"A"}]}"#).contains("diagram kind state"));
    }

    #[test]
    fn a_loop_is_a_relation_of_a_sequence_only() {
        let relations = r#""nodes":[{"id":"a","name":"A"}],"relations":[{"from":"a","to":"a"}]"#;
        spec_from_json(&format!(r#"{{"kind":"sequence",{relations}}}"#));
        assert!(error_of(&format!("{{{relations}}}")).contains("self-loops"));
    }

    #[test]
    fn a_sequence_has_no_fans_and_no_flows() {
        let nodes = r#""kind":"sequence","nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}]"#;
        assert!(error_of(&format!(r#"{{{nodes},"fans":[{{"id":"f"}}]}}"#)).starts_with("fans:"));
        assert!(
            error_of(&format!(r#"{{{nodes},"flows":[{{"id":"f","kind":"row","items":["a","b"]}}]}}"#))
                .starts_with("flows:")
        );
        // The fan of a relation is refused as a field of a sequence even before it is looked up.
        let spec: DiagramSpec =
            serde_json::from_str(&format!(r#"{{{nodes},"relations":[{{"id":"x","from":"a","to":"b","fan":"f"}}]}}"#))
                .unwrap();
        let error = validate_spec(&spec).unwrap_err();
        assert!(error.contains("relation x") && error.contains("fan"), "{error}");
    }

    #[test]
    fn containers_of_a_sequence_hold_neighbours() {
        let nodes = r#""kind":"sequence","nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}]"#;
        spec_from_json(&format!(
            r#"{{{nodes},"containers":[{{"id":"in","contains":["b"]}},{{"id":"out","contains":["a","in"]}}]}}"#
        ));
        let error = error_of(&format!(r#"{{{nodes},"containers":[{{"id":"x","contains":["a","c"]}}]}}"#));
        assert!(error.contains("container x") && error.contains("b stands between"), "{error}");
        // The same spec of another kind is fine.
        spec_from_json(r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],"containers":[{"id":"x","contains":["a","c"]}]}"#);
    }

    #[test]
    fn a_block_holds_steps_that_follow_one_another() {
        let nodes = r#""nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"}]"#;
        let relations = r#""relations":[{"id":"one","from":"a","to":"b"},{"id":"two","from":"b","to":"a"},{"from":"a","to":"a"},{"id":"four","from":"a","to":"b"},{"id":"a","from":"b","to":"a"}]"#;
        let with = |containers: &str| format!(r#"{{"kind":"sequence",{nodes},{relations},"containers":[{containers}]}}"#);
        // A block of relations and of a block; the steps of the nested block are counted.
        let spec = spec_from_json(&with(r#"{"id":"in","contains":["two"]},{"id":"out","contains":["one","in"]},{"id":"next","contains":["four"]}"#));
        assert_eq!((block_steps(&spec, "out", 3), block_steps(&spec, "in", 3)), (vec![0, 1], vec![1]));
        assert!(container_places(&spec, "out", 3).is_empty());
        // A foreign step between the steps of a block is named, by its place when it has no id.
        let error = error_of(&with(r#"{"id":"in","contains":["four"]},{"id":"out","contains":["one","two","in"]}"#));
        assert_eq!(error, "container out: its steps do not follow one another in the list of relations — r2 stands between them");
        // A relation without an id cannot be named; a node wins over a relation of the same id.
        assert!(error_of(&with(r#"{"id":"x","contains":["r2"]}"#)).starts_with("container x: unknown member r2; a member is"));
        let spec = spec_from_json(&with(r#"{"id":"x","contains":["a"]}"#));
        assert_eq!((block_steps(&spec, "x", 1), container_places(&spec, "x", 1)), (vec![], vec![0]));
        // A mix, directly and through a container inside.
        let mix = "container x: it holds node b and relation one — a container holds either nodes or relations and blocks";
        assert_eq!(error_of(&with(r#"{"id":"x","contains":["one","b"]}"#)), mix);
        assert_eq!(error_of(&with(r#"{"id":"y","contains":["b"]},{"id":"x","contains":["one","y"]}"#)), mix);
        assert_eq!(error_of(&with(r#"{"id":"y","contains":["one"]},{"id":"x","contains":["b","y"]}"#)), mix);
        // A fault inside a block is named by that block, not by the block around it.
        assert_eq!(error_of(&with(r#"{"id":"out","contains":["in"]},{"id":"in","contains":["one","b"]}"#)), mix.replace("container x", "container in"));
        assert_eq!(
            error_of(&with(r#"{"id":"out","contains":["in"]},{"id":"in","contains":["one","four"]}"#)),
            "container in: its steps do not follow one another in the list of relations — two stands between them"
        );
        // A container with nothing to frame, as in other diagrams.
        assert_eq!(error_of(&with(r#"{"id":"x","contains":[]}"#)), "container x is empty");
        assert_eq!(error_of(&with(r#"{"id":"out","contains":["b","x"]},{"id":"x","contains":[]}"#)), "container x is empty");
        // One block at most; no empty block; no cycle; one relation per id.
        assert_eq!(
            error_of(&with(r#"{"id":"x","contains":["one"]},{"id":"y","contains":["one","two"]}"#)),
            "one is listed in two containers: x and y"
        );
        assert_eq!(
            error_of(&with(r#"{"id":"x","contains":["one","y"]},{"id":"y","contains":[]}"#)),
            "container x: block y is empty — a block holds relations or blocks"
        );
        assert_eq!(
            error_of(&with(r#"{"id":"x","contains":["one","y"]},{"id":"y","contains":["x"]}"#)),
            "containers are nested in a cycle"
        );
        let twice = with(r#"{"id":"x","contains":["one"]}"#).replace(r#""id":"two""#, r#""id":"one""#);
        assert_eq!(error_of(&twice), "container x: 2 relations have the id one");
        // A spec of another kind has no blocks.
        let other = format!(r#"{{{nodes},"relations":[{{"id":"one","from":"a","to":"b"}}],"containers":[{{"id":"x","contains":["one"]}}]}}"#);
        assert_eq!(error_of(&other), "container x: relation one — blocks of relations are drawn in a sequence");
        assert_eq!(error_of(&other.replace(r#"["one"]"#, r#"["none"]"#)), "container x: unknown member none");
    }

    /// Nodes and containers share one namespace: a `contains` naming an id that is a node and a container is
    /// ambiguous, and so is any id they share; a container id listed twice is refused as a node id is.
    #[test]
    fn a_node_and_a_container_take_different_ids() {
        let nodes = r#""nodes":[{"id":"gate","name":"Gate"},{"id":"vault","name":"Vault"}]"#;
        let ambiguous = format!(r#"{{{nodes},"containers":[{{"id":"vault","contains":["gate"]}},{{"id":"zone","contains":["vault"]}}]}}"#);
        assert_eq!(error_of(&ambiguous), "id vault names node vault and container vault; a node and a container take different ids");
        let shared = format!(r#"{{{nodes},"containers":[{{"id":"gate","contains":["vault"]}}]}}"#);
        assert_eq!(error_of(&shared), "id gate names node gate and container gate; a node and a container take different ids");
        let twice = format!(r#"{{{nodes},"containers":[{{"id":"zone","contains":["gate"]}},{{"id":"zone","contains":["vault"]}}]}}"#);
        assert_eq!(error_of(&twice), "container zone is duplicated");
    }

    #[test]
    fn activations_are_a_key_of_the_style_and_marks_of_the_relations_of_a_sequence() {
        let nodes = r#""nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"}]"#;
        let relations = r#""relations":[{"from":"a","to":"b","activate":true},{"id":"back","from":"b","to":"a","deactivate":false}]"#;
        let spec = spec_from_json(&format!(r#"{{"kind":"sequence","style":{{"activations":"marked"}},{nodes},{relations}}}"#));
        assert_eq!(spec.style.activations, Activations::Marked);
        assert_eq!((spec.relations[0].activate, spec.relations[0].deactivate), (Some(true), None));
        assert_eq!((spec.relations[1].activate, spec.relations[1].deactivate), (None, Some(false)));
        // The default is not written back: the style of a spec that does not name the key stays as it was.
        let plain = spec_from_json(&format!(r#"{{"kind":"sequence",{nodes}}}"#));
        assert_eq!(plain.style.activations, Activations::Auto);
        assert_eq!(serde_json::to_string(&plain.style).unwrap(), "{}");
        assert_eq!(serde_json::to_string(&spec.style).unwrap(), r#"{"activations":"marked"}"#);
        // An unknown value names the key and what it takes.
        let unknown = serde_json::from_str::<DiagramSpec>(&format!(r#"{{"kind":"sequence","style":{{"activations":"on"}},{nodes}}}"#));
        assert!(unknown.unwrap_err().to_string().starts_with(r#"style.activations "on": it is "auto", "marked" or "off""#));
        // A spec of another kind draws no activations: the key and the marks are refused, each by its name.
        assert_eq!(error_of(&format!(r#"{{"style":{{"activations":"off"}},{nodes}}}"#)), "style.activations: activations are drawn in a sequence");
        assert_eq!(error_of(&format!("{{{nodes},{relations}}}")), "relation r0: activate — activations are drawn in a sequence");
        let second = relations.replace(r#","activate":true"#, "");
        assert_eq!(error_of(&format!("{{{nodes},{second}}}")), "relation back: deactivate — activations are drawn in a sequence");
        spec_from_json(&format!(r#"{{"style":{{"activations":"auto"}},{nodes}}}"#));
    }

    #[test]
    fn the_keys_of_the_style_are_single_words() {
        let nodes = r#""nodes":[{"id":"a","name":"A"}]"#;
        let spec = spec_from_json(&format!(r#"{{"style":{{"animation":"on","face":"lit","shadow":"on"}},{nodes}}}"#));
        assert_eq!((spec.style.animation, spec.style.face, spec.style.shadow), (Switch::On, Face::Lit, Switch::On));
        assert_eq!(serde_json::to_string(&spec.style).unwrap(), r#"{"animation":"on","face":"lit","shadow":"on"}"#);
        let plain = spec_from_json(&format!("{{{nodes}}}"));
        assert_eq!((plain.style.animation, plain.style.face, plain.style.shadow), (Switch::Off, Face::Plain, Switch::Off));
        let error = |style: &str| serde_json::from_str::<DiagramSpec>(&format!(r#"{{"style":{{{style}}},{nodes}}}"#)).unwrap_err().to_string();
        assert!(error(r#""signal_animation":"on""#).contains("unknown field `signal_animation`"));
        assert!(error(r#""face":"bright""#).contains("unknown variant `bright`"));
        assert!(error(r#""motion":"on""#).contains("unknown field `motion`"));
    }

    #[test]
    fn a_corner_is_auto_empty_or_a_hex_colour() {
        for corner in ["auto", "empty", "#e11", "#E11D48"] {
            spec_from_json(&format!(r#"{{"nodes":[{{"id":"a","name":"A","corner":"{corner}"}}]}}"#));
        }
        for corner in ["full", "#12", "#e11d4", "e11d48", "#e11d4g"] {
            let error = error_of(&format!(r#"{{"nodes":[{{"id":"a","name":"A","corner":"{corner}"}}]}}"#));
            assert_eq!(error, format!("node a: corner {corner}: auto, empty or a hex colour #rgb or #rrggbb"));
        }
    }

    #[test]
    fn a_node_takes_a_volume_and_nothing_else_in_its_style() {
        let node = |style: &str| format!(r#"{{"nodes":[{{"id":"a","name":"A","style":{{{style}}}}}]}}"#);
        assert_eq!(spec_from_json(r#"{"nodes":[{"id":"a","name":"A"}]}"#).nodes[0].style.volume, Volume::Flat);
        for (word, volume) in [("flat", Volume::Flat), ("thin", Volume::Thin), ("thick", Volume::Thick), ("stack", Volume::Stack)] {
            assert_eq!(spec_from_json(&node(&format!(r#""volume":"{word}""#))).nodes[0].style.volume, volume);
        }
        let error = |style: &str| serde_json::from_str::<DiagramSpec>(&node(style)).unwrap_err().to_string();
        assert!(error(r#""volume":"pile""#).starts_with(r#"style.volume "pile": it is "flat", "thin", "thick" or "stack""#));
        assert!(error(r#""depth":"thin""#).starts_with("unknown field `depth`, expected `volume`"));
    }

    #[test]
    fn ignores_unknown_fields() {
        spec_from_json(
            r#"{"title":"T","parent":{"doc":"x"},"nodes":[{"id":"a","name":"A","link":"x"}]}"#,
        );
    }

    /// A spec of the grid: `grid` is the grid object, `nodes` and `rest` the rest of the spec.
    fn gridded(grid: &str, nodes: &str, rest: &str) -> String {
        format!(r#"{{"grid":{grid},"nodes":[{nodes}]{rest}}}"#)
    }

    const LANES: &str = r#"{"rows":[{"id":"crew"},{"id":"port"}]}"#;
    const TABLE: &str = r#"{"rows":[{"id":"crew"},{"id":"port"}],"columns":[{"id":"load"},{"id":"fly"}]}"#;

    /// The lines between the rows and the columns of a table are dashed unless the grid names its `border`.
    #[test]
    fn the_separators_of_a_table_are_dashed_by_default() {
        let border = |grid: &str| spec_from_json(&gridded(grid, r#"{"id":"pilot","name":"Pilot","row":"crew","column":"load"}"#, "")).grid.unwrap().border;
        assert_eq!(border(TABLE), LineStyle::Dashed);
        assert_eq!(border(&TABLE.replace(r#"]}"#, r#"],"border":"solid"}"#)), LineStyle::Solid);
    }

    /// Every error of the grid names what it is about, in the words of the guide.
    #[test]
    fn the_grid_errors_name_their_element() {
        let pilot = r#"{"id":"pilot","name":"Pilot","row":"crew"}"#;
        // An unknown band.
        assert_eq!(error_of(&gridded(LANES, r#"{"id":"pilot","name":"Pilot","row":"deck"}"#, "")), "node pilot: unknown row deck");
        assert_eq!(
            error_of(&gridded(LANES, pilot, r#","containers":[{"id":"dock","column":"fly","contains":["pilot"]}]"#)),
            "container dock: unknown column fly"
        );
        assert_eq!(error_of(r#"{"nodes":[{"id":"pilot","name":"Pilot","row":"crew"}]}"#), "node pilot: row crew — the spec has no grid");
        // A node in no cell.
        assert_eq!(
            error_of(&gridded(LANES, r#"{"id":"pilot","name":"Pilot"}"#, "")),
            "node pilot: no row — every node of a grid with rows names its row"
        );
        assert_eq!(
            error_of(&gridded(TABLE, pilot, "")),
            "node pilot: no column — every node of a grid with columns names its column"
        );
        // A nested node in another cell; a nested container naming a cell; a container across cells.
        let crane = |row: &str| format!(r#"{{"id":"crane","name":"Crane","row":"{row}"}}"#);
        let dock = r#","containers":[{"id":"dock","row":"port","contains":["crane"]}]"#;
        assert_eq!(error_of(&gridded(LANES, &format!("{pilot},{}", crane("crew")), dock)), "node crane: row crew, but its container dock lies in row port");
        spec_from_json(&gridded(LANES, &format!("{pilot},{}", crane("port")), dock));
        let nested = r#","containers":[{"id":"dock","contains":["yard"]},{"id":"yard","row":"port","contains":["crane"]}]"#;
        assert_eq!(error_of(&gridded(LANES, &format!("{pilot},{}", crane("port")), nested)), "container yard: only a top-level container names a cell");
        let across = r#","containers":[{"id":"dock","contains":["pilot","crane"]}]"#;
        assert_eq!(error_of(&gridded(LANES, &format!("{pilot},{}", crane("port")), across)), "container dock: its nodes lie in rows crew and port");
        // Repeated and shared ids.
        assert_eq!(error_of(&gridded(r#"{"rows":[{"id":"crew"},{"id":"crew"}]}"#, pilot, "")), "grid: row crew is listed twice");
        // A band is named by `row` and `column` alone: it may share its id with a container or a node.
        spec_from_json(&gridded(LANES, pilot, r#","containers":[{"id":"crew","contains":["pilot"]}]"#));
        spec_from_json(&gridded(LANES, &format!(r#"{pilot},{{"id":"port","name":"Port","row":"crew"}}"#), ""));
        // A strict flow across cells; a soft one is free to cross.
        let two = format!("{pilot},{}", crane("port"));
        assert_eq!(
            error_of(&gridded(LANES, &two, r#","flows":[{"id":"line","kind":"row","items":["pilot","crane"]}]"#)),
            "flow line: a row flow keeps its items in one cell; pilot and crane lie in different cells"
        );
        spec_from_json(&gridded(LANES, &two, r#","flows":[{"id":"line","kind":"top-to-bottom","items":["pilot","crane"]}]"#));
    }

    /// A sequence and a Gantt chart have no grid: neither a `grid` nor a node naming a row.
    #[test]
    fn a_sequence_and_a_gantt_chart_refuse_the_grid() {
        let sequence = r#"{"kind":"sequence","nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"}]}"#;
        let with = |spec: &str, insert: &str| spec.replacen(r#""nodes""#, &format!(r#"{insert},"nodes""#), 1);
        assert_eq!(error_of(&with(sequence, &format!(r#""grid":{LANES}"#))), "grid: a sequence has no grid; its nodes stand in the order of the spec");
        assert_eq!(error_of(&sequence.replacen(r#""name":"A""#, r#""name":"A","row":"crew""#, 1)), "node a: row — a sequence has no grid");
        let gantt = r#"{"kind":"gantt","scale":[{"start":"2026-01-01","end":"2026-12-31","unit":"months"}],"nodes":[{"id":"a","name":"A","start":"2026-02-01"}]}"#;
        assert_eq!(spec_of(with(gantt, &format!(r#""grid":{LANES}"#)).as_bytes()).unwrap_err(), "grid: a Gantt chart has no grid");
        assert_eq!(spec_of(gantt.replacen(r#""name":"A""#, r#""name":"A","row":"crew""#, 1).as_bytes()).unwrap_err(), "node a: row — a Gantt chart has no grid");
    }

    /// A band's type is checked against the node types and its picture against the picture folder, as a node's.
    #[test]
    fn a_band_type_and_picture_are_checked() {
        let spec = spec_from_json(&gridded(r#"{"rows":[{"id":"crew","type":"boat"}]}"#, r#"{"id":"a","name":"A","row":"crew"}"#, ""));
        let error = crate::drawing::geometry::check_types(&spec, &crate::settings::Settings::for_tests().render).unwrap_err();
        assert!(error.starts_with("row crew: type \"boat\" is not defined in node.types.toml; known types: "), "{error}");
        let spec = spec_from_json(&gridded(r#"{"columns":[{"id":"load","picture":"harbour"}]}"#, r#"{"id":"a","name":"A","column":"load"}"#, ""));
        let error = crate::project::IconFolder::new(None).check_pictures(&spec).unwrap_err();
        assert!(error.starts_with("column load: picture harbour: "), "{error}");
    }

    /// The two warnings of the grid: one row and one column add nothing; an empty band holds no node.
    #[test]
    fn the_grid_warns_about_a_lone_cell_and_an_empty_band() {
        let lone = gridded(r#"{"rows":[{"id":"crew"}],"columns":[{"id":"load"}]}"#, r#"{"id":"a","name":"A","row":"crew","column":"load"}"#, "");
        assert_eq!(field_warnings(&spec_from_json(&lone)), ["grid: one row and one column add nothing; a container does the same"]);
        let empty = gridded(r#"{"rows":[{"id":"crew"},{"id":"idle"},{"id":"port"}]}"#, r#"{"id":"a","name":"A","row":"crew"},{"id":"b","name":"B","row":"port"}"#, "");
        assert_eq!(field_warnings(&spec_from_json(&empty)), ["grid: row idle holds no node"]);
    }
}
