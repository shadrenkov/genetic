//! Relation labels after routing: candidates on route pieces, filtering, assignment.
//!
//! A label is a rectangle in rails. A candidate sits above or below a horizontal piece, left or
//! right of a vertical one, at the source, in the middle or at the target. A fan relation label sits on its own
//! branch; a fan's shared label on the trunk of the fan. Each wrap of a label into one, two or three lines
//! gives its own candidates; an extra line costs `extra_line`. Assignment: labels with the fewest places first,
//! then repair by swapping with one neighbouring label.

use crate::pixels::{Area, Rect};
use crate::graph::{DiagramGraph, FanDirection};
use crate::routing::router::Router;
use crate::settings::{LabelSettings, RELAXED_TIERS};
use crate::sizes::RailSizes;
use crate::text::EdgeLabelShape;
use crate::hashing::{HashMap, HashSet};
use std::borrow::Cow;

impl Rect {
    fn touches_segment(&self, segment: &Segment, clearance: f64) -> bool {
        segment.x1 >= self.x0 - clearance
            && segment.x0 <= self.x1 + clearance
            && segment.y1 >= self.y0 - clearance
            && segment.y0 <= self.y1 + clearance
    }

    fn distance_to_segment(&self, segment: &Segment) -> f64 {
        let dx = (segment.x0 - self.x1).max(self.x0 - segment.x1).max(0.0);
        let dy = (segment.y0 - self.y1).max(self.y0 - segment.y1).max(0.0);
        dx.hypot(dy)
    }
}

/// A straight piece of a line a label keeps clear of, in the unit of its room: its relation, its box from x0 ≤ x1,
/// y0 ≤ y1, how far its body reaches from its middle, and whether it is a band.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RoomLine {
    pub edge: usize,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub half: f64,
    pub band: bool,
}

impl RoomLine {
    /// The piece from `a` to `b`.
    pub(crate) fn of(edge: usize, a: [f64; 2], b: [f64; 2], half: f64, band: bool) -> RoomLine {
        RoomLine { edge, x0: a[0].min(b[0]), y0: a[1].min(b[1]), x1: a[0].max(b[0]), y1: a[1].max(b[1]), half, band }
    }

    pub(crate) fn horizontal(&self) -> bool {
        self.y0 == self.y1
    }

    /// Both lie on one line and run along each other.
    pub(crate) fn on_one_line(&self, other: &RoomLine) -> bool {
        let along = if self.horizontal() { self.x1.min(other.x1) - self.x0.max(other.x0) } else { self.y1.min(other.y1) - self.y0.max(other.y0) };
        self.horizontal() == other.horizontal() && along > 0.0 && if self.horizontal() { self.y0 == other.y0 } else { self.x0 == other.x0 }
    }

    /// How much of an area's extent along the piece the piece runs beside: the overlap of the two along its axis.
    pub(crate) fn along(&self, area: &Area) -> f64 {
        let (low, high, from, to) = if self.horizontal() { (self.x0, self.x1, area[0], area[2]) } else { (self.y0, self.y1, area[1], area[3]) };
        (high.min(to) - low.max(from)).max(0.0)
    }

    /// Whether the letters of a label at `area` lie wholly within the body of the piece across it: a band's label in
    /// its band, not over its edge (`text::edge_label_letters`).
    pub(crate) fn holds(&self, area: &Area) -> bool {
        let letters = crate::text::edge_label_letters(*area);
        let (low, high, level) = if self.horizontal() { (letters[1], letters[3], self.y0) } else { (letters[0], letters[2], self.x0) };
        low >= level - self.half - HOLD_ROUNDING && high <= level + self.half + HOLD_ROUNDING
    }

    /// How far an area lies from the piece's middle line: 0 when it meets it.
    pub(crate) fn distance(&self, area: &Area) -> f64 {
        let dx = (self.x0 - area[2]).max(area[0] - self.x1).max(0.0);
        let dy = (self.y0 - area[3]).max(area[1] - self.y1).max(0.0);
        dx.hypot(dy)
    }
}

/// The parts of another relation's piece `line` a label centred at `centre` sees past its own pieces `owned`: where an
/// own piece stands between — the part on the far side of its line, within its run — the own line shields it. A branch
/// that turns off an own line away from the label, or a line beyond an own line that runs beside it, is no line beside
/// the label.
fn facing(line: &RoomLine, owned: &[&RoomLine], centre: [f64; 2]) -> Vec<RoomLine> {
    let mut parts = vec![*line];
    for piece in owned {
        let vertical = piece.x0 == piece.x1;
        if !piece.horizontal() && !vertical {
            continue;
        }
        // Along the own piece `j`, across it `k`: x and y for a horizontal one.
        let (j, k) = if piece.horizontal() { (0, 1) } else { (1, 0) };
        let ends = |line: &RoomLine| [[line.x0, line.y0], [line.x1, line.y1]];
        let [first, last] = ends(piece);
        let (level, low, high) = (first[k], first[j], last[j]);
        let side = if centre[k] > level { 1.0 } else { -1.0 };
        let mut kept = Vec::new();
        for part in parts {
            let [a, b] = ends(&part);
            let with = |from: f64, to: f64, along_j: bool| {
                let (mut p, mut q) = (a, b);
                let axis = if along_j { j } else { k };
                (p[axis], q[axis]) = (from, to);
                RoomLine::of(part.edge, p, q, part.half, part.band)
            };
            if a[0] != b[0] && a[1] != b[1] {
                kept.push(part);
            } else if a[k] != b[k] || (a[j] == b[j] && a[k] == b[k]) {
                // Across the own piece: seen on the label's side of its line where it runs inside the own run.
                if a[j] < low - EQUAL_DISTANCE_ROUNDING || a[j] > high + EQUAL_DISTANCE_ROUNDING {
                    kept.push(part);
                    continue;
                }
                let (near, far) = if side > 0.0 { (a[k].max(level), b[k]) } else { (a[k], b[k].min(level)) };
                if far - near > EQUAL_DISTANCE_ROUNDING {
                    kept.push(with(near, far, false));
                }
            } else if (a[k] - level) * side >= -EQUAL_DISTANCE_ROUNDING {
                kept.push(part);
            } else {
                // Along the own piece beyond it: shielded where the own piece runs beside it.
                for (from, to) in [(a[j], b[j].min(low)), (a[j].max(high), b[j])] {
                    if to - from > EQUAL_DISTANCE_ROUNDING {
                        kept.push(with(from, to, true));
                    }
                }
            }
        }
        parts = kept;
    }
    parts
}

/// What a label lies over: a line of a relation, a node, a frame title, the head of a band, a frame border, another
/// label, or the edge of the layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Obstacle {
    Line(usize),
    Node(usize),
    Title(usize),
    Head(usize),
    Border,
    Label(usize),
    Edge,
}

/// How a label stands at a place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Standing {
    Clean,
    Over(Obstacle),
    /// A line of this relation, not the label's own, passes nearer than the ambiguity distance.
    Ambiguous(usize),
}

/// How far a place of a label falls short of a clean one, by the relaxed rules in the order they yield
/// (`LabelRoom::shortfall`): the better first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Shortfall {
    Clean,
    /// A line of another relation nearer than the ambiguity distance, but farther than the label's own line.
    Near,
    /// A line of another relation as near as the label's own: a trunk they share, or a line as near beside it.
    Ambiguous,
    /// A line of another relation through the label or nearer than the clearance; every other rule kept.
    Through,
    /// A frame border through the label or nearer than its share of the clearance; every other rule kept, no line
    /// through it: a label may lie over a container's border, but never touch a node, a title, a head or a label.
    Border,
    /// A rule every place keeps broken: a frame title, a node, the head of a band, another label, the edge, another
    /// piece of its own line through it, or a line and a border at once.
    Broken,
}

/// How a place of a label falls short of a clean one (`LabelRoom::judge`): by the relaxed rules, and by how long
/// other relations' lines run beside it — for a fan's shared label, with the part of it off its trunk.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Judged {
    pub shortfall: Shortfall,
    pub beside: f64,
}

/// The share of a label's extent along its line more than which it stands mostly beside a stretch: a fan's shared
/// label beside its trunk, a relation's own label beside the piece its relation runs alone.
const MOSTLY: f64 = 0.5;

impl Judged {
    /// Falls less short than `other`: by a relaxed rule fewer; or by the same rules, with other lines beside it — and
    /// a fan's shared label off its trunk — shorter by more than `margin`.
    pub(crate) fn better_than(&self, other: &Judged, margin: f64) -> bool {
        self.shortfall < other.shortfall || (self.shortfall == other.shortfall && self.beside < other.beside - margin)
    }
}

/// A line of another relation as far from a label as its own, but for this, stands as near: the rounding of the
/// geometry.
const EQUAL_DISTANCE_ROUNDING: f64 = 1e-6;

/// How far a label's letters may reach past the body of a band that holds them, pixels: the rounding of the geometry.
const HOLD_ROUNDING: f64 = 1e-6;

/// What tells two distances or lengths of a drawn picture apart to the eye, pixels: lines this much farther from a
/// label than its own read as near as its own.
const PICTURE_ROUNDING: f64 = 0.25;

/// The share of the label clearance a label keeps from a frame border, sought or drawn.
pub(crate) const BORDER_SHARE: f64 = 0.5;

/// What a drawn label may come nearer a frame border than its share of the clearance: the rounding of the geometry.
const BORDER_ROUNDING: f64 = 1e-6;

/// How much farther than its room a place flush with a bound stands off it, pixels: the hundredths the picture rounds
/// a place to leave it clear (`pixels::round`).
const FLUSH_ROOM: f64 = crate::pixels::EPSILON;

/// A head drawn, as the room of the labels sees it: the corners of its shape and how far its stroke reaches past them,
/// pixels (`lines::head_shapes`).
#[derive(Debug, Clone)]
pub(crate) struct HeadShape {
    pub corners: Vec<[f64; 2]>,
    pub reach: f64,
}

impl HeadShape {
    /// The clear gap between the box `area` and the head as drawn: 0 where they meet.
    pub(crate) fn gap(&self, area: &Area) -> f64 {
        let corners = &self.corners;
        let count = corners.len();
        let box_corners = [[area[0], area[1]], [area[2], area[1]], [area[2], area[3]], [area[0], area[3]]];
        let in_box = |point: &[f64; 2]| (area[0]..=area[2]).contains(&point[0]) && (area[1]..=area[3]).contains(&point[1]);
        // Even-odd: a corner of the box inside the shape.
        let in_shape = |point: [f64; 2]| {
            (0..count).filter(|&index| {
                let (a, b) = (corners[index], corners[(index + 1) % count]);
                (a[1] > point[1]) != (b[1] > point[1]) && point[0] < a[0] + (point[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
            })
            .count() % 2 == 1
        };
        let to_piece = |point: [f64; 2], a: [f64; 2], b: [f64; 2]| {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let square = dx * dx + dy * dy;
            let t = if square > 0.0 { (((point[0] - a[0]) * dx + (point[1] - a[1]) * dy) / square).clamp(0.0, 1.0) } else { 0.0 };
            (point[0] - a[0] - t * dx).hypot(point[1] - a[1] - t * dy)
        };
        let to_box = |point: &[f64; 2]| {
            let dx = (area[0] - point[0]).max(point[0] - area[2]).max(0.0);
            let dy = (area[1] - point[1]).max(point[1] - area[3]).max(0.0);
            dx.hypot(dy)
        };
        if count == 0 {
            return f64::INFINITY;
        }
        if corners.iter().any(in_box) || box_corners.iter().any(|&corner| in_shape(corner)) {
            return 0.0;
        }
        // Apart, two shapes are nearest at a corner of one and a side of the other; a side of the shape across the box
        // meets it.
        let mut least = corners.iter().map(to_box).fold(f64::INFINITY, f64::min);
        for index in 0..count {
            let (a, b) = (corners[index], corners[(index + 1) % count]);
            for side in 0..4 {
                let (c, d) = (box_corners[side], box_corners[(side + 1) % 4]);
                if crosses(a, b, c, d) {
                    return 0.0;
                }
                least = least.min(to_piece(c, a, b));
            }
        }
        (least - self.reach).max(0.0)
    }
}

/// Whether the pieces a–b and c–d cross or touch.
fn crosses(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let turn = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
    let (first, second) = (turn(a, b, c), turn(a, b, d));
    let (third, fourth) = (turn(c, d, a), turn(c, d, b));
    first * second <= 0.0 && third * fourth <= 0.0 && (first != 0.0 || second != 0.0 || third != 0.0 || fourth != 0.0)
}

/// What a label keeps clear of and how far, in one unit — rails on the grid, pixels in the picture: the one definition
/// of a clean place, which the placer takes for its candidates (`labels.clear_first`) and `genetic check` on the
/// picture drawn. A clean place lies over nothing — keeping `clearance` from lines with their bodies, from nodes and
/// titles, `BORDER_SHARE` of it from frame borders and `label_gap` from labels, within `bounds` — and no line of another
/// relation passes its middle line nearer than `ambiguity`. A label drawn keeps `margin` from nodes and titles: nearer,
/// it touches them. The letters of every place keep `margin` from every head (`text::edge_label_letters`), judged by
/// its shape, not its box: an arrow is narrower at its point.
pub(crate) struct LabelRoom<'a> {
    pub lines: &'a [RoomLine],
    pub nodes: &'a [Area],
    pub titles: &'a [Area],
    /// Every head drawn, of a band or a line, by its shape.
    pub heads: &'a [HeadShape],
    pub borders: &'a [RoomLine],
    pub labels: &'a [Area],
    pub bounds: Area,
    pub clearance: f64,
    pub ambiguity: f64,
    pub label_gap: f64,
    /// What a label drawn keeps from nodes and titles (`render.label_overlap_margin_pixels`); a place sought keeps
    /// `clearance`.
    pub margin: f64,
    /// The picture's reading of a line along a label: a line of another relation nearer than the label's own line and
    /// `ambiguity` that runs beside more of the label than its own line does — along its long side, its own line at
    /// its end — reads as its line, as `genetic check` reads it; and the ambiguity distance measured
    /// from a line's body, a band's edge (`reach`). The grid's placer reads `ambiguity` alone, from a line's middle.
    pub read_along: bool,
    /// With `read_along`: how much farther than its own line a line of another relation that runs beside more of the
    /// label reads as its line (`labels.read_along_distance`).
    pub along: f64,
}

impl LabelRoom<'_> {
    /// How a label at `area` stands. `sought` — a place sought keeps the clearance; a label drawn is judged by what it
    /// lies over, and by the share of the clearance from a frame border, which every place of a label keeps. `own` — the label's own lines: its relation's, its fan's, a line on one with them; they make no
    /// ambiguity. `beside` — the pieces it may stand at or in: the piece a place is sought beside, the body of a band
    /// of its own; they are no obstacle.
    pub(crate) fn standing(&self, area: Area, sought: bool, own: &dyn Fn(usize) -> bool, beside: &dyn Fn(usize) -> bool) -> Standing {
        let keep = |limit: f64| if sought { limit } else { 0.0 };
        let near = |distance: f64, limit: f64| distance < limit.max(1e-9);
        let [x0, y0, x1, y1] = self.bounds;
        if area[0] < x0 || area[1] < y0 || area[2] > x1 || area[3] > y1 {
            return Standing::Over(Obstacle::Edge);
        }
        let held = self.held(area, own, beside);
        let mut ambiguous = None;
        // A band of its own holds the label only with its letters wholly in its body: over its edge it covers it.
        if let Some((_, line)) = self.lines.iter().enumerate().find(|&(index, line)| beside(index) && own(index) && line.band && line.distance(&area) < line.half && !line.holds(&area)) {
            return Standing::Over(Obstacle::Line(line.edge));
        }
        for (index, line) in self.lines.iter().enumerate().filter(|&(index, _)| !beside(index)) {
            let distance = line.distance(&area);
            if near(distance, keep(self.clearance * 0.99) + line.half) {
                return Standing::Over(Obstacle::Line(line.edge));
            }
            if ambiguous.is_none() && !held && !own(index) && self.reach(line, &area) < self.ambiguity && self.faces(line, &area, own) {
                ambiguous = Some(line.edge);
            }
        }
        if ambiguous.is_none() && self.read_along && !held {
            ambiguous = self.read_along_by(area, own, beside);
        }
        let gap = |a: &Area, b: &Area| {
            let dx = (a[0] - b[2]).max(b[0] - a[2]).max(0.0);
            let dy = (a[1] - b[3]).max(b[1] - a[3]).max(0.0);
            dx.hypot(dy)
        };
        let boxes = if sought { self.clearance } else { self.margin };
        if let Some(node) = self.nodes.iter().position(|node| near(gap(&area, node), boxes)) {
            return Standing::Over(Obstacle::Node(node));
        }
        if let Some(title) = self.titles.iter().position(|title| near(gap(&area, title), boxes)) {
            return Standing::Over(Obstacle::Title(title));
        }
        // A head is a mark at the end of a line its label already keeps the clearance from: the letters of a label
        // keep the margin from it, sought or drawn.
        let letters = crate::text::edge_label_letters(area);
        if let Some(head) = self.heads.iter().position(|head| near(head.gap(&letters), self.margin)) {
            return Standing::Over(Obstacle::Head(head));
        }
        if let Some(label) = self.labels.iter().position(|label| near(gap(&area, label), self.label_gap)) {
            return Standing::Over(Obstacle::Label(label));
        }
        let border_room = self.clearance * BORDER_SHARE - if sought { 0.0 } else { BORDER_ROUNDING };
        if self.borders.iter().any(|border| near(border.distance(&area), border_room)) {
            return Standing::Over(Obstacle::Border);
        }
        ambiguous.map_or(Standing::Clean, Standing::Ambiguous)
    }

    /// Whether another relation's `line` within the ambiguity distance of a label at `area` reads as near it. As the
    /// picture reads it (`read_along`), as `reads_clean` and `genetic check` read it: by the parts the label faces past its
    /// own lines (`facing`) — a branch that turns off its own line away from it is none —; a line on the track of one
    /// of its own lines, a stretch they share, only while the label stands no more than `MOSTLY` beside the part of
    /// its own lines that no other relation runs on (`unshared`) and no more than that beside the stretch its own
    /// relations share (`trunk_share`): past either it reads as its own — a fan's label on its trunk, whatever other
    /// relation runs on there too. For the grid's placer, every line.
    fn faces(&self, line: &RoomLine, area: &Area, own: &dyn Fn(usize) -> bool) -> bool {
        if !self.read_along {
            return true;
        }
        let owned: Vec<&RoomLine> = self.lines.iter().enumerate().filter(|&(index, _)| own(index)).map(|(_, piece)| piece).collect();
        if owned.iter().any(|piece| piece.on_one_line(line)) {
            return self.unshared(*area, own) <= MOSTLY && self.trunk_share(*area, own) <= MOSTLY;
        }
        let centre = [(area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0];
        facing(line, &owned, centre).iter().any(|part| self.reach(part, area) < self.ambiguity)
    }

    /// As the picture reads it (`read_along`), a band of another relation within `ambiguity` of a label at `area`, by
    /// the parts the label faces: it reads as the label's line even where the label's own line is nearer — a label
    /// between two bands, or by a band, is taken for either.
    fn band_near(&self, area: &Area, own: &dyn Fn(usize) -> bool, beside: &dyn Fn(usize) -> bool) -> bool {
        self.read_along
            && !self.held(*area, own, beside)
            && self.lines.iter().enumerate().any(|(index, line)| line.band && !own(index) && !beside(index) && self.reach(line, area) < self.ambiguity && self.faces(line, area, own))
    }

    /// As the picture reads it (`read_along`), a label at `area` inside the body of a band of its own — `beside`, the
    /// pieces it may stand in — is that band's: no other line makes it ambiguous or runs beside it.
    fn held(&self, area: Area, own: &dyn Fn(usize) -> bool, beside: &dyn Fn(usize) -> bool) -> bool {
        self.read_along && self.lines.iter().enumerate().any(|(index, line)| own(index) && beside(index) && line.band && line.distance(&area) < line.half)
    }

    /// How far a line stands from a label at `area` for the ambiguity distance: as the picture reads it
    /// (`read_along`), from the line's body — the edge of a band, as the eye measures —; for the grid's
    /// placer, from its middle.
    fn reach(&self, line: &RoomLine, area: &Area) -> f64 {
        line.distance(area) - if self.read_along { line.half } else { 0.0 }
    }

    /// The relation of a line that reads as the label's at `area` by `read_along`: nearer than its own line and
    /// `ambiguity`, beside more of the label than its own line.
    fn read_along_by(&self, area: Area, own: &dyn Fn(usize) -> bool, beside: &dyn Fn(usize) -> bool) -> Option<usize> {
        let own_distance = (0..self.lines.len()).filter(|&index| own(index)).map(|index| self.reach(&self.lines[index], &area)).fold(f64::INFINITY, f64::min);
        if !own_distance.is_finite() {
            return None;
        }
        let own_along = (0..self.lines.len())
            .filter(|&index| own(index) && self.reach(&self.lines[index], &area) <= own_distance + EQUAL_DISTANCE_ROUNDING)
            .map(|index| self.lines[index].along(&area))
            .fold(0.0, f64::max);
        // By the parts of a line the label faces past its own lines (`facing`), as `reads_clean` reads it: a line beyond
        // its own line is shielded by it, and one on the track of its own lines is a stretch they share.
        let owned: Vec<&RoomLine> = self.lines.iter().enumerate().filter(|&(index, _)| own(index)).map(|(_, line)| line).collect();
        let centre = [(area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0];
        self.lines
            .iter()
            .enumerate()
            .filter(|&(index, line)| !own(index) && !beside(index) && !owned.iter().any(|piece| piece.on_one_line(line)))
            .find(|&(_, line)| {
                facing(line, &owned, centre)
                    .iter()
                    .any(|part| self.reach(part, &area) < own_distance + self.along && part.along(&area) > own_along + EQUAL_DISTANCE_ROUNDING)
            })
            .map(|(_, line)| line.edge)
    }

    /// How far a label at `area` falls short of a clean place, `standing`'s arguments read as it reads them: clean; a
    /// line of another relation nearer than `ambiguity` but farther than the label's own line, so it reads as its own;
    /// one as near as its own — a trunk they share —; one through it, every other rule kept; or a rule every place
    /// keeps broken — a frame border or title, a node, a label, the edge, another piece of its own line through it.
    pub(crate) fn shortfall(&self, area: Area, sought: bool, own: &dyn Fn(usize) -> bool, beside: &dyn Fn(usize) -> bool) -> Shortfall {
        let nearest = |mine: bool| {
            let lines = self.lines.iter().enumerate().filter(|&(index, _)| own(index) == mine && (mine || !beside(index)));
            lines.map(|(_, line)| self.reach(line, &area)).fold(f64::INFINITY, f64::min)
        };
        match self.standing(area, sought, own, beside) {
            Standing::Clean => Shortfall::Clean,
            Standing::Ambiguous(_) if nearest(false) > nearest(true) + EQUAL_DISTANCE_ROUNDING && !self.band_near(&area, own, beside) => Shortfall::Near,
            Standing::Ambiguous(_) => Shortfall::Ambiguous,
            Standing::Over(Obstacle::Line(_)) => match self.standing(area, sought, own, &|index| beside(index) || !own(index)) {
                Standing::Clean | Standing::Ambiguous(_) => Shortfall::Through,
                Standing::Over(_) => Shortfall::Broken,
            },
            Standing::Over(Obstacle::Border) => Shortfall::Border,
            Standing::Over(_) => Shortfall::Broken,
        }
    }

    /// How long lines of other relations run beside a label at `area` nearer than `ambiguity`, along them, `beside`
    /// read as `standing` reads it; `mine` — the lines of the label's own relation. What tells apart places that fall
    /// equally short: the least of a trunk shared with others beside a relation's own label, the most of it over the
    /// piece its relation runs alone. For a fan's shared label the part of it off its trunk counts on top of it
    /// (`judge`, `off_trunk`).
    pub(crate) fn beside_length(&self, area: Area, own: &dyn Fn(usize) -> bool, mine: &dyn Fn(usize) -> bool, beside: &dyn Fn(usize) -> bool) -> f64 {
        let mut others = 0.0;
        if self.held(area, own, beside) {
            return others;
        }
        for line in self.lines.iter().enumerate().filter(|&(index, line)| !own(index) && !mine(index) && !beside(index) && self.reach(line, &area) < self.ambiguity).map(|(_, line)| line) {
            let (low, high, from, to) = if line.horizontal() { (line.x0, line.x1, area[0], area[2]) } else { (line.y0, line.y1, area[1], area[3]) };
            others += (high.min(to + self.ambiguity) - low.max(from - self.ambiguity)).max(0.0);
        }
        others
    }

    /// The share of a fan's shared label at `area` off its trunk: 0 for a label of one relation — its lines all
    /// `mine`. A fan's shared label is its trunk's label: the lines of its fan (`own`) make it no ambiguity, and it
    /// stands best where most of them run on one line beside it. Beside every piece of the fan within `ambiguity` of
    /// its body and along the label, the length of the label's extent each relation of the fan runs on that line,
    /// summed and divided by the extent times the relations: 1 beside the trunk all of them share, less past the fork
    /// or beside a branch, a branch two of three share above one alone. The best of the pieces counts: at a corner a
    /// label stands by both.
    fn off_trunk(&self, area: Area, own: &dyn Fn(usize) -> bool, mine: &dyn Fn(usize) -> bool) -> f64 {
        if !(0..self.lines.len()).any(|index| own(index) && !mine(index)) {
            return 0.0;
        }
        let fan: Vec<&RoomLine> = self.lines.iter().enumerate().filter(|&(index, _)| own(index)).map(|(_, line)| line).collect();
        let mut relations: Vec<usize> = fan.iter().map(|line| line.edge).collect();
        relations.sort_unstable();
        relations.dedup();
        let mut best: f64 = 0.0;
        for piece in &fan {
            let horizontal = piece.horizontal();
            let (low, high, from, to) = if horizontal { (piece.x0, piece.x1, area[0], area[2]) } else { (piece.y0, piece.y1, area[1], area[3]) };
            if high.min(to) <= low.max(from) || piece.distance(&area) - piece.half >= self.ambiguity {
                continue;
            }
            let mut covered = 0.0;
            for &relation in &relations {
                let mut runs: Vec<(f64, f64)> = fan
                    .iter()
                    .filter(|line| line.edge == relation && line.on_one_line(piece))
                    .map(|line| if horizontal { (line.x0.max(from), line.x1.min(to)) } else { (line.y0.max(from), line.y1.min(to)) })
                    .filter(|(low, high)| high > low)
                    .collect();
                runs.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut end = from;
                for (low, high) in runs {
                    covered += (high - low.max(end)).max(0.0);
                    end = end.max(high);
                }
            }
            best = best.max(covered / (relations.len() as f64 * (to - from)));
        }
        1.0 - best
    }

    /// The shortfall of a label at `area` and how long other lines run beside it — a fan's shared label off its trunk
    /// with them (`shortfall`, `beside_length`).
    pub(crate) fn judge(&self, area: Area, sought: bool, own: &dyn Fn(usize) -> bool, mine: &dyn Fn(usize) -> bool, beside: &dyn Fn(usize) -> bool) -> Judged {
        let off_trunk = self.off_trunk(area, own, mine) * (area[2] - area[0]);
        Judged { shortfall: self.shortfall(area, sought, own, beside), beside: self.beside_length(area, own, mine, beside) + off_trunk }
    }

    /// A label at `area` is clean as the picture reads it — `genetic check` alike: every rule of a label
    /// drawn kept but the lines' (`standing`; `sought`, a place sought, keeps the clearance from nodes and titles); no
    /// line through its plate — `inside`, the body of a band of its own, may hold it —; and of the lines of other
    /// relations, none on a stretch its own lines share, by the parts of them it sees (`facing`): its letters keep
    /// `margin` from each, and none reads as its line — within `ambiguity` and as near as its own line, or nearer than its
    /// own and `ambiguity` while running beside more of it, by `PICTURE_ROUNDING`. It stands mostly by its own: a fan's
    /// or a bundle's label beside the stretch its relations share (`trunk_share`), a relation's own label beside the
    /// piece its relation runs alone (`unshared`). So a label stands past the fork of a trunk it shares, and beside a branch that turns off its own
    /// line away from it. The place a label centred on its gap takes (`pixel_labels::gap_centred`), and a wrap that leaves
    /// no short word alone where no place is clean by the stricter rule (`pixel_labels::joined_place`).
    pub(crate) fn reads_clean(&self, area: Area, sought: bool, own: &dyn Fn(usize) -> bool, mine: &dyn Fn(usize) -> bool, inside: &dyn Fn(usize) -> bool) -> bool {
        if self.standing(area, sought, own, &|_| true) != Standing::Clean {
            return false;
        }
        let owned: Vec<&RoomLine> = self.lines.iter().enumerate().filter(|&(index, _)| own(index)).map(|(_, line)| line).collect();
        // No line through its plate: another relation's, or its own thin line.
        if self.lines.iter().enumerate().any(|(index, line)| !(inside(index) && line.holds(&area)) && line.distance(&area) < line.half) {
            return false;
        }
        let own_distance = owned.iter().map(|line| line.distance(&area) - line.half).fold(f64::INFINITY, f64::min);
        if !own_distance.is_finite() {
            return false;
        }
        let own_along = owned.iter().filter(|line| line.distance(&area) - line.half <= own_distance + EQUAL_DISTANCE_ROUNDING).map(|line| line.along(&area)).fold(0.0, f64::max);
        let letters = crate::text::edge_label_letters(area);
        let centre = [(area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0];
        for (_, line) in self.lines.iter().enumerate().filter(|&(index, line)| !own(index) && !owned.iter().any(|piece| piece.on_one_line(line))) {
            for part in facing(line, &owned, centre) {
                let gap = part.distance(&area) - part.half;
                // A band within the ambiguity distance reads as the label's line even where its own line is nearer:
                // the eye takes a label between two bands, or by a band, for either.
                let read = gap > 0.0
                    && ((gap <= self.ambiguity && (gap <= own_distance + PICTURE_ROUNDING || part.band))
                        || (gap < own_distance.max(0.0) + self.along - PICTURE_ROUNDING && part.along(&area) > own_along + PICTURE_ROUNDING));
                if part.distance(&letters) - part.half < self.margin || read {
                    return false;
                }
            }
        }
        match self.lines.iter().enumerate().any(|(index, _)| own(index) && !mine(index)) {
            true => self.trunk_share(area, own) > MOSTLY,
            false => self.unshared(area, mine) > MOSTLY,
        }
    }

    /// The share of a label's extent along its line that stands beside a stretch two or more of its relations (`own`)
    /// run on together — a fan's or a bundle's trunk, the stretch they share up to the fork —: of every own piece
    /// within `ambiguity` of its body, the part of the extent where another of its relations runs on that line; the
    /// best piece counts: a trunk's label reads as its own past half of it.
    fn trunk_share(&self, area: Area, own: &dyn Fn(usize) -> bool) -> f64 {
        let mut best: f64 = 0.0;
        for (index, piece) in self.lines.iter().enumerate().filter(|&(index, line)| own(index) && line.distance(&area) - line.half < self.ambiguity) {
            let horizontal = piece.horizontal();
            let (low, high, from, to) = if horizontal { (piece.x0, piece.x1, area[0], area[2]) } else { (piece.y0, piece.y1, area[1], area[3]) };
            let (from_here, to_here) = (from.max(low), to.min(high));
            let mut runs: Vec<(f64, f64)> = self
                .lines
                .iter()
                .enumerate()
                .filter(|&(other, line)| other != index && own(other) && line.edge != piece.edge && line.on_one_line(piece))
                .map(|(_, line)| if horizontal { (line.x0.max(from_here), line.x1.min(to_here)) } else { (line.y0.max(from_here), line.y1.min(to_here)) })
                .filter(|(low, high)| high > low)
                .collect();
            runs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (mut covered, mut end) = (0.0, from);
            for (low, high) in runs {
                covered += (high - low.max(end)).max(0.0);
                end = end.max(high);
            }
            best = best.max(covered / (to - from));
        }
        best
    }

    /// The place for a label of `size` beside a straight piece of its own lines — `pieces`, slid along them as
    /// `best_place` slides —, that reads clean (`reads_clean`, a place sought): the one whose middle is nearest `near`,
    /// or the first found; the places flush with the bounds of a window the slide steps over (`middles`) only where no
    /// place of the slide reads clean.
    pub(crate) fn reading_place(&self, pieces: &[usize], [width, height]: [f64; 2], [clearance, inset, step]: [f64; 3], own: &dyn Fn(usize) -> bool, mine: &dyn Fn(usize) -> bool, near: Option<[f64; 2]>) -> Option<Area> {
        let mut best: Option<(f64, Area)> = None;
        for flush in [false, true] {
            if best.is_some() {
                break;
            }
            for &index in pieces {
                let piece = &self.lines[index];
                let off = piece.half + clearance;
                let horizontal = piece.horizontal();
                let line = if horizontal { piece.y0 } else { piece.x0 };
                let (along, across) = if horizontal { (width, height) } else { (height, width) };
                for middle in self.middles(piece, along, off + across, [inset, step], flush) {
                    for side in [-1.0, 1.0] {
                        let centre = line + side * (off + across / 2.0);
                        let area = match horizontal {
                            true => [middle - width / 2.0, centre - height / 2.0, middle + width / 2.0, centre + height / 2.0],
                            false => [centre - width / 2.0, middle - height / 2.0, centre + width / 2.0, middle + height / 2.0],
                        };
                        if !self.reads_clean(area, true, own, mine, &|_| false) {
                            continue;
                        }
                        let Some(point) = near else { return Some(area) };
                        let distance = ((area[0] + area[2]) / 2.0 - point[0]).hypot((area[1] + area[3]) / 2.0 - point[1]);
                        if best.is_none_or(|(nearest, _)| distance < nearest) {
                            best = Some((distance, area));
                        }
                    }
                }
            }
        }
        best.map(|(_, area)| area)
    }

    /// The middles along `piece` of the places of a label of extent `along` beside it, the label reaching `reach` from
    /// the piece's line across it: `inset` from the piece's ends, by `step` from its low end — or, `flush`, the places
    /// flush with what bounds a window that slide may step over, narrower than a step: the piece's far end, and either
    /// side of every node, title, label, line and frame border within the label's reach of the line, each at the room
    /// a place sought keeps from it (`standing`) and `FLUSH_ROOM` more.
    fn middles(&self, piece: &RoomLine, along: f64, reach: f64, [inset, step]: [f64; 2], flush: bool) -> Vec<f64> {
        let horizontal = piece.horizontal();
        let (line, low, high) = if horizontal { (piece.y0, piece.x0, piece.x1) } else { (piece.x0, piece.y0, piece.y1) };
        let (first, last) = (low + along / 2.0 + inset, high - along / 2.0 - inset);
        if !flush {
            let mut middles = Vec::new();
            let mut middle = first;
            while middle <= last + 1e-9 {
                middles.push(middle);
                middle += step;
            }
            return middles;
        }
        if last < first {
            return Vec::new();
        }
        let lines = self.lines.iter().map(|line| ([line.x0 - line.half, line.y0 - line.half, line.x1 + line.half, line.y1 + line.half], self.clearance));
        let borders = self.borders.iter().map(|border| ([border.x0, border.y0, border.x1, border.y1], self.clearance * BORDER_SHARE));
        let boxes = self.nodes.iter().chain(self.titles).map(|area| (*area, self.clearance)).chain(self.labels.iter().map(|area| (*area, self.label_gap))).chain(lines).chain(borders);
        let mut middles = vec![last];
        for (area, room) in boxes {
            let (from, to, near, far) = if horizontal { (area[0], area[2], area[1], area[3]) } else { (area[1], area[3], area[0], area[2]) };
            if far < line - reach - room || near > line + reach + room {
                continue;
            }
            for middle in [from - room - FLUSH_ROOM - along / 2.0, to + room + FLUSH_ROOM + along / 2.0] {
                if (first..=last).contains(&middle) {
                    middles.push(middle);
                }
            }
        }
        middles.sort_by(f64::total_cmp);
        middles.dedup();
        middles
    }

    /// The share of a relation's own label at `area` beside the piece its relation runs alone: of its own pieces within
    /// `ambiguity` of its body and along it, the best — its extent along the piece's axis that the piece runs beside,
    /// less the stretches other relations share on its line, over that extent.
    fn unshared(&self, area: Area, mine: &dyn Fn(usize) -> bool) -> f64 {
        let mut best: f64 = 0.0;
        for (_, piece) in self.lines.iter().enumerate().filter(|&(index, line)| mine(index) && line.distance(&area) - line.half < self.ambiguity) {
            let (from, to) = if piece.horizontal() { (area[0], area[2]) } else { (area[1], area[3]) };
            let span = |line: &RoomLine| if piece.horizontal() { (line.x0.max(from), line.x1.min(to)) } else { (line.y0.max(from), line.y1.min(to)) };
            let mut shared: Vec<(f64, f64)> = self.lines.iter().enumerate().filter(|&(index, line)| !mine(index) && line.on_one_line(piece)).map(|(_, line)| span(line)).filter(|(low, high)| high > low).collect();
            shared.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (mut covered, mut end) = (0.0, from);
            for (low, high) in shared {
                covered += (high - low.max(end)).max(0.0);
                end = end.max(high);
            }
            best = best.max((piece.along(&area) - covered) / (to - from));
        }
        best
    }

    /// The place for a label of `size`, width and height, beside a straight piece of its own lines — `pieces`, indexes
    /// into `lines` —, `clearance` from the body of the piece to the label's near side, within the piece `inset` from its
    /// ends, sliding by `step` along every piece, on both sides, that falls least short of a clean one (`shortfall`), a
    /// broken one never; among those, the one the least of other lines runs beside (`beside_length`) — a relation's
    /// own label mostly over the piece its relation runs alone, a fan's shared label mostly over its trunk; among
    /// equals the one whose middle is nearest `near`, or the first found. Then the places flush with the bounds of a
    /// window the slide steps over (`middles`), where one falls less short than every place of the slide.
    pub(crate) fn best_place(&self, pieces: &[usize], [width, height]: [f64; 2], [clearance, inset, step]: [f64; 3], own: &dyn Fn(usize) -> bool, mine: &dyn Fn(usize) -> bool, near: Option<[f64; 2]>) -> Option<(Judged, Area)> {
        let mut best: Option<(Judged, f64, Area)> = None;
        // The slide first; then the places flush with the bounds of a window the slide steps over (`middles`), each
        // taken only where it falls less short than every place of the slide: where the slide finds as good a place,
        // the label stands as before.
        for flush in [false, true] {
            let slid = best.map(|(judged, _, _)| judged);
            if flush && slid.is_some_and(|judged| judged.shortfall == Shortfall::Clean && judged.beside == 0.0) {
                break;
            }
            for &index in pieces {
                let piece = &self.lines[index];
                let off = piece.half + clearance;
                let horizontal = piece.horizontal();
                let line = if horizontal { piece.y0 } else { piece.x0 };
                let (along, across) = if horizontal { (width, height) } else { (height, width) };
                for middle in self.middles(piece, along, off + across, [inset, step], flush) {
                    for side in [-1.0, 1.0] {
                        let centre = line + side * (off + across / 2.0);
                        let area = match horizontal {
                            true => [middle - width / 2.0, centre - height / 2.0, middle + width / 2.0, centre + height / 2.0],
                            false => [centre - width / 2.0, middle - height / 2.0, centre + width / 2.0, middle + height / 2.0],
                        };
                        let beside = |other: usize| other == index || (self.lines[other].edge == piece.edge && self.lines[other].on_one_line(piece));
                        let judged = self.judge(area, true, own, mine, &beside);
                        if judged.shortfall == Shortfall::Broken || (flush && slid.is_some_and(|least| !judged.better_than(&least, EQUAL_DISTANCE_ROUNDING))) {
                            continue;
                        }
                        let distance = near.map_or(0.0, |point| ((area[0] + area[2]) / 2.0 - point[0]).hypot((area[1] + area[3]) / 2.0 - point[1]));
                        let ahead = |(least, nearest): (Judged, f64)| match judged.better_than(&least, EQUAL_DISTANCE_ROUNDING) {
                            true => true,
                            false => !least.better_than(&judged, EQUAL_DISTANCE_ROUNDING) && distance < nearest,
                        };
                        if best.is_none_or(|(least, nearest, _)| ahead((least, nearest))) {
                            best = Some((judged, distance, area));
                        }
                        if near.is_none() && judged.shortfall == Shortfall::Clean && judged.beside == 0.0 {
                            return Some((judged, area));
                        }
                    }
                }
            }
        }
        best.map(|(judged, _, area)| (judged, area))
    }
}

/// Segment in rails, x0 ≤ x1, y0 ≤ y1. `pad` — the half of a band about its line; 0 for a line.
#[derive(Debug, Clone, Copy)]
struct Segment {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    edge: usize,
    group: u32,
    pad: f64,
}

impl Segment {
    /// The two segments lie on one line and overlap by more than a point.
    fn shares_line(&self, other: &Segment) -> bool {
        let horizontal = self.y0 == self.y1 && other.y0 == other.y1 && self.y0 == other.y0;
        let vertical = self.x0 == self.x1 && other.x0 == other.x1 && self.x0 == other.x0;
        (horizontal && self.x0.max(other.x0) < self.x1.min(other.x1))
            || (vertical && self.y0.max(other.y0) < self.y1.min(other.y1))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelPlace {
    Center,
    Source,
    Target,
}

/// Placed label: text lines and technology of the chosen wrap, the relation whose piece it sits on,
/// rectangle, piece orientation.
#[derive(Debug, Clone)]
pub struct PlacedLabel {
    pub lines: Vec<String>,
    pub technology: Option<String>,
    pub edge: usize,
    pub label_box: Rect,
    /// The piece under the label is horizontal: the label is above or below it; otherwise beside it.
    pub along_horizontal: bool,
    pub penalty: f64,
    /// Shared label of a fan.
    pub fan: Option<usize>,
    /// For the shared label of a fan with a trunk: how many relations of the fan run under the label's centre, and how
    /// many of the fan are routed. The label is on the trunk when the two are equal. None for a fan without a trunk —
    /// its relations leave the shared node on several sides — and for a split fan: there is no trunk to sit on.
    pub fan_cover: Option<(usize, usize)>,
}

impl PlacedLabel {
    /// A fan's shared label off the trunk of the fan, when it has one: on a branch past the first fork or on a leaf.
    pub fn off_fan_trunk(&self) -> bool {
        self.fan_cover.is_some_and(|(under, routed)| under < routed)
    }
}

/// Label that found no place: the relations it belongs to, the wraps of its text, whether it is the shared label of
/// a whole fan.
#[derive(Debug, Clone)]
pub struct MissingLabel {
    pub text: String,
    pub edges: Vec<usize>,
    pub shapes: Vec<EdgeLabelShape>,
    pub of_whole_fan: bool,
}

/// A label with no strict place that a relaxed tier placed, and the tier.
#[derive(Debug, Clone)]
pub struct RelaxedLabel {
    pub label: MissingLabel,
    pub tier: usize,
}

#[derive(Debug, Clone, Default)]
pub struct LabelPlacement {
    pub placed: Vec<PlacedLabel>,
    pub missing: Vec<MissingLabel>,
    /// Labels with no strict place that a relaxed tier placed: they are among `placed` too.
    pub relaxed: Vec<RelaxedLabel>,
    pub penalty: f64,
    /// The lowest penalty one placed label can have; below zero for the bonus of a long run.
    pub best: f64,
}

/// What to label: a relation label or a fan's shared label.
struct LabelItem<'a> {
    text: String,
    shapes: Cow<'a, [EdgeLabelShape]>,
    edges: Vec<usize>,
    of_whole_fan: bool,
    /// The fan has a trunk — a piece all its routed relations share at the shared node — and is not split.
    has_trunk: bool,
    fan: Option<usize>,
    /// Routed relations of the item.
    routed: usize,
    candidates: Vec<LabelCandidate>,
}

#[derive(Debug, Clone)]
struct LabelCandidate {
    label_box: Rect,
    along_horizontal: bool,
    penalty: f64,
    edge: usize,
    shape: usize,
    /// For a fan's shared label: relations of the fan under the label's centre.
    fan_cover: usize,
    /// Lines of other relations nearer than `ambiguity_distance`: the label may be read as theirs.
    ambiguous: usize,
}

/// Straight route piece: no change of direction and no change of sharing with other routes.
#[derive(Debug, Clone)]
pub(crate) struct RouteRun {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    pub(crate) horizontal: bool,
    pub(crate) shared: bool,
}

impl RouteRun {
    /// The length of the run, rails.
    pub(crate) fn length(&self) -> f64 {
        (self.x1 - self.x0).abs() + (self.y1 - self.y0).abs()
    }
}

pub(crate) fn route_runs(router: &Router, route: &crate::routing::router::Route) -> Vec<RouteRun> {
    let slots = &router.slots;
    let source = &slots.ports[route.source_port];
    let target = &slots.ports[route.target_port];
    // The straight piece of a multiport — a port of lines of several looks, drawn side by side in lanes — is no
    // line's own.
    let multiport = |port: usize| {
        let keys = &router.graph().line_keys;
        let uses = &router.port_uses[port];
        !keys.is_empty()
            && uses.iter().any(|other| !crate::looks::LineKey::compatible(&keys[uses[0].edge], &keys[other.edge], other.outgoing))
    };
    let (source_shared, target_shared) = (multiport(route.source_port), multiport(route.target_port));
    let crossings = &route.crossings;
    let mut runs: Vec<RouteRun> = Vec::new();
    let mut last_step: Option<(isize, bool)> = None;
    for index in 0..crossings.len() - 1 {
        let (a, b) = (crossings[index], crossings[index + 1]);
        let horizontal = a.abs_diff(b) == 1;
        let segment = a.min(b);
        let in_source_stub = a == source.crossing || (source.stub.contains(&a) && source.stub.contains(&b));
        let in_target_stub = b == target.crossing || (target.stub.contains(&a) && target.stub.contains(&b));
        let count = if (in_source_stub && source_shared) || (in_target_stub && target_shared) {
            2
        } else if in_source_stub || in_target_stub {
            1
        } else {
            router.segment_route_count(segment, horizontal)
        };
        add_piece(&mut runs, &mut last_step, slots, (a, b), count > 1);
    }
    // In the lanes the routing laid, a piece stands where the picture draws it.
    if let Some(shifts) = router.lane_shifts(route) {
        for run in &mut runs {
            let piece = route.points.windows(2).position(|pair| {
                let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
                let (ax, ay, bx, by) = (ax as f64, ay as f64, bx as f64, by as f64);
                match run.horizontal {
                    true => ay == by && ay == run.y0 && ax.min(bx) <= run.x0.min(run.x1) && run.x0.max(run.x1) <= ax.max(bx),
                    false => ax == bx && ax == run.x0 && ay.min(by) <= run.y0.min(run.y1) && run.y0.max(run.y1) <= ay.max(by),
                }
            });
            if let Some(piece) = piece {
                let [x, y] = lane_across(route, &shifts, piece);
                (run.x0, run.x1, run.y0, run.y1) = (run.x0 + x, run.x1 + x, run.y0 + y, run.y1 + y);
            }
        }
    }
    runs
}

/// How far a piece of a route stands from its routed line in the lanes the routing laid, rails, as x and y.
fn lane_across(route: &crate::routing::router::Route, shifts: &[f64], piece: usize) -> [f64; 2] {
    let ((ax, ay), (bx, by)) = (route.points[piece], route.points[piece + 1]);
    let (dx, dy) = ((bx - ax).signum() as f64, (by - ay).signum() as f64);
    // To the right of the piece walked from the source, on the picture, whose y axis points down.
    [-dy * shifts[piece], dx * shifts[piece]]
}

/// The bends of a route as drawn, rails: in the lanes the routing laid every piece moves across by its lane, the
/// corner between two pieces by both (`Router::lane_shifts`, as `multiport::spread_bands` draws it).
pub(crate) fn drawn_points(router: &Router, route: &crate::routing::router::Route) -> Vec<(f64, f64)> {
    let points = route.points.iter().map(|&(x, y)| (x as f64, y as f64));
    let Some(shifts) = router.lane_shifts(route) else { return points.collect() };
    let count = route.points.len();
    points
        .enumerate()
        .map(|(index, (x, y))| {
            let before = index.checked_sub(1).map_or([0.0; 2], |piece| lane_across(route, &shifts, piece));
            let after = if index + 1 < count { lane_across(route, &shifts, index) } else { [0.0; 2] };
            (x + before[0] + after[0], y + before[1] + after[1])
        })
        .collect()
}

/// The piece from crossing `a` to crossing `b` added to the runs: it lengthens the last run while it steps the same
/// way and is shared alike, else it starts a run. `last` — the step and the sharing of the last piece.
fn add_piece(
    runs: &mut Vec<RouteRun>,
    last: &mut Option<(isize, bool)>,
    slots: &crate::slots::SlotLayout,
    (a, b): (usize, usize),
    shared: bool,
) {
    let step = b as isize - a as isize;
    let (bx, by) = slots.crossing_position(b);
    if *last == Some((step, shared)) {
        let run = runs.last_mut().expect("piece exists");
        run.x1 = bx as f64;
        run.y1 = by as f64;
    } else {
        let (ax, ay) = slots.crossing_position(a);
        let horizontal = a.abs_diff(b) == 1;
        runs.push(RouteRun { x0: ax as f64, y0: ay as f64, x1: bx as f64, y1: by as f64, horizontal, shared });
        *last = Some((step, shared));
    }
}

/// Segment lies on the piece the label is attached to.
fn segment_on_run(segment: &Segment, run: &RouteRun) -> bool {
    let (rx0, rx1) = (run.x0.min(run.x1), run.x0.max(run.x1));
    let (ry0, ry1) = (run.y0.min(run.y1), run.y0.max(run.y1));
    segment.x0 <= rx1
        && segment.x1 >= rx0
        && segment.y0 <= ry1
        && segment.y1 >= ry0
        && if run.horizontal {
            segment.y0 == segment.y1 && segment.y0 == ry0
        } else {
            segment.x0 == segment.x1 && segment.x0 == rx0
        }
}

/// The step, in rails, of the places a label slides through along its piece (`labels.clear_first`).
const SLIDE_STEP_RAILS: f64 = 0.5;

/// The places of a label along a piece from `low` to `high` that keep it whole on the piece, `size` long, its ends
/// `inset` off the piece's ends, `SLIDE_STEP_RAILS` apart from the low end; each named by the third of the piece its
/// centre stands in, walking from `start`.
fn slid_places(low: f64, high: f64, size: f64, inset: f64, start: f64) -> Vec<(LabelPlace, f64)> {
    let (first, last) = (low + size / 2.0 + inset, high - size / 2.0 - inset);
    let third = (high - low) / 3.0;
    let mut out = Vec::new();
    let mut centre = first;
    while centre <= last + 1e-9 {
        let walked = (centre - start).abs();
        let place = if walked < third { LabelPlace::Source } else if walked > 2.0 * third { LabelPlace::Target } else { LabelPlace::Center };
        out.push((place, centre));
        centre += SLIDE_STEP_RAILS;
    }
    out
}

/// Candidates of one piece: three places along and two sides; with `slide`, instead, every place along the piece that
/// keeps the label whole on it (`slid_places`).
#[allow(clippy::too_many_arguments)]
fn run_candidates(
    run: &RouteRun,
    width: f64,
    height: f64,
    clearance: f64,
    settings: &LabelSettings,
    edge: usize,
    shape: usize,
    slide: bool,
) -> Vec<LabelCandidate> {
    let costs = &settings.costs;
    let place_penalty = |place: LabelPlace| match place {
        LabelPlace::Center => costs.center,
        LabelPlace::Source => costs.source,
        LabelPlace::Target => costs.target,
    };
    let mut out = Vec::new();
    if run.horizontal {
        let (xa, xb) = (run.x0.min(run.x1), run.x0.max(run.x1));
        let length = xb - xa;
        if length < settings.min_run_for_label {
            return out;
        }
        let toward_target = if run.x1 > run.x0 { 1.0 } else { -1.0 };
        let places = match slide {
            true => slid_places(xa, xb, width, settings.end_inset, run.x0),
            false => vec![
                (LabelPlace::Center, (xa + xb) / 2.0),
                (LabelPlace::Source, run.x0 + toward_target * (width / 2.0 + settings.end_inset)),
                (LabelPlace::Target, run.x1 - toward_target * (width / 2.0 + settings.end_inset)),
            ],
        };
        for (place, center_x) in places {
            if center_x < xa - 1e-9 || center_x > xb + 1e-9 {
                continue;
            }
            let overhang =
                (xa - (center_x - width / 2.0)).max(0.0) + (center_x + width / 2.0 - xb).max(0.0);
            for below in [false, true] {
                let y = run.y0;
                let label_box = if below {
                    Rect {
                        x0: center_x - width / 2.0,
                        x1: center_x + width / 2.0,
                        y0: y + clearance,
                        y1: y + clearance + height,
                    }
                } else {
                    Rect {
                        x0: center_x - width / 2.0,
                        x1: center_x + width / 2.0,
                        y0: y - clearance - height,
                        y1: y - clearance,
                    }
                };
                let penalty = costs.horizontal
                    + place_penalty(place)
                    + if below { costs.below } else { 0.0 }
                    + overhang * costs.overhang_per_rail
                    - length.min(settings.long_run) * costs.length_bonus;
                out.push(LabelCandidate {
                    label_box,
                    along_horizontal: true,
                    penalty,
                    edge,
                    shape,
                    fan_cover: 0,
                    ambiguous: 0,
                });
            }
        }
    } else {
        let (ya, yb) = (run.y0.min(run.y1), run.y0.max(run.y1));
        let length = yb - ya;
        if length
            < settings
                .min_run_for_label
                .max(height + 2.0 * settings.end_inset)
        {
            return out;
        }
        let toward_target = if run.y1 > run.y0 { 1.0 } else { -1.0 };
        let places = match slide {
            true => slid_places(ya, yb, height, settings.end_inset, run.y0),
            false => vec![
                (LabelPlace::Center, (ya + yb) / 2.0),
                (LabelPlace::Source, run.y0 + toward_target * (height / 2.0 + settings.end_inset)),
                (LabelPlace::Target, run.y1 - toward_target * (height / 2.0 + settings.end_inset)),
            ],
        };
        for (place, center_y) in places {
            for right in [false, true] {
                let x = run.x0;
                let label_box = if right {
                    Rect {
                        x0: x + clearance,
                        x1: x + clearance + width,
                        y0: center_y - height / 2.0,
                        y1: center_y + height / 2.0,
                    }
                } else {
                    Rect {
                        x0: x - clearance - width,
                        x1: x - clearance,
                        y0: center_y - height / 2.0,
                        y1: center_y + height / 2.0,
                    }
                };
                let penalty = costs.vertical + place_penalty(place)
                    - length.min(settings.long_run) * costs.length_bonus;
                out.push(LabelCandidate {
                    label_box,
                    along_horizontal: false,
                    penalty,
                    edge,
                    shape,
                    fan_cover: 0,
                    ambiguous: 0,
                });
            }
        }
    }
    out
}

/// Places labels of all relations and fans. `off_trunk_bias` is the price of a fan's shared label off the trunk in
/// label penalty units: such candidates are tried after those on the trunk; 0 — the order is by penalty alone.
pub fn place_labels(
    graph: &DiagramGraph,
    router: &Router,
    sizes: &RailSizes,
    settings: &LabelSettings,
    off_trunk_bias: f64,
    split_fans: &[usize],
) -> LabelPlacement {
    let slots = &router.slots;
    let clearance = sizes.label_clearance;
    let mut segments = Vec::new();
    for route in router.routes.iter().flatten() {
        for pair in drawn_points(router, route).windows(2) {
            let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
            segments.push(Segment {
                x0: x0.min(x1),
                y0: y0.min(y1),
                x1: x0.max(x1),
                y1: y0.max(y1),
                edge: route.edge,
                group: route.group,
                pad: graph.band(route.edge).map_or(0.0, |band| band.half),
            });
        }
    }
    // Shared ports carry no label; the multiport of a fan of several looks is the fan's own port.
    let shared_ports: HashSet<usize> = router
        .port_uses
        .iter()
        .enumerate()
        .filter(|(_, uses)| {
            uses.iter()
                .map(|port_use| graph.trunk_of(port_use.group))
                .collect::<HashSet<_>>()
                .len()
                > 1
        })
        .map(|(port, _)| port)
        .collect();
    let port_zone = sizes.port_straight as f64 + settings.shared_port_zone;
    // The room of every label as `LabelRoom` defines a clean place (`labels.clear_first`).
    let room_lines: Vec<RoomLine> = segments
        .iter()
        .map(|segment| RoomLine { edge: segment.edge, x0: segment.x0, y0: segment.y0, x1: segment.x1, y1: segment.y1, half: segment.pad, band: segment.pad > 0.0 })
        .collect();
    let mut frame_lines = Vec::new();
    // The empty bands of the grid are frames of their titles: their borders and titles as those of any frame.
    let frames: Vec<&crate::slots::FrameRect> =
        slots.frame_rects.iter().chain(slots.band_frames.iter().map(|band| &band.frame)).collect();
    for frame in &frames {
        for (x0, y0, x1, y1) in [
            (frame.x0, frame.y0, frame.x1, frame.y0),
            (frame.x0, frame.y1, frame.x1, frame.y1),
            (frame.x0, frame.y0, frame.x0, frame.y1),
            (frame.x1, frame.y0, frame.x1, frame.y1),
        ] {
            frame_lines.push(Segment {
                x0,
                y0,
                x1,
                y1,
                edge: usize::MAX,
                group: 0,
                pad: 0.0,
            });
        }
    }
    let titles: Vec<Rect> = frames
        .iter()
        .map(|frame| Rect {
            x0: frame.title.x0,
            y0: frame.title.y0,
            x1: frame.title.x0 + frame.title.width,
            y1: frame.title.y0 + frame.title.height,
        })
        .collect();
    let area_of = |rect: &Rect| [rect.x0, rect.y0, rect.x1, rect.y1];
    let room_nodes: Vec<Area> = slots.node_boxes.iter().map(area_of).collect();
    let room_titles: Vec<Area> = titles.iter().map(area_of).collect();
    let room_borders: Vec<RoomLine> = frame_lines.iter().map(|line| RoomLine { edge: usize::MAX, x0: line.x0, y0: line.y0, x1: line.x1, y1: line.y1, half: 0.0, band: false }).collect();
    let room = LabelRoom {
        lines: &room_lines,
        nodes: &room_nodes,
        titles: &room_titles,
        heads: &[],
        borders: &room_borders,
        labels: &[],
        bounds: [0.0, 0.0, (slots.width - 1) as f64, (slots.height - 1) as f64],
        clearance,
        ambiguity: settings.ambiguity_distance,
        label_gap: settings.label_gap,
        // The grid seeks every place.
        margin: 0.0,
        read_along: false,
        along: 0.0,
    };

    let mut items: Vec<LabelItem> = Vec::new();
    for (index, edge) in graph.edges.iter().enumerate() {
        let shapes = sizes.edge_label_shapes(edge.label.as_deref(), edge.technology.as_deref());
        if !shapes.is_empty() {
            items.push(LabelItem {
                text: [edge.label.as_deref(), edge.technology.as_deref()]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" "),
                shapes,
                edges: vec![index],
                of_whole_fan: false,
                has_trunk: false,
                fan: None,
                routed: 0,
                candidates: Vec::new(),
            });
        }
    }
    for (index, fan) in graph.fans.iter().enumerate() {
        let shapes = sizes.edge_label_shapes(fan.label.as_deref(), fan.technology.as_deref());
        if shapes.is_empty() {
            continue;
        }
        // A shared label nobody carries is not drawn: every relation of the fan has its own. With the price of a
        // label off the trunk it takes no place either; without the price it is placed as before.
        if off_trunk_bias != 0.0 && !crate::blocks::has_shared_label(graph, index) {
            continue;
        }
        let text = [fan.label.as_deref(), fan.technology.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        // The shared label goes once on a piece the fan's lines share. A fan whose routes share no segment gives it to
        // one relation without a label of its own, the one with the best place for it; a relation's own label is
        // never replaced.
        if fan_shares_a_piece(router, &fan.edges) {
            items.push(LabelItem {
                text,
                shapes,
                edges: fan.edges.clone(),
                of_whole_fan: true,
                has_trunk: !split_fans.contains(&index)
                    && !trunk_runs(router, &fan.edges, fan.direction == FanDirection::Outgoing).is_empty(),
                fan: Some(index),
                routed: 0,
                candidates: Vec::new(),
            });
        } else {
            let bare: Vec<usize> = fan.edges.iter().copied().filter(|&edge| !graph.edges[edge].has_label()).collect();
            if !bare.is_empty() {
                items.push(LabelItem {
                    text,
                    shapes,
                    edges: bare,
                    of_whole_fan: false,
                    has_trunk: false,
                    fan: None,
                    routed: 0,
                    candidates: Vec::new(),
                });
            }
        }
    }
    for item in &mut items {
        let own_edges: HashSet<usize> = item.edges.iter().copied().collect();
        let item_group = router.routes[item.edges[0]]
            .as_ref()
            .map(|route| route.group);
        let fan_direction = item.fan.map(|fan| graph.fans[fan].direction);
        // With `clear_first`, a label with no place clear of other lines at the three places of its pieces slides along
        // them in a second pass.
        for slide in [false, true] {
            if slide && !(settings.clear_first && !item.candidates.iter().any(|candidate| candidate.ambiguous == 0)) {
                break;
            }
            let mut trunk_added = false;
            for &edge in &item.edges {
                let Some(route) = &router.routes[edge] else {
                    continue;
                };
                let ports_near: Vec<(f64, f64)> = [route.source_port, route.target_port]
                    .iter()
                    .filter(|port| shared_ports.contains(port))
                    .map(|&port| (slots.ports[port].x as f64, slots.ports[port].y as f64))
                    .collect();
                let mut runs = route_runs(router, route);
                let own_runs = runs.len();
                // The trunk first: its straight pieces whole, from the shared node's port to the first fork. The route's
                // own pieces cut the trunk at the end of the port's straight piece, and neither part may hold the label.
                if item.of_whole_fan && off_trunk_bias != 0.0 && !trunk_added {
                    trunk_added = true;
                    runs.extend(trunk_runs(router, &item.edges, fan_direction == Some(FanDirection::Outgoing)));
                }
                // The label's own lines in the room: its relation's, or its fan's for a fan's label. A line of another
                // relation on one with them — a trunk they share — is not: beside it the label may be read as its.
                let mine_segment = |segment: &Segment| {
                    if item.of_whole_fan { own_edges.contains(&segment.edge) || Some(segment.group) == item_group } else { segment.edge == edge }
                };
                let room_own: Vec<bool> = match settings.clear_first {
                    true => segments.iter().map(mine_segment).collect(),
                    false => Vec::new(),
                };
                for (run_index, run) in runs.iter().enumerate() {
                    let room_run: Vec<bool> = match settings.clear_first {
                        true => segments.iter().map(|segment| mine_segment(segment) && segment_on_run(segment, run)).collect(),
                        false => Vec::new(),
                    };
                    // A fan's shared label goes on the trunk or a shared branch, not on a leaf into a target port.
                    // A fan relation's own label goes on its own piece.
                    if run_index >= own_runs {
                        // A piece of the trunk.
                    } else if item.of_whole_fan {
                        let leaf = if fan_direction == Some(FanDirection::Outgoing) { own_runs - 1 } else { 0 };
                        if run_index == leaf && own_runs > 1 {
                            continue;
                        }
                    } else if run.shared {
                        continue;
                    }
                    // A label stands inside a band on a piece along which it reads, when the band is as wide as the text
                    // of the label is high; beside a band it keeps clear of the outline.
                    let band = graph.band(edge);
                    let shaped = item.shapes.iter().enumerate().flat_map(|(shape, form)| {
                        let extra = (form.lines.len().max(1) - 1) as f64 * settings.costs.extra_line;
                        let text_height = crate::text::edge_label_text_height(form.height * sizes.rail_pixels) / sizes.rail_pixels;
                        let inside = band.is_some_and(|band| run.horizontal && text_height <= band.width);
                        let beside = clearance + band.map_or(0.0, |band| band.half);
                        run_candidates(
                            run,
                            form.width,
                            form.height,
                            if inside { -form.height / 2.0 } else { beside },
                            settings,
                            edge,
                            shape,
                            slide,
                        )
                        .into_iter()
                        .map(move |mut candidate| {
                            candidate.penalty += extra;
                            candidate
                        })
                    });
                    for mut candidate in shaped {
                        let label_box = candidate.label_box;
                        if label_box.x0 < 0.0
                            || label_box.y0 < 0.0
                            || label_box.x1 > (slots.width - 1) as f64
                            || label_box.y1 > (slots.height - 1) as f64
                        {
                            continue;
                        }
                        let node_boxes = slots.node_boxes.iter().map(|node| Rect {
                            x0: node.x0,
                            y0: node.y0,
                            x1: node.x1,
                            y1: node.y1,
                        });
                        if node_boxes
                            .clone()
                            .any(|node| label_box.meets(&node, -clearance))
                        {
                            continue;
                        }
                        if titles
                            .iter()
                            .any(|title| label_box.meets(title, -clearance))
                        {
                            continue;
                        }
                        if frame_lines
                            .iter()
                            .any(|line| label_box.touches_segment(line, clearance * 0.5))
                        {
                            continue;
                        }
                        let near_shared_port = ports_near.iter().any(|&(x, y)| {
                            label_box.distance_to_segment(&Segment {
                                x0: x,
                                y0: y,
                                x1: x,
                                y1: y,
                                edge: 0,
                                group: 0,
                                pad: 0.0,
                            }) < port_zone
                        });
                        if near_shared_port {
                            continue;
                        }
                        // Foreign lines and the label's other pieces do not pass through the label.
                        let mut blocked = false;
                        let mut ambiguous = 0;
                        let mut near: Vec<&Segment> = Vec::new();
                        // Off a shared piece a label belongs to the one relation whose piece holds it, though a fan's shared
                        // label chooses among several.
                        let is_mine = |segment: &Segment| {
                            if item.of_whole_fan {
                                own_edges.contains(&segment.edge) || Some(segment.group) == item_group
                            } else {
                                segment.edge == edge
                            }
                        };
                        for segment in &segments {
                            let mine = is_mine(segment);
                            if mine && segment_on_run(segment, run) {
                                continue;
                            }
                            if label_box.touches_segment(segment, clearance * 0.99 + segment.pad) {
                                blocked = true;
                                break;
                            }
                            if !mine
                                && label_box.distance_to_segment(segment) < settings.ambiguity_distance
                            {
                                near.push(segment);
                            }
                        }
                        if blocked {
                            continue;
                        }
                        // Relations of one port share a segment: it is one line. A segment on the line of the label's
                        // own relation is that relation's line too.
                        for (index, segment) in near.iter().enumerate() {
                            let own_line = segments
                                .iter()
                                .any(|other| is_mine(other) && segment.shares_line(other));
                            let counted = near[..index].iter().any(|other| segment.shares_line(other));
                            if !own_line && !counted {
                                ambiguous += 1;
                            }
                        }
                        candidate.penalty += ambiguous as f64 * settings.costs.ambiguity;
                        candidate.ambiguous = ambiguous;
                        // With `clear_first` a clean place is one `LabelRoom` holds clean.
                        if settings.clear_first {
                            let area = [label_box.x0, label_box.y0, label_box.x1, label_box.y1];
                            let on_run = |index: usize| room_run[index];
                            match room.standing(area, true, &|index| room_own[index], &on_run) {
                                Standing::Clean => {}
                                Standing::Ambiguous(_) => candidate.ambiguous = candidate.ambiguous.max(1),
                                Standing::Over(_) => continue,
                            }
                        }
                        if item.of_whole_fan {
                            // Relations of the fan whose line runs along the piece under the label's centre.
                            let centre_x = (label_box.x0 + label_box.x1) / 2.0;
                            let centre_y = (label_box.y0 + label_box.y1) / 2.0;
                            let mut under: Vec<usize> = segments
                                .iter()
                                .filter(|segment| {
                                    own_edges.contains(&segment.edge)
                                        && segment_on_run(segment, run)
                                        && if run.horizontal {
                                            segment.x0 <= centre_x && centre_x <= segment.x1
                                        } else {
                                            segment.y0 <= centre_y && centre_y <= segment.y1
                                        }
                                })
                                .map(|segment| segment.edge)
                                .collect();
                            under.sort_unstable();
                            under.dedup();
                            candidate.fan_cover = under.len();
                        }
                        item.candidates.push(candidate);
                    }
                }
            }
        }
        // A fan's shared label tries the trunk first: a candidate off the trunk is as much worse as the score says.
        let routed = item.edges.iter().filter(|&&edge| router.routes[edge].is_some()).count();
        item.routed = routed;
        let on_trunk = item.of_whole_fan && item.has_trunk;
        let order = move |candidate: &LabelCandidate| {
            if on_trunk && candidate.fan_cover < routed && off_trunk_bias != 0.0 {
                candidate.penalty + off_trunk_bias
            } else {
                candidate.penalty
            }
        };
        // With `clear_first` every place clear of other relations' lines is tried before any by a line of another
        // relation: an ambiguous place is taken only when the clean ones are taken by other labels too.
        let ambiguous = |candidate: &LabelCandidate| settings.clear_first && candidate.ambiguous > 0;
        item.candidates
            .sort_by(|first, second| ambiguous(first).cmp(&ambiguous(second)).then_with(|| order(first).total_cmp(&order(second))));
        item.candidates.truncate(settings.max_candidates);
    }
    let mut placement = assign_labels(items, settings.label_gap);
    if !settings.strict_only && !placement.missing.is_empty() {
        let obstacles = Obstacles { segments: &segments, titles: &titles, frame_lines: &frame_lines, shared_ports: &shared_ports, port_zone };
        place_relaxed(graph, router, sizes, settings, &obstacles, &mut placement);
    }
    // The best penalty any placed label can get: the cheaper orientation and place, the longest run's bonus.
    let costs = &settings.costs;
    let best = costs.horizontal.min(costs.vertical) + costs.center.min(costs.source).min(costs.target)
        - settings.long_run * costs.length_bonus;
    placement.best = best;
    placement
}

/// Assignment: labels with the fewest candidates first, then repair by swapping.
fn assign_labels(items: Vec<LabelItem>, gap: f64) -> LabelPlacement {
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&index| items[index].candidates.len());
    let mut chosen: HashMap<usize, usize> = HashMap::default();
    let conflicts = |chosen: &HashMap<usize, usize>,
                     candidate: &LabelCandidate,
                     except: Option<usize>|
     -> Vec<usize> {
        let mut hits: Vec<usize> = chosen
            .iter()
            .filter(|&(&item, &choice)| {
                Some(item) != except
                    && candidate
                        .label_box
                        .meets(&items[item].candidates[choice].label_box, -gap)
            })
            .map(|(&item, _)| item)
            .collect();
        hits.sort_unstable();
        hits
    };
    for &item in &order {
        if let Some(free) = (0..items[item].candidates.len())
            .find(|&choice| conflicts(&chosen, &items[item].candidates[choice], None).is_empty())
        {
            chosen.insert(item, free);
        }
    }
    // Repair: a label without a place tries a candidate that blocks one neighbour and moves that neighbour.
    for &item in &order {
        if chosen.contains_key(&item) || items[item].candidates.is_empty() {
            continue;
        }
        for choice in 0..items[item].candidates.len() {
            let hits = conflicts(&chosen, &items[item].candidates[choice], None);
            if hits.len() != 1 {
                continue;
            }
            let other = hits[0];
            let previous = chosen.remove(&other).expect("neighbouring label is placed");
            chosen.insert(item, choice);
            let alternative = (0..items[other].candidates.len()).find(|&alternative| {
                alternative != previous
                    && conflicts(&chosen, &items[other].candidates[alternative], Some(other))
                        .is_empty()
            });
            if let Some(alternative) = alternative {
                chosen.insert(other, alternative);
                break;
            }
            chosen.remove(&item);
            chosen.insert(other, previous);
        }
    }
    let mut placement = LabelPlacement::default();
    for (index, item) in items.into_iter().enumerate() {
        match chosen.get(&index) {
            Some(&choice) => {
                let candidate = &item.candidates[choice];
                let shape = &item.shapes[candidate.shape];
                placement.penalty += candidate.penalty;
                placement.placed.push(PlacedLabel {
                    lines: shape.lines.clone(),
                    technology: shape.technology.clone(),
                    edge: candidate.edge,
                    label_box: candidate.label_box,
                    along_horizontal: candidate.along_horizontal,
                    penalty: candidate.penalty,
                    fan: item.fan,
                    fan_cover: (item.of_whole_fan && item.has_trunk).then_some((candidate.fan_cover, item.routed)),
                });
            }
            None => placement.missing.push(MissingLabel {
                text: item.text,
                edges: item.edges,
                shapes: item.shapes.into_owned(),
                of_whole_fan: item.of_whole_fan,
            }),
        }
    }
    placement
}

/// What a place must keep clear of: the lines, the frame borders and titles, the zones of the shared ports.
struct Obstacles<'a> {
    segments: &'a [Segment],
    titles: &'a [Rect],
    frame_lines: &'a [Segment],
    shared_ports: &'a HashSet<usize>,
    port_zone: f64,
}

/// Relaxed tiers: a label of a relation that found no place takes one on any piece of its line, shared or not, where
/// other lines may pass beside it or through it. The cursor on a node dims every relation but its own, so the tier of
/// a place is how many of the two ends leave the label confused in their hover: 1 — neither, the lines beside it are
/// of relations of neither end; 2 — one; 3 — both. A line of a relation of an end beside the label, or the zone of a
/// shared port of that end, confuses it in that end's hover. The lowest tier wins; in tiers 1 and 2 the lowest label
/// penalty, each line beside or through the label costing `ambiguity`; in the last tier the fewest lines of the ends,
/// then the fewest other lines, then the penalty. Hard in every tier: inside the picture, off nodes, frame titles,
/// frame borders and placed labels, no other piece of its own line through it, the piece long enough. A fan's shared
/// label of a whole fan stays without a place.
fn place_relaxed(
    graph: &DiagramGraph,
    router: &Router,
    sizes: &RailSizes,
    settings: &LabelSettings,
    obstacles: &Obstacles,
    placement: &mut LabelPlacement,
) {
    let slots = &router.slots;
    let clearance = sizes.label_clearance;
    let point = |(x, y): (f64, f64)| Segment { x0: x, y0: y, x1: x, y1: y, edge: 0, group: 0, pad: 0.0 };
    for item in std::mem::take(&mut placement.missing) {
        let mut best: Option<((usize, (usize, usize, usize)), LabelCandidate)> = None;
        for &edge in item.edges.iter().filter(|_| !item.of_whole_fan) {
            let Some(route) = &router.routes[edge] else {
                continue;
            };
            let relation = &graph.edges[edge];
            let of_node = |other: usize, node: usize| graph.edges[other].source == node || graph.edges[other].target == node;
            let band = graph.band(edge);
            // A piece shared with other lines is open too.
            for run in &route_runs(router, route) {
                for (shape, form) in item.shapes.iter().enumerate() {
                    let extra = (form.lines.len().max(1) - 1) as f64 * settings.costs.extra_line;
                    let text_height = crate::text::edge_label_text_height(form.height * sizes.rail_pixels) / sizes.rail_pixels;
                    let inside = band.is_some_and(|band| run.horizontal && text_height <= band.width);
                    let offset = if inside { -form.height / 2.0 } else { clearance + band.map_or(0.0, |band| band.half) };
                    // With `clear_first` the places beside the piece slide along it too, and as the last resort the
                    // label stands on its own piece, off its turns, a plate under it.
                    let slides: &[bool] = if settings.clear_first { &[false, true] } else { &[false] };
                    let beside = slides.iter().flat_map(|&slide| run_candidates(run, form.width, form.height, offset, settings, edge, shape, slide)).map(|candidate| (candidate, false));
                    let across = if run.horizontal { form.height } else { form.width };
                    let on_line = settings.clear_first.then(|| run_candidates(run, form.width, form.height, -across / 2.0, settings, edge, shape, true)).into_iter().flatten().map(|candidate| (candidate, true));
                    for (mut candidate, on_line) in beside.chain(on_line) {
                        let label_box = candidate.label_box;
                        let clear = label_box.x0 >= 0.0
                            && label_box.y0 >= 0.0
                            && label_box.x1 <= (slots.width - 1) as f64
                            && label_box.y1 <= (slots.height - 1) as f64
                            && !slots.node_boxes.iter().any(|node| label_box.meets(node, -clearance))
                            && !obstacles.titles.iter().any(|title| label_box.meets(title, -clearance))
                            && !obstacles.frame_lines.iter().any(|line| label_box.touches_segment(line, clearance * 0.5))
                            && !placement.placed.iter().any(|placed| label_box.meets(&placed.label_box, -settings.label_gap));
                        if !clear {
                            continue;
                        }
                        // The hover of an end the label is confused in: a line of a relation of that end beside it,
                        // or the zone of a shared port of that end, where the lines of the port part.
                        let at_port = |port: usize| {
                            obstacles.shared_ports.contains(&port)
                                && label_box.distance_to_segment(&point((slots.ports[port].x as f64, slots.ports[port].y as f64)))
                                    < obstacles.port_zone
                        };
                        let (mut own_through, mut confused_at_source, mut confused_at_target) =
                            (false, at_port(route.source_port), at_port(route.target_port));
                        // Lines of other relations through the label, not only beside it.
                        let mut through_others = 0;
                        let (mut of_ends, mut others): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
                        for segment in obstacles.segments {
                            // With `clear_first` a segment of another relation on the line of an own one is that line:
                            // relations of one port share it.
                            let own = segment.edge == edge
                                || (settings.clear_first && obstacles.segments.iter().any(|other| other.edge == edge && segment.shares_line(other)));
                            if own && segment_on_run(segment, run) {
                                continue;
                            }
                            let through = label_box.touches_segment(segment, clearance * 0.99 + segment.pad);
                            let near = through || label_box.distance_to_segment(segment) < settings.ambiguity_distance;
                            if own && through {
                                own_through = true;
                                break;
                            }
                            if !own && through {
                                through_others += 1;
                            }
                            if !own && near {
                                let (at_source, at_target) =
                                    (of_node(segment.edge, relation.source), of_node(segment.edge, relation.target));
                                confused_at_source |= at_source;
                                confused_at_target |= at_target;
                                let list = if at_source || at_target { &mut of_ends } else { &mut others };
                                if !list.contains(&segment.edge) {
                                    list.push(segment.edge);
                                }
                            }
                        }
                        if own_through {
                            continue;
                        }
                        let tier = 1 + usize::from(confused_at_source) + usize::from(confused_at_target);
                        let near = of_ends.len() + others.len();
                        candidate.penalty += extra + near as f64 * settings.costs.ambiguity;
                        // Tiers in order; the last takes the place with the fewest lines of the ends beside it, then
                        // the fewest other lines; the label penalty decides the rest.
                        let rank = if tier == RELAXED_TIERS { (tier, of_ends.len(), others.len()) } else { (tier, 0, 0) };
                        // With `clear_first`, by class first: a place clear of other relations' lines; one beside such a
                        // line, ambiguous; on the label's own line; and last a place a line of another relation runs
                        // through, hiding it. A label is never dropped.
                        let class = match settings.clear_first {
                            false => 0,
                            true if through_others > 0 => 3,
                            true if on_line => 2,
                            // Beside a piece the relation shares with others the label may be read as theirs.
                            true if near > 0 || run.shared => 1,
                            true => 0,
                        };
                        let rank = (class, rank);
                        if best.as_ref().is_none_or(|(best_rank, best)| {
                            rank < *best_rank || (rank == *best_rank && candidate.penalty < best.penalty)
                        }) {
                            best = Some((rank, candidate));
                        }
                    }
                }
            }
        }
        match best {
            Some(((_, (tier, _, _)), candidate)) => {
                let shape = &item.shapes[candidate.shape];
                placement.penalty += candidate.penalty;
                placement.placed.push(PlacedLabel {
                    lines: shape.lines.clone(),
                    technology: shape.technology.clone(),
                    edge: candidate.edge,
                    label_box: candidate.label_box,
                    along_horizontal: candidate.along_horizontal,
                    penalty: candidate.penalty,
                    fan: None,
                    fan_cover: None,
                });
                placement.relaxed.push(RelaxedLabel { label: item, tier });
            }
            None => placement.missing.push(item),
        }
    }
}

/// Straight pieces of a fan's trunk: the path all routed relations of the fan share, from the shared node's port to
/// the first fork.
fn trunk_runs(router: &Router, edges: &[usize], outgoing: bool) -> Vec<RouteRun> {
    let slots = &router.slots;
    // Paths from the shared node's port outward.
    let paths: Vec<Vec<usize>> = edges
        .iter()
        .filter_map(|&edge| router.routes[edge].as_ref())
        .map(|route| {
            let mut path = route.crossings.clone();
            if !outgoing {
                path.reverse();
            }
            path
        })
        .collect();
    let shared = crate::routing::bundles::trunk_length(paths.iter().map(Vec::as_slice));
    let Some(first) = paths.first() else {
        return Vec::new();
    };
    let mut trunk: Vec<usize> = first[..shared].to_vec();
    if !outgoing {
        trunk.reverse();
    }
    let mut runs: Vec<RouteRun> = Vec::new();
    let mut last_step = None;
    for pair in trunk.windows(2) {
        add_piece(&mut runs, &mut last_step, slots, (pair[0], pair[1]), paths.len() > 1);
    }
    runs
}

/// Routes of a fan share at least one segment: a trunk or a branch of two lines or more.
fn fan_shares_a_piece(router: &Router, edges: &[usize]) -> bool {
    let mut seen = HashSet::default();
    for &edge in edges {
        let Some(route) = &router.routes[edge] else {
            continue;
        };
        let mut own = HashSet::default();
        for pair in route.crossings.windows(2) {
            own.insert((pair[0].min(pair[1]), pair[0].max(pair[1])));
        }
        for segment in own {
            if !seen.insert(segment) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drawn label keeps its share of the clearance from a frame border, as a place sought does: nearer, it stands
    /// over the frame and `genetic check` names it.
    /// A band of the label's own holds it only with its letters wholly in its body: a label of a bundle across the
    /// edge of a member band covers that band (a fan's label across the band of one of its branches); wholly inside, it stands in it;
    /// clear of it, it is clean.
    #[test]
    fn a_label_over_the_edge_of_its_own_band_covers_it() {
        let band = [RoomLine::of(0, [0.0, 100.0], [300.0, 100.0], 8.0, true)];
        let room = LabelRoom { lines: &band, nodes: &[], titles: &[], heads: &[], borders: &[], labels: &[], bounds: [0.0, 0.0, 400.0, 200.0], clearance: 4.5, ambiguity: 12.0, label_gap: 0.0, margin: 0.0, read_along: true, along: 24.0 };
        let at = |top: f64| room.standing([50.0, top, 150.0, top + crate::text::EDGE_LABEL_HEIGHT], false, &|_| true, &|_| true);
        assert_eq!(at(85.0), Standing::Over(Obstacle::Line(0)), "its letters over the band's upper edge");
        assert_eq!(at(93.0), Standing::Clean, "its letters wholly in the band's body");
        assert_eq!(at(70.0), Standing::Clean, "clear of the band");
    }

    #[test]
    fn a_drawn_label_keeps_its_share_of_the_clearance_from_a_frame_border() {
        let clearance = 4.5;
        let borders = [RoomLine::of(usize::MAX, [100.0, 0.0], [100.0, 200.0], 0.0, false)];
        let room = LabelRoom { lines: &[], nodes: &[], titles: &[], heads: &[], borders: &borders, labels: &[], bounds: [0.0, 0.0, 400.0, 200.0], clearance, ambiguity: 0.0, label_gap: 0.0, margin: 0.0, read_along: false, along: 0.0 };
        let at = |gap: f64| room.standing([100.0 + gap, 50.0, 180.0 + gap, 64.0], false, &|_| true, &|_| false);
        assert_eq!(at(1.6), Standing::Over(Obstacle::Border));
        assert_eq!(at(clearance * BORDER_SHARE), Standing::Clean);
        assert_eq!(at(clearance), Standing::Clean);
    }

    /// A relation's own label beside the line of a relation that shares its trunk up to a turn: as near the other line
    /// as its own on the trunk, nearer its own past the turn, clean far from it; a line through it, a border on it.
    /// With its line too short past the turn for a clean place, it takes the place past the turn, not on the trunk.
    #[test]
    fn a_label_falls_short_by_the_relaxed_rules_in_order() {
        let (clearance, ambiguity, half) = (4.0, 12.0, 1.0);
        let own_line = RoomLine::of(0, [0.0, 50.0], [76.0, 50.0], half, false);
        let trunk = RoomLine::of(1, [0.0, 50.0], [40.0, 50.0], half, false);
        let down = RoomLine::of(1, [40.0, 50.0], [40.0, 100.0], half, false);
        let lines = [own_line, trunk, down];
        let borders = [RoomLine::of(usize::MAX, [120.0, 0.0], [120.0, 100.0], 0.0, false)];
        let room = LabelRoom { lines: &lines, nodes: &[], titles: &[], heads: &[], borders: &borders, labels: &[], bounds: [0.0, 0.0, 200.0, 100.0], clearance, ambiguity, label_gap: 0.0, margin: 0.0, read_along: false, along: 0.0 };
        let own = |index: usize| index == 0;
        let beside = |index: usize| index == 0;
        let off = half + clearance;
        let above = |x0: f64| [x0, 50.0 - off - 10.0, x0 + 30.0, 50.0 - off];
        let shortfall = |area: Area| room.shortfall(area, true, &own, &beside);
        assert_eq!(shortfall(above(5.0)), Shortfall::Ambiguous, "on the trunk");
        assert_eq!(shortfall(above(41.0)), Shortfall::Near, "past the turn");
        assert_eq!(shortfall(above(60.0)), Shortfall::Clean);
        assert_eq!(shortfall([30.0, 55.0, 60.0, 65.0]), Shortfall::Through, "the turn runs through it");
        assert_eq!(shortfall([100.0, 30.0, 130.0, 40.0]), Shortfall::Border, "a border runs through it, every other rule kept");
        assert!(room.judge(above(41.0), true, &own, &own, &beside).beside < room.judge(above(20.0), true, &own, &own, &beside).beside);
        // Clear of the turn's ambiguity from 51 px on, the label would leave its line, which ends at 76 with the
        // inset: no clean place; the best is past the turn, nearer its own line, though the label stood on the trunk.
        let (judged, area) = room.best_place(&[0], [30.0, 10.0], [clearance, clearance, 1.0], &own, &own, Some([20.0, 40.0])).expect("a place");
        assert_eq!(judged.shortfall, Shortfall::Near);
        assert!(area[0] > 40.0, "{area:?}");
    }

    /// A fan's shared label of two relations is its trunk's label, the fork at 60: wholly beside the trunk nothing
    /// counts; past the fork the label beside its branch alone counts half; the branch turning down at the fork stands
    /// across the piece the label is beside and counts nothing. Sought from past the fork, it stands at the fork, over
    /// the trunk.
    #[test]
    fn a_fan_label_stands_beside_its_trunk_up_to_the_fork() {
        let (clearance, ambiguity, half) = (4.0, 12.0, 1.0);
        let own_line = RoomLine::of(0, [0.0, 50.0], [200.0, 50.0], half, false);
        let trunk = RoomLine::of(1, [0.0, 50.0], [60.0, 50.0], half, false);
        let down = RoomLine::of(1, [60.0, 50.0], [60.0, 100.0], half, false);
        let lines = [own_line, trunk, down];
        let room = LabelRoom { lines: &lines, nodes: &[], titles: &[], heads: &[], borders: &[], labels: &[], bounds: [0.0, 0.0, 300.0, 100.0], clearance, ambiguity, label_gap: 0.0, margin: 0.0, read_along: false, along: 0.0 };
        let (own, mine) = (|index: usize| index < lines.len(), |index: usize| index == 0);
        let beside = |index: usize| index == 0;
        let off = half + clearance;
        let width = 30.0;
        let above = |x0: f64| [x0, 50.0 - off - 10.0, x0 + width, 50.0 - off];
        let judge = |x0: f64| room.judge(above(x0), true, &own, &mine, &beside);
        assert_eq!(judge(10.0).beside, 0.0, "on the trunk");
        assert_eq!(judge(30.0).beside, 0.0, "up to the fork");
        assert_eq!(judge(45.0).beside, width / 4.0, "half past the fork");
        assert_eq!(judge(65.0).beside, width / 2.0, "past the fork");
        assert_eq!(judge(120.0).beside, width / 2.0, "on the branch");
        assert!(judge(10.0).better_than(&judge(45.0), 0.0) && judge(45.0).better_than(&judge(65.0), 0.0));
        let (judged, area) = room.best_place(&[0], [width, 10.0], [clearance, clearance, 1.0], &own, &mine, Some([100.0, 40.0])).expect("a place");
        assert_eq!((judged.shortfall, judged.beside), (Shortfall::Clean, 0.0));
        assert_eq!(area[0], 30.0, "at the fork, wholly over the trunk");
    }

    /// A head is judged by its shape: a box beside the point of an arrow, inside the arrow's box, is clear of it; one
    /// across its back meets it; the letters of a label keep the margin from it, its padding not counted.
    #[test]
    fn a_head_is_judged_by_its_shape_and_the_letters() {
        // An arrow 7.5 long and 10.5 wide pointing right, its point at (100, 50).
        let head = HeadShape { corners: vec![[92.5, 44.75], [100.0, 50.0], [92.5, 55.25]], reach: 0.0 };
        let near_point = [98.0, 44.75, 110.0, 46.0];
        assert!(head.gap(&near_point) > 1.0, "{}", head.gap(&near_point));
        assert_eq!(head.gap(&[90.0, 40.0, 95.0, 46.0]), 0.0);
        assert!((head.gap(&[80.0, 40.0, 90.0, 60.0]) - 2.5).abs() < 1e-9);
        let margin = 1.5;
        let room = LabelRoom { lines: &[], nodes: &[], titles: &[], heads: std::slice::from_ref(&head), borders: &[], labels: &[], bounds: [0.0, 0.0, 400.0, 200.0], clearance: 4.5, ambiguity: 0.0, label_gap: 0.0, margin, read_along: false, along: 0.0 };
        let standing = |area: Area| room.standing(area, false, &|_| false, &|_| false);
        // A box whose padding reaches over the back of the arrow, its letters clear of it by more than the margin.
        let box_beside = [40.0, 30.0, 95.0, 44.0];
        assert!(crate::text::edge_label_letters(box_beside)[2] < 92.5 - margin);
        assert_eq!(standing(box_beside), Standing::Clean);
        // Its letters over the arrow's back.
        assert_eq!(standing([60.0, 43.0, 100.0, 57.0]), Standing::Over(Obstacle::Head(0)));
    }

}
