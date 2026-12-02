//! The slot layout: the columns and rows of slots with the corridors between them, measured in rails. Its lines
//! stand one rail apart; nodes are blocks of lines, corridors between node columns and rows
//! have their own line counts. Reads node slots and sizes, yields coordinates, crossing flags,
//! frame rectangles and node ports.
//!
//! A crossing is a point (x, y) of the slot layout, index y × width + x. Crossing flags:
//!   BLOCKED — node, frame title or frame corner: routes do not pass;
//!   HORIZONTAL_FRAME_BAND — band of a horizontal frame border: only a vertical pass without turning;
//!   VERTICAL_FRAME_BAND — band of a vertical border: only a horizontal pass without turning;
//!   PRICED_HORIZONTAL_BAND, PRICED_VERTICAL_BAND — the same bands of a frame whose crossing costs: every frame but
//!     the cells and the empty bands of the author's grid, whose borders a line crosses for free.

use crate::flows::Extent;
use crate::pixels::Rect;
use crate::genes::Laying;
use crate::graph::DiagramGraph;
use crate::sizes::{SlotRect, FrameOffsets, RailSizes};
use crate::hashing::HashMap;

pub const BLOCKED: u8 = 1;
pub const HORIZONTAL_FRAME_BAND: u8 = 2;
pub const VERTICAL_FRAME_BAND: u8 = 4;
pub const PRICED_HORIZONTAL_BAND: u8 = 8;
pub const PRICED_VERTICAL_BAND: u8 = 16;

/// An axis of the grid of slots, and of the rails and the pixels after it, named by the way it runs: `Right` across the
/// columns, `Down` across the rows. A node's column is its place along `Right`, its row its place along `Down`; a
/// binding of rows follows `Down`. The axes are not symmetric: a tall node spans rows alone, and only columns keep room
/// for labels. The structure hash of a layout writes the names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Axis {
    Right,
    Down,
}

impl Axis {
    pub fn other(self) -> Axis {
        match self {
            Axis::Right => Axis::Down,
            Axis::Down => Axis::Right,
        }
    }

    /// Of a value along `Right` and one along `Down`, the one along this axis.
    pub fn pick<T>(self, right: T, down: T) -> T {
        match self {
            Axis::Right => right,
            Axis::Down => down,
        }
    }

    /// The word of the lines that follow one another along the axis, as the messages say it.
    pub fn name(self) -> &'static str {
        match self {
            Axis::Down => "row",
            Axis::Right => "column",
        }
    }
}

/// A side of a node and a direction on the grid: the index of every per-side array, and the number the layout and the
/// geometry files write.
pub type Side = usize;
pub const RIGHT: Side = 0;
pub const DOWN: Side = 1;
pub const LEFT: Side = 2;
pub const UP: Side = 3;
/// The step of a side on the grid, by side.
pub const STEP_X: [i32; 4] = [1, 0, -1, 0];
pub const STEP_Y: [i32; 4] = [0, 1, 0, -1];
pub const OPPOSITE_SIDE: [Side; 4] = [LEFT, UP, RIGHT, DOWN];

/// How many sides a node has: the length of every per-side array.
pub const SIDES: usize = 4;

/// The axis a side's step runs along: right and left — `Right`, down and up — `Down`. The side itself, as a border of
/// a node, runs along the other axis.
pub fn side_axis(side: Side) -> Axis {
    if side == RIGHT || side == LEFT { Axis::Right } else { Axis::Down }
}

/// The step of a side along its axis: 1 right and down, -1 left and up.
pub fn side_step(side: Side) -> i32 {
    STEP_X[side] + STEP_Y[side]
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
    pub inner: Rect,
    pub title: TitleBox,
}

impl FrameRect {
    /// The rectangle of the border.
    pub fn outer(&self) -> Rect {
        Rect { x0: self.x0, y0: self.y0, x1: self.x1, y1: self.y1 }
    }

    /// The border along an axis: its first and its last coordinate.
    pub fn span(&self, axis: Axis) -> (f64, f64) {
        axis.pick((self.x0, self.x1), (self.y0, self.y1))
    }
}

impl TitleBox {
    pub fn span(&self, axis: Axis) -> (f64, f64) {
        axis.pick((self.x0, self.x0 + self.width), (self.y0, self.y0 + self.height))
    }
}

/// A row or a column of the grid that holds no node, drawn as a frame of its title alone: as long as its binding
/// across the axis, in the corridor before the band it precedes. `frame.container` names no container; the inner
/// rectangle is the frame itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandFrame {
    /// Its place in `DiagramGraph::grid_empty_bands`.
    pub empty: usize,
    /// The axis of its binding: a row stands across a binding down.
    pub axis: Axis,
    pub frame: FrameRect,
}

/// The `container` of a frame that stands for no container: an empty band of the grid.
pub const NO_CONTAINER: usize = usize::MAX;

/// Port: a crossing on the node border, a side and a straight piece outwards to the exit crossing.
#[derive(Debug, Clone)]
pub struct Port {
    pub id: usize,
    pub node: usize,
    pub side: Side,
    /// Distance from the start of the side in rails.
    pub offset: i32,
    pub x: i32,
    pub y: i32,
    pub crossing: usize,
    /// Exit crossing: end of the straight piece at the port.
    pub exit_crossing: usize,
    /// Crossings of the straight piece from the port outwards, excluding the port.
    pub stub: Vec<usize>,
    /// Any port of its side but the middle one: opened with `routing.ports_per_side` above 1, priced by `extra_port`.
    pub extra: bool,
    /// A pair port (`PortPlaces::facing_pairs`): the port a rail above it on its side, its partner. It opens only
    /// once its partner is in use: it is there for the second of two straight lines.
    pub partner: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct SlotLayout {
    pub width: usize,
    pub height: usize,
    /// Start of a node column by column index, in rails.
    pub column_starts: Vec<i32>,
    pub row_starts: Vec<i32>,
    pub flags: Vec<u8>,
    pub node_boxes: Vec<Rect>,
    pub frame_rects: Vec<FrameRect>,
    /// The empty bands of the grid as frames of their titles.
    pub band_frames: Vec<BandFrame>,
    /// The room of an empty band of the grid, rails: compaction places the band frames anew by it.
    pub empty_band_room: f64,
    /// The outer rectangle of the author's grid: the smallest one around its cell frames and its empty bands, and the
    /// title strips of a table. None without a grid.
    pub grid_outline: Option<Rect>,
    pub ports: Vec<Port>,
    /// Node ports by side.
    pub ports_by_node: Vec<[Vec<usize>; 4]>,
    /// The ports the port plan opened (`port_at`), not among `ports_by_node`.
    pub opened: Vec<usize>,
    /// By crossing: the port of `ports_by_node` whose straight piece holds it, its id + 1; 0 — none.
    pub port_pieces: Vec<u32>,
    port_by_key: HashMap<(usize, usize, i32), usize>,
    /// The middle port of each side of a node whose shape opens it alone (`RailSizes::middle_ports`), by node index:
    /// no other port opens there. Empty when no node's shape asks it.
    middles: Vec<Option<[i32; 4]>>,
}

impl SlotLayout {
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

    /// Slot column hit by vertical line x: a node column and the corridor after it.
    pub fn column_of(&self, x: i32) -> usize {
        self.column_starts
            .partition_point(|&start| start <= x)
            .saturating_sub(1)
    }

    /// Slot row hit by horizontal line y.
    pub fn row_of(&self, y: i32) -> usize {
        self.row_starts
            .partition_point(|&start| start <= y)
            .saturating_sub(1)
    }

    /// Port with the same node, side and offset: carries a parent route onto a child's slot layout.
    pub fn port_with_key(&self, node: usize, side: Side, offset: i32) -> Option<&Port> {
        self.port_by_key
            .get(&(node, side, offset))
            .map(|&id| &self.ports[id])
    }

    /// How many rails of the straight segment from `a` to `b` lie outside the outer rectangle of the grid; 0 without
    /// a grid. A point on the border is inside.
    pub fn outside_grid(&self, a: (i32, i32), b: (i32, i32)) -> f64 {
        let Some(grid) = self.grid_outline else {
            return 0.0;
        };
        // The segment runs along one axis: `along` is its span, `across` its fixed coordinate.
        let ((low, high), across, (along_low, along_high), (across_low, across_high)) = if a.1 == b.1 {
            ((a.0.min(b.0) as f64, a.0.max(b.0) as f64), a.1 as f64, (grid.x0, grid.x1), (grid.y0, grid.y1))
        } else {
            ((a.1.min(b.1) as f64, a.1.max(b.1) as f64), a.0 as f64, (grid.y0, grid.y1), (grid.x0, grid.x1))
        };
        if across < across_low || across > across_high {
            return high - low;
        }
        (along_low.min(high) - low).max(0.0) + (high - along_high.max(low)).max(0.0)
    }

    /// The place of a port `offset` rails from the start of a side of a node box, the exit crossing of its straight
    /// piece and the crossings of that piece outwards; None when the piece leaves the slot layout or crosses a node or
    /// a frame title.
    fn port_piece(&self, node_box: Rect, side: Side, offset: i32, straight: i32) -> Option<(i32, i32, usize, Vec<usize>)> {
        let (x0, y0, x1, y1) = (node_box.x0 as i32, node_box.y0 as i32, node_box.x1 as i32, node_box.y1 as i32);
        let (port_x, port_y) = match side {
            RIGHT => (x1, y0 + offset),
            DOWN => (x0 + offset, y1),
            LEFT => (x0, y0 + offset),
            _ => (x0 + offset, y0),
        };
        let (exit_x, exit_y) = (port_x + STEP_X[side] * straight, port_y + STEP_Y[side] * straight);
        if exit_x < 0 || exit_y < 0 || exit_x >= self.width as i32 || exit_y >= self.height as i32 {
            return None;
        }
        let mut stub = Vec::new();
        for step in 1..=straight {
            let crossing = self.crossing_at(port_x + STEP_X[side] * step, port_y + STEP_Y[side] * step);
            if self.flags[crossing] & BLOCKED != 0 {
                return None;
            }
            stub.push(crossing);
        }
        Some((port_x, port_y, self.crossing_at(exit_x, exit_y), stub))
    }

    /// The port `offset` rails from the start of a side of a node: the one there, or one opened there for the port
    /// plan (`port_plan`) — not among the ports the routing chooses from (`ports_by_node`), `extra` as the port its
    /// ends leave. None where no port's straight piece fits.
    pub fn port_at(&mut self, node: usize, side: Side, offset: i32, straight: i32, extra: bool) -> Option<usize> {
        if let Some(&id) = self.port_by_key.get(&(node, side, offset)) {
            return Some(id);
        }
        if !self.opens(node, side, offset) {
            return None;
        }
        let (x, y, exit_crossing, stub) = self.port_piece(self.node_boxes[node], side, offset, straight)?;
        let id = self.ports.len();
        self.port_by_key.insert((node, side, offset), id);
        self.ports.push(Port { id, node, side, offset, x, y, crossing: self.crossing_at(x, y), exit_crossing, stub, extra, partner: None });
        self.opened.push(id);
        Some(id)
    }

    /// Whether a port stands `offset` rails from the start of a side of a node, or one may open there (`port_at`).
    pub fn port_fits(&self, node: usize, side: Side, offset: i32, straight: i32) -> bool {
        self.port_by_key.contains_key(&(node, side, offset))
            || (self.opens(node, side, offset) && self.port_piece(self.node_boxes[node], side, offset, straight).is_some())
    }

    /// Whether a port may open `offset` rails from the start of a side of a node: anywhere, but on a node whose
    /// shape opens the middle of each side alone.
    fn opens(&self, node: usize, side: Side, offset: i32) -> bool {
        match self.middles.get(node) {
            Some(Some(middles)) => middles[side] == offset,
            _ => true,
        }
    }

    /// Slot layouts match in size and column and row lines: routes of one are valid for the other.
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
    /// By axis: the room of fan spines in the corridors between columns and between rows, the frames on both sides
    /// included.
    pub fan_rails: &'a [HashMap<i32, i32>; 2],
    pub label_column_rails: &'a HashMap<i32, i32>,
    /// By axis: the room of the trunks of strict fans, without the frames that end before the corridor.
    pub trunk_rails: &'a [HashMap<i32, i32>; 2],
    /// The room of a row or a column of the grid that holds no node, rails.
    pub empty_band_rails: f64,
    /// The ports of a side: how many and how far apart.
    pub ports: PortPlaces,
}

/// Where the ports of a side stand: the middle, then pairs symmetric about it `spacing` rails apart, and on the left
/// and the right of a tall node the middle of every covered row. One per side — the middle alone, as before.
#[derive(Debug, Clone, Copy)]
pub struct PortPlaces {
    /// `routing.ports_per_side`: the middle and `(per_side - 1) / 2` pairs about it.
    pub per_side: usize,
    /// `routing.port_spacing_rails`.
    pub spacing: i32,
    /// `routing.band_chain_growth`: the rails a tall node may grow by to give a band chain through it a common level.
    pub chain_growth: i32,
}

impl PortPlaces {
    pub fn of(routing: &crate::settings::RoutingSettings) -> PortPlaces {
        PortPlaces {
            per_side: routing.ports_per_side,
            spacing: routing.port_spacing_rails,
            chain_growth: routing.band_chain_growth,
        }
    }

    /// The pair ports, by node and side: offsets from the start of the side. A covered row of a
    /// tall node whose middle lies beyond its box has its port a spacing above that middle, level with the upper port
    /// of a node standing beside it in that row; the overlap of the two sides is then too short for a second pair of
    /// ports a spacing apart, and two straight lines between the nodes — one each way — would find no room. So both
    /// sides get a port a rail under that level, when it keeps a rail from the corners of both boxes and no other box
    /// stands between them there. Such a port is an extra port and pays `extra_port` when opened.
    fn facing_pairs(&self, boxes: &[Rect], rows: &[Vec<i32>]) -> HashMap<(usize, usize), Vec<i32>> {
        let mut pairs: HashMap<(usize, usize), Vec<i32>> = HashMap::default();
        if !self.more() {
            return pairs;
        }
        let spacing = self.spacing.max(MIN_PORT_SPACING_RAILS);
        let reaches = |node_box: &Rect, y: i32| node_box.y0 as i32 + PORT_CORNER_RAILS <= y && y <= node_box.y1 as i32 - PORT_CORNER_RAILS;
        for (tall, tall_box) in boxes.iter().enumerate() {
            let length = (tall_box.y1 - tall_box.y0) as i32;
            for &row_middle in rows[tall].iter().filter(|&&offset| offset > length - PORT_CORNER_RAILS) {
                let level = tall_box.y0 as i32 + row_middle - spacing + 1;
                if !reaches(tall_box, level) || !reaches(tall_box, level - 1) {
                    continue;
                }
                for (other, other_box) in boxes.iter().enumerate() {
                    if other == tall || !reaches(other_box, level) || !reaches(other_box, level - 1) {
                        continue;
                    }
                    // The right side of the tall node faces the left side of a node to its right, and the other way.
                    let (side, other_side, gap) = if other_box.x0 >= tall_box.x1 {
                        (RIGHT, LEFT, (tall_box.x1, other_box.x0))
                    } else if other_box.x1 <= tall_box.x0 {
                        (LEFT, RIGHT, (other_box.x1, tall_box.x0))
                    } else {
                        continue;
                    };
                    let between = boxes.iter().any(|node_box| {
                        node_box.x0 < gap.1 && node_box.x1 > gap.0 && node_box.y0 < level as f64 && node_box.y1 > (level - 1) as f64
                    });
                    if between {
                        continue;
                    }
                    pairs.entry((tall, side)).or_default().push(level - tall_box.y0 as i32);
                    pairs.entry((other, other_side)).or_default().push(level - other_box.y0 as i32);
                }
            }
        }
        pairs
    }

    fn more(&self) -> bool {
        self.per_side > 1
    }

    /// The offsets of a side `length` rails long, from its start, the middle first: the pairs about the middle, then
    /// the middles of the covered rows (`rows`) away from those already taken, then, for a row whose middle lies
    /// beyond the box, the place a spacing above that middle. A port keeps a rail at least from
    /// a corner of the node. Such a port is an extra port like the others and pays `extra_port` when opened.
    fn offsets(&self, middle: i32, length: i32, rows: &[i32]) -> Vec<i32> {
        let mut offsets = vec![middle];
        if !self.more() {
            return offsets;
        }
        let spacing = self.spacing.max(MIN_PORT_SPACING_RAILS);
        let inside = |offset: i32| (PORT_CORNER_RAILS..=length - PORT_CORNER_RAILS).contains(&offset);
        for pair in 1..=((self.per_side - 1) / 2) as i32 {
            for offset in [middle - pair * spacing, middle + pair * spacing] {
                if inside(offset) {
                    offsets.push(offset);
                }
            }
        }
        let free = |offsets: &[i32], offset: i32| offsets.iter().all(|&taken| (taken - offset).abs() >= spacing);
        for &offset in rows {
            if inside(offset) && free(&offsets, offset) {
                offsets.push(offset);
            }
        }
        for &row_middle in rows.iter().filter(|&&offset| offset > length - PORT_CORNER_RAILS) {
            let offset = row_middle - spacing;
            if inside(offset) && free(&offsets, offset) {
                offsets.push(offset);
            }
        }
        offsets
    }
}

/// With `routing.band_chain_growth`: the rails each node's box grows by. A band chain through a tall node — a band
/// entering it from a node on one side, a band of its look (`DiagramGraph::band_chain`) leaving it to a node on the
/// opposite side, left and right — runs on one level only where all three nodes have a port: the node at the middle
/// on both its sides, the far ends on the sides facing it. When no level is common to the three, the boxes that end
/// above the bottom of their span may grow, each by at most `chain_growth` rails and within its span, so that a port
/// of a covered row opens with the band clear of the corner — the rail a port keeps and the band's reach or head
/// beyond it; the least total growth that gives a common level wins, an earlier node on a tie. No growth gives one —
/// the chain stays as it is.
fn chain_growth(graph: &DiagramGraph, boxes: &[Rect], span_bottoms: &[i32], side_offsets: &[i32], rows: &[Vec<i32>], places: &PortPlaces) -> Vec<i32> {
    let mut growth = vec![0; boxes.len()];
    let room = |node: usize| (span_bottoms[node] - boxes[node].y1 as i32).clamp(0, places.chain_growth);
    // A port a growth opens keeps the chain's band clear of the corner: its reach, or its head, beyond the rail a port
    // keeps from a corner.
    let levels = |node: usize, grow: i32, clear: i32| -> Vec<i32> {
        let node_box = &boxes[node];
        let length = (node_box.y1 - node_box.y0) as i32 + grow - if grow > 0 { clear } else { 0 };
        places.offsets(side_offsets[node], length, &rows[node]).into_iter().map(|offset| node_box.y0 as i32 + offset).collect()
    };
    let common = |levels: [&Vec<i32>; 3]| levels[0].iter().any(|level| levels[1].contains(level) && levels[2].contains(level));
    for (edge, data) in graph.edges.iter().enumerate() {
        let (from, middle) = (data.source, data.target);
        if middle >= boxes.len() || from >= boxes.len() {
            continue;
        }
        for &next in graph.chain_partners(edge, true) {
            let to = graph.edges[next].target;
            if to == from || to >= boxes.len() {
                continue;
            }
            let (first, centre, last) = (&boxes[from], &boxes[middle], &boxes[to]);
            let across = (first.x1 <= centre.x0 && last.x0 >= centre.x1) || (last.x1 <= centre.x0 && first.x0 >= centre.x1);
            if !across || common([&levels(from, 0, 0), &levels(middle, 0, 0), &levels(to, 0, 0)]) {
                continue;
            }
            let clear = [edge, next].iter().filter_map(|&band| graph.band(band)).map(|band| band.reach.max(band.head)).max().unwrap_or(0);
            let mut best: Option<(i32, [i32; 3])> = None;
            for grown_from in 0..=room(from) {
                for grown_middle in 0..=room(middle) {
                    for grown_to in 0..=room(to) {
                        let total = grown_from + grown_middle + grown_to;
                        if best.is_some_and(|(least, _)| least <= total) {
                            continue;
                        }
                        let grown = [levels(from, grown_from, clear), levels(middle, grown_middle, clear), levels(to, grown_to, clear)];
                        if common([&grown[0], &grown[1], &grown[2]]) {
                            best = Some((total, [grown_from, grown_middle, grown_to]));
                        }
                    }
                }
            }
            if let Some((_, grown)) = best {
                for (node, rails) in [from, middle, to].into_iter().zip(grown) {
                    growth[node] = growth[node].max(rails);
                }
            }
        }
    }
    growth
}

/// The least distance of a port from a corner of its node, rails.
const PORT_CORNER_RAILS: i32 = 1;
/// The least distance between two ports of a side, rails: the straight pieces of two ports a rail apart would touch.
const MIN_PORT_SPACING_RAILS: i32 = 2;

/// Builds the slot layout for genes: column and row coordinates, flags, frames, ports.
pub fn build_slot_layout(
    graph: &DiagramGraph,
    genes: &Laying,
    needs: &CorridorNeeds,
    sizes: &RailSizes,
) -> SlotLayout {
    let (row, column) = (&genes.row, &genes.column);
    // The bound container rectangles: a frame may be larger than its nodes.
    let rects: Vec<SlotRect> = crate::flows::all_bound_rects(graph, genes);
    // The slot layout covers the slots of the nodes and of the frames: a stretched frame may end to the right of or below
    // the last node, and its empty slots are columns and rows of the slot layout like any other.
    let last_column = rects.iter().map(|rect| rect.last_column).chain(column.iter().copied()).max();
    // A node covers the rows of its span, from its slot down. The genes hold a slot for every covered row after
    // the slots of the nodes; the boxes, the ports and the hubs are those of the nodes alone.
    let nodes = 0..graph.real_nodes;
    let last_row_of = |node: usize| row[node] + sizes.span_of(node) - 1;
    let last_row = rects.iter().map(|rect| rect.last_row).chain(nodes.clone().map(last_row_of)).max();
    let column_count = (last_column.expect("there are nodes") + 1) as usize;
    let row_count = (last_row.expect("there are nodes") + 1) as usize;
    let frames = sizes.frame_offsets(graph, &rects, None);
    let counts = [column_count, row_count];
    let bound = BoundCorridors::of(graph, &rects, counts, needs.empty_band_rails, sizes);

    // The corridor before a line holds the far frames of the line before it — right or bottom —, the near frames of
    // this line — left or top — and room for lines.
    let mut far_frames_at = counts.map(|count| vec![0f64; count + 1]);
    let mut near_frames_at = far_frames_at.clone();
    for (container, rect) in rects.iter().enumerate() {
        let frame = &frames[container];
        for (axis, near, far) in [(Axis::Right, frame.left, frame.right), (Axis::Down, frame.top, frame.bottom)] {
            let ((first, last), at) = (rect.span(axis), axis as usize);
            far_frames_at[at][(last + 1) as usize] = far_frames_at[at][(last + 1) as usize].max(far);
            near_frames_at[at][first as usize] = near_frames_at[at][first as usize].max(near);
        }
    }
    let extra = |rails: &[i32], index: usize| rails.get(index).copied().unwrap_or(0);
    // The rails of every corridor along an axis, then where each line starts and where the last corridor ends. Only
    // the corridors between columns keep the room of a relation label.
    let lines = |axis: Axis, gap: i32, extra_rails: &[i32], size: i32| -> (Vec<i32>, i32) {
        let at = axis as usize;
        let (count, far, near) = (counts[at], &far_frames_at[at], &near_frames_at[at]);
        let corridor: Vec<i32> = (0..=count)
            .map(|index| {
                // Two bound neighbours share one border: no gap between them.
                let frame_space = (far[index]
                    + near[index]
                    + if far[index] > 0.0 && near[index] > 0.0 && !bound.shared[at][index] { sizes.frame_gap } else { 0.0 }
                    + bound.room[at][index])
                    .ceil() as i32;
                let edge_gap = if index == 0 || index == count { sizes.margin } else { gap };
                let need = |rails: &HashMap<i32, i32>, frames: f64| rails.get(&(index as i32)).copied().unwrap_or(0) + frames.ceil() as i32;
                let room = edge_gap
                    .max(frame_space + sizes.route_clearance * 2)
                    .max(need(&needs.fan_rails[at], 0.0))
                    .max(need(&needs.trunk_rails[at], far[index]));
                // Added rails widen the corridor beyond the room it needs.
                extra(extra_rails, index)
                    + if axis == Axis::Right { room.max(need(needs.label_column_rails, far[index] + near[index])) } else { room }
            })
            .collect();
        let mut starts = Vec::with_capacity(count);
        let mut end = corridor[0];
        for next in &corridor[1..] {
            starts.push(end);
            end += size + next;
        }
        (starts, end)
    };
    let (column_starts, x) = lines(Axis::Right, sizes.column_gap, &genes.extra_column_rails, sizes.node_width);
    let (row_starts, y) = lines(Axis::Down, sizes.row_gap, &genes.extra_row_rails, sizes.node_height);
    let width = (x + 1) as usize;
    let height = (y + 1) as usize;
    let mut flags = vec![0u8; width * height];

    let mut node_boxes: Vec<Rect> = nodes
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
            Rect {
                x0: x0 as f64,
                y0: y0 as f64,
                x1: (x0 + sizes.node_width) as f64,
                y1: y1 as f64,
            }
        })
        .collect();
    // The ports of the left and right sides stand on the centre line of the middle covered row, the upper of two.
    let row_offset = |node: usize, covered: i32| row_starts[covered as usize] - row_starts[row[node] as usize] + sizes.node_height / 2;
    let side_offsets: Vec<i32> = nodes
        .clone()
        .map(|node| row_offset(node, row[node] + (sizes.span_of(node) - 1) / 2))
        .collect();
    // With more ports a side, the left and right sides of a tall node have one by every covered row.
    let row_offsets: Vec<Vec<i32>> = nodes
        .map(|node| {
            let span = sizes.span_of(node);
            if needs.ports.per_side > 1 && span > 1 {
                (row[node]..row[node] + span).map(|covered| row_offset(node, covered)).collect()
            } else {
                Vec::new()
            }
        })
        .collect();
    // A tall node with a band chain through it grows within its span when that gives the chain a common level.
    if needs.ports.chain_growth > 0 && !graph.band_chains.is_empty() {
        let span_bottoms: Vec<i32> = (0..graph.real_nodes).map(|node| row_starts[last_row_of(node) as usize] + sizes.node_height).collect();
        let growth = chain_growth(graph, &node_boxes, &span_bottoms, &side_offsets, &row_offsets, &needs.ports);
        for (node, &rails) in growth.iter().enumerate().filter(|&(_, &rails)| rails > 0) {
            let node_box = &mut node_boxes[node];
            let (x0, y1) = (node_box.x0 as i32, node_box.y1 as i32);
            for yy in y1 + 1..=y1 + rails {
                for xx in x0..=x0 + sizes.node_width {
                    flags[yy as usize * width + xx as usize] |= BLOCKED;
                }
            }
            node_box.y1 += rails as f64;
        }
    }

    let mut frame_rects: Vec<FrameRect> = rects
        .iter()
        .enumerate()
        .map(|(container, rect)| {
            let inner = Rect {
                x0: column_starts[rect.first_column as usize] as f64,
                y0: row_starts[rect.first_row as usize] as f64,
                x1: (column_starts[rect.last_column as usize] + sizes.node_width) as f64,
                y1: (row_starts[rect.last_row as usize] + sizes.node_height) as f64,
            };
            frame_around(container, inner, &frames[container])
        })
        .collect();
    let band_frames = join_bound_frames(graph, &mut frame_rects, needs.empty_band_rails, sizes);
    for frame in frame_rects.iter().chain(band_frames.iter().map(|band| &band.frame)) {
        mark_frame_bands(
            frame,
            !of_grid(graph, frame),
            &mut flags,
            width,
            height,
            sizes.frame_clearance,
            sizes.label_clearance,
        );
    }
    let cells = grid_outline(graph, &frame_rects, &band_frames);
    let grid_outline = cells.map(|cells| table_outline(cells, sizes));
    if let (Some(cells), Some(outer)) = (cells, grid_outline) {
        block_strips(&mut flags, width, cells, outer, sizes.frame_clearance);
    }
    let mut slots = SlotLayout {
        width,
        height,
        column_starts,
        row_starts,
        flags,
        node_boxes,
        frame_rects,
        grid_outline,
        band_frames,
        empty_band_room: needs.empty_band_rails,
        ports: Vec::new(),
        ports_by_node: Vec::new(),
        opened: Vec::new(),
        port_pieces: Vec::new(),
        port_by_key: HashMap::default(),
        middles: Vec::new(),
    };
    build_ports(&mut slots, sizes, &side_offsets, &row_offsets, needs.ports);
    slots
}

/// The corridors of the bindings of the grid, by corridor index: those between two neighbouring bands — their frames
/// share one border, with no gap — and the room the empty bands standing in a corridor add to it.
struct BoundCorridors {
    /// By axis and corridor: the corridor is a border two bands of a binding share.
    shared: [Vec<bool>; 2],
    /// By axis and corridor: the room of the title strips and the empty bands it holds, rails.
    room: [Vec<f64>; 2],
}

impl BoundCorridors {
    fn of(graph: &DiagramGraph, rects: &[SlotRect], counts: [usize; 2], room: f64, sizes: &RailSizes) -> BoundCorridors {
        let mut bound = BoundCorridors {
            shared: counts.map(|count| vec![false; count + 1]),
            room: counts.map(|count| vec![0.0; count + 1]),
        };
        for binding in graph.grid_bindings.iter().filter(|binding| binding.extent == Extent::Full) {
            let span = |cell: &usize| rects[*cell].span(binding.axis);
            let spans = || binding.members.iter().map(|member| span(&member.container));
            // The slot line every band starts on, its cells share it: the first at the outer line; at a line, where
            // the cells after it start, else right after the cells before it; a line every cell crosses has none.
            // The line after the last band closes them.
            let mut starts = vec![spans().map(|span| span.0).min()];
            starts.extend(binding.lines().map(|(_, before, after)| {
                after.iter().map(|cell| span(cell).0).min().or_else(|| before.iter().map(|cell| span(cell).1 + 1).max())
            }));
            starts.push(spans().map(|span| span.1 + 1).max());
            let at = binding.axis as usize;
            for &start in starts[1..binding.count].iter().flatten() {
                bound.shared[at][start as usize] = true;
            }
            let rooms = &mut bound.room[at];
            // The title strip of a table across the axis stands before the first band: the column titles above the
            // first row, the row titles left of the first column.
            if let Some(table) = &sizes.table {
                let strip = if binding.axis == Axis::Down { table.top_strip } else { table.left_strip };
                rooms[starts[0].expect("a binding has bands") as usize] += strip / sizes.rail_pixels;
            }
            for (index, empty) in graph.grid_empty_bands.iter().enumerate().filter(|(_, empty)| empty.axis == binding.axis) {
                let corridor = starts[empty.before].expect("an empty band stands on a line no cell crosses");
                rooms[corridor as usize] += empty_band_room(graph, index, room, sizes);
            }
        }
        bound
    }
}

/// The room of an empty band along its axis, rails: `room` for a row; for a column, at least its title — its number
/// plate counted — with the title inset on both sides. In a table, at least its title cell.
pub fn empty_band_room(graph: &DiagramGraph, empty: usize, room: f64, sizes: &RailSizes) -> f64 {
    let band = &graph.grid_empty_bands[empty];
    // In a table it is its title cell: a row as high as its title at the width of the left strip, a column as
    // wide as its title on one line.
    if let Some(table) = &sizes.table {
        let title = match band.axis {
            Axis::Down => table.row_needs[band.band],
            Axis::Right => table.column_alone[band.band],
        };
        return room.max(title / sizes.rail_pixels);
    }
    match band.axis {
        Axis::Down => room,
        Axis::Right => {
            let title = sizes.band_offsets(&band.label, band.typed);
            room.max(title.title_width + 2.0 * title.title_dx)
        }
    }
}

/// The outer rectangle of a table around its cells: with the strip of the column titles above them and the strip of
/// the row titles on their left. The cells alone for a grid drawn as frames.
pub fn table_outline(cells: Rect, sizes: &RailSizes) -> Rect {
    match &sizes.table {
        Some(table) => Rect {
            x0: cells.x0 - table.left_strip / sizes.rail_pixels,
            y0: cells.y0 - table.top_strip / sizes.rail_pixels,
            ..cells
        },
        None => cells,
    }
}

/// The title strips of a table, from its cells and its outer rectangle: along x or not — the strip of the row titles
/// lies along x, left of the cells —, and its low and high side on that axis. None of a strip a table does not have.
pub fn table_strips(cells: Rect, outer: Rect) -> Vec<(Axis, f64, f64)> {
    [(Axis::Right, outer.x0, cells.x0), (Axis::Down, outer.y0, cells.y0)].into_iter().filter(|&(_, low, high)| high > low).collect()
}

/// The title strips of a table are `BLOCKED`, with the clearance of a frame band beyond the outer border: no line runs
/// in them, between the titles and the cells.
fn block_strips(flags: &mut [u8], width: usize, cells: Rect, outer: Rect, clearance: f64) {
    let height = flags.len() / width;
    for (axis, low, high) in table_strips(cells, outer) {
        // The strip along x is as long as the table down; the one along y as long as it across.
        let (across_low, across_high) = outer.span(axis.other());
        let from = (low - clearance).ceil().max(0.0) as usize;
        let across_from = (across_low - clearance).ceil().max(0.0) as usize;
        let across_to = ((across_high + clearance).floor().max(0.0) as usize).min(axis.pick(height, width) - 1);
        for line in (from..).take_while(|&line| (line as f64) < high) {
            for across in across_from..=across_to {
                let (x, y) = axis.pick((line, across), (across, line));
                if x < width && y < height {
                    flags[y * width + x] |= BLOCKED;
                }
            }
        }
    }
}

/// The rectangle around the cells of the grid: the smallest one around the frames of its cells and its empty bands.
/// None — the diagram has no grid.
pub fn grid_outline(graph: &DiagramGraph, frames: &[FrameRect], bands: &[BandFrame]) -> Option<Rect> {
    let cells = frames.iter().filter(|frame| graph.containers[frame.container].area.is_some());
    cells.chain(bands.iter().map(|band| &band.frame)).map(FrameRect::outer).reduce(Rect::union)
}

/// Joins the frames of the bands of the grid: the frames of a band end where the next band begins — on the border
/// of its padding, so the later band keeps its exact title room and the earlier one takes the slack of the corridor
/// —, or where the empty bands between them begin. Returns the empty bands as frames of their titles, each as long
/// as its binding across the axis. `frames` — by container; `room` — the room of an empty band, rails.
pub fn join_bound_frames(graph: &DiagramGraph, frames: &mut [FrameRect], room: f64, sizes: &RailSizes) -> Vec<BandFrame> {
    let mut band_frames = Vec::new();
    for binding in graph.grid_bindings.iter().filter(|binding| binding.extent == Extent::Full) {
        let axis = binding.axis;
        let empties = |before: usize| -> Vec<usize> {
            (0..graph.grid_empty_bands.len())
                .filter(|&index| graph.grid_empty_bands[index].axis == binding.axis && graph.grid_empty_bands[index].before == before)
                .collect()
        };
        let rooms = |indices: &[usize]| indices.iter().map(|&index| empty_band_room(graph, index, room, sizes)).sum::<f64>();
        let band_start = |frames: &[FrameRect], cells: &[usize]| cells.iter().map(|&cell| frames[cell].span(axis).0).fold(f64::INFINITY, f64::min);
        let band_end = |frames: &[FrameRect], cells: &[usize]| cells.iter().map(|&cell| frames[cell].span(axis).1).fold(f64::NEG_INFINITY, f64::max);
        for (line, before, after) in binding.lines() {
            // With no cell starting at the line, the band after it begins right after the cells before it.
            let border = match after.is_empty() {
                true => band_end(frames, &before),
                false => band_start(frames, &after) - rooms(&empties(line)),
            };
            for &cell in &before {
                match axis {
                    Axis::Down => frames[cell].y1 = border,
                    Axis::Right => frames[cell].x1 = border,
                }
            }
        }
        let cells = || binding.members.iter().map(|member| &frames[member.container]);
        let across_low = cells().map(|frame| frame.span(axis.other()).0).fold(f64::INFINITY, f64::min);
        let across_high = cells().map(|frame| frame.span(axis.other()).1).fold(f64::NEG_INFINITY, f64::max);
        let last_end = band_end(frames, &binding.side(binding.count, true).collect::<Vec<_>>());
        for position in 0..=binding.count {
            let indices = empties(position);
            // The empty bands stand one after another up to the band they precede, or from the end of the last one.
            let mut low = match position < binding.count {
                true => band_start(frames, &binding.side(position, false).collect::<Vec<_>>()) - rooms(&indices),
                false => last_end,
            };
            for index in indices {
                let high = low + empty_band_room(graph, index, room, sizes);
                let (x0, y0, x1, y1) = axis.pick((low, across_low, high, across_high), (across_low, low, across_high, high));
                let band = &graph.grid_empty_bands[index];
                let outline = Rect { x0, y0, x1, y1 };
                let offsets = sizes.band_offsets(&band.label, band.typed);
                band_frames.push(BandFrame {
                    empty: index,
                    axis: binding.axis,
                    frame: FrameRect {
                        container: NO_CONTAINER,
                        x0,
                        y0,
                        x1,
                        y1,
                        inner: outline,
                        title: TitleBox {
                            x0: x0 + offsets.title_dx,
                            y0: y0 + offsets.title_dy,
                            width: offsets.title_width,
                            height: offsets.title_height,
                        },
                    },
                });
                low = high;
            }
        }
    }
    band_frames
}

/// Frame around a node rectangle with paddings.
pub fn frame_around(container: usize, inner: Rect, offsets: &FrameOffsets) -> FrameRect {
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

/// Whether a frame belongs to the author's grid: a cell or an empty band. A line crosses its border for free.
pub fn of_grid(graph: &DiagramGraph, frame: &FrameRect) -> bool {
    frame.container == NO_CONTAINER || graph.containers[frame.container].area.is_some()
}

/// Frame border bands: crossings closer than clearance to the border line. Corners and title are BLOCKED. `priced` —
/// a crossing of the border costs: the bands are marked priced too.
fn mark_frame_bands(
    frame: &FrameRect,
    priced: bool,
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
                flags[index] |= HORIZONTAL_FRAME_BAND | if priced { PRICED_HORIZONTAL_BAND } else { 0 };
            }
            if on_vertical && inside_y {
                flags[index] |= VERTICAL_FRAME_BAND | if priced { PRICED_VERTICAL_BAND } else { 0 };
            }
            if flags[index] & HORIZONTAL_FRAME_BAND != 0 && flags[index] & VERTICAL_FRAME_BAND != 0
            {
                flags[index] |= BLOCKED;
            }
        }
    }
    let title = frame.title;
    // A cell of a table has no title.
    if title.width <= 0.0 {
        return;
    }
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

/// Node ports: the middle port of a side — in the middle of the top and the bottom, `side_offsets` rails below the
/// top corner on the left and the right — and, with more ports a side (`places`), the others about it and by the
/// covered rows of a tall node (`row_offsets`). The straight piece at a port does not cross nodes or frame titles.
fn build_ports(slots: &mut SlotLayout, sizes: &RailSizes, side_offsets: &[i32], row_offsets: &[Vec<i32>], places: PortPlaces) {
    let mut ports = Vec::new();
    let mut ports_by_node = Vec::with_capacity(slots.node_boxes.len());
    let pairs = places.facing_pairs(&slots.node_boxes, row_offsets);
    let mut middles = Vec::new();
    for node in 0..slots.node_boxes.len() {
        let node_box = slots.node_boxes[node];
        let mut by_side: [Vec<usize>; 4] = Default::default();
        // A shape that opens the middle of each side alone keeps the first offset of a side, its middle, and no pair.
        let middle_only = sizes.middle_ports.get(node).copied().unwrap_or(false);
        let mut middle = [0; 4];
        for side in 0..4 {
            let mut offsets = if side_axis(side) == Axis::Down {
                places.offsets(sizes.node_width / 2, sizes.node_width, &[])
            } else {
                places.offsets(side_offsets[node], (node_box.y1 - node_box.y0) as i32, &row_offsets[node])
            };
            if middle_only {
                offsets.truncate(1);
                middle[side] = offsets[0];
            }
            let paired: Vec<i32> = match middle_only {
                true => Vec::new(),
                false => pairs.get(&(node, side)).into_iter().flatten().copied().filter(|offset| !offsets.contains(offset)).collect(),
            };
            offsets.extend(paired.iter().copied());
            for (place, offset) in offsets.into_iter().enumerate() {
                let Some((port_x, port_y, exit_crossing, stub)) = slots.port_piece(node_box, side, offset, sizes.port_straight) else {
                    continue;
                };
                // A pair port stands only beside its partner.
                let partner = slots.port_by_key.get(&(node, side, offset - 1)).copied();
                let paired_port = paired.contains(&offset);
                if paired_port && partner.is_none() {
                    continue;
                }
                let id = ports.len();
                slots.port_by_key.insert((node, side, offset), id);
                by_side[side].push(id);
                ports.push(Port {
                    id,
                    node,
                    side,
                    offset,
                    x: port_x,
                    y: port_y,
                    crossing: slots.crossing_at(port_x, port_y),
                    exit_crossing,
                    stub,
                    extra: place > 0,
                    partner: partner.filter(|_| paired_port),
                });
            }
        }
        ports_by_node.push(by_side);
        if !sizes.middle_ports.is_empty() {
            middles.push(middle_only.then_some(middle));
        }
    }
    let mut port_pieces = vec![0; slots.crossing_count()];
    for port in &ports {
        for &crossing in &port.stub {
            port_pieces[crossing] = port.id as u32 + 1;
        }
    }
    slots.port_pieces = port_pieces;
    slots.ports = ports;
    slots.ports_by_node = ports_by_node;
    slots.middles = middles;
}

/// Occupied area: outermost lines of nodes, frames, frame titles and routes.
#[derive(Debug, Clone, Copy)]
pub struct UsedExtent {
    pub width: f64,
    pub height: f64,
}

pub fn used_extent<'a>(
    slots: &SlotLayout,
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
    for node_box in &slots.node_boxes {
        add(node_box.x0, node_box.y0);
        add(node_box.x1, node_box.y1);
    }
    for frame in &slots.frame_rects {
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::settings::Settings;
    use crate::spec::tests::spec_from_json;

    /// The slot layout of a spec with every node in the given slot, nothing added to the corridors.
    fn layout(json: &str, slots: &[(i32, i32)]) -> (DiagramGraph, RailSizes, SlotLayout, Settings) {
        let spec = spec_from_json(json);
        let settings = Settings::for_tests();
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let mut genes = crate::genes::Laying::from(crate::placement::seeding::initial_placement(&graph, 1, &settings.placement));
        genes.row = slots.iter().map(|slot| slot.0).collect();
        genes.column = slots.iter().map(|slot| slot.1).collect();
        let empty = HashMap::default();
        let needs = CorridorNeeds {
            fan_rails: &[HashMap::default(), HashMap::default()],
            label_column_rails: &empty,
            trunk_rails: &[HashMap::default(), HashMap::default()],
            empty_band_rails: settings.grid.empty_band_pixels / sizes.rail_pixels,
            ports: PortPlaces::of(&settings.routing),
        };
        let slots = build_slot_layout(&graph, &genes, &needs, &sizes);
        (graph, sizes, slots, settings)
    }

    fn frame<'a>(graph: &DiagramGraph, slots: &'a SlotLayout, id: &str) -> &'a FrameRect {
        &slots.frame_rects[graph.containers.iter().position(|container| container.id == id).unwrap()]
    }

    /// The rails between the first row of slots and the second.
    fn corridor(slots: &SlotLayout, sizes: &RailSizes) -> i32 {
        slots.row_starts[1] - slots.row_starts[0] - sizes.node_height
    }

    /// A node whose shape opens the middle of each side alone has one port on each side, at its middle; no other
    /// opens there, while its neighbour keeps every port.
    #[test]
    fn a_middle_ports_shape_opens_the_middles_alone() {
        let json = r#"{"nodes":[{"id":"ask","name":"Fragile?"},{"id":"pack","name":"Pack"}],"relations":[{"from":"ask","to":"pack"}]}"#;
        let mut spec = spec_from_json(json);
        spec.nodes[0].shape = crate::shapes::shape("diamond").cloned();
        let settings = Settings::for_tests();
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        assert_eq!(sizes.middle_ports, [true, false]);
        let mut genes = crate::genes::Laying::from(crate::placement::seeding::initial_placement(&graph, 1, &settings.placement));
        (genes.row, genes.column) = (vec![0, 0], vec![0, 1]);
        let empty = HashMap::default();
        let needs = CorridorNeeds {
            fan_rails: &[HashMap::default(), HashMap::default()],
            label_column_rails: &empty,
            trunk_rails: &[HashMap::default(), HashMap::default()],
            empty_band_rails: settings.grid.empty_band_pixels / sizes.rail_pixels,
            ports: PortPlaces::of(&settings.routing),
        };
        let mut slots = build_slot_layout(&graph, &genes, &needs, &sizes);
        for side in 0..4 {
            assert_eq!(slots.ports_by_node[0][side].len(), 1, "side {side}");
            assert!(slots.ports_by_node[1][side].len() > 1, "side {side}");
            let middle = slots.ports[slots.ports_by_node[0][side][0]].offset;
            assert!(!slots.port_fits(0, side, middle + 1, sizes.port_straight));
            assert!(slots.port_at(0, side, middle + 1, sizes.port_straight, true).is_none());
            assert_eq!(slots.port_at(0, side, middle, sizes.port_straight, true), Some(slots.ports_by_node[0][side][0]));
        }
        let plain = RailSizes::new(&spec_from_json(json), &settings.sizes, &settings.tags, &settings.grid);
        assert!(plain.middle_ports.is_empty());
    }

    const LANES: &str = r#"{"grid":{"rows":[{"id":"crew","label":"Crew"},{"id":"port","label":"Port"}]},
        "nodes":[{"id":"pilot","name":"Pilot","row":"crew"},{"id":"crane","name":"Crane","row":"port"}],
        "relations":[{"from":"pilot","to":"crane"}]}"#;

    /// Two lanes: the corridor between them holds the bottom padding of the upper lane and the top padding of the
    /// lower one with no frame gap; the lanes share one border, the lower lane keeps its exact title room, and both
    /// have one left and one right border.
    #[test]
    fn neighbouring_lanes_share_one_border() {
        let (graph, sizes, slots, _) = layout(LANES, &[(0, 0), (1, 0)]);
        let offsets = sizes.frame_offsets(&graph, &[], None);
        let (crew, port) = (frame(&graph, &slots, "crew"), frame(&graph, &slots, "port"));
        let padding = offsets[0].bottom + offsets[1].top;
        assert_eq!(corridor(&slots, &sizes), (padding.ceil() as i32 + 2 * sizes.route_clearance).max(sizes.row_gap));
        assert!(((padding + sizes.frame_gap).ceil() as i32) > padding.ceil() as i32, "the frame gap would show");
        assert_eq!(crew.y1, port.y0, "one border");
        assert!((port.inner.y0 - port.y0 - offsets[1].top).abs() < 1e-9, "the lower lane keeps its title room");
        assert!(crew.y1 - crew.inner.y1 >= offsets[0].bottom, "the upper lane takes the slack");
        assert_eq!((crew.x0, crew.x1), (port.x0, port.x1));
        assert!(slots.band_frames.is_empty());
    }

    /// The shared border of two lanes is a frame band a line crosses for free; the border of a container of the author
    /// inside a lane is a frame band whose crossing costs.
    #[test]
    fn the_borders_of_the_grid_are_not_priced() {
        let json = LANES.replace(r#""relations""#, r#""containers":[{"id":"dock","row":"port","contains":["crane"]}],"relations""#);
        let (graph, _, slots, _) = layout(&json, &[(0, 0), (1, 0)]);
        let (port, dock) = (frame(&graph, &slots, "port"), frame(&graph, &slots, "dock"));
        let flags_at = |x: f64, y: f64| slots.flags[slots.crossing_at(x.round() as i32, y.round() as i32)];
        let middle = (dock.x0 + dock.x1) / 2.0;
        let shared = flags_at(middle, port.y0);
        assert!(shared & HORIZONTAL_FRAME_BAND != 0 && shared & PRICED_HORIZONTAL_BAND == 0, "{shared}");
        let authored = flags_at(middle, dock.y0);
        assert!(authored & HORIZONTAL_FRAME_BAND != 0 && authored & PRICED_HORIZONTAL_BAND != 0, "{authored}");
    }

    /// The outer rectangle of the grid is the one around its lanes; a segment beside it is outside along its whole
    /// length, a segment across its border only beyond it. A diagram without a grid has none.
    #[test]
    fn the_grid_outline_measures_lines_outside() {
        let (graph, _, slots, _) = layout(LANES, &[(0, 0), (1, 0)]);
        let (crew, port) = (frame(&graph, &slots, "crew"), frame(&graph, &slots, "port"));
        let grid = slots.grid_outline.expect("a grid");
        assert_eq!((grid.x0, grid.y0, grid.x1, grid.y1), (crew.x0, crew.y0, port.x1, port.y1));
        let (left, top, bottom) = (grid.x0.floor() as i32 - 1, grid.y0.ceil() as i32, grid.y1.floor() as i32);
        assert_eq!(slots.outside_grid((left, top), (left, bottom)), (bottom - top) as f64, "beside the grid");
        let inside = grid.x0.ceil() as i32 + 1;
        assert_eq!(slots.outside_grid((inside, top), (inside, bottom)), 0.0, "inside the grid");
        assert!((slots.outside_grid((left, top), (inside, top)) - (grid.x0 - left as f64)).abs() < 1e-9, "across the border");
        let plain = r#"{"nodes":[{"id":"pilot","name":"Pilot"},{"id":"crane","name":"Crane"}],"relations":[{"from":"pilot","to":"crane"}]}"#;
        let (_, _, slots, _) = layout(plain, &[(0, 0), (1, 0)]);
        assert!(slots.grid_outline.is_none());
        assert_eq!(slots.outside_grid((0, 0), (0, 5)), 0.0);
    }

    /// A lane with a nested frame gives its side paddings to every lane: the side room of the grid beyond the nested
    /// frame's border. They share one left and one right border.
    #[test]
    fn a_nested_frame_widens_every_lane() {
        let nested = r#"{"grid":{"rows":[{"id":"crew"},{"id":"port"}]},
            "nodes":[{"id":"pilot","name":"Pilot","row":"crew"},{"id":"crane","name":"Crane","row":"port"}],
            "containers":[{"id":"dock","label":"Dock","contains":["crane"]}],
            "relations":[{"from":"pilot","to":"crane"}]}"#;
        let (graph, sizes, slots, _) = layout(nested, &[(0, 0), (1, 0)]);
        let (crew, port, dock) = (frame(&graph, &slots, "crew"), frame(&graph, &slots, "port"), frame(&graph, &slots, "dock"));
        let inside = sizes.frame_offsets_of(1, "Dock", false, None);
        let side = sizes.cell_room.side / sizes.rail_pixels;
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert!(close(crew.inner.x0 - crew.x0, side + inside.left) && close(crew.x1 - crew.inner.x1, side + inside.right));
        assert!(close(dock.x0 - port.x0, side) && close(port.x1 - dock.x1, side));
        assert_eq!((crew.x0, crew.x1), (port.x0, port.x1));
        assert!(port.x0 < dock.x0 && dock.x1 < port.x1);
        assert_eq!(crew.y1, port.y0);
    }

    /// An empty lane between two lanes widens their corridor by its room and stands in it as a frame of its title,
    /// as wide as the lanes, between their borders.
    #[test]
    fn an_empty_lane_widens_the_corridor_by_its_room() {
        let (graph, sizes, plain, settings) = layout(LANES, &[(0, 0), (1, 0)]);
        let idle = r#"{"grid":{"rows":[{"id":"crew"},{"id":"idle","label":"Idle"},{"id":"port"}]},
            "nodes":[{"id":"pilot","name":"Pilot","row":"crew"},{"id":"crane","name":"Crane","row":"port"}],
            "relations":[{"from":"pilot","to":"crane"}]}"#;
        let (idle_graph, _, slots, _) = layout(idle, &[(0, 0), (1, 0)]);
        let room = settings.grid.empty_band_pixels / sizes.rail_pixels;
        assert_eq!(corridor(&slots, &sizes) - corridor(&plain, &sizes), room as i32);
        let [band] = &slots.band_frames[..] else { panic!("one empty band") };
        let (crew, port) = (frame(&idle_graph, &slots, "crew"), frame(&idle_graph, &slots, "port"));
        assert_eq!((band.frame.y0, band.frame.y1), (crew.y1, port.y0));
        assert_eq!(port.y0 - crew.y1, room);
        assert_eq!((band.frame.x0, band.frame.x1), (crew.x0, crew.x1));
        assert_eq!(idle_graph.grid_empty_bands[band.empty].label, "Idle");
        assert_eq!(graph.grid_empty_bands.len(), 0);
    }

    /// A table of two rows by two columns, one cell empty.
    pub(crate) const TABLE: &str = r#"{"grid":{"rows":[{"id":"crew","label":"Crew"},{"id":"port","label":"Port authority"}],
            "columns":[{"id":"load","label":"1. Load"},{"id":"fly","label":"2. Fly"}],"border":"dashed"},
        "nodes":[{"id":"pilot","name":"Pilot","row":"crew","column":"load"},{"id":"crane","name":"Crane","row":"port","column":"fly"},
                 {"id":"wing","name":"Wing","row":"crew","column":"fly"}],
        "relations":[{"from":"pilot","to":"crane"}]}"#;

    /// The strip of the row titles stands in the first column corridor and the strip of the column titles in the first
    /// row corridor: each corridor grows by its strip, the outer rectangle of the grid holds the strips, and every
    /// crossing in them is `BLOCKED`. The cells of a table have no title room: their top padding is their bottom one.
    #[test]
    fn the_title_strips_of_a_table_stand_in_the_first_corridors() {
        let (graph, sizes, slots, _) = layout(TABLE, &[(0, 0), (1, 1), (0, 1)]);
        let table = sizes.table.as_ref().expect("a table");
        let (strip_left, strip_top) = (table.left_strip / sizes.rail_pixels, table.top_strip / sizes.rail_pixels);
        assert!(strip_left > 0.0 && strip_top > 0.0);
        let pilot = frame(&graph, &slots, "crew/load");
        let outer = slots.grid_outline.expect("a grid");
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert!(close(pilot.x0 - outer.x0, strip_left) && close(pilot.y0 - outer.y0, strip_top));
        // The corridor holds the padding of the cell, the strip and the clearance of a route outside it.
        assert!(close(slots.column_starts[0] as f64 - outer.x0, pilot.inner.x0 - pilot.x0 + strip_left));
        assert!(close(slots.row_starts[0] as f64 - outer.y0, pilot.inner.y0 - pilot.y0 + strip_top));
        assert!(outer.x0 >= sizes.route_clearance as f64 && outer.y0 >= sizes.route_clearance as f64);
        let blocked = |x: usize, y: usize| slots.flags[y * slots.width + x] & BLOCKED != 0;
        let lines = |low: f64, high: f64| (low.ceil() as usize..).take_while(move |&line| (line as f64) < high);
        for x in lines(outer.x0, pilot.x0) {
            assert!(lines(outer.y0, outer.y1).all(|y| blocked(x, y)), "the left strip at {x}");
        }
        for y in lines(outer.y0, pilot.y0) {
            assert!(lines(outer.x0, outer.x1).all(|x| blocked(x, y)), "the top strip at {y}");
        }
        assert!(close(pilot.inner.y0 - pilot.y0, sizes.cell_room.bottom / sizes.rail_pixels));
        assert_eq!((pilot.title.width, pilot.title.height), (0.0, 0.0));
    }

    /// A row whose title needs more than one slot grows by half the difference at each border: the row of a long
    /// title is taller, the corridor under it widens, and its cells take a deeper top padding, so what they hold stays
    /// in the middle.
    #[test]
    fn a_row_grows_for_a_long_title() {
        let (graph, sizes, short, _) = layout(TABLE, &[(0, 0), (1, 1), (0, 1)]);
        let title = "the crew of the night shift on the outer pier ".repeat(5);
        let long = TABLE.replace(r#""label":"Crew""#, &format!(r#""label":"{title}""#));
        let (long_graph, long_sizes, long, _) = layout(&long, &[(0, 0), (1, 1), (0, 1)]);
        let table = long_sizes.table.as_ref().expect("a table");
        let (short_crew, long_crew) = (frame(&graph, &short, "crew/load"), frame(&long_graph, &long, "crew/load"));
        assert!(long_crew.y1 - long_crew.y0 >= table.row_needs[0] / sizes.rail_pixels - 1e-9);
        assert!(long_crew.y1 - long_crew.y0 > short_crew.y1 - short_crew.y0);
        assert!(long.row_starts[1] > short.row_starts[1]);
        let top = |frame: &FrameRect| frame.inner.y0 - frame.y0;
        assert!(top(long_crew) > top(short_crew));
    }
}
