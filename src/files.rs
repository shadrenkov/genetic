//! Engine formats: the layout file `<name>-layout.json` and in-memory geometry.
//! The layout keeps the best candidate's genes and routes: geometry and SVG can be rebuilt from them without search.
//! Geometry holds the picture in pixels: the renderer computes nothing. Field reference — docs/reference.md.

use crate::evolution::SearchStats;
use crate::genes::Genes;
use crate::graph::DiagramGraph;
use crate::settings::NodeTypeStyle;
use crate::spec::{LineStyle, SignalWords, Style};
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
    /// Hash of the spec file the layout was built from.
    pub spec_hash: String,
    /// Source version label from the caller (flag --source-version); its meaning is irrelevant to the engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_version: Option<String>,
    pub random_seed: u32,
    pub score: ScoreRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<SearchStats>,
    pub genes: Genes,
    /// Grid and routes of the best candidate. The search reuses parent routes, so the same genes can
    /// route differently; redraw uses these.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing: Option<RoutingRecord>,
    /// Nodes, relations and split fans of the genes by name: they carry a previous layout onto a new spec.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ids: Option<LayoutIds>,
}

impl LayoutFile {
    /// Relations the routing record names as split at their source, as indexes of the graph, sorted.
    pub fn recorded_split(&self, graph: &DiagramGraph) -> Vec<usize> {
        let Some(record) = &self.routing else { return Vec::new() };
        let mut split: Vec<usize> = record
            .split_at_source
            .iter()
            .filter_map(|id| graph.edges.iter().position(|edge| &edge.id == id))
            .collect();
        split.sort_unstable();
        split.dedup();
        split
    }

    /// A layout written before the set became a gene: its genes take the set of its routing record.
    pub fn adopt_recorded_split(&mut self, graph: &DiagramGraph) {
        if self.genes.split_at_source.is_empty() {
            self.genes.split_at_source = self.recorded_split(graph);
        }
    }
}

/// Names of what the genes reference by index. Relation — `from>to#n`, n is its index among relations of the same pair;
/// fan — sorted names of its relations.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LayoutIds {
    pub nodes: Vec<String>,
    pub edges: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub split_fans: Vec<Vec<String>>,
}

/// Grid lines and routes: a route is valid only while the grid is the same.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutingRecord {
    pub grid_width: usize,
    pub grid_height: usize,
    pub column_starts: Vec<i32>,
    pub row_starts: Vec<i32>,
    pub routes: Vec<RouteRecord>,
    /// Hub paths when routing over hubs: redraw lays them onto rails again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hub_paths: Vec<HubPathRecord>,
    /// Relations that split at their source, by id: layouts written before the set became a gene keep it here.
    /// Read only; see `LayoutFile::adopt_recorded_split`.
    #[serde(default, skip_serializing)]
    pub split_at_source: Vec<String>,
}

/// Hub path: port sides and offsets, hubs with the direction of the step that entered each.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubPathRecord {
    pub edge: String,
    pub source_side: usize,
    pub source_offset: i32,
    pub target_side: usize,
    pub target_offset: i32,
    pub steps: Vec<[usize; 2]>,
}

/// Relation route: port sides and offsets and bends in rails from the source port to the target port.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteRecord {
    pub edge: String,
    pub source_side: usize,
    pub source_offset: i32,
    pub target_side: usize,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_version: Option<String>,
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
    /// The `style` block of the spec: what moves on the picture.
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
    #[serde(default)]
    pub line: LineStyle,
    /// Cut lower right corner: `auto`, `empty` or a hex colour. A node without it lacks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner: Option<String>,
    /// Table of the node under its texts. A node without a table lacks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<TableGeometry>,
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
    pub label: String,
    /// Nesting height: 1 — no frames inside.
    pub depth: usize,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub title: TextBoxGeometry,
    pub href: Option<String>,
    /// Container type: frame colours of a node type. Without it the frame is neutral.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub frame_type: Option<String>,
    #[serde(default)]
    pub line: LineStyle,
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
    /// Hint of the relation: a block of text shown while the pointer is on the relation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<HintGeometry>,
}

/// Hint block: its rectangle, its lines and how its place was found.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HintGeometry {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// 0 — beside the label or the middle of the relation; 1 — anywhere free; 2 — a block of another shape;
    /// 3 — no free place, the block covers what it should not.
    pub level: u8,
    /// Lines of pieces; an empty line stands between paragraphs.
    pub lines: Vec<Vec<HintSpan>>,
    /// Leader: from the mark of the hint on the relation's line to the rule of the block, with at most one break;
    /// the mark alone when no way is free.
    #[serde(default)]
    pub leader: Vec<[f64; 2]>,
    /// The rule of the block the leader comes to.
    #[serde(default)]
    pub rule: HintRule,
}

/// The rule of a hint block: a bar along the left edge of its text, the leader comes from the left; a shelf along
/// the top edge, the leader comes from above. Never at the right or at the bottom.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HintRule {
    #[default]
    Left,
    Top,
}

/// A piece of a hint line; `mark` — a marked word, drawn in the colour of the source node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HintSpan {
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mark: bool,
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LegendItemGeometry {
    #[serde(rename = "type")]
    pub node_type: String,
    pub label: String,
    pub x: f64,
    pub baseline: f64,
}

pub fn write_json<T: Serialize>(file: &Path, value: &T) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|error| format!("{}: {error}", file.display()))?;
    std::fs::write(file, format!("{text}\n"))
        .map_err(|error| format!("{}: {error}", file.display()))
}

pub fn read_json<T: for<'de> Deserialize<'de>>(file: &Path) -> Result<T, String> {
    let text =
        std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?;
    serde_json::from_str(&text).map_err(|error| format!("{}: {error}", file.display()))
}
