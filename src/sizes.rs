//! Diagram element sizes in rails: node, relation label, frame paddings and title positions.
//! Reads size settings and spec texts; the layout works only with these numbers.

use crate::genes::Genes;
use crate::graph::DiagramGraph;
use crate::settings::SizeSettings;
use crate::spec::{DiagramSpec, SpecNode};
use crate::text::{self, NameFit, NodeText};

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

/// Nodes whose text does not fit even the widest width, by what is wrong: a description cut to the lines the name
/// leaves, a name cut to two lines, a technology line wider than the node.
#[derive(Debug, Clone, Default)]
pub struct TooLong {
    pub descriptions: Vec<String>,
    pub names: Vec<String>,
    pub technologies: Vec<String>,
    /// A cell of the table is cut to its column.
    pub tables: Vec<String>,
    /// The table has more rows than the advised number; it is drawn whole.
    pub long_tables: Vec<String>,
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
    /// Nodes whose text is cut or runs out of the node at the widest width.
    pub too_long: TooLong,
    /// Cells of height every node takes: 1 without a table, more when the table needs the room.
    pub node_span: Vec<i32>,
    /// Rails of height of every node's box: the node height without a table, the room its texts and table need
    /// with one. A tall box ends where its table ends; the rest of its span stays empty.
    pub node_box_height: Vec<i32>,
    /// What a name may do before the nodes widen: the rule the common width was found by, and the one the
    /// lines of every node are fitted by.
    pub name_fit: NameFit,
}

impl RailSizes {
    pub fn new(spec: &DiagramSpec, settings: &SizeSettings) -> RailSizes {
        RailSizes::with_names(spec, settings, text::NAME_ON_ONE_LINE)
    }

    /// The sizes of a diagram whose names follow a rule of their own: what a name may do before the nodes widen.
    pub fn with_names(spec: &DiagramSpec, settings: &SizeSettings, name_fit: NameFit) -> RailSizes {
        let rail = settings.rail_pixels;
        let node_height_pixels = (settings.node_height_pixels / (2.0 * rail)).ceil() * 2.0 * rail;
        let (node_width_pixels, mut too_long) =
            common_node_width_pixels(spec, settings, node_height_pixels, name_fit);
        let (cell, gap) = (node_height_pixels, settings.row_gap_rails as f64 * rail);
        let node_height = (node_height_pixels / rail).round() as i32;
        let (node_span, node_box_height): (Vec<i32>, Vec<i32>) = spec
            .nodes
            .iter()
            .map(|node| {
                if node.table.is_empty() {
                    return (1, node_height);
                }
                let table = node_table_layout(node, node_width_pixels, node_height_pixels, name_fit);
                if table.cut {
                    too_long.tables.push(node.id.clone());
                }
                if node.table.len() > settings.table_rows_advice {
                    too_long.long_tables.push(node.id.clone());
                }
                // The smallest number of cells, with the corridors between them, that holds the height.
                let span = (((table.height + gap) / (cell + gap)).ceil() as i32).max(1);
                let box_height = if span == 1 { node_height } else { ((table.height / rail).ceil() as i32).max(node_height) };
                (span, box_height)
            })
            .unzip();
        let mut frame_pad_variants_pixels = settings.frame_pad_variants_pixels.clone();
        frame_pad_variants_pixels.push(settings.frame_pad_step_pixels);
        RailSizes {
            rail_pixels: rail,
            node_width_pixels,
            node_width: (node_width_pixels / rail).round() as i32,
            node_height,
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
            too_long,
            node_span,
            node_box_height,
            name_fit,
        }
    }

    /// Cells of height a node takes, from its top cell down.
    pub fn span_of(&self, node: usize) -> i32 {
        self.node_span.get(node).copied().unwrap_or(1)
    }

    /// Rails of height of a node's box, from its top.
    pub fn box_height_of(&self, node: usize) -> i32 {
        self.node_box_height.get(node).copied().unwrap_or(self.node_height)
    }

    /// Container rectangles with `same_size` stretching. A container holds the cells its tall nodes cover, so its
    /// rectangle reaches the last of them.
    pub fn container_rects(&self, graph: &DiagramGraph, genes: &Genes) -> Vec<CellRect> {
        crate::flows::container_rects(graph, genes)
    }

    /// Relation label variants on one, two and three lines; plate size in rails.
    pub fn edge_label_shapes(
        &self,
        label: Option<&str>,
        technology: Option<&str>,
    ) -> Vec<text::EdgeLabelShape> {
        text::edge_label_shapes(label, technology, self.step_badges, text::EDGE_LABEL_FONT, text::EDGE_LABEL_MAX_LINES)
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
        graph
            .containers
            .iter()
            .map(|container| self.frame_offsets_of(container.nesting_height, &container.label, container.typed, pad_step_pixels))
            .collect()
    }

    /// Paddings and title of one frame by its nesting height — 1 with no frame inside — its title and whether it
    /// has a type. pad_step_pixels — padding step; None — the default step from settings.
    pub fn frame_offsets_of(&self, nesting_height: usize, label: &str, typed: bool, pad_step_pixels: Option<f64>) -> FrameOffsets {
        let rail = self.rail_pixels;
        let pad_step = pad_step_pixels.unwrap_or(self.frame_pad_step_pixels);
        let depth = nesting_height as f64;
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
            title_width: (text::frame_title_width(label) + if typed { text::FRAME_TITLE_MARK_ADVANCE } else { 0.0 }) / rail,
            title_height: FRAME_TITLE_HEIGHT / rail,
        }
    }
}

fn node_text(node: &SpecNode) -> NodeText<'_> {
    NodeText {
        name: &node.name,
        description: node.description.as_deref(),
        technology: node.technology.as_deref(),
        has_icon: node.icon.is_some(),
        has_picture: node.picture.is_some(),
    }
}

/// Width the text of a node has in a node this wide: all of it, or what is left beside the picture.
fn text_width_of(node: &SpecNode, width: f64, node_height: f64) -> f64 {
    match node.picture {
        Some(_) => text::width_beside_picture(width, node_height),
        None => width,
    }
}

/// Table of a node in a node this wide, with one cell of this height: its columns, its cut cells and the height
/// the node needs.
pub fn node_table_layout(node: &SpecNode, node_width: f64, node_height: f64, name_fit: NameFit) -> text::TableLayout {
    let lines = text::node_lines(&node_text(node), text_width_of(node, node_width, node_height), name_fit);
    text::table_layout(&node.table, &lines, node.picture.is_some(), node_width, node_height)
}

/// Common node width: the smallest multiple of two rails at which every node fits as it is — the name as
/// `name_fit` lets it stand, on one line at its preferred font in most diagrams, the description on the lines the
/// name leaves, three under a name of one line, the table with every cell whole; the text of a node with a picture has the
/// width left beside the picture. A diagram with a table may grow wider than one without.
/// Returns the width and, at the widest one, the nodes whose text is cut.
fn common_node_width_pixels(
    spec: &DiagramSpec,
    settings: &SizeSettings,
    node_height: f64,
    name_fit: NameFit,
) -> (f64, TooLong) {
    let text_width = |node: &SpecNode, width: f64| text_width_of(node, width, node_height);
    let step = settings.rail_pixels * 2.0;
    let widest = if spec.nodes.iter().any(|node| !node.table.is_empty()) {
        settings.node_width_max_table_pixels
    } else {
        settings.node_width_max_pixels
    };
    let mut width = (settings.node_width_min_pixels / step).ceil() * step;
    while width <= widest {
        if spec.nodes.iter().all(|node| {
            text::node_fits_width(&node_text(node), text_width(node, width), name_fit)
                && (node.table.is_empty() || text::table_node_width(&node.table) <= width)
        }) {
            return (width, TooLong::default());
        }
        width += step;
    }
    width -= step;
    let mut too_long = TooLong::default();
    for node in &spec.nodes {
        let (text, room) = (node_text(node), text_width(node, width));
        let lines = text::node_lines(&text, room, name_fit);
        if lines.description_cut {
            too_long.descriptions.push(node.id.clone());
        }
        if lines.name_cut {
            too_long.names.push(node.id.clone());
        }
        if !text::technology_fits(&text, room) {
            too_long.technologies.push(node.id.clone());
        }
    }
    (width, too_long)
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
