//! Diagram element sizes in rails: node, relation label, frame paddings and title positions.
//! Reads size settings and spec texts; the layout works only with these numbers.

use crate::graph::DiagramGraph;
use crate::settings::SizeSettings;
use crate::spec::DiagramSpec;
use crate::text::{self, NodeText};

/// Frame title: plate height, gap above the top node, inset from the frame edge, gap between
/// titles of nested frames, minimum top padding and bottom padding — in pixels.
const FRAME_TITLE_HEIGHT: f64 = text::FRAME_TITLE_HEIGHT;
const FRAME_TITLE_CLEARANCE: f64 = 4.0;
const FRAME_TITLE_INSET: f64 = text::FRAME_TITLE_INSET;
const FRAME_MIN_TOP_PAD: f64 = 22.0;
const FRAME_BOTTOM_PAD: f64 = 20.0;
/// Extra bottom padding per nesting level: bottoms of nested frames spread apart.
const FRAME_BOTTOM_STEP: f64 = 12.0;

/// Cell rectangle of a container: first and last row and column of its nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRect {
    pub first_row: i32,
    pub last_row: i32,
    pub first_column: i32,
    pub last_column: i32,
}

/// Frame paddings around member nodes and its title position, in rails.
#[derive(Debug, Clone, Copy)]
pub struct FrameOffsets {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
    /// Title: offset from the frame's top-left corner and size.
    pub title_dx: f64,
    pub title_dy: f64,
    pub title_width: f64,
    pub title_height: f64,
}

#[derive(Debug, Clone)]
pub struct RailSizes {
    pub rail_pixels: f64,
    pub node_width_pixels: f64,
    pub node_width: i32,
    pub node_height: i32,
    pub column_gap: i32,
    pub row_gap: i32,
    pub margin: i32,
    pub route_clearance: i32,
    pub frame_gap: f64,
    pub frame_clearance: f64,
    pub port_straight: i32,
    pub min_run: i32,
    pub label_clearance: f64,
    /// Relation labels starting with a step number get a badge.
    pub step_badges: bool,
    /// Frame paddings tried by compaction, from tight to normal; the last one is normal.
    pub frame_pad_variants_pixels: Vec<f64>,
    frame_pad_step_pixels: f64,
    /// Nodes whose labels do not fit even the widest width.
    pub nodes_too_long: Vec<String>,
    /// Nodes whose description does not fit three lines even at the widest width: the diagram fails.
    pub descriptions_too_long: Vec<String>,
}

impl RailSizes {
    pub fn new(spec: &DiagramSpec, settings: &SizeSettings) -> RailSizes {
        let rail = settings.rail_pixels;
        let (node_width_pixels, nodes_too_long, descriptions_too_long) =
            common_node_width_pixels(spec, settings);
        let node_height_pixels = (settings.node_height_pixels / (2.0 * rail)).ceil() * 2.0 * rail;
        let mut frame_pad_variants_pixels = settings.frame_pad_variants_pixels.clone();
        frame_pad_variants_pixels.push(settings.frame_pad_step_pixels);
        RailSizes {
            rail_pixels: rail,
            node_width_pixels,
            node_width: (node_width_pixels / rail).round() as i32,
            node_height: (node_height_pixels / rail).round() as i32,
            column_gap: settings.column_gap_rails,
            row_gap: settings.row_gap_rails,
            margin: settings.margin_rails,
            route_clearance: settings.route_clearance_rails,
            frame_gap: settings.frame_gap_rails,
            frame_clearance: settings.frame_clearance_pixels / rail,
            port_straight: settings.port_straight_rails,
            min_run: settings.min_run_rails,
            label_clearance: settings.label_clearance_pixels / rail,
            step_badges: settings.step_badges,
            frame_pad_variants_pixels,
            frame_pad_step_pixels: settings.frame_pad_step_pixels,
            nodes_too_long,
            descriptions_too_long,
        }
    }

    /// Relation label variants on one, two and three lines; plate size in rails.
    pub fn edge_label_shapes(
        &self,
        label: Option<&str>,
        technology: Option<&str>,
    ) -> Vec<text::EdgeLabelShape> {
        text::edge_label_shapes(label, technology, self.step_badges)
            .into_iter()
            .map(|shape| text::EdgeLabelShape {
                width: shape.width / self.rail_pixels,
                height: shape.height / self.rail_pixels,
                ..shape
            })
            .collect()
    }

    /// Frame paddings: left, right and top — step × nesting height, top at least the room for the title;
    /// bottom 20 px plus a bottom step per nesting level, so bottoms of nested frames do not merge.
    /// The frame title always sits in its top-left corner, whatever is inside.
    /// pad_step_pixels — padding step; None — the default step from settings.
    pub fn frame_offsets(
        &self,
        graph: &DiagramGraph,
        _rects: &[CellRect],
        pad_step_pixels: Option<f64>,
    ) -> Vec<FrameOffsets> {
        let rail = self.rail_pixels;
        let pad_step = pad_step_pixels.unwrap_or(self.frame_pad_step_pixels);
        graph
            .containers
            .iter()
            .map(|container| {
                let depth = container.nesting_height as f64;
                let pad = pad_step * depth;
                let top = pad
                    .max(FRAME_MIN_TOP_PAD)
                    .max(FRAME_TITLE_INSET + FRAME_TITLE_HEIGHT + FRAME_TITLE_CLEARANCE);
                FrameOffsets {
                    left: pad / rail,
                    right: pad / rail,
                    top: top / rail,
                    bottom: (FRAME_BOTTOM_PAD + FRAME_BOTTOM_STEP * (depth - 1.0)) / rail,
                    title_dx: FRAME_TITLE_INSET / rail,
                    title_dy: FRAME_TITLE_INSET / rail,
                    title_width: (text::frame_title_width(&container.label)
                        + if container.typed { text::FRAME_TITLE_MARK_ADVANCE } else { 0.0 })
                        / rail,
                    title_height: FRAME_TITLE_HEIGHT / rail,
                }
            })
            .collect()
    }
}

/// Common node width: the smallest multiple of two rails that fits all labels, with descriptions in
/// three lines. Returns the width, nodes with long labels and nodes with long descriptions.
fn common_node_width_pixels(
    spec: &DiagramSpec,
    settings: &SizeSettings,
) -> (f64, Vec<String>, Vec<String>) {
    let step = settings.rail_pixels * 2.0;
    fn node_text(node: &crate::spec::SpecNode) -> NodeText<'_> {
        NodeText {
            name: &node.name,
            description: node.description.as_deref(),
            technology: node.technology.as_deref(),
            has_icon: node.icon.is_some(),
        }
    }
    let mut width = (settings.node_width_min_pixels / step).ceil() * step;
    while width <= settings.node_width_max_pixels {
        if spec
            .nodes
            .iter()
            .all(|node| text::node_fits_width(&node_text(node), width))
        {
            return (width, Vec::new(), Vec::new());
        }
        width += step;
    }
    width -= step;
    let descriptions_too_long: Vec<String> = spec
        .nodes
        .iter()
        .filter(|node| !text::description_fits(&node_text(node), width))
        .map(|node| node.id.clone())
        .collect();
    let too_long = spec
        .nodes
        .iter()
        .filter(|node| {
            !text::node_fits_width(&node_text(node), width)
                && !descriptions_too_long.contains(&node.id)
        })
        .map(|node| node.id.clone())
        .collect();
    (width, too_long, descriptions_too_long)
}

/// Cell rectangle of a container from its nodes' cells.
pub fn container_cell_rect(
    graph: &DiagramGraph,
    container: usize,
    row: &[i32],
    column: &[i32],
) -> CellRect {
    let mut rect = CellRect {
        first_row: i32::MAX,
        last_row: i32::MIN,
        first_column: i32::MAX,
        last_column: i32::MIN,
    };
    for &node in &graph.containers[container].all_nodes {
        rect.first_row = rect.first_row.min(row[node]);
        rect.last_row = rect.last_row.max(row[node]);
        rect.first_column = rect.first_column.min(column[node]);
        rect.last_column = rect.last_column.max(column[node]);
    }
    rect
}
