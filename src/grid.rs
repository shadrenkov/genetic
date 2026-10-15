//! Rail grid: lines one rail apart; nodes are blocks of lines, corridors between node columns and rows
//! have their own line counts. Reads node cells and sizes, yields coordinates, crossing flags,
//! frame rectangles and node ports.
//!
//! A crossing is a grid point (x, y), index y × width + x. Crossing flags:
//!   BLOCKED — node, frame title or frame corner: routes do not pass;
//!   HORIZONTAL_FRAME_BAND — band of a horizontal frame border: only a vertical pass without turning;
//!   VERTICAL_FRAME_BAND — band of a vertical border: only a horizontal pass without turning.

use crate::genes::Genes;
use crate::graph::DiagramGraph;
use crate::sizes::{CellRect, FrameOffsets, RailSizes};
use std::collections::HashMap;

pub const BLOCKED: u8 = 1;
pub const HORIZONTAL_FRAME_BAND: u8 = 2;
pub const VERTICAL_FRAME_BAND: u8 = 4;

/// Sides and directions: 0 right, 1 down, 2 left, 3 up.
pub const STEP_X: [i32; 4] = [1, 0, -1, 0];
pub const STEP_Y: [i32; 4] = [0, 1, 0, -1];
pub const OPPOSITE_SIDE: [usize; 4] = [2, 3, 0, 1];

/// Node rectangle in rails.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeBox {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

/// Frame title in rails: top-left corner and size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TitleBox {
    pub x0: f64,
    pub y0: f64,
    pub width: f64,
    pub height: f64,
}

/// Container frame in rails: border, rectangle of inner nodes and title.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameRect {
    pub container: usize,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub inner: NodeBox,
    pub title: TitleBox,
}

/// Port: a crossing on the node border, a side and a straight piece outwards to the exit crossing.
#[derive(Debug, Clone)]
pub struct Port {
    pub id: usize,
    pub node: usize,
    pub side: usize,
    /// Distance from the start of the side in rails.
    pub offset: i32,
    pub x: i32,
    pub y: i32,
    pub crossing: usize,
    /// Exit crossing: end of the straight piece at the port.
    pub exit_crossing: usize,
    /// Crossings of the straight piece from the port outwards, excluding the port.
    pub stub: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct RailGrid {
    pub width: usize,
    pub height: usize,
    /// Start of a node column by column index, in rails.
    pub column_starts: Vec<i32>,
    pub row_starts: Vec<i32>,
    pub flags: Vec<u8>,
    pub node_boxes: Vec<NodeBox>,
    pub frame_rects: Vec<FrameRect>,
    pub ports: Vec<Port>,
    /// Node ports by side.
    pub ports_by_node: Vec<[Vec<usize>; 4]>,
    port_by_key: HashMap<(usize, usize, i32), usize>,
}

impl RailGrid {
    pub fn crossing_count(&self) -> usize {
        self.width * self.height
    }

    pub fn crossing_at(&self, x: i32, y: i32) -> usize {
        y as usize * self.width + x as usize
    }

    pub fn crossing_position(&self, crossing: usize) -> (i32, i32) {
        (
            (crossing % self.width) as i32,
            (crossing / self.width) as i32,
        )
    }

    /// Cell column hit by vertical line x: a node column and the corridor after it.
    pub fn column_of(&self, x: i32) -> usize {
        self.column_starts
            .partition_point(|&start| start <= x)
            .saturating_sub(1)
    }

    /// Cell row hit by horizontal line y.
    pub fn row_of(&self, y: i32) -> usize {
        self.row_starts
            .partition_point(|&start| start <= y)
            .saturating_sub(1)
    }

    /// Port with the same node, side and offset: carries a parent route onto a child's grid.
    pub fn port_with_key(&self, node: usize, side: usize, offset: i32) -> Option<&Port> {
        self.port_by_key
            .get(&(node, side, offset))
            .map(|&id| &self.ports[id])
    }

    /// Grids match in size and column and row lines: routes of one are valid for the other.
    pub fn same_lines_as(
        &self,
        width: usize,
        height: usize,
        column_starts: &[i32],
        row_starts: &[i32],
    ) -> bool {
        self.width == width
            && self.height == height
            && self.column_starts == column_starts
            && self.row_starts == row_starts
    }
}

/// Corridor room required by fan spines and relation labels: corridor index → rails.
pub struct CorridorNeeds<'a> {
    pub fan_column_rails: &'a HashMap<i32, i32>,
    pub fan_row_rails: &'a HashMap<i32, i32>,
    pub label_column_rails: &'a HashMap<i32, i32>,
    /// Added rails widen a corridor beyond the room it needs; false — they only raise its plain gap.
    pub extra_over_room: bool,
}

/// Builds the grid for genes: column and row coordinates, flags, frames, ports.
pub fn build_rail_grid(
    graph: &DiagramGraph,
    genes: &Genes,
    needs: &CorridorNeeds,
    sizes: &RailSizes,
) -> RailGrid {
    let (row, column) = (&genes.row, &genes.column);
    // Container rectangles with same_size stretching: a frame may be larger than its nodes.
    let rects: Vec<CellRect> = sizes.container_rects(graph, genes);
    // The grid covers the cells of the nodes and of the frames: a stretched frame may end to the right of or below
    // the last node, and its empty cells are columns and rows of the grid like any other.
    let last_column = rects.iter().map(|rect| rect.last_column).chain(column.iter().copied()).max();
    // A node covers the rows of its span, from its cell down. The genes hold a cell for every covered row after
    // the cells of the nodes; the boxes, the ports and the hubs are those of the nodes alone.
    let nodes = 0..graph.real_nodes;
    let last_row_of = |node: usize| row[node] + sizes.span_of(node) - 1;
    let last_row = rects.iter().map(|rect| rect.last_row).chain(nodes.clone().map(last_row_of)).max();
    let column_count = (last_column.expect("there are nodes") + 1) as usize;
    let row_count = (last_row.expect("there are nodes") + 1) as usize;
    let frames = sizes.frame_offsets(graph, &rects, None);

    // The corridor before a column holds right frames of the previous column, left frames of this column and room for lines.
    let mut right_frames_at = vec![0f64; column_count + 1];
    let mut left_frames_at = vec![0f64; column_count + 1];
    let mut bottom_frames_at = vec![0f64; row_count + 1];
    let mut top_frames_at = vec![0f64; row_count + 1];
    for (container, rect) in rects.iter().enumerate() {
        let frame = &frames[container];
        let right = (rect.last_column + 1) as usize;
        right_frames_at[right] = right_frames_at[right].max(frame.right);
        left_frames_at[rect.first_column as usize] =
            left_frames_at[rect.first_column as usize].max(frame.left);
        let bottom = (rect.last_row + 1) as usize;
        bottom_frames_at[bottom] = bottom_frames_at[bottom].max(frame.bottom);
        top_frames_at[rect.first_row as usize] =
            top_frames_at[rect.first_row as usize].max(frame.top);
    }
    let extra = |rails: &[i32], index: usize| rails.get(index).copied().unwrap_or(0);
    let column_corridor: Vec<i32> = (0..=column_count)
        .map(|index| {
            let frame_space = (right_frames_at[index]
                + left_frames_at[index]
                + if right_frames_at[index] > 0.0 && left_frames_at[index] > 0.0 {
                    sizes.frame_gap
                } else {
                    0.0
                })
            .ceil() as i32;
            let edge_gap = if index == 0 || index == column_count {
                sizes.margin
            } else {
                sizes.column_gap
            };
            let key = index as i32;
            let added = extra(&genes.extra_column_rails, index);
            let (inside, outside) = if needs.extra_over_room { (0, added) } else { (added, 0) };
            outside + (edge_gap + inside)
                .max(frame_space + sizes.route_clearance * 2)
                .max(
                    needs.fan_column_rails.get(&key).copied().unwrap_or(0)
                        + right_frames_at[index].ceil() as i32,
                )
                .max(
                    needs.label_column_rails.get(&key).copied().unwrap_or(0)
                        + (right_frames_at[index] + left_frames_at[index]).ceil() as i32,
                )
        })
        .collect();
    let row_corridor: Vec<i32> = (0..=row_count)
        .map(|index| {
            let frame_space = (bottom_frames_at[index]
                + top_frames_at[index]
                + if bottom_frames_at[index] > 0.0 && top_frames_at[index] > 0.0 {
                    sizes.frame_gap
                } else {
                    0.0
                })
            .ceil() as i32;
            let edge_gap = if index == 0 || index == row_count {
                sizes.margin
            } else {
                sizes.row_gap
            };
            let added = extra(&genes.extra_row_rails, index);
            let (inside, outside) = if needs.extra_over_room { (0, added) } else { (added, 0) };
            outside + (edge_gap + inside)
                .max(frame_space + sizes.route_clearance * 2)
                .max(
                    needs
                        .fan_row_rails
                        .get(&(index as i32))
                        .copied()
                        .unwrap_or(0)
                        + bottom_frames_at[index].ceil() as i32,
                )
        })
        .collect();
    let mut column_starts = Vec::with_capacity(column_count);
    let mut x = column_corridor[0];
    for index in 0..column_count {
        column_starts.push(x);
        x += sizes.node_width + column_corridor[index + 1];
    }
    let mut row_starts = Vec::with_capacity(row_count);
    let mut y = row_corridor[0];
    for index in 0..row_count {
        row_starts.push(y);
        y += sizes.node_height + row_corridor[index + 1];
    }
    let width = (x + 1) as usize;
    let height = (y + 1) as usize;
    let mut flags = vec![0u8; width * height];

    let node_boxes: Vec<NodeBox> = nodes
        .clone()
        .map(|node| {
            let x0 = column_starts[column[node] as usize];
            let y0 = row_starts[row[node] as usize];
            // The box ends where its texts and table end, within the last covered row or the corridor above it;
            // the rest of the span holds no other node.
            let span_bottom = row_starts[last_row_of(node) as usize] + sizes.node_height;
            let y1 = (y0 + sizes.box_height_of(node)).min(span_bottom);
            for yy in y0..=y1 {
                for xx in x0..=x0 + sizes.node_width {
                    flags[yy as usize * width + xx as usize] |= BLOCKED;
                }
            }
            NodeBox {
                x0: x0 as f64,
                y0: y0 as f64,
                x1: (x0 + sizes.node_width) as f64,
                y1: y1 as f64,
            }
        })
        .collect();
    // The ports of the left and right sides stand on the centre line of the middle covered row, the upper of two.
    let side_offsets: Vec<i32> = nodes
        .map(|node| {
            let middle = row[node] + (sizes.span_of(node) - 1) / 2;
            row_starts[middle as usize] - row_starts[row[node] as usize] + sizes.node_height / 2
        })
        .collect();

    let frame_rects: Vec<FrameRect> = rects
        .iter()
        .enumerate()
        .map(|(container, rect)| {
            let inner = NodeBox {
                x0: column_starts[rect.first_column as usize] as f64,
                y0: row_starts[rect.first_row as usize] as f64,
                x1: (column_starts[rect.last_column as usize] + sizes.node_width) as f64,
                y1: (row_starts[rect.last_row as usize] + sizes.node_height) as f64,
            };
            frame_around(container, inner, &frames[container])
        })
        .collect();
    for frame in &frame_rects {
        mark_frame_bands(
            frame,
            &mut flags,
            width,
            height,
            sizes.frame_clearance,
            sizes.label_clearance,
        );
    }
    let mut grid = RailGrid {
        width,
        height,
        column_starts,
        row_starts,
        flags,
        node_boxes,
        frame_rects,
        ports: Vec::new(),
        ports_by_node: Vec::new(),
        port_by_key: HashMap::new(),
    };
    build_ports(&mut grid, sizes, &side_offsets);
    grid
}

/// Frame around a node rectangle with paddings.
pub fn frame_around(container: usize, inner: NodeBox, offsets: &FrameOffsets) -> FrameRect {
    let x0 = inner.x0 - offsets.left;
    let y0 = inner.y0 - offsets.top;
    FrameRect {
        container,
        x0,
        y0,
        x1: inner.x1 + offsets.right,
        y1: inner.y1 + offsets.bottom,
        inner,
        title: TitleBox {
            x0: x0 + offsets.title_dx,
            y0: y0 + offsets.title_dy,
            width: offsets.title_width,
            height: offsets.title_height,
        },
    }
}

/// Frame border bands: crossings closer than clearance to the border line. Corners and title are BLOCKED.
fn mark_frame_bands(
    frame: &FrameRect,
    flags: &mut [u8],
    width: usize,
    height: usize,
    clearance: f64,
    title_clearance: f64,
) {
    let near = |value: f64, line: f64| (value - line).abs() < clearance;
    let x_from = (frame.x0 - clearance).floor().max(0.0) as usize;
    let x_to = ((frame.x1 + clearance).ceil() as usize).min(width - 1);
    let y_from = (frame.y0 - clearance).floor().max(0.0) as usize;
    let y_to = ((frame.y1 + clearance).ceil() as usize).min(height - 1);
    for y in y_from..=y_to {
        let (fy, on_horizontal) = (
            y as f64,
            near(y as f64, frame.y0) || near(y as f64, frame.y1),
        );
        for x in x_from..=x_to {
            let fx = x as f64;
            let on_vertical = near(fx, frame.x0) || near(fx, frame.x1);
            let inside_x = fx > frame.x0 - clearance && fx < frame.x1 + clearance;
            let inside_y = fy > frame.y0 - clearance && fy < frame.y1 + clearance;
            let index = y * width + x;
            if on_horizontal && inside_x {
                flags[index] |= HORIZONTAL_FRAME_BAND;
            }
            if on_vertical && inside_y {
                flags[index] |= VERTICAL_FRAME_BAND;
            }
            if flags[index] & HORIZONTAL_FRAME_BAND != 0 && flags[index] & VERTICAL_FRAME_BAND != 0
            {
                flags[index] |= BLOCKED;
            }
        }
    }
    let title = frame.title;
    let y_from = (title.y0 - title_clearance).ceil().max(0.0) as usize;
    let y_to =
        ((title.y0 + title.height + title_clearance).floor().max(0.0) as usize).min(height - 1);
    let x_from = (title.x0 - title_clearance).ceil().max(0.0) as usize;
    let x_to =
        ((title.x0 + title.width + title_clearance).floor().max(0.0) as usize).min(width - 1);
    for y in y_from..=y_to {
        for x in x_from..=x_to {
            flags[y * width + x] |= BLOCKED;
        }
    }
}

/// Node ports: one port per side — in the middle of the top and the bottom, `side_offsets` rails below the top
/// corner on the left and the right. The straight piece at a port does not cross nodes or frame titles.
fn build_ports(grid: &mut RailGrid, sizes: &RailSizes, side_offsets: &[i32]) {
    let mut ports = Vec::new();
    let mut ports_by_node = Vec::with_capacity(grid.node_boxes.len());
    for node in 0..grid.node_boxes.len() {
        let node_box = grid.node_boxes[node];
        let mut by_side: [Vec<usize>; 4] = Default::default();
        for side in 0..4 {
            let port_offset = if side == 1 || side == 3 {
                sizes.node_width / 2
            } else {
                side_offsets[node]
            };
            for offset in [port_offset] {
                let (x0, y0, x1, y1) = (
                    node_box.x0 as i32,
                    node_box.y0 as i32,
                    node_box.x1 as i32,
                    node_box.y1 as i32,
                );
                let (port_x, port_y) = match side {
                    0 => (x1, y0 + offset),
                    1 => (x0 + offset, y1),
                    2 => (x0, y0 + offset),
                    _ => (x0 + offset, y0),
                };
                let exit_x = port_x + STEP_X[side] * sizes.port_straight;
                let exit_y = port_y + STEP_Y[side] * sizes.port_straight;
                if exit_x < 0
                    || exit_y < 0
                    || exit_x >= grid.width as i32
                    || exit_y >= grid.height as i32
                {
                    continue;
                }
                let mut stub = Vec::new();
                let mut open = true;
                for step in 1..=sizes.port_straight {
                    let crossing = grid
                        .crossing_at(port_x + STEP_X[side] * step, port_y + STEP_Y[side] * step);
                    if grid.flags[crossing] & BLOCKED != 0 {
                        open = false;
                        break;
                    }
                    stub.push(crossing);
                }
                if !open {
                    continue;
                }
                let id = ports.len();
                grid.port_by_key.insert((node, side, offset), id);
                by_side[side].push(id);
                ports.push(Port {
                    id,
                    node,
                    side,
                    offset,
                    x: port_x,
                    y: port_y,
                    crossing: grid.crossing_at(port_x, port_y),
                    exit_crossing: grid.crossing_at(exit_x, exit_y),
                    stub,
                });
            }
        }
        ports_by_node.push(by_side);
    }
    grid.ports = ports;
    grid.ports_by_node = ports_by_node;
}

/// Occupied area: outermost lines of nodes, frames, frame titles and routes.
#[derive(Debug, Clone, Copy)]
pub struct UsedExtent {
    pub width: f64,
    pub height: f64,
}

pub fn used_extent<'a>(
    grid: &RailGrid,
    route_points: impl Iterator<Item = &'a [(i32, i32)]>,
) -> UsedExtent {
    let (mut x0, mut y0, mut x1, mut y1) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    let mut add = |x: f64, y: f64| {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    };
    for node_box in &grid.node_boxes {
        add(node_box.x0, node_box.y0);
        add(node_box.x1, node_box.y1);
    }
    for frame in &grid.frame_rects {
        add(frame.x0, frame.y0);
        add(frame.x1, frame.y1);
        add(frame.title.x0, frame.title.y0);
    }
    for points in route_points {
        for &(x, y) in points {
            add(x as f64, y as f64);
        }
    }
    UsedExtent {
        width: x1 - x0,
        height: y1 - y0,
    }
}
