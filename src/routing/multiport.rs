//! The multiport, and what lies on a band once the lines have their lanes. The routing lets relations of several line
//! groups leave one port, or enter one, by a shared piece — a fan whose relations differ in colour, width, line or the
//! head at the shared end, or relations of other looks that meet at one port. Drawn as they were routed, such lines
//! would lie on one another. Here, after the routes and the finishing pass, each takes a lane of its own across the
//! pieces it shares with the others, a clear gap of `multiport_gap` from the next — measured between the strokes, so
//! the middles of two lanes stand apart by half the width of each and the gap: the lines leave the port side by
//! side, run parallel along the pieces they share — the trunk of the bundle and its branches — and fork where they
//! forked before, and none touches another.
//!
//! The lanes keep the order the lines fork in, so that no two of them cross: walking from the port, a line that
//! turns left off the bundle takes a lane on its left, one that turns right a lane on its right, and of two lines
//! that turn to one side the one that turns first is the outer one. Lines that may share a line — compatible looks —
//! next to each other in that order share a lane. A piece a line does not share keeps its place; the corner where it
//! leaves the bundle moves across the bundle by the line's lane alone.
//!
//! A band is wider than a line: lanes beside a band stand as far from its middle as its outline reaches, and
//! `multiport_gap` beyond, with `band_lane_gap` more — a line beside a band stands off its outline and its shadow.
//!
//! A port with a band (`SideRoom`) keeps its lanes on the straight part of its
//! node's side: every stroke with its outline — at the target its head — between the rounded corners. Lanes that do
//! not fit there as centred on the routed line move along the side together, away from the corner, or stand centred on
//! the straight part when it is shorter than they are; a lone band end, or ends of one look on one line, move so as
//! well. And a line whose last piece lies on the bundle of one port — its lane would carry it to its far end —
//! keeps its routed place when that far end shares its port with another line: the lanes stand about it, so it does
//! not leave the lines it shares that port with.
//!
//! And (`HeadRoom`) a line on the inner lane of a band's turn into their port,
//! whose first piece the lane beside the band's head leaves shorter than its own head, keeps that lane on the first
//! piece alone: past it the lines on that side of the band stand as far from it as their bodies need, so the corner
//! comes nearer the band, the first piece holds the head, and the order of the lanes stays.
//!
//! With every band in its place, no line of another relation may run along a band inside its outline and no label may
//! lie on it: a label of the band itself, or of a band of its group, stands inside its body only on a straight piece,
//! off its turns and its head. A line that crosses a band is a crossing the score counts, not an overlap. Bands of one
//! group share their trunk by design, and bands of one look that meet at a port run on there as one band.
//! `band_overlaps` names every such overlap; the draw prints them as notes — a fault of the engine, not of the spec.

use crate::picture::{EdgeGeometry, NodeGeometry};
use crate::pixels::{Area, EPSILON, grown, meets, round};
use crate::looks::{BandShape, LineKey};
use std::collections::{BTreeMap, BTreeSet};

/// Hundredths of a pixel: a point as a key of whole numbers.
const KEY_SCALE: f64 = 100.0;

/// How far a port point may stand off the line of its side and still be on it, pixels.
const SIDE_TOLERANCE: f64 = 0.5;

/// Overlaps no deeper than this, pixels, are rounding.
const TOLERANCE: f64 = 0.5;

/// A straight piece of a line walked from its port: its direction, a unit step along one axis, and its length.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Run {
    pub direction: (i8, i8),
    pub length: f64,
}

/// The clear gap between the strokes of two neighbouring lanes, pixels: `lines` — `render.multiport_gap` — between
/// any two, and `band` — `render.band_lane_gap` — more where one of the two lanes holds a band; `bands` — which
/// relations are bands, by relation.
#[derive(Debug, Clone, Copy)]
pub struct LaneGap<'a> {
    pub lines: f64,
    pub band: f64,
    pub bands: &'a [bool],
    /// `render.lanes_keep_off`: the lanes of a port never lean toward a line of another port nearer than both bodies
    /// and the gap (`keep_off_neighbours`); false — the pictures before.
    pub keep_off: bool,
    /// The clear gap a lane keeps from a line that shares no node with its own, pixels: the label clearance, as two
    /// lines laid along each other stand; 0 — the gap of lanes alone.
    pub apart: f64,
}

impl LaneGap<'_> {
    /// The gap of lines alone, no band among them.
    #[cfg(test)]
    pub fn lines(lines: f64) -> LaneGap<'static> {
        LaneGap { lines, band: 0.0, bands: &[], keep_off: true, apart: 0.0 }
    }

    /// Whether a relation is a band.
    pub(crate) fn is_band(&self, edge: usize) -> bool {
        self.bands.get(edge).copied().unwrap_or(false)
    }

    /// The clear gap between two neighbouring lanes, by whether each holds a band.
    pub fn between(&self, first: bool, second: bool) -> f64 {
        if first || second { self.lines + self.band } else { self.lines }
    }

    /// The clear gap between the lanes of two relations.
    pub fn between_relations(&self, first: usize, second: usize) -> f64 {
        self.between(self.is_band(first), self.is_band(second))
    }
}

/// The face of a node, pixels: its box and how far its rounded corners reach along each side.
#[derive(Debug, Clone, Copy)]
pub struct Face {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub corner: f64,
}

/// What the lanes of a port with a band keep within: the faces of the nodes and which relations are bands, by
/// relation.
pub struct SideRoom<'a> {
    pub faces: &'a [Face],
    pub bands: &'a [bool],
    /// What keeps a line's head whole on the inner lane of a band's turn.
    pub heads: HeadRoom<'a>,
}

/// By relation: the room its heads take along its line at its start and at its end,
/// and how far its body reaches from its middle — half its stroke, a band's outline —, pixels.
pub struct HeadRoom<'a> {
    pub heads: &'a [[f64; 2]],
    pub bodies: &'a [f64],
}

impl HeadRoom<'_> {
    /// The lanes past the first piece at a port with a band: the place of every end there. A line entering the port
    /// on the inner lane of a band's turn — its lane carries the corner of its first piece toward the port — keeps of
    /// that piece the band's piece less its lane, which may be shorter than its head. Then the ends on that side of
    /// the band stand, past their first piece, as far from the band as their bodies need: the bodies of the lanes and
    /// the gap, not the heads, which lie on the first piece alone. Elsewhere the lanes are `places`, and on that side
    /// too when an end there is `held` at a shared far port: its lane carries its far end, which must not move.
    fn beyond(&self, ends: &[End], lanes: &[usize], places: &[f64], shared: &[f64], held: &[bool], gap: &LaneGap, bands: &[bool]) -> Vec<f64> {
        let mut beyond = places.to_vec();
        let is_band = |index: usize| bands.get(ends[index].edge).copied().unwrap_or(false);
        let Some(band) = (0..ends.len()).find(|&index| is_band(index)) else { return beyond };
        // The side of the band — 1 right, −1 left of it walking from the port — whose lines lose their heads.
        let tight = (0..ends.len()).filter(|&index| !is_band(index) && !ends[index].leaves).find_map(|index| {
            let runs = &ends[index].runs;
            let (Some(first), Some(second)) = (runs.first(), runs.get(1)) else { return None };
            if shared[index] <= first.length + EPSILON {
                return None;
            }
            let unit = right_of(second.direction);
            let along = unit[0] * first.direction.0 as f64 + unit[1] * first.direction.1 as f64;
            let head = self.heads.get(ends[index].edge).map_or(0.0, |heads| heads[1]);
            (first.length + along * places[index] < head - EPSILON).then(|| (places[index] - places[band]).signum())
        });
        let Some(side) = tight.filter(|&side| side != 0.0) else { return beyond };
        let on_side = |index: usize| (places[index] - places[band]) * side > 0.0;
        if (0..ends.len()).any(|index| on_side(index) && held[index]) {
            return beyond;
        }
        let body = |index: usize| self.bodies.get(ends[index].edge).copied().unwrap_or(crate::looks::RELATION_WIDTH / 2.0);
        let count = lanes.iter().max().map_or(0, |&last| last + 1);
        let mut lane_body = vec![0.0f64; count];
        let mut lane_band = vec![false; count];
        for index in 0..ends.len() {
            lane_body[lanes[index]] = lane_body[lanes[index]].max(body(index));
            lane_band[lanes[index]] |= is_band(index);
        }
        let mut place = vec![0.0; count];
        for lane in 1..count {
            place[lane] = place[lane - 1] + lane_body[lane - 1] + lane_body[lane] + gap.between(lane_band[lane - 1], lane_band[lane]);
        }
        let offset = places[band] - place[lanes[band]];
        for index in 0..ends.len() {
            if on_side(index) {
                beyond[index] = place[lanes[index]] + offset;
            }
        }
        beyond
    }
}

impl SideRoom<'_> {
    /// The straight part of the side a line leaves `point` from in `direction` — away from the node —, as the
    /// coordinate along the side (0 along x, 1 along y) and its two ends; none when the point lies on no side.
    fn straight_part(&self, point: [f64; 2], direction: (i8, i8)) -> Option<(usize, f64, f64)> {
        self.faces.iter().find_map(|face| {
            let (across, along, line, start, end) = match direction {
                (-1, 0) => (0, 1, face.x0, face.y0, face.y1),
                (1, 0) => (0, 1, face.x1, face.y0, face.y1),
                (0, -1) => (1, 0, face.y0, face.x0, face.x1),
                (0, 1) => (1, 0, face.y1, face.x0, face.x1),
                _ => return None,
            };
            let on_side = (point[across] - line).abs() <= SIDE_TOLERANCE && start - EPSILON <= point[along] && point[along] <= end + EPSILON;
            on_side.then_some((along, start + face.corner, end - face.corner))
        })
    }

    /// How far the lanes of a port at `point`, leaving it in `direction`, move across that direction — positive to
    /// its right, as a lane's place — to keep every stroke on the straight part of the side: `places` and `reaches`,
    /// the place of each lane and how far its stroke reaches from its middle. Zero when they fit there, or when the
    /// port lies on no side.
    fn shift(&self, point: [f64; 2], direction: (i8, i8), places: &[f64], reaches: &[f64]) -> f64 {
        let Some((along, low, high)) = self.straight_part(point, direction) else { return 0.0 };
        // The right of the direction along the side: one way or the other.
        let unit = right_of(direction)[along];
        let first = places.iter().zip(reaches).map(|(place, reach)| point[along] + unit * place - reach).fold(f64::INFINITY, f64::min);
        let last = places.iter().zip(reaches).map(|(place, reach)| point[along] + unit * place + reach).fold(f64::NEG_INFINITY, f64::max);
        let moved = if last - first > high - low {
            (low + high) / 2.0 - (first + last) / 2.0
        } else if last > high + EPSILON {
            high - last
        } else if first < low - EPSILON {
            low - first
        } else {
            0.0
        };
        moved * unit
    }
}

/// One end of a line at a port: the line, whether it leaves the port (its source end) and its runs from the port.
pub(crate) struct End {
    pub edge: usize,
    pub leaves: bool,
    pub runs: Vec<Run>,
}

/// The lanes of the ends at one port (`port_lanes`), each by the index of its end: its lane, the place of that lane
/// across the port — positive to the right walking from the port, pixels —, how far it runs with the bundle from the
/// port, whether it is held at a shared far port, how far its stroke reaches from its middle at this end; whether the
/// ends differ in look, and whether one is a band.
pub(crate) struct PortLanes {
    pub lanes: Vec<usize>,
    pub places: Vec<f64>,
    pub shared: Vec<f64>,
    pub held: Vec<bool>,
    pub reaches: Vec<f64>,
    pub lanes_apart: bool,
    pub banded: bool,
}

/// The lanes of the ends at one port, as the module lays them: in the order the lines fork in, a lane shared by
/// neighbours of one look, the places as far apart as the strokes and the gap, about their middle — or about the
/// lane of the ends held at a shared far port, or else of `chain`, an end whose band is level with the next band of
/// its chain. None when the port needs no lanes: its ends share one look and one way and none is a band. `bands` — which
/// relations are bands; `far_shared` — by end, whether its far end stands at a port with another line; `keys`,
/// `gap` and `reach` as `spread_bands` takes them.
pub(crate) fn port_lanes(
    ends: &[End],
    keys: &[Option<LineKey>],
    gap: &LaneGap,
    bands: &[bool],
    reach: &[[f64; 2]],
    far_shared: impl Fn(usize) -> bool,
    chain: Option<usize>,
    mates_fork: bool,
) -> Option<PortLanes> {
    ends.first()?;
    let plain = None;
    let look = |end: &End| keys.get(end.edge).unwrap_or(&plain);
    // An end that enters and one that leaves never share a lane: their heads at the port differ.
    let same_look = |a: &End, b: &End| a.leaves == b.leaves && LineKey::compatible(look(a), look(b), a.leaves);
    let lanes_apart = ends.len() >= 2 && !ends.iter().all(|end| same_look(end, &ends[0]));
    // A port with a band keeps its lanes on the straight part of its side, a lone end too.
    let banded = ends.iter().any(|end| bands.get(end.edge).copied().unwrap_or(false));
    if !lanes_apart && !banded {
        return None;
    }
    // Left to right walking from the port, by the side each line parts to where it leaves another.
    let mut order: Vec<usize> = (0..ends.len()).collect();
    order.sort_by(|&a, &b| {
        let (_, along, first, second) = fork(&ends[a].runs, &ends[b].runs);
        turn(along, first).cmp(&turn(along, second)).then_with(|| ends[a].edge.cmp(&ends[b].edge))
    });
    let mut lanes = vec![0usize; ends.len()];
    for pair in order.windows(2) {
        lanes[pair[1]] = lanes[pair[0]] + usize::from(!same_look(&ends[pair[0]], &ends[pair[1]]));
    }
    // A lane stands from the next as far as the half strokes of both and the gap between them.
    let reach_of = |index: usize| {
        reach.get(ends[index].edge).map_or(crate::looks::RELATION_WIDTH / 2.0, |reach| reach[usize::from(!ends[index].leaves)])
    };
    // A lane beside a band, `band_lane_gap` more.
    let mut lane_reach = vec![0.0f64; lanes[*order.last().expect("an end")] + 1];
    let mut lane_band = vec![false; lane_reach.len()];
    for &index in &order {
        lane_reach[lanes[index]] = lane_reach[lanes[index]].max(reach_of(index));
        lane_band[lanes[index]] |= gap.is_band(ends[index].edge);
    }
    let mut place = vec![0.0; lane_reach.len()];
    for lane in 1..lane_reach.len() {
        place[lane] = place[lane - 1] + lane_reach[lane - 1] + lane_reach[lane] + gap.between(lane_band[lane - 1], lane_band[lane]);
    }
    // How far each end runs with the bundle from the port: as far as it shares its way with an end of another lane, at
    // a port of several lanes — a mate of its own lane runs on the same line, and their fork beyond is the lane's, not
    // the bundle's: the lane would else carry a riser off a fork its own mates make at one point —; at a port of one
    // lane, with any other end.
    let several = mates_fork && lane_reach.len() > 1;
    let shared: Vec<f64> = (0..ends.len())
        .map(|index| {
            (0..ends.len())
                .filter(|&other| other != index && (!several || lanes[other] != lanes[index]))
                .map(|other| fork(&ends[index].runs, &ends[other].runs).0)
                .fold(0.0, f64::max)
        })
        .collect();
    // An end whose last run lies on the bundle — its lane moves the line's far end — and
    // whose far end shares its port with another line is held there: its lane would carry the line off that
    // port, away from the lines it shares the port with. The lanes stand about the lane of such ends, when they
    // hold one lane.
    let held: Vec<bool> = (0..ends.len()).map(|index| to_far_end(&ends[index].runs, shared[index]) && far_shared(index)).collect();
    let mut held_lanes = (0..ends.len()).filter(|&index| held[index]).map(|index| lanes[index]);
    // A band level with the next band of its chain sets the centre when no line is held at a shared far port: that
    // hold keeps the line on its port, the chain's level is a matter of looks. The move onto the straight part of
    // the side may still shift it.
    let centre = match (held_lanes.next(), chain) {
        (Some(lane), _) if held_lanes.all(|other| other == lane) => place[lane],
        (None, Some(index)) => place[lanes[index]],
        _ => place[place.len() - 1] / 2.0,
    };
    let places: Vec<f64> = lanes.iter().map(|&lane| place[lane] - centre).collect();
    let reaches: Vec<f64> = (0..ends.len()).map(reach_of).collect();
    Some(PortLanes { lanes, places, shared, held, reaches, lanes_apart, banded })
}

/// A straight piece of a band in pixels: its ends, horizontal or not, and how far from each end its body runs
/// straight before it turns — zero at an end that does not turn.
struct Piece {
    a: [f64; 2],
    b: [f64; 2],
    horizontal: bool,
    turns: [f64; 2],
}

impl Piece {
    fn line(&self) -> f64 {
        if self.horizontal { self.a[1] } else { self.a[0] }
    }

    fn span(&self) -> (f64, f64) {
        let (a, b) = if self.horizontal { (self.a[0], self.b[0]) } else { (self.a[1], self.b[1]) };
        (a.min(b), a.max(b))
    }

    /// The box of the piece reaching `half` across its line, pixels: [x0, y0, x1, y1].
    fn area(&self, half: f64) -> [f64; 4] {
        let (low, high) = self.span();
        let line = self.line();
        if self.horizontal { [low, line - half, high, line + half] } else { [line - half, low, line + half, high] }
    }
}

/// No node faces and no band: the room of a test of lanes alone.
#[cfg(test)]
pub const NO_ROOM: SideRoom<'static> = SideRoom { faces: &[], bands: &[], heads: HeadRoom { heads: &[], bodies: &[] } };

/// Lays the lines of every multiport side by side, a clear gap of `gap` pixels between their strokes, as the module
/// says; `keys` — the look of every relation, in the order of the lines. Every line is as wide as a relation drawn
/// without a type. Returns how many lines took a lane off their routed place.
#[cfg(test)]
pub fn spread(edges: &mut [EdgeGeometry], keys: &[Option<LineKey>], gap: f64) -> usize {
    spread_bands(edges, keys, LaneGap::lines(gap), &[], &NO_ROOM, &[], &[])
}

/// `spread` with lines of their own widths and bands among them: `gap` — the clear gap between two lanes, more beside
/// a band; `reach` — from the middle of every relation to the
/// outer side of its stroke at its source and at its target, pixels: half its width for a line; for a band its
/// outline, and at its target its head. A relation past the end of `reach` is as wide as a relation without a type.
/// `room` — the lanes of a port with a band keep to the straight part of its side.
/// `chain_held` — by relation, at its source and at its target: a band level with the next band of its chain; the
/// lanes of its port stand about it rather than about their middle, unless a line held at a shared far port sets the
/// centre, and the move onto the straight part of the side still applies.
/// A label beside a run that lies on a bundle only in part stands off the bundle's outer stroke only where it stands by
/// that part; by the rest of the run it moves with its own line.
/// `laid` — by relation, at its source and at its target: the place of its lane as the routing laid it
/// (`routing.lane_room`). A port whose every end has one takes those places as they are, with no move along the side,
/// and the labels of its lines keep the places the routing gave them beside the lanes.
/// A port whose move onto the straight part would bring one of its ends to touch another end of the side
/// (`finish::touching_ends`) is not moved: its ends stay where the routing put them, by the corner.
pub fn spread_bands(
    edges: &mut [EdgeGeometry],
    keys: &[Option<LineKey>],
    gap: LaneGap,
    reach: &[[f64; 2]],
    room: &SideRoom,
    chain_held: &[[bool; 2]],
    laid: &[[Option<f64>; 2]],
) -> usize {
    if gap.lines <= 0.0 {
        return 0;
    }
    let routed = edges.to_vec();
    let boxes: Vec<crate::pixels::Rect> = room.faces.iter().map(|face| crate::pixels::Rect { x0: face.x0, y0: face.y0, x1: face.x1, y1: face.y1 }).collect();
    let mut stay: BTreeSet<(i64, i64, bool)> = BTreeSet::new();
    loop {
        let (moved, onto) = spread_once(edges, keys, gap, reach, room, chain_held, laid, &stay);
        let touching = crate::picture::touching_ends(edges, &boxes, reach, keys, gap.lines);
        let at = |ends: &[(usize, bool)], touch: &crate::picture::TouchingEnds| (0..2).any(|side| ends.contains(&(touch.edges[side], touch.sources[side])));
        let kept: Vec<(i64, i64, bool)> = onto.into_iter().filter(|(_, ends)| touching.iter().any(|touch| at(ends, touch))).map(|(key, _)| key).collect();
        if kept.is_empty() {
            return moved;
        }
        stay.extend(kept);
        edges.clone_from_slice(&routed);
    }
}

/// One spread of `spread_bands`, the ports of `stay` left off the straight part; with the ports it moved onto it and
/// their ends — the relation and whether it leaves the port.
#[allow(clippy::too_many_arguments)]
fn spread_once(
    edges: &mut [EdgeGeometry],
    keys: &[Option<LineKey>],
    gap: LaneGap,
    reach: &[[f64; 2]],
    room: &SideRoom,
    chain_held: &[[bool; 2]],
    laid: &[[Option<f64>; 2]],
    stay: &BTreeSet<(i64, i64, bool)>,
) -> (usize, Vec<((i64, i64, bool), Vec<(usize, bool)>)>) {
    let mut onto = Vec::new();
    // The ends of the lines by their port point and by whether they leave it.
    // With the lanes laid by the routing the ends that enter a port and those that leave it are one bundle, as the
    // routing laid them; else each way is a port of its own.
    let one_port = !laid.is_empty();
    let mut ports: BTreeMap<(i64, i64, bool), Vec<End>> = BTreeMap::new();
    for (edge, line) in edges.iter().enumerate() {
        if line.points.len() < 2 {
            continue;
        }
        let reversed: Vec<[f64; 2]> = line.points.iter().rev().copied().collect();
        for (leaves, points) in [(true, &line.points), (false, &reversed)] {
            ports.entry(port_key(points[0], leaves, one_port)).or_default().push(End { edge, leaves, runs: runs(points) });
        }
    }
    // The lane of each end, across each of its runs from the port: zero off the shared pieces. Of each end on a
    // bundle: how far the bundle's outer strokes reach past the routed line to its right and to its left, walking
    // from the port — a label beside the bundle stands off them.
    let mut shifts: Vec<[Vec<f64>; 2]> = edges.iter().map(|_| [Vec::new(), Vec::new()]).collect();
    let mut bundled: Vec<[Vec<bool>; 2]> = edges.iter().map(|_| [Vec::new(), Vec::new()]).collect();
    let mut extents: Vec<[[f64; 2]; 2]> = vec![[[0.0; 2]; 2]; edges.len()];
    // How far each end runs with its bundle from its port, at the source and at the target.
    let mut bundle_lengths: Vec<[f64; 2]> = vec![[0.0; 2]; edges.len()];
    // The relations whose labels the routing placed beside the lanes it laid.
    let mut kept_labels = vec![false; edges.len()];
    // The ends of every port that took lanes: by relation and end (0 the source).
    let mut laned: Vec<Vec<(usize, usize)>> = Vec::new();
    for (&key, ends) in &ports {
        let (x, y, _) = key;
        let leaves = ends[0].leaves;
        let far_shared = |index: usize| far_port_shared(&ends[index], &edges[ends[index].edge], &ports, one_port);
        // A band level with the next band of its chain sets the centre when no line is held at a shared far port.
        let chain = (0..ends.len()).find(|&index| chain_held.get(ends[index].edge).is_some_and(|both| both[usize::from(!ends[index].leaves)]));
        let Some(PortLanes { lanes, mut places, mut shared, held, reaches, lanes_apart, banded }) =
            port_lanes(ends, keys, &gap, room.bands, reach, far_shared, chain, true)
        else {
            continue;
        };
        let pinned = |index: usize, shared: f64| to_far_end(&ends[index].runs, shared) && far_shared(index);
        // The lanes the routing laid and kept room for (`routing.lane_room`): the picture draws them as they are, and
        // the labels the routing placed beside them stay.
        let given: Option<Vec<f64>> = ends.iter().map(|end| laid.get(end.edge).and_then(|both| both[usize::from(!end.leaves)])).collect();
        if let Some(given) = given {
            places = given;
            for end in ends {
                kept_labels[end.edge] = true;
            }
        } else if let (true, false, Some(first)) = (banded, stay.contains(&key), ends[0].runs.first()) {
            // The lanes moved along the side, together, onto its straight part; each end takes at least its first
            // piece along, so a lone end moves too.
            let point = [x as f64 / KEY_SCALE, y as f64 / KEY_SCALE];
            let moved = room.shift(point, first.direction, &places, &reaches);
            let along: Vec<f64> = ends.iter().zip(&shared).map(|(end, &shared)| shared.max(end.runs.first().map_or(0.0, |run| run.length))).collect();
            let lanes: Vec<f64> = places.iter().map(|place| place + moved).collect();
            let free = |index: usize| !pinned(index, along[index]) && movable(&ends[index], along[index], lanes[index], reaches[index], &edges[ends[index].edge], room);
            if moved != 0.0 && (0..ends.len()).all(free) {
                (places, shared) = (lanes, along);
                onto.push((key, ends.iter().map(|end| (end.edge, end.leaves)).collect()));
            }
        }
        if !lanes_apart && places.iter().all(|&place| place == 0.0) {
            continue;
        }
        // Past the first piece the lanes on the side of a band whose line keeps no room for its head there stand as far
        // apart as their bodies need.
        let beyond = match banded && !leaves {
            true => room.heads.beyond(ends, &lanes, &places, &shared, &held, &gap, room.bands),
            false => places.clone(),
        };
        let right = (0..ends.len()).map(|index| places[index] + reaches[index]).fold(f64::MIN, f64::max);
        let left = (0..ends.len()).map(|index| reaches[index] - places[index]).fold(f64::MIN, f64::max);
        for (index, end) in ends.iter().enumerate() {
            let shared = shared[index];
            let (lane, past) = (places[index], beyond[index]);
            let mut start = 0.0;
            let on_bundle: Vec<bool> = end
                .runs
                .iter()
                .map(|run| {
                    let on_bundle = start < shared - EPSILON;
                    start += run.length;
                    on_bundle
                })
                .collect();
            let end_index = usize::from(!end.leaves);
            shifts[end.edge][end_index] =
                on_bundle.iter().enumerate().map(|(run, &on)| if !on { 0.0 } else if run == 0 { lane } else { past }).collect();
            bundled[end.edge][end_index] = on_bundle;
            bundle_lengths[end.edge][end_index] = shared;
            // Past the routed line, which stood in the middle of the bundle, by the outer stroke on each side.
            extents[end.edge][end_index] = [right - lane, left + lane].map(|reach| reach - crate::looks::RELATION_WIDTH / 2.0);
        }
        laned.push(ends.iter().map(|end| (end.edge, usize::from(!end.leaves))).collect());
    }
    if gap.keep_off {
        keep_off_neighbours(edges, &mut shifts, &bundled, &laned, reach, &gap);
    }
    let mut moved = 0;
    for (edge, [from_source, from_target]) in shifts.into_iter().enumerate() {
        let [bundle_source, bundle_target] = &bundled[edge];
        if !bundle_source.iter().chain(bundle_target).any(|&on| on) {
            continue;
        }
        let line = &mut edges[edge];
        let forward = runs(&line.points);
        // The lane of every run: from the source end where it is on that bundle, else from the target end.
        let count = forward.len();
        let at_source = |run: usize| bundle_source.get(run).copied().unwrap_or(false);
        let shift: Vec<f64> = (0..count)
            .map(|run| {
                let at_target = -from_target.get(count - 1 - run).copied().unwrap_or(0.0);
                // Walked from the target the right of a run is the left of it walked from the source.
                if at_source(run) { from_source[run] } else { at_target }
            })
            .collect();
        // A label beside a piece on a bundle stands off the bundle's outer stroke on its side, as it stood off the line.
        if let Some(label) = line.label.as_mut().filter(|_| !kept_labels[edge]) {
            let box_ = &mut label.text_box;
            let centre = [box_.x + box_.width / 2.0, box_.y + box_.height / 2.0];
            let mut start = line.points[0];
            // The nearest run, the point on it nearest the label's centre, and where the run starts along the line.
            let mut nearest: Option<(f64, usize, [f64; 2], [f64; 2], f64)> = None;
            let mut walked = 0.0;
            for (run, step) in forward.iter().enumerate() {
                let end = [start[0] + step.direction.0 as f64 * step.length, start[1] + step.direction.1 as f64 * step.length];
                let clamp = |value: f64, a: f64, b: f64| value.clamp(a.min(b), a.max(b));
                let foot = [clamp(centre[0], start[0], end[0]), clamp(centre[1], start[1], end[1])];
                let distance = (centre[0] - foot[0]).hypot(centre[1] - foot[1]);
                if nearest.is_none_or(|(least, ..)| distance < least) {
                    nearest = Some((distance, run, foot, start, walked));
                }
                walked += step.length;
                start = end;
            }
            let total = walked;
            let on_target = |run: usize| bundle_target.get(count - 1 - run).copied().unwrap_or(false);
            if let Some((_, run, foot, from, walked)) = nearest.filter(|&(_, run, ..)| at_source(run) || on_target(run)) {
                let unit = right_of(forward[run].direction);
                // The label's span along its run, as lengths along the line from its source: it stands by the bundle
                // when the span meets the part of the line on a bundle, from the source or from the target.
                let direction = forward[run].direction;
                let (low, high, origin) = match direction.1 == 0 {
                    true => (box_.x, box_.x + box_.width, from[0]),
                    false => (box_.y, box_.y + box_.height, from[1]),
                };
                let sign = f64::from(direction.0 + direction.1);
                let (a, b) = (walked + (low - origin) * sign, walked + (high - origin) * sign);
                let [source, target] = bundle_lengths[edge];
                let by_bundle = a.min(b) < source - EPSILON || a.max(b) > total - target + EPSILON;
                if !by_bundle {
                    // Off the bundle the label keeps its distance from its own line, which moves by its lane alone.
                    box_.x = round(box_.x + unit[0] * shift[run]);
                    box_.y = round(box_.y + unit[1] * shift[run]);
                } else {
                    let side = (centre[0] - foot[0]) * unit[0] + (centre[1] - foot[1]) * unit[1];
                    // [right, left] of the forward walk: walked from the target they swap.
                    let [right, left] = if at_source(run) { extents[edge][0] } else { [extents[edge][1][1], extents[edge][1][0]] };
                    let push = if side > 0.0 { right } else { -left };
                    if (side > 0.0 && right > 0.0) || (side < 0.0 && left > 0.0) {
                        box_.x = round(box_.x + unit[0] * push);
                        box_.y = round(box_.y + unit[1] * push);
                    }
                }
            }
        }
        if shift.iter().all(|&shift| shift == 0.0) {
            continue;
        }
        let lane = shift.iter().copied().find(|&shift| shift != 0.0).unwrap_or(0.0);
        let mut point = line.points[0];
        let across = |run: usize| {
            let unit = right_of(forward[run].direction);
            [unit[0] * shift[run], unit[1] * shift[run]]
        };
        let mut points = Vec::with_capacity(count + 1);
        let first = across(0);
        points.push([round(point[0] + first[0]), round(point[1] + first[1])]);
        for run in 0..count {
            let step = forward[run];
            point = [point[0] + step.direction.0 as f64 * step.length, point[1] + step.direction.1 as f64 * step.length];
            let here = across(run);
            let next = if run + 1 < count { across(run + 1) } else { [0.0, 0.0] };
            points.push([round(point[0] + here[0] + next[0]), round(point[1] + here[1] + next[1])]);
        }
        line.points = points;
        line.lane = lane;
        moved += 1;
    }
    (moved, onto)
}

/// The points of `points` with the lanes of `shifts` on the runs `bundled` marks, at the source and at the target: as
/// `spread_once` draws a line.
fn lane_points(points: &[[f64; 2]], shifts: &[Vec<f64>; 2], bundled: &[Vec<bool>; 2]) -> Vec<[f64; 2]> {
    let forward = runs(points);
    let count = forward.len();
    let shift: Vec<f64> = (0..count)
        .map(|run| match bundled[0].get(run).copied().unwrap_or(false) {
            true => shifts[0][run],
            false => -shifts[1].get(count - 1 - run).copied().unwrap_or(0.0),
        })
        .collect();
    let across = |run: usize| {
        let unit = right_of(forward[run].direction);
        [unit[0] * shift[run], unit[1] * shift[run]]
    };
    let mut point = points[0];
    let first = across(0);
    let mut drawn = vec![[round(point[0] + first[0]), round(point[1] + first[1])]];
    for run in 0..count {
        let step = forward[run];
        point = [point[0] + step.direction.0 as f64 * step.length, point[1] + step.direction.1 as f64 * step.length];
        let here = across(run);
        let next = if run + 1 < count { across(run + 1) } else { [0.0, 0.0] };
        drawn.push([round(point[0] + here[0] + next[0]), round(point[1] + here[1] + next[1])]);
    }
    drawn
}

/// Two lines run together over no more than this, pixels, at a corner where they part: no lines beside each other.
const TOGETHER: f64 = 2.0;

/// The lanes of a port never lean toward a line of another port nearer than both bodies and the gap: walking the
/// ports in their order, a port one of whose lanes its lane brings that near a line it runs beside moves its lanes
/// together so that lane stands on its routed line — the bundle wholly to the other side —, where no lane of the port
/// then comes too near another line; else its lanes stay. `laned` — the ends of every port with lanes, by relation and
/// end; `shifts` and `bundled` — the lanes and the runs on a bundle of every end, from its port (`spread_once`).
fn keep_off_neighbours(edges: &[EdgeGeometry], shifts: &mut [[Vec<f64>; 2]], bundled: &[[Vec<bool>; 2]], laned: &[Vec<(usize, usize)>], reach: &[[f64; 2]], gap: &LaneGap) {
    let body = |edge: usize| reach.get(edge).map_or(crate::looks::RELATION_WIDTH / 2.0, |reach| reach[0]);
    let lines = |shifts: &[[Vec<f64>; 2]]| -> Vec<Vec<[f64; 2]>> {
        edges.iter().enumerate().map(|(edge, line)| if line.points.len() < 2 { Vec::new() } else { lane_points(&line.points, &shifts[edge], &bundled[edge]) }).collect()
    };
    // A piece: its axis (true horizontal), its line, its span along.
    let piece = |a: [f64; 2], b: [f64; 2]| -> Option<(bool, f64, f64, f64)> {
        if (a[1] - b[1]).abs() < EPSILON && (a[0] - b[0]).abs() > EPSILON {
            Some((true, a[1], a[0].min(b[0]), a[0].max(b[0])))
        } else if (a[0] - b[0]).abs() < EPSILON && (a[1] - b[1]).abs() > EPSILON {
            Some((false, a[0], a[1].min(b[1]), a[1].max(b[1])))
        } else {
            None
        }
    };
    // The first end of `own` whose lane brings a piece of its line too near a piece of another line: the end and the
    // run from its port.
    let too_near = |drawn: &[Vec<[f64; 2]>], own: &[(usize, usize)]| -> Option<(usize, usize, usize)> {
        let edges_of: Vec<usize> = own.iter().map(|&(edge, _)| edge).collect();
        for &(edge, end) in own {
            let (line, routed) = (&drawn[edge], &edges[edge].points);
            if line.len() != routed.len() {
                continue;
            }
            for index in 0..line.len() - 1 {
                let run = if end == 0 { index } else { line.len() - 2 - index };
                if !bundled[edge][end].get(run).copied().unwrap_or(false) {
                    continue;
                }
                let (Some(mine), Some(was)) = (piece(line[index], line[index + 1]), piece(routed[index], routed[index + 1])) else { continue };
                for (other, points) in drawn.iter().enumerate().filter(|&(other, points)| !edges_of.contains(&other) && points.len() >= 2) {
                    // Lines of no node in common stand the label clearance apart; lanes of one node the gap.
                    let shared = [&edges[edge].from, &edges[edge].to].iter().any(|node| **node == edges[other].from || **node == edges[other].to);
                    let clear = if shared { gap.between_relations(edge, other) } else { gap.between_relations(edge, other).max(gap.apart) };
                    let need = body(edge) + body(other) + clear;
                    for pair in points.windows(2) {
                        let Some(theirs) = piece(pair[0], pair[1]) else { continue };
                        let together = mine.3.min(theirs.3) - mine.2.max(theirs.2);
                        let apart = (mine.1 - theirs.1).abs();
                        if mine.0 == theirs.0 && together > TOGETHER && apart < need - EPSILON && apart < (was.1 - theirs.1).abs() - EPSILON {
                            return Some((edge, end, run));
                        }
                    }
                }
            }
        }
        None
    };
    for own in laned {
        let drawn = lines(shifts);
        let Some((edge, end, run)) = too_near(&drawn, own) else { continue };
        let delta = -shifts[edge][end][run];
        let mut moved: Vec<[Vec<f64>; 2]> = shifts.to_vec();
        for &(edge, end) in own {
            for (run, &on) in bundled[edge][end].iter().enumerate() {
                if on {
                    moved[edge][end][run] += delta;
                }
            }
        }
        if too_near(&lines(&moved), own).is_none() && delta != 0.0 {
            shifts.clone_from_slice(&moved);
        }
    }
}

/// A label of a line that runs in the lanes of a multiport stands beside its own line, never over the line of another
/// lane or with one between it and its own line: the lanes part after the labels are placed, so a label put beside the
/// shared piece may end up beside a neighbour's lane. Such a label moves beside a piece of its own line with no lane of
/// another line beside it on that side — the outer side of the lanes, or a piece where its line has parted from them —,
/// the longest piece first, in its middle, `clearance` off the line; a place on a node, on another label or across a
/// line is not taken. `reach` — the half width of every line at its source and at its target, as the lanes space them;
/// two pieces are lanes of one bundle when they run side by side no farther apart than their half widths and `gap` —
/// beside a band the gap the lanes keep from it.
pub(crate) fn settle_lane_labels(edges: &mut [EdgeGeometry], nodes: &[NodeGeometry], reach: &[[f64; 2]], gap: &LaneGap, clearance: f64) {
    // A straight piece: horizontal or not, its line, its span along.
    let piece = |a: [f64; 2], b: [f64; 2]| -> Option<(bool, f64, f64, f64)> {
        match (a[1] == b[1], a[0] == b[0]) {
            (true, false) => Some((true, a[1], a[0].min(b[0]), a[0].max(b[0]))),
            (false, true) => Some((false, a[0], a[1].min(b[1]), a[1].max(b[1]))),
            _ => None,
        }
    };
    let half = |index: usize| reach.get(index).map_or(0.0, |sides| sides[0].max(sides[1]));
    let apart = |index: usize, other: usize| half(index) + half(other) + gap.between_relations(index, other);
    for index in 0..edges.len() {
        let Some(label) = &edges[index].label else { continue };
        let text = label.text_box.clone();
        let area: Area = text.area();
        let own: Vec<(bool, f64, f64, f64)> = edges[index].points.windows(2).filter_map(|pair| piece(pair[0], pair[1])).collect();
        let others: Vec<(usize, (bool, f64, f64, f64))> = edges
            .iter()
            .enumerate()
            .filter(|&(other, _)| other != index)
            .flat_map(|(other, edge)| edge.points.windows(2).filter_map(move |pair| piece(pair[0], pair[1]).map(|found| (other, found))))
            .collect();
        // The lanes of other lines beside an own piece, on the side of `area`, along the area's span.
        let lane_between = |area: &Area, &(horizontal, line, low, high): &(bool, f64, f64, f64)| {
            let (near, far, from, to) = match horizontal {
                true => (if area[3] <= line { area[3] } else { area[1] }, line, area[0], area[2]),
                false => (if area[2] <= line { area[2] } else { area[0] }, line, area[1], area[3]),
            };
            let (from, to) = (from.max(low), to.min(high));
            others.iter().any(|&(other, (h, l, lo, hi))| {
                let lane = h == horizontal && (l - line).abs() <= apart(index, other) + clearance;
                let between = l > near.min(far) && l < near.max(far);
                lane && between && lo < to && hi > from
            })
        };
        let crosses = |area: &Area| {
            others.iter().any(|&(_, (horizontal, line, low, high))| match horizontal {
                true => line > area[1] && line < area[3] && low < area[2] && high > area[0],
                false => line > area[0] && line < area[2] && low < area[3] && high > area[1],
            })
        };
        // The own piece the label stands by: the nearest one along which it lies.
        let centre = [(area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0];
        let Some(by) = own
            .iter()
            .filter(|(horizontal, _, low, high)| {
                let along = if *horizontal { centre[0] } else { centre[1] };
                along >= *low && along <= *high
            })
            .min_by(|p, q| {
                let distance = |&&(horizontal, line, _, _): &&(bool, f64, f64, f64)| (if horizontal { centre[1] } else { centre[0] } - line).abs();
                distance(p).total_cmp(&distance(q))
            })
        else {
            continue;
        };
        // A lane of another line beside the piece that runs through the label.
        let on_lane = others.iter().any(|&(other, (horizontal, line, low, high))| {
            horizontal == by.0
                && (line - by.1).abs() <= apart(index, other) + clearance
                && match horizontal {
                    true => line > area[1] && line < area[3] && low < area[2] && high > area[0],
                    false => line > area[0] && line < area[2] && low < area[3] && high > area[1],
                }
        });
        if !lane_between(&area, by) && !on_lane {
            continue;
        }
        let taken: Vec<Area> = edges
            .iter()
            .enumerate()
            .filter(|&(other, _)| other != index)
            .filter_map(|(_, edge)| edge.label.as_ref().map(|label| label.text_box.area()))
            .chain(nodes.iter().map(|node| grown(node.area(), clearance)))
            .collect();
        let mut pieces = own.clone();
        pieces.sort_by(|p, q| (q.3 - q.2).total_cmp(&(p.3 - p.2)));
        let place = pieces.iter().find_map(|&(horizontal, line, low, high)| {
            let middle = (low + high) / 2.0;
            let room = half(index) + clearance;
            let sides: [Area; 2] = match horizontal {
                true => [
                    [middle - text.width / 2.0, line - room - text.height, middle + text.width / 2.0, line - room],
                    [middle - text.width / 2.0, line + room, middle + text.width / 2.0, line + room + text.height],
                ],
                false => [
                    [line - room - text.width, middle - text.height / 2.0, line - room, middle + text.height / 2.0],
                    [line + room, middle - text.height / 2.0, line + room + text.width, middle + text.height / 2.0],
                ],
            };
            let length = if horizontal { text.width } else { text.height };
            (high - low >= length + 2.0 * clearance)
                .then(|| sides.into_iter().find(|side| !lane_between(side, &(horizontal, line, low, high)) && !crosses(side) && !taken.iter().any(|other| meets(side, other, 0.0))))
                .flatten()
        });
        if let Some([x, y, ..]) = place {
            let label = edges[index].label.as_mut().expect("a label");
            label.text_box.x = round(x);
            label.text_box.y = round(y);
        }
    }
}

/// Every line or label that lies on a band in the drawn picture, in words. `bands` — by relation, the band it is
/// drawn as; `groups` — the line group of every relation: bands of one group share their trunk; `halves` — how far
/// the stroke of every relation reaches from its middle, pixels.
pub fn band_overlaps(edges: &[EdgeGeometry], bands: &[Option<BandShape>], groups: &[u32], halves: &[f64]) -> Vec<String> {
    band_overlaps_of(edges, bands, groups, halves)
        .into_iter()
        .map(|overlap| match overlap {
            BandOverlap::Line { line, band, along } => format!("relation {}: its line runs over band {} for {:.0} px", edges[line].id, edges[band].id, along),
            BandOverlap::Label { label, band } => format!("relation {}: its label lies over band {}", edges[label].id, edges[band].id),
        })
        .collect()
}

/// Something on a band that may not lie there (`band_overlaps`): the line of relation `line` along band `band` for
/// `along` pixels inside its outline, or the label of relation `label` on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BandOverlap {
    Line { line: usize, band: usize, along: f64 },
    Label { label: usize, band: usize },
}

/// `band_overlaps` by relation index: what `genetic check` reads.
pub fn band_overlaps_of(edges: &[EdgeGeometry], bands: &[Option<BandShape>], groups: &[u32], halves: &[f64]) -> Vec<BandOverlap> {
    let mut found = Vec::new();
    for (index, band) in bands.iter().enumerate() {
        let Some(band) = band else { continue };
        let Some(edge) = edges.get(index) else { continue };
        let (pieces, head) = band_pieces(&edge.points, band);
        let half = band.half_extent();
        // Bands of one group, or of one look, run on as one band where they meet.
        let mates = |other: usize| {
            other == index
                || (bands.get(other).is_some_and(Option::is_some)
                    && (groups.get(other) == groups.get(index) || edges.get(other).is_some_and(|mate| mate.kind == edge.kind)))
        };
        // Lines along the band inside its outline.
        for (other, line) in edges.iter().enumerate() {
            if mates(other) {
                continue;
            }
            let reach = bands.get(other).and_then(Option::as_ref).map_or_else(|| halves.get(other).copied().unwrap_or(0.0), BandShape::half_extent);
            let mut along = 0.0f64;
            for pair in line.points.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let horizontal = a[1] == b[1];
                for piece in pieces.iter().filter(|piece| piece.horizontal == horizontal) {
                    let (across, from, to) = if horizontal { (a[1], a[0].min(b[0]), a[0].max(b[0])) } else { (a[0], a[1].min(b[1]), a[1].max(b[1])) };
                    let (low, high) = piece.span();
                    let shared = to.min(high) - from.max(low);
                    if (across - piece.line()).abs() < half + reach - TOLERANCE && shared > TOLERANCE {
                        along += shared;
                    }
                }
            }
            if along > 0.0 {
                found.push(BandOverlap::Line { line: other, band: index, along });
            }
        }
        // Labels on the band: of the band or a mate only inside its body, on a straight piece.
        for (other, line) in edges.iter().enumerate() {
            let Some(label) = &line.label else { continue };
            let text = &label.text_box;
            let (width, height) = ((text.width - 2.0 * crate::text::EDGE_LABEL_SIDE_PAD).max(0.0), crate::text::edge_label_text_height(text.height));
            let centre = [text.x + text.width / 2.0, text.y + text.height / 2.0];
            let words = [centre[0] - width / 2.0, centre[1] - height / 2.0, centre[0] + width / 2.0, centre[1] + height / 2.0];
            let inside = mates(other)
                && pieces.iter().any(|piece| {
                    let (low, high) = piece.span();
                    let forward = if piece.horizontal { piece.b[0] >= piece.a[0] } else { piece.b[1] >= piece.a[1] };
                    let [start, end] = if forward { piece.turns } else { [piece.turns[1], piece.turns[0]] };
                    let (along, across, extent) = if piece.horizontal { ((words[0], words[2]), centre[1], height) } else { ((words[1], words[3]), centre[0], width) };
                    piece.horizontal
                        && (across - piece.line()).abs() + extent / 2.0 <= band.width / 2.0 + TOLERANCE
                        && along.0 >= low + start - TOLERANCE
                        && along.1 <= high - end + TOLERANCE
                });
            if inside {
                continue;
            }
            if pieces.iter().any(|piece| meets(&words, &piece.area(half), TOLERANCE)) || head.is_some_and(|head| meets(&words, &head, TOLERANCE)) {
                found.push(BandOverlap::Label { label: other, band: index });
            }
        }
    }
    found
}

/// The runs of a polyline from its first point; pieces of no length are skipped and pieces in one direction merged.
pub(crate) fn runs(points: &[[f64; 2]]) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for pair in points.windows(2) {
        let (dx, dy) = (pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]);
        let length = dx.abs() + dy.abs();
        if length < EPSILON {
            continue;
        }
        let direction = (sign(dx), sign(dy));
        match out.last_mut() {
            Some(last) if last.direction == direction => last.length += length,
            _ => out.push(Run { direction, length }),
        }
    }
    out
}

fn sign(value: f64) -> i8 {
    if value > EPSILON {
        1
    } else if value < -EPSILON {
        -1
    } else {
        0
    }
}

/// The fork of two lines from one point: the length they share, the direction of the shared piece they fork at and
/// the direction each takes after it — none where a line ends.
fn fork(first: &[Run], second: &[Run]) -> (f64, (i8, i8), Option<(i8, i8)>, Option<(i8, i8)>) {
    let (mut i, mut j) = (0, 0);
    let (mut left_first, mut left_second) = (first.first().map_or(0.0, |run| run.length), second.first().map_or(0.0, |run| run.length));
    let mut shared = 0.0;
    let mut along = first.first().map_or((0, 0), |run| run.direction);
    while i < first.len() && j < second.len() && first[i].direction == second[j].direction {
        along = first[i].direction;
        let step = left_first.min(left_second);
        shared += step;
        left_first -= step;
        left_second -= step;
        if left_first < EPSILON {
            i += 1;
            left_first = first.get(i).map_or(0.0, |run| run.length);
        }
        if left_second < EPSILON {
            j += 1;
            left_second = second.get(j).map_or(0.0, |run| run.length);
        }
    }
    (shared, along, first.get(i).map(|run| run.direction), second.get(j).map(|run| run.direction))
}

/// The side a line turns to off a piece in direction `along`: −1 left, 0 straight on or the end, 1 right, walking
/// along it on the picture, whose y axis points down.
fn turn(along: (i8, i8), next: Option<(i8, i8)>) -> i8 {
    let Some(next) = next else { return 0 };
    // The cross product of `along` and `next`: positive when `next` turns clockwise on the picture — right.
    along.0 * next.1 - along.1 * next.0
}

/// The unit across a piece in `direction`, to its right on the picture.
pub(crate) fn right_of(direction: (i8, i8)) -> [f64; 2] {
    [-direction.1 as f64, direction.0 as f64]
}

/// Whether a bundle `shared` long from the port takes the last run of a line along: its lane then carries the line's
/// far end.
pub(crate) fn to_far_end(runs: &[Run], shared: f64) -> bool {
    let before_last: f64 = runs.iter().rev().skip(1).map(|run| run.length).sum();
    !runs.is_empty() && before_last < shared - EPSILON
}

/// The key of a port by its point and the way its ends go: one key for both ways when `one_port`.
fn port_key(point: [f64; 2], leaves: bool, one_port: bool) -> (i64, i64, bool) {
    ((point[0] * KEY_SCALE).round() as i64, (point[1] * KEY_SCALE).round() as i64, leaves && !one_port)
}

/// Whether the far end of `end`'s line stands at a port with another line.
fn far_port_shared(end: &End, line: &EdgeGeometry, ports: &BTreeMap<(i64, i64, bool), Vec<End>>, one_port: bool) -> bool {
    let far = if end.leaves { line.points[line.points.len() - 1] } else { line.points[0] };
    ports.get(&port_key(far, !end.leaves, one_port)).is_some_and(|ends| ends.len() > 1)
}

/// Whether an end may take the lane `lane` across its runs as far as `shared` from its port: the run it leaves the
/// bundle by keeps a length, and an end whose last run lies on the bundle — its far end moves with it — finds that
/// far end, `reach` wide, still on the straight part of its own side.
fn movable(end: &End, shared: f64, lane: f64, reach: f64, line: &EdgeGeometry, room: &SideRoom) -> bool {
    let mut start = 0.0;
    for (index, run) in end.runs.iter().enumerate() {
        if start >= shared - EPSILON {
            // The corner before this run moves across the run before it by the lane: along this run or against it.
            let unit = right_of(end.runs[index - 1].direction);
            let along = unit[0] * run.direction.0 as f64 + unit[1] * run.direction.1 as f64;
            return run.length - lane * along > EPSILON;
        }
        start += run.length;
    }
    // The far end: walked from the far port the line leaves it against its last run here.
    let Some(last) = end.runs.last() else { return true };
    let far = if end.leaves { line.points[line.points.len() - 1] } else { line.points[0] };
    let back = (-last.direction.0, -last.direction.1);
    let Some((along, low, high)) = room.straight_part(far, back) else { return true };
    let unit = right_of(end.runs[0].direction)[along];
    let middle = far[along] + unit * lane;
    low - EPSILON <= middle - reach && middle + reach <= high + EPSILON
}

/// The straight pieces of a band up to the back of its head, and the box of its head.
fn band_pieces(points: &[[f64; 2]], band: &BandShape) -> (Vec<Piece>, Option<[f64; 4]>) {
    let count = points.len();
    let mut pieces = Vec::new();
    let mut head = None;
    for (at, pair) in points.windows(2).enumerate() {
        let (a, mut b) = (pair[0], pair[1]);
        let length = (b[0] - a[0]).abs() + (b[1] - a[1]).abs();
        if length <= 0.0 {
            continue;
        }
        let direction = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
        let last = at + 2 == count;
        if last && band.head.is_some() {
            let back = [b[0] - direction[0] * crate::looks::band_head_back(band), b[1] - direction[1] * crate::looks::band_head_back(band)];
            let spread = band.head_half_extent();
            head = Some([
                b[0].min(back[0]) - spread * direction[1].abs(),
                b[1].min(back[1]) - spread * direction[0].abs(),
                b[0].max(back[0]) + spread * direction[1].abs(),
                b[1].max(back[1]) + spread * direction[0].abs(),
            ]);
            b = back;
        }
        let turn = band.turn_radius();
        pieces.push(Piece { a, b, horizontal: a[1] == b[1], turns: [if at > 0 { turn } else { 0.0 }, if last { 0.0 } else { turn }] });
    }
    (pieces, head)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::picture::{EdgeLabelGeometry, TextBoxGeometry};

    /// The clear gap between the strokes of two lanes.
    const GAP: f64 = 1.5;
    /// The middles of two lanes of lines without a type: half a stroke, the gap and half a stroke apart.
    const LANE: f64 = crate::looks::RELATION_WIDTH + GAP;

    fn line(id: &str, points: Vec<[f64; 2]>) -> EdgeGeometry {
        EdgeGeometry {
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
            crossed: Default::default(),
        }
    }

    /// The looks of three relations of three colours, from an inline spec with three types.
    fn three_colours() -> Vec<Option<LineKey>> {
        let spec = crate::spec::tests::spec_from_json(
            r##"{"nodes":[{"id":"hub","name":"Hub"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
               "types":{"red":{"legend":"Red","color":"#dc2626"},"green":{"legend":"Green","color":"#16a34a"},
                        "blue":{"legend":"Blue","color":"#2563eb"}},
               "relations":[{"from":"hub","to":"a","type":"red"},{"from":"hub","to":"b","type":"green"},{"from":"hub","to":"c","type":"blue"}]}"##,
        );
        let types = crate::looks::merged_types(&crate::project::tests::home().node_types(None).unwrap(), &spec, std::path::Path::new(".")).unwrap();
        crate::looks::line_keys(&spec, &types)
    }

    /// Whether two straight pieces cross or touch.
    fn meet(a: ([f64; 2], [f64; 2]), b: ([f64; 2], [f64; 2])) -> bool {
        let (ax0, ax1) = (a.0[0].min(a.1[0]), a.0[0].max(a.1[0]));
        let (ay0, ay1) = (a.0[1].min(a.1[1]), a.0[1].max(a.1[1]));
        let (bx0, bx1) = (b.0[0].min(b.1[0]), b.0[0].max(b.1[0]));
        let (by0, by1) = (b.0[1].min(b.1[1]), b.0[1].max(b.1[1]));
        ax0 <= bx1 + EPSILON && bx0 <= ax1 + EPSILON && ay0 <= by1 + EPSILON && by0 <= ay1 + EPSILON
    }

    fn crossings(lines: &[EdgeGeometry]) -> usize {
        let mut count = 0;
        for (index, first) in lines.iter().enumerate() {
            for second in &lines[index + 1..] {
                for a in first.points.windows(2) {
                    for b in second.points.windows(2) {
                        count += usize::from(meet((a[0], a[1]), (b[0], b[1])));
                    }
                }
            }
        }
        count
    }

    /// A fan of three colours leaves its hub right by one port and runs a shared trunk; the first line forks up, the
    /// second goes on, the third parts down. Each takes a lane 1.5 px of clear gap from the next — its middle 3 px
    /// off —, the one forking up on top, and no two lines meet.
    #[test]
    fn a_fan_of_three_colours_leaves_by_a_multiport_without_crossings() {
        let mut lines = vec![
            line("up", vec![[100.0, 50.0], [200.0, 50.0], [200.0, 0.0]]),
            line("on", vec![[100.0, 50.0], [300.0, 50.0]]),
            line("down", vec![[100.0, 50.0], [150.0, 50.0], [150.0, 100.0]]),
        ];
        assert!(crossings(&lines) > 0, "drawn as routed the lines lie on one another");
        assert_eq!(spread(&mut lines, &three_colours(), GAP), 2, "the middle line keeps its place");
        assert_eq!(lines[0].points, [[100.0, 47.0], [200.0, 47.0], [200.0, 0.0]]);
        assert_eq!(lines[1].points, [[100.0, 50.0], [300.0, 50.0]]);
        assert_eq!(lines[2].points, [[100.0, 53.0], [150.0, 53.0], [150.0, 100.0]]);
        assert_eq!([lines[0].lane, lines[1].lane, lines[2].lane], [-LANE, 0.0, LANE]);
        assert_eq!(crossings(&lines), 0);
    }

    /// Two lines that part to one side: the one that parts first is the outer one, so it crosses no other.
    #[test]
    fn the_line_that_parts_first_is_the_outer_one() {
        let mut lines = vec![
            line("far", vec![[100.0, 50.0], [300.0, 50.0], [300.0, 0.0]]),
            line("near", vec![[100.0, 50.0], [150.0, 50.0], [150.0, 0.0]]),
            line("on", vec![[100.0, 50.0], [400.0, 50.0]]),
        ];
        spread(&mut lines, &three_colours(), GAP);
        assert!(lines[1].lane < lines[0].lane && lines[0].lane < lines[2].lane, "near on top, far under it, on below");
        assert_eq!(crossings(&lines), 0);
    }

    /// Lines into one port: walked from the port, they part as an outgoing fan does; the arrows stand side by side.
    #[test]
    fn lines_into_one_port_stand_side_by_side() {
        let mut lines = vec![
            line("a", vec![[0.0, 0.0], [0.0, 50.0], [100.0, 50.0]]),
            line("b", vec![[0.0, 100.0], [0.0, 50.0], [100.0, 50.0]]),
        ];
        spread(&mut lines, &three_colours(), GAP);
        assert_eq!(lines[0].points.last(), Some(&[100.0, 48.5]));
        assert_eq!(lines[1].points.last(), Some(&[100.0, 51.5]));
        assert_eq!(crossings(&lines), 0);
    }

    /// Lines into one port with their arrowheads: the lanes stand as far apart as the heads are wide and the clear
    /// gap, so the heads stand side by side and do not touch.
    #[test]
    fn heads_at_a_port_stand_side_by_side_a_gap_apart() {
        let mut lines = vec![
            line("a", vec![[0.0, 0.0], [0.0, 50.0], [100.0, 50.0]]),
            line("b", vec![[0.0, 100.0], [0.0, 50.0], [100.0, 50.0]]),
        ];
        let reach = crate::looks::plain_half_reach();
        assert!(reach[1] > reach[0], "an arrowhead is wider than its line");
        spread_bands(&mut lines, &three_colours(), LaneGap::lines(GAP), &[reach, reach], &NO_ROOM, &[], &[]);
        let ends = [lines[0].points.last().unwrap()[1], lines[1].points.last().unwrap()[1]];
        assert_eq!(ends[1] - ends[0], 2.0 * reach[1] + GAP, "the heads a clear gap apart");
        assert_eq!(crossings(&lines), 0);
    }

    /// A label beside a bundle of lanes stands off its outer stroke as it stood off the routed line.
    #[test]
    fn a_label_beside_a_bundle_stands_off_its_outer_lane() {
        let mut lines = vec![
            line("up", vec![[100.0, 50.0], [200.0, 50.0], [200.0, 0.0]]),
            line("on", vec![[100.0, 50.0], [300.0, 50.0]]),
            line("down", vec![[100.0, 50.0], [150.0, 50.0], [150.0, 100.0]]),
        ];
        lines[1].label = Some(crate::picture::EdgeLabelGeometry {
            text: "shared".into(),
            technology: None,
            step_badge: false,
            stands_for: Vec::new(),
            text_box: crate::picture::TextBoxGeometry { x: 110.0, y: 36.0, width: 30.0, height: 10.0, size: 9.0 },
        });
        spread(&mut lines, &three_colours(), GAP);
        let label = &lines[1].label.as_ref().unwrap().text_box;
        // The upper lane moved up by a lane: the label above the bundle moves up by as much.
        assert_eq!(label.y, 36.0 - LANE);
        assert!(label.y + label.height < lines[0].points[0][1] - crate::looks::RELATION_WIDTH / 2.0);
    }

    /// A line joins the bundle of its target port only near the port; its label stands above it far from there: it
    /// moves with its own line and keeps its distance.
    #[test]
    fn a_label_off_the_bundle_moves_with_its_own_line() {
        let label = crate::picture::EdgeLabelGeometry {
            text: "joins".into(),
            technology: None,
            step_badge: false,
            stands_for: Vec::new(),
            text_box: crate::picture::TextBoxGeometry { x: 110.0, y: 36.0, width: 30.0, height: 10.0, size: 9.0 },
        };
        let mut lines = vec![line("joins", vec![[100.0, 50.0], [300.0, 50.0]]), line("mate", vec![[200.0, 0.0], [200.0, 50.0], [300.0, 50.0]])];
        lines[0].label = Some(label);
        spread_bands(&mut lines, &three_colours()[..2], LaneGap::lines(GAP), &[], &NO_ROOM, &[], &[]);
        let (line_moved, label_moved) = (lines[0].points[0][1] - 50.0, lines[0].label.as_ref().unwrap().text_box.y - 36.0);
        assert!(line_moved != 0.0, "the line takes a lane");
        assert_eq!(label_moved, line_moved, "the label keeps its distance from its line");
    }

    /// Lines of one look at one port share their line as before.
    #[test]
    fn lines_of_one_look_keep_one_line() {
        let mut lines = vec![
            line("a", vec![[100.0, 50.0], [200.0, 50.0], [200.0, 0.0]]),
            line("b", vec![[100.0, 50.0], [300.0, 50.0]]),
        ];
        let before = lines.clone();
        assert_eq!(spread(&mut lines, &[None, None], GAP), 0);
        assert_eq!(lines.iter().map(|line| &line.points).collect::<Vec<_>>(), before.iter().map(|line| &line.points).collect::<Vec<_>>());
    }

    /// A band and a line into one port: the line stands beyond the head of the band, the gap of lines between.
    #[test]
    fn a_line_beside_a_band_keeps_off_its_head() {
        let mut lines = vec![line("band", vec![[0.0, 0.0], [100.0, 0.0]]), line("thin", vec![[0.0, 50.0], [50.0, 50.0], [50.0, 0.0], [100.0, 0.0]])];
        let reach = [[8.5, 15.5], [crate::looks::RELATION_WIDTH / 2.0; 2]];
        assert_eq!(spread_bands(&mut lines, &three_colours()[..2], LaneGap::lines(GAP), &reach, &NO_ROOM, &[], &[]), 2);
        let apart = (lines[0].points.last().unwrap()[1] - lines[1].points.last().unwrap()[1]).abs();
        // Each end rounded to hundredths of a pixel.
        assert!((apart - (15.5 + crate::looks::RELATION_WIDTH / 2.0 + GAP)).abs() <= 0.02, "{apart}");
        // Without a band the lanes are those of lines: the strokes of both and the gap between them.
        let mut plain = vec![line("a", vec![[0.0, 0.0], [100.0, 0.0]]), line("b", vec![[0.0, 50.0], [50.0, 50.0], [50.0, 0.0], [100.0, 0.0]])];
        spread_bands(&mut plain, &three_colours()[..2], LaneGap::lines(GAP), &[], &NO_ROOM, &[], &[]);
        assert_eq!((plain[0].points.last().unwrap()[1] - plain[1].points.last().unwrap()[1]).abs(), LANE);
    }

    /// With `band_lane_gap` a line beside a band stands that much farther from it; two lines keep the gap of lines.
    #[test]
    fn a_line_beside_a_band_keeps_the_band_lane_gap_more() {
        const BAND: f64 = 1.0;
        let reach = [[8.5, 15.5], [crate::looks::RELATION_WIDTH / 2.0; 2]];
        let apart = |gap: LaneGap| {
            let mut lines = vec![line("band", vec![[0.0, 0.0], [100.0, 0.0]]), line("thin", vec![[0.0, 50.0], [50.0, 50.0], [50.0, 0.0], [100.0, 0.0]])];
            spread_bands(&mut lines, &three_colours()[..2], gap, &reach, &NO_ROOM, &[], &[]);
            (lines[0].points.last().unwrap()[1] - lines[1].points.last().unwrap()[1]).abs()
        };
        let without = apart(LaneGap { lines: GAP, band: 0.0, bands: &[true, false], keep_off: true, apart: 0.0 });
        let with = apart(LaneGap { lines: GAP, band: BAND, bands: &[true, false], keep_off: true, apart: 0.0 });
        assert!((with - without - BAND).abs() <= 0.02, "{without} → {with}");
        // Neither relation a band: the lanes of lines, the band gap aside.
        assert_eq!(apart(LaneGap { lines: GAP, band: BAND, bands: &[false, false], keep_off: true, apart: 0.0 }), without);
    }

    /// Lines of their own widths: the middles of two lanes stand half of each stroke and the clear gap apart, so a
    /// wide line keeps the gap from a thin one and they never touch.
    #[test]
    fn lanes_keep_a_clear_gap_between_strokes_of_any_width() {
        let mut lines = vec![line("wide", vec![[0.0, 0.0], [100.0, 0.0]]), line("thin", vec![[0.0, 50.0], [50.0, 50.0], [50.0, 0.0], [100.0, 0.0]])];
        let (wide, thin) = (4.0, 1.0);
        spread_bands(&mut lines, &three_colours()[..2], LaneGap::lines(GAP), &[[wide / 2.0; 2], [thin / 2.0; 2]], &NO_ROOM, &[], &[]);
        let apart = (lines[0].points.last().unwrap()[1] - lines[1].points.last().unwrap()[1]).abs();
        assert_eq!(apart - wide / 2.0 - thin / 2.0, GAP, "the clear gap between the strokes");
    }

    /// The corner of a face 100 px square at the origin: the lanes of a port with a band keep off it.
    const CORNER: f64 = 9.6;

    fn square() -> Vec<Face> {
        vec![Face { x0: 0.0, y0: 0.0, x1: 100.0, y1: 100.0, corner: CORNER }]
    }

    /// A lone band end routed near the corner of a side moves along the side until its head keeps to the straight
    /// part; its first piece moves with it and the piece before shrinks.
    #[test]
    fn a_lone_band_end_keeps_its_head_on_the_straight_part_of_the_side() {
        let routed = vec![line("band", vec![[-50.0, 60.0], [-50.0, 95.0], [0.0, 95.0]])];
        let head = 11.0;
        let reach = [[5.5, head]];
        let mut lines = routed.clone();
        let faces = square();
        let room = SideRoom { faces: &faces, bands: &[true], heads: NO_ROOM.heads };
        assert_eq!(spread_bands(&mut lines, &three_colours()[..1], LaneGap::lines(GAP), &reach, &room, &[], &[]), 1);
        let level = 100.0 - CORNER - head;
        assert_eq!(lines[0].points, [[-50.0, 60.0], [-50.0, level], [0.0, level]]);
    }

    /// A band comes down and turns into a node by a last piece 16 px long; a line runs down along it from further up
    /// and enters by the same port. Walked from the port the line goes on where the band turns away: it takes the
    /// inner lane of the band's turn, and the lane beside the band's head leaves its last piece shorter than its own
    /// head. Without the room of the heads it keeps that lane; with it the line stands past that piece as far from the
    /// band as their bodies need, and its last piece holds its head; its lane at the port stays beside the head of the
    /// band.
    #[test]
    fn a_line_on_the_inner_lane_of_a_band_keeps_its_head_whole() {
        let routed = vec![
            line("band", vec![[-100.0, 0.0], [0.0, 0.0], [0.0, 100.0], [16.0, 100.0]]),
            line("thin", vec![[50.0, -50.0], [0.0, -50.0], [0.0, 100.0], [16.0, 100.0]]),
        ];
        let (band_half, band_head) = (5.5, 14.15);
        let reach = [[band_half, band_head], crate::looks::plain_half_reach()];
        let head = 7.5;
        let faces = vec![Face { x0: 16.0, y0: 50.0, x1: 116.0, y1: 150.0, corner: CORNER }];
        let last_piece = |lines: &[EdgeGeometry]| {
            let points = &lines[1].points;
            let (end, before) = (points[points.len() - 1], points[points.len() - 2]);
            (end[0] - before[0]).abs() + (end[1] - before[1]).abs()
        };
        let keys = &three_colours()[..2];
        let room = SideRoom { faces: &faces, bands: &[true, false], heads: NO_ROOM.heads };
        let mut lines = routed.clone();
        spread_bands(&mut lines, keys, LaneGap::lines(GAP), &reach, &room, &[], &[]);
        assert!(last_piece(&lines) < head, "inner lane by the head of the band: {}", last_piece(&lines));
        let (heads, bodies) = ([[0.0, 20.0], [0.0, head]], [band_half, crate::looks::RELATION_WIDTH / 2.0]);
        let room = SideRoom { faces: &faces, bands: &[true, false], heads: HeadRoom { heads: &heads, bodies: &bodies } };
        let mut kept = routed.clone();
        spread_bands(&mut kept, keys, LaneGap::lines(GAP), &reach, &room, &[], &[]);
        assert!(last_piece(&kept) >= head, "the head fits: {}", last_piece(&kept));
        let beside = |lines: &[EdgeGeometry]| lines[1].points[lines[1].points.len() - 1][1];
        assert_eq!(beside(&kept), beside(&lines), "the lane at the port stays beside the head of the band");
        let down = kept[1].points[1][0] - kept[0].points[1][0];
        assert!((down - (band_half + GAP + crate::looks::RELATION_WIDTH / 2.0)).abs() <= 0.02, "beside the body: {down}");
        assert_eq!(crossings(&kept), crossings(&lines));
    }

    /// Two lines of one look share a port of a node and one line; one of them runs its whole length on the bundle of
    /// another look into its far port. It keeps its routed place there, the other line takes the lane beside it, and
    /// the two lines of one look still leave their port on one line.
    #[test]
    fn a_line_held_at_a_shared_far_port_keeps_its_place_in_the_bundle() {
        let routed = vec![
            line("far", vec![[100.0, 50.0], [300.0, 50.0], [300.0, 100.0]]),
            line("near", vec![[100.0, 50.0], [200.0, 50.0], [200.0, 100.0]]),
            line("trunk", vec![[100.0, 0.0], [100.0, 50.0], [300.0, 50.0], [300.0, 100.0]]),
        ];
        let colours = three_colours();
        let keys = [colours[0].clone(), colours[0].clone(), colours[1].clone()];
        let mut lines = routed.clone();
        spread_bands(&mut lines, &keys, LaneGap::lines(GAP), &[], &NO_ROOM, &[], &[]);
        assert_eq!(lines[0].points, routed[0].points, "held: the routed place");
        assert_eq!(lines[0].points[0], lines[1].points[0]);
        assert_ne!(lines[2].points, routed[2].points, "the other look takes the lane beside it");
    }

    fn labelled(mut edge: EdgeGeometry, x: f64, y: f64, width: f64, height: f64) -> EdgeGeometry {
        edge.label = Some(EdgeLabelGeometry {
            text: "label".into(),
            technology: None,
            step_badge: false,
            stands_for: Vec::new(),
            text_box: TextBoxGeometry { x, y, width, height, size: crate::text::EDGE_LABEL_FONT },
        });
        edge
    }

    /// A band up and right, a line that runs up inside its outline, one in a lane beside it and one across it; a
    /// label beside the line inside the band's outline, the band's own label inside its body.
    #[test]
    fn a_line_or_a_label_on_a_band_is_named_and_a_crossing_or_a_lane_is_not() {
        let band = BandShape { width: 12.0, head: None };
        let half = band.half_extent();
        let line_half = crate::looks::RELATION_WIDTH / 2.0;
        let lane = half + line_half + 1.5;
        let edges = vec![
            labelled(line("band", vec![[0.0, 200.0], [100.0, 200.0], [100.0, 0.0], [300.0, 0.0]]), 180.0, -7.0, 60.0, 14.0),
            line("over", vec![[0.0, 204.0], [104.0, 204.0], [104.0, 100.0], [300.0, 100.0]]),
            line("lane", vec![[0.0, 200.0 + lane], [100.0 + lane, 200.0 + lane], [100.0 + lane, 120.0], [300.0, 120.0]]),
            labelled(line("across", vec![[50.0, 300.0], [50.0, 150.0]]), 40.0, 194.0, 40.0, 14.0),
        ];
        let bands = vec![Some(band), None, None, None];
        let found = band_overlaps(&edges, &bands, &[1, 2, 3, 4], &[half, line_half, line_half, line_half]);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].starts_with("relation over: its line runs over band band"), "{found:?}");
        assert_eq!(found[1], "relation across: its label lies over band band");
    }

    /// The band's own label inside its body on a straight piece passes; pushed into the turn, it lies on the band.
    #[test]
    fn an_own_label_stands_inside_a_band_only_off_its_turns() {
        let band = BandShape { width: 14.0, head: None };
        let half = band.half_extent();
        let clear = labelled(line("band", vec![[0.0, 100.0], [200.0, 100.0], [200.0, 0.0]]), 60.0, 93.0, 60.0, 14.0);
        assert!(band_overlaps(&[clear], &[Some(band.clone())], &[1], &[half]).is_empty());
        let turn = labelled(line("band", vec![[0.0, 100.0], [200.0, 100.0], [200.0, 0.0]]), 150.0, 93.0, 60.0, 14.0);
        assert_eq!(band_overlaps(&[turn], &[Some(band)], &[1], &[half]), vec!["relation band: its label lies over band band".to_string()]);
    }

    /// Three lanes of a multiport leave side by side; the middle one turns down. Its label above the lanes, with the
    /// upper lane between it and its line, moves beside its own line where it has parted from the others; a label
    /// beside the outer lane stays.
    #[test]
    fn a_label_of_a_lane_stands_beside_its_own_line() {
        let mut edges = vec![
            crate::drawing::geometry::tests::labelled("upper", vec![[0.0, 57.0], [300.0, 57.0]], [100.0, 36.0, 40.0, 14.0]),
            crate::drawing::geometry::tests::labelled("middle", vec![[0.0, 60.0], [100.0, 60.0], [100.0, 300.0], [300.0, 300.0]], [20.0, 36.0, 40.0, 14.0]),
            crate::drawing::geometry::tests::labelled("lower", vec![[0.0, 63.0], [300.0, 63.0]], [200.0, 68.0, 40.0, 14.0]),
        ];
        settle_lane_labels(&mut edges, &[], &[[0.75; 2]; 3], &LaneGap::lines(1.5), 4.5);
        let place = |edge: &EdgeGeometry| edge.label.as_ref().map(|label| (label.text_box.x, label.text_box.y)).unwrap();
        assert_eq!(place(&edges[0]), (100.0, 36.0));
        assert_eq!(place(&edges[2]), (200.0, 68.0));
        // Beside the long piece down, in its middle, the clearance and the half width off the line.
        assert_eq!(place(&edges[1]), (round(100.0 - 0.75 - 4.5 - 40.0), 173.0));
    }
}
