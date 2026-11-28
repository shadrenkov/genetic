//! The finishing pass: the last step of drawing an architecture diagram, in pixels, after the routes, the labels and
//! the score. It changes no slot, no route on the grid and no score; the search never sees it.
//!
//! The grid gives a tall node every slot it spans, while its box ends where its content ends: the room between the
//! box and the bottom of its last slot holds no other node, and a line the grid laid there keeps a distance the
//! picture does not need. The pass lifts such a horizontal piece toward the box: to the level of a parallel piece of
//! another relation of the same node when one lies on the way, so the two line up, or else to the box plus the
//! straight piece of a port. The pieces of one group on that level — a shared trunk — move together, the vertical
//! pieces at their ends stretch or shrink, and a label standing on a moved piece moves with it.
//!
//! Then the pass spreads the ports in use of every side: the router takes the ports it needs among the middle of a
//! side and the ports on each side of it, so two lines may stand at the middle and beside it. The pass moves them
//! symmetric about the middle and evenly — one in the middle, two half a spacing to each side of it, three the middle
//! and a spacing to each side —, the piece at a port along the side and the next piece stretched or shrunk. A
//! straight line between two nodes moves whole, and only when its port at the other node moves by as much to stand
//! spread there. The left and the right side of a tall node keep their ports by its rows.
//!
//! A move is taken only when nothing gets worse: no moved or stretched piece crosses a node, a label, a frame title,
//! a frame border or a line it did not cross before, none comes closer than the grid keeps to a line, a box or a frame
//! border it was not that close to before, every stretched piece keeps the length of a port's straight piece or of an
//! inner run, and a moved label meets nothing it did not meet before. Nodes go in spec order, pieces in the order of
//! the relations and along each relation, so the same layout gives the same picture.

use crate::compaction::SidePorts;
use crate::files::{EdgeGeometry, FrameGeometry, NodeGeometry};
use crate::geometry::{EPSILON, Rect};
use crate::graph::DiagramGraph;
use crate::sizes::RailSizes;
use crate::slots::{Axis, DOWN, LEFT, OPPOSITE_SIDE, RIGHT, SIDES, Side};
use std::collections::BTreeSet;

/// The grid keeps two parallel lines of different relations at least one rail apart: a rail holds one line.
pub(crate) const LINE_GAP_RAILS: f64 = 1.0;

/// The four sides of a rectangle as segments: top, right, bottom, left.
fn sides(rect: &Rect) -> [Segment; 4] {
    let (a, b, c, d) = ([rect.x0, rect.y0], [rect.x1, rect.y0], [rect.x1, rect.y1], [rect.x0, rect.y1]);
    [(a, b), (b, c), (d, c), (a, d)]
}

type Segment = ([f64; 2], [f64; 2]);

/// The distances the pass keeps, in pixels.
#[derive(Debug, Clone, Copy)]
pub struct FinishSizes {
    /// The straight piece at a port: a lifted piece stays this far under the box it passes, and a piece that enters
    /// a port keeps this length.
    pub port_gap: f64,
    /// The least length of an inner piece.
    pub min_run: f64,
    /// The least distance between two parallel lines of different relations, and between a line and a box.
    pub line_gap: f64,
    /// The least distance between a line and a frame border it runs along.
    pub frame_gap: f64,
    /// `render.multiport_gap`: the least clear gap between the strokes of two ends beside each other at a side.
    pub lane_gap: f64,
}

impl FinishSizes {
    pub fn of(sizes: &RailSizes, render: &crate::settings::RenderSettings) -> FinishSizes {
        FinishSizes {
            port_gap: sizes.port_straight as f64 * sizes.rail_pixels,
            min_run: sizes.min_run as f64 * sizes.rail_pixels,
            line_gap: LINE_GAP_RAILS * sizes.rail_pixels,
            frame_gap: sizes.frame_clearance * sizes.rail_pixels,
            lane_gap: render.multiport_gap,
        }
    }
}

/// What the lines of the picture run among, in pixels: the node boxes and the slots they span, in spec order, the
/// frames and their titles, and where the ports of every side of a node stand.
pub struct Scene {
    pub boxes: Vec<Rect>,
    pub spans: Vec<Rect>,
    pub frames: Vec<Rect>,
    pub titles: Vec<Rect>,
    /// By node and side — right, bottom, left, top —, pixels: none for a side whose ports are not spread.
    pub ports: Vec<[Option<SidePorts>; 4]>,
    /// By relation, from its middle to the outer side of its stroke at its source and at its target, pixels: half
    /// its width, for a band its outline and at its target its head. Empty — every relation a line without a type.
    pub reach: Vec<[f64; 2]>,
}

impl Scene {
    /// `spans` — the slot rect of every node in pixels; `ports` — the ports of its sides in pixels.
    pub fn of(nodes: &[NodeGeometry], spans: Vec<Rect>, frames: &[FrameGeometry], ports: Vec<[Option<SidePorts>; 4]>, reach: Vec<[f64; 2]>) -> Scene {
        Scene {
            ports,
            reach,
            boxes: nodes.iter().map(|node| Rect::of_box(node.x, node.y, node.width, node.height)).collect(),
            spans,
            frames: frames.iter().map(|frame| Rect::of_box(frame.x, frame.y, frame.width, frame.height)).collect(),
            titles: frames
                .iter()
                .filter(|frame| frame.title.width > 0.0 && !frame.cell)
                .map(|frame| Rect::of_box(frame.title.x, frame.title.y, frame.title.width, frame.title.height))
                .collect(),
        }
    }
}

fn horizontal(segment: &Segment) -> bool {
    (segment.0[1] - segment.1[1]).abs() < EPSILON
}

fn segments(points: &[[f64; 2]]) -> impl Iterator<Item = (usize, Segment)> + '_ {
    points.windows(2).enumerate().map(|(index, pair)| (index, (pair[0], pair[1])))
}

/// The span of a segment along its axis and its level across it.
fn along_and_level(segment: &Segment) -> ((f64, f64), f64) {
    let (a, b) = segment;
    if horizontal(segment) {
        ((a[0].min(b[0]), a[0].max(b[0])), a[1])
    } else {
        ((a[1].min(b[1]), a[1].max(b[1])), a[0])
    }
}

/// A segment runs through the inside of a rectangle; touching its border is no crossing.
fn through(segment: &Segment, rect: &Rect) -> bool {
    let ((low, high), level) = along_and_level(segment);
    let axis = if horizontal(segment) { Axis::Right } else { Axis::Down };
    let ((along_low, along_high), (across_low, across_high)) = (rect.span(axis), rect.span(axis.other()));
    across_low + EPSILON < level && level < across_high - EPSILON && low < along_high - EPSILON && along_low + EPSILON < high
}

/// Two segments, one across the other, cross inside both.
fn cross(first: &Segment, second: &Segment) -> bool {
    if horizontal(first) == horizontal(second) {
        return false;
    }
    let ((low, high), level) = along_and_level(first);
    let ((other_low, other_high), other_level) = along_and_level(second);
    low + EPSILON < other_level && other_level < high - EPSILON && other_low + EPSILON < level && level < other_high - EPSILON
}

/// Two parallel segments run closer than `gap` over a common stretch, or lie on one level with their ends closer
/// than `gap`.
fn close(first: &Segment, second: &Segment, gap: f64) -> bool {
    if horizontal(first) != horizontal(second) {
        return false;
    }
    let ((low, high), level) = along_and_level(first);
    let ((other_low, other_high), other_level) = along_and_level(second);
    let across = (level - other_level).abs();
    let common = high.min(other_high) - low.max(other_low);
    (across < gap - EPSILON && common > EPSILON) || (across < EPSILON && common > EPSILON - gap)
}

fn label_rect(edge: &EdgeGeometry) -> Option<Rect> {
    edge.label.as_ref().map(|label| Rect::of_box(label.text_box.x, label.text_box.y, label.text_box.width, label.text_box.height))
}

/// Something a relation's piece or label meets that it should not: the relation and its piece or label first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Conflict {
    /// A piece crosses a piece of a relation of another group.
    Line(usize, usize, usize, usize),
    /// A piece runs closer than the line gap to a piece of a relation of another group.
    Near(usize, usize, usize, usize),
    /// A piece runs through a node box, or closer than the line gap along one of its sides.
    Box(usize, usize, usize),
    NearBox(usize, usize, usize, usize),
    /// A piece runs through the label of another relation, of its group too.
    Label(usize, usize, usize),
    /// A piece crosses a frame border, or runs along one closer than the frame gap.
    Border(usize, usize, usize, usize),
    NearBorder(usize, usize, usize, usize),
    /// A piece runs through a frame title.
    Title(usize, usize, usize),
    /// A label overlaps a node box, another label or a frame title, or a piece of another relation runs through it.
    LabelOnBox(usize, usize),
    LabelOnLabel(usize, usize),
    LabelOnTitle(usize, usize),
    LabelOnLine(usize, usize, usize),
}

/// The conflicts of the pieces and labels of `edges` — the relations a move changes — in the picture `all`.
fn conflicts(graph: &DiagramGraph, scene: &Scene, all: &[EdgeGeometry], edges: &[usize], sizes: &FinishSizes) -> BTreeSet<Conflict> {
    let mut found = BTreeSet::new();
    let group = |edge: usize| graph.edges[edge].group;
    // Counted by widths, two pieces keep the line gap, and a band more: its outline and the lane gap beyond it.
    let near_gap = |edge: usize, other: usize| sizes.line_gap.max(body(scene, edge) + body(scene, other) + sizes.lane_gap);
    for &edge in edges {
        for (piece, segment) in segments(&all[edge].points) {
            for (other, other_edge) in all.iter().enumerate() {
                // A label of the relation's own group counts: a trunk may not run through the label of a branch.
                if other != edge && label_rect(other_edge).is_some_and(|label| through(&segment, &label)) {
                    found.insert(Conflict::Label(edge, piece, other));
                }
                if group(other) == group(edge) {
                    continue;
                }
                for (other_piece, other_segment) in segments(&other_edge.points) {
                    if cross(&segment, &other_segment) {
                        found.insert(Conflict::Line(edge, piece, other, other_piece));
                    }
                    if close(&segment, &other_segment, near_gap(edge, other)) {
                        found.insert(Conflict::Near(edge, piece, other, other_piece));
                    }
                }
            }
            for (node, rect) in scene.boxes.iter().enumerate() {
                if through(&segment, rect) {
                    found.insert(Conflict::Box(edge, piece, node));
                }
                for (side, side_segment) in sides(rect).iter().enumerate() {
                    if close(&segment, side_segment, sizes.line_gap) {
                        found.insert(Conflict::NearBox(edge, piece, node, side));
                    }
                }
            }
            for (frame, rect) in scene.frames.iter().enumerate() {
                for (side, side_segment) in sides(rect).iter().enumerate() {
                    if cross(&segment, side_segment) {
                        found.insert(Conflict::Border(edge, piece, frame, side));
                    }
                    if close(&segment, side_segment, sizes.frame_gap) {
                        found.insert(Conflict::NearBorder(edge, piece, frame, side));
                    }
                }
            }
            for (title, rect) in scene.titles.iter().enumerate() {
                if through(&segment, rect) {
                    found.insert(Conflict::Title(edge, piece, title));
                }
            }
        }
        let Some(label) = label_rect(&all[edge]) else { continue };
        for (node, rect) in scene.boxes.iter().enumerate() {
            if label.meets(rect, EPSILON) {
                found.insert(Conflict::LabelOnBox(edge, node));
            }
        }
        for (title, rect) in scene.titles.iter().enumerate() {
            if label.meets(rect, EPSILON) {
                found.insert(Conflict::LabelOnTitle(edge, title));
            }
        }
        for (other, other_edge) in all.iter().enumerate() {
            if other == edge {
                continue;
            }
            if label_rect(other_edge).is_some_and(|other_label| label.meets(&other_label, EPSILON)) {
                found.insert(Conflict::LabelOnLabel(edge, other));
            }
            for (other_piece, other_segment) in segments(&other_edge.points) {
                if through(&other_segment, &label) {
                    found.insert(Conflict::LabelOnLine(edge, other, other_piece));
                }
            }
        }
    }
    found
}

/// The piece of a relation its label stands on: the nearest to the label's box, then to its centre, so a wide label
/// beside a short piece by a turn belongs to that piece, not to the next one its centre lies nearer.
fn piece_of_label(edge: &EdgeGeometry) -> Option<usize> {
    let label = label_rect(edge)?;
    let centre = [(label.x0 + label.x1) / 2.0, (label.y0 + label.y1) / 2.0];
    let distance = |segment: &Segment| {
        let ((low, high), level) = along_and_level(segment);
        let (along, across) = if horizontal(segment) { (centre[0], centre[1]) } else { (centre[1], centre[0]) };
        let outside = (low - along).max(along - high).max(0.0);
        outside.hypot(across - level)
    };
    let to_box = |segment: &Segment| {
        let (x0, x1) = (segment.0[0].min(segment.1[0]), segment.0[0].max(segment.1[0]));
        let (y0, y1) = (segment.0[1].min(segment.1[1]), segment.0[1].max(segment.1[1]));
        let dx = (x0 - label.x1).max(label.x0 - x1).max(0.0);
        let dy = (y0 - label.y1).max(label.y0 - y1).max(0.0);
        dx.hypot(dy)
    };
    segments(&edge.points)
        .min_by(|first, second| to_box(&first.1).total_cmp(&to_box(&second.1)).then_with(|| distance(&first.1).total_cmp(&distance(&second.1))))
        .map(|(piece, _)| piece)
}

/// The horizontal inner pieces of one group on `level` joined to the piece `seed` along it, each as a relation and a
/// piece. None when a piece of another group or a first or last piece lies on that level joined to them: they
/// cannot move apart.
fn trunk(graph: &DiagramGraph, edges: &[EdgeGeometry], seed: (usize, usize), level: f64) -> Option<Vec<(usize, usize)>> {
    let on_level: Vec<(usize, usize, (f64, f64))> = edges
        .iter()
        .enumerate()
        .flat_map(|(edge, geometry)| segments(&geometry.points).map(move |(piece, segment)| (edge, piece, segment)))
        .filter(|(_, _, segment)| horizontal(segment) && (segment.0[1] - level).abs() < EPSILON)
        .map(|(edge, piece, segment)| (edge, piece, along_and_level(&segment).0))
        .collect();
    let span_of = |edge: usize, piece: usize| on_level.iter().find(|item| item.0 == edge && item.1 == piece).map(|item| item.2);
    let mut joined = vec![(seed.0, seed.1, span_of(seed.0, seed.1)?)];
    let mut grown = true;
    while grown {
        grown = false;
        for &(edge, piece, span) in &on_level {
            if joined.iter().any(|item| item.0 == edge && item.1 == piece) {
                continue;
            }
            if joined.iter().any(|item| span.0 <= item.2.1 + EPSILON && item.2.0 <= span.1 + EPSILON) {
                joined.push((edge, piece, span));
                grown = true;
            }
        }
    }
    let group = graph.edges[seed.0].group;
    let movable = |&(edge, piece, _): &(usize, usize, (f64, f64))| {
        graph.edges[edge].group == group && piece > 0 && piece + 2 < edges[edge].points.len()
    };
    if !joined.iter().all(movable) {
        return None;
    }
    let mut pieces: Vec<(usize, usize)> = joined.into_iter().map(|(edge, piece, _)| (edge, piece)).collect();
    pieces.sort_unstable();
    Some(pieces)
}

/// The pieces of `trunk` on a new level: the edges as they would be drawn, or None when a piece at either end would
/// turn back or come out shorter than it may be.
fn lifted(edges: &[EdgeGeometry], trunk: &[(usize, usize)], level: f64, sizes: &FinishSizes) -> Option<Vec<EdgeGeometry>> {
    let mut moved = edges.to_vec();
    let shift = level - edges[trunk[0].0].points[trunk[0].1][1];
    for &(edge, piece) in trunk {
        let points = &edges[edge].points;
        // The vertical pieces before and after keep their direction and their least length.
        for (end, far) in [(piece, piece - 1), (piece + 1, piece + 2)] {
            let before = points[end][1] - points[far][1];
            let after = before + shift;
            let least = if far == 0 || far + 1 == points.len() { sizes.port_gap } else { sizes.min_run };
            if before.signum() != after.signum() || after.abs() < least - EPSILON {
                return None;
            }
        }
        moved[edge].points[piece][1] = level;
        moved[edge].points[piece + 1][1] = level;
    }
    for &(edge, piece) in trunk {
        if piece_of_label(&edges[edge]) == Some(piece)
            && let Some(label) = &mut moved[edge].label
            && (label.text_box.y - edges[edge].label.as_ref().expect("a label").text_box.y).abs() < EPSILON
        {
            label.text_box.y = crate::geometry::round(label.text_box.y + shift);
        }
    }
    Some(moved)
}

/// The levels a piece on `level` under the box of `node` may rise to, nearest the box first: the levels of
/// horizontal pieces of other relations of the node that lie on the way, then the box plus a port's straight piece.
fn targets(graph: &DiagramGraph, edges: &[EdgeGeometry], node: usize, floor: f64, level: f64, group: u32) -> Vec<f64> {
    let mut levels: Vec<f64> = graph
        .edges
        .iter()
        .enumerate()
        .filter(|(_, edge)| (edge.source == node || edge.target == node) && edge.group != group)
        .flat_map(|(index, _)| segments(&edges[index].points).map(|(_, segment)| segment))
        .filter(horizontal)
        .map(|segment| segment.0[1])
        .filter(|&other| other > floor - EPSILON && other < level - EPSILON)
        .collect();
    levels.sort_by(f64::total_cmp);
    levels.dedup_by(|first, second| (*first - *second).abs() < EPSILON);
    if floor < level - EPSILON && !levels.iter().any(|&other| (other - floor).abs() < EPSILON) {
        levels.push(floor);
    }
    levels
}

/// Lifts the horizontal pieces in the room under tall boxes and spreads the ports of every side, as the module says.
/// Returns how many trunks and sides moved.
/// `frozen` — by relation, at its source and at its target: an end the pass leaves where it stands — an end in the lanes
/// the routing laid (`routing.lane_room`), or the far end a lane carries; the pieces of such a line are not lifted
/// either. Empty — none.
pub fn finish_pass(graph: &DiagramGraph, scene: &Scene, edges: &mut Vec<EdgeGeometry>, sizes: &FinishSizes, frozen: &[[bool; 2]]) -> usize {
    let is_frozen = |edge: usize| frozen.get(edge).is_some_and(|ends| ends[0] || ends[1]);
    let mut moves = 0;
    for (node, (node_box, span)) in scene.boxes.iter().zip(&scene.spans).enumerate() {
        if span.y1 - node_box.y1 < EPSILON {
            continue;
        }
        let floor = crate::geometry::round(node_box.y1 + sizes.port_gap);
        let mut tried: BTreeSet<(usize, usize)> = BTreeSet::new();
        for edge in 0..edges.len() {
            for piece in 1..edges[edge].points.len().saturating_sub(2) {
                if tried.contains(&(edge, piece)) {
                    continue;
                }
                let segment = (edges[edge].points[piece], edges[edge].points[piece + 1]);
                let ((low, high), level) = along_and_level(&segment);
                let under = horizontal(&segment)
                    && level > floor + EPSILON
                    && level < span.y1 + sizes.line_gap + EPSILON
                    && low < node_box.x1 - EPSILON
                    && node_box.x0 + EPSILON < high;
                if !under {
                    continue;
                }
                let Some(pieces) = trunk(graph, edges, (edge, piece), level).filter(|pieces| !pieces.iter().any(|&(edge, _)| is_frozen(edge))) else {
                    tried.insert((edge, piece));
                    continue;
                };
                tried.extend(pieces.iter().copied());
                let changed: Vec<usize> = pieces.iter().map(|&(edge, _)| edge).collect::<BTreeSet<_>>().into_iter().collect();
                let before = conflicts(graph, scene, edges, &changed, sizes);
                for target in targets(graph, edges, node, floor, level, graph.edges[edge].group) {
                    let Some(moved) = lifted(edges, &pieces, target, sizes) else { continue };
                    if conflicts(graph, scene, &moved, &changed, sizes).is_subset(&before) {
                        *edges = moved;
                        moves += 1;
                        break;
                    }
                }
            }
        }
    }
    let (slides, mut fixed) = slide_ports(graph, scene, edges, sizes, frozen);
    for (edge, ends) in frozen.iter().enumerate() {
        fixed.extend([(edge, true), (edge, false)].into_iter().filter(|&(_, source)| ends[usize::from(!source)]));
    }
    moves + slides + spread_ends(graph, scene, edges, sizes, &fixed)
}

/// From the middle of a relation to the outer side of its body's stroke, pixels.
fn body(scene: &Scene, edge: usize) -> f64 {
    scene.reach.get(edge).map_or(crate::looks::RELATION_WIDTH / 2.0, |reach| reach[0])
}

/// Slides the port of a line along its side to the level of the line where its last piece — or its first — is a
/// jog only to reach the port: the line runs toward the node, steps along the side and turns in again. With the
/// port at the level of the piece before the jog, the line enters straight and two bends go. The port stays on the
/// side, a line gap off its corners; it must hold the line alone, the line may be no band and the jog may carry no
/// label; the slide is taken only when nothing gets worse, as a lift. Returns how many ports slid and the slid ends,
/// by relation and end: the spreading of the ports of a side leaves them where they are.
fn slide_ports(graph: &DiagramGraph, scene: &Scene, edges: &mut [EdgeGeometry], sizes: &FinishSizes, frozen: &[[bool; 2]]) -> (usize, BTreeSet<(usize, bool)>) {
    let mut fixed = BTreeSet::new();
    let held = |edge: usize, source: bool| frozen.get(edge).is_some_and(|ends| ends[usize::from(!source)]);
    for edge in 0..edges.len() {
        // Of a line with a jog at each end, the end whose port lands nearer the middle of its side slides first.
        let off_middle = |source: bool| {
            let points = &edges[edge].points;
            let count = points.len();
            if count < 4 {
                return 0.0;
            }
            let (port, out, jog) = if source { (points[0], points[1], points[2]) } else { (points[count - 1], points[count - 2], points[count - 3]) };
            let rect = scene.boxes[if source { graph.edges[edge].source } else { graph.edges[edge].target }];
            let middle = [(rect.x0 + rect.x1) / 2.0, (rect.y0 + rect.y1) / 2.0];
            // A piece out of the port across x runs along a side of y.
            let along = usize::from((port[1] - out[1]).abs() < EPSILON);
            (jog[along] - middle[along]).abs()
        };
        let ends = if off_middle(false) < off_middle(true) { [false, true] } else { [true, false] };
        for source in ends {
            let count = edges[edge].points.len();
            if count < 4 || graph.band(edge).is_some() || held(edge, source) {
                continue;
            }
            // The points from the port inward: the port, the end of its piece, the end of the jog, the next point.
            let index = |step: usize| if source { step } else { count - 1 - step };
            let points = &edges[edge].points;
            let [port, out, jog, next] = [0, 1, 2, 3].map(|step| points[index(step)]);
            let node = if source { graph.edges[edge].source } else { graph.edges[edge].target };
            let rect = scene.boxes[node];
            let Some((across, out_way)) = (0..SIDES).find_map(|side| {
                let (across, level, way) = side_line(&rect, side);
                ((port[across] - level).abs() < EPSILON).then_some((across, way))
            }) else {
                continue;
            };
            let along = 1 - across;
            let leaves = |a: [f64; 2], b: [f64; 2]| (b[along] - a[along]).abs() < EPSILON && (b[across] - a[across]) * out_way > EPSILON;
            // Out of the port, along the side, and on out the same way: a jog.
            if !leaves(port, out) || (jog[across] - out[across]).abs() > EPSILON || (jog[along] - out[along]).abs() < EPSILON || !leaves(jog, next) {
                continue;
            }
            let (low, high) = if along == 0 { (rect.x0, rect.x1) } else { (rect.y0, rect.y1) };
            let level = jog[along];
            if level < low + sizes.line_gap - EPSILON || level > high - sizes.line_gap + EPSILON {
                continue;
            }
            // The port holds this line alone.
            let shared = edges.iter().enumerate().any(|(other, line)| {
                other != edge
                    && [line.points.first(), line.points.last()].into_iter().flatten().any(|point| {
                        (point[0] - port[0]).abs() < EPSILON && (point[1] - port[1]).abs() < EPSILON
                    })
            });
            let jog_pieces = [index(0).min(index(1)), index(1).min(index(2))];
            if shared || piece_of_label(&edges[edge]).is_some_and(|piece| jog_pieces.contains(&piece)) {
                continue;
            }
            let mut slid_port = port;
            slid_port[along] = level;
            let mut moved = edges.to_vec();
            let rest: Vec<[f64; 2]> = if source { points[3..].to_vec() } else { points[..count - 3].to_vec() };
            moved[edge].points = if source {
                std::iter::once(slid_port).chain(rest).collect()
            } else {
                rest.into_iter().chain(std::iter::once(slid_port)).collect()
            };
            // A label on the piece that now reaches the port keeps its place: the piece only grew. The slid port touches
            // no end it did not touch.
            if conflicts(graph, scene, &moved, &[edge], sizes).is_subset(&conflicts(graph, scene, edges, &[edge], sizes))
                && touching_pairs(graph, scene, &moved, sizes).is_subset(&touching_pairs(graph, scene, edges, sizes))
            {
                edges[edge].points = moved[edge].points.clone();
                fixed.insert((edge, source));
            }
        }
    }
    (fixed.len(), fixed)
}

/// A side of a node box: the axis across it (0 — x, for the right and the left side), its level on that axis and the
/// way out of the box along it.
fn side_line(rect: &Rect, side: Side) -> (usize, f64, f64) {
    match side {
        RIGHT => (0, rect.x1, 1.0),
        DOWN => (1, rect.y1, 1.0),
        LEFT => (0, rect.x0, -1.0),
        _ => (1, rect.y0, -1.0),
    }
}

/// One end of a line at a side of a node: the relation and whether it is its source end.
#[derive(Debug, Clone, Copy, PartialEq)]
struct PortEnd {
    edge: usize,
    source: bool,
}

/// The lines with the piece at one end moved along its side by `shift`: the next piece stretches or shrinks and a
/// label on the moved piece moves with it. A line of one piece moves whole. None when the next piece would turn back
/// or come out shorter than it may be.
fn shifted(edges: &[EdgeGeometry], end: PortEnd, along: usize, shift: f64, sizes: &FinishSizes, moved: &mut [EdgeGeometry]) -> Option<()> {
    let points = &edges[end.edge].points;
    let count = points.len();
    let (at, next) = if end.source { (0, 1) } else { (count - 1, count - 2) };
    let piece = at.min(next);
    if count > 2 {
        let far = if end.source { 2 } else { count - 3 };
        let before = points[far][along] - points[next][along];
        let after = before - shift;
        let least = if far == 0 || far + 1 == count { sizes.port_gap } else { sizes.min_run };
        if before.signum() != after.signum() || after.abs() < least - EPSILON {
            return None;
        }
    }
    let line = &mut moved[end.edge];
    // Of a line of one piece, `next` is its other end: the line moves whole.
    for index in [at, next] {
        line.points[index][along] = crate::geometry::round(points[index][along] + shift);
    }
    if piece_of_label(&edges[end.edge]) == Some(piece)
        && let (Some(label), Some(old)) = (&mut line.label, &edges[end.edge].label)
    {
        let box_along = if along == 0 { &mut label.text_box.x } else { &mut label.text_box.y };
        let old_along = if along == 0 { old.text_box.x } else { old.text_box.y };
        if (*box_along - old_along).abs() < EPSILON {
            *box_along = crate::geometry::round(old_along + shift);
        }
    }
    Some(())
}

/// The ends at one place of a side, spread as one: their place along the side, the ends, how far their strokes
/// reach to each side of that place — `half`, a head counted, which keeps the neighbours off, and `side`, the body
/// alone, which stands on the side itself: a head stands off the side, its point on it — and where their lines go from the side — the way a line turns after its piece
/// at the side (−1 toward the start of the side, 1 toward its end, 0 straight on to its other end) and the length of
/// that piece.
#[derive(Debug, Clone)]
struct EndGroup {
    place: f64,
    ends: Vec<PortEnd>,
    half: f64,
    side: f64,
    turn: i8,
    out: f64,
}

/// From the middle of the stroke of a relation at one of its ends to its outer side, pixels.
fn end_reach(scene: &Scene, end: PortEnd) -> f64 {
    scene.reach.get(end.edge).map_or(crate::looks::RELATION_WIDTH / 2.0, |reach| reach[usize::from(!end.source)])
}

/// Where the line of an end goes from its side, `along` the side: the way it turns after its piece at the side and
/// the length of that piece.
fn heading(edges: &[EdgeGeometry], end: PortEnd, along: usize) -> (i8, f64) {
    let points = &edges[end.edge].points;
    let count = points.len();
    let at = |step: usize| if end.source { points[step] } else { points[count - 1 - step] };
    let (port, out) = (at(0), at(1));
    let length = (out[0] - port[0]).abs() + (out[1] - port[1]).abs();
    if count < 3 {
        return (0, length);
    }
    let delta = at(2)[along] - out[along];
    (if delta > EPSILON { 1 } else if delta < -EPSILON { -1 } else { 0 }, length)
}

/// The ends of the lines at a side of `node` as `spread_ends` spreads them, grouped by their place, in order along
/// the side. A port slid to the level of its line (`fixed`, by relation and end) keeps its place and is left out.
/// None when a line's piece at the side does not leave it straight out. The ends of one place split where a band
/// stands among relations of other groups that part from it at the side's piece — every line of each from every line
/// of the others —: each takes a place of its own. The ends of one group at a place stay together, and so do
/// relations that run on together past that piece and the relations of one explicit fan. A group of ends of several
/// relation groups — lines of other looks the multiport lays side by side — is as wide as their strokes beside each
/// other.
fn side_groups(
    graph: &DiagramGraph,
    scene: &Scene,
    edges: &[EdgeGeometry],
    node: usize,
    side: usize,
    fixed: &BTreeSet<(usize, bool)>,
    sizes: &FinishSizes,
) -> Option<Vec<EndGroup>> {
    let (across, level, out) = side_line(&scene.boxes[node], side);
    let along = 1 - across;
    let mut places: Vec<(f64, Vec<PortEnd>)> = Vec::new();
    for (edge, line) in edges.iter().enumerate() {
        let count = line.points.len();
        if count < 2 {
            continue;
        }
        for (source, at, next) in [(true, 0, 1), (false, count - 1, count - 2)] {
            let owner = if source { graph.edges[edge].source } else { graph.edges[edge].target };
            let (point, after) = (line.points[at], line.points[next]);
            if owner != node || (point[across] - level).abs() > EPSILON {
                continue;
            }
            if (after[along] - point[along]).abs() > EPSILON || (after[across] - point[across]) * out < EPSILON {
                return None;
            }
            let end = PortEnd { edge, source };
            match places.iter_mut().find(|(place, _)| (place - point[along]).abs() < EPSILON) {
                Some((_, ends)) => ends.push(end),
                None => places.push((point[along], vec![end])),
            }
        }
    }
    places.retain(|(_, ends)| !ends.iter().any(|end| fixed.contains(&(end.edge, end.source))));
    let mut groups = Vec::new();
    for (place, ends) in places {
        // The ends of the place by relation group, in the order of the relations.
        let mut by_group: Vec<Vec<PortEnd>> = Vec::new();
        for end in ends {
            match by_group.iter_mut().find(|ends| graph.edges[ends[0].edge].group == graph.edges[end.edge].group) {
                Some(ends) => ends.push(end),
                None => by_group.push(vec![end]),
            }
        }
        let headings: Vec<(i8, f64)> = by_group.iter().map(|ends| heading(edges, ends[0], along)).collect();
        let banded = by_group.iter().flatten().any(|end| graph.band(end.edge).is_some());
        let apart = |a: (i8, f64), b: (i8, f64)| a.0 != b.0 || (a.1 - b.1).abs() > EPSILON;
        // Every line of the one group parts from every line of the other: a line that runs on beside a band past the
        // side's piece keeps the band's place, and the lanes of the multiport part the two.
        let part = |a: usize, b: usize| {
            by_group[a].iter().all(|&first| by_group[b].iter().all(|&second| apart(heading(edges, first, along), heading(edges, second, along))))
        };
        // The lines of one explicit fan leave one port by design: a fan of several looks stays one bundle.
        let first_fan = graph.edges[by_group[0][0].edge].fan;
        let one_fan = first_fan.is_some() && by_group.iter().flatten().all(|end| graph.edges[end.edge].fan == first_fan);
        let split = banded
            && !one_fan
            && by_group.len() > 1
            && (0..by_group.len()).all(|a| (a + 1..by_group.len()).all(|b| part(a, b)));
        let wide = |ends: &[PortEnd]| ends.iter().map(|&end| end_reach(scene, end)).fold(0.0, f64::max);
        let bodied = |ends: &[PortEnd]| ends.iter().map(|&end| body(scene, end.edge)).fold(0.0, f64::max);
        if split {
            for (ends, (turn, out)) in by_group.into_iter().zip(headings) {
                groups.push(EndGroup { place, half: wide(&ends), side: bodied(&ends), ends, turn, out });
            }
        } else {
            let (turn, out) = headings[0];
            let across = |reach: &dyn Fn(&[PortEnd]) -> f64| {
                let strokes: f64 = by_group.iter().map(|ends| 2.0 * reach(ends)).sum();
                (strokes + sizes.lane_gap * (by_group.len() - 1) as f64) / 2.0
            };
            let (half, side) = (across(&wide), across(&bodied));
            groups.push(EndGroup { place, half, side, ends: by_group.concat(), turn, out });
        }
    }
    // Ends split off one place stand in the order their lines go.
    groups.sort_by(|first, second| first.place.total_cmp(&second.place).then_with(|| rank(first).total_cmp(&rank(second))));
    Some(groups)
}

/// The rank of a group of ends along its side by where its lines go: first the lines that turn toward the start of
/// the side, the one that turns nearest outermost, then the lines straight on, then those that turn toward its end,
/// the one that turns nearest outermost — so no two lines leaving the side cross.
fn rank(group: &EndGroup) -> f64 {
    // The length of a piece at a side is far below this: the three ways stay apart.
    const WAYS_APART: f64 = 1.0e6;
    match group.turn {
        -1 => -WAYS_APART + group.out,
        0 => 0.0,
        _ => WAYS_APART - group.out,
    }
}

/// Where the groups of a side stand once spread, in their order: symmetric about the middle and evenly — one in the
/// middle, two half a spacing to each side of it, three the middle and a spacing to each side —, the spacing narrowed
/// until the stroke of every group stays within the farthest port of the side — a band's outline as a line's stroke would; a head stands off the side and counts only between
/// neighbours — and two neighbours keep the line gap between their
/// middles and the lane gap between their strokes. A group pinned to its place (`pinned`) keeps it: the spread then
/// stands about it, within the side. `room` — a straight run through a node holds the side: the side's ends along it;
/// then the ends stand within them, a line gap off each, past the farthest port if need be, and the spacing widens to
/// keep the neighbours of a wide band off it. None when the side cannot hold them so.
fn group_places(ports: &SidePorts, groups: &[EndGroup], pinned: &[bool], room: Option<(f64, f64)>, sizes: &FinishSizes) -> Option<Vec<f64>> {
    let count = groups.len();
    let half = (count as f64 - 1.0) / 2.0;
    let line = crate::looks::RELATION_WIDTH / 2.0;
    // On the side itself a group is as wide as its bodies: a head stands off the side, its point on it.
    let extra = |group: &EndGroup| (group.side - line).max(0.0);
    let mut spacing = ports.spacing;
    for (index, group) in groups.iter().enumerate() {
        let offset = (index as f64 - half).abs();
        if offset > EPSILON {
            spacing = spacing.min((ports.reach - extra(group)) / offset);
        }
    }
    let least = groups
        .windows(2)
        .map(|pair| sizes.line_gap.max(pair[0].half + pair[1].half + sizes.lane_gap))
        .fold(0.0, f64::max);
    if spacing < least - EPSILON {
        // About a run the ends stand off by as much as they need: the side's room bounds them below.
        room?;
        spacing = least;
    }
    // A pinned group sets where the spread stands: the others keep the spacing from it.
    let centre = match pinned.iter().position(|&pin| pin) {
        Some(index) => groups[index].place - (index as f64 - half) * spacing,
        None => ports.middle,
    };
    let places: Vec<f64> = (0..count).map(|index| crate::geometry::round(centre + (index as f64 - half) * spacing)).collect();
    let within = |group: &EndGroup, place: f64| match room {
        Some((low, high)) => place - extra(group) >= low + sizes.line_gap - EPSILON && place + extra(group) <= high - sizes.line_gap + EPSILON,
        None => (place - ports.middle).abs() + extra(group) <= ports.reach + EPSILON,
    };
    let fits = groups.iter().zip(&places).all(|(group, &place)| within(group, place));
    let kept = groups.iter().zip(&places).zip(pinned).all(|((group, place), &pin)| !pin || (place - group.place).abs() < EPSILON);
    (fits && kept).then_some(places)
}

/// Whether two relations read as one run where they meet a node: two bands of one look (`LineKey`: colours, width,
/// line, heads and band) — a flow the author drew as one. Lines of the same look going on through a node at one level
/// do so by chance: a call beside a call, a call beside its reply, a pair one way and back stand symmetric about the
/// middle of their side.
fn one_run(graph: &DiagramGraph, first: usize, second: usize) -> bool {
    graph.band(first).is_some() && graph.band(second).is_some() && graph.line_keys.get(first) == graph.line_keys.get(second)
}

/// Whether the straight band `edge` runs on through `node` from `point`, on one of its sides across `across`: another
/// straight band of its look (`one_run`) leaves, or enters, the opposite side of the node at the same level, so the two
/// make one straight run across the node.
fn runs_on(graph: &DiagramGraph, scene: &Scene, edges: &[EdgeGeometry], edge: usize, node: usize, point: [f64; 2], across: usize) -> bool {
    level_on(graph, scene, edges, edge, node, point, across, true)
}

/// `runs_on`, and with `straight` false the other band may turn past its piece at the node: a chain on one level
/// through the node, whatever its bands do farther on.
#[allow(clippy::too_many_arguments)]
fn level_on(graph: &DiagramGraph, scene: &Scene, edges: &[EdgeGeometry], edge: usize, node: usize, point: [f64; 2], across: usize, straight: bool) -> bool {
    let along = 1 - across;
    let rect = scene.boxes[node];
    let Some(side) = side_at(&rect, point, across) else { return false };
    let (_, opposite_level, out) = side_line(&rect, OPPOSITE_SIDE[side]);
    edges.iter().enumerate().any(|(other, geometry)| {
        let count = geometry.points.len();
        other != edge
            && (count == 2 || (!straight && count > 2))
            && one_run(graph, edge, other)
            && [(0, 1, graph.edges[other].source), (count - 1, count - 2, graph.edges[other].target)].into_iter().any(|(at, next, owner)| {
                let (point_at, after) = (geometry.points[at], geometry.points[next]);
                owner == node
                    && (point_at[across] - opposite_level).abs() < EPSILON
                    && (point_at[along] - point[along]).abs() < EPSILON
                    && (after[along] - point_at[along]).abs() < EPSILON
                    && (after[across] - point_at[across]) * out > EPSILON
            })
    })
}

/// Whether the line of an end is a straight band that makes one straight run with a band on the far side of a node, so
/// moving the end would break it: the run goes on through the node of the end, or through the node at its far end
/// (`runs_on`). A run holds its level on both sides of each node it crosses.
fn straight_through(graph: &DiagramGraph, scene: &Scene, edges: &[EdgeGeometry], end: PortEnd) -> bool {
    let points = &edges[end.edge].points;
    if points.len() != 2 {
        return false;
    }
    let line = &graph.edges[end.edge];
    let across = usize::from((points[0][1] - points[1][1]).abs() > EPSILON);
    let (near, far) = if end.source { ((line.source, points[0]), (line.target, points[1])) } else { ((line.target, points[1]), (line.source, points[0])) };
    [near, far].into_iter().any(|(node, point)| runs_on(graph, scene, edges, end.edge, node, point, across))
}

/// Whether an end of a band is level with the next band of its chain at its node — a band of its
/// look (`one_run`) leaves, or enters, the opposite side of the node at the same level —, both pieces at the node
/// across the sides. Neither line need be straight: a chain routed on one level holds it in the picture.
fn level_through(graph: &DiagramGraph, scene: &Scene, edges: &[EdgeGeometry], end: PortEnd) -> bool {
    let points = &edges[end.edge].points;
    let count = points.len();
    if count < 2 || graph.band(end.edge).is_none() {
        return false;
    }
    let line = &graph.edges[end.edge];
    let (node, point, next) = if end.source { (line.source, points[0], points[1]) } else { (line.target, points[count - 1], points[count - 2]) };
    // The piece at the node runs across its side: along the axis the line leaves the node by.
    let across = usize::from((point[1] - next[1]).abs() > EPSILON);
    if (point[1 - across] - next[1 - across]).abs() > EPSILON {
        return false;
    }
    level_on(graph, scene, edges, end.edge, node, point, across, false)
}

/// The ends of the bands that hold their level as a chain (`level_through`), by relation, at its source and at its
/// target: the multiport stands the lanes of a port about such a band rather than about their middle.
pub fn chain_held(graph: &DiagramGraph, scene: &Scene, edges: &[EdgeGeometry]) -> Vec<[bool; 2]> {
    (0..edges.len())
        .map(|edge| [true, false].map(|source| level_through(graph, scene, edges, PortEnd { edge, source })))
        .collect()
}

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

pub(crate) fn touching_ends(edges: &[EdgeGeometry], boxes: &[Rect], reach: &[[f64; 2]], keys: &[Option<crate::looks::LineKey>], gap: f64) -> Vec<TouchingEnds> {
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

/// The pairs of relations whose ends touch in `edges` (`touching_ends`).
fn touching_pairs(graph: &DiagramGraph, scene: &Scene, edges: &[EdgeGeometry], sizes: &FinishSizes) -> BTreeSet<[usize; 2]> {
    touching_ends(edges, &scene.boxes, &scene.reach, &graph.line_keys, sizes.lane_gap).into_iter().map(|touch| touch.edges).collect()
}

/// The side of `rect` a point lies on, of the sides across `across`.
fn side_at(rect: &Rect, point: [f64; 2], across: usize) -> Option<Side> {
    (0..SIDES).find(|&side| {
        let (side_across, level, _) = side_line(rect, side);
        side_across == across && (point[across] - level).abs() < EPSILON
    })
}

/// Whether the other end of a straight line may move along its side by `shift` with the line: it stays within the
/// farthest port of that side, or a line gap off the corners of a side without such ports, by the width of its
/// stroke. `alone` — the line is alone at the side being spread: then the other end, alone at its side too, moves
/// only to the middle of that side, or each lone end would pull the line to its own middle.
fn other_end_follows(
    graph: &DiagramGraph,
    scene: &Scene,
    edges: &[EdgeGeometry],
    end: PortEnd,
    shift: f64,
    alone: bool,
    fixed: &BTreeSet<(usize, bool)>,
    sizes: &FinishSizes,
) -> bool {
    let line = &graph.edges[end.edge];
    let other = PortEnd { edge: end.edge, source: !end.source };
    let node = if other.source { line.source } else { line.target };
    let points = &edges[end.edge].points;
    let point = if other.source { points[0] } else { points[points.len() - 1] };
    let rect = scene.boxes[node];
    let across = usize::from((points[0][1] - points[points.len() - 1][1]).abs() > EPSILON);
    let along = 1 - across;
    let Some(side) = side_at(&rect, point, across) else { return false };
    let moved = point[along] + shift;
    let extra = (body(scene, other.edge) - crate::looks::RELATION_WIDTH / 2.0).max(0.0);
    let ports = scene.ports.get(node).and_then(|sides| sides[side]);
    if alone {
        let lone = side_groups(graph, scene, edges, node, side, fixed, sizes).is_some_and(|groups| groups.len() == 1);
        if lone {
            return ports.is_some_and(|ports| (moved - ports.middle).abs() < EPSILON);
        }
    }
    match ports {
        Some(ports) => (moved - ports.middle).abs() + extra <= ports.reach + EPSILON,
        None => {
            let (low, high) = if along == 0 { (rect.x0, rect.x1) } else { (rect.y0, rect.y1) };
            moved - extra >= low + sizes.line_gap - EPSILON && moved + extra <= high - sizes.line_gap + EPSILON
        }
    }
}

/// The picture with the groups of a side moved to `places`, and the far ends of the straight lines that moved
/// whole; None when a line cannot move so — a piece would turn back or come out too short, the far end of a
/// straight line is pinned or cannot follow — or when something gets worse.
#[allow(clippy::too_many_arguments)]
fn moved_side(
    graph: &DiagramGraph,
    scene: &Scene,
    edges: &[EdgeGeometry],
    along: usize,
    groups: &[EndGroup],
    places: &[f64],
    pins: &BTreeSet<(usize, bool)>,
    fixed: &BTreeSet<(usize, bool)>,
    sizes: &FinishSizes,
) -> Option<(Vec<EdgeGeometry>, Vec<(usize, bool)>)> {
    let mut moved = edges.to_vec();
    let mut followed = Vec::new();
    for (group, &place) in groups.iter().zip(places) {
        let shift = place - group.place;
        if shift.abs() < EPSILON {
            continue;
        }
        for &end in &group.ends {
            if edges[end.edge].points.len() == 2 {
                let far = (end.edge, !end.source);
                if pins.contains(&far)
                    || !other_end_follows(graph, scene, edges, end, shift, groups.len() == 1, fixed, sizes)
                    || far_port_shared(edges, end, &group.ends)
                {
                    return None;
                }
                followed.push(far);
            }
            shifted(edges, end, along, shift, sizes, &mut moved)?;
        }
    }
    let changed: Vec<usize> = groups.iter().flat_map(|group| group.ends.iter().map(|end| end.edge)).collect::<BTreeSet<_>>().into_iter().collect();
    let before = conflicts(graph, scene, edges, &changed, sizes);
    // A label that meets a line or a label of a neighbour once the ends moved may stand on the other side of its own
    // line: the labels of the moved relations try both sides, the fewest of them turned first.
    let labelled: Vec<usize> = changed.iter().copied().filter(|&edge| mirrored(&moved[edge]).is_some()).take(MIRRORED_LABELS_MAX).collect();
    let mut tries: Vec<usize> = (0..1usize << labelled.len()).collect();
    tries.sort_by_key(|mask| (mask.count_ones(), *mask));
    for mask in tries {
        let mut turned = moved.clone();
        for (bit, &edge) in labelled.iter().enumerate() {
            if mask & (1 << bit) != 0 {
                turned[edge] = mirrored(&moved[edge]).expect("a label beside its line");
            }
        }
        if conflicts(graph, scene, &turned, &changed, sizes).is_subset(&before) {
            return Some((turned, followed));
        }
    }
    None
}

/// Whether the far end of the straight line of `end` shares its port with a line that
/// would stay there — any relation with an end at that point but a straight line of `moving`, whose far end moves
/// with it. A port two lines or more leave together, as the trunk of a fan, outranks the lone end being spread: the
/// straight line does not move whole and tear the trunk apart; it holds its port, and the side spreads about it.
fn far_port_shared(edges: &[EdgeGeometry], end: PortEnd, moving: &[PortEnd]) -> bool {
    let points = &edges[end.edge].points;
    let far = if end.source { points[points.len() - 1] } else { points[0] };
    let at_far = |point: &[f64; 2]| (point[0] - far[0]).abs() < EPSILON && (point[1] - far[1]).abs() < EPSILON;
    edges.iter().enumerate().any(|(other, line)| {
        let count = line.points.len();
        other != end.edge
            && count >= 2
            && [(true, 0), (false, count - 1)].into_iter().any(|(source, at)| {
                let follows = count == 2 && moving.contains(&PortEnd { edge: other, source: !source });
                at_far(&line.points[at]) && !follows
            })
    })
}

/// The most labels of the relations of one side a spread turns to the other side of their lines: the tries double
/// with each.
const MIRRORED_LABELS_MAX: usize = 4;

/// A relation with its label on the other side of the piece it stands beside, as far from it; None without a label
/// or with one across its line.
fn mirrored(edge: &EdgeGeometry) -> Option<EdgeGeometry> {
    let piece = piece_of_label(edge)?;
    let label = edge.label.as_ref()?;
    let segment = (edge.points[piece], edge.points[piece + 1]);
    let (_, level) = along_and_level(&segment);
    let box_ = &label.text_box;
    let (low, size) = if horizontal(&segment) { (box_.y, box_.height) } else { (box_.x, box_.width) };
    let high = low + size;
    let turned = if high <= level + EPSILON {
        level + (level - high)
    } else if low >= level - EPSILON {
        level - (low - level) - size
    } else {
        return None;
    };
    let mut edge = edge.clone();
    let text_box = &mut edge.label.as_mut().expect("a label").text_box;
    if horizontal(&segment) {
        text_box.y = crate::geometry::round(turned);
    } else {
        text_box.x = crate::geometry::round(turned);
    }
    Some(edge)
}

/// Spreads the ends of every side symmetric about its middle port and evenly (`group_places`): the ends stand in the
/// order their lines go (`rank`), so lines leaving one side do not cross — the order as routed is tried when that
/// order cannot stand —; a band spreads among the lines, its outline clear of the corners, the ends of other groups at
/// one port that part at its piece stand apart, and the spacing narrows to fit the side. The piece at a moved end
/// moves along the side and the next piece stretches or shrinks (`shifted`); a straight line between two nodes moves
/// whole, and only when its other end may follow (`other_end_follows`). A side moves only when nothing gets worse, as
/// a lift. The sides with more ends spread first, then in spec order: the
/// ends of a spread side and the far ends of the straight lines that moved with it keep their places, so a later
/// side spreads about them and moves no straight line of an earlier one; a straight line whose far end cannot follow
/// holds its port, and the other ends spread about it. A straight band that runs on as a band of its look through its
/// own node or its far node (`straight_through`) holds its level on every side it meets, and the other ends spread
/// about it within the side, off its corners, as far from a wide band as they need. Returns how many sides moved.
fn spread_ends(graph: &DiagramGraph, scene: &Scene, edges: &mut Vec<EdgeGeometry>, sizes: &FinishSizes, fixed: &BTreeSet<(usize, bool)>) -> usize {
    let mut sides: Vec<(usize, usize, usize)> = Vec::new();
    for node in 0..scene.boxes.len() {
        for side in 0..SIDES {
            if scene.ports.get(node).is_some_and(|sides| sides[side].is_some())
                && let Some(groups) = side_groups(graph, scene, edges, node, side, fixed, sizes)
                && !groups.is_empty()
            {
                sides.push((node, side, groups.len()));
            }
        }
    }
    sides.sort_by(|first, second| second.2.cmp(&first.2));
    let mut pins: BTreeSet<(usize, bool)> = BTreeSet::new();
    let mut moves = 0;
    for (node, side, _) in sides {
        let Some(ports) = scene.ports[node][side] else { continue };
        let Some(routed) = side_groups(graph, scene, edges, node, side, fixed, sizes) else { continue };
        // The ends of the side that touch already: the spread brings no other two together, those it does not move
        // above all — the ends of the lanes and the ports slid to their lines.
        let touching = touching_pairs(graph, scene, edges, sizes);
        let along = 1 - side_line(&scene.boxes[node], side).0;
        let rect = scene.boxes[node];
        let room = if along == 0 { (rect.x0, rect.x1) } else { (rect.y0, rect.y1) };
        let mut ordered = routed.clone();
        ordered.sort_by(|first, second| rank(first).total_cmp(&rank(second)).then_with(|| first.place.total_cmp(&second.place)));
        let orders = [ordered, routed];
        // Each order is tried as it is, then with its straight lines kept where they stand: a straight line whose far
        // end cannot follow holds its port, and the other ends spread about it.
        let tries = orders.into_iter().flat_map(|order| [(order.clone(), false), (order, true)]);
        for (order, hold_straight) in tries {
            let straight = |group: &EndGroup| hold_straight && group.ends.iter().any(|end| edges[end.edge].points.len() == 2);
            // A straight run through a node keeps its level: the side spreads about it, within the side.
            let through = |group: &EndGroup| {
                group.ends.iter().any(|&end| straight_through(graph, scene, edges, end) || level_through(graph, scene, edges, end))
            };
            let runs: Vec<bool> = order.iter().map(through).collect();
            let pinned: Vec<bool> = order
                .iter()
                .zip(&runs)
                .map(|(group, &run)| straight(group) || run || group.ends.iter().any(|end| pins.contains(&(end.edge, end.source))))
                .collect();
            if hold_straight && !pinned.iter().any(|&pin| pin) {
                continue;
            }
            // Ends at two places nearer than they need — a band's head beside another end — spread over the side as a
            // straight run through the node would have them. Ends at one place are the multiport's to part.
            let crowded = order.windows(2).any(|pair| {
                let apart = (pair[1].place - pair[0].place).abs();
                apart > EPSILON && pair[0].half + pair[1].half + sizes.lane_gap > apart + EPSILON
            });
            let room = (runs.iter().any(|&run| run) || crowded).then_some(room);
            let Some(places) = group_places(&ports, &order, &pinned, room, sizes) else { continue };
            let Some((moved, followed)) = moved_side(graph, scene, edges, along, &order, &places, &pins, fixed, sizes) else { continue };
            if !touching_pairs(graph, scene, &moved, sizes).is_subset(&touching) {
                continue;
            }
            if order.iter().zip(&places).any(|(group, place)| (place - group.place).abs() >= EPSILON) {
                *edges = moved;
                moves += 1;
            }
            pins.extend(order.iter().flat_map(|group| group.ends.iter().map(|end| (end.edge, end.source))));
            pins.extend(followed);
            break;
        }
    }
    moves
}

/// The invariant of the pass: comparing the picture before it and after it, no line runs through a node box, a label
/// or a title it did not run through, and no two lines, no line and box and no line and frame border come closer
/// than the pass keeps where they were not that close. Empty when it holds.
pub fn failures(graph: &DiagramGraph, scene: &Scene, before: &[EdgeGeometry], after: &[EdgeGeometry], sizes: &FinishSizes) -> Vec<String> {
    let all: Vec<usize> = (0..after.len()).collect();
    let old = conflicts(graph, scene, before, &all, sizes);
    conflicts(graph, scene, after, &all, sizes)
        .difference(&old)
        .map(|conflict| format!("finishing pass: a new conflict {conflict:?}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::EdgeLabelGeometry;

    const SIZES: FinishSizes = FinishSizes { port_gap: 24.0, min_run: 24.0, line_gap: 12.0, frame_gap: 12.0, lane_gap: 1.5 };

    /// A tall hub whose box ends at 200 over a span to 300, a source far left, a client right of the hub: a relation
    /// from the source under the hub and up into it on y = 296, one from the hub right and down to the client on
    /// y = 260.
    fn hub() -> (DiagramGraph, Scene, Vec<EdgeGeometry>) {
        let spec = crate::spec::tests::spec_from_json(
            r#"{"nodes":[{"id":"source","name":"Source"},{"id":"hub","name":"Hub"},{"id":"client","name":"Client"}],
               "relations":[{"id":"feed","from":"source","to":"hub","label":"feed"},{"id":"bills","from":"hub","to":"client"}]}"#,
        );
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        let source = Rect { x0: 0.0, y0: 0.0, x1: 100.0, y1: 60.0 };
        let hub = Rect { x0: 300.0, y0: 0.0, x1: 500.0, y1: 200.0 };
        let client = Rect { x0: 600.0, y0: 240.0, x1: 800.0, y1: 300.0 };
        let scene = Scene {
            boxes: vec![source, hub, client],
            spans: vec![source, Rect { y1: 300.0, ..hub }, client],
            frames: vec![],
            titles: vec![],
            ports: vec![[None; 4]; 3],
            reach: vec![],
        };
        let edge = |id: &str, points: Vec<[f64; 2]>, label: Option<Rect>| EdgeGeometry {
            lineage: Vec::new(),
            id: id.into(),
            from: String::new(),
            to: String::new(),
            variant: "default".into(),
            line: Default::default(),
            points,
            label: label.map(|rect| EdgeLabelGeometry {
                text: "feed".into(),
                technology: None,
                step_badge: false,
                text_box: crate::files::TextBoxGeometry { x: rect.x0, y: rect.y0, width: rect.x1 - rect.x0, height: rect.y1 - rect.y0, size: 9.0 },
            }),
            href: None,
            primary: false,
            signal: None,
            reply: None,
            hint: None,
            kind: None,
            lane: 0.0,
            fan: None,
        };
        let feed = edge(
            "feed",
            vec![[50.0, 60.0], [50.0, 296.0], [400.0, 296.0], [400.0, 200.0]],
            Some(Rect { x0: 150.0, y0: 280.0, x1: 190.0, y1: 292.0 }),
        );
        let bills = edge("bills", vec![[500.0, 100.0], [550.0, 100.0], [550.0, 260.0], [600.0, 260.0]], None);
        (graph, scene, vec![feed, bills])
    }

    /// A piece under a tall box rises to the level of the line leaving the same node, its label with it; the pass
    /// meets the invariant and gives the same picture again.
    #[test]
    fn a_piece_under_a_tall_node_rises_to_the_level_of_its_neighbour() {
        let (graph, scene, mut edges) = hub();
        let before = edges.clone();
        assert_eq!(finish_pass(&graph, &scene, &mut edges, &SIZES, &[]), 1);
        assert_eq!(edges[0].points, vec![[50.0, 60.0], [50.0, 260.0], [400.0, 260.0], [400.0, 200.0]]);
        assert_eq!(edges[0].label.as_ref().unwrap().text_box.y, 244.0);
        assert_eq!(edges[1].points, before[1].points);
        assert!(failures(&graph, &scene, &before, &edges, &SIZES).is_empty());
        let mut again = before.clone();
        finish_pass(&graph, &scene, &mut again, &SIZES, &[]);
        assert_eq!(serde_json::to_string(&again).unwrap(), serde_json::to_string(&edges).unwrap());
    }

    /// With no neighbour on the way the piece rises to the box plus a port's straight piece.
    #[test]
    fn a_piece_rises_to_the_box_and_a_port_piece() {
        let (graph, scene, mut edges) = hub();
        edges[1].points = vec![[500.0, 100.0], [600.0, 100.0]];
        assert_eq!(finish_pass(&graph, &scene, &mut edges, &SIZES, &[]), 1);
        assert_eq!(edges[0].points[2], [400.0, 224.0]);
    }

    /// A piece that would cross a line it did not cross stays, and so does one whose rise would run through a label.
    #[test]
    fn a_blocked_piece_stays() {
        let (graph, scene, mut edges) = hub();
        // The other relation comes down through the room, x = 200 from 210 to 280: the piece would cross it on
        // either level, and on the level of its own piece at 280 it would run along it.
        edges[1].points = vec![[500.0, 100.0], [520.0, 100.0], [520.0, 210.0], [200.0, 210.0], [200.0, 280.0], [600.0, 280.0]];
        let before = edges.clone();
        assert_eq!(finish_pass(&graph, &scene, &mut edges, &SIZES, &[]), 0);
        assert_eq!(edges[0].points, before[0].points);
        // A label of another relation on the way up.
        let (graph, scene, mut edges) = hub();
        edges[1].points = vec![[500.0, 100.0], [600.0, 100.0]];
        edges[1].label = edges[0].label.clone();
        edges[1].label.as_mut().unwrap().text_box.y = 218.0;
        let before = edges.clone();
        assert_eq!(finish_pass(&graph, &scene, &mut edges, &SIZES, &[]), 0);
        assert_eq!(edges[0].points, before[0].points);
    }

    /// Two neighbours side by side, 72 px high, and a third under the first: their right and left sides have the
    /// middle port at 36 px from the top and one 24 px to each side of it. Two relations, one way and back, run
    /// straight between the neighbours by the upper extra port and by the middle one; `third` — a relation from the
    /// third node into the second neighbour's lower extra port.
    fn neighbours(third: bool) -> (DiagramGraph, Scene, Vec<EdgeGeometry>) {
        let spec = crate::spec::tests::spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
               "relations":[{"id":"go","from":"a","to":"b","label":"go"},{"id":"back","from":"b","to":"a"},{"id":"side","from":"c","to":"b"}]}"#,
        );
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        let boxes = vec![
            Rect { x0: 0.0, y0: 0.0, x1: 100.0, y1: 72.0 },
            Rect { x0: 200.0, y0: 0.0, x1: 300.0, y1: 72.0 },
            Rect { x0: 0.0, y0: 120.0, x1: 100.0, y1: 192.0 },
        ];
        let sides = |top: f64| {
            let ports = Some(SidePorts { middle: top + 36.0, spacing: 24.0, reach: 24.0 });
            [ports, None, ports, None]
        };
        let scene = Scene { spans: boxes.clone(), ports: boxes.iter().map(|rect| sides(rect.y0)).collect(), boxes, frames: vec![], titles: vec![], reach: vec![] };
        let edge = |id: &str, points: Vec<[f64; 2]>| EdgeGeometry {
            lineage: Vec::new(),
            id: id.into(),
            from: String::new(),
            to: String::new(),
            variant: "default".into(),
            line: Default::default(),
            points,
            label: None,
            href: None,
            primary: false,
            signal: None,
            reply: None,
            hint: None,
            kind: None,
            lane: 0.0,
            fan: None,
        };
        let mut go = edge("go", vec![[100.0, 12.0], [200.0, 12.0]]);
        go.label = Some(EdgeLabelGeometry {
            text: "go".into(),
            technology: None,
            step_badge: false,
            text_box: crate::files::TextBoxGeometry { x: 140.0, y: -2.0, width: 20.0, height: 10.0, size: 9.0 },
        });
        let side = if third { vec![[100.0, 156.0], [150.0, 156.0], [150.0, 60.0], [200.0, 60.0]] } else { vec![] };
        (graph, scene, vec![go, edge("back", vec![[200.0, 36.0], [100.0, 36.0]]), edge("side", side)])
    }

    /// Two straight lines between neighbours, one by the middle port and one beside it, stand symmetric about the
    /// middle, half a spacing to each side of it; the label of the moved line moves with it; the pass meets the
    /// invariant and spreads nothing more the second time.
    #[test]
    fn two_ports_of_a_side_stand_symmetric_about_its_middle() {
        let (graph, scene, mut edges) = neighbours(false);
        let before = edges.clone();
        assert_eq!(finish_pass(&graph, &scene, &mut edges, &SIZES, &[]), 1, "both sides spread by one move");
        assert_eq!(edges[0].points, [[100.0, 24.0], [200.0, 24.0]]);
        assert_eq!(edges[1].points, [[200.0, 48.0], [100.0, 48.0]]);
        assert_eq!(edges[0].label.as_ref().unwrap().text_box.y, 10.0);
        assert!(failures(&graph, &scene, &before, &edges, &SIZES).is_empty());
        let spread = edges.clone();
        assert_eq!(finish_pass(&graph, &scene, &mut edges, &SIZES, &[]), 0);
        assert_eq!(edges[0].points, spread[0].points);
    }

    /// A straight line moves only with its other end: where the second neighbour's side has three ports in use,
    /// already spread, the two straight lines stay, though the first neighbour's side alone would spread them.
    #[test]
    fn a_straight_line_keeps_its_place_when_its_other_end_stands_spread() {
        let (graph, scene, mut edges) = neighbours(true);
        let before = edges.clone();
        finish_pass(&graph, &scene, &mut edges, &SIZES, &[]);
        assert_eq!(edges[0].points, before[0].points);
        assert_eq!(edges[1].points, before[1].points);
    }

    /// Two neighbours and a third node under the first: `go` straight between the neighbours by an upper port of
    /// both, alone on the first one's side; `out` from the second one's middle left port down to the third.
    fn lone_neighbour() -> (DiagramGraph, Scene, Vec<EdgeGeometry>) {
        let spec = crate::spec::tests::spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
               "relations":[{"id":"go","from":"a","to":"b"},{"id":"out","from":"b","to":"c"}]}"#,
        );
        let (_, scene, mut edges) = neighbours(false);
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        edges.truncate(1);
        edges[0].label = None;
        let mut out = edges[0].clone();
        out.points = vec![[200.0, 36.0], [150.0, 36.0], [150.0, 156.0], [100.0, 156.0]];
        edges.push(out);
        (graph, scene, edges)
    }

    /// A straight line alone at its other end moves with the side that spreads: the two ports of the second
    /// neighbour's left side stand half a spacing about its middle, and the line's lone port at the first neighbour
    /// follows it, as long as it stays among that side's ports.
    #[test]
    fn a_straight_line_alone_at_its_other_end_follows_the_spread() {
        let (graph, scene, mut edges) = lone_neighbour();
        let before = edges.clone();
        finish_pass(&graph, &scene, &mut edges, &SIZES, &[]);
        assert_eq!(edges[0].points, [[100.0, 24.0], [200.0, 24.0]]);
        assert_eq!(edges[1].points[..2], [[200.0, 48.0], [150.0, 48.0]]);
        assert!(failures(&graph, &scene, &before, &edges, &SIZES).is_empty());
    }

    /// A line whose last piece is a jog to reach the port: the port slides along the side to the level of the line,
    /// which enters straight; the spreading of the side leaves the slid port where it is.
    #[test]
    fn a_port_slides_to_the_level_of_its_line() {
        let (graph, scene, mut edges) = lone_neighbour();
        edges.truncate(1);
        edges.push(EdgeGeometry { points: vec![], ..edges[0].clone() });
        edges[0].points = vec![[100.0, 36.0], [150.0, 36.0], [150.0, 60.0], [200.0, 60.0]];
        let before = edges.clone();
        finish_pass(&graph, &scene, &mut edges, &SIZES, &[]);
        assert_eq!(edges[0].points, [[100.0, 36.0], [200.0, 36.0]]);
        assert!(failures(&graph, &scene, &before, &edges, &SIZES).is_empty());
    }

    /// Without a tall node nothing moves.
    #[test]
    fn a_diagram_without_tall_nodes_is_unchanged() {
        let (graph, mut scene, mut edges) = hub();
        scene.spans = scene.boxes.clone();
        let before = serde_json::to_string(&edges).unwrap();
        assert_eq!(finish_pass(&graph, &scene, &mut edges, &SIZES, &[]), 0);
        assert_eq!(serde_json::to_string(&edges).unwrap(), before);
    }

    /// Two neighbours side by side and a third node under the second, 72 px high each, ports as in `neighbours`:
    /// `go` straight from the first to the second by the middle, `down` from the first's upper port right, then down
    /// to the third — across `go`.
    fn crossing_ends() -> (DiagramGraph, Scene, Vec<EdgeGeometry>) {
        let spec = crate::spec::tests::spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
               "relations":[{"id":"go","from":"a","to":"b"},{"id":"down","from":"a","to":"c"}]}"#,
        );
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        let (_, mut scene, mut edges) = neighbours(false);
        scene.boxes[2] = Rect { x0: 200.0, y0: 120.0, x1: 300.0, y1: 192.0 };
        scene.spans[2] = scene.boxes[2];
        scene.ports[2] = [Some(SidePorts { middle: 156.0, spacing: 24.0, reach: 24.0 }), None, Some(SidePorts { middle: 156.0, spacing: 24.0, reach: 24.0 }), None];
        edges.truncate(2);
        edges[0].label = None;
        edges[0].points = vec![[100.0, 36.0], [200.0, 36.0]];
        edges[1].points = vec![[100.0, 12.0], [150.0, 12.0], [150.0, 156.0], [200.0, 156.0]];
        (graph, scene, edges)
    }

    /// A line that turns down after its port stands below a straight one: the two ends of the side swap, the
    /// crossing goes, and they stand symmetric about the middle; the straight line moves whole.
    #[test]
    fn ends_of_a_side_stand_in_the_order_their_lines_go() {
        let (graph, scene, mut edges) = crossing_ends();
        let before = edges.clone();
        assert_eq!(finish_pass(&graph, &scene, &mut edges, &SIZES, &[]), 1);
        assert_eq!(edges[0].points, [[100.0, 24.0], [200.0, 24.0]]);
        assert_eq!(edges[1].points, [[100.0, 48.0], [150.0, 48.0], [150.0, 156.0], [200.0, 156.0]]);
        assert!(failures(&graph, &scene, &before, &edges, &SIZES).is_empty());
    }

    /// A band that turns up and a line share the upper port of a side, a second line enters by the middle: the band
    /// and the first line part at the port's piece, so the three take places of their own, evenly about the middle,
    /// the band's outline within the farthest port; the spacing narrows to fit it.
    #[test]
    fn a_band_spreads_among_the_lines_of_a_side_clear_of_the_corner() {
        let spec = crate::spec::tests::spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
               "relations":[{"id":"checks","from":"a","to":"b"},{"id":"verdict","from":"b","to":"a"},{"id":"parcel","from":"a","to":"c"}]}"#,
        );
        let mut graph = DiagramGraph::from_spec(&spec).unwrap();
        let band = crate::looks::BandRails { reach: 1, head: 2, half: 0.625, head_half: 1.0, width: 1.0 };
        graph.band_rails = vec![None, None, Some(band)];
        let (_, mut scene, mut edges) = neighbours(false);
        scene.boxes[2] = Rect { x0: 200.0, y0: -200.0, x1: 300.0, y1: -128.0 };
        scene.spans[2] = scene.boxes[2];
        let far = Some(SidePorts { middle: -164.0, spacing: 24.0, reach: 24.0 });
        scene.ports[2] = [far, None, far, None];
        scene.reach = vec![[0.75, 3.5], [0.75, 3.5], [7.5, 12.0]];
        edges[0].label = None;
        edges[0].points = vec![[100.0, 12.0], [200.0, 12.0]];
        edges[1].points = vec![[200.0, 36.0], [100.0, 36.0]];
        edges[2].points = vec![[100.0, 12.0], [124.0, 12.0], [124.0, -164.0], [200.0, -164.0]];
        let before = edges.clone();
        finish_pass(&graph, &scene, &mut edges, &SIZES, &[]);
        assert_eq!(edges[2].points[..2], [[100.0, 18.75], [124.0, 18.75]], "the band: its outline 6.75 past a line's stroke");
        assert_eq!(edges[0].points, [[100.0, 36.0], [200.0, 36.0]]);
        assert_eq!(edges[1].points, [[200.0, 53.25], [100.0, 53.25]]);
        assert!(failures(&graph, &scene, &before, &edges, &SIZES).is_empty());
    }

    /// A band of `go` and `on`, both of one look.
    const RUN_BAND: crate::looks::BandRails = crate::looks::BandRails { reach: 1, head: 2, half: 0.625, head_half: 1.0, width: 1.0 };

    /// A straight band that runs on as a band of its look straight through its far node keeps its level, the other end
    /// of its side a spacing beside it; without the run on, and where the two are lines rather than bands, the two
    /// ends stand symmetric about the middle.
    #[test]
    fn a_straight_run_through_the_far_node_keeps_its_level() {
        let spec = crate::spec::tests::spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"}],
               "relations":[{"id":"go","from":"a","to":"b"},{"id":"down","from":"a","to":"c"},{"id":"on","from":"b","to":"d"}]}"#,
        );
        let mut graph = DiagramGraph::from_spec(&spec).unwrap();
        graph.band_rails = vec![Some(RUN_BAND), None, Some(RUN_BAND)];
        let (_, mut scene, mut edges) = neighbours(false);
        let ports = |middle: f64| Some(SidePorts { middle, spacing: 24.0, reach: 24.0 });
        scene.boxes = vec![
            Rect { x0: 0.0, y0: 0.0, x1: 100.0, y1: 72.0 },
            Rect { x0: 200.0, y0: 0.0, x1: 300.0, y1: 72.0 },
            Rect { x0: 200.0, y0: 120.0, x1: 300.0, y1: 192.0 },
            Rect { x0: 400.0, y0: 0.0, x1: 500.0, y1: 72.0 },
        ];
        scene.spans = scene.boxes.clone();
        scene.ports = vec![[ports(36.0), None, ports(36.0), None]; 3];
        scene.ports[2] = [ports(156.0), None, ports(156.0), None];
        scene.ports.push([ports(36.0), None, ports(36.0), None]);
        edges[0].label = None;
        edges[0].points = vec![[100.0, 36.0], [200.0, 36.0]];
        edges[1].points = vec![[100.0, 60.0], [150.0, 60.0], [150.0, 156.0], [200.0, 156.0]];
        edges[2].points = vec![[300.0, 36.0], [400.0, 36.0]];
        let before = edges.clone();
        finish_pass(&graph, &scene, &mut edges, &SIZES, &[]);
        assert_eq!(edges[0].points, before[0].points, "the run through B keeps its level");
        assert_eq!(edges[1].points[0], [100.0, 60.0], "the other end a spacing beside it");
        assert!(failures(&graph, &scene, &before, &edges, &SIZES).is_empty());
        // Without the run on through B the two ends stand symmetric.
        let mut alone = before.clone();
        alone[2].points = vec![];
        finish_pass(&graph, &scene, &mut alone, &SIZES, &[]);
        assert_eq!(alone[0].points, [[100.0, 24.0], [200.0, 24.0]]);
        assert_eq!(alone[1].points[0], [100.0, 48.0]);
        // Two lines of one look going on through B at one level are no run: the ends stand symmetric.
        graph.band_rails = vec![];
        let mut lines = before.clone();
        finish_pass(&graph, &scene, &mut lines, &SIZES, &[]);
        assert_eq!(lines[0].points, [[100.0, 24.0], [200.0, 24.0]]);
        assert_eq!(lines[1].points[0], [100.0, 48.0]);
    }

    /// A band `wheat` enters the left side of B by its middle and goes on as the band `flour` out of its right side at
    /// the same level; a line `orders` from C under B shares wheat's port and turns down. Wheat holds its level on
    /// B's side, though that side spreads first, and orders stands below it as far as the two heads need — past the
    /// farthest port, a line gap off the corner.
    #[test]
    fn a_straight_run_through_its_own_node_keeps_its_level() {
        let spec = crate::spec::tests::spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"}],
               "relations":[{"id":"wheat","from":"a","to":"b"},{"id":"orders","from":"c","to":"b"},{"id":"flour","from":"b","to":"d"}]}"#,
        );
        let mut graph = DiagramGraph::from_spec(&spec).unwrap();
        graph.band_rails = vec![Some(RUN_BAND), None, Some(RUN_BAND)];
        let (_, mut scene, mut edges) = neighbours(false);
        let ports = |middle: f64| Some(SidePorts { middle, spacing: 24.0, reach: 24.0 });
        scene.boxes = vec![
            Rect { x0: 0.0, y0: 0.0, x1: 100.0, y1: 96.0 },
            Rect { x0: 200.0, y0: 0.0, x1: 300.0, y1: 96.0 },
            Rect { x0: 0.0, y0: 160.0, x1: 100.0, y1: 232.0 },
            Rect { x0: 400.0, y0: 0.0, x1: 500.0, y1: 96.0 },
        ];
        scene.spans = scene.boxes.clone();
        scene.ports = vec![[ports(48.0), None, ports(48.0), None], [ports(48.0), None, ports(48.0), None], [ports(196.0), None, ports(196.0), None]];
        scene.ports.push([ports(48.0), None, ports(48.0), None]);
        // The heads at B: wheat's wide, orders' a line's.
        scene.reach = vec![[7.5, 19.7], [0.75, 5.25], [7.5, 19.7]];
        edges[0].label = None;
        edges[0].points = vec![[100.0, 48.0], [200.0, 48.0]];
        edges[1].points = vec![[100.0, 196.0], [150.0, 196.0], [150.0, 48.0], [200.0, 48.0]];
        edges[2].points = vec![[300.0, 48.0], [400.0, 48.0]];
        let before = edges.clone();
        finish_pass(&graph, &scene, &mut edges, &SIZES, &[]);
        assert_eq!(edges[0].points, before[0].points, "the run keeps its level");
        assert_eq!(edges[2].points, before[2].points);
        assert_eq!(edges[1].points[3], [200.0, 74.45], "orders the two heads and the lane gap below");
        assert!(failures(&graph, &scene, &before, &edges, &SIZES).is_empty());
        // Without the run on through B the two heads need more than the spacing of the ports: the pass leaves the
        // side as routed, and the lanes of the shared port part the two about it later.
        let mut alone = before.clone();
        alone[2].points = vec![];
        finish_pass(&graph, &scene, &mut alone, &SIZES, &[]);
        assert_eq!(alone[0].points, before[0].points);
        assert_eq!(alone[1].points, before[1].points);
    }

    /// A fan of two lines and a band leave one port of A: the first line of the fan goes straight on, the second
    /// turns up beside the band. Read by its first line the fan would part from the band at the port's piece, leaving
    /// the second line on the band's rail; read by every line, the second runs on with the band, so the port holds
    /// them all and the lanes of the multiport part them.
    #[test]
    fn a_fan_line_that_runs_on_with_a_band_keeps_the_band_port() {
        let spec = crate::spec::tests::spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"}],
               "relations":[{"id":"on","from":"a","to":"b","fan":"f"},{"id":"up","from":"a","to":"c","fan":"f"},{"id":"band","from":"a","to":"d"}],
               "fans":[{"id":"f"}]}"#,
        );
        let mut graph = DiagramGraph::from_spec(&spec).unwrap();
        assert_eq!(graph.edges[0].group, graph.edges[1].group, "a fan is one group");
        graph.band_rails = vec![None, None, Some(crate::looks::BandRails { reach: 1, head: 2, half: 0.625, head_half: 1.0, width: 1.0 })];
        let a = Rect { x0: 0.0, y0: 0.0, x1: 100.0, y1: 72.0 };
        let far = |y: f64| Rect { x0: 300.0, y0: y, x1: 400.0, y1: y + 72.0 };
        let boxes = vec![a, far(0.0), far(-200.0), far(-400.0)];
        let ports = Some(SidePorts { middle: 36.0, spacing: 24.0, reach: 24.0 });
        let scene = Scene { spans: boxes.clone(), ports: vec![[ports, None, ports, None], [None; 4], [None; 4], [None; 4]], boxes, frames: vec![], titles: vec![], reach: vec![[0.75, 3.5], [0.75, 3.5], [7.5, 12.0]] };
        let (_, _, template) = neighbours(false);
        let line = |id: &str, points: Vec<[f64; 2]>| EdgeGeometry { id: id.into(), points, label: None, ..template[1].clone() };
        let edges = vec![
            line("on", vec![[100.0, 36.0], [300.0, 36.0]]),
            line("up", vec![[100.0, 36.0], [124.0, 36.0], [124.0, -164.0], [300.0, -164.0]]),
            line("band", vec![[100.0, 36.0], [124.0, 36.0], [124.0, -364.0], [300.0, -364.0]]),
        ];
        let whole = side_groups(&graph, &scene, &edges, 0, 0, &BTreeSet::new(), &SIZES).unwrap();
        assert_eq!(whole.len(), 1, "one place for the fan and the band");
    }

    /// A wide label beside the short first piece of a line, its centre nearer the next piece: by its box it stands
    /// on the first piece.
    #[test]
    fn a_label_belongs_to_the_piece_nearest_its_box() {
        let (_, _, template) = neighbours(false);
        let mut edge = EdgeGeometry { points: vec![[100.0, 0.0], [100.0, 60.0], [300.0, 60.0]], ..template[0].clone() };
        edge.label = Some(EdgeLabelGeometry {
            text: "wide".into(),
            technology: None,
            step_badge: false,
            text_box: crate::files::TextBoxGeometry { x: 110.0, y: 20.0, width: 150.0, height: 14.0, size: 9.0 },
        });
        assert_eq!(piece_of_label(&edge), Some(0));
    }

    /// Two lines leave one port of A as a fan — `go` straight into B's left side by its middle, `fork` down to C —, and
    /// `feed` from D under B enters B's left side by its upper port. Spreading B's left side would move `go` whole and
    /// tear it off the fan's trunk at A; the trunk outranks the lone end: `go` holds its port, `feed`
    /// spreads about it, and the two lines of A still leave one port.
    #[test]
    fn a_fan_root_holds_its_port_when_a_side_at_a_far_end_spreads() {
        let spec = crate::spec::tests::spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"}],
               "relations":[{"id":"go","from":"a","to":"b"},{"id":"fork","from":"a","to":"c"},{"id":"feed","from":"d","to":"b"}]}"#,
        );
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        let (_, mut scene, mut edges) = neighbours(false);
        let d = Rect { x0: 200.0, y0: 120.0, x1: 300.0, y1: 192.0 };
        scene.boxes.push(d);
        scene.spans.push(d);
        scene.ports.push(scene.ports[2]);
        edges.truncate(3);
        edges[0].label = None;
        edges[0].points = vec![[100.0, 36.0], [200.0, 36.0]];
        edges[1].points = vec![[100.0, 36.0], [130.0, 36.0], [130.0, 156.0], [100.0, 156.0]];
        edges[2].points = vec![[200.0, 156.0], [170.0, 156.0], [170.0, 12.0], [200.0, 12.0]];
        let before = edges.clone();
        finish_pass(&graph, &scene, &mut edges, &SIZES, &[]);
        assert_eq!(edges[0].points, before[0].points);
        assert_eq!(edges[1].points, before[1].points);
        assert_eq!(edges[2].points[2..], [[170.0, 60.0], [200.0, 60.0]]);
        assert!(failures(&graph, &scene, &before, &edges, &SIZES).is_empty());
    }
}
