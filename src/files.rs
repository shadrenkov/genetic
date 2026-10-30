//! Engine formats: the layout and in-memory geometry.
//! The layout keeps the best candidate's genes and routes: geometry and SVG can be rebuilt from them without search.
//! The picture carries its layout as one line of JSON; a layout is also read from a JSON file, pretty or not.
//! Geometry holds the picture in pixels: the renderer computes nothing. Field reference — docs/reference.md.

use crate::evolution::SearchStats;
use crate::genes::Genes;
use crate::graph::DiagramGraph;
use crate::settings::NodeTypeStyle;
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
        true => Some(crate::svg::layout_in(text).ok_or("the picture carries no layout")?),
        false => None,
    };
    let layout = serde_json::from_str(carried.as_deref().unwrap_or(text)).map_err(|error| error.to_string())?;
    Ok((layout, carried))
}

/// A picture by its content: markup, not JSON.
fn is_picture(text: &str) -> bool {
    text.trim_start().starts_with('<')
}

/// The layout as the picture carries it: one line of JSON.
pub fn layout_line(layout: &LayoutFile) -> Result<String, String> {
    serde_json::to_string(layout).map_err(|error| format!("layout: {error}"))
}

pub fn read_json<T: for<'de> Deserialize<'de>>(file: &Path) -> Result<T, String> {
    let text =
        std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?;
    serde_json::from_str(&text).map_err(|error| format!("{}: {error}", file.display()))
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
        crate::svg::render_svg(&geometry, &crate::icons::IconFolder::new(None), &settings.render, &settings.sequence)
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
        assert_eq!(crate::svg::layout_in(&svg).as_deref(), Some(line.as_str()));
        assert!(crate::svg::spec_in(&svg).unwrap().starts_with(r#"{"kind":"sequence""#));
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
}
