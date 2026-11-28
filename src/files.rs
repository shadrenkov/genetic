//! Engine formats: the layout and in-memory geometry.
//! The layout keeps the placement of the picture: its routes are the placement laid afresh, so geometry and SVG are
//! rebuilt from it without a search.
//! The picture carries its layout as one line of JSON; a layout is also read from a JSON file, pretty or not.
//! Geometry holds the picture in pixels: the renderer computes nothing. Field reference — docs/reference.md.

use crate::evolution::SearchStats;
use crate::genes::Genes;
use crate::settings::NodeTypeStyle;
use crate::slots::Side;
use crate::spec::{LineStyle, SignalWords, Style, Volume};
use crate::text::TextLine;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const LAYOUT_FORMAT_VERSION: u32 = 1;
pub const GEOMETRY_FORMAT_VERSION: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayoutFile {
    pub format_version: u32,
    pub engine_version: String,
    /// Hash of the spec the layout was built from, its styles left out.
    pub spec_hash: String,
    /// Hash of the structure the search worked on (`DiagramGraph::structure_hash`): while it is the spec's, `draw`
    /// draws from the layout without a search. None — a layout not written by a search.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structure_hash: Option<String>,
    pub random_seed: u32,
    pub score: ScoreRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<SearchStats>,
    pub genes: Genes,
    /// Slot layout and routes, written by older engines: read and not used. A picture's routes are its placement laid
    /// afresh, and a layout written now carries none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing: Option<RoutingRecord>,
    /// Nodes, relations and split fans of the genes by name: they carry a previous layout onto a new spec.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ids: Option<LayoutIds>,
}

/// Names of what the genes reference by index. Relation — `from>to#n`, n is its index among relations of the same pair;
/// fan — sorted names of its relations.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LayoutIds {
    pub nodes: Vec<String>,
    pub edges: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub split_fans: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loose_fans: Vec<Vec<String>>,
    /// The fans of `genes.fan_hub_sides` by their index in the genes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub hub_fans: BTreeMap<usize, Vec<String>>,
}

/// Lines of the slot layout and routes: a route is valid only while the slot layout is the same.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutingRecord {
    pub width_rails: usize,
    pub height_rails: usize,
    pub column_starts: Vec<i32>,
    pub row_starts: Vec<i32>,
    pub routes: Vec<RouteRecord>,
    /// Hub paths when routing over hubs: redraw lays them onto rails again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hub_paths: Vec<HubPathRecord>,
}

/// Hub path: port sides and offsets, hubs with the direction of the step that entered each.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubPathRecord {
    pub edge: String,
    pub source_side: Side,
    pub source_offset: i32,
    pub target_side: Side,
    pub target_offset: i32,
    pub steps: Vec<[usize; 2]>,
}

/// Relation route: port sides and offsets and bends in rails from the source port to the target port.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteRecord {
    pub edge: String,
    pub source_side: Side,
    pub source_offset: i32,
    pub target_side: Side,
    pub target_offset: i32,
    pub points: Vec<[i32; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScoreRecord {
    pub total: f64,
    pub parts: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeometryFile {
    pub format_version: u32,
    pub engine_version: String,
    pub spec_hash: String,
    /// The text of the spec file as it was read: the picture carries it, so the spec can be taken back out of it.
    #[serde(skip)]
    pub spec_text: Option<String>,
    /// The layout the picture is drawn from, one line of JSON: the picture carries it, so it can be drawn again and
    /// carried onto a new spec. None for a sequence and a Gantt chart.
    #[serde(skip)]
    pub layout_text: Option<String>,
    pub title: String,
    /// Canvas width and height in pixels.
    pub view_box: [f64; 2],
    pub nodes: Vec<NodeGeometry>,
    /// Outer frames before nested ones.
    pub frames: Vec<FrameGeometry>,
    pub edges: Vec<EdgeGeometry>,
    pub legend: Option<LegendGeometry>,
    /// Diagram node types from settings: icons and colours. Format 1 did not carry them: nodes render without a type.
    #[serde(default)]
    pub node_types: BTreeMap<String, NodeTypeStyle>,
    /// The `style` block of the spec: what moves on the picture and how the nodes look.
    #[serde(default)]
    pub style: Style,
    /// Trunks of a sequence: the line under each node its relations start from and end on. Other diagrams have
    /// none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trunks: Vec<TrunkGeometry>,
    /// Activations of a sequence: the bars on the trunks. Other diagrams have none, and a sequence that
    /// switches them off.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub activations: Vec<BarGeometry>,
    /// A Gantt chart: what it draws besides its nodes, arrows and legend. Other diagrams have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gantt: Option<GanttGeometry>,
    /// The colours of the tags the nodes carry, in the order of the tags of the spec. A diagram without tags has
    /// none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<TagStyle>,
    /// The table of a grid drawn as a table. Other diagrams have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<GridGeometry>,
}

/// The table of a grid: its outer rectangle around the strips of the titles and the cells, the lines between its
/// rows and its columns, the borders of its strips, and a title cell per row and per column. Its cells are frames
/// with `cell` set: not seen, they keep the hover of their nodes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridGeometry {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// The left and the top of the cells: the strip of the row titles ends at the one, of the column titles at the
    /// other. They are the left and the top of the table without a strip.
    pub cells: [f64; 2],
    /// The width of the separators, the borders of the strips and the outer border.
    pub stroke: f64,
    /// The lines between neighbouring rows and between neighbouring columns, across the whole table, the title
    /// strips included, in pieces: none runs across an area.
    pub separators: Vec<GridLine>,
    /// The borders of the strips of the titles towards the cells, across the whole table.
    pub rules: Vec<GridLine>,
    /// The title cells: of the rows top to bottom, then of the columns left to right.
    pub titles: Vec<BandTitleGeometry>,
    /// The pale fills of the typed rows and columns, under the lines: a row and a column both typed add up.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tints: Vec<GridTint>,
    /// The titles of the areas of the map, each in the top-left corner of its block, as a lane has its title.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub areas: Vec<BandTitleGeometry>,
}

/// A line of a table between two rows or two columns, or the border of a title strip: from, to, and its line — the
/// line of the band on either side that sets one, of two the earlier; else the border of the grid, solid for the
/// border of a strip.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct GridLine {
    pub points: [[f64; 2]; 2],
    #[serde(default)]
    pub line: LineStyle,
}

/// The pale fill of a typed row or column: its band across the whole table, its title cell with it, in the fill of
/// its type. Its corners on the corners of the table are rounded as the table is; it dims with its title cell.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridTint {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(rename = "type")]
    pub band_type: String,
    /// The corners — top-left, top-right, bottom-right, bottom-left — that stand on a corner of the table.
    pub rounded: [bool; 4],
    /// The places of the frames of its cells in `frames`.
    pub cells: Vec<usize>,
    /// The tint of a typed area over its block, not of a band.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub area: bool,
}

/// The title cell of a row or a column of a table: its rectangle; the picture on its left; the block of its title,
/// with the number plate and the type mark before the first line, and the description under it; the frames of its
/// cells, whose brightness it follows.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BandTitleGeometry {
    /// The types its band is made of, the nearest first: its classes `type-<id>`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lineage: Vec<String>,
    pub id: String,
    /// A row's title, in the strip on the left; else a column's, in the strip on top.
    pub row: bool,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// The block of the lines, the mark and the plate: its top-left corner, size and font.
    pub text: TextBoxGeometry,
    /// The digits of a leading step number, on a plate before the first line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    pub lines: Vec<String>,
    /// From the baseline of one line to the next.
    pub line_step: f64,
    /// The block of the description under the title: its top-left corner, size and font.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<TextBoxGeometry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub description_lines: Vec<String>,
    /// From the baseline of one line of the description to the next.
    #[serde(default)]
    pub description_step: f64,
    /// The picture of the band, left of its title as in the head of a node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<PictureGeometry>,
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub band_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    /// The hint of the element, its text as the spec gives it: the picture carries it, the hint script shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// The places of the frames of its cells in `frames`.
    pub cells: Vec<usize>,
}

/// A Gantt chart beyond its nodes — the bars and diamonds — and its arrows: the periods of the scale with the
/// header over them, the columns of the group labels, the bands of the groups, the shape and the label of every
/// node and the today line.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GanttGeometry {
    pub periods: Vec<PeriodGeometry>,
    /// The row of the period labels: its top and its height.
    pub header_y: f64,
    pub header_height: f64,
    /// The columns left of the scale, left to right, each its left edge and its width: the turned labels of the
    /// outer groups, when a group holds groups, and the labels of the groups.
    pub left_columns: Vec<[f64; 2]>,
    /// Bands of the groups, top to bottom; an outer group after the bands inside it.
    pub bands: Vec<BandGeometry>,
    /// One per node of the geometry, in the same order.
    pub items: Vec<GanttItem>,
    /// The text of the labels of the nodes and of the periods.
    pub font: f64,
    /// From one line of a label to the next.
    pub line_step: f64,
    /// The depth of the wave of a bar end cut at the edge of the scale.
    pub wave: f64,
    /// The today line; none when today lies outside the scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub today: Option<TodayGeometry>,
    /// The spec fixes today: the line stays on its day, the script does not move it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub today_fixed: bool,
    /// The stroke of the today line and the side of the triangles at its ends, also for a line the script shows.
    pub today_width: f64,
    pub today_mark: f64,
    /// From one line of a group label to the next.
    pub group_line_step: f64,
    /// How much what a pointer does not light fades: 0 — not at all.
    pub hover_fade: f64,
}

/// A period of the scale: its label, its first moment and its length in minutes from 1970-01-01 00:00, its left
/// edge and width.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeriodGeometry {
    pub label: String,
    pub start: i64,
    pub length: i64,
    /// Its left edge is a major line: the first edge of the scale, or the start of a period of the next order.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub major: bool,
    pub x: f64,
    pub width: f64,
}

/// The band of a group across the chart, or of the works outside every group. `depth` — 0 for a group at the
/// top, 1 for a group inside an outer one. `tint` — 0 or 1, alternating from band to band. `turned` — the band of
/// an outer group: it covers the bands inside it and its label runs upwards in its narrow column.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BandGeometry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    pub depth: usize,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub tint: u8,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turned: bool,
    /// The label and its lines; a band without a label has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<TextBoxGeometry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
    /// The description under the label and its lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<TextBoxGeometry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub description_lines: Vec<String>,
    /// The picture left of the label, as in a node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<PictureGeometry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    /// The hint of the group, over its label, its text as the spec gives it: the picture carries it, the hint script shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// The shape of a node of a Gantt chart, in the box of its node, and its label: the box, the lines, where it
/// stands, whether it was cut with `…`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GanttItem {
    pub node: String,
    pub shape: GanttShape,
    pub label: TextBoxGeometry,
    pub lines: Vec<String>,
    pub place: LabelPlace,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    /// The picture before the label, about two lines of it high.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<PictureGeometry>,
    /// The part of a bar that is done, from 0 to 1: a deeper fill over its left part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<f64>,
}

/// A bar of a work: `point` — the depth of its pointed right end and of the notch of its left end; `notch` — its
/// start is notched, back to back with the bar before it in its row, else straight; a cut end stands out of the
/// scale and ends in a wave. A diamond of a milestone.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GanttShape {
    Bar {
        point: f64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        notch: bool,
        cut_left: bool,
        cut_right: bool,
    },
    Diamond,
}

/// Where the label of a node of a Gantt chart stands: inside its bar, after its shape, before it, under it or over it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LabelPlace {
    Inside,
    After,
    Before,
    Below,
    Above,
}

/// The today line at a day: its x, from the top of the header to the bottom of the bands.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TodayGeometry {
    pub x: f64,
    pub top: f64,
    pub bottom: f64,
    /// The moment of today in minutes from 1970-01-01 00:00.
    pub moment: i64,
}

/// Activation of a node of a sequence: a bar on its trunk, a rectangle. `depth` — 0 for a bar centred on the
/// trunk, more for a bar nested on another one and shifted to the right.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BarGeometry {
    pub node: String,
    pub depth: usize,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Trunk of a node of a sequence: a vertical line from the bottom of the node down past its last relation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrunkGeometry {
    pub node: String,
    pub from: [f64; 2],
    pub to: [f64; 2],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeGeometry {
    pub id: String,
    #[serde(rename = "type")]
    pub node_type: String,
    /// The types the node is made of, the nearest first: its classes `type-<id>`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lineage: Vec<String>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub name: TextLine,
    pub description: Option<TextLine>,
    pub technology: Option<TextLine>,
    pub icon: Option<String>,
    /// Picture of the node: its name and its square. Geometry of older versions lacks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<PictureGeometry>,
    pub href: Option<String>,
    /// The hint of the element, its text as the spec gives it: the picture carries it, the hint script shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default)]
    pub line: LineStyle,
    /// Cut lower right corner: `auto`, `empty` or a hex colour. A node without it lacks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner: Option<String>,
    /// Table of the node under its texts. A node without a table lacks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<TableGeometry>,
    /// The children of the node, framed under its texts. A node without children lacks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children: Option<ChildrenGeometry>,
    /// The plates of the tags of the node, at its bottom. A node without tags lacks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<TagsGeometry>,
    /// The top and the height of the room the texts of a plain node stand in when it is not the whole node: the
    /// slot of the model centred in a slot that has grown. A node whose texts stand in the whole of it lacks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_room: Option<[f64; 2]>,
    /// The volume under the face: a tile or a stack of cards. A flat node lacks it.
    #[serde(default, skip_serializing_if = "is_flat")]
    pub volume: Volume,
}

fn is_flat(volume: &Volume) -> bool {
    *volume == Volume::Flat
}

/// Table of a node: the height of the top block of the node, with the rule under it; the left edge of every
/// column; the baseline of the first row, the step of the rows and their font; the rows with their cells as
/// they are drawn.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableGeometry {
    pub top_height: f64,
    pub columns: Vec<f64>,
    pub y: f64,
    pub step: f64,
    pub size: f64,
    pub rows: Vec<Vec<String>>,
}

/// The children of a node: the frames, one under another, share their left edge and width; the type marks and the
/// brand icons share their columns and their side.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChildrenGeometry {
    /// Height of the top block of the node: its texts stand in it, as over a table.
    pub top_height: f64,
    pub x: f64,
    pub width: f64,
    /// The left edge of the type marks and of the brand icons, and their side.
    pub mark_x: f64,
    pub icon_x: f64,
    pub mark: f64,
    /// The legs of the cut corner of a child.
    pub corner: f64,
    pub items: Vec<ChildGeometry>,
}

/// One child of a node: its frame, its texts with their baselines, its colours, its marks and its link.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChildGeometry {
    /// The types it is made of, the nearest first: its classes `type-<id>`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lineage: Vec<String>,
    /// The top of the frame and its height.
    pub y: f64,
    pub height: f64,
    /// The left edge of the texts.
    pub text_x: f64,
    pub name: ChildText,
    /// The second line, muted. A child without a description lacks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<ChildText>,
    /// The top of the type mark and of the brand icon: they stand on the line of the name.
    pub mark_y: f64,
    /// The type of the child: its border and its type mark. A child without one takes its parent's border, no mark.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub node_type: Option<String>,
    /// The class suffix of the fill, of the child's type, or `none`, on the parent's type: `{child}-{parent}`.
    pub tone: String,
    /// The class suffix of the border: the child's type, or the parent's.
    pub stroke: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    /// The hint of the element, its text as the spec gives it: the picture carries it, the hint script shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// The cut corner the author gave the child: `auto`, `empty` or a hex colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner: Option<String>,
    /// The border line of the frame; none — solid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<crate::spec::LineStyle>,
}

/// The tags of a node: its plates, line by line, left to right.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagsGeometry {
    /// Height of the top block of the node: its texts stand in it, as over a table.
    pub top_height: f64,
    pub plates: Vec<PlateGeometry>,
}

/// The plate of a tag: its box, what it shows, and the colours it takes by its place among the tags of the diagram.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlateGeometry {
    /// The id of the tag.
    pub tag: String,
    /// The place of the tag among the tags of the diagram: the class of its colours.
    pub index: usize,
    /// The left and top edges of the plate, its width and height.
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// The label and its baseline; a plate of a picture alone lacks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<ChildText>,
    /// The left edge of the label.
    pub label_x: f64,
    /// The tag's picture in its square. A plate without a picture lacks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<PictureGeometry>,
    /// The radius of the corners.
    pub corner: f64,
    /// The hint of the tag, on each of its plates, its text as the spec gives it: the picture carries it, the hint script shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// The colours of a tag of the diagram, by its place among the tags: the fill of its plates and the colour of their
/// label and picture, `[light, dark]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagStyle {
    pub index: usize,
    pub fill: [String; 2],
    pub text: [String; 2],
}

/// A line of the text of a child: the text, its font and its baseline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChildText {
    pub text: String,
    pub size: f64,
    pub y: f64,
}

/// Node picture: the file name without extension and the square the drawing is fitted into.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PictureGeometry {
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub size: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrameGeometry {
    pub id: String,
    /// The types it is made of, the nearest first: its classes `type-<id>`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lineage: Vec<String>,
    pub label: String,
    /// Nesting height: 1 — no frames inside.
    pub depth: usize,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub title: TextBoxGeometry,
    pub href: Option<String>,
    /// The hint of the container or the band, over its title and its own empty area — of a block of steps, over its title and its border —, its text as the spec gives it: the picture carries it, the hint script shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// Container type: frame colours of a node type. Without it the frame is neutral.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub frame_type: Option<String>,
    #[serde(default)]
    pub line: LineStyle,
    /// The title starts with a step number drawn on a plate: a band of the grid only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub step_badge: bool,
    /// A cell of a table: the table draws its borders and its titles; the frame is not seen and has no title.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cell: bool,
    /// A band of the grid drawn as a frame — a lane, a phase or an empty band: untyped, it takes the colours of
    /// the type grid, as the table of a grid does.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub band: bool,
    /// A band of the grid drawn as a frame that sets no line of its own: the line of the borders it shares with the
    /// bands beside it, the `border` of the grid. None for a band with a line of its own, whose line it shares, and
    /// for every other frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub divider: Option<LineStyle>,
    /// A block of steps of a sequence: the ids of its relations, those of nested blocks counted. A frame around
    /// nodes has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
}

/// Label plate: rectangle and font.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextBoxGeometry {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub size: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EdgeGeometry {
    pub id: String,
    /// The types it is made of, the nearest first: its classes `type-<id>`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lineage: Vec<String>,
    pub from: String,
    pub to: String,
    /// Relation style variant: `default`.
    pub variant: String,
    #[serde(default)]
    pub line: LineStyle,
    /// Orthogonal polyline from a side of node `from` to a side of node `to`.
    pub points: Vec<[f64; 2]>,
    pub label: Option<EdgeLabelGeometry>,
    /// Target address of the relation. Geometry of older versions lacks it.
    #[serde(default)]
    pub href: Option<String>,
    /// Main relation: where it crosses a secondary one, the secondary line gets the gap.
    #[serde(default)]
    pub primary: bool,
    /// Word carried by the signal dots from `from` to `to`, or its variants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<SignalWords>,
    /// Dots that travel back, from `to` to `from`, and their word or its variants; an empty word — dots alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<SignalWords>,
    /// Hint of the relation, its text as the spec gives it: the picture carries it on the relation, the hint script
    /// shows it under the pointer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// The type whose relation look the line takes — its own, else its source node's; none — the line of every
    /// relation. The look itself is in the node types of the geometry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The multiport: the line's offset across the pieces it shares at a port with lines of other looks, in pixels,
    /// to the right of the line walked from its source; 0 — on its routed place.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub lane: f64,
    /// The fan the relation belongs to; none — a relation of no fan. The picture does not draw it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fan: Option<String>,
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EdgeLabelGeometry {
    /// Label lines separated by newlines.
    pub text: String,
    /// Technology: bottom line in square brackets. Geometry of older versions lacks it.
    #[serde(default)]
    pub technology: Option<String>,
    /// The first line starts with a step number drawn on a plate.
    #[serde(default)]
    pub step_badge: bool,
    #[serde(flatten)]
    pub text_box: TextBoxGeometry,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LegendGeometry {
    pub title: String,
    pub x: f64,
    pub title_y: f64,
    pub items: Vec<LegendItemGeometry>,
    /// The tags the nodes carry, in the order of the tags of the spec, in the flow of the items: only when some tag has
    /// a meaning.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<LegendTagGeometry>,
    /// The right end of the last row of items, pixels: what stands on that row right of it meets no item.
    #[serde(default)]
    pub end: f64,
}

/// A tag in the legend: its plate as a node shows it, then its meaning on the baseline of the row.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LegendTagGeometry {
    pub plate: PlateGeometry,
    /// The meaning of the tag; empty for a tag without one.
    pub description: String,
    /// The left edge of the meaning and the baseline of its row.
    pub x: f64,
    pub baseline: f64,
    /// The caption of a group of marks names every member, for the hover: the types of its looks and the tags of its
    /// plates. Empty on a mark without a caption and on a group of one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LegendItemGeometry {
    #[serde(rename = "type")]
    pub node_type: String,
    pub label: String,
    pub x: f64,
    pub baseline: f64,
    /// The length of the sample of the type's relation line, after the swatch: a type relations carry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<f64>,
    /// The swatch of the type's nodes: false for a type only relations carry.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub swatch: bool,
    /// The label of a group of looks names every look of it, for the hover. Empty on a look without a label and on a
    /// group of one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<String>,
}

fn yes() -> bool {
    true
}

fn is_yes(value: &bool) -> bool {
    *value
}

pub fn write_json<T: Serialize>(file: &Path, value: &T) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|error| format!("{}: {error}", file.display()))?;
    std::fs::write(file, format!("{text}\n"))
        .map_err(|error| format!("{}: {error}", file.display()))
}

/// A layout from a file: a picture gives the layout it carries, any other file is the layout as JSON.
pub fn read_layout(file: &Path) -> Result<LayoutFile, String> {
    read_layout_carried(file).map(|(layout, _)| layout)
}

/// A layout from a file, and for a picture also the text it carries, word for word: drawn again, the picture carries
/// the same text and so the same bytes.
pub fn read_layout_carried(file: &Path) -> Result<(LayoutFile, Option<String>), String> {
    let text = std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?;
    layout_of_text(&text).map_err(|error| format!("{}: {error}", file.display()))
}

/// The layout of the text of a file: of a picture, the layout it carries and that text; else the text as JSON.
fn layout_of_text(text: &str) -> Result<(LayoutFile, Option<String>), String> {
    let carried = match is_picture(text) {
        true => Some(layout_in(text).ok_or("the picture carries no layout")?),
        false => None,
    };
    let layout = serde_json::from_str(carried.as_deref().unwrap_or(text)).map_err(|error| error.to_string())?;
    Ok((layout, carried))
}

/// A picture by its content: markup, not JSON.
fn is_picture(text: &str) -> bool {
    text.trim_start().starts_with('<')
}

/// The element that carries the text of the spec file, word for word, at the end of the picture.
pub(crate) const SPEC_OPEN: &str = r#"<metadata id="genetic-spec"><![CDATA["#;
pub(crate) const SPEC_CLOSE: &str = "]]></metadata>";
/// The element that carries the layout of a picture of the search, one line of JSON, right after the spec.
pub(crate) const LAYOUT_OPEN: &str = r#"<metadata id="genetic-layout"><![CDATA["#;
pub(crate) const LAYOUT_CLOSE: &str = SPEC_CLOSE;
/// A CDATA section cannot hold its own end: the text is cut there and goes on in the next section.
pub(crate) const CDATA_END: &str = "]]>";
pub(crate) const CDATA_SPLIT: &str = "]]]]><![CDATA[>";

/// The text of the spec a picture carries, word for word as its file was: its metadata, else the root cell of the
/// draw.io diagram it carries — written with it, or saved by draw.io. None in a picture drawn without one, and in
/// one whose diagram draw.io saved compressed.
pub fn spec_in(svg: &str) -> Option<String> {
    carried(svg, SPEC_OPEN, SPEC_CLOSE).or_else(|| crate::drawio::carried(svg, crate::drawio::SPEC_MARK))
}

/// The layout a picture of the search carries, one line of JSON, read as the spec is; none in a sequence, a Gantt
/// chart and a picture drawn without one.
pub fn layout_in(svg: &str) -> Option<String> {
    carried(svg, LAYOUT_OPEN, LAYOUT_CLOSE).or_else(|| crate::drawio::carried(svg, crate::drawio::LAYOUT_MARK))
}

/// The text of a metadata element of the picture, its CDATA sections joined back.
fn carried(svg: &str, open: &str, close: &str) -> Option<String> {
    let start = svg.find(open)? + open.len();
    let length = svg[start..].find(close)?;
    Some(svg[start..start + length].replace(CDATA_SPLIT, CDATA_END))
}

/// The layout as the picture carries it: one line of JSON.
pub fn layout_line(layout: &LayoutFile) -> Result<String, String> {
    serde_json::to_string(layout).map_err(|error| format!("layout: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use crate::spec::tests::spec_from_json;

    /// A layout whose ids hold the end of a CDATA section.
    const LAYOUT: &str = r#"{"format_version":1,"engine_version":"0.1.0","spec_hash":"hash","random_seed":1,
        "score":{"total":189.89666666666668,"parts":{"length":49.0}},
        "stats":{"evaluations":10,"generations":1,"milliseconds":2,"cpu_milliseconds":3,"threads":1},
        "genes":{"row":[0,1],"column":[0,0],"extra_column_rails":[],"extra_row_rails":[],"routing_order":"primary-first",
        "routing_seed":7,"avoided_sides":{},"split_fans":[]},
        "ids":{"nodes":["a]]>b","c"],"edges":["a]]>b>c#0"]}}"#;

    /// A picture drawn with a spec and a layout: every node and relation of the spec, both carried at its end.
    fn picture(layout_text: Option<String>) -> String {
        let settings = Settings::for_tests();
        let text = r#"{"kind":"sequence","nodes":[{"id":"a]]>b","name":"A"},{"id":"c","name":"C"}],"relations":[{"from":"a]]>b","to":"c"}]}"#;
        let spec = spec_from_json(text);
        let sizes = crate::sequence::sequence_sizes(&spec, &settings);
        let mut geometry = crate::sequence::build_sequence(&spec, "hash", &sizes, &settings).unwrap();
        geometry.spec_text = Some(text.to_string());
        geometry.layout_text = layout_text;
        crate::svg::render_svg(&geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence)
    }

    /// The picture gives back the line it carries word for word, the end of a CDATA section in it too, and the
    /// layout of that line; its spec stays its own.
    #[test]
    fn a_picture_gives_back_its_layout_word_for_word() {
        let layout: LayoutFile = serde_json::from_str(LAYOUT).unwrap();
        let line = layout_line(&layout).unwrap();
        assert!(!line.contains('\n') && line.contains("a]]>b"));
        let svg = picture(Some(line.clone()));
        assert!(svg.find(r#"<metadata id="genetic-spec">"#).unwrap() < svg.find(r#"<metadata id="genetic-layout">"#).unwrap());
        assert_eq!(layout_in(&svg).as_deref(), Some(line.as_str()));
        assert!(spec_in(&svg).unwrap().starts_with(r#"{"kind":"sequence""#));
        let (read, carried) = layout_of_text(&svg).unwrap();
        assert_eq!(carried.as_deref(), Some(line.as_str()));
        assert_eq!(layout_line(&read).unwrap(), line);
        assert_eq!(read.ids.unwrap().nodes[0], "a]]>b");
    }

    /// A layout JSON is read as it is, pretty or one line; a picture without a layout says so.
    #[test]
    fn a_layout_comes_from_json_or_from_a_picture_that_carries_one() {
        let layout: LayoutFile = serde_json::from_str(LAYOUT).unwrap();
        let pretty = serde_json::to_string_pretty(&layout).unwrap();
        let (read, carried) = layout_of_text(&pretty).unwrap();
        assert_eq!((layout_line(&read).unwrap(), carried), (layout_line(&layout).unwrap(), None));
        let bare = picture(None);
        assert!(!bare.contains("genetic-layout"));
        assert_eq!(layout_of_text(&bare).err().as_deref(), Some("the picture carries no layout"));
    }

    /// The picture carries the spec word for word, the end of a CDATA section in it too, and gives it back.
    #[test]
    fn a_picture_gives_back_its_spec_word_for_word() {
        let text = "{\"title\": \"a]]>b\"}\n";
        let carried = format!("<svg>\n  {SPEC_OPEN}{}{SPEC_CLOSE}\n</svg>\n", text.replace(CDATA_END, CDATA_SPLIT));
        assert_eq!(spec_in(&carried).as_deref(), Some(text));
        assert_eq!(carried.matches(CDATA_END).count(), 2);
        assert_eq!(spec_in("<svg></svg>"), None);
    }
}
