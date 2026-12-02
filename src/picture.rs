//! The picture model: the geometry of a picture in pixels — the renderer computes nothing —, the names a layout gives
//! what its genes count by index, and the routes of a placement as a record for the tools that read them. Shared by the
//! routing, the drawing and the kinds of diagrams. Field reference — docs/reference.md.

use crate::settings::NodeTypeStyle;
use crate::slots::Side;
use crate::spec::{LineStyle, SignalWords, Style, Volume};
use crate::text::TextLine;
use serde::{Deserialize, Serialize};
use crate::hashing::HashMap;
use std::collections::BTreeMap;

pub const GEOMETRY_FORMAT_VERSION: u32 = 2;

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
}

/// Lines of the slot layout and the routes laid on it, for the tools that read a picture's routes (`genetic layout
/// --routes`): a route is valid only while the slot layout is the same. A layout file keeps none.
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
    /// The shape of the node: drawn by the picture from the spec, never read back. A node of the box lacks it.
    #[serde(skip)]
    pub shape: Option<NodeShape>,
}

/// The shape of a node as it is drawn: the shape, the box its outline is drawn in — the whole node, or the square of
/// a figure in its middle — and the room its padding leaves the content, each `[x, y, width, height]`.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeShape {
    pub shape: crate::shapes::Shape,
    pub outline: [f64; 4],
    pub content: [f64; 4],
}

impl NodeGeometry {
    /// The room the content of the node stands in: the box less the padding of its shape.
    pub fn content_box(&self) -> [f64; 4] {
        self.shape.as_ref().map_or([self.x, self.y, self.width, self.height], |shaped| shaped.content)
    }

    /// The body of the outline of a shaped node, flattened: what its lines are drawn on to. None — a box.
    pub fn outline_body(&self, flatness: f64) -> Option<Vec<Vec<[f64; 2]>>> {
        let shaped = self.shape.as_ref()?;
        Some(shaped.shape.outline.as_ref()?.body(shaped.outline, flatness))
    }

    /// The node is a figure: its outline small in the middle of its slot, its text beside it or none.
    pub fn is_figure(&self) -> bool {
        self.shape.as_ref().is_some_and(|shaped| shaped.shape.text.is_figure())
    }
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
    /// The shape of the frame: its outline drawn over the whole frame. Drawn by the picture from the spec, never read
    /// back; a frame of the rounded rectangle lacks it.
    #[serde(skip)]
    pub shape: Option<crate::shapes::Shape>,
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
    /// Where the line crosses other lines and the room its corners keep from them: set by the picture as it draws
    /// the lines, never read or written in a file.
    #[serde(skip)]
    pub crossed: Crossed,
}

/// The points where a line crosses other lines, over or under them, and the room the curve of each of its corners
/// keeps from such a point on either of its pieces, in pixels (`lines::drawn_line`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Crossed {
    pub points: Vec<[f64; 2]>,
    pub room: f64,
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
    /// The other relations the label stands for: of a fan's shared label, the other relations of its fan; of the one
    /// label lines that run on as one show (`drop_bundled_labels`), the relations whose label it is too. The hover
    /// lights them all with the label's own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stands_for: Vec<String>,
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

/// The names of relations by their ends, in their order: `from>to#n`, n counts the relations of one pair from 1.
pub fn pair_keys<'a>(pairs: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<String> {
    let mut seen: HashMap<(&str, &str), usize> = HashMap::default();
    pairs
        .map(|(from, to)| {
            let count = seen.entry((from, to)).or_default();
            *count += 1;
            format!("{from}>{to}#{}", *count)
        })
        .collect()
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

/// Two ends of relations at one side of a node box nearer than their strokes reach there — a head, half a band's body
/// or its head, as `multiport_reach` gives them — and `gap` between them: they touch, and two lines read as one. Ends
/// of one way at one point of one look (`LineKey::compatible`) are one line. `genetic check` reads the same.
pub(crate) struct TouchingEnds {
    pub edges: [usize; 2],
    /// By relation of `edges`: whether the end is its source end.
    pub sources: [bool; 2],
    pub node: usize,
    pub at: [f64; 2],
    pub apart: f64,
    pub least: f64,
}

/// An end stands on a side of a box this near it, and two ends nearer than this stand at one point, pixels: the
/// rounding of the picture.
pub(crate) const END_TOLERANCE: f64 = 0.25;

pub(crate) fn touching_ends(edges: &[EdgeGeometry], boxes: &[crate::pixels::Rect], reach: &[[f64; 2]], keys: &[Option<crate::looks::LineKey>], gap: f64) -> Vec<TouchingEnds> {
    // Every end on a side of a box: the box and the side, the axis along it, the relation and its end, the point, its
    // reach.
    let mut ends: Vec<((usize, usize), usize, usize, bool, [f64; 2], f64)> = Vec::new();
    for (edge, line) in edges.iter().enumerate() {
        let count = line.points.len();
        if count < 2 {
            continue;
        }
        for (source, point) in [(true, line.points[0]), (false, line.points[count - 1])] {
            let on = |a: f64, b: f64| (a - b).abs() <= END_TOLERANCE;
            let within = |value: f64, low: f64, high: f64| value >= low - END_TOLERANCE && value <= high + END_TOLERANCE;
            let side = boxes.iter().enumerate().filter(|(_, rect)| rect.x1 - rect.x0 > END_TOLERANCE && rect.y1 - rect.y0 > END_TOLERANCE).find_map(|(node, rect)| {
                let across = [(on(point[0], rect.x0), 0, 1), (on(point[0], rect.x1), 1, 1), (on(point[1], rect.y0), 2, 0), (on(point[1], rect.y1), 3, 0)];
                across.into_iter().find(|&(at, _, along)| at && within(point[along], if along == 1 { rect.y0 } else { rect.x0 }, if along == 1 { rect.y1 } else { rect.x1 })).map(|(_, side, along)| ((node, side), along))
            });
            let Some((side, along)) = side else { continue };
            let half = reach.get(edge).map_or(crate::looks::RELATION_WIDTH / 2.0, |reach| reach[usize::from(!source)]);
            ends.push((side, along, edge, source, point, half));
        }
    }
    let mut found = Vec::new();
    for (index, &(side, along, first, first_source, a, first_half)) in ends.iter().enumerate() {
        for &(other_side, _, second, second_source, b, second_half) in &ends[index + 1..] {
            if other_side != side || second == first {
                continue;
            }
            let apart = (a[along] - b[along]).abs();
            let key = |edge: usize| keys.get(edge).unwrap_or(&None);
            let one_line = apart < END_TOLERANCE && first_source == second_source && crate::looks::LineKey::compatible(key(first), key(second), first_source);
            let least = first_half + second_half + gap;
            if !one_line && apart < least - END_TOLERANCE {
                found.push(TouchingEnds { edges: [first, second], sources: [first_source, second_source], node: side.0, at: a, apart, least });
            }
        }
    }
    found
}
